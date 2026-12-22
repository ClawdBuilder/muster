//! Adopt: hand a program copied by hand to a manager.
//!
//! A program that nobody manages (a file copied into `~/.local/bin`, or a
//! link there into a folder of its own) can be taken over by a manager, when
//! the catalog names the program in that manager. muster never guesses a
//! name from a file name, and it never installs a manager.
//!
//! Two managers adopt: winget on Windows (the catalog's `winget` id), and
//! mise on Linux and Windows (the catalog's `mise` tool). On Windows winget
//! is offered first, as the manager that comes with Windows. When both can
//! take a program, both are offered and the user chooses: `--to` on the
//! command line, a chooser on the screen.
//!
//! The steps, each only after the one before it worked:
//!
//! 1. The manager installs the program: `mise use --global <tool>@<version>`
//!    or `winget install --id <id> --exact`. When it fails, nothing else
//!    happens and the hand copy is not touched.
//! 2. muster finds the manager's new copy (mise's shim; for winget its link,
//!    its package folder, or the folder its installer chose) and starts it by
//!    its full path, with the catalog's version arguments. When there is no
//!    such copy, or it does not start, the hand copy is not touched.
//! 3. For mise, when its shims folder is not on PATH yet, muster puts it
//!    there: a line in the shell's startup file on Linux (`~/.bashrc`,
//!    `~/.zshrc` or fish's `config.fish`), the user's Path on Windows, and
//!    this process's PATH, so the rows read next find the shim. When that
//!    fails, the hand copy is not touched.
//! 4. The hand copy goes to muster's restore folder, so `muster restore`
//!    puts it back.
//! 5. muster reads the rows again and logs the action.
//!
//! A mise plan is refused when its shims are not on PATH and muster cannot
//! put them there (no home folder, or a startup file it cannot write).
//! winget runs on the plain terminal, because Windows may ask there for
//! administrator permission (UAC) for the installer. muster itself never asks
//! for more rights.

use std::sync::Arc;
use std::time::Duration;

use super::{
    Outcome, Output, Plan, Prompter, act_with, held_message, log, restore, run_command, running_from, why_not,
};
use crate::catalog::{Catalog, Entry, SpecKind};
use crate::checks::{self, Options};
use crate::managers::{Adopter, AdopterKind, mise, winget};
use crate::model::{Action, How, InstallKind, Item, Kind, Owner, StatusWord, Verb, tidy_version};
use crate::platform::{Dirs, SystemKind, WINDOWS_PROGRAM_EXTENSIONS};
use crate::system::{RunRequest, System, exists};

use super::Offer;

/// The version asked for when none is given.
pub const LATEST: &str = "latest";
/// How long the manager's new copy gets to print its version.
const CHECK_LIMIT: Duration = Duration::from_secs(10);

/// The program of a manager on PATH, as the probe found it.
fn program_of(offer: &Offer, kind: AdopterKind) -> Option<String> {
    match kind {
        AdopterKind::Winget => offer.winget.map(str::to_string),
        AdopterKind::Mise => offer.mise.map(str::to_string),
    }
}

/// The adoptions muster offers for an identified program, when it is one
/// copied by hand into the home folder: one for each manager of this system
/// that the catalog names the program in and that is on PATH, winget first.
/// When none is on PATH, one hint. Nothing is run here.
pub fn offered(offer: &Offer) -> Vec<Action> {
    let by_hand =
        offer.spec.kind == SpecKind::File && offer.spec.update.is_none() && offer.in_home && offer.real_in_home;
    if !by_hand {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let mut named = Vec::new();
    for &kind in AdopterKind::on(offer.kind) {
        let adopter = kind.adopter();
        let Some(package) = adopter.package(offer.entry) else { continue };
        named.push(kind);
        if let Some(program) = program_of(offer, kind) {
            actions.push(Action {
                verb: Verb::Adopt,
                how: How::Adopt,
                command: adopter.install_command(&program, &package, LATEST),
                text: Some(format!(
                    "install {package} with {} and move {} to muster's restore folder",
                    adopter.name(),
                    offer.path
                )),
                display: None,
            });
        }
    }
    if actions.is_empty() && !named.is_empty() {
        actions.push(Action {
            verb: Verb::Adopt,
            how: How::Hint,
            command: Vec::new(),
            text: Some(install_hint(&named, &offer.entry.name, &offer.entry.id)),
            display: None,
        });
    }
    actions
}

/// What to install so that muster can adopt a program, when none of the
/// managers that could take it is on PATH.
fn install_hint(named: &[AdopterKind], name: &str, key: &str) -> String {
    let how = |kind: &AdopterKind| match kind {
        AdopterKind::Winget => format!("winget (App Installer, {})", winget::HOMEPAGE),
        AdopterKind::Mise => format!("mise ({})", mise::Adoption.homepage()),
    };
    match named {
        [AdopterKind::Mise] => format!(
            "Install mise to manage {name} automatically ({}), add its shims folder to PATH, then run: muster adopt \
             {key}",
            mise::Adoption.homepage()
        ),
        _ => {
            let managers: Vec<String> = named.iter().map(how).collect();
            let shims =
                if named.contains(&AdopterKind::Mise) { " (for mise, add its shims folder to PATH)" } else { "" };
            format!(
                "Install {} to manage {name} automatically{shims}, then run: muster adopt {key}",
                managers.join(" or ")
            )
        }
    }
}

/// The row's catalog id, or its name, as the user would type it.
fn key_of(item: &Item) -> String {
    let key = item.catalog.as_deref().unwrap_or(&item.name);
    if key.contains(' ') { format!("\"{key}\"") } else { key.to_string() }
}

/// Why muster offers no adoption for a row.
fn why_not_adopt(catalog: &Catalog, item: &Item) -> String {
    let name = &item.name;
    let plain = matches!(item.kind, Kind::Agent | Kind::Program)
        && item.status.word != StatusWord::Broken
        && item.likely.is_empty()
        && !(item.system.wsl.is_some() && cfg!(windows));
    if !plain {
        return why_not(item, Verb::Adopt);
    }
    let adopters = AdopterKind::on(item.system.kind);
    let entry = item.catalog.as_deref().and_then(|id| catalog.entry(id));
    let named = entry.is_some_and(|entry| adopters.iter().any(|kind| kind.adopter().package(entry).is_some()));
    match &item.owner {
        Owner::Itself => format!("muster offers no adopt for {name}: it updates itself, so it needs no manager."),
        Owner::Npm => format!("muster offers no adopt for {name}: npm already manages it."),
        Owner::Manager { name: owner, .. } => format!("muster offers no adopt for {name}: it is managed by {owner}."),
        Owner::Nobody if !named => {
            let words: Vec<&str> = adopters.iter().map(|kind| kind.adopter().package_word()).collect();
            format!(
                "muster offers no adopt for {name}: the catalog names no {} for it, and muster does not guess one \
                 from the file name.",
                words.join(" or ")
            )
        }
        Owner::Nobody if item.paths.real != item.paths.found => {
            format!("muster offers no adopt for {name}: it is a link to {}, outside your home folder.", item.paths.real)
        }
        _ => why_not(item, Verb::Adopt),
    }
}

/// True for a version the manager is asked for: `latest`, `3`, `3.14.0`.
fn valid_spec(spec: &str) -> bool {
    !spec.is_empty()
        && spec.len() <= 64
        && !spec.starts_with(['-', '.'])
        && spec.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// The command name of a row: its file name, without the extension on
/// Windows.
fn command_name(kind: SystemKind, item: &Item) -> String {
    let file = kind.file_name(&item.paths.found);
    kind.command_of(&file).map_or(file, |(command, _)| command)
}

/// The arguments that make the program print its version, from the catalog.
fn version_args(kind: SystemKind, entry: &Entry) -> Vec<String> {
    entry
        .installs
        .iter()
        .filter(|spec| spec.kind == SpecKind::File && spec.applies_to(kind))
        .find_map(|spec| spec.version_args.clone())
        .unwrap_or_else(|| vec!["--version".to_string()])
}

/// The warnings about the version that will be installed: across a major
/// version, or older than the hand copy. Only for `latest`, and only when
/// both versions read as versions.
fn version_warnings(item: &Item, entry: &Entry, adopter: AdopterKind, spec: &str) -> Vec<String> {
    if spec != LATEST || item.latest.state != crate::model::LatestState::Read {
        return Vec::new();
    }
    let (Some(have), Some(newest)) = (item.installed.version.as_deref(), item.latest.version.as_deref()) else {
        return Vec::new();
    };
    let (have, newest) = (tidy_version(have), tidy_version(newest));
    let (Ok(have_parsed), Ok(newest_parsed)) = (semver::Version::parse(have), semver::Version::parse(newest)) else {
        return Vec::new();
    };
    let key = key_of(item);
    if newest_parsed.major > have_parsed.major {
        let major = have_parsed.major;
        let crosses = format!("This crosses a major version ({have} to {newest}).");
        // winget installs exact versions only; mise can keep to a major one.
        let stay = match adopter {
            AdopterKind::Mise => format!(" To stay on {major}.x instead, run: muster adopt {key} --version {major}"),
            AdopterKind::Winget if AdopterKind::Mise.adopter().package(entry).is_some() => {
                format!(" To stay on {major}.x instead, run: muster adopt {key} --to mise --version {major}")
            }
            AdopterKind::Winget => String::new(),
        };
        return vec![format!("{crosses}{stay}")];
    }
    if have_parsed > newest_parsed {
        return vec![format!(
            "The published version ({newest}) is older than the hand copy ({have}). {} would install {newest}.",
            adopter.name()
        )];
    }
    Vec::new()
}

/// The adoption a row offers through one manager. When the row offers
/// adoption but not through this manager: a hint that says why, or an error
/// when the catalog does not name the program in that manager.
fn action_for(catalog: &Catalog, item: &Item, wanted: AdopterKind) -> Result<Action, String> {
    let adopts: Vec<&Action> = item.actions.iter().filter(|action| action.verb == Verb::Adopt).collect();
    if adopts.is_empty() {
        return Err(why_not_adopt(catalog, item));
    }
    if let Some(found) = adopts.iter().find(|action| AdopterKind::of(action) == Some(wanted)) {
        return Ok((*found).clone());
    }
    let adopter = wanted.adopter();
    let manager = adopter.name();
    let (name, key) = (&item.name, key_of(item));
    let entry = item.catalog.as_deref().and_then(|id| catalog.entry(id));
    if entry.and_then(|entry| adopter.package(entry)).is_none() {
        return Err(format!(
            "muster offers no adopt for {name} with {manager}: the catalog names no {} for it, and muster does not \
             guess one from the file name.",
            adopter.package_word()
        ));
    }
    let shims = if wanted == AdopterKind::Mise { ", add its shims folder to PATH" } else { "" };
    let text = format!(
        "{manager} was not found on PATH. Install {manager} ({}){shims}, then run: muster adopt {key} --to {manager}",
        adopter.homepage()
    );
    Ok(Action { verb: Verb::Adopt, how: How::Hint, command: Vec::new(), text: Some(text), display: None })
}

/// Checks an adoption before it is shown, through the first manager the row
/// offers. See [`plan_with`].
pub fn plan(
    sys: &dyn System,
    catalog: &Catalog,
    dirs: &Dirs,
    item: &Item,
    version: Option<&str>,
) -> Result<Plan, String> {
    plan_with(sys, catalog, dirs, item, version, None)
}

/// Checks an adoption before it is shown: that muster offers it, that the
/// row is still a hand copy in the home folder, that the hand copy's folder
/// can be written, and for mise that its shims are on PATH. `version` is what
/// to install; `latest` when not given. `manager` is `winget` or `mise`; when
/// not given, the first the row offers (winget on Windows when it is on PATH).
pub fn plan_with(
    sys: &dyn System,
    catalog: &Catalog,
    dirs: &Dirs,
    item: &Item,
    version: Option<&str>,
    manager: Option<&str>,
) -> Result<Plan, String> {
    let kind = sys.kind();
    let wanted = match manager {
        None => None,
        Some(name) => {
            let wanted = AdopterKind::named(name)
                .ok_or_else(|| format!("muster does not hand programs to {name:?}. Name winget (Windows) or mise."))?;
            if !AdopterKind::on(kind).contains(&wanted) {
                return Err(format!("{} is only available on Windows.", wanted.name()));
            }
            Some(wanted)
        }
    };
    let action = match wanted {
        Some(wanted) => action_for(catalog, item, wanted)?,
        None => item.action(Verb::Adopt).cloned().ok_or_else(|| why_not_adopt(catalog, item))?,
    };
    let mut plan = Plan {
        verb: Verb::Adopt,
        item: item.clone(),
        action,
        changes: Vec::new(),
        warnings: Vec::new(),
        blocked: None,
        path_setup: None,
        fingerprint: None,
    };
    let name = &item.name;

    if item.is_held() {
        plan.blocked = Some(held_message(item));
        return Ok(plan);
    }
    if plan.action.how == How::Hint {
        plan.blocked = plan.action.text.clone();
        return Ok(plan);
    }
    let chosen = AdopterKind::of(&plan.action).ok_or("The action names no manager muster knows.")?;
    let adopter = chosen.adopter();
    let manager_name = adopter.name();

    // What the probe checked, checked again on the file as it is now.
    let entry = item
        .catalog
        .as_deref()
        .and_then(|id| catalog.entry(id))
        .ok_or_else(|| format!("muster offers no adopt for {name}: its catalog entry is gone."))?;
    let package = adopter.package(entry).ok_or_else(|| why_not_adopt(catalog, item))?;
    let found = &item.paths.found;
    if item.owner != Owner::Nobody || !dirs.in_home(found) {
        return Err(format!("muster offers no adopt for {name}: it is not a hand copy in your home folder."));
    }
    let spec = version.unwrap_or(LATEST).trim();
    if !valid_spec(spec) {
        let examples = match chosen {
            AdopterKind::Mise => "a version such as 3, 3.14 or 3.14.0",
            AdopterKind::Winget => "an exact version such as 3.14.0",
        };
        return Err(format!("{spec:?} is not a version {manager_name} can be asked for. Give {examples}, or latest."));
    }
    let restore_folder =
        dirs.restore_folder().ok_or("muster does not know where its data folder is on this system.")?;
    let Some(program) = plan.action.command.first().cloned() else {
        return Err("The action has no command.".to_string());
    };
    plan.action.command = adopter.install_command(&program, &package, spec);
    let command = command_name(kind, item);
    let folder = kind.parent(found).unwrap_or_default();

    match chosen {
        AdopterKind::Mise => {
            let shims = mise::shims_folder(sys, dirs)
                .ok_or_else(|| format!("muster does not know where {manager_name} keeps its shims on this system."))?;
            let check = version_args(kind, entry).join(" ");
            plan.changes.push(format!("mise installs {package}@{spec} and adds it to its global config."));
            plan.changes.push(format!("muster starts the new shim in {shims} with `{check}` to check that it runs."));
            let path = sys.env("PATH").unwrap_or_default();
            if !kind.split_list(&path).iter().any(|folder| kind.same(folder, &shims)) {
                // Without the shims on PATH, `{command}` would not be found
                // once the hand copy is moved aside: muster puts them there
                // after the shim started, and before the move.
                match kind {
                    SystemKind::Windows => {
                        plan.path_setup = Some("your Windows user PATH".to_string());
                        plan.changes.push("muster adds mise's shims folder to your Windows user PATH.".to_string());
                    }
                    SystemKind::Linux => match mise::profile_target(sys, dirs, &shims) {
                        Some(target) if writable(sys, &target.path) => {
                            plan.changes.push(format!(
                                "muster adds mise's shims folder to {} ({}).",
                                target.display, target.line
                            ));
                            plan.path_setup = Some(target.display);
                        }
                        _ => {
                            plan.blocked = Some(format!(
                                "mise's shims folder ({shims}) is not on PATH, so once the hand copy is moved aside \
                                 `{command}` would not be found. {}",
                                mise::Adoption.path_advice(sys, dirs, &shims)
                            ));
                        }
                    },
                }
            }
            moves(&mut plan, &restore_folder);
        }
        AdopterKind::Winget => {
            let version_note = if spec == LATEST { String::new() } else { format!(" at version {spec}") };
            plan.changes.push(format!(
                "winget installs {package}{version_note} (Windows may ask for administrator permission (UAC))."
            ));
            plan.changes.push("muster checks that winget's new copy starts.".to_string());
            moves(&mut plan, &restore_folder);
            let mise_too = item.actions.iter().any(|action| AdopterKind::of(action) == Some(AdopterKind::Mise));
            if manager.is_none() && mise_too {
                plan.changes.push(format!(
                    "To use mise instead (user-scope, no UAC), run: muster adopt {} --to mise",
                    key_of(item)
                ));
            }
        }
    }
    plan.warnings.extend(version_warnings(item, entry, chosen, spec));

    if plan.blocked.is_none() && !folder.is_empty() && !sys.can_write(&folder) {
        plan.blocked = Some(format!(
            "You cannot write to {folder}, so muster could not move the hand copy aside. muster does not ask for \
             more rights."
        ));
    }

    let pids = running_from(sys, item);
    if !pids.is_empty() {
        let list: Vec<String> = pids.iter().map(u32::to_string).collect();
        let process = if pids.len() == 1 { "process" } else { "processes" };
        plan.warnings.push(format!(
            "{name} is running ({process} {}). It keeps running from the moved file until it ends. Close it first.",
            list.join(", ")
        ));
    }
    Ok(plan)
}

/// The changes every adoption makes after the manager's copy started: the
/// move of the hand copy, what stops working, and what happens on a failure.
fn moves(plan: &mut Plan, restore_folder: &str) {
    let item = &plan.item;
    let found = &item.paths.found;
    let manager = AdopterKind::of(&plan.action).map_or("the manager", AdopterKind::name);
    let mut changes = vec![
        format!("Only then does muster move {found} to {restore_folder}. It is not deleted."),
        "`muster restore` puts it back.".to_string(),
    ];
    if item.paths.real != *found {
        changes.push(format!(
            "{found} is a link to {}. The link is moved; the file it leads to stays where it is.",
            item.paths.real
        ));
    }
    if !item.paths.also.is_empty() {
        changes.push(format!("These other names lead to it and will stop working: {}.", item.paths.also.join(", ")));
    }
    changes.push(format!("If {manager} fails, or its copy does not start, the hand copy is not touched."));
    plan.changes.extend(changes);
}

/// True when the user can write this file: the first folder above it that
/// exists can be written.
fn writable(sys: &dyn System, file: &str) -> bool {
    let kind = sys.kind();
    let mut folder = kind.parent(file);
    while let Some(here) = folder {
        if exists(sys, &here) {
            return sys.can_write(&here);
        }
        folder = kind.parent(&here);
    }
    false
}

/// The manager's launcher for a command in its shims folder: the plain name
/// on Linux, the name with a program extension on Windows.
fn find_shim(sys: &dyn System, shims: &str, command: &str) -> Option<String> {
    let kind = sys.kind();
    let names: Vec<String> = match kind {
        SystemKind::Linux => vec![command.to_string()],
        SystemKind::Windows => WINDOWS_PROGRAM_EXTENSIONS.iter().map(|ext| format!("{command}{ext}")).collect(),
    };
    names.into_iter().map(|name| kind.join(shims, &name)).find(|path| exists(sys, path))
}

/// True when the output names GitHub's refusal of too many requests.
fn rate_limited(lines: &[String]) -> bool {
    lines.iter().any(|line| {
        let line = line.to_lowercase();
        line.contains("403") || line.contains("rate limit")
    })
}

/// Carries out a planned adoption, step by step, and reads the rows again.
/// Call only after the user has confirmed.
pub fn carry_out(
    sys: Arc<dyn System>,
    catalog: Arc<Catalog>,
    plan: &Plan,
    options: Options,
    output: Output<'_>,
) -> Result<Outcome, String> {
    super::check_offline(options, Verb::Adopt)?;
    if let Some(blocked) = &plan.blocked {
        return Err(blocked.clone());
    }
    let kind = sys.kind();
    let dirs = Dirs::read(sys.as_ref());
    let before = plan.item.clone();
    let fail = |message: String| -> Result<Outcome, String> {
        if !output.needs_terminal() {
            log::append(sys.as_ref(), &dirs, &log::Entry::new(sys.now(), plan, None, None, Some(&message)));
        }
        Err(message)
    };
    let Some(chosen) = AdopterKind::of(&plan.action) else {
        return fail("The action names no manager muster knows. Nothing was changed.".to_string());
    };
    let adopter = chosen.adopter();
    let manager = adopter.name();
    let entry = match before.catalog.as_deref().and_then(|id| catalog.entry(id)) {
        Some(entry) => entry,
        None => return fail(format!("The catalog entry of {} is gone. Nothing was changed.", before.name)),
    };
    let Some(package) = adopter.package(entry) else {
        return fail(format!(
            "The catalog names no {} for {}. Nothing was changed.",
            adopter.package_word(),
            before.name
        ));
    };
    let untouched = format!("{} was not touched.", before.paths.found);
    let undo = adopter.undo_command(&package);
    let shown = plan.action.short_command().unwrap_or_default();

    // 1. The manager installs the program.
    let Some((program, args)) = plan.action.command.split_first() else {
        return fail("The action has no command.".to_string());
    };
    match run_command(sys.as_ref(), program, args, output) {
        Err(error) => return fail(format!("{program} could not be started: {error}. {untouched}")),
        Ok((code, timed_out, said)) if timed_out || code != Some(0) => {
            let mut lines = vec![if timed_out {
                let minutes = super::KEPT_RUN_LIMIT.as_secs() / 60;
                format!("`{shown}` did not end within {minutes} minutes and was stopped.")
            } else {
                format!("`{shown}` ended with exit code {}.", code.map_or("none".to_string(), |code| code.to_string()))
            }];
            if !said.is_empty() {
                lines.push("Its last lines:".to_string());
                lines.extend(said.iter().map(|line| format!("  {line}")));
            }
            // mise reads releases from GitHub; winget does not.
            if chosen == AdopterKind::Mise {
                if rate_limited(&said) {
                    lines.push(format!("{} Then try again.", mise::RATE_LIMIT));
                } else if matches!(output, Output::Terminal) {
                    lines.push(
                        "If it reported a GitHub rate limit (403), set GITHUB_TOKEN (e.g. export \
                         GITHUB_TOKEN=$(gh auth token)) and try again."
                            .to_string(),
                    );
                }
            }
            lines.push(untouched);
            return fail(lines.join("\n"));
        }
        Ok(_) => {}
    }

    // 2. The manager's copy must start, by its own path, before the hand
    // copy is moved.
    let command = command_name(kind, &before);
    let new_copy = match chosen {
        AdopterKind::Mise => {
            let shims = mise::shims_folder(sys.as_ref(), &dirs).unwrap_or_default();
            match find_shim(sys.as_ref(), &shims, &command) {
                Some(shim) => shim,
                None => {
                    return fail(format!(
                        "{manager} installed {package}, but its shim for `{command}` is not in {shims}. {untouched} \
                         To undo {manager}'s part, run: {undo}"
                    ));
                }
            }
        }
        AdopterKind::Winget => {
            match winget::find_new_copy(sys.as_ref(), &dirs, entry, &package, &command, &before.paths.found) {
                Some(copy) => copy,
                None => {
                    return fail(format!(
                        "{manager} installed {package}, but muster did not find its copy of `{command}`. \
                         {untouched} To undo {manager}'s part, run: {undo}"
                    ));
                }
            }
        }
    };
    let check = version_args(kind, entry);
    let request = RunRequest { program: &new_copy, args: &check, time_limit: CHECK_LIMIT, output_cap: 4096 };
    let typed = format!("{new_copy} {}", check.join(" "));
    let problem = match sys.run(&request) {
        Ok(ran) if ran.timed_out => Some(format!("`{typed}` did not answer within {} seconds", CHECK_LIMIT.as_secs())),
        Ok(ran) if ran.code == Some(0) => None,
        Ok(ran) => Some(format!(
            "`{typed}` ended with exit code {}",
            ran.code.map_or("none".to_string(), |code| code.to_string())
        )),
        Err(error) => Some(format!("`{typed}` could not be started: {error}")),
    };
    if let Some(problem) = problem {
        return fail(format!(
            "{manager} installed {package}, but its copy did not start: {problem}. {untouched} To undo {manager}'s \
             part, run: {undo}"
        ));
    }

    // 3. mise's shims go on PATH, when they are not there yet, so that
    // `{command}` is still found once the hand copy is moved.
    let mut path_said = None;
    if chosen == AdopterKind::Mise && plan.path_setup.is_some() {
        let shims = mise::shims_folder(sys.as_ref(), &dirs).unwrap_or_default();
        match mise::ensure_shims_on_path(sys.as_ref(), &dirs, &shims) {
            Ok(said) => path_said = Some(said),
            Err(error) => {
                return fail(format!(
                    "{manager} installed {package} and its copy starts, but {error}. {untouched} To undo \
                     {manager}'s part, run: {undo}"
                ));
            }
        }
    }

    // Check again after running the replacement. A launcher that now
    // points back to the hand copy would break as soon as we moved it.
    if chosen == AdopterKind::Winget
        && !matches!(
            crate::system::resolve(sys.as_ref(), &new_copy),
            Ok((real, _)) if !kind.same(&real, &before.paths.real)
        )
    {
        return fail(format!("Could not verify a separate winget installation. {untouched}"));
    }

    // 4. The hand copy goes to the restore folder.
    let moved = match restore::move_aside(sys.as_ref(), &dirs, &before) {
        Ok(moved) => moved,
        Err(error) => {
            return fail(format!(
                "{manager} installed {package} and its copy starts, but the hand copy could not be moved aside: \
                 {error} Both are on PATH now; the one in the earlier folder runs."
            ));
        }
    };

    // 5. The rows as they are now: the manager's row takes the place of the
    // hand copy's.
    if let Output::Popup(console) = output {
        console.refreshing();
    }
    let report = checks::gather(Arc::clone(&sys), Arc::clone(&catalog), options);
    let after = match chosen {
        AdopterKind::Mise => report
            .items
            .iter()
            .filter(|item| item.install.kind == InstallKind::Mise && item.install.package.as_deref() == Some(&package))
            .min_by_key(|item| item.catalog != before.catalog)
            .cloned(),
        AdopterKind::Winget => report
            .items
            .iter()
            .filter(|item| item.catalog == before.catalog && !kind.same(&item.paths.found, &before.paths.found))
            .min_by_key(|item| !kind.same(&item.paths.found, &new_copy))
            .cloned(),
    };
    log::append(sys.as_ref(), &dirs, &log::Entry::new(sys.now(), plan, Some(0), after.as_ref(), None));

    let name = &before.name;
    let mut lines = Vec::new();
    match (&after, chosen) {
        (Some(after), _) => {
            let version = after.installed.version.as_deref().unwrap_or("an unknown version");
            lines.push(format!(
                "{name} is now managed by {manager}: {version} at {} ({}).",
                after.paths.found,
                after.status.word.as_str()
            ));
        }
        (None, AdopterKind::Mise) => lines.push(format!(
            "{manager} installed {package} and its copy starts, but muster did not find its row when it read the \
             rows again."
        )),
        // An installer that added its folder to PATH does so for new
        // terminals; this one still has the old PATH.
        (None, AdopterKind::Winget) => lines.push(format!(
            "{name} was installed by winget at {new_copy}. Open a new terminal so the updated PATH takes effect."
        )),
    }
    lines.extend(path_said);
    lines.push(format!("Moved the hand copy to {}.", moved.file));
    lines.push(format!("To undo: `muster restore {}`, then `{undo}`.", moved.id));
    if kind == SystemKind::Linux {
        lines.push("If your current shell still remembers the old path, run: hash -r".to_string());
    }
    Ok(Outcome { inventory: report, exit: Some(0), before, after, message: lines.join("\n") })
}

/// The whole of `muster adopt` through the first manager the row offers.
/// See [`act_to`].
pub fn act(
    sys: Arc<dyn System>,
    catalog: Arc<Catalog>,
    wanted: &str,
    version: Option<&str>,
    options: Options,
    prompter: &mut dyn Prompter,
) -> Result<(), String> {
    act_to(sys, catalog, wanted, version, None, options, prompter)
}

/// The whole of `muster adopt`: find the row, check, show, ask, run, read
/// again. `version` is what to install; `latest` when not given. `manager`
/// is `winget` or `mise`; the first the row offers when not given.
pub fn act_to(
    sys: Arc<dyn System>,
    catalog: Arc<Catalog>,
    wanted: &str,
    version: Option<&str>,
    manager: Option<&str>,
    options: Options,
    prompter: &mut dyn Prompter,
) -> Result<(), String> {
    super::check_offline(options, Verb::Adopt)?;
    act_with(sys, catalog, wanted, options, prompter, &|sys, catalog, dirs, item| {
        plan_with(sys, catalog, dirs, item, version, manager)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_one_plain_word() {
        for good in ["latest", "3", "3.14", "3.14.0", "1.2.3-rc.1", "lts"] {
            assert!(valid_spec(good), "{good}");
        }
        for bad in ["", "-3", "3 4", "3;rm", "../3", "3@4", &"9".repeat(65)] {
            assert!(!valid_spec(bad), "{bad}");
        }
    }

    #[test]
    fn github_refusals_are_recognised() {
        assert!(rate_limited(&["HTTP status client error (403 Forbidden)".to_string()]));
        assert!(rate_limited(&["API rate limit exceeded".to_string()]));
        assert!(!rate_limited(&["no such tool".to_string()]));
    }

    #[test]
    fn the_hint_names_every_manager_that_could_take_the_program() {
        assert_eq!(
            install_hint(&[AdopterKind::Mise], "Helm", "helm"),
            "Install mise to manage Helm automatically (https://mise.jdx.dev), add its shims folder to PATH, then \
             run: muster adopt helm"
        );
        assert_eq!(
            install_hint(&[AdopterKind::Winget], "Helm", "helm"),
            format!(
                "Install winget (App Installer, {}) to manage Helm automatically, then run: muster adopt helm",
                winget::HOMEPAGE
            )
        );
        assert_eq!(
            install_hint(&[AdopterKind::Winget, AdopterKind::Mise], "Helm", "helm"),
            format!(
                "Install winget (App Installer, {}) or mise (https://mise.jdx.dev) to manage Helm automatically (for \
                 mise, add its shims folder to PATH), then run: muster adopt helm",
                winget::HOMEPAGE
            )
        );
    }

    #[test]
    fn the_manager_of_an_adoption_is_read_from_its_command() {
        let adopt = |command: &[&str]| Action {
            verb: Verb::Adopt,
            how: How::Adopt,
            command: command.iter().map(|part| part.to_string()).collect(),
            text: None,
            display: None,
        };
        let winget = adopt(&[r"C:\Users\sam\AppData\Local\Microsoft\WindowsApps\winget.exe", "install"]);
        assert_eq!(AdopterKind::of(&winget), Some(AdopterKind::Winget));
        assert_eq!(AdopterKind::of(&adopt(&["/home/sam/.local/bin/mise", "use"])), Some(AdopterKind::Mise));
        assert_eq!(AdopterKind::of(&adopt(&[r"C:\tools\MISE.EXE", "use"])), Some(AdopterKind::Mise));
        assert_eq!(AdopterKind::of(&adopt(&["/opt/other", "use"])), Some(AdopterKind::Mise));
        assert_eq!(AdopterKind::of(&adopt(&["/opt/other", "run"])), None);
        assert_eq!(AdopterKind::of(&Action { how: How::Hint, ..winget }), None);
    }
}
