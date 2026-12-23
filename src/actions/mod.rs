//! Update, remove and adopt.
//!
//! muster runs an item's own command, or the command of the manager that
//! installed it (npm, mise, uv, cargo, SDKMAN, nvm, rustup, or winget on
//! Windows), and only after
//! the user has seen the exact command and confirmed it. muster itself never
//! runs as administrator or with sudo: for a system-wide Windows install,
//! `winget` runs from the user's normal account and Windows prompts for
//! administrator permission (UAC) for the installer each time. [`adopt`] hands
//! a program copied by hand to a manager.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use crate::catalog::{Catalog, Entry, InstallSpec, SpecKind};
use crate::checks::{self, Options};
use crate::managers::{AdopterKind, mise, npm, nvm, winget};
use crate::model::{Action, How, InstallKind, Item, Kind, LatestState, Owner, StatusWord, Verb};
use crate::output::table::human_size;
use crate::platform::{Dirs, SystemKind};
use crate::system::{FileKind, RunOutput, RunRequest, System, exists};

pub mod adopt;
pub mod log;
mod npm_globals;
pub mod own;
pub mod restore;
pub mod sharing;

/// What the probe knows about an identified file when it offers actions.
pub struct Offer<'a> {
    pub kind: SystemKind,
    pub entry: &'a Entry,
    pub spec: &'a InstallSpec,
    /// The path found on PATH.
    pub path: &'a str,
    pub is_link: bool,
    pub in_home: bool,
    /// The file after following links is inside the home folder.
    pub real_in_home: bool,
    /// The npm that PATH leads to.
    pub npm: Option<&'a str>,
    pub npm_policy: Option<&'a npm::RegistryPolicy>,
    /// The mise that PATH leads to, when the catalog identified it. A program
    /// copied by hand can be handed to it.
    pub mise: Option<&'a str>,
    /// The winget that PATH leads to on Windows.
    pub winget: Option<&'a str>,
    /// The id of the manager whose folder the file is in, from
    /// `catalog/managers.toml`, for a single file with no updater of its own.
    /// Such a file is the manager's, not a hand copy.
    pub managed_by: Option<&'a str>,
    /// The values the program's settings hold for its update command, when
    /// the catalog names such a file.
    pub values: &'a [String],
}

/// The actions muster offers for an identified item, each with its exact
/// command. Nothing is checked or run here.
pub fn offered(offer: &Offer) -> Vec<Action> {
    if offer.spec.kind == SpecKind::Npm {
        let (Some(package), Some(policy)) = (&offer.spec.package, offer.npm_policy) else { return Vec::new() };
        return npm::actions(offer.npm, package, offer.entry.latest.npm_tag(), policy);
    }

    if let Some(manager) = offer.managed_by {
        // A file in winget's own folders is updated and removed through
        // winget. Any other manager's file is only listed.
        return match (manager, offer.kind, winget::id_of(offer.entry)) {
            (winget::ID, SystemKind::Windows, Some(id)) => winget::managed_actions(offer.winget, id),
            _ => Vec::new(),
        };
    }

    let mut actions = Vec::new();
    let hint =
        |verb, text: String| Action { verb, how: How::Hint, command: Vec::new(), text: Some(text), display: None };
    let see = offer.entry.homepage.as_ref().map(|url| format!(" See {url}")).unwrap_or_default();

    let note = offer.spec.update_note.clone();
    let own_command = |args: Vec<String>| {
        let mut command = vec![offer.path.to_string()];
        command.extend(args);
        Action { verb: Verb::Update, how: How::Run, command, text: note.clone(), display: None }
    };
    match (&offer.spec.update, &offer.spec.update_value) {
        (Some(args), None) => actions.push(own_command(args.clone())),
        (Some(args), Some(value)) => {
            let fill = |with: &str| args.iter().map(|arg| arg.replace(&value.hole(), with)).collect::<Vec<_>>();
            match offer.values {
                [only] => actions.push(own_command(fill(only))),
                values => {
                    let (name, file) = (&value.name, &value.file);
                    let first = note.as_ref().map(|note| format!("{note} ")).unwrap_or_default();
                    // The command goes last, so that it is easy to copy.
                    let command =
                        format!("{} {}", offer.kind.file_name(offer.path), fill(&name.to_uppercase()).join(" "));
                    let text = if values.is_empty() {
                        format!("{first}{file} names no {name} yet, so muster cannot fill in the command: {command}")
                    } else {
                        format!(
                            "{first}{file} names {} {name}s ({}), and muster does not choose between them. Run the \
                             command yourself with the one you want: {command}",
                            values.len(),
                            values.join(", ")
                        )
                    };
                    actions.push(hint(Verb::Update, text));
                }
            }
        }
        (None, _) => {
            let note = note.as_ref().map(|note| format!(" {note}")).unwrap_or_default();
            match (offer.in_home, offer.kind, &offer.entry.winget, offer.winget) {
                (false, SystemKind::Windows, Some(id), Some(winget)) => {
                    actions.push(Action {
                        verb: Verb::Update,
                        how: How::Run,
                        command: vec![
                            winget.to_string(),
                            "upgrade".to_string(),
                            "--id".to_string(),
                            id.clone(),
                            "--exact".to_string(),
                        ],
                        text: Some(
                            "Windows will ask for administrator permission (UAC) before the installer runs."
                                .to_string(),
                        ),
                        display: None,
                    });
                }
                (false, SystemKind::Windows, Some(id), None) => {
                    actions.push(hint(
                        Verb::Update,
                        format!(
                            "winget was not found on PATH. With winget, the command is: winget upgrade --id {id} --exact"
                        ),
                    ));
                }
                (true, _, _, _) => {
                    actions
                        .push(hint(Verb::Update, format!("muster has no update command for this install.{note}{see}")));
                }
                (false, _, _, _) => {
                    actions.push(hint(
                        Verb::Update,
                        format!("It is outside your home folder; update it the way it was installed.{see}"),
                    ));
                }
            }
        }
    }
    if offer.spec.kind == SpecKind::File && offer.in_home && !offer.is_link {
        actions.push(Action {
            verb: Verb::Remove,
            how: How::MoveAside,
            command: Vec::new(),
            text: Some(format!("move {} to muster's restore folder", offer.path)),
            display: None,
        });
    }
    actions.extend(adopt::offered(offer));
    actions
}

/// The removal muster offers for a leftover of an update: the file is
/// deleted. Moved to the restore folder, an old copy would free no space.
pub fn offered_for_leftover() -> Action {
    let text = "delete this file; it cannot be put back".to_string();
    Action { verb: Verb::Remove, how: How::Delete, command: Vec::new(), text: Some(text), display: None }
}

/// Something that shows text to the user and asks for a yes or no.
pub trait Prompter {
    fn say(&mut self, text: &str);
    fn confirm(&mut self, question: &str) -> bool;
}

/// An action, checked and ready to show to the user.
#[derive(Clone, Debug)]
pub struct Plan {
    pub verb: Verb,
    pub item: Item,
    pub action: Action,
    /// What the action will change, in plain words.
    pub changes: Vec<String>,
    /// Things the user should know first, such as a running process.
    pub warnings: Vec<String>,
    /// Why muster will not run it. The command is still shown.
    pub blocked: Option<String>,
    /// Where an adoption by mise puts mise's shims folder on PATH, when it is
    /// not there yet: `~/.bashrc`, or "your Windows user PATH".
    pub path_setup: Option<String>,
    /// Content shown for permanent deletion, checked again after confirmation.
    pub fingerprint: Option<[u8; 32]>,
}

impl Plan {
    pub fn can_review_globals(&self) -> bool {
        self.verb == Verb::Remove
            && self.item.install.kind == InstallKind::Nvm
            && self.item.system.kind == SystemKind::Linux
            && self.item.paths.shadowed_by.is_some()
    }

    /// True when the action asks the user nothing while it runs: a manager's
    /// command (npm, mise, uv, cargo), muster's own update, or a move or a
    /// deletion that muster does itself. The screen stays open for these.
    pub fn asks_nothing(&self) -> bool {
        match self.action.how {
            How::MoveAside | How::Delete => true,
            // mise's install asks nothing; winget's may bring up the Windows
            // administrator prompt (UAC) or a source agreement.
            How::Adopt => !AdopterKind::of(&self.action).is_some_and(|kind| kind.adopter().asks_while_running()),
            // nvm-windows switches versions with a link, and Windows may ask
            // for administrator permission (UAC) to make it.
            How::Run => {
                !self.is_winget()
                    && !self.is_nvm_windows()
                    && (self.item.install.kind.manager().is_some() || self.is_own())
            }
            How::Hint => false,
        }
    }

    /// True when the action is a winget upgrade, or a winget uninstall, on
    /// Windows. winget runs on the terminal from the user's normal account,
    /// and Windows asks for administrator permission (UAC) for the installer
    /// itself.
    pub fn is_winget(&self) -> bool {
        let subcommand = match self.verb {
            Verb::Update => "upgrade",
            Verb::Remove => "uninstall",
            Verb::Adopt | Verb::Migrate => return false,
        };
        self.item.system.kind == SystemKind::Windows
            && self.action.how == How::Run
            && self.action.command.first().is_some_and(|program| winget::is_program(program))
            && self.action.command.get(1).is_some_and(|argument| argument == subcommand)
    }

    /// True for a command of nvm-windows.
    pub fn is_nvm_windows(&self) -> bool {
        self.item.install.kind == InstallKind::Nvm && self.item.system.kind == SystemKind::Windows
    }

    /// The command muster runs after the action's own one succeeds: after
    /// `mise unuse`, `mise uninstall` deletes the installed version; after
    /// `nvm install` on Windows, `nvm use` switches to the new version.
    pub fn follow_up(&self) -> Option<Vec<String>> {
        let item = &self.item;
        if self.is_nvm_windows() && self.verb == Verb::Update && self.action.how == How::Run {
            return match self.action.command.as_slice() {
                [program, install, version] if install == "install" => {
                    Some(vec![program.clone(), "use".to_string(), version.clone()])
                }
                _ => None,
            };
        }
        if self.verb != Verb::Remove || item.install.kind != InstallKind::Mise || self.action.how != How::Run {
            return None;
        }
        let (program, tool) = (self.action.command.first()?, item.install.package.as_deref()?);
        mise::uninstall_command(program, tool)
    }

    /// True when the action is muster's own update: `muster self-update`.
    pub fn is_own(&self) -> bool {
        self.verb == Verb::Update
            && self.item.catalog.as_deref() == Some(own::ID)
            && self.action.command.get(1).is_some_and(|argument| argument == own::COMMAND)
    }
}

/// Where the output of a command goes while it runs.
#[derive(Clone, Copy, Debug)]
pub enum Output<'a> {
    /// To the terminal: the command's output and questions are seen as they
    /// are.
    Terminal,
    /// muster keeps it and reports its last lines when the command fails.
    /// Only for a command that asks nothing.
    Kept,
    /// A live view of a manager's output or an interactive updater.
    Popup(&'a crate::system::console::Console),
}

impl Output<'_> {
    fn needs_terminal(self) -> bool {
        matches!(self, Self::Popup(console) if console.needs_terminal())
    }
}

/// The longest a command may run when muster keeps its output.
pub const KEPT_RUN_LIMIT: Duration = Duration::from_secs(30 * 60);

/// The last lines a command printed, for the report of a failure.
fn last_lines(ran: &RunOutput) -> Vec<String> {
    let text = format!("{}\n{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    let lines: Vec<String> = text
        .lines()
        .map(|line| line.chars().filter(|letter| !letter.is_control()).take(200).collect::<String>().trim().to_string())
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(8)..].to_vec()
}

/// Runs a command where `output` says. Returns its exit code, whether it was
/// stopped at the time limit, and its last lines when they were kept.
fn run_command(
    sys: &dyn System,
    program: &str,
    args: &[String],
    output: Output<'_>,
) -> io::Result<(Option<i32>, bool, Vec<String>)> {
    match output {
        Output::Terminal => sys.run_attached(program, args).map(|code| (code, false, Vec::new())),
        Output::Kept | Output::Popup(_) => {
            let request = RunRequest { program, args, time_limit: KEPT_RUN_LIMIT, output_cap: 64 * 1024 };
            let result = if let Output::Popup(console) = output {
                sys.run_live(&request, console)
            } else {
                sys.run_tail(&request)
            };
            result.map(|ran| (ran.code, ran.timed_out, last_lines(&ran)))
        }
    }
}

/// Finds the item the user means: by its full id, or by a catalog id, name or
/// path when that names exactly one row on this system.
pub fn find_item<'a>(items: &'a [Item], wanted: &str) -> Result<&'a Item, String> {
    if let Some(item) = items.iter().find(|item| item.id == wanted) {
        return Ok(item);
    }
    let lower = wanted.to_lowercase();
    let matches: Vec<&Item> = items
        .iter()
        .filter(|item| {
            item.catalog.as_deref() == Some(wanted)
                || item.name.to_lowercase() == lower
                || item.system.kind.same(&item.paths.found, wanted)
        })
        .collect();
    match matches.as_slice() {
        [item] => Ok(item),
        [] => Err(format!("No row is called {wanted:?}. `muster list --json` shows the id of every row.")),
        many => {
            let ids: Vec<String> = many.iter().map(|item| format!("  {}", item.id)).collect();
            Err(format!("{wanted:?} names {} rows. Use one of these ids:\n{}", many.len(), ids.join("\n")))
        }
    }
}

/// Why muster offers nothing for a row.
fn why_not(item: &Item, verb: Verb) -> String {
    let verb = verb.as_str();
    let name = &item.name;
    if item.status.word == StatusWord::Broken {
        return format!("muster offers no {verb} for {name}: {}.", item.status.reason);
    }
    if !item.likely.is_empty() {
        return format!("muster offers no {verb} for {name}: it is not identified ({}).", item.status.reason);
    }
    if item.system.wsl.is_some() && cfg!(windows) {
        return format!("{name} is inside WSL. Run muster there to {verb} it.");
    }
    match (&item.owner, item.kind) {
        (_, Kind::Leftover) if verb == "update" => {
            format!("{name} is an old copy that an update left behind. There is nothing to update.")
        }
        (_, Kind::Leftover) => format!("muster offers no {verb} for {name}: it is a link, not a plain file."),
        (Owner::Manager { name: manager, .. }, _) => {
            format!("muster offers no {verb} for {name}: it is managed by {manager}.")
        }
        (_, Kind::Script) => format!("muster offers no {verb} for {name}: it is your own script."),
        (_, Kind::Unknown) => {
            format!("muster offers no {verb} for {name}: muster does not act on files it has not identified.")
        }
        _ => format!("muster has no way to {verb} this install of {name}."),
    }
}

/// The settings folders of an item that exist. They are named, never touched.
fn settings_of(sys: &dyn System, catalog: &Catalog, dirs: &Dirs, item: &Item) -> Vec<String> {
    let entry = item.catalog.as_deref().and_then(|id| catalog.entry(id));
    entry
        .map(|entry| {
            entry
                .settings
                .iter()
                .filter_map(|folder| dirs.expand(folder))
                .filter(|folder| exists(sys, folder))
                .collect()
        })
        .unwrap_or_default()
}

/// True when npm's answer names this folder. npm prints `***` in place of a
/// part of a path that looks like a secret (a long id, for one), so those
/// parts are matched against whatever the folder has there.
pub fn same_folder(kind: SystemKind, answer: &str, folder: &str) -> bool {
    if !answer.contains("***") {
        return kind.same(answer, folder);
    }
    let plain = |text: &str| match kind {
        SystemKind::Windows => text.replace('/', "\\").to_lowercase(),
        SystemKind::Linux => text.to_string(),
    };
    let folder = kind.key(folder);
    let answer = plain(answer.trim_end_matches(['/', '\\']));
    let pieces: Vec<&str> = answer.split("***").collect();
    let (first, last) = (pieces[0], pieces[pieces.len() - 1]);
    let Some(mut rest) = folder.strip_prefix(first) else { return false };
    for piece in &pieces[1..pieces.len() - 1] {
        match rest.find(piece) {
            Some(at) => rest = &rest[at + piece.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Processes that run from the item's file.
fn running_from(sys: &dyn System, item: &Item) -> Vec<u32> {
    let kind = sys.kind();
    // A text in the form used for comparing on this system.
    let plain = |text: &str| match kind {
        SystemKind::Windows => text.replace('/', "\\").to_lowercase(),
        SystemKind::Linux => text.to_string(),
    };
    // The folder of an npm package: under its prefix, not any folder of that name.
    let package_folder = match (&item.install.prefix, &item.install.package) {
        (Some(prefix), Some(package)) if !prefix.is_empty() => {
            let modules = match kind {
                SystemKind::Windows => "node_modules",
                SystemKind::Linux => "lib/node_modules",
            };
            Some(plain(&kind.join(&kind.join(prefix, modules), package)))
        }
        _ => None,
    };
    sys.processes()
        .into_iter()
        .filter(|process| {
            let from_file = process
                .exe
                .as_ref()
                .is_some_and(|exe| kind.same(exe, &item.paths.real) || kind.same(exe, &item.paths.found));
            let from_package = package_folder
                .as_ref()
                .is_some_and(|folder| process.command_line.iter().any(|part| plain(part).contains(folder.as_str())));
            // An interpreter running the item's file: the file is its first
            // argument. A path further along is only something being named.
            let from_launcher = process
                .command_line
                .get(1)
                .is_some_and(|part| kind.same(part, &item.paths.found) || kind.same(part, &item.paths.real));
            from_file || from_package || from_launcher
        })
        .map(|process| process.pid)
        .collect()
}

/// Checks an action before it is shown: that muster offers it, that the npm
/// on PATH owns the item's folder, that the user can write there, and whether
/// the program is running.
pub fn plan(sys: &dyn System, catalog: &Catalog, dirs: &Dirs, item: &Item, verb: Verb) -> Result<Plan, String> {
    if item.kind == Kind::Skill {
        return Err("Use muster skills show to compare copies. Program actions do not apply to skills.".into());
    }
    if verb == Verb::Adopt {
        return adopt::plan(sys, catalog, dirs, item, None);
    }
    if verb == Verb::Migrate {
        return npm_globals::plan(sys, dirs, item);
    }
    let kind = sys.kind();
    let action = item.action(verb).cloned().ok_or_else(|| why_not(item, verb))?;
    let mut plan = Plan {
        verb,
        item: item.clone(),
        action,
        changes: Vec::new(),
        warnings: Vec::new(),
        blocked: None,
        path_setup: None,
        fingerprint: None,
    };
    let name = &item.name;

    if verb == Verb::Update && item.is_held() {
        plan.blocked = Some(held_message(item));
        return Ok(plan);
    }
    if plan.action.how == How::Hint {
        plan.blocked = plan.action.text.clone();
        return Ok(plan);
    }
    if verb == Verb::Update && item.status.word == StatusWord::Current {
        let version = item.installed.version.as_deref().unwrap_or_default();
        plan.blocked = Some(format!("{name} is current ({version}). There is nothing to update."));
        return Ok(plan);
    }

    let own = plan.is_own();
    // A muster from before `self-update` would only answer with an error.
    if let (true, Some(version)) = (own, item.installed.version.as_deref())
        && !own::updates_itself(version)
    {
        plan.blocked = Some(format!(
            "This muster is {version}, and {} is the first that can update itself. Run the install line again: {}",
            own::FIRST,
            own::INSTALL_PAGE
        ));
        return Ok(plan);
    }
    let settings = settings_of(sys, catalog, dirs, item);
    let target_folder = match (item.install.kind, verb, plan.action.how) {
        (InstallKind::Npm, _, _) => {
            let package = item.install.package.clone().unwrap_or_default();
            let prefix = item.install.prefix.clone().unwrap_or_default();
            plan.changes.push(match verb {
                Verb::Update => format!("npm replaces the package {package} under {prefix}."),
                Verb::Migrate => unreachable!("package migration has its own plan"),
                Verb::Remove | Verb::Adopt => format!("npm removes the package {package} from {prefix}."),
            });
            // The npm on PATH must be the one that owns the item's folder.
            let npm = plan.action.command[0].clone();
            let args = ["prefix".to_string(), "-g".to_string()];
            let request =
                RunRequest { program: &npm, args: &args, time_limit: Duration::from_secs(20), output_cap: 4096 };
            match sys.run(&request) {
                Ok(output) if output.code == Some(0) => {
                    let answer = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !same_folder(kind, &answer, &prefix) {
                        plan.blocked = Some(format!(
                            "The npm on PATH ({npm}) keeps its global packages in {answer}, but {name} is in {prefix}. \
                             Another npm installed it. Run the command with that npm."
                        ));
                    }
                }
                _ => {
                    plan.blocked = Some(format!("muster could not ask {npm} where it keeps its global packages."));
                }
            }
            prefix
        }
        (InstallKind::Sdkman | InstallKind::Nvm | InstallKind::Rustup, _, How::Run) => {
            plan.changes.extend(runtime_changes(item, &plan.action, verb, plan.follow_up()));
            if item.install.kind == InstallKind::Nvm
                && verb == Verb::Remove
                && sys.kind() == SystemKind::Linux
                && let Some(warning) = npm_globals::removal_warning(sys, item)
            {
                plan.warnings.push(warning);
            }
            // The manager's own folder, not the link or the bin folder on PATH.
            runtime_folder(item)
        }
        (InstallKind::Mise | InstallKind::UvTool | InstallKind::Cargo, _, How::Run) => {
            let follow_up = plan.follow_up().map(|command| join_short(&command));
            plan.changes.extend(manager_changes(item, verb, follow_up));
            kind.parent(&item.paths.found).unwrap_or_default()
        }
        (_, _, How::MoveAside) => {
            let Some(folder) = dirs.restore_folder() else {
                return Err("muster does not know where its data folder is on this system.".to_string());
            };
            plan.changes.push(format!("muster moves {} to {folder}. It is not deleted.", item.paths.found));
            plan.changes.push("`muster restore` puts it back.".to_string());
            if !item.paths.also.is_empty() {
                plan.changes.push(format!(
                    "These other names lead to it and will stop working: {}.",
                    item.paths.also.join(", ")
                ));
            }
            kind.parent(&item.paths.found).unwrap_or_default()
        }
        (_, _, How::Delete) => {
            plan.fingerprint = Some(leftover_snapshot(sys, dirs, item)?);
            plan.changes.push(format!(
                "muster deletes this file ({}). It is not moved to the restore folder, so it cannot be put back.",
                human_size(item.file.size)
            ));
            if let Owner::Manager { name: owner, .. } = &item.owner {
                plan.changes.push(format!(
                    "It is an old copy that an update of {owner} left behind. {owner} itself is not touched."
                ));
            }
            kind.parent(&item.paths.found).unwrap_or_default()
        }
        _ if plan.is_winget() => {
            let id = plan.action.command.get(3).map(String::as_str).unwrap_or(name);
            plan.changes.push(match verb {
                Verb::Remove => format!("winget uninstalls {name} ({id})."),
                _ => format!("winget upgrades {name} ({id})."),
            });
            plan.changes.extend(plan.action.text.clone());
            // Windows UAC elevates the installer after the user allows it, so
            // muster does not require write access to Program Files beforehand.
            String::new()
        }
        _ => {
            plan.changes.push(if own {
                format!(
                    "muster downloads its newest release, checks it against SHA256SUMS and replaces {}.",
                    item.paths.real
                )
            } else {
                format!("{name} updates itself. muster only starts it.")
            });
            // What the catalog says about this program's update.
            plan.changes.extend(plan.action.text.clone());
            kind.parent(&item.paths.real).unwrap_or_default()
        }
    };
    if verb == Verb::Remove && !settings.is_empty() {
        plan.changes.push(format!("Settings are left in place: {}.", settings.join(", ")));
    }
    if plan.blocked.is_none() && !target_folder.is_empty() && !sys.can_write(&target_folder) {
        plan.blocked = Some(format!(
            "You cannot write to {target_folder}. muster does not ask for more rights. Run the command yourself with the rights it needs."
        ));
    }
    // muster's own update works while muster runs: the muster that asks is
    // one of the processes. SDKMAN and nvm install each version into its own
    // folder, so updating leaves any running copy untouched.
    let side_by_side = verb == Verb::Update && matches!(item.install.kind, InstallKind::Sdkman | InstallKind::Nvm);
    let pids = if own || side_by_side { Vec::new() } else { running_from(sys, item) };
    if !pids.is_empty() {
        let shown: Vec<String> = pids.iter().take(4).map(u32::to_string).collect();
        let list =
            if pids.len() > 4 { format!("{} and {} more", shown.join(", "), pids.len() - 4) } else { shown.join(", ") };
        let process = if pids.len() == 1 { "process" } else { "processes" };
        let windows = kind == SystemKind::Windows;
        if plan.action.how == How::Delete {
            // The old copy of a program that was updated while it ran.
            let still = format!("A running program still uses this file ({process} {list}).");
            if !windows {
                plan.warnings.push(format!("{still} The disk space is freed when that program ends."));
            } else if plan.blocked.is_none() {
                plan.blocked = Some(format!("{still} Windows cannot delete it until that program is closed."));
            }
        } else {
            let windows = if windows { " On Windows a running program cannot be replaced." } else { "" };
            plan.warnings.push(format!("{name} is running ({process} {list}).{windows} Close it first."));
        }
    }
    Ok(plan)
}

/// Why a held row is not changed, and how to release it.
fn held_message(item: &Item) -> String {
    let reason = item.held.as_ref().and_then(|hold| hold.reason.as_deref()).map(|reason| format!(" ({reason})"));
    let key = item.catalog.as_deref().unwrap_or(&item.name);
    let key = if key.contains(' ') { format!("\"{key}\"") } else { key.to_string() };
    format!(
        "{} is held{}. Unhold it first with `muster unhold {key}` or press h.",
        item.name,
        reason.unwrap_or_default()
    )
}

/// A command as the user would type it.
fn join_short(command: &[String]) -> String {
    let action = Action { verb: Verb::Remove, how: How::Run, command: command.to_vec(), text: None, display: None };
    action.short_command().unwrap_or_default()
}

/// The folder a runtime manager writes to: SDKMAN's folder of the
/// candidate, nvm's folder of versions, rustup's folder.
fn runtime_folder(item: &Item) -> String {
    let kind = item.system.kind;
    let root = item.install.prefix.clone().unwrap_or_default();
    match (item.install.kind, kind) {
        (InstallKind::Sdkman, _) => {
            let candidate = item.install.package.clone().unwrap_or_default();
            kind.join(&kind.join(&root, "candidates"), &candidate)
        }
        (InstallKind::Nvm, SystemKind::Linux) => kind.join(&root, "versions/node"),
        _ => root,
    }
}

/// What SDKMAN, nvm or rustup changes, in plain words.
fn runtime_changes(item: &Item, action: &Action, verb: Verb, follow_up: Option<Vec<String>>) -> Vec<String> {
    let package = item.install.package.as_deref().unwrap_or(&item.name);
    let installed = item.installed.version.as_deref().unwrap_or_default();
    let mut changes = Vec::new();
    match (item.install.kind, verb) {
        (InstallKind::Sdkman, Verb::Update) => {
            let shown = action.short_command().unwrap_or_default();
            changes.push(match shown.strip_prefix("sdk install ") {
                Some(_) => format!(
                    "SDKMAN installs {package} {} and makes it the version in use. {installed} stays installed.",
                    action.command.last().cloned().unwrap_or_default()
                ),
                None => format!("SDKMAN upgrades {package} to its default version and makes it the version in use."),
            });
        }
        (InstallKind::Sdkman, Verb::Remove) => {
            changes.push(format!("SDKMAN uninstalls {package} {installed} from {}.", runtime_folder(item)));
            changes.push(format!("Its commands leave PATH until another {package} version is the default."));
        }
        (InstallKind::Nvm, Verb::Update) => {
            let new = match (item.latest.state, item.latest.version.as_deref()) {
                (LatestState::Read, Some(version)) => version,
                _ => &format!("the newest {} release", item.install.requested.as_deref().unwrap_or("Node.js")),
            };
            match follow_up {
                Some(next) => {
                    let then = join_short(&next);
                    changes.push(format!("nvm installs Node.js {new}, then `{then}` switches to it."));
                    changes.extend(action.text.clone());
                }
                None => {
                    changes.push(format!(
                        "nvm installs Node.js {new} and installs the global npm packages of {installed} into it again. \
                         {installed} stays installed."
                    ));
                    changes.push(format!(
                        "Shells that are open keep {installed}: open a new terminal, or run `nvm use` in them."
                    ));
                }
            }
        }
        (InstallKind::Nvm, Verb::Remove) => {
            changes.push(format!("nvm uninstalls Node.js {installed} and the global npm packages installed for it."));
        }
        (InstallKind::Rustup, Verb::Update) => {
            let root = item.install.prefix.as_deref().unwrap_or_default();
            changes.push(format!("rustup downloads the newest {package} toolchain into {root}."));
            changes.push("A toolchain download can take a few minutes.".to_string());
        }
        _ => {}
    }
    changes
}

/// What a manager's command changes, in plain words.
fn manager_changes(item: &Item, verb: Verb, follow_up: Option<String>) -> Vec<String> {
    let package = item.install.package.clone().unwrap_or_else(|| item.name.clone());
    let folder = item.system.kind.parent(&item.paths.found).unwrap_or_default();
    let mut changes = Vec::new();
    match (item.install.kind, verb) {
        (InstallKind::Mise, Verb::Update) => {
            let allows = match item.install.requested.as_deref() {
                Some(requested) if requested != "latest" => format!(" ({requested})"),
                _ => String::new(),
            };
            changes.push(format!("mise upgrades {package} to the newest version its global config allows{allows}."));
        }
        (InstallKind::Mise, Verb::Remove) => {
            changes.push(format!("mise takes {package} out of its global config."));
            changes.push(match follow_up {
                Some(command) => {
                    format!("Then muster runs `{command}`, which deletes the installed files and the shim.")
                }
                None => "The installed files stay until `mise prune` deletes them.".to_string(),
            });
        }
        (InstallKind::UvTool, Verb::Update) => {
            changes.push(format!("uv upgrades the tool {package} and the commands it put in {folder}."));
        }
        (InstallKind::UvTool, Verb::Remove) => {
            changes.push(format!("uv removes the tool {package} and the commands it put in {folder}."));
        }
        (InstallKind::Cargo, Verb::Update) => {
            changes.push(format!("cargo builds {package} from crates.io again and replaces its commands in {folder}."));
            changes.push("Building a crate can take a few minutes.".to_string());
        }
        (InstallKind::Cargo, Verb::Remove) => {
            changes.push(format!("cargo removes the crate {package} and its commands from {folder}."));
        }
        _ => {}
    }
    changes
}

/// The text shown before the user is asked.
pub fn describe(plan: &Plan) -> String {
    let mut lines = Vec::new();
    let item = &plan.item;
    let version = item.installed.version.as_deref().map(|version| format!(" {version}")).unwrap_or_default();
    lines.push(format!("{} {}{version}", capitalised(plan.verb.as_str()), item.name));
    lines.push(String::new());
    match plan.action.how {
        How::Run | How::Adopt => {
            lines.push(format!("  Command:  {}", plan.action.short_command().unwrap_or_default()));
            // A command run through a shell names what it runs; the shell
            // itself is no help.
            if plan.action.display.is_none() {
                lines.push(format!("  Program:  {}", plan.action.command.first().cloned().unwrap_or_default()));
            }
        }
        How::MoveAside | How::Delete | How::Hint => {}
    }
    if matches!(plan.action.how, How::MoveAside | How::Delete | How::Adopt) {
        lines.push(format!("  File:     {}", item.paths.found));
    }
    for (index, change) in plan.changes.iter().enumerate() {
        lines.push(format!("  {}  {change}", if index == 0 { "Changes:" } else { "        " }));
    }
    for warning in &plan.warnings {
        lines.push(format!("  Warning:  {warning}"));
    }
    if let Some(blocked) = &plan.blocked {
        lines.push(String::new());
        lines.push(blocked.clone());
    }
    lines.join("\n")
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn leftover_snapshot(sys: &dyn System, dirs: &Dirs, item: &Item) -> Result<[u8; 32], String> {
    let path = &item.paths.found;
    let changed = || format!("{path} changed or cannot be verified. Nothing was deleted. Refresh and try again.");
    let (real, info) = crate::system::resolve(sys, path).map_err(|_| changed())?;
    if !is_plain_file(sys, path)
        || !dirs.in_home(path)
        || !dirs.in_home(&real)
        || !sys.kind().same(&real, &item.paths.real)
        || info.size != item.file.size
        || info.modified.map(crate::platform::rfc3339) != item.file.modified
    {
        return Err(changed());
    }
    sys.fingerprint(path).map_err(|_| changed())
}

pub(crate) fn check_offline(options: Options, verb: Verb) -> Result<(), String> {
    if options.offline && matches!(verb, Verb::Update | Verb::Adopt | Verb::Migrate) {
        return Err(format!("Cannot {} in offline mode. Run without --offline.", verb.as_str()));
    }
    Ok(())
}

/// What an action did, read back from the machine.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// A manager action can change many rows, including companion commands.
    pub inventory: crate::model::Report,
    /// The command's exit code. None for a move, or when it ended without one.
    pub exit: Option<i32>,
    pub before: Item,
    /// The item as read again afterwards. None when it is gone.
    pub after: Option<Item>,
    /// Data for the recovery view, only after a successful move.
    pub recovery: Option<Recovery>,
    pub stopped: bool,
    pub verification_error: Option<String>,
    /// One or more lines for the user.
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Recovery {
    pub moved: restore::Moved,
    /// The manager step is separate from restoring the original file.
    pub undo: Option<String>,
}

/// Runs a planned action and reads the item again. The new state comes from
/// that reading, not from the exit code alone. Call only after the user has
/// confirmed. `output` says where the command's output goes.
pub fn carry_out(
    sys: Arc<dyn System>,
    catalog: Arc<Catalog>,
    plan: &Plan,
    options: Options,
    output: Output<'_>,
) -> Result<Outcome, String> {
    check_offline(options, plan.verb)?;
    if let Some(blocked) = &plan.blocked {
        return Err(blocked.clone());
    }
    let dirs = Dirs::read(sys.as_ref());
    let before = plan.item.clone();
    if plan.verb == Verb::Migrate {
        let latest = npm_globals::plan(sys.as_ref(), &dirs, &before)?;
        if latest.action != plan.action || latest.warnings != plan.warnings {
            return Err("The packages or destination changed. Review the migration again.".into());
        }
    }
    let mut exit = None;
    let mut stopped = false;
    let mut recovery = None;
    let mut said = Vec::new();
    let mut lines = Vec::new();
    let command = plan.action.command.clone();
    match plan.action.how {
        // The plan has already been confirmed. Calling the public CLI here
        // would prompt twice and fail in the TUI's detached worker.
        How::Run if plan.is_own() => {
            let current = before.installed.version.as_deref().ok_or("Cannot verify the installed muster version.")?;
            if let Output::Popup(console) = output {
                own::update(sys.as_ref(), &before.paths.real, current, &mut console.clone())?;
            } else {
                own::update(sys.as_ref(), &before.paths.real, current, &mut own::Quiet)?;
            }
            exit = Some(0);
        }
        How::Run => {
            let (program, args) = command.split_first().ok_or("The action has no command.")?;
            match run_command(sys.as_ref(), program, args, output) {
                Ok((code, timed_out, tail)) => {
                    exit = code;
                    stopped = timed_out;
                    said = tail;
                }
                Err(error) => {
                    let message = format!("{program} could not be started: {error}");
                    if !output.needs_terminal() {
                        log::append(sys.as_ref(), &dirs, &log::Entry::new(sys.now(), plan, None, None, Some(&message)));
                    }
                    return Err(message);
                }
            }
            // Only after the first command did its part. Its failure is
            // reported and changes nothing else: mise may have deleted the
            // files already.
            if let (Some(0), false, Some(next)) = (exit, stopped, plan.follow_up())
                && let Some((program, args)) = next.split_first()
            {
                let shown = join_short(&next);
                match run_command(sys.as_ref(), program, args, output) {
                    Ok((Some(0), false, _)) => lines.push(format!("Ran `{shown}` after it.")),
                    Ok((code, timed_out, tail)) => {
                        exit = code;
                        stopped = timed_out;
                        said = tail;
                        lines.push(format!(
                            "`{shown}` ended with exit code {}.{}",
                            code.map_or("none".to_string(), |code| code.to_string()),
                            if plan.verb == Verb::Remove {
                                " The installed files may have been deleted already."
                            } else {
                                ""
                            }
                        ));
                    }
                    Err(error) => {
                        exit = None;
                        lines.push(format!("`{shown}` could not be started: {error}"));
                    }
                }
            }
        }
        How::MoveAside => {
            let moved = restore::move_aside(sys.as_ref(), &dirs, &before).inspect_err(|message| {
                log::append(sys.as_ref(), &dirs, &log::Entry::new(sys.now(), plan, None, None, Some(message)));
            })?;
            lines.push(format!("Moved to {}. `muster restore {}` puts it back.", moved.file, moved.id));
            recovery = Some(Recovery { moved, undo: None });
        }
        How::Delete => {
            let path = &before.paths.found;
            let refused = if before.kind != Kind::Leftover {
                Some(format!("{path} is not a leftover of an update, so muster does not delete it."))
            } else if !is_plain_file(sys.as_ref(), path) {
                Some(format!("{path} is not a plain file, so muster does not delete it."))
            } else if !matches!(leftover_snapshot(sys.as_ref(), &dirs, &before), Ok(hash) if Some(hash) == plan.fingerprint)
            {
                Some(format!("{path} changed or cannot be verified. Nothing was deleted. Refresh and try again."))
            } else {
                sys.remove_file(path).err().map(|error| {
                    let in_use = sys.kind() == SystemKind::Windows && error.kind() == io::ErrorKind::PermissionDenied;
                    let hint = if in_use { " A running program may still use it." } else { "" };
                    format!("{path} could not be deleted: {error}.{hint} Nothing was changed.")
                })
            };
            if let Some(message) = refused {
                log::append(sys.as_ref(), &dirs, &log::Entry::new(sys.now(), plan, None, None, Some(&message)));
                return Err(message);
            }
        }
        How::Hint => return Err(plan.action.text.clone().unwrap_or_default()),
        How::Adopt => return adopt::carry_out(sys, catalog, plan, options, output),
    }

    // An update by nvm on Linux puts the new version in a folder of its own.
    // It goes to the front of PATH, and the row is read from there.
    let moved = match (plan.verb, exit, stopped, plan.action.how) {
        (Verb::Update, Some(0), false, How::Run) => nvm::after_update(sys.as_ref(), &before),
        _ => None,
    };
    if let Output::Popup(console) = output {
        console.refreshing();
    }
    let report = checks::gather(Arc::clone(&sys), Arc::clone(&catalog), options);
    let kind = sys.kind();
    let found_at = moved.clone().unwrap_or_else(|| before.paths.found.clone());
    let after = report
        .items
        .iter()
        .find(|item| {
            item.catalog == before.catalog && item.kind == before.kind && kind.same(&item.paths.found, &found_at)
        })
        .cloned();
    let mut verification_error = None;

    let name = &before.name;
    let was = before.installed.version.clone().unwrap_or_else(|| "an unknown version".to_string());
    let failed = stopped || (plan.action.how == How::Run && exit != Some(0));
    if stopped {
        let minutes = KEPT_RUN_LIMIT.as_secs() / 60;
        lines.push(format!("The command did not end within {minutes} minutes and was stopped."));
    } else if plan.is_winget() && exit == Some(winget::NO_APPLICABLE_UPGRADE) {
        lines.push("winget has no newer version published for this package yet.".to_string());
    } else if failed && lines.is_empty() {
        lines.push(match exit {
            Some(code) => format!("The command ended with exit code {code}."),
            None => "The command stopped without an exit code.".to_string(),
        });
    }
    if failed && !said.is_empty() {
        lines.push("Its last lines:".to_string());
        lines.extend(said.iter().map(|line| format!("  {line}")));
    }
    match (&after, plan.verb) {
        (Some(after), Verb::Update) => {
            let now = after.installed.version.clone().unwrap_or_else(|| "an unknown version".to_string());
            if now == was {
                let outcome = if failed { "is still" } else { "still reports" };
                lines.push(format!("{name} {outcome} {was} ({}).", after.status.word.as_str()));
            } else {
                lines.push(format!("{name}: {was} to {now}. Now {}.", after.status.word.as_str()));
                if plan.is_own() && !matches!(output, Output::Terminal) {
                    lines.push(format!("This window is still muster {was}. Close it and open muster again."));
                }
            }
        }
        (None, Verb::Update) => lines.push(format!("{name} is no longer at {}.", before.paths.found)),
        (Some(_), Verb::Remove) => lines.push(format!("{name} is still at {}.", before.paths.found)),
        (None, Verb::Remove) if plan.action.how == How::Delete => {
            lines.push(format!("{name} was deleted. {} freed.", human_size(before.file.size)));
        }
        (None, Verb::Remove) => {
            lines.push(format!("{name} is no longer at {}.", before.paths.found));
            let settings = settings_of(sys.as_ref(), &catalog, &dirs, &before);
            if !settings.is_empty() {
                lines.push(format!("Its settings were left in place: {}.", settings.join(", ")));
            }
        }
        (_, Verb::Migrate) if !failed => match npm_globals::verify(sys.as_ref(), plan) {
            Ok(summary) => lines.push(summary),
            Err(why) => {
                verification_error = Some(why.clone());
                lines.push(why);
            }
        },
        (_, Verb::Migrate | Verb::Adopt) => {}
    }
    if moved.is_some() {
        lines.push(format!("Shells that are open still use {was}: open a new terminal, or run `nvm use` in them."));
    }
    log::append(
        sys.as_ref(),
        &dirs,
        &log::Entry::new(sys.now(), plan, exit, after.as_ref(), verification_error.as_deref()),
    );
    Ok(Outcome {
        inventory: report,
        exit,
        before,
        after,
        recovery,
        stopped,
        verification_error,
        message: lines.join("\n"),
    })
}

/// The whole of `muster update` or `muster remove` for one row: find it,
/// check, show, ask, run, read again.
pub fn act(
    sys: Arc<dyn System>,
    catalog: Arc<Catalog>,
    wanted: &str,
    verb: Verb,
    options: Options,
    prompter: &mut dyn Prompter,
) -> Result<(), String> {
    check_offline(options, verb)?;
    act_with(sys, catalog, wanted, options, prompter, &|sys, catalog, dirs, item| plan(sys, catalog, dirs, item, verb))
}

/// Works out a plan for a row: `plan`, or `adopt::plan_with` with a version
/// and a manager.
pub(crate) type Planner<'a> = dyn Fn(&dyn System, &Catalog, &Dirs, &Item) -> Result<Plan, String> + 'a;

/// Finds the row, makes its plan, shows it, asks, carries it out and shows
/// the result.
pub(crate) fn act_with(
    sys: Arc<dyn System>,
    catalog: Arc<Catalog>,
    wanted: &str,
    options: Options,
    prompter: &mut dyn Prompter,
    make_plan: &Planner,
) -> Result<(), String> {
    let dirs = Dirs::read(sys.as_ref());
    let report = checks::gather(Arc::clone(&sys), Arc::clone(&catalog), options);
    let item = find_item(&report.items, wanted)?;
    let plan = make_plan(sys.as_ref(), &catalog, &dirs, item)?;
    prompter.say(&describe(&plan));
    if plan.blocked.is_some() {
        return Ok(());
    }
    prompter.say("");
    let question = match plan.action.how {
        How::MoveAside => "Move it?",
        How::Delete => "Delete it?",
        How::Adopt => "Adopt it?",
        _ => "Run this command?",
    };
    if !prompter.confirm(question) {
        prompter.say("Nothing was changed.");
        return Ok(());
    }
    let outcome = carry_out(sys, catalog, &plan, options, Output::Terminal)?;
    prompter.say("");
    prompter.say(&outcome.message);
    Ok(())
}

/// True when the path is a plain file, not a link or a folder.
pub fn is_plain_file(sys: &dyn System, path: &str) -> bool {
    sys.info(path).is_ok_and(|info| info.kind == FileKind::File)
}
