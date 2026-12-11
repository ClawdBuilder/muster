//! winget: the package manager that comes with Windows.
//!
//! muster reads no records of winget. It uses winget in three places, each
//! only with the id the catalog names (`winget = "Helm.Helm"`):
//!
//! *   A program installed for all users is updated with `winget upgrade`.
//! *   A program in one of winget's own folders (its `Links` folder or its
//!     `Packages` folder) is winget's: it is updated with `winget upgrade` and
//!     removed with `winget uninstall`.
//! *   A program copied by hand can be handed to winget with `winget install`
//!     (adopt). winget's copy is then found where winget puts it, started, and
//!     only then is the hand copy moved aside.
//!
//! winget runs from the user's normal account, on the plain terminal. When an
//! installer needs administrator rights, Windows asks for them itself (UAC).

use super::{Adopter, manager_actions};
use crate::catalog::Entry;
use crate::model::Action;
use crate::platform::{Dirs, SystemKind};
use crate::probe::identify::confirms;
use crate::system::{FileKind, System};

/// The id of winget in `catalog/managers.toml`.
pub const ID: &str = "winget";

/// Where to read about winget.
pub const HOMEPAGE: &str = "https://learn.microsoft.com/windows/package-manager/winget/";

/// The file extensions of a program winget puts in place.
const EXTENSIONS: [&str; 2] = [".exe", ".com"];

/// How deep below a package folder muster looks for the program.
const PACKAGE_DEPTH: usize = 3;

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

/// `winget upgrade --id <id> --exact`, as the user types it.
pub fn upgrade_typed(id: &str) -> String {
    format!("winget upgrade --id {id} --exact")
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
    let other = |path: &String| !kind.same(path, hand_copy);
    let confirmed = |path: &String| other(path) && confirms(sys, dirs, entry, path);

    if let Some(found) = links_folder(dirs).and_then(|links| program_in(sys, &links, command)).filter(other) {
        return Some(found);
    }
    let id_key = id.to_lowercase();
    if let Some(packages) = packages_folder(dirs) {
        let found = folders_in(sys, &packages)
            .into_iter()
            .filter(|folder| kind.file_name(folder).to_lowercase().contains(&id_key))
            .find_map(|folder| program_below(sys, &folder, command, PACKAGE_DEPTH).filter(other));
        if found.is_some() {
            return found;
        }
    }
    let path = sys.env("PATH").unwrap_or_default();
    if let Some(found) =
        kind.split_list(&path).iter().find_map(|folder| program_in(sys, folder, command).filter(confirmed))
    {
        return Some(found);
    }
    ["{programfiles}", "{programfiles86}", "{localappdata}", "{localappdata}/Programs"]
        .iter()
        .filter_map(|base| dirs.expand(base))
        .flat_map(|base| folders_in(sys, &base))
        .find_map(|folder| {
            program_in(sys, &folder, command)
                .filter(confirmed)
                .or_else(|| program_in(sys, &kind.join(&folder, "bin"), command).filter(confirmed))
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
