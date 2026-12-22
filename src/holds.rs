//! Holds: rows the user keeps at their version.
//!
//! A program that must match a server (Concourse fly, kubectl) or that the
//! user keeps on one major version would otherwise show "update available"
//! for good. A held row is still read in full, so its latest version stays
//! in sight, but it is shown quietly and muster does not offer to update it.
//!
//! Holds are kept in `<settings folder>/holds.toml`, one `[[hold]]` per row,
//! by the row's id. A hold stays when its row is gone, so it can still be
//! released.

use serde::{Deserialize, Serialize};

use crate::model::{Hold, Item, Note, StatusWord};
use crate::platform::{Dirs, SystemKind, rfc3339};
use crate::system::System;

/// The format of `holds.toml` this muster reads and writes.
pub const FORMAT: i64 = 1;
/// The most muster reads of `holds.toml`.
const FILE_CAP: usize = 1024 * 1024;
/// The longest reason muster keeps.
const REASON_CAP: usize = 200;

/// One held row, as `holds.toml` keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldEntry {
    /// The row's id.
    pub id: String,
    /// The row's name when it was held.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
}

impl HoldEntry {
    /// The parts of the id: its system, its catalog id or command name, and
    /// the path that was found on PATH.
    fn parts(&self) -> Option<(SystemKind, &str, &str)> {
        let mut parts = self.id.splitn(4, ':');
        let system = match parts.next()? {
            "windows" => SystemKind::Windows,
            "linux" => SystemKind::Linux,
            _ => return None,
        };
        let (_kind, key, path) = (parts.next()?, parts.next()?, parts.next()?);
        Some((system, key, path))
    }

    /// The catalog id or command name of the row.
    pub fn key(&self) -> &str {
        self.parts().map_or(self.name.as_str(), |(_, key, _)| key)
    }

    /// The path that was found on PATH.
    pub fn path(&self) -> Option<&str> {
        self.parts().map(|(_, _, path)| path)
    }

    fn hold(&self) -> Hold {
        Hold { reason: self.reason.clone(), version: self.version.clone(), since: self.since.clone() }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct HoldsFile {
    format: i64,
    #[serde(default, rename = "hold")]
    holds: Vec<HoldEntry>,
}

const HEADING: &str = "# Rows muster keeps at their version. `muster unhold <id>` releases one.\n\n";

/// The holds in `holds.toml`. No file means no holds.
pub fn read(sys: &dyn System, dirs: &Dirs) -> Result<Vec<HoldEntry>, String> {
    let Some(path) = dirs.holds_file() else { return Ok(Vec::new()) };
    let content = match sys.read(&path, FILE_CAP + 1) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{path} could not be read: {error}")),
    };
    if content.len() > FILE_CAP {
        return Err(format!("{path} is larger than 1 MB"));
    }
    let text = String::from_utf8(content).map_err(|_| format!("{path} is not UTF-8 text"))?;
    let file: HoldsFile =
        toml::from_str(&text).map_err(|error| format!("{path} is not valid: {}", error.message().trim()))?;
    if file.format != FORMAT {
        return Err(format!("{path} has format {}, and this muster reads format {FORMAT}", file.format));
    }
    Ok(file.holds)
}

/// Writes `holds.toml`. Returns its path.
pub fn write(sys: &dyn System, dirs: &Dirs, holds: &[HoldEntry]) -> Result<String, String> {
    let (Some(folder), Some(path)) = (&dirs.settings, dirs.holds_file()) else {
        return Err("muster does not know where its settings folder is on this system.".to_string());
    };
    let file = HoldsFile { format: FORMAT, holds: holds.to_vec() };
    let text = toml::to_string(&file).map_err(|error| format!("the holds could not be written: {error}"))?;
    sys.create_folder(folder).map_err(|error| format!("{folder} could not be created: {error}"))?;
    sys.write(&path, format!("{HEADING}{text}").as_bytes())
        .map_err(|error| format!("{path} could not be written: {error}"))?;
    Ok(path)
}

/// Marks the held rows. A file that cannot be read holds nothing, and a note
/// says why.
pub fn mark(sys: &dyn System, dirs: &Dirs, items: &mut [Item], notes: &mut Vec<Note>) {
    match read(sys, dirs) {
        Ok(holds) => apply(items, &holds),
        Err(reason) => notes.push(Note::new("holds-unreadable", format!("{reason}. No row is held."))),
    }
}

/// Puts each hold on the row with its id.
pub fn apply(items: &mut [Item], holds: &[HoldEntry]) {
    for item in items {
        item.held = holds.iter().find(|entry| entry.id == item.id).map(HoldEntry::hold);
    }
}

/// A reason as the user typed it, checked: one line of text.
pub fn clean_reason(reason: Option<&str>) -> Result<Option<String>, String> {
    let Some(reason) = reason.map(str::trim).filter(|reason| !reason.is_empty()) else { return Ok(None) };
    if reason.chars().any(char::is_control) {
        return Err("The reason must be one line of text.".to_string());
    }
    if reason.chars().count() > REASON_CAP {
        return Err(format!("The reason must be at most {REASON_CAP} characters."));
    }
    Ok(Some(reason.to_string()))
}

/// Holds a row at its installed version, or changes the reason of a hold.
/// Returns the hold as written.
pub fn add(sys: &dyn System, dirs: &Dirs, item: &Item, reason: Option<&str>) -> Result<HoldEntry, String> {
    if item.kind == crate::model::Kind::Skill {
        return Err("Skills are read-only. There is no version to hold.".into());
    }
    if item.status.word == StatusWord::NoVersion {
        return Err(format!("{} has no version, so there is nothing to hold.", item.name));
    }
    let reason = clean_reason(reason)?;
    let mut holds = read(sys, dirs)?;
    let entry = HoldEntry {
        id: item.id.clone(),
        name: item.name.clone(),
        version: item.installed.version.clone(),
        reason,
        since: Some(rfc3339(sys.now())),
    };
    match holds.iter_mut().find(|known| known.id == entry.id) {
        Some(known) => *known = entry.clone(),
        None => holds.push(entry.clone()),
    }
    write(sys, dirs, &holds)?;
    Ok(entry)
}

/// Finds a hold by the row's id, or by its catalog id, name or path when that
/// names one hold. The row does not have to exist any more.
pub fn find<'a>(holds: &'a [HoldEntry], wanted: &str) -> Result<&'a HoldEntry, String> {
    if let Some(entry) = holds.iter().find(|entry| entry.id == wanted) {
        return Ok(entry);
    }
    let lower = wanted.to_lowercase();
    let matches: Vec<&HoldEntry> = holds
        .iter()
        .filter(|entry| {
            let by_path = entry.parts().is_some_and(|(system, _, path)| system.same(path, wanted));
            entry.key() == wanted || entry.name.to_lowercase() == lower || by_path
        })
        .collect();
    match matches.as_slice() {
        [entry] => Ok(entry),
        [] => Err(format!("No hold is called {wanted:?}. `muster holds` lists them.")),
        many => {
            let ids: Vec<String> = many.iter().map(|entry| format!("  {}", entry.id)).collect();
            Err(format!("{wanted:?} names {} holds. Use one of these ids:\n{}", many.len(), ids.join("\n")))
        }
    }
}

/// Releases a hold. Returns the hold that was released.
pub fn release(sys: &dyn System, dirs: &Dirs, wanted: &str) -> Result<HoldEntry, String> {
    let mut holds = read(sys, dirs)?;
    let entry = find(&holds, wanted)?.clone();
    holds.retain(|known| known.id != entry.id);
    write(sys, dirs, &holds)?;
    Ok(entry)
}

/// The hold in words: the version, the date and the reason.
pub fn describe(hold: &Hold) -> String {
    let mut text = String::from("held");
    if let Some(version) = &hold.version {
        text.push_str(&format!(" at {version}"));
    }
    if let Some(since) = &hold.since {
        text.push_str(&format!(" since {}", &since[..since.len().min(10)]));
    }
    if let Some(reason) = &hold.reason {
        text.push_str(&format!(": {reason}"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str) -> HoldEntry {
        HoldEntry { id: id.to_string(), name: name.to_string(), version: None, reason: None, since: None }
    }

    #[test]
    fn a_hold_is_found_by_id_key_name_or_path() {
        let holds = [
            entry(r"windows:program:helm:C:\Users\sam\tools\helm.exe", "Helm"),
            entry("linux:program:concourse-fly:/home/sam/.local/bin/fly", "Concourse fly"),
        ];
        assert_eq!(find(&holds, "concourse-fly").map(|entry| entry.name.as_str()), Ok("Concourse fly"));
        assert_eq!(find(&holds, "helm").map(|entry| entry.name.as_str()), Ok("Helm"));
        assert_eq!(find(&holds, "concourse fly").map(|entry| entry.name.as_str()), Ok("Concourse fly"));
        assert_eq!(find(&holds, r"c:\users\sam\TOOLS\helm.exe").map(|entry| entry.name.as_str()), Ok("Helm"));
        assert_eq!(holds[1].path(), Some("/home/sam/.local/bin/fly"));
        assert!(find(&holds, "kubectl").is_err());
    }

    #[test]
    fn a_reason_is_one_short_line() {
        assert_eq!(clean_reason(Some("  matches the server ")), Ok(Some("matches the server".to_string())));
        assert_eq!(clean_reason(Some("   ")), Ok(None));
        assert!(clean_reason(Some("one\ntwo")).is_err());
        assert!(clean_reason(Some("\u{1b}[31mred")).is_err());
        assert!(clean_reason(Some(&"x".repeat(201))).is_err());
    }
}
