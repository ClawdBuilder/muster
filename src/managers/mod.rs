//! Managers muster acts through: mise, npm, `uv tool` and `cargo install`.
//!
//! A `[[manager]]` entry of the catalog only names folders: a file there is
//! listed as "managed by" the manager and left alone. The adapters here read
//! a manager's own records and claim the files on PATH that it installed. A
//! claimed row gets its installed version from those records, a latest
//! version, and the manager's own update and remove commands.
//!
//! Records are read once per scan. Nothing is run except mise, once, and
//! only when the catalog identifies its file.
//!
//! One file has one owner. mise claims its shims before the catalog is
//! asked, because a shim starts whatever tool mise chose. The others claim
//! only files the catalog did not identify, so an identified agent or
//! program keeps its entry.

use crate::catalog::{Catalog, Entry};
use crate::model::{Action, Evidence, How, Install, Installed, Note, Owner, Verb};
use crate::platform::Dirs;
use crate::probe::LatestJobKind;
use crate::probe::path_scan::{Found, Scan, Zone};
use crate::system::System;

pub mod cargo;
pub mod mise;
pub mod npm;
pub mod uv_tool;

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
    npm: Option<String>,
    /// Remarks about the managers, for the list's notes.
    pub notes: Vec<Note>,
}

impl ManagerInventory {
    /// Reads each manager's records. `mise` is the mise program PATH leads
    /// to, when the catalog identified it; only then is mise run.
    pub fn load(sys: &dyn System, dirs: &Dirs, scan: &Scan, mise: Option<String>) -> ManagerInventory {
        let mut notes = Vec::new();
        let mise = mise::Inventory::load(sys, dirs, mise, &mut notes);
        ManagerInventory {
            mise,
            uv: uv_tool::Inventory::load(sys, dirs, on_path(sys, scan, "uv")),
            cargo: cargo::Inventory::load(sys, dirs, on_path(sys, scan, "cargo")),
            npm: on_path(sys, scan, "npm"),
            notes,
        }
    }

    /// The npm that PATH leads to.
    pub fn npm(&self) -> Option<&str> {
        self.npm.as_deref()
    }

    /// The mise program PATH leads to, when the catalog identified it.
    pub fn mise_program(&self) -> Option<&str> {
        self.mise.as_ref()?.program.as_deref()
    }

    /// A claim that comes before the catalog: a file that mise put on PATH.
    pub fn claim_first<'a>(&self, sys: &dyn System, catalog: &'a Catalog, found: &Found) -> Option<ManagerClaim<'a>> {
        self.mise.as_ref()?.claim(sys, catalog, found)
    }

    /// A claim for a file the catalog did not identify.
    pub fn claim<'a>(&self, sys: &dyn System, found: &Found) -> Option<ManagerClaim<'a>> {
        let cargo = self.cargo.as_ref().and_then(|cargo| cargo.claim(sys, found));
        cargo
            .or_else(|| self.uv.as_ref().and_then(|uv| uv.claim(sys, found)))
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
/// manager's copy starts. mise is the first; another manager joins by
/// answering these questions.
pub trait Adopter: Sync {
    /// The manager's name, as the user types it.
    fn name(&self) -> &'static str;
    /// Where to read how to install the manager.
    fn homepage(&self) -> &'static str;
    /// The manager's name for the program of a catalog entry. Only a name
    /// the catalog gives, never one guessed from a file name.
    fn package(&self, entry: &Entry) -> Option<String>;
    /// The command that installs `package` at `spec`, such as `latest` or `3`.
    fn install_command(&self, program: &str, package: &str, spec: &str) -> Vec<String>;
    /// The folder the manager puts its launchers in. Its copy starts only
    /// when this folder is on PATH.
    fn launcher_folder(&self, sys: &dyn System, dirs: &Dirs) -> Option<String>;
    /// How to put that folder on PATH, in words. The line to copy goes last.
    fn path_advice(&self, sys: &dyn System, dirs: &Dirs, folder: &str) -> String;
    /// The command that undoes the install, as the user would type it.
    fn undo_command(&self, package: &str) -> String;
}

/// The manager muster hands programs to.
pub static ADOPTER: &dyn Adopter = &mise::Adoption;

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
        Action { verb, how: How::Run, command: command.map(str::to_string).collect(), text: None }
    };
    let hint = |verb, args: &[&str]| Action {
        verb,
        how: How::Hint,
        command: Vec::new(),
        text: Some(format!("{name} was not found on PATH. With {name}, the command is: {}", typed(name, args))),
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
