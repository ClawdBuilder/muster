//! winget: the package manager that comes with Windows.
//!
//! muster reads no records of winget. It uses winget in four places, each
//! only with the id the catalog names (`winget = "Helm.Helm"`):
//!
//! *   A program installed for all users is updated with `winget upgrade`.
//! *   A program in one of winget's own folders (its `Links` folder or its
//!     `Packages` folder) is winget's: it is updated with `winget upgrade` and
//!     removed with `winget uninstall`.
//! *   A program copied by hand can be handed to winget with `winget install`
//!     (adopt). winget's copy is then found where winget puts it, started, and
//!     only then is the hand copy moved aside.
//! *   A row whose update is `winget upgrade` reads its latest version from
//!     `winget show --versions`: the version winget can install. The
//!     publisher's release page can be ahead of winget's source for days, and
//!     an update offered from it would fail.
//!
//! winget runs from the user's normal account, on the plain terminal. When an
//! installer needs administrator rights, Windows asks for them itself (UAC).

use std::time::Duration;

use super::{Adopter, manager_actions};
use crate::catalog::Entry;
use crate::model::{Action, Evidence, How, Item, Latest, Verb, tidy_version};
use crate::platform::{Dirs, SystemKind};
use crate::probe::identify::confirms;
use crate::probe::path_scan::Scan;
use crate::probe::version::looks_like_version;
use crate::system::{FileKind, RunRequest, System, resolve};

/// The id of winget in `catalog/managers.toml`.
pub const ID: &str = "winget";

/// Where to read about winget.
pub const HOMEPAGE: &str = "https://learn.microsoft.com/windows/package-manager/winget/";

/// The file extensions of a program winget puts in place.
const EXTENSIONS: [&str; 2] = [".exe", ".com"];

/// How deep below a package folder muster looks for the program.
const PACKAGE_DEPTH: usize = 3;

/// The exit code of `winget upgrade` when the source has no version newer
/// than the installed one: `0x8A15002B`, APPINSTALLER_CLI_ERROR_UPDATE_NOT_APPLICABLE.
pub const NO_APPLICABLE_UPGRADE: i32 = 0x8A15002Bu32 as i32;

/// How long `winget show` may take. It may refresh its source first.
const SHOW_LIMIT: Duration = Duration::from_secs(20);

/// How many bytes of `winget show`'s output are kept.
const SHOW_OUTPUT_CAP: usize = 256 * 1024;

/// True for an id winget can be given as one argument: `GitHub.cli`.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with(['-', '.'])
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// The winget id the catalog names for an entry.
pub fn id_of(entry: &Entry) -> Option<&str> {
    entry.winget.as_deref().filter(|id| plain_id(id))
}

/// True for a program file that is winget: `winget` or `winget.exe`, by
/// its name.
pub fn is_program(program: &str) -> bool {
    let name = SystemKind::Windows.file_name(program).to_lowercase();
    name == "winget" || name == "winget.exe"
}

/// The winget program PATH leads to, when it is one of the scan's rows, and
/// its path. The catalog still has to identify it.
pub fn find_program(sys: &dyn System, scan: &Scan) -> Option<(Option<usize>, String)> {
    if sys.kind() != SystemKind::Windows {
        return None;
    }
    let kind = sys.kind();
    let path = super::on_path(sys, scan, "winget")?;
    // A different program linked from the expected location cannot be
    // verified by its path. Windows App Execution Aliases are regular files.
    let (real, info) = resolve(sys, &path).ok()?;
    if info.kind != FileKind::File || !kind.same(&path, &real) {
        return None;
    }
    let index = scan
        .found
        .iter()
        .position(|found| kind.same(&found.path, &path) || found.also.iter().any(|also| kind.same(also, &path)));
    Some((index, path))
}

/// The winget program and the package id of a row whose update is a
/// `winget upgrade --id <id> --exact` that muster runs, on Windows. Such a
/// row's latest version is read from winget. Without winget on PATH the
/// update is a hint, and this is None.
pub fn upgrade_target(item: &Item) -> Option<(String, String)> {
    if item.system.kind != SystemKind::Windows {
        return None;
    }
    let update = item.action(Verb::Update).filter(|action| action.how == How::Run)?;
    match update.command.as_slice() {
        [program, upgrade, id_option, id, exact]
            if is_program(program)
                && upgrade == "upgrade"
                && id_option == "--id"
                && exact == "--exact"
                && plain_id(id) =>
        {
            Some((program.clone(), id.clone()))
        }
        _ => None,
    }
}

/// The newest version `winget show --versions` lists: the first line after
/// the line of dashes under the heading. The heading is in the user's
/// language; the dashes are not. Progress marks winget draws with a bare
/// carriage return count as lines of their own.
fn newest_listed(text: &str) -> Option<String> {
    let mut lines = text.split(['\n', '\r']).map(str::trim);
    lines.by_ref().find(|line| line.len() >= 3 && line.chars().all(|c| c == '-'))?;
    let version = tidy_version(lines.find(|line| !line.is_empty())?);
    looks_like_version(version).then(|| version.to_string())
}

/// Reads the newest version of a package that winget's source lists, with
/// `winget show --id <id> --exact --versions`. That is the version
/// `winget upgrade` would install.
pub fn check_latest(sys: &dyn System, program: &str, id: &str) -> (Latest, Vec<Evidence>) {
    let args: Vec<String> =
        ["show", "--id", id, "--exact", "--versions", "--accept-source-agreements", "--disable-interactivity"]
            .iter()
            .map(|arg| arg.to_string())
            .collect();
    let shown = format!("winget show --id {id} --exact --versions");
    let request = RunRequest { program, args: &args, time_limit: SHOW_LIMIT, output_cap: SHOW_OUTPUT_CAP };
    let output = match sys.run(&request) {
        Ok(output) => output,
        Err(error) => return (Latest::not_checked(format!("`{shown}` could not be started: {error}")), Vec::new()),
    };
    if output.timed_out {
        let reason = format!("`{shown}` did not answer within {} seconds", SHOW_LIMIT.as_secs());
        return (Latest::not_checked(reason), Vec::new());
    }
    let (mut latest, evidence) = match output.code {
        Some(0) => match newest_listed(&String::from_utf8_lossy(&output.stdout)) {
            Some(version) => {
                let evidence = Evidence::new("latest version", version.clone(), format!("`{shown}` lists it first"));
                (Latest::read(version), vec![evidence])
            }
            None => (Latest::cannot_tell(format!("`{shown}` lists no version")), Vec::new()),
        },
        code => {
            let code = code.map_or("no exit code".to_string(), |code| format!("exit code {code}"));
            (Latest::cannot_tell(format!("`{shown}` ended with {code}")), Vec::new())
        }
    };
    latest.source = Some(ID.to_string());
    (latest, evidence)
}

/// `winget uninstall --id <id> --exact`, as the user types it.
pub fn uninstall_typed(id: &str) -> String {
    format!("winget uninstall --id {id} --exact")
}

/// The update and remove of a program in winget's own folders, through
/// winget, or a hint with the command when winget is not on PATH.
pub fn managed_actions(program: Option<&str>, id: &str) -> Vec<Action> {
    manager_actions(program, ID, Some(&["upgrade", "--id", id, "--exact"]), &["uninstall", "--id", id, "--exact"])
}

/// winget's folder of links to portable programs: `%LOCALAPPDATA%\Microsoft\WinGet\Links`.
pub fn links_folder(dirs: &Dirs) -> Option<String> {
    dirs.expand("{localappdata}/Microsoft/WinGet/Links")
}

/// winget's folder of unpacked portable programs.
pub fn packages_folder(dirs: &Dirs) -> Option<String> {
    dirs.expand("{localappdata}/Microsoft/WinGet/Packages")
}

/// The program file of a command in a folder, when there is one.
fn program_in(sys: &dyn System, folder: &str, command: &str) -> Option<String> {
    let kind = sys.kind();
    EXTENSIONS
        .iter()
        .map(|ext| kind.join(folder, &format!("{command}{ext}")))
        .find(|path| sys.info(path).is_ok_and(|info| matches!(info.kind, FileKind::File | FileKind::Link)))
}

/// The folders directly inside a folder, by name.
fn folders_in(sys: &dyn System, folder: &str) -> Vec<String> {
    let kind = sys.kind();
    let mut names = sys.list(folder).unwrap_or_default();
    names.sort_by_key(|name| name.to_lowercase());
    names
        .into_iter()
        .map(|name| kind.join(folder, &name))
        .filter(|path| sys.info(path).is_ok_and(|info| info.kind == FileKind::Folder))
        .collect()
}

/// The program of a command in a folder or the folders below it, down to
/// `depth` levels.
fn program_below(sys: &dyn System, folder: &str, command: &str, depth: usize) -> Option<String> {
    program_in(sys, folder, command).or_else(|| {
        if depth == 0 {
            return None;
        }
        folders_in(sys, folder).iter().find_map(|inner| program_below(sys, inner, command, depth - 1))
    })
}

/// Finds the copy of a command that `winget install --id <id>` put in place,
/// other than the hand copy at `hand_copy`. In this order:
///
/// 1. winget's `Links` folder, where a portable program is linked.
/// 2. A folder of winget's `Packages` folder whose name holds the id.
/// 3. A folder on PATH, when the catalog confirms the file.
/// 4. A folder directly inside Program Files, Program Files (x86), the local
///    application data folder or its `Programs` folder, or the `bin` folder
///    of one, when the catalog confirms the file.
pub fn find_new_copy(
    sys: &dyn System,
    dirs: &Dirs,
    entry: &Entry,
    id: &str,
    command: &str,
    hand_copy: &str,
) -> Option<String> {
    let kind = sys.kind();
    if kind != SystemKind::Windows {
        return None;
    }
    let original = kind.clean(hand_copy);
    let (original_real, _) = resolve(sys, &original).ok()?;
    // Resolve both sides before comparing: a link in winget's Links folder
    // can point back at the hand copy, directly or through a parent link.
    let other = |path: &String| -> Option<String> {
        let (real, info) = resolve(sys, path).ok()?;
        if info.kind != FileKind::File {
            return None;
        }
        let hand = kind.same(path, &original)
            || kind.same(path, &original_real)
            || kind.same(&real, &original)
            || kind.same(&real, &original_real);
        (!hand).then(|| path.clone())
    };
    let confirmed = |path: &String| -> Option<String> {
        let found = other(path)?;
        confirms(sys, dirs, entry, &found).then_some(found)
    };

    if let Some(found) =
        links_folder(dirs).and_then(|links| program_in(sys, &links, command)).and_then(|path| other(&path))
    {
        return Some(found);
    }
    let id_key = id.to_lowercase();
    if let Some(packages) = packages_folder(dirs) {
        let found = folders_in(sys, &packages)
            .into_iter()
            .filter(|folder| kind.file_name(folder).to_lowercase().contains(&id_key))
            .find_map(|folder| program_below(sys, &folder, command, PACKAGE_DEPTH).and_then(|path| other(&path)));
        if found.is_some() {
            return found;
        }
    }
    let path = sys.env("PATH").unwrap_or_default();
    if let Some(found) = kind
        .split_list(&path)
        .iter()
        .find_map(|folder| program_in(sys, folder, command).and_then(|path| confirmed(&path)))
    {
        return Some(found);
    }
    ["{programfiles}", "{programfiles86}", "{localappdata}", "{localappdata}/Programs"]
        .iter()
        .filter_map(|base| dirs.expand(base))
        .flat_map(|base| folders_in(sys, &base))
        .find_map(|folder| {
            program_in(sys, &folder, command)
                .and_then(|path| confirmed(&path))
                .or_else(|| program_in(sys, &kind.join(&folder, "bin"), command).and_then(|path| confirmed(&path)))
        })
}

/// winget as the manager that takes over programs copied by hand:
/// `winget install --id <id> --exact` installs the program the way its
/// publisher packaged it, and Windows asks for administrator permission when
/// the installer needs it.
pub struct Adoption;

impl Adopter for Adoption {
    fn name(&self) -> &'static str {
        "winget"
    }

    fn homepage(&self) -> &'static str {
        HOMEPAGE
    }

    fn summary(&self) -> &'static str {
        "official Windows manager (UAC prompt)"
    }

    fn package_word(&self) -> &'static str {
        "winget id"
    }

    fn package(&self, entry: &Entry) -> Option<String> {
        id_of(entry).map(str::to_string)
    }

    fn install_command(&self, program: &str, package: &str, spec: &str) -> Vec<String> {
        let mut command: Vec<String> =
            [program, "install", "--id", package, "--exact"].iter().map(|part| part.to_string()).collect();
        if spec != crate::actions::adopt::LATEST {
            command.extend(["--version".to_string(), spec.to_string()]);
        }
        command
    }

    fn undo_command(&self, package: &str) -> String {
        uninstall_typed(package)
    }

    fn asks_while_running(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LatestState;

    #[test]
    fn an_id_is_one_plain_word() {
        for good in ["GitHub.cli", "Helm.Helm", "BurntSushi.ripgrep.MSVC", "Kubernetes.kubectl"] {
            assert!(plain_id(good), "{good}");
        }
        for bad in ["", "-x", ".x", "a b", "a;b", "a/b"] {
            assert!(!plain_id(bad), "{bad}");
        }
    }

    #[test]
    fn the_exit_code_of_no_applicable_upgrade_is_winget_s() {
        assert_eq!(NO_APPLICABLE_UPGRADE, -1978335189);
        assert_eq!(NO_APPLICABLE_UPGRADE as u32, 0x8A15002B);
    }

    #[test]
    fn the_newest_version_is_the_first_below_the_dashes_in_any_language() {
        let english = "Found GitHub CLI [GitHub.cli]\r\nVersion\r\n-------\r\n2.106.1\r\n2.106.0\r\n2.105.0\r\n";
        assert_eq!(newest_listed(english).as_deref(), Some("2.106.1"));
        // A German heading, progress marks before it, a blank line after the dashes.
        let german = "   - \r   \\ \r\rGefunden GitHub CLI [GitHub.cli]\nVersion\n-------\n\n v2.106.1 \n2.106.0\n";
        assert_eq!(newest_listed(german).as_deref(), Some("2.106.1"));
        assert_eq!(newest_listed("Version\n--\n2.106.1\n"), None, "two dashes are not the separator");
        assert_eq!(newest_listed("No package found matching input criteria.\n"), None);
        assert_eq!(newest_listed("Version\n-------\n"), None);
        assert_eq!(newest_listed("Version\n-------\nnot a version\n"), None);
    }

    fn row_updated_by(kind: SystemKind, command: &[&str], how: How) -> Item {
        let mut item: Item = serde_json::from_value(serde_json::json!({
            "id": "windows:program:gh:C:\\Program Files\\GitHub CLI\\gh.exe",
            "kind": "program",
            "name": "GitHub CLI",
            "system": { "kind": "windows", "wsl": null },
            "paths": { "found": "", "real": "", "also": [], "shadowed_by": null },
        }))
        .expect("an item");
        item.system.kind = kind;
        item.actions = vec![Action {
            verb: Verb::Update,
            how,
            command: command.iter().map(|part| part.to_string()).collect(),
            text: None,
            display: None,
        }];
        item
    }

    #[test]
    fn only_a_runnable_winget_upgrade_on_windows_is_an_upgrade_target() {
        let winget = r"C:\Users\sam\AppData\Local\Microsoft\WindowsApps\winget.exe";
        let upgrade = [winget, "upgrade", "--id", "GitHub.cli", "--exact"];
        assert_eq!(
            upgrade_target(&row_updated_by(SystemKind::Windows, &upgrade, How::Run)),
            Some((winget.to_string(), "GitHub.cli".to_string()))
        );
        assert_eq!(upgrade_target(&row_updated_by(SystemKind::Windows, &upgrade, How::Hint)), None);
        assert_eq!(upgrade_target(&row_updated_by(SystemKind::Linux, &upgrade, How::Run)), None);
        let others: [&[&str]; 4] = [
            &[winget, "upgrade", "--id", "GitHub.cli"],
            &[winget, "install", "--id", "GitHub.cli", "--exact"],
            &[winget, "upgrade", "--id", "-x", "--exact"],
            &[r"C:\Program Files\GitHub CLI\gh.exe", "upgrade", "--id", "GitHub.cli", "--exact"],
        ];
        for command in others {
            assert_eq!(upgrade_target(&row_updated_by(SystemKind::Windows, command, How::Run)), None, "{command:?}");
        }
    }

    #[test]
    fn the_latest_version_is_read_from_winget_show() {
        use crate::system::fake::{FakeRun, FakeSystem};
        let winget = r"C:\Users\sam\AppData\Local\Microsoft\WindowsApps\winget.exe";
        let args = [
            "show",
            "--id",
            "GitHub.cli",
            "--exact",
            "--versions",
            "--accept-source-agreements",
            "--disable-interactivity",
        ];
        let run = |stdout: &str, exit: i32, times_out: bool| FakeRun {
            program: winget.to_string(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            stdout: stdout.to_string(),
            exit,
            times_out,
            ..FakeRun::default()
        };
        let check = |run: Option<FakeRun>| {
            let mut sys = FakeSystem::new(SystemKind::Windows);
            if let Some(run) = run {
                sys.add_run(run);
            }
            check_latest(&sys, winget, "GitHub.cli")
        };

        let (latest, evidence) = check(Some(run("Version\n-------\n2.106.1\n2.106.0\n", 0, false)));
        assert_eq!((latest.state, latest.version.as_deref()), (LatestState::Read, Some("2.106.1")));
        assert_eq!(latest.source.as_deref(), Some("winget"));
        assert_eq!(
            evidence,
            [Evidence::new(
                "latest version",
                "2.106.1",
                "`winget show --id GitHub.cli --exact --versions` lists it first"
            )]
        );

        let (latest, evidence) = check(Some(run("", 0x8A150014u32 as i32, false)));
        assert_eq!(latest.state, LatestState::CannotTell);
        assert_eq!(
            latest.reason.as_deref(),
            Some("`winget show --id GitHub.cli --exact --versions` ended with exit code -1978335212")
        );
        assert!(evidence.is_empty());

        let (latest, _) = check(Some(run("Version\n-------\n", 0, false)));
        assert_eq!(latest.state, LatestState::CannotTell);

        let (latest, _) = check(Some(run("", 0, true)));
        assert_eq!(latest.state, LatestState::NotChecked);
        assert_eq!(
            latest.reason.as_deref(),
            Some("`winget show --id GitHub.cli --exact --versions` did not answer within 20 seconds")
        );

        let (latest, _) = check(None);
        assert_eq!(latest.state, LatestState::NotChecked);
        assert_eq!(latest.source, None);
    }

    #[test]
    fn a_version_other_than_latest_is_asked_for_exactly() {
        let adoption = Adoption;
        assert_eq!(
            adoption.install_command("winget", "Helm.Helm", "latest"),
            ["winget", "install", "--id", "Helm.Helm", "--exact"]
        );
        assert_eq!(
            adoption.install_command("winget", "Helm.Helm", "3.14.0"),
            ["winget", "install", "--id", "Helm.Helm", "--exact", "--version", "3.14.0"]
        );
        assert_eq!(adoption.undo_command("Helm.Helm"), "winget uninstall --id Helm.Helm --exact");
    }
}
