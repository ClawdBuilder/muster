//! Identification: the safety rule in practice.
//!
//! A file is identified only when its name matches a catalog entry and one
//! more sign matches. A name alone gives "likely", and a likely file is never
//! run.

use memchr::memmem;

use super::path_scan::{Found, Scan, Zone};
use super::version::read_version_file;
use crate::catalog::{Catalog, Entry, EntryKind, InstallSpec, SpecKind};
use crate::managers::npm;
use crate::model::Evidence;
use crate::platform::{Dirs, SystemKind};
use crate::system::{FileKind, System, resolve};

/// A catalog entry confirmed for a file, and what was learned on the way.
pub struct Identified<'a> {
    pub entry: &'a Entry,
    pub spec: &'a InstallSpec,
    /// The sign that confirmed it.
    pub evidence: Vec<Evidence>,
    /// The installed version, when a file held it. No program was run.
    pub version: Option<Result<(String, Evidence), String>>,
    /// The npm folder the package is installed under.
    pub prefix: Option<String>,
    /// The package record when npm confirmed it.
    pub npm_record: Option<npm::Record>,
}

pub enum Identity<'a> {
    Identified(Box<Identified<'a>>),
    /// The name matches these entries and no sign confirmed any of them.
    Likely(Vec<&'a Entry>),
    None,
}

/// How much of a file is read at a time when looking inside it.
pub const BLOCK: usize = 4 * 1024 * 1024;

/// Looks for a text inside a file, reading it in blocks.
pub fn file_contains(sys: &dyn System, path: &str, size: u64, text: &str) -> bool {
    find_in_file(sys, path, size, text.as_bytes(), 0).is_some()
}

/// The offset of the first copy of `needle` in a file at or after `from`,
/// read in blocks. A copy that spans two blocks is found too.
pub fn find_in_file(sys: &dyn System, path: &str, size: u64, needle: &[u8], from: u64) -> Option<u64> {
    if needle.is_empty() || size < needle.len() as u64 {
        return None;
    }
    let finder = memmem::Finder::new(needle);
    let overlap = needle.len() - 1;
    let mut offset = from;
    // The bytes being searched, and where in the file they start.
    let mut carry: Vec<u8> = Vec::new();
    let mut carry_start = from;
    loop {
        let block = sys.read_range(path, offset, BLOCK).ok()?;
        if block.is_empty() {
            return None;
        }
        offset += block.len() as u64;
        carry.extend_from_slice(&block);
        if let Some(at) = finder.find(&carry) {
            return Some(carry_start + at as u64);
        }
        if block.len() < BLOCK {
            return None;
        }
        let keep_from = carry.len() - overlap.min(carry.len());
        carry.drain(..keep_from);
        carry_start += keep_from as u64;
    }
}

/// An entry that names its npm package: the command must lead into that
/// package, and the package's `package.json` gives the version. The reading
/// itself is [`npm::locate`], shared with the npm adapter.
fn identify_npm<'a>(
    sys: &dyn System,
    entry: &'a Entry,
    spec: &'a InstallSpec,
    found: &Found,
) -> Option<Identified<'a>> {
    let package = spec.package.as_deref()?;
    let npm::Located { file, prefix, record, .. } = npm::locate(sys, found, Some(package))?;
    let evidence = vec![Evidence::new("identified", format!("npm package {package}"), format!("read from {file}"))];
    let version = Evidence::new("installed version", record.version.clone(), format!("read from {file}"));
    Some(Identified {
        entry,
        spec,
        evidence,
        version: Some(Ok((record.version.clone(), version))),
        prefix: Some(prefix),
        npm_record: Some(record),
    })
}

fn identify_file<'a>(
    sys: &dyn System,
    dirs: &Dirs,
    entry: &'a Entry,
    spec: &'a InstallSpec,
    found: &Found,
) -> Option<Identified<'a>> {
    let kind = sys.kind();
    let mut evidence = Vec::new();
    let mut version = None;

    if let Some(pattern) = spec.path.as_deref().and_then(|pattern| dirs.expand(pattern)) {
        let here = std::iter::once(&found.path).chain(&found.also);
        if here.into_iter().any(|path| kind.match_path(&pattern, path).is_some()) {
            evidence.push(Evidence::new("identified", "it sits where its installer puts it", pattern));
        }
    }
    if let (Some(pattern), true, Ok(real)) =
        (spec.link_into.as_deref().and_then(|pattern| dirs.expand(pattern)), found.is_link, &found.real)
        && let Some(matched) = kind.match_path(&pattern, real)
    {
        evidence.push(Evidence::new("identified", "it is a link into its own folder", pattern));
        if let Some(text) = matched.version {
            let source = format!("the name of the file the link points to, {real}");
            version = Some(Ok((text.clone(), Evidence::new("installed version", text, source))));
        }
    }
    if evidence.is_empty()
        && let (Some(text), Ok(real)) = (&spec.contains, &found.real)
        && found.info.kind == FileKind::File
        && file_contains(sys, real, found.info.size, text)
    {
        evidence.push(Evidence::new("identified", format!("the text {text:?} is inside the file"), real.clone()));
    }
    if evidence.is_empty() {
        return None;
    }
    if version.is_none()
        && let Some(file) = spec.version_file.as_deref().and_then(|pattern| dirs.expand(pattern))
    {
        version = Some(
            read_version_file(sys, &file)
                .map(|text| (text.clone(), Evidence::new("installed version", text, format!("read from {file}")))),
        );
    }
    Some(Identified { entry, spec, evidence, version, prefix: None, npm_record: None })
}

/// Tests the catalog entries that share the file's name, each sign in turn.
pub fn identify<'a>(sys: &dyn System, catalog: &'a Catalog, dirs: &Dirs, found: &Found) -> Identity<'a> {
    let kind = sys.kind();
    let entries = catalog.entries_named(kind, &found.name);
    if entries.is_empty() {
        return Identity::None;
    }
    for entry in &entries {
        if let Some(identified) = identify_as(sys, dirs, entry, found) {
            return Identity::Identified(Box::new(identified));
        }
    }
    Identity::Likely(entries)
}

/// Tests one entry's signs, each in turn.
fn identify_as<'a>(sys: &dyn System, dirs: &Dirs, entry: &'a Entry, found: &Found) -> Option<Identified<'a>> {
    let kind = sys.kind();
    entry.installs.iter().filter(|spec| spec.applies_to(kind)).find_map(|spec| match spec.kind {
        SpecKind::Npm => identify_npm(sys, entry, spec, found),
        SpecKind::File | SpecKind::Folder | SpecKind::Git => identify_file(sys, dirs, entry, spec, found),
    })
}

fn found_at(sys: &dyn System, path: &str) -> Option<Found> {
    let kind = sys.kind();
    let own = sys.info(path).ok()?;
    let (real, info) = match resolve(sys, path) {
        Ok((real, info)) => (Ok(real), info),
        Err(broken) => (Err(broken), own.clone()),
    };
    Some(Found {
        name: kind.command_of(&kind.file_name(path)).map(|(name, _)| name).unwrap_or_default(),
        path: path.to_string(),
        folder: kind.parent(path).unwrap_or_default(),
        also: Vec::new(),
        real,
        info,
        is_link: own.kind == FileKind::Link,
        shadowed_by: None,
    })
}

/// Check a manager that is not one of the scan's rows.
pub fn confirms(sys: &dyn System, dirs: &Dirs, entry: &Entry, path: &str) -> bool {
    found_at(sys, path).is_some_and(|found| identify_as(sys, dirs, entry, &found).is_some())
}

/// Look up catalog names in the PATH index, never probe every file in /usr/bin.
/// Only the first match can qualify, so /bin pointing at /usr/bin adds no duplicate.
pub(super) fn system_programs<'a>(
    sys: &dyn System,
    catalog: &'a Catalog,
    dirs: &Dirs,
    scan: &Scan,
) -> Vec<(Found, Identified<'a>)> {
    let mut programs = Vec::new();
    if sys.kind() != SystemKind::Linux {
        return programs;
    }
    let mut seen = std::collections::HashSet::new();
    for entry in catalog.entries.iter().filter(|e| e.kind == EntryKind::Program) {
        // A system package must never inherit a standalone self-updater.
        for spec in entry.installs.iter().filter(|spec| {
            spec.applies_to(SystemKind::Linux)
                && spec.kind == SpecKind::File
                && spec.contains.is_some()
                && spec.path.is_none()
                && spec.link_into.is_none()
                && spec.update.is_none()
        }) {
            for command in &entry.commands {
                let Some(first) = scan.first_match(sys, command).filter(|m| m.zone == Zone::System) else { continue };
                let Some(found) = found_at(sys, &first.path) else { continue };
                let Ok(real) = &found.real else { continue };
                if !found.info.executable || dirs.in_home(real) || dirs.in_home(&found.path) || seen.contains(real) {
                    continue;
                }
                if let Some(identified) = identify_file(sys, dirs, entry, spec, &found) {
                    seen.insert(real.clone());
                    programs.push((found, identified));
                }
            }
        }
    }
    programs
}

/// The signs that would confirm an entry on this system, for the detail of a
/// "likely" row.
pub fn signs_wanted(kind: SystemKind, entry: &Entry) -> String {
    let mut signs = Vec::new();
    if let Some(package) = &entry.uv_tool {
        signs.push(format!("uv's receipt names the package {package}"));
    }
    for spec in entry.installs.iter().filter(|spec| spec.applies_to(kind)) {
        if let (SpecKind::Npm, Some(package)) = (spec.kind, &spec.package) {
            signs.push(format!("npm's records name the package {package}"));
        }
        if let Some(path) = &spec.path {
            signs.push(format!("the file is at {path}"));
        }
        if let Some(pattern) = &spec.link_into {
            signs.push(format!("the file is a link into {pattern}"));
        }
        if let Some(text) = &spec.contains {
            signs.push(format!("the text {text:?} is inside the file"));
        }
    }
    if signs.is_empty() { "no sign is known for this system".to_string() } else { signs.join("; or ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::fake::FakeSystem;

    #[test]
    fn finds_a_text_across_block_edges() {
        let mut sys = FakeSystem::new(SystemKind::Linux);
        let mut content = "x".repeat(BLOCK - 5);
        content.push_str("github.com/cli/cli");
        content.push_str(&"y".repeat(100));
        sys.add_file("/bin/gh", &content);
        assert!(file_contains(&sys, "/bin/gh", content.len() as u64, "github.com/cli/cli"));
        assert!(!file_contains(&sys, "/bin/gh", content.len() as u64, "github.com/cli/clj"));
        assert!(!file_contains(&sys, "/bin/missing", 100, "github.com/cli/cli"));
    }
}
