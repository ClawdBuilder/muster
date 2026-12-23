//! Confirmed, local operations on complete skill folders. Centralization
//! has its own migration journal. One-time shares remain independent.
mod central;
pub use central::{Mode, centralize};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::ErrorKind;

use crate::model::SystemRef;
use crate::platform::Dirs;
use crate::skills::discover::{self, Found, Inventory, Root};
use crate::skills::tree::{Tree, component, hash};
use crate::system::{FileKind, System, resolve};

type Result<T> = std::result::Result<T, String>;
const CHANGED: &str = "The source, destination or readers changed. Review the plan again.";
const LOST: &str = "Preferred source missing or replaced. Keep the other copies and choose a source by path.";
const MANAGED: &str = "Leave managed skills, hooks and vendor integrations to their installer.";
const EDITED: &str = "This copy was edited or replaced. Keep it and review the differences.";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Operation {
    Share,
    Centralize,
    Restore,
    Undo,
    Prefer,
    Unchanged,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Plan {
    pub operation: Operation,
    pub id: String,
    pub name: String,
    pub source: String,
    pub destination: String,
    pub roots: Vec<String>,
    pub readers: Vec<String>,
    pub warnings: Vec<String>,
    environment: String,
    source_id: String,
    anchor: (String, String),
    digest: String,
    store: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    central: Option<central::Layout>,
}

impl Plan {
    pub fn unchanged(&self) -> bool {
        self.operation == Operation::Unchanged
    }
    pub fn preview(&self) -> String {
        if let Some(layout) = &self.central {
            return layout.preview(self);
        }
        if self.unchanged() {
            return format!("Already in place. No changes to {}.", self.destination);
        }
        let mut lines = vec![format!("{} · {}", self.name, self.environment), format!("From   {}", self.source)];
        match self.operation {
            Operation::Prefer => {
                lines.push(format!("Save as preferred source for {}.", self.roots.join(", ")));
                lines.push("Review only. No skills will be copied automatically.".into());
                lines.push(format!("Save   {}", self.destination));
            }
            Operation::Share => {
                lines.push(format!("Copy   {}", self.destination));
                lines.push("Existing copies stay in place. Review scripts before sharing.".into());
                lines.push(format!("Recover unchanged copy with muster skills undo {}", self.id));
            }
            Operation::Undo => {
                lines.push(format!("Move aside to   {}", self.destination));
                lines.push("Only the unchanged copy will move. Other copies and hooks stay in place.".into());
            }
            Operation::Unchanged | Operation::Centralize | Operation::Restore => unreachable!(),
        }
        lines.push(format!("Possible readers   {}. Other agents may also read this folder.", self.readers.join(", ")));
        lines.extend(self.warnings.clone());
        lines.join("\n")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Preference {
    pub source: String,
    pub roots: Vec<String>,
    pub digest: String,
    pub source_id: String,
    pub revision: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Receipt {
    plan: Plan,
    directory: String,
}

fn env(sys: &dyn System) -> String {
    SystemRef::read(sys).label()
}

fn absent(sys: &dyn System, path: &str) -> Result<bool> {
    match sys.info(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(format!("Cannot inspect {path}: {e}")),
    }
}

/// Validate each component without probing writability with a temporary file.
/// Only missing descendants of a plain, owned home directory can be created.
fn guard(sys: &dyn System, dirs: &Dirs, path: &str, create: bool) -> Result<(String, String)> {
    let k = sys.kind();
    let home = dirs.home.as_deref().ok_or("Cannot find home folder.")?;
    let path = k.clean(path);
    if !dirs.in_home(&path)
        || !k.is_absolute(home)
        || home.starts_with(r"\\")
        || path.chars().any(char::is_control)
        || !resolve(sys, home).is_ok_and(|(p, i)| k.same(&p, home) && i.kind == FileKind::Folder)
    {
        return Err(format!("Only plain user folders inside your home are supported: {path}"));
    }
    let mut current = home.to_string();
    let mut anchor = (current.clone(), sys.folder_id(home).map_err(|_| "Cannot verify the home folder.")?);
    let mut missing = false;
    for part in path.get(home.len()..).ok_or(CHANGED)?.split(k.sep()).filter(|p| !p.is_empty()) {
        if !component(part) || part.ends_with(['.', ' ']) {
            return Err("Unsafe path component.".into());
        }
        current = k.join(&current, part);
        if absent(sys, &current)? {
            if !create {
                missing = true;
                continue;
            }
            sys.create_private_folder(&current).map_err(|e| format!("Cannot create {current}: {e}"))?;
        }
        if missing || !sys.info(&current).is_ok_and(|i| i.kind == FileKind::Folder) {
            return Err(format!("Linked or invalid folder: {current}"));
        }
        let id = sys.folder_id(&current).map_err(|_| format!("Cannot verify ownership of {current}."))?;
        anchor = (current.clone(), id);
    }
    Ok(anchor)
}

fn store(sys: &dyn System, dirs: &Dirs) -> Result<String> {
    let base = dirs.data.as_deref().ok_or("Muster data directory unavailable.")?;
    let path = sys.kind().join(base, "skill-shares");
    guard(sys, dirs, &path, false)?;
    Ok(path)
}

fn json<T: DeserializeOwned>(sys: &dyn System, path: &str) -> Result<T> {
    const LIMIT: usize = 128 * 1024;
    if !sys.info(path).is_ok_and(|i| i.kind == FileKind::File && i.size <= LIMIT as u64) {
        return Err(format!("Invalid or missing record: {path}"));
    }
    let bytes = sys.read(path, LIMIT + 1).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| format!("Unreadable record: {path}"))
}

fn save(sys: &dyn System, path: &str, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if bytes.len() > 128 * 1024 {
        return Err("Record exceeds the size limit.".into());
    }
    sys.write_new(path, &bytes).map_err(|e| format!("Cannot save {path}: {e}"))
}

fn entries(sys: &dyn System, path: &str) -> Result<Vec<String>> {
    if absent(sys, path)? {
        return Ok(vec![]);
    }
    sys.list(path).map_err(|e| format!("Cannot inspect {path}: {e}"))
}

fn choices(sys: &dyn System, base: &str, name: &str) -> String {
    sys.kind().join(base, &format!("defaults-{}", hash(format!("{}\0{name}", env(sys)).as_bytes())))
}

pub fn preference(sys: &dyn System, name: &str) -> Result<Option<Preference>> {
    let dirs = Dirs::read(sys);
    let folder = choices(sys, &store(sys, &dirs)?, name);
    guard(sys, &dirs, &folder, false)?;
    let revision = entries(sys, &folder)?.iter().filter_map(|p| p.strip_suffix(".json")?.parse::<usize>().ok()).max();
    revision
        .map(|n| {
            let pref = json(sys, &sys.kind().join(&folder, &format!("{n}.json")))?;
            central::follow_preference(sys, name, pref)
        })
        .transpose()
}

fn find<'a>(sys: &dyn System, inv: &'a Inventory, selector: &str, destination: Option<&Root>) -> Result<&'a Found> {
    let k = sys.kind();
    if let Some(f) = inv.found.iter().find(|f| k.same(&f.folder, selector)) {
        return Ok(f);
    }
    if let Some(pref) = preference(sys, selector)? {
        return inv
            .found
            .iter()
            .find(|f| {
                f.name == selector
                    && k.same(&f.real, &pref.source)
                    && sys.folder_id(&f.real).ok().as_ref() == Some(&pref.source_id)
            })
            .ok_or_else(|| LOST.into());
    }
    let mut matches = inv.found.iter().filter(|f| f.name == selector);
    let first = matches.next().ok_or("No such local skill. Choose a discovered folder.")?;
    if matches.next().is_some() {
        // A repeated name-based command can report an identical destination
        // without picking a winner among independent installations.
        if let Some(r) = destination
            && let Some(placed) = inv
                .found
                .iter()
                .find(|f| f.name == selector && k.parent(&f.folder).is_some_and(|p| k.same(&p, &r.folder)))
        {
            let digest = Tree::read(sys, &placed.real)?.digest();
            if inv
                .found
                .iter()
                .filter(|f| f.name == selector)
                .all(|f| Tree::read(sys, &f.real).is_ok_and(|tree| tree.digest() == digest))
            {
                return Ok(placed);
            }
        }
        return Err("Several copies share this name. Select the source by its full path.".into());
    }
    Ok(first)
}

fn root<'a>(inv: &'a Inventory, key: &str) -> Result<&'a Root> {
    inv.roots
        .iter()
        .find(|r| r.key == key)
        .ok_or_else(|| format!("Unknown destination {key}. Check skill availability."))
}

fn source(sys: &dyn System, dirs: &Dirs, f: &Found) -> Result<(Tree, String)> {
    let k = sys.kind();
    if !k.same(&f.folder, &f.real) || !f.aliases.is_empty() {
        return Err("Linked installations are available for comparison only.".into());
    }
    if f.managed_by.is_some()
        || k.file_name(&f.folder).eq_ignore_ascii_case("rex")
        || f.name.eq_ignore_ascii_case("rex")
        || !component(&k.file_name(&f.folder))
        || k.file_name(&f.folder).starts_with('.')
    {
        return Err(MANAGED.into());
    }
    let (path, id) = guard(sys, dirs, &f.folder, false)?;
    if !k.same(&path, &f.folder) {
        return Err(CHANGED.into());
    }
    let tree = Tree::read(sys, &f.folder)?;
    if tree.protected() {
        return Err(MANAGED.into());
    }
    Ok((tree, id))
}

fn write_stage(sys: &dyn System, p: &Plan, stage: &str) -> Result<()> {
    let k = sys.kind();
    let tree = Tree::read(sys, &p.source)?;
    if tree.digest() != p.digest || tree.protected() {
        return Err(CHANGED.into());
    }
    for dir in &tree.folders {
        sys.create_private_folder(&k.join(stage, dir)).map_err(|e| e.to_string())?;
    }
    for (name, (bytes, x)) in &tree.files {
        let dest = k.join(stage, name);
        sys.write_new(&dest, bytes).map_err(|e| e.to_string())?;
        if *x {
            sys.make_executable(&dest).map_err(|e| e.to_string())?
        }
    }
    if Tree::read(sys, stage)?.digest() != p.digest {
        return Err("Staged copy differs. Nothing published.".into());
    }
    Ok(())
}

fn outside_search_paths(sys: &dyn System, inv: &Inventory, base: &str) -> Result<()> {
    let k = sys.kind();
    if inv.managed_roots.iter().any(|m| k.is_under(base, m) || k.is_under(m, base))
        || inv.roots.iter().any(|r| {
            let overlaps = |p: &str| k.is_under(base, p) || k.is_under(p, base);
            overlaps(&r.folder)
                || (!r.folder.starts_with(r"\\")
                    && overlaps(&resolve(sys, &r.folder).map(|(p, _)| p).unwrap_or_else(|e| e.at)))
        })
    {
        return Err("The recovery folder must be outside every skill search path.".into());
    }
    Ok(())
}

fn unique_id(sys: &dyn System, base: &str, destination: &str) -> Result<String> {
    let k = sys.kind();
    let stem = format!("{}-{}", sys.now(), &hash(destination.as_bytes())[..12]);
    let id = (0..1024)
        .map(|i| format!("{stem}-{i}"))
        .find(|id| absent(sys, &k.join(base, id)) == Ok(true))
        .ok_or(CHANGED)?;
    Ok(id)
}

fn build(sys: &dyn System, selector: &str, keys: &[String], prefer: bool) -> Result<Plan> {
    let k = sys.kind();
    let dirs = Dirs::read(sys);
    let inv = discover::inventory(sys, &dirs);
    let destination = if prefer { None } else { Some(root(&inv, keys.first().ok_or(CHANGED)?)?) };
    let f = find(sys, &inv, selector, destination)?;
    let (tree, source_id) = source(sys, &dirs, f)?;
    let base = store(sys, &dirs)?;
    outside_search_paths(sys, &inv, &base)?;
    let mut keys = keys.to_vec();
    keys.sort();
    keys.dedup();
    let key = keys.first().ok_or("Choose at least one destination.")?;
    let mut readers = vec![];
    for key in &keys {
        let target = root(&inv, key)?;
        for reader in &target.readers {
            if !readers.contains(reader) {
                readers.push(reader.clone())
            }
        }
    }
    let digest = tree.digest();
    let name = f.name.clone();
    let mut warnings = vec![];
    let (operation, destination, anchor, id) = if prefer {
        let folder = choices(sys, &base, &name);
        let previous = preference(sys, &name)?;
        let mut n = previous.as_ref().map_or(Some(1), |p| p.revision.checked_add(1)).ok_or(CHANGED)?;
        let operation = if let Some(p) = previous {
            if k.same(&p.source, &f.folder) && p.roots == keys && p.digest == digest && p.source_id == source_id {
                n = p.revision;
                Operation::Unchanged
            } else {
                warnings.push(format!("Replaces the previous preference for {} ({})", p.source, p.roots.join(", ")));
                Operation::Prefer
            }
        } else {
            Operation::Prefer
        };
        (operation, k.join(&folder, &format!("{n}.json")), guard(sys, &dirs, &folder, false)?, n.to_string())
    } else {
        if let Some(saved) = preference(sys, &name)? {
            if !k.same(&saved.source, &f.folder) || saved.source_id != source_id {
                warnings.push(format!("Selected a different source. Saved preference stays at {}.", saved.source));
            } else if saved.digest != digest {
                warnings.push("Preferred source has changed since selection. Review before sharing.".into());
            }
        }
        let target = root(&inv, key)?;
        let folder = &target.folder;
        let destination = k.join(folder, &k.file_name(&f.folder));
        if inv.managed_roots.iter().any(|m| k.is_under(&destination, m) || k.is_under(m, &destination)) {
            return Err(MANAGED.into());
        }
        let anchor = guard(sys, &dirs, folder, false)?;
        let existing = inv.found.iter().find(|other| k.same(&other.folder, &destination));
        let operation = if !absent(sys, &destination)? {
            let other = existing.ok_or("The destination is already occupied or linked. Nothing will be replaced.")?;
            if other.managed_by.is_some()
                || !k.same(&other.real, &destination)
                || Tree::read(sys, &destination)?.digest() != digest
            {
                return Err("A different copy already exists. Review the differences.".into());
            }
            Operation::Unchanged
        } else {
            if target.incomplete {
                return Err("Could not inspect the whole destination. Rescan first.".into());
            }
            if inv.found.iter().any(|installed| k.is_under(folder, &installed.real))
                || inv.roots.iter().any(|r| {
                    !k.same(folder, &r.folder) && (k.is_under(folder, &r.folder) || k.is_under(&r.folder, folder))
                })
            {
                return Err("Choose a separate skills folder.".into());
            }
            if let Some(managed) = inv.found.iter().find(|other| {
                other.name.eq_ignore_ascii_case(&name)
                    && other.managed_by.is_some()
                    && other.agents.iter().any(|agent| readers.contains(agent))
            }) {
                return Err(format!("A reader already has a managed skill in {}.", managed.folder));
            }
            for r in &inv.roots {
                if !r.readers.iter().any(|agent| readers.contains(agent)) {
                    continue;
                }
                if r.incomplete {
                    return Err(format!("{} was not fully scanned. Check it before sharing.", r.folder));
                }
                for other in inv.found.iter().filter(|other| {
                    other.name.eq_ignore_ascii_case(&name)
                        && std::iter::once(&other.folder).chain(&other.aliases).any(|p| k.is_under(p, &r.folder))
                }) {
                    if k.same(folder, &r.folder)
                        || other.managed_by.is_some()
                        || Tree::read(sys, &other.real)?.digest() != digest
                    {
                        return Err(format!(
                            "A reader already has a conflicting skill in {}. Resolve it first.",
                            other.folder
                        ));
                    }
                    let warning = format!("{} may take precedence.", other.folder);
                    if !warnings.contains(&warning) {
                        warnings.push(warning);
                    }
                }
            }
            if entries(sys, folder)?.len() >= discover::MAX_ENTRIES {
                return Err("The destination exceeds the scan limit.".into());
            }
            Operation::Share
        };
        let id = unique_id(sys, &base, &destination)?;
        (operation, destination, anchor, id)
    };
    Ok(Plan {
        operation,
        id,
        name,
        source: f.folder.clone(),
        destination,
        roots: keys,
        readers,
        warnings,
        environment: env(sys),
        source_id,
        anchor,
        digest,
        store: base,
        central: None,
    })
}

pub fn share(sys: &dyn System, selector: &str, key: &str) -> Result<Plan> {
    build(sys, selector, &[key.into()], false)
}
pub fn prefer(sys: &dyn System, selector: &str, keys: &[String]) -> Result<Plan> {
    build(sys, selector, keys, true)
}

fn receipt_dir(sys: &dyn System, dirs: &Dirs, id: &str) -> Result<String> {
    if !id.starts_with(|c: char| c.is_ascii_digit())
        || id.len() > 60
        || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        return Err("Invalid placement id.".into());
    }
    let path = sys.kind().join(&store(sys, dirs)?, id);
    guard(sys, dirs, &path, false)?;
    Ok(path)
}

pub fn undo(sys: &dyn System, id: &str) -> Result<Plan> {
    let inv = discover::inventory(sys, &Dirs::read(sys));
    undo_plan(sys, id, &inv)
}

fn undo_plan(sys: &dyn System, id: &str, inv: &Inventory) -> Result<Plan> {
    let dirs = Dirs::read(sys);
    let k = sys.kind();
    let folder = receipt_dir(sys, &dirs, id)?;
    if !absent(sys, &k.join(&folder, "migration.json"))? {
        return central::recovery(sys, id, inv);
    }
    let receipt: Receipt = json(sys, &k.join(&folder, "receipt.json"))?;
    let original = receipt.plan;
    if original.id != id
        || original.environment != env(sys)
        || original.operation != Operation::Share
        || original.roots.len() != 1
    {
        return Err("This receipt does not belong to this environment.".into());
    }
    let r = root(inv, &original.roots[0])?;
    let file = k.file_name(&original.source);
    let placed = k.join(&r.folder, &file);
    let saved = k.join(&folder, "recovered");
    if !component(&file) || file.starts_with('.') || !k.same(&placed, &original.destination) || !absent(sys, &saved)? {
        return Err("This receipt is no longer active or the destination changed.".into());
    }
    let anchor = guard(sys, &dirs, &placed, false)?;
    if !k.same(&anchor.0, &placed)
        || anchor.1 != receipt.directory
        || Tree::read(sys, &placed)?.digest() != original.digest
    {
        return Err(EDITED.into());
    }
    let current = inv.found.iter().find(|f| k.same(&f.folder, &placed)).ok_or(EDITED)?;
    if current.managed_by.is_some()
        || !current.aliases.is_empty()
        || current.name != original.name
        || r.incomplete
        || inv.roots.iter().any(|other| !k.same(&r.folder, &other.folder) && k.is_under(&other.folder, &placed))
        || inv.managed_roots.iter().any(|m| k.is_under(m, &placed))
    {
        return Err(EDITED.into());
    }
    Ok(Plan {
        operation: Operation::Undo,
        source: placed,
        destination: saved,
        anchor,
        readers: r.readers.clone(),
        warnings: vec![],
        ..original
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct Placement {
    pub id: String,
    pub destination: String,
    pub status: String,
}

pub fn history(sys: &dyn System, name: Option<&str>) -> Result<Vec<Placement>> {
    let dirs = Dirs::read(sys);
    let k = sys.kind();
    let base = store(sys, &dirs)?;
    let mut result = vec![];
    let mut inventory = None;
    for id in entries(sys, &base)?.into_iter().rev().filter(|id| id.starts_with(|c: char| c.is_ascii_digit())) {
        let folder = receipt_dir(sys, &dirs, &id)?;
        let Ok(plan) = json::<Plan>(sys, &k.join(&folder, "plan.json")) else {
            result.push(Placement { id, destination: folder, status: "Interrupted · inspect the record".into() });
            continue;
        };
        if plan.environment != env(sys) || name.is_some_and(|n| n != plan.name) {
            continue;
        }
        if plan.operation == Operation::Centralize {
            let inv = inventory.get_or_insert_with(|| discover::inventory(sys, &dirs));
            result.push(central::status(sys, &folder, &id, &plan, inv)?);
            continue;
        }
        let mut destination = plan.destination;
        let status = if !absent(sys, &k.join(&folder, "recovered"))? {
            destination = k.join(&folder, "recovered");
            "Moved aside"
        } else if !absent(sys, &k.join(&folder, "stage"))? {
            destination = k.join(&folder, "stage");
            "Interrupted · original kept, review staging folder"
        } else if absent(sys, &k.join(&folder, "receipt.json"))? {
            "Interrupted · no verified copy"
        } else if undo_plan(sys, &id, inventory.get_or_insert_with(|| discover::inventory(sys, &dirs))).is_err() {
            "Changed or missing · review"
        } else if absent(sys, &k.join(&folder, "verified"))? {
            "Interrupted after placement · recovery available"
        } else {
            "Recovery available"
        };
        result.push(Placement { id, destination, status: status.into() });
    }
    Ok(result)
}

fn ensure(sys: &dyn System, dirs: &Dirs, path: &str) -> Result<()> {
    let k = sys.kind();
    let current = guard(sys, dirs, path, true)?;
    if !k.same(&current.0, path) {
        return Err(CHANGED.into());
    }
    if guard(sys, dirs, path, false)? != current {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn place(sys: &dyn System, dirs: &Dirs, p: &Plan) -> Result<()> {
    let k = sys.kind();
    let folder = receipt_dir(sys, dirs, &p.id)?;
    ensure(sys, dirs, &p.store)?;
    sys.create_private_folder(&folder).map_err(|e| format!("Could not reserve receipt: {e}"))?;
    save(sys, &k.join(&folder, "plan.json"), p)?;
    let stage = k.join(&folder, "stage");
    sys.create_private_folder(&stage).map_err(|e| e.to_string())?;
    let directory = sys.folder_id(&stage).map_err(|e| e.to_string())?;
    write_stage(sys, p, &stage)?;
    let receipt = Receipt { plan: p.clone(), directory };
    save(sys, &k.join(&folder, "receipt.json"), &receipt)?;
    let target = k.parent(&p.destination).ok_or(CHANGED)?;
    let mut checked = share(sys, &p.source, p.roots.first().ok_or(CHANGED)?)?;
    checked.id = p.id.clone();
    if checked != *p {
        return Err(CHANGED.into());
    }
    ensure(sys, dirs, &target)?;
    if !absent(sys, &p.destination)? || guard(sys, dirs, &stage, false)?.1 != receipt.directory {
        return Err(CHANGED.into());
    }
    sys.publish_folder(&stage, &p.destination)
        .map_err(|e| format!("Cannot place the copy without replacing a path: {e}"))?;
    // Re-read the receipt, rediscover the installation and verify the full
    // tree and directory identity before reporting that recovery is possible.
    if undo(sys, &p.id).is_err() {
        return Err(format!("Placement could not be verified. Review {}.", p.destination));
    }
    sys.write_new(&k.join(&folder, "verified"), b"1")
        .map_err(|e| format!("Copy placed. Could not mark verification: {e}"))
}

/// The caller has already shown the exact plan and obtained confirmation.
pub fn apply(sys: &dyn System, p: &Plan) -> Result<String> {
    let dirs = Dirs::read(sys);
    match p.operation {
        Operation::Centralize => central::apply_migration(sys, p),
        Operation::Restore => central::restore(sys, p),
        Operation::Unchanged => Ok(p.preview()),
        Operation::Prefer => {
            if prefer(sys, &p.source, &p.roots)? != *p {
                return Err(CHANGED.into());
            }
            let folder = sys.kind().parent(&p.destination).ok_or(CHANGED)?;
            ensure(sys, &dirs, &folder)?;
            let pref = Preference {
                source: p.source.clone(),
                roots: p.roots.clone(),
                digest: p.digest.clone(),
                source_id: p.source_id.clone(),
                revision: p.id.parse().map_err(|_| CHANGED)?,
            };
            save(sys, &p.destination, &pref)?;
            if preference(sys, &p.name)?.as_ref() != Some(&pref) {
                return Err("Could not verify preference.".into());
            }
            Ok(format!("Saved defaults for {}. No skills were copied.", p.name))
        }
        Operation::Undo => {
            if undo(sys, &p.id)? != *p {
                return Err(CHANGED.into());
            }
            sys.publish_folder(&p.source, &p.destination).map_err(|e| format!("Could not move aside: {e}"))?;
            if sys.folder_id(&p.destination).ok().as_ref() != Some(&p.anchor.1)
                || Tree::read(sys, &p.destination)?.digest() != p.digest
            {
                return Err(format!("Inspect the recovered copy at {}.", p.destination));
            }
            Ok(format!("Moved the copy aside. It is preserved at {}", p.destination))
        }
        Operation::Share => {
            let mut checked = share(sys, &p.source, p.roots.first().ok_or(CHANGED)?)?;
            checked.id = p.id.clone();
            if *p != checked {
                return Err(CHANGED.into());
            }
            place(sys, &dirs, p).map_err(|e| format!("{e}\nReview muster skills history before retrying."))?;
            Ok(format!(
                "Verified {} in {}.\nTo move this copy aside, run muster skills undo {}",
                p.name,
                p.roots.join(", "),
                p.id
            ))
        }
    }
}
