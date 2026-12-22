//! Steps 1 to 5 of finding items: the folders on PATH, the system folders,
//! the executables, the links, and which file shadows which.

use std::collections::{HashMap, HashSet};

use crate::catalog::Catalog;
use crate::model::Note;
use crate::platform::{Dirs, SystemKind};
use crate::system::{BrokenLink, FileInfo, FileKind, System, resolve};

/// One command in one PATH folder.
#[derive(Clone, Debug)]
pub struct Found {
    /// The command name: the file name, without its extension on Windows.
    pub name: String,
    /// The file the system would start.
    pub path: String,
    pub folder: String,
    /// Other files of the same command: launchers beside it, or other names
    /// that lead to the same real file.
    pub also: Vec<String>,
    /// The real file after following links.
    pub real: Result<String, BrokenLink>,
    /// Details of the real file, or of the link when it is broken.
    pub info: FileInfo,
    pub is_link: bool,
    /// An earlier file on PATH with the same name.
    pub shadowed_by: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// Listed row by row.
    Listed,
    /// A system directory. Only verified catalog programs can be listed on Linux.
    System,
    /// A Windows folder seen from Linux. Its files are not Linux programs.
    Foreign,
}

#[derive(Clone, Debug)]
pub struct FirstMatch {
    pub path: String,
    pub zone: Zone,
    index: usize,
}

pub struct Scan {
    pub found: Vec<Found>,
    pub notes: Vec<Note>,
    first: HashMap<String, FirstMatch>,
    foreign: Vec<(usize, String)>,
}

impl Scan {
    /// The file a command name leads to: its first match on the whole PATH.
    pub fn first_match(&self, sys: &dyn System, name: &str) -> Option<FirstMatch> {
        let kind = sys.kind();
        let known = self.first.get(&kind.name_key(name));
        let limit = known.map_or(usize::MAX, |first| first.index);
        for (index, folder) in &self.foreign {
            if *index > limit {
                break;
            }
            let path = kind.join(folder, name);
            if sys.info(&path).is_ok_and(|info| info.kind != FileKind::Folder) {
                return Some(FirstMatch { path, zone: Zone::Foreign, index: *index });
            }
        }
        known.cloned()
    }
}

/// True for a Windows drive seen from inside WSL, such as `/mnt/c/Users`.
fn is_windows_folder(sys: &dyn System, folder: &str) -> bool {
    if sys.kind() != SystemKind::Linux || (sys.env("WSL_DISTRO_NAME").is_none() && sys.env("WSL_INTEROP").is_none()) {
        return false;
    }
    let mut parts = folder.split('/').filter(|part| !part.is_empty());
    parts.next() == Some("mnt")
        && parts.next().is_some_and(|drive| drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic())
}

fn list_of(names: &[String]) -> String {
    names.join(", ")
}

pub fn scan(sys: &dyn System, catalog: &Catalog, dirs: &Dirs) -> Scan {
    let kind = sys.kind();
    let mut notes = Vec::new();
    let mut found: Vec<Found> = Vec::new();
    let mut first: HashMap<String, FirstMatch> = HashMap::new();
    let mut foreign = Vec::new();

    let path_value = sys.env("PATH").unwrap_or_default();
    let written = kind.split_list(&path_value);
    if written.is_empty() {
        notes.push(Note::new("path-empty", "PATH is empty, so muster found nothing."));
    }
    let system_patterns: Vec<String> =
        catalog.system_folders.of(kind).iter().filter_map(|pattern| dirs.expand(pattern)).collect();

    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    let mut repeated = Vec::new();
    let mut system_folders = 0usize;
    let mut system_programs = 0usize;

    for (index, entry) in written.iter().enumerate() {
        if !kind.is_absolute(entry) {
            continue;
        }
        let folder = kind.clean(entry);
        let key = kind.key(&folder);
        let is_foreign = is_windows_folder(sys, &folder);
        if !seen.insert(key) {
            if !is_foreign && !repeated.contains(&folder) {
                repeated.push(folder);
            }
            continue;
        }

        if is_foreign {
            // Not looked into now. A command name is looked up here only when
            // it is asked for, and the Windows system folders never are.
            let is_windows_system = folder.split('/').nth(3).is_some_and(|part| part.eq_ignore_ascii_case("windows"));
            if !is_windows_system {
                foreign.push((index, folder));
            }
            continue;
        }
        let directory = resolve(sys, &folder).ok().filter(|(_, info)| info.kind == FileKind::Folder);
        let Some((real_folder, mut names)) = directory.and_then(|(path, _)| Some((path, sys.list(&folder).ok()?)))
        else {
            missing.push(folder);
            continue;
        };
        names.sort();

        // The commands in this folder, each with its files.
        let mut commands: Vec<(String, Vec<(usize, String)>)> = Vec::new();
        let mut by_name = HashMap::<String, usize>::new();
        let mut filenames = HashMap::new();
        for name in &names {
            if kind == SystemKind::Windows {
                filenames.entry(kind.name_key(name)).or_insert(name);
            }
            let Some((command, rank)) = kind.command_of(name) else { continue };
            let index = by_name.entry(kind.name_key(&command)).or_insert_with(|| {
                commands.push((command, Vec::new()));
                commands.len() - 1
            });
            commands[*index].1.push((rank, name.clone()));
        }
        if kind == SystemKind::Windows {
            for (command, files) in &mut commands {
                // npm's extensionless launcher belongs with its .cmd file.
                if let Some(bare) = filenames.get(&kind.name_key(command)) {
                    files.push((usize::MAX, (*bare).clone()));
                }
                files.sort();
            }
        }

        let is_system = system_patterns.iter().any(|pattern| kind.match_path(pattern, &folder).is_some());
        if is_system {
            system_folders += 1;
            system_programs += commands.len();
            for (command, files) in commands {
                let path = kind.join(&folder, &files[0].1);
                first.entry(kind.name_key(&command)).or_insert(FirstMatch { path, zone: Zone::System, index });
            }
            continue;
        }

        for (command, files) in commands {
            let path = kind.join(&folder, &files[0].1);
            let Ok(own) = sys.info(&path) else { continue };
            let is_link = own.kind == FileKind::Link;
            let (real, info) = if is_link {
                match resolve(sys, &path) {
                    Ok((real, info)) => (Ok(real), info),
                    Err(broken) => (Err(broken), own),
                }
            } else {
                (Ok(kind.join(&real_folder, &files[0].1)), own)
            };
            if real.is_ok() && (info.kind != FileKind::File || !info.executable) {
                continue;
            }
            let key = kind.name_key(&command);
            let shadowed_by = first.get(&key).map(|earlier| earlier.path.clone());
            first.entry(key).or_insert(FirstMatch { path: path.clone(), zone: Zone::Listed, index });
            let also = files[1..].iter().map(|(_, name)| kind.join(&folder, name)).collect();
            found.push(Found { name: command, path, folder: folder.clone(), also, real, info, is_link, shadowed_by });
        }
    }

    // Two names that lead to the same real file are one item. A manager's
    // shims all lead to the manager's one program and each starts another
    // tool, so a shim is never merged with anything.
    let shims = crate::managers::shim_folders(sys, catalog, dirs);
    let is_shim = |item: &Found| shims.iter().any(|pattern| kind.match_path(pattern, &item.folder).is_some());
    let mut merged: Vec<Found> = Vec::new();
    let mut by_target = HashMap::<String, usize>::new();
    for item in found {
        let same = item.real.as_ref().ok().filter(|_| !is_shim(&item)).and_then(|real| {
            let index = *by_target.entry(kind.key(real)).or_insert(merged.len());
            (index < merged.len()).then_some(index)
        });
        match same {
            // The real file is the row; a link beside it is another name for it.
            Some(position)
                if !item.is_link && merged[position].is_link && kind.same(&item.folder, &merged[position].folder) =>
            {
                let link = std::mem::replace(&mut merged[position], item);
                merged[position].also.push(link.path);
                merged[position].also.extend(link.also);
            }
            Some(position) if item.is_link || merged[position].is_link => {
                merged[position].also.push(item.path);
                merged[position].also.extend(item.also);
            }
            _ => merged.push(item),
        }
    }

    if !missing.is_empty() {
        let count = missing.len();
        let (noun, verb) = if count == 1 { ("folder", "does") } else { ("folders", "do") };
        notes
            .push(Note::new("path-missing", format!("{count} {noun} on PATH {verb} not exist: {}", list_of(&missing))));
    }
    if !repeated.is_empty() {
        let count = repeated.len();
        let (noun, verb) = if count == 1 { ("folder", "is") } else { ("folders", "are") };
        notes.push(Note::new(
            "path-duplicate",
            format!("{count} {noun} {verb} on PATH more than once: {}", list_of(&repeated)),
        ));
    }
    if system_folders > 0 {
        notes.push(Note::new(
            "system-folders",
            if kind == SystemKind::Linux {
                format!("{system_folders} system folders contain {system_programs} commands. Only verified catalog programs are listed.")
            } else {
                format!("{system_folders} system folders with {system_programs} programs are counted and not listed.")
            },
        ));
    }
    let windows_folders = written.iter().filter(|entry| is_windows_folder(sys, &kind.clean(entry))).count();
    if windows_folders > 0 {
        notes.push(Note::new(
            "windows-folders",
            format!("{windows_folders} Windows folders are on PATH here. Their files are not Linux programs and are not listed."),
        ));
    }

    Scan { found: merged, notes, first, foreign }
}
