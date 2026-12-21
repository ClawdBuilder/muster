//! Managers muster acts through: mise, npm, `uv tool`, `cargo install`,
//! SDKMAN, nvm, rustup, and winget on Windows.
//!
//! A `[[manager]]` entry of the catalog only names folders: a file there is
//! listed as "managed by" the manager and left alone. The adapters here read
//! a manager's own records and claim the files on PATH that it installed. A
//! claimed row gets its installed version from those records, a latest
//! version, and the manager's own update and remove commands.
//!
//! Records are read once per scan. Nothing is run except mise, once, and
//! only when the catalog identifies its file. SDKMAN, nvm and rustup are
//! read from their folders: the names of version folders, links and
//! settings files.
//!
//! One file has one owner. mise claims its shims before the catalog is
//! asked, because a shim starts whatever tool mise chose. The others claim
//! only files the catalog did not identify, so an identified agent or
//! program keeps its entry.

use crate::catalog::{Catalog, Entry};
use crate::model::{Action, Evidence, How, Install, Installed, Note, Owner, Verb};
use crate::platform::{Dirs, SystemKind};
use crate::probe::LatestJobKind;
use crate::probe::path_scan::{Found, Scan, Zone};
use crate::system::{FileKind, System};

pub mod cargo;
pub mod mise;
pub mod npm;
pub mod nvm;
pub mod rustup;
pub mod sdkman;
pub mod uv_tool;
pub mod winget;

/// Where the latest version of a claimed row is read.
#[derive(Clone, Debug)]
pub enum LatestSource {
    /// A job of its own.
    Job(LatestJobKind),
    /// One call to mise, with mise's other tools.
    Mise(mise::Tool),
    /// Nobody publishes one.
    None,
}

/// What a manager says about one file on PATH.
#[derive(Clone, Debug)]
pub struct ManagerClaim<'a> {
    /// The same for every file of one install: the manager, the package and
    /// where it is installed. Of several files, one is the row and the others
    /// come with it.
    pub group: String,
    /// The command that is the install's own: the one that gets the row.
    pub main: String,
    /// The row's name when no catalog entry gives one, such as "Java" or
    /// "Node.js". The row's id keeps the command's name.
    pub display_name: Option<String>,
    /// A catalog entry whose name, kind and settings the row takes.
    pub entry: Option<&'a Entry>,
    pub owner: Owner,
    pub install: Install,
    pub installed: Installed,
    pub evidence: Vec<Evidence>,
    pub latest: LatestSource,
    pub actions: Vec<Action>,
    /// For a file the manager owns and muster reads nothing about: what the
    /// row is, in words.
    pub passive: Option<String>,
}

impl ManagerClaim<'_> {
    /// A claim that only says who owns the file.
    fn passive(owner: Owner, found: &Found, reason: String) -> ManagerClaim<'static> {
        ManagerClaim {
            group: found.path.clone(),
            main: found.name.clone(),
            display_name: None,
            entry: None,
            owner,
            install: Install::default(),
            installed: Installed::none(),
            evidence: Vec::new(),
            latest: LatestSource::None,
            actions: Vec::new(),
            passive: Some(reason),
        }
    }
}

/// What every manager adapter read, once per scan.
pub struct ManagerInventory {
    mise: Option<mise::Inventory>,
    uv: Option<uv_tool::Inventory>,
    cargo: Option<cargo::Inventory>,
    rustup: Option<rustup::Inventory>,
    sdkman: Option<sdkman::Inventory>,
    nvm: Option<nvm::Inventory>,
    npm: Option<String>,
    /// The winget that PATH leads to on Windows, for system-wide installs
    /// whose catalog entry names a winget id.
    winget: Option<String>,
    /// Remarks about the managers, for the list's notes.
    pub notes: Vec<Note>,
}

impl ManagerInventory {
    /// Reads each manager's records. `mise` is the mise program PATH leads
    /// to, when the catalog identified it; only then is mise run.
    pub fn load(
        sys: &dyn System,
        dirs: &Dirs,
        scan: &Scan,
        mise: Option<String>,
        winget: Option<String>,
    ) -> ManagerInventory {
        let mut notes = Vec::new();
        let mise = mise::Inventory::load(sys, dirs, mise, &mut notes);
        ManagerInventory {
            mise,
            uv: uv_tool::Inventory::load(sys, dirs, on_path(sys, scan, "uv")),
            cargo: cargo::Inventory::load(sys, dirs, on_path(sys, scan, "cargo")),
            rustup: rustup::Inventory::load(sys, dirs),
            sdkman: sdkman::Inventory::load(sys, dirs, scan),
            nvm: nvm::Inventory::load(sys, dirs, scan),
            npm: on_path(sys, scan, "npm"),
            winget,
            notes,
        }
    }

    /// The npm that PATH leads to.
    pub fn npm(&self) -> Option<&str> {
        self.npm.as_deref()
    }

    /// The winget that PATH leads to on Windows.
    pub fn winget(&self) -> Option<&str> {
        self.winget.as_deref()
    }

    /// The mise program PATH leads to, when the catalog identified it.
    pub fn mise_program(&self) -> Option<&str> {
        self.mise.as_ref()?.program.as_deref()
    }

    /// A claim that comes before the catalog: a file that mise put on PATH.
    pub fn claim_first<'a>(&self, sys: &dyn System, catalog: &'a Catalog, found: &Found) -> Option<ManagerClaim<'a>> {
        self.mise.as_ref()?.claim(sys, catalog, found)
    }

    /// Installation records determine ownership even for a catalog match. cargo comes before
    /// rustup, so that a crate `cargo install` put in cargo's folder stays
    /// cargo's, and nvm before npm, so that Node.js's own commands are not
    /// read as npm packages.
    pub fn claim<'a>(&self, sys: &dyn System, catalog: &'a Catalog, found: &Found) -> Option<ManagerClaim<'a>> {
        let cargo = self.cargo.as_ref().and_then(|cargo| cargo.claim(sys, found));
        cargo
            .or_else(|| self.rustup.as_ref().and_then(|rustup| rustup.claim(sys, found)))
            .or_else(|| self.uv.as_ref().and_then(|uv| uv.claim(sys, catalog, found)))
            .or_else(|| self.sdkman.as_ref().and_then(|sdkman| sdkman.claim(sys, found)))
            .or_else(|| self.nvm.as_ref().and_then(|nvm| nvm.claim(sys, found)))
            .or_else(|| npm::claim(sys, self.npm.as_deref(), found))
    }

    /// The call that reads the latest versions of these mise tools. `tools`
    /// pairs each row's id with its tool.
    pub fn mise_batch(&self, tools: Vec<(String, mise::Tool)>) -> Option<mise::LatestBatch> {
        let program = self.mise.as_ref()?.program.clone()?;
        (!tools.is_empty()).then(|| mise::LatestBatch {
            program,
            tools: tools
                .into_iter()
                .map(|(id, tool)| mise::BatchTool {
                    id,
                    tool: tool.name,
                    version: tool.version,
                    requested: tool.requested,
                })
                .collect(),
        })
    }
}

/// A manager that can take over a program copied by hand: it installs the
/// same program as its own, and muster moves the hand copy aside once the
/// manager's copy starts. How the new copy is found differs: mise starts it
/// through a shim, winget through a link or the folder its installer chose.
/// That part lives with each adoption in `actions::adopt`.
pub trait Adopter: Sync {
    /// The manager's name, as the user types it after `--to`.
    fn name(&self) -> &'static str;
    /// Where to read how to install the manager.
    fn homepage(&self) -> &'static str;
    /// What sets the manager apart, in a few words, for the chooser.
    fn summary(&self) -> &'static str;
    /// What the catalog names for it, in words: "mise tool", "winget id".
    fn package_word(&self) -> &'static str;
    /// The manager's name for the program of a catalog entry. Only a name
    /// the catalog gives, never one guessed from a file name.
    fn package(&self, entry: &Entry) -> Option<String>;
    /// The command that installs `package` at `spec`, such as `latest` or `3`.
    fn install_command(&self, program: &str, package: &str, spec: &str) -> Vec<String>;
    /// The command that undoes the install, as the user would type it.
    fn undo_command(&self, package: &str) -> String;
    /// True when the install can ask the user something while it runs, such
    /// as the Windows administrator prompt (UAC). It then runs on the plain
    /// terminal, where its questions are seen.
    fn asks_while_running(&self) -> bool;
}

/// The managers muster hands programs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdopterKind {
    /// The package manager that comes with Windows.
    Winget,
    Mise,
}

impl AdopterKind {
    /// The adopters of a system, in the order they are offered: winget, the
    /// manager built into Windows, then mise. On Linux only mise.
    pub fn on(kind: SystemKind) -> &'static [AdopterKind] {
        match kind {
            SystemKind::Windows => &[AdopterKind::Winget, AdopterKind::Mise],
            SystemKind::Linux => &[AdopterKind::Mise],
        }
    }

    /// The adopter the user names: `winget` or `mise`.
    pub fn named(name: &str) -> Option<AdopterKind> {
        match name.trim().to_lowercase().as_str() {
            "winget" => Some(AdopterKind::Winget),
            "mise" => Some(AdopterKind::Mise),
            _ => None,
        }
    }

    pub fn adopter(self) -> &'static dyn Adopter {
        match self {
            AdopterKind::Winget => &winget::Adoption,
            AdopterKind::Mise => &mise::Adoption,
        }
    }

    pub fn name(self) -> &'static str {
        self.adopter().name()
    }

    /// The adopter whose command an adoption runs: read from the name of the
    /// command's program, else from its first argument.
    pub fn of(action: &Action) -> Option<AdopterKind> {
        if action.how != How::Adopt {
            return None;
        }
        let (program, args) = action.command.split_first()?;
        let name = program.rsplit(['\\', '/']).next().unwrap_or(program).to_lowercase();
        let stem = [".exe", ".com", ".cmd", ".bat"].iter().find_map(|ext| name.strip_suffix(ext)).unwrap_or(&name);
        match (stem, args.first().map(String::as_str)) {
            ("winget", _) => Some(AdopterKind::Winget),
            ("mise", _) => Some(AdopterKind::Mise),
            (_, Some("install")) => Some(AdopterKind::Winget),
            (_, Some("use")) => Some(AdopterKind::Mise),
            _ => None,
        }
    }
}

/// True for a value that is safe to pass to a manager as one argument:
/// letters, digits, `.`, `_`, `+` and `-`, not starting with `-`. A
/// manager's script gets its values as arguments, never in its text; this is
/// a second guard.
pub fn is_safe_token(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value.len() <= 128
        && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// The bash that runs a manager's shell function (`sdk`, `nvm`): the one
/// PATH leads to, else `/usr/bin/bash` or `/bin/bash`.
pub fn find_bash(sys: &dyn System, scan: &Scan) -> Option<String> {
    on_path(sys, scan, "bash").or_else(|| {
        ["/usr/bin/bash", "/bin/bash"]
            .into_iter()
            .find(|path| sys.info(path).is_ok_and(|info| info.kind != FileKind::Folder))
            .map(str::to_string)
    })
}

/// The program PATH leads to for a command, unless it is a Windows file seen
/// from WSL.
pub fn on_path(sys: &dyn System, scan: &Scan, command: &str) -> Option<String> {
    scan.first_match(sys, command).filter(|first| first.zone != Zone::Foreign).map(|first| first.path)
}

/// The folders of shims: a manager's folder whose programs all lead to the
/// manager's one program. Two of them are never one item.
pub fn shim_folders(sys: &dyn System, catalog: &Catalog, dirs: &Dirs) -> Vec<String> {
    let kind = sys.kind();
    let mut folders: Vec<String> = catalog
        .managers
        .iter()
        .flat_map(|manager| manager.folders.of(kind))
        .filter_map(|pattern| dirs.expand(pattern))
        .filter(|folder| kind.file_name(folder) == "shims")
        .collect();
    folders.extend(mise::shims_folder(sys, dirs));
    folders
}

/// A command as the user would type it, for a hint: the program's name and
/// the arguments.
fn typed(program: &str, args: &[&str]) -> String {
    std::iter::once(program).chain(args.iter().copied()).collect::<Vec<_>>().join(" ")
}

/// The update and remove a manager offers through its own program, or a
/// hint with the command when the program is not on PATH.
fn manager_actions(program: Option<&str>, name: &str, update: Option<&[&str]>, remove: &[&str]) -> Vec<Action> {
    let run = |verb, args: &[&str]| {
        let command = std::iter::once(program.unwrap_or_default()).chain(args.iter().copied());
        Action { verb, how: How::Run, command: command.map(str::to_string).collect(), text: None, display: None }
    };
    let hint = |verb, args: &[&str]| Action {
        verb,
        how: How::Hint,
        command: Vec::new(),
        text: Some(format!("{name} was not found on PATH. With {name}, the command is: {}", typed(name, args))),
        display: None,
    };
    let mut actions = Vec::new();
    match program {
        Some(_) => {
            actions.extend(update.map(|args| run(Verb::Update, args)));
            actions.push(run(Verb::Remove, remove));
        }
        None => actions.push(match update {
            Some(args) => hint(Verb::Update, args),
            None => hint(Verb::Remove, remove),
        }),
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_safe_token_is_one_plain_argument() {
        for safe in ["java", "21.0.13.1+2-tem", "v26.15.0", "lts", "1.100.1", "jod", "kotlin_2"] {
            assert!(is_safe_token(safe), "{safe}");
        }
        for unsafe_value in ["", "-rf", "--lts", "21 22", "a;b", "$(id)", "`id`", "a/b", "x\ny", "~", "a\"b"] {
            assert!(!is_safe_token(unsafe_value), "{unsafe_value:?}");
        }
        assert!(!is_safe_token(&"9".repeat(129)));
    }
}
