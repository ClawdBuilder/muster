//! Step 6 of finding items: each file goes into one group, first match wins.
//!
//! 1. Identified by the catalog: an agent or a program.
//! 2. In a folder that belongs to a manager the catalog lists.
//! 3. Outside the user's home folder, or a link that leads outside it.
//! 4. A text script that no manager put there: the user's own.
//! 5. A file left behind by the updater of an identified item.
//! 6. Otherwise unknown.

use std::time::Duration;

use super::identify::{Identified, Identity, identify, signs_wanted};
use super::path_scan::{Found, Scan, Zone};
use super::version::{RUN_LIMIT, VersionJob};
use super::{LatestJob, Probe};
use crate::actions::{Offer, offered, offered_for_leftover};
use crate::catalog::{Catalog, DEFAULT_VERSION_PATTERN, Entry, EntryKind, InstallSpec, Source, SpecKind};
use crate::model::{
    Evidence, FileFacts, Install, InstallKind, Installed, Item, Kind, Latest, Owner, Paths, Status, StatusWord,
    SystemRef,
};
use crate::platform::{Dirs, SystemKind, rfc3339};
use crate::system::{FileKind, System};

/// What an identified item brings with it into its folder.
struct Companions<'a> {
    folder: String,
    entry: &'a Entry,
    leftovers: &'a [String],
    bundled: &'a [String],
}

fn item_id(system: &SystemRef, kind: Kind, key: &str, path: &str) -> String {
    format!("{}:{}:{key}:{path}", system.kind.as_str(), kind.as_str())
}

fn no_version(reason: impl Into<String>) -> Status {
    Status { word: StatusWord::NoVersion, reason: reason.into() }
}

fn new_item(system: &SystemRef, kind: Kind, name: &str, key: &str, found: &Found) -> Item {
    let real = match &found.real {
        Ok(real) => real.clone(),
        Err(broken) => broken.at.clone(),
    };
    let mut evidence = vec![Evidence::new("found", found.path.clone(), "a folder on PATH")];
    if found.is_link && found.real.is_ok() {
        evidence.push(Evidence::new("real file", real.clone(), "followed the link"));
    }
    if let Some(earlier) = &found.shadowed_by {
        evidence.push(Evidence::new("shadowed", earlier.clone(), "an earlier folder on PATH has the same name"));
    }
    Item {
        id: item_id(system, kind, key, &found.path),
        kind,
        name: name.to_string(),
        catalog: None,
        likely: Vec::new(),
        system: system.clone(),
        paths: Paths {
            found: found.path.clone(),
            real,
            also: found.also.clone(),
            shadowed_by: found.shadowed_by.clone(),
        },
        file: FileFacts { size: found.info.size, modified: found.info.modified.map(rfc3339) },
        install: Install::default(),
        owner: Owner::Unknown,
        installed: Installed::none(),
        latest: Latest::none(),
        status: Status::default(),
        evidence,
        actions: Vec::new(),
    }
}

/// True for a file that is a script: by its extension on Windows, by its
/// first bytes on Linux.
fn is_script(sys: &dyn System, found: &Found) -> bool {
    match sys.kind() {
        SystemKind::Windows => {
            let lower = found.path.to_lowercase();
            [".cmd", ".bat", ".ps1"].iter().any(|ext| lower.ends_with(ext))
        }
        SystemKind::Linux => {
            let Ok(real) = &found.real else { return false };
            let Ok(start) = sys.read(real, 512) else { return false };
            start.starts_with(b"#!")
                || (!start.is_empty() && !start.contains(&0) && std::str::from_utf8(&start).is_ok())
        }
    }
}

fn manager_of(catalog: &Catalog, dirs: &Dirs, found: &Found) -> Option<Owner> {
    let kind = dirs.kind;
    let matches = |patterns: &[String], path: &str| {
        patterns
            .iter()
            .filter_map(|pattern| dirs.expand(pattern))
            .any(|pattern| kind.match_path(&pattern, path).is_some())
    };
    catalog
        .managers
        .iter()
        .find(|manager| {
            matches(manager.folders.of(kind), &found.folder)
                || (found.is_link && found.real.as_ref().is_ok_and(|real| matches(manager.link_into.of(kind), real)))
        })
        .map(|manager| Owner::Manager { id: manager.id.clone(), name: manager.name.clone() })
}

pub fn classify(sys: &dyn System, catalog: &Catalog, dirs: &Dirs, scan: &Scan) -> Probe {
    let kind = sys.kind();
    let system = SystemRef {
        kind,
        wsl: if kind == SystemKind::Linux { sys.env("WSL_DISTRO_NAME").filter(|name| !name.is_empty()) } else { None },
    };
    let npm = scan.first_match(sys, "npm").filter(|first| first.zone != Zone::Foreign).map(|first| first.path);

    let identities: Vec<Identity> = scan.found.iter().map(|found| identify(sys, catalog, dirs, found)).collect();
    let companions: Vec<Companions> = scan
        .found
        .iter()
        .zip(&identities)
        .filter_map(|(found, identity)| match identity {
            Identity::Identified(identified) => Some(Companions {
                folder: found.folder.clone(),
                entry: identified.entry,
                leftovers: &identified.spec.leftovers,
                bundled: &identified.spec.bundled,
            }),
            _ => None,
        })
        .collect();

    let mut items = Vec::new();
    let mut version_jobs = Vec::new();
    let mut latest_jobs = Vec::new();

    for (found, identity) in scan.found.iter().zip(&identities) {
        if let Identity::Identified(identified) = identity {
            let (item, job) = identified_item(sys, &system, dirs, found, identified, npm.as_deref());
            if item.latest.state == crate::model::LatestState::Pending {
                latest_jobs.push(LatestJob { id: item.id.clone(), entry: identified.entry.id.clone() });
            }
            version_jobs.extend(job);
            items.push(item);
            continue;
        }
        let likely: &[&Entry] = match identity {
            Identity::Likely(entries) => entries,
            _ => &[],
        };
        items.push(other_item(sys, catalog, dirs, &system, found, &companions, likely));
    }

    // Leftovers that are not programs by their name or permission.
    for companion in &companions {
        if companion.leftovers.is_empty() {
            continue;
        }
        for name in sys.list(&companion.folder).unwrap_or_default() {
            if !companion.leftovers.iter().any(|pattern| kind.match_name(pattern, &name).is_some()) {
                continue;
            }
            let path = kind.join(&companion.folder, &name);
            if items.iter().any(|item: &Item| kind.same(&item.paths.found, &path)) {
                continue;
            }
            let Ok(info) = sys.info(&path) else { continue };
            if info.kind != FileKind::File {
                continue;
            }
            let found = Found {
                name: name.clone(),
                path,
                folder: companion.folder.clone(),
                also: Vec::new(),
                real: Ok(kind.join(&companion.folder, &name)),
                info,
                is_link: false,
                shadowed_by: None,
            };
            items.push(leftover_item(&system, dirs, &found, companion.entry));
        }
    }

    // A catalog command whose first match on PATH is a Windows file.
    for entry in &catalog.entries {
        let foreign = entry
            .commands
            .iter()
            .filter_map(|command| scan.first_match(sys, command))
            .find(|first| first.zone == Zone::Foreign);
        let Some(first) = foreign else { continue };
        let item_kind = match entry.kind {
            EntryKind::Agent => Kind::Agent,
            EntryKind::Program => Kind::Program,
        };
        let reason = "resolves to the Windows copy; does not start here";
        items.push(Item {
            id: item_id(&system, item_kind, &entry.id, &first.path),
            kind: item_kind,
            name: entry.name.clone(),
            catalog: Some(entry.id.clone()),
            likely: Vec::new(),
            system: system.clone(),
            paths: Paths { found: first.path.clone(), real: first.path.clone(), also: Vec::new(), shadowed_by: None },
            file: FileFacts::default(),
            install: Install::default(),
            owner: Owner::Unknown,
            installed: Installed::broken(reason),
            latest: Latest::none(),
            status: Status { word: StatusWord::Broken, reason: reason.to_string() },
            evidence: vec![Evidence::new(
                "found",
                first.path.clone(),
                "the first match on PATH is in a Windows folder; no Linux file comes before it",
            )],
            actions: Vec::new(),
        });
    }

    items.sort_by(|a, b| {
        (a.kind, a.name.to_lowercase(), &a.paths.found).cmp(&(b.kind, b.name.to_lowercase(), &b.paths.found))
    });
    Probe { system, items, notes: scan.notes.clone(), version_jobs, latest_jobs }
}

/// The values the program's settings file holds for its update command: one
/// for each match of the catalog's pattern. A value that would be read as an
/// option is left out.
fn update_values(sys: &dyn System, dirs: &Dirs, spec: &InstallSpec) -> Vec<String> {
    let Some(value) = &spec.update_value else { return Vec::new() };
    let (Some(path), Some(pattern)) = (dirs.expand(&value.file), value.regex()) else { return Vec::new() };
    let Ok(content) = sys.read(&path, 256 * 1024) else { return Vec::new() };
    let text = String::from_utf8_lossy(&content);
    let mut values: Vec<String> = Vec::new();
    for found in pattern.captures_iter(&text).filter_map(|captures| captures.get(1)) {
        let found = found.as_str();
        let plain = !found.is_empty() && !found.starts_with('-') && !found.chars().any(char::is_control);
        if plain && !values.iter().any(|value| value == found) {
            values.push(found.to_string());
        }
    }
    values
}

fn identified_item(
    sys: &dyn System,
    system: &SystemRef,
    dirs: &Dirs,
    found: &Found,
    identified: &Identified,
    npm: Option<&str>,
) -> (Item, Option<VersionJob>) {
    let (entry, spec) = (identified.entry, identified.spec);
    let item_kind = match entry.kind {
        EntryKind::Agent => Kind::Agent,
        EntryKind::Program => Kind::Program,
    };
    let mut item = new_item(system, item_kind, &entry.name, &entry.id, found);
    item.catalog = Some(entry.id.clone());
    item.evidence.extend(identified.evidence.iter().cloned());

    let in_home = dirs.in_home(&found.path);
    item.install = Install {
        kind: match spec.kind {
            SpecKind::Npm => InstallKind::Npm,
            SpecKind::File => InstallKind::File,
            SpecKind::Folder => InstallKind::Folder,
            SpecKind::Git => InstallKind::Git,
        },
        package: spec.package.clone(),
        prefix: identified.prefix.clone(),
    };
    let (owner, why) = match spec.kind {
        SpecKind::Npm => (Owner::Npm, "it is an npm global package"),
        _ if spec.update.is_some() => (Owner::Itself, "it has its own update command"),
        SpecKind::Folder => (Owner::Itself, "it keeps its own managed folder"),
        SpecKind::Git => (Owner::Itself, "it is a git checkout it manages itself"),
        SpecKind::File if in_home => (Owner::Nobody, "a single file in your home folder with no updater"),
        SpecKind::File => (
            Owner::Manager { id: "system".to_string(), name: "a system-wide install".to_string() },
            "it is outside your home folder",
        ),
    };
    item.evidence.push(Evidence::new("owner", owner.label(), why));
    item.owner = owner;

    let mut job = None;
    item.installed = match (&identified.version, &spec.version_args) {
        (Some(Ok((version, evidence))), _) => {
            item.evidence.push(evidence.clone());
            Installed::read(version.clone())
        }
        (_, Some(args)) => {
            job = Some(VersionJob {
                id: item.id.clone(),
                program: found.path.clone(),
                args: args.clone(),
                pattern: spec.version_pattern.clone().unwrap_or_else(|| DEFAULT_VERSION_PATTERN.to_string()),
                limit: spec.version_seconds.map_or(RUN_LIMIT, Duration::from_secs),
            });
            Installed::pending()
        }
        (Some(Err(reason)), None) => Installed::cannot_tell(reason.clone()),
        (None, None) => Installed::cannot_tell("the catalog gives no way to read its version"),
    };
    item.latest = match entry.latest.source {
        Source::None => Latest::no_source(),
        _ => Latest::pending(),
    };
    let values = update_values(sys, dirs, spec);
    if let Some(value) = &spec.update_value {
        let held = if values.is_empty() { "none".to_string() } else { values.join(", ") };
        item.evidence.push(Evidence::new(format!("update {}", value.name), held, format!("read from {}", value.file)));
    }
    item.actions = offered(&Offer {
        kind: system.kind,
        entry,
        spec,
        path: &found.path,
        is_link: found.is_link,
        in_home,
        npm,
        values: &values,
    });
    item.refresh_status();
    (item, job)
}

fn leftover_item(system: &SystemRef, dirs: &Dirs, found: &Found, entry: &Entry) -> Item {
    let name = system.kind.file_name(&found.path);
    let mut item = new_item(system, Kind::Leftover, &name, &name, found);
    item.owner = Owner::Manager { id: entry.id.clone(), name: entry.name.clone() };
    item.status = no_version(format!("left behind by an update of {}", entry.name));
    item.evidence.push(Evidence::new("owner", entry.name.clone(), "its name fits a leftover pattern of that item"));
    // Only a plain file in the user's own folders is offered for deletion.
    if dirs.in_home(&found.path) && !found.is_link && found.info.kind == FileKind::File {
        item.actions.push(offered_for_leftover());
    }
    item
}

fn other_item(
    sys: &dyn System,
    catalog: &Catalog,
    dirs: &Dirs,
    system: &SystemRef,
    found: &Found,
    companions: &[Companions],
    likely: &[&Entry],
) -> Item {
    let kind = system.kind;
    let file_name = kind.file_name(&found.path);
    let beside = |names: &dyn Fn(&Companions) -> bool| {
        companions.iter().find(|companion| kind.same(&companion.folder, &found.folder) && names(companion))
    };
    let bundled =
        beside(&|companion| companion.bundled.iter().any(|name| kind.name_key(name) == kind.name_key(&found.name)));
    let leftover =
        beside(&|companion| companion.leftovers.iter().any(|pattern| kind.match_name(pattern, &file_name).is_some()));
    let outside = if !dirs.in_home(&found.path) {
        Some("it is outside your home folder".to_string())
    } else {
        match &found.real {
            Ok(real) if found.is_link && !dirs.in_home(real) => Some(format!("it is a link to {real}")),
            _ => None,
        }
    };

    let mut item;
    if let Some(companion) = bundled {
        item = new_item(system, Kind::Program, &found.name, &found.name, found);
        item.owner = Owner::Manager { id: companion.entry.id.clone(), name: companion.entry.name.clone() };
        item.status = no_version(format!("comes with {}", companion.entry.name));
    } else if let Some(owner) = manager_of(catalog, dirs, found) {
        item = new_item(system, Kind::Program, &found.name, &found.name, found);
        item.status = no_version(format!("managed by {}", owner.label()));
        item.owner = owner;
    } else if let Some(why) = outside {
        item = new_item(system, Kind::Program, &found.name, &found.name, found);
        item.owner = Owner::Manager { id: "elsewhere".to_string(), name: "something else".to_string() };
        item.status = no_version(format!("managed elsewhere: {why}"));
    } else if let Err(broken) = &found.real {
        item = new_item(system, Kind::Unknown, &found.name, &found.name, found);
        let reason = format!("{}: {}", broken.reason, broken.at);
        item.installed = Installed::broken(reason.clone());
        item.status = Status { word: StatusWord::Broken, reason };
    } else if is_script(sys, found) {
        item = new_item(system, Kind::Script, &found.name, &found.name, found);
        item.owner = Owner::User;
        item.status = no_version("your own script");
    } else if let Some(companion) = leftover {
        item = leftover_item(system, dirs, found, companion.entry);
    } else {
        item = new_item(system, Kind::Unknown, &found.name, &found.name, found);
        item.status = no_version("muster does not know this program and has not run it");
    }

    if !likely.is_empty() {
        let names: Vec<&str> = likely.iter().map(|entry| entry.name.as_str()).collect();
        item.likely = likely.iter().map(|entry| entry.id.clone()).collect();
        item.status.reason = format!("{}; likely {}, not confirmed", item.status.reason, names.join(" or "));
        for entry in likely {
            item.evidence.push(Evidence::new(
                format!("would confirm {}", entry.name),
                signs_wanted(kind, entry),
                "the catalog",
            ));
        }
    }
    item
}
