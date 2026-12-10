//! Adopt: hand a program copied by hand to a manager.
//!
//! A program that nobody manages (a file copied into `~/.local/bin`, or a
//! link there into a folder of its own) can be taken over by mise, when the
//! catalog names the program's mise tool. muster never guesses the tool from
//! a file name, and it never installs mise.
//!
//! The steps, each only after the one before it worked:
//!
//! 1. `mise use --global <tool>@<version>` installs the tool. When it fails,
//!    nothing else happens and the hand copy is not touched.
//! 2. muster starts mise's new shim by its full path, with the catalog's
//!    version arguments. When the shim is missing or does not start, the hand
//!    copy is not touched.
//! 3. The hand copy goes to muster's restore folder, so `muster restore`
//!    puts it back.
//! 4. muster reads the rows again and logs the action.
//!
//! Before any of that, the plan refuses when mise's shims folder is not on
//! PATH: moving the hand copy aside would leave the command not found.

use std::sync::Arc;
use std::time::Duration;

use super::{
    Outcome, Output, Plan, Prompter, act_with, held_message, log, restore, run_command, running_from, why_not,
};
use crate::catalog::{Catalog, Entry, SpecKind};
use crate::checks::{self, Options};
use crate::managers::ADOPTER;
use crate::model::{Action, How, InstallKind, Item, Kind, Owner, StatusWord, Verb, tidy_version};
use crate::platform::{Dirs, SystemKind, WINDOWS_PROGRAM_EXTENSIONS};
use crate::system::{RunRequest, System, exists};

use super::Offer;

/// The version asked for when none is given.
pub const LATEST: &str = "latest";
/// How long the manager's new copy gets to print its version.
const CHECK_LIMIT: Duration = Duration::from_secs(10);

/// The adoption muster offers for an identified program, when it is one
/// copied by hand into the home folder and the catalog names its tool in the
/// manager. Without the manager on PATH it is a hint. Nothing is run here.
pub fn offered(offer: &Offer) -> Option<Action> {
    let by_hand =
        offer.spec.kind == SpecKind::File && offer.spec.update.is_none() && offer.in_home && offer.real_in_home;
    if !by_hand {
        return None;
    }
    let package = ADOPTER.package(offer.entry)?;
    let manager = ADOPTER.name();
    Some(match offer.mise {
        Some(program) => Action {
            verb: Verb::Adopt,
            how: How::Adopt,
            command: ADOPTER.install_command(program, &package, LATEST),
            text: Some(format!("install {package} with {manager} and move {} to muster's restore folder", offer.path)),
        },
        None => Action {
            verb: Verb::Adopt,
            how: How::Hint,
            command: Vec::new(),
            text: Some(format!(
                "Install {manager} to manage {} automatically ({}), add its shims folder to PATH, then run: \
                 muster adopt {}",
                offer.entry.name,
                ADOPTER.homepage(),
                offer.entry.id
            )),
        },
    })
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
    let manager = ADOPTER.name();
    let entry = item.catalog.as_deref().and_then(|id| catalog.entry(id));
    match &item.owner {
        Owner::Itself => format!("muster offers no adopt for {name}: it updates itself, so it needs no manager."),
        Owner::Npm => format!("muster offers no adopt for {name}: npm already manages it."),
        Owner::Manager { name: owner, .. } => format!("muster offers no adopt for {name}: it is managed by {owner}."),
        Owner::Nobody if entry.and_then(|entry| ADOPTER.package(entry)).is_none() => format!(
            "muster offers no adopt for {name}: the catalog names no {manager} tool for it, and muster does not \
             guess one from the file name."
        ),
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
fn version_warnings(item: &Item, spec: &str) -> Vec<String> {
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
    let key = item.catalog.as_deref().unwrap_or(&item.name);
    if newest_parsed.major > have_parsed.major {
        let major = have_parsed.major;
        return vec![format!(
            "This crosses a major version ({have} to {newest}). To stay on {major}.x instead, run: muster adopt \
             {key} --version {major}"
        )];
    }
    if have_parsed > newest_parsed {
        return vec![format!(
            "The published version ({newest}) is older than the hand copy ({have}). {} would install {newest}.",
            ADOPTER.name()
        )];
    }
    Vec::new()
}

/// Checks an adoption before it is shown: that muster offers it, that the
/// row is still a hand copy in the home folder, that the manager's shims are
/// on PATH, and that the hand copy's folder can be written. `version` is what
/// to install; `latest` when not given.
pub fn plan(
    sys: &dyn System,
    catalog: &Catalog,
    dirs: &Dirs,
    item: &Item,
    version: Option<&str>,
) -> Result<Plan, String> {
    let kind = sys.kind();
    let action = item.action(Verb::Adopt).cloned().ok_or_else(|| why_not_adopt(catalog, item))?;
    let mut plan = Plan {
        verb: Verb::Adopt,
        item: item.clone(),
        action,
        changes: Vec::new(),
        warnings: Vec::new(),
        blocked: None,
    };
    let name = &item.name;
    let manager = ADOPTER.name();

    if item.is_held() {
        plan.blocked = Some(held_message(item));
        return Ok(plan);
    }
    if plan.action.how == How::Hint {
        plan.blocked = plan.action.text.clone();
        return Ok(plan);
    }

    // What the probe checked, checked again on the file as it is now.
    let entry = item
        .catalog
        .as_deref()
        .and_then(|id| catalog.entry(id))
        .ok_or_else(|| format!("muster offers no adopt for {name}: its catalog entry is gone."))?;
    let package = ADOPTER.package(entry).ok_or_else(|| why_not_adopt(catalog, item))?;
    let found = &item.paths.found;
    if item.owner != Owner::Nobody || !dirs.in_home(found) {
        return Err(format!("muster offers no adopt for {name}: it is not a hand copy in your home folder."));
    }
    let spec = version.unwrap_or(LATEST).trim();
    if !valid_spec(spec) {
        return Err(format!(
            "{spec:?} is not a version {manager} can be asked for. Give a version such as 3, 3.14 or 3.14.0, or \
             latest."
        ));
    }
    let restore_folder =
        dirs.restore_folder().ok_or("muster does not know where its data folder is on this system.")?;
    let Some(program) = plan.action.command.first().cloned() else {
        return Err("The action has no command.".to_string());
    };
    plan.action.command = ADOPTER.install_command(&program, &package, spec);
    let shims = ADOPTER
        .launcher_folder(sys, dirs)
        .ok_or_else(|| format!("muster does not know where {manager} keeps its shims on this system."))?;
    let command = command_name(kind, item);
    let check = version_args(kind, entry).join(" ");

    plan.changes.push(format!("{manager} installs {package}@{spec} and adds it to its global config."));
    plan.changes.push(format!("muster starts the new shim in {shims} with `{check}` to check that it runs."));
    plan.changes.push(format!("Only then does muster move {found} to {restore_folder}. It is not deleted."));
    plan.changes.push("`muster restore` puts it back.".to_string());
    if item.paths.real != *found {
        plan.changes.push(format!(
            "{found} is a link to {}. The link is moved; the file it leads to stays where it is.",
            item.paths.real
        ));
    }
    if !item.paths.also.is_empty() {
        plan.changes
            .push(format!("These other names lead to it and will stop working: {}.", item.paths.also.join(", ")));
    }
    plan.changes.push(format!("If {manager} fails, or its copy does not start, the hand copy is not touched."));
    plan.warnings.extend(version_warnings(item, spec));

    let path = sys.env("PATH").unwrap_or_default();
    let on_path = kind.split_list(&path).iter().any(|folder| kind.same(folder, &shims));
    let folder = kind.parent(found).unwrap_or_default();
    if !on_path {
        plan.blocked = Some(format!(
            "{manager}'s shims folder ({shims}) is not on PATH, so once the hand copy is moved aside `{command}` \
             would not be found. {}",
            ADOPTER.path_advice(sys, dirs, &shims)
        ));
    } else if !folder.is_empty() && !sys.can_write(&folder) {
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
    output: Output,
) -> Result<Outcome, String> {
    if let Some(blocked) = &plan.blocked {
        return Err(blocked.clone());
    }
    let kind = sys.kind();
    let dirs = Dirs::read(sys.as_ref());
    let before = plan.item.clone();
    let manager = ADOPTER.name();
    let fail = |message: String| -> Result<Outcome, String> {
        log::append(sys.as_ref(), &dirs, &log::Entry::new(sys.now(), plan, None, None, Some(&message)));
        Err(message)
    };
    let entry = match before.catalog.as_deref().and_then(|id| catalog.entry(id)) {
        Some(entry) => entry,
        None => return fail(format!("The catalog entry of {} is gone. Nothing was changed.", before.name)),
    };
    let Some(package) = ADOPTER.package(entry) else {
        return fail(format!("The catalog names no {manager} tool for {}. Nothing was changed.", before.name));
    };
    let untouched = format!("{} was not touched.", before.paths.found);
    let undo = ADOPTER.undo_command(&package);
    let shown = plan.action.short_command().unwrap_or_default();

    // 1. The manager installs the tool.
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
            if rate_limited(&said) {
                lines.push(format!("{} Then try again.", crate::managers::mise::RATE_LIMIT));
            } else if output == Output::Terminal {
                lines.push(
                    "If it reported a GitHub rate limit (403), set GITHUB_TOKEN (e.g. export GITHUB_TOKEN=$(gh auth \
                     token)) and try again."
                        .to_string(),
                );
            }
            lines.push(untouched);
            return fail(lines.join("\n"));
        }
        Ok(_) => {}
    }

    // 2. The manager's copy must start, by its own path, before the hand
    // copy is moved.
    let command = command_name(kind, &before);
    let shims = ADOPTER.launcher_folder(sys.as_ref(), &dirs).unwrap_or_default();
    let Some(shim) = find_shim(sys.as_ref(), &shims, &command) else {
        return fail(format!(
            "{manager} installed {package}, but its shim for `{command}` is not in {shims}. {untouched} To undo \
             {manager}'s part, run: {undo}"
        ));
    };
    let check = version_args(kind, entry);
    let request = RunRequest { program: &shim, args: &check, time_limit: CHECK_LIMIT, output_cap: 4096 };
    let typed = format!("{shim} {}", check.join(" "));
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

    // 3. The hand copy goes to the restore folder.
    let moved = match restore::move_aside(sys.as_ref(), &dirs, &before) {
        Ok(moved) => moved,
        Err(error) => {
            return fail(format!(
                "{manager} installed {package} and its copy starts, but the hand copy could not be moved aside: \
                 {error} Both are on PATH now; the one in the earlier folder runs."
            ));
        }
    };

    // 4. The rows as they are now: the manager's row takes the place of the
    // hand copy's.
    let report = checks::gather(Arc::clone(&sys), Arc::clone(&catalog), options);
    let after = report
        .items
        .iter()
        .filter(|item| item.install.kind == InstallKind::Mise && item.install.package.as_deref() == Some(&package))
        .min_by_key(|item| item.catalog != before.catalog)
        .cloned();
    log::append(sys.as_ref(), &dirs, &log::Entry::new(sys.now(), plan, Some(0), after.as_ref(), None));

    let name = &before.name;
    let mut lines = Vec::new();
    match &after {
        Some(after) => {
            let version = after.installed.version.as_deref().unwrap_or("an unknown version");
            lines.push(format!(
                "{name} is now managed by {manager}: {version} at {} ({}).",
                after.paths.found,
                after.status.word.as_str()
            ));
        }
        None => lines.push(format!(
            "{manager} installed {package} and its copy starts, but muster did not find its row when it read the \
             rows again."
        )),
    }
    lines.push(format!("Moved the hand copy to {}.", moved.file));
    lines.push(format!("To undo: `muster restore {}`, then `{undo}`.", moved.id));
    if kind == SystemKind::Linux {
        lines.push("If your current shell still remembers the old path, run: hash -r".to_string());
    }
    Ok(Outcome { exit: Some(0), before, after, message: lines.join("\n") })
}

/// The whole of `muster adopt`: find the row, check, show, ask, run, read
/// again. `version` is what to install; `latest` when not given.
pub fn act(
    sys: Arc<dyn System>,
    catalog: Arc<Catalog>,
    wanted: &str,
    version: Option<&str>,
    options: Options,
    prompter: &mut dyn Prompter,
) -> Result<(), String> {
    act_with(sys, catalog, wanted, options, prompter, &|sys, catalog, dirs, item| {
        plan(sys, catalog, dirs, item, version)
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
}
