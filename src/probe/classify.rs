//! Step 6 of finding items: each file goes into one group, first match wins.
//!
//! 1. A shim of mise, or a file in a tool folder of mise: mise's tool.
//! 2. Identified by the catalog: an agent or a program. A single file with no
//!    updater, in a folder of a manager the catalog lists, is that manager's.
//! 3. Claimed by a manager from its own records: a crate of `cargo install`,
//!    the Rust toolchain of rustup, a tool of `uv tool`, a candidate of
//!    SDKMAN, a Node.js of nvm, an npm global package.
//! 4. In a folder that belongs to a manager the catalog lists.
//! 5. Outside the user's home folder, or a link that leads outside it.
//! 6. A text script that no manager put there: the user's own.
//! 7. A file left behind by the updater of an identified item.
//! 8. Otherwise unknown. A Go program's own build information is read from
//!    its file and shown, and it stays unknown.

use std::time::Duration;

use super::gobuild;
use super::identify::{Identified, Identity, confirms, identify, signs_wanted, system_programs};
use super::path_scan::{Found, Scan, Zone};
use super::version::{RUN_LIMIT, VersionJob};
use super::{LatestJob, LatestJobKind, Probe};
use crate::actions::{Offer, offered, offered_for_leftover};
use crate::catalog::{Catalog, DEFAULT_VERSION_PATTERN, Entry, EntryKind, InstallSpec, Source, SpecKind};
use crate::managers::{LatestSource, ManagerClaim, ManagerInventory, mise, npm, winget};
use crate::model::{
    Evidence, FileFacts, Install, InstallKind, Installed, InstalledState, Item, Kind, Latest, LatestState, Owner,
    Paths, Status, StatusWord, SystemRef,
};
use crate::platform::{Dirs, SystemKind, rfc3339};
use crate::system::{FileKind, System, resolve};

/// Where a file went before its row is made.
enum Sorted<'a> {
    /// A manager's records claim it.
    Claimed(Box<ManagerClaim<'a>>),
    /// What the catalog says about it.
    Identity(Identity<'a>),
}

/// What an identified item brings with it into its folder.
struct Companions<'a> {
    folder: String,
    entry: &'a Entry,
    leftovers: &'a [String],
    bundled: &'a [String],
}

pub(crate) fn item_id(system: &SystemRef, kind: Kind, key: &str, path: &str) -> String {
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
        held: None,
        skill: None,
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

fn manager_of(sys: &dyn System, catalog: &Catalog, dirs: &Dirs, found: &Found) -> Option<Owner> {
    let kind = dirs.kind;
    let matches = |patterns: &[String], path: &str| {
        patterns
            .iter()
            .filter_map(|pattern| dirs.expand(pattern))
            .any(|pattern| kind.match_path(&pattern, path).is_some())
    };
    let mut folders = vec![found.folder.clone()];
    if let Ok(real) = &found.real
        && let Some(parent) = kind.parent(real)
        && !folders.iter().any(|folder| kind.same(folder, &parent))
    {
        folders.push(parent);
    }
    if found.is_link
        && let Ok((real, _)) = resolve(sys, &found.folder)
        && !folders.iter().any(|folder| kind.same(folder, &real))
    {
        folders.push(real);
    }
    catalog
        .managers
        .iter()
        .find(|manager| {
            folders.iter().any(|folder| matches(manager.folders.of(kind), folder))
                || (found.is_link && found.real.as_ref().is_ok_and(|real| matches(manager.link_into.of(kind), real)))
        })
        .map(|manager| Owner::Manager { id: manager.id.clone(), name: manager.name.clone() })
}

pub fn classify(sys: &dyn System, catalog: &Catalog, dirs: &Dirs, scan: &Scan) -> Probe {
    let kind = sys.kind();
    let system = SystemRef::read(sys);
    // Both managers can run automatically during inventory. Verify the
    // first PATH match once, retaining its identity for the row.
    let mut early: Vec<(usize, Identity)> = Vec::new();
    let mut verified = |id: &str, candidate: Option<(Option<usize>, String)>| {
        let (index, path) = candidate?;
        let confirmed = match index {
            Some(index) => {
                let identity = identify(sys, catalog, dirs, &scan.found[index]);
                let confirmed = matches!(&identity, Identity::Identified(identified) if identified.entry.id == id);
                early.push((index, identity));
                confirmed
            }
            None => catalog.entry(id).is_some_and(|entry| confirms(sys, dirs, entry, &path)),
        };
        confirmed.then_some(path)
    };
    let managers = ManagerInventory::load(
        sys,
        dirs,
        scan,
        verified(mise::ID, mise::find_program(sys, scan)),
        verified(winget::ID, winget::find_program(sys, scan)),
    );

    let mut sorted: Vec<Sorted> = Vec::with_capacity(scan.found.len());
    for (index, found) in scan.found.iter().enumerate() {
        if let Some(claim) = managers.claim_first(sys, catalog, found) {
            sorted.push(Sorted::Claimed(Box::new(claim)));
            continue;
        }
        let identity = match early.iter().position(|(at, _)| *at == index) {
            Some(position) => early.remove(position).1,
            None => identify(sys, catalog, dirs, found),
        };
        let claim = match &identity {
            // npm's catalog path already resolved the package through npm's
            // records and keeps its catalog source (for example a channel).
            Identity::Identified(identified) if identified.spec.kind == SpecKind::Npm => None,
            _ => managers.claim(sys, catalog, found),
        };
        sorted.push(match (identity, claim) {
            (Identity::Identified(identified), Some(mut claim)) => {
                if claim.entry.is_none() {
                    let entry = identified.entry;
                    claim.entry = Some(entry);
                    claim.evidence.extend(identified.evidence.iter().cloned());
                    claim.evidence.push(Evidence::new(
                        "catalog",
                        entry.name.clone(),
                        "the catalog entry with this command name",
                    ));
                }
                Sorted::Claimed(Box::new(claim))
            }
            (_, Some(claim)) => Sorted::Claimed(Box::new(claim)),
            (identity, None) => Sorted::Identity(identity),
        });
    }
    let companions: Vec<Companions> = scan
        .found
        .iter()
        .zip(&sorted)
        .filter_map(|(found, sorted)| match sorted {
            Sorted::Identity(Identity::Identified(identified)) => Some(Companions {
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
    let mut claims: Vec<(&Found, &ManagerClaim)> = Vec::new();

    // System programs have already been verified. Do not treat their
    // neighbours as bundled commands or leftovers in a user-owned install.
    let mut system_files = Vec::new();
    for (found, identified) in system_programs(sys, catalog, dirs, scan) {
        system_files.push(found);
        sorted.push(Sorted::Identity(Identity::Identified(Box::new(identified))));
    }
    for (found, sorted) in scan.found.iter().chain(&system_files).zip(&sorted) {
        let identity = match sorted {
            Sorted::Claimed(claim) => {
                claims.push((found, claim.as_ref()));
                continue;
            }
            Sorted::Identity(identity) => identity,
        };
        if let Identity::Identified(identified) = identity {
            let (item, job, npm_job) = identified_item(sys, catalog, &system, dirs, found, identified, &managers);
            if item.latest.state == LatestState::Pending {
                // A row that winget updates is compared with what winget can
                // install, not with the publisher's newest release.
                let kind = match npm_job {
                    Some(kind) => kind,
                    None => match winget::upgrade_target(&item) {
                        Some((program, id)) => LatestJobKind::Winget { program, id },
                        None => LatestJobKind::Catalog { entry: identified.entry.id.clone() },
                    },
                };
                latest_jobs.push(LatestJob { id: item.id.clone(), kind });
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

    // The files of one install: the row, and the files that come with it.
    let mut mise_tools = Vec::new();
    let mut groups: Vec<Vec<(&Found, &ManagerClaim)>> = Vec::new();
    for (found, claim) in claims {
        match groups.iter_mut().find(|group| group[0].1.group == claim.group) {
            Some(group) => group.push((found, claim)),
            None => groups.push(vec![(found, claim)]),
        }
    }
    for group in groups {
        let main = group.iter().position(|(found, claim)| kind.name_key(&found.name) == kind.name_key(&claim.main));
        let (found, claim) = group[main.unwrap_or(0)];
        let item = claimed_item(&system, found, claim);
        if item.latest.state == LatestState::Pending {
            match &claim.latest {
                LatestSource::Job(job) => latest_jobs.push(LatestJob { id: item.id.clone(), kind: job.clone() }),
                LatestSource::Mise(tool) => mise_tools.push((item.id.clone(), tool.clone())),
                LatestSource::None => {}
            }
        }
        for (other, _) in group.iter().filter(|(other, _)| !std::ptr::eq(*other, found)) {
            items.push(companion_item(&system, other, claim, &item.name));
        }
        items.push(item);
    }
    let mise_job = managers.mise_batch(mise_tools);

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
            let Ok((real, _)) = crate::system::resolve(sys, &path) else { continue };
            let found = Found {
                name,
                path,
                folder: companion.folder.clone(),
                also: Vec::new(),
                real: Ok(real),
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
            held: None,
            skill: None,
        });
    }

    items.sort_by(|a, b| {
        (a.kind, a.name.to_lowercase(), &a.paths.found).cmp(&(b.kind, b.name.to_lowercase(), &b.paths.found))
    });
    let mut notes = scan.notes.clone();
    notes.extend(managers.notes);
    Probe { system, items, notes, version_jobs, latest_jobs, mise_job, skill_jobs: Vec::new() }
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

/// The row of a file a manager claimed. A catalog entry the claim names
/// gives the row its name and kind; the manager stays the owner. Without an
/// entry, the claim's display name is the row's name, and the command's name
/// stays in its id.
fn claimed_item(system: &SystemRef, found: &Found, claim: &ManagerClaim) -> Item {
    let mut item = match claim.entry {
        Some(entry) => {
            let item_kind = match entry.kind {
                EntryKind::Agent => Kind::Agent,
                EntryKind::Program => Kind::Program,
            };
            let mut item = new_item(system, item_kind, &entry.name, &entry.id, found);
            item.catalog = Some(entry.id.clone());
            item
        }
        None => {
            let name = claim.display_name.as_deref().unwrap_or(&found.name);
            new_item(system, Kind::Program, name, &found.name, found)
        }
    };
    item.evidence.extend(claim.evidence.iter().cloned());
    item.owner = claim.owner.clone();
    item.install = claim.install.clone();
    item.installed = claim.installed.clone();
    item.latest = match (&claim.latest, item.installed.state) {
        // Without an installed version there is nothing to compare.
        (_, InstalledState::None | InstalledState::CannotTell) => Latest::none(),
        (LatestSource::None, _) => Latest::no_source(),
        _ => Latest::pending(),
    };
    item.actions = claim.actions.clone();
    if let Some(reason) = &claim.passive {
        item.status = no_version(reason.clone());
    }
    item.refresh_status();
    item
}

/// Another command of an install that has a row of its own.
fn companion_item(system: &SystemRef, found: &Found, claim: &ManagerClaim, main: &str) -> Item {
    let mut item = new_item(system, Kind::Program, &found.name, &found.name, found);
    item.owner = claim.owner.clone();
    item.evidence.extend(claim.evidence.iter().filter(|fact| fact.fact == "identified").cloned());
    item.status = no_version(format!("comes with {main}"));
    item
}

fn identified_item(
    sys: &dyn System,
    catalog: &Catalog,
    system: &SystemRef,
    dirs: &Dirs,
    found: &Found,
    identified: &Identified,
    managers: &ManagerInventory,
) -> (Item, Option<VersionJob>, Option<LatestJobKind>) {
    let (entry, spec) = (identified.entry, identified.spec);
    let item_kind = match entry.kind {
        EntryKind::Agent => Kind::Agent,
        EntryKind::Program => Kind::Program,
    };
    let mut item = new_item(system, item_kind, &entry.name, &entry.id, found);
    item.catalog = Some(entry.id.clone());
    item.evidence.extend(identified.evidence.iter().cloned());

    let in_home = dirs.in_home(&found.path) && found.real.as_ref().is_ok_and(|real| dirs.in_home(real));
    // A single file with no updater of its own, in a folder that a manager
    // of `catalog/managers.toml` keeps (winget's links, scoop's shims), is
    // that manager's, not a hand copy and not a system-wide install.
    let managed =
        (spec.kind == SpecKind::File && spec.update.is_none()).then(|| manager_of(sys, catalog, dirs, found)).flatten();
    item.install = Install {
        kind: match spec.kind {
            SpecKind::Npm => InstallKind::Npm,
            SpecKind::File => InstallKind::File,
            SpecKind::Folder => InstallKind::Folder,
            SpecKind::Git => InstallKind::Git,
        },
        package: spec.package.clone(),
        prefix: identified.prefix.clone(),
        requested: None,
    };
    let (owner, why) = match (spec.kind, &managed) {
        (SpecKind::Npm, _) => (Owner::Npm, "it is an npm global package".to_string()),
        _ if spec.update.is_some() => (Owner::Itself, "it has its own update command".to_string()),
        (SpecKind::Folder, _) => (Owner::Itself, "it keeps its own managed folder".to_string()),
        (SpecKind::Git, _) => (Owner::Itself, "it is a git checkout it manages itself".to_string()),
        (SpecKind::File, Some(owner @ Owner::Manager { id, .. })) if id == winget::ID => {
            (owner.clone(), "inside a winget folder".to_string())
        }
        (SpecKind::File, Some(owner)) => (owner.clone(), format!("inside a folder that {} keeps", owner.label())),
        (SpecKind::File, None) if in_home => {
            (Owner::Nobody, "a single file in your home folder with no updater".to_string())
        }
        (SpecKind::File, None) => (
            Owner::Manager { id: "system".to_string(), name: "a system-wide install".to_string() },
            "it is outside your home folder".to_string(),
        ),
    };
    item.evidence.push(Evidence::new("owner", owner.label(), why));
    let managed_by = match &owner {
        Owner::Manager { id, .. } if managed.is_some() => Some(id.clone()),
        _ => None,
    };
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
        (None, None) if managed.is_some() && entry.latest.source == Source::None => {
            item.status = no_version(format!("managed by {}", item.owner.label()));
            Installed::none()
        }
        (None, None) => Installed::cannot_tell("the catalog gives no way to read its version"),
    };
    let npm_policy = identified.npm_record.as_ref().map(|record| {
        npm::policy(sys, identified.prefix.as_deref().unwrap_or_default(), record, entry.latest.registry.as_deref())
    });
    let mut npm_job = None;
    item.latest = match (&npm_policy, entry.latest.source) {
        (Some(npm::RegistryPolicy::Protected(why)), _) => {
            item.evidence.push(Evidence::new("update check", "skipped", why.clone()));
            Latest::no_source()
        }
        (_, Source::None) => Latest::no_source(),
        (Some(npm::RegistryPolicy::Custom(registry)), Source::Npm) => {
            npm_job = Some(LatestJobKind::Npm {
                package: entry.latest.package.clone().or_else(|| spec.package.clone()).unwrap_or_default(),
                registry: Some(registry.clone()),
                tag: entry.latest.tag.clone(),
            });
            Latest::pending()
        }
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
        real_in_home: found.real.as_ref().is_ok_and(|real| dirs.in_home(real)),
        npm: managers.npm(),
        npm_policy: npm_policy.as_ref(),
        mise: managers.mise_program(),
        winget: managers.winget(),
        managed_by: managed_by.as_deref(),
        values: &values,
    });
    item.refresh_status();
    (item, job, npm_job)
}

fn leftover_item(system: &SystemRef, dirs: &Dirs, found: &Found, entry: &Entry) -> Item {
    let name = system.kind.file_name(&found.path);
    let mut item = new_item(system, Kind::Leftover, &name, &name, found);
    item.owner = Owner::Manager { id: entry.id.clone(), name: entry.name.clone() };
    item.status = no_version(format!("left behind by an update of {}", entry.name));
    item.evidence.push(Evidence::new("owner", entry.name.clone(), "its name fits a leftover pattern of that item"));
    // Only a plain file in the user's own folders is offered for deletion.
    if dirs.in_home(&found.path)
        && dirs.in_home(&item.paths.real)
        && !found.is_link
        && found.info.kind == FileKind::File
    {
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
            Ok(real) if !dirs.in_home(real) => Some(format!("it is a link to {real}")),
            _ => None,
        }
    };

    let mut item;
    if let Some(companion) = bundled {
        item = new_item(system, Kind::Program, &found.name, &found.name, found);
        item.owner = Owner::Manager { id: companion.entry.id.clone(), name: companion.entry.name.clone() };
        item.status = no_version(format!("comes with {}", companion.entry.name));
    } else if let Some(owner) = manager_of(sys, catalog, dirs, found) {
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
        // A Go program names its module inside its file. It stays unknown.
        if let Some(info) = gobuild::read_found(sys, dirs, found) {
            gobuild::describe(&mut item, &info);
        }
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
