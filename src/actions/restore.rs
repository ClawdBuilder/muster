//! Moving programs aside and back.
//!
//! Removing a hand-copied program moves it to
//! `<data folder>/restore/<time>-<name>/` beside an `origin.toml` that
//! records where it came from. Nothing is deleted.
//!
//! A plain file is moved. So is a link, as a link and never followed, when
//! it and the file it leads to are both inside the home folder: a program
//! unpacked into a folder of its own with a link to it on PATH.

use serde::{Deserialize, Serialize};

use crate::model::Item;
use crate::platform::{Dirs, rfc3339, stamp};
use crate::system::{FileKind, System, exists, resolve};

const ORIGIN: &str = "origin.toml";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Origin {
    /// Where the file was.
    path: String,
    /// Its name inside the restore folder.
    file: String,
    name: String,
    #[serde(default)]
    catalog: Option<String>,
    #[serde(default)]
    version: Option<String>,
    /// When it was moved.
    moved: String,
    /// For a link: where it points, as written in the link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

/// One program that was moved aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// The name of its folder in the restore folder. This is what
    /// `muster restore <entry>` takes.
    pub id: String,
    pub folder: String,
    /// Where the file is now.
    pub file: String,
    /// Where it was and goes back to.
    pub origin: String,
    pub name: String,
    pub catalog: Option<String>,
    pub version: Option<String>,
    pub moved: String,
    /// For a link: where it points, as written in the link.
    pub link: Option<String>,
}

/// What may be moved aside: a plain file, or a link inside the home folder
/// to a file inside it. Returns the link's target for a link.
fn movable(sys: &dyn System, dirs: &Dirs, path: &str) -> Result<Option<String>, String> {
    let refused = || format!("{path} is not a plain file, so muster does not move it.");
    let info = sys.info(path).map_err(|_| refused())?;
    match info.kind {
        FileKind::File => {
            let (real, _) = resolve(sys, path).map_err(|_| refused())?;
            if !dirs.in_home(path) || !dirs.in_home(&real) {
                return Err(format!("{path} is outside your home folder, so muster does not move it."));
            }
            Ok(None)
        }
        FileKind::Link => {
            let (real, real_info) = resolve(sys, path).map_err(|broken| {
                format!("{path} is a broken link ({}: {}), so muster does not move it.", broken.reason, broken.at)
            })?;
            if !dirs.in_home(path) || !dirs.in_home(&real) {
                return Err(format!(
                    "{path} is a link to {real}, outside your home folder, so muster does not move it."
                ));
            }
            if real_info.kind != FileKind::File {
                return Err(format!("{path} is a link to {real}, which is not a file, so muster does not move it."));
            }
            Ok(info.link_target)
        }
        FileKind::Folder | FileKind::Other => Err(refused()),
    }
}

pub fn move_aside(sys: &dyn System, dirs: &Dirs, item: &Item) -> Result<Moved, String> {
    let kind = sys.kind();
    let base = dirs.restore_folder().ok_or("muster does not know where its data folder is on this system.")?;
    let from = item.paths.found.clone();
    let link = movable(sys, dirs, &from)?;
    let file_name = kind.file_name(&from);
    let stem = file_name.split('.').next().filter(|stem| !stem.is_empty()).unwrap_or(&file_name);
    let now = sys.now();
    let mut id = format!("{}-{stem}", stamp(now));
    let mut count = 1;
    while exists(sys, &kind.join(&base, &id)) {
        count += 1;
        id = format!("{}-{stem}-{count}", stamp(now));
    }
    let folder = kind.join(&base, &id);
    let fail = |what: &str, error: std::io::Error| format!("{what}: {error}");
    sys.create_folder(&folder).map_err(|error| fail(&format!("{folder} could not be created"), error))?;

    let origin = Origin {
        path: from.clone(),
        file: file_name.clone(),
        name: item.name.clone(),
        catalog: item.catalog.clone(),
        version: item.installed.version.clone(),
        moved: rfc3339(now),
        link,
    };
    let text = toml::to_string(&origin).map_err(|error| format!("the origin note could not be written: {error}"))?;
    let note = kind.join(&folder, ORIGIN);
    sys.write(&note, text.as_bytes()).map_err(|error| fail(&format!("{note} could not be written"), error))?;

    let to = kind.join(&folder, &file_name);
    if let Err(error) = sys.move_file(&from, &to) {
        // Leave nothing half done.
        let _ = sys.remove_file(&note);
        let _ = sys.remove_empty_folder(&folder);
        return Err(fail(&format!("{from} could not be moved"), error));
    }
    Ok(Moved {
        id,
        folder,
        file: to,
        origin: from,
        name: origin.name,
        catalog: origin.catalog,
        version: origin.version,
        moved: origin.moved,
        link: origin.link,
    })
}

/// Everything in the restore folder, oldest first.
pub fn list(sys: &dyn System, dirs: &Dirs) -> Vec<Moved> {
    let kind = sys.kind();
    let Some(base) = dirs.restore_folder() else { return Vec::new() };
    let mut names = sys.list(&base).unwrap_or_default();
    names.sort();
    names
        .into_iter()
        .filter_map(|id| {
            let folder = kind.join(&base, &id);
            let content = sys.read(&kind.join(&folder, ORIGIN), 64 * 1024).ok()?;
            let origin: Origin = toml::from_str(&String::from_utf8_lossy(&content)).ok()?;
            // The note names a file inside its own folder, never a path.
            if origin.file.contains(['/', '\\']) || origin.file.is_empty() {
                return None;
            }
            Some(Moved {
                id,
                file: kind.join(&folder, &origin.file),
                folder,
                origin: origin.path,
                name: origin.name,
                catalog: origin.catalog,
                version: origin.version,
                moved: origin.moved,
                link: origin.link,
            })
        })
        .collect()
}

/// Finds an entry by its id, or by its name when only one entry has it.
pub fn find<'a>(entries: &'a [Moved], wanted: &str) -> Result<&'a Moved, String> {
    if let Some(entry) = entries.iter().find(|entry| entry.id == wanted) {
        return Ok(entry);
    }
    let lower = wanted.to_lowercase();
    let matches: Vec<&Moved> = entries
        .iter()
        .filter(|entry| entry.name.to_lowercase() == lower || entry.catalog.as_deref() == Some(wanted))
        .collect();
    match matches.as_slice() {
        [entry] => Ok(entry),
        [] => Err(format!("Nothing called {wanted:?} is in the restore folder.")),
        many => Err(format!(
            "{wanted:?} names {} entries. Use one of: {}",
            many.len(),
            many.iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Moves a program back to where it was. Refuses when something is there.
pub fn put_back(sys: &dyn System, moved: &Moved) -> Result<(), String> {
    let kind = sys.kind();
    if exists(sys, &moved.origin) {
        return Err(format!(
            "A file already exists at {}. muster does not overwrite it. Move it away first.",
            moved.origin
        ));
    }
    if !exists(sys, &moved.file) {
        return Err(format!("{} is missing from the restore folder.", moved.file));
    }
    let parent = kind.parent(&moved.origin).unwrap_or_default();
    if !exists(sys, &parent) {
        return Err(format!("The folder {parent} no longer exists. Create it first."));
    }
    sys.move_file(&moved.file, &moved.origin)
        .map_err(|error| format!("{} could not be moved back: {error}", moved.file))?;
    let _ = sys.remove_file(&kind.join(&moved.folder, ORIGIN));
    let _ = sys.remove_empty_folder(&moved.folder);
    Ok(())
}
