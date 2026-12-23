//! Local centralization is a sequence of reversible, no-replace renames.
//! Stage links and the master first, then persist the identities needed to
//! distinguish a completed move from a partial migration after a crash.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
pub enum Mode {
    Universal,
    Selective,
    Independent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Site {
    key: String,
    path: String,
    parent: (String, String),
    original: Option<String>,
    link: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Layout {
    mode: Mode,
    requested: Vec<String>,
    existing: Option<String>,
    sites: Vec<Site>,
    // Keep agent names and paths separate so a UI need not parse CLI warnings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    independent: Vec<(String, Vec<String>)>,
    // Filled only in a recovery preview. Each move must still be present
    // when the user confirms.
    #[serde(default)]
    reverse: Vec<Move>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Move {
    from: String,
    to: String,
    id: String,
    link: bool,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    plan: Plan,
    master: String,
    link_ids: Vec<Option<String>>,
}

pub(crate) struct Migration<'a> {
    pub mode: Mode,
    pub existing: bool,
    pub links: Vec<&'a str>,
    pub direct: Vec<&'a str>,
    pub separate: Vec<&'a str>,
    pub originals: usize,
    pub moves: usize,
}

impl Plan {
    pub(crate) fn migration(&self) -> Option<Migration<'_>> {
        let l = self.central.as_ref()?;
        Some(Migration {
            mode: l.mode,
            existing: l.existing.is_some(),
            links: l.sites.iter().filter(|s| s.link).map(|s| s.key.as_str()).collect(),
            direct: l.sites.iter().filter(|s| !s.link).map(|s| s.key.as_str()).collect(),
            separate: l.independent.iter().flat_map(|(_, names)| names.iter().map(String::as_str)).collect(),
            originals: l.sites.iter().filter(|s| s.original.is_some()).count(),
            moves: l.reverse.len(),
        })
    }

    pub(crate) fn environment(&self) -> &str {
        &self.environment
    }
}

impl Layout {
    pub(super) fn preview(&self, p: &Plan) -> String {
        if p.unchanged() {
            return match self.mode {
                Mode::Independent => "Keep the existing folders as they are. No changes.".into(),
                _ => format!("Already centralized at {}. No changes.", p.destination),
            };
        }
        let mut lines = vec![format!("{} · {:?} · {}", p.name, self.mode, p.environment)];
        if p.operation == Operation::Restore {
            lines.push("Undo centralization. Only verified, unchanged entries will move.".into());
            for m in &self.reverse {
                lines.push(format!("Move   {}\nTo     {}", m.from, m.to));
            }
        } else {
            lines.push(format!("Source   {}", p.source));
            let what = if self.existing.is_some() { "Keep master" } else { "Create master" };
            lines.push(format!("{what}   {}", p.destination));
            if self.mode == Mode::Universal {
                lines.push("Any current or future reader of the shared folder can discover this skill.".into());
            }
            for s in &self.sites {
                if s.original.is_some() {
                    lines.push(format!("Preserve original   {}", s.path));
                }
                if s.link {
                    lines.push(format!("Link   {} → master", s.path));
                } else {
                    lines.push(format!("{} will read the shared folder directly.", s.key));
                }
            }
            lines.push("Edits affect every linked reader. Review scripts before continuing.".into());
            let separator = if p.store.contains('\\') { '\\' } else { '/' };
            lines.push(format!("Recovery   {}{separator}{}", p.store, p.id));
            lines.push(format!("Undo before editing with muster skills undo {}", p.id));
        }
        lines.push(format!("Possible readers   {}. Custom settings can add others.", p.readers.join(", ")));
        lines.extend(self.independent.iter().map(|(path, _)| format!("Keep independent   {path}")));
        if self.mode == Mode::Selective && p.readers.iter().any(|r| !p.roots.contains(r)) {
            lines.push("Another agent may read a selected folder. Selective cannot enforce exclusions.".into());
        }
        lines.extend(p.warnings.clone());
        lines.join("\n")
    }
}

fn master_path(sys: &dyn System, dirs: &Dirs, inv: &Inventory, mode: Mode, leaf: &str) -> Result<String> {
    let k = sys.kind();
    let folder = match mode {
        Mode::Universal => root(inv, "shared")?.folder.clone(),
        Mode::Selective => {
            let library = k.join(dirs.data.as_deref().ok_or(CHANGED)?, "skills");
            outside_search_paths(sys, inv, &library)?;
            library
        }
        Mode::Independent => return Err(CHANGED.into()),
    };
    Ok(k.join(&folder, leaf))
}

fn check_root(sys: &dyn System, dirs: &Dirs, inv: &Inventory, r: &Root, leaf: &str) -> Result<(String, String)> {
    let k = sys.kind();
    let path = k.join(&r.folder, leaf);
    if r.incomplete
        || inv.managed_roots.iter().any(|m| k.is_under(&path, m) || k.is_under(m, &path))
        || inv.roots.iter().any(|other| {
            other.key != r.key && (k.is_under(&r.folder, &other.folder) || k.is_under(&other.folder, &r.folder))
        })
        || inv.found.iter().any(|f| k.is_under(&r.folder, &f.real))
    {
        return Err(format!("Check the incomplete, managed or overlapping folder {}.", r.folder));
    }
    guard(sys, dirs, &r.folder, false)
}

fn identical(sys: &dyn System, dirs: &Dirs, path: &str, digest: &str) -> Result<String> {
    let (real, id) = guard(sys, dirs, path, false)?;
    if !sys.kind().same(&real, path) || Tree::read(sys, path)?.digest() != digest {
        return Err(format!("Different contents in {path}. Compare the copies first."));
    }
    Ok(id)
}

fn locate<'a>(sys: &dyn System, inv: &'a Inventory, selector: &str, mode: Mode) -> Result<&'a Found> {
    let k = sys.kind();
    if let Some(f) =
        inv.found.iter().find(|f| k.same(&f.real, selector) || f.aliases.iter().any(|p| k.same(p, selector)))
    {
        return Ok(f);
    }
    let result = find(sys, inv, selector, None);
    if result.is_ok() {
        return result;
    }
    // A personal copy that now uses shared discovery has no link at its old
    // path. Resolve a repeat request only via its completed local journal.
    if mode == Mode::Universal
        && k.is_absolute(selector)
        && absent(sys, selector)?
        && let Some((master, _)) = migrated_master(sys, selector, None)?
    {
        return inv.found.iter().find(|f| k.same(&f.real, &master)).ok_or_else(|| LOST.into());
    }
    // Universal may start from identical copies. Never resolve an ambiguous
    // choice this way for a selective placement or a lost preferred source.
    if mode == Mode::Universal && preference(sys, selector)?.is_none() {
        let mut all = inv.found.iter().filter(|f| f.name == selector);
        if let Some(first) = all.next() {
            let digest = Tree::read(sys, &first.real)?.digest();
            if all.all(|f| Tree::read(sys, &f.real).is_ok_and(|t| t.digest() == digest)) {
                return Ok(first);
            }
        }
    }
    result
}

/// Universal consolidates matching personal copies into the shared search
/// path. Selective links the source and explicitly chosen personal roots.
pub fn centralize(sys: &dyn System, selector: &str, mode: Mode, keys: &[String]) -> Result<Plan> {
    let dirs = Dirs::read(sys);
    let k = sys.kind();
    let inv = discover::inventory(sys, &dirs);
    let f = locate(sys, &inv, selector, mode)?;
    let base = store(sys, &dirs)?;
    outside_search_paths(sys, &inv, &base)?;
    let mut requested = keys.to_vec();
    requested.sort();
    requested.dedup();
    let mut layout = Layout {
        mode,
        requested: requested.clone(),
        existing: None,
        sites: vec![],
        independent: vec![],
        reverse: vec![],
    };
    let mut p = Plan {
        operation: Operation::Unchanged,
        id: String::new(),
        name: f.name.clone(),
        source: f.folder.clone(),
        destination: f.real.clone(),
        roots: vec![],
        readers: vec![],
        warnings: vec![],
        environment: env(sys),
        source_id: String::new(),
        anchor: Default::default(),
        digest: String::new(),
        store: base,
        central: None,
    };
    if mode == Mode::Independent {
        if !requested.is_empty() {
            return Err("Independent leaves the current folders alone. Omit --to.".into());
        }
        p.central = Some(layout);
        return Ok(p);
    }
    let leaf = k.file_name(&f.real);
    if !component(&leaf)
        || leaf.starts_with('.')
        || leaf.ends_with(['.', ' '])
        || leaf.eq_ignore_ascii_case("rex")
        || f.name.eq_ignore_ascii_case("rex")
        || f.managed_by.is_some()
    {
        return Err(MANAGED.into());
    }
    let shared = root(&inv, "shared")?;
    let master = master_path(sys, &dirs, &inv, mode, &leaf)?;
    let already = k.same(&f.real, &master);
    let (source_path, source_id) = guard(sys, &dirs, &f.real, false)?;
    if !k.same(&source_path, &f.real) {
        return Err(MANAGED.into());
    }
    let tree = Tree::read(sys, &f.real)?;
    if tree.protected() {
        return Err(MANAGED.into());
    }
    p.digest = tree.digest();
    p.source_id = source_id;
    p.destination = master.clone();
    p.anchor = guard(sys, &dirs, &k.parent(&master).ok_or(CHANGED)?, false)?;
    if !absent(sys, &master)? {
        layout.existing = Some(identical(sys, &dirs, &master, &p.digest)?);
    }
    let mut selected = BTreeSet::new();
    let mut readers = BTreeSet::new();
    if mode == Mode::Universal {
        check_root(sys, &dirs, &inv, shared, &leaf)?;
        selected.insert("shared".to_owned());
        readers.extend(shared.readers.clone());
        if layout.existing.is_none() && entries(sys, &shared.folder)?.len() >= discover::MAX_ENTRIES {
            return Err("Shared folder scan limit reached.".into());
        }
    } else if shared.incomplete
        || guard(sys, &dirs, &shared.folder, false).is_err()
        || !absent(sys, &k.join(&shared.folder, &leaf))?
        || inv
            .found
            .iter()
            .any(|other| other.name.eq_ignore_ascii_case(&f.name) && other.agents.iter().any(|a| a == "Shared"))
    {
        return Err("This skill may already be public to all shared readers. Review the shared folder first.".into());
    }
    for key in &requested {
        let r = root(&inv, key)?;
        if mode == Mode::Selective && r.key == "shared" {
            return Err("Choose personal folders or use Universal.".into());
        }
        selected.insert(key.clone());
    }
    // Only direct children can be migrated. Nested names and existing links
    // to an unrelated master must stay under their current owner's control.
    for path in std::iter::once(&f.folder).chain(&f.aliases) {
        let r = inv
            .roots
            .iter()
            .find(|r| k.same(&k.join(&r.folder, &leaf), path))
            .ok_or("Choose a top-level personal skill folder.")?;
        selected.insert(r.key.clone());
    }
    if !already && (!k.same(&f.real, &f.folder) || !f.aliases.is_empty()) {
        return Err(MANAGED.into());
    }
    if mode == Mode::Universal {
        for other in inv.found.iter().filter(|other| other.name.eq_ignore_ascii_case(&f.name)) {
            for r in &inv.roots {
                if k.same(&other.folder, &k.join(&r.folder, &leaf))
                    && other.managed_by.is_none()
                    && (r.key == "claude" || shared.readers.contains(&r.key))
                {
                    selected.insert(r.key.clone());
                }
            }
        }
    }
    for key in &selected {
        let r = root(&inv, key)?;
        readers.extend(r.readers.clone());
        if r.key == "shared" {
            continue;
        }
        let parent = check_root(sys, &dirs, &inv, r, &leaf)?;
        let path = k.join(&r.folder, &leaf);
        let link = mode == Mode::Selective || !matches!(key.as_str(), "codex" | "pi" | "opencode");
        let original = if absent(sys, &path)? {
            if !link {
                continue;
            }
            if entries(sys, &r.folder)?.len() >= discover::MAX_ENTRIES {
                return Err("Destination scan limit reached.".into());
            }
            None
        } else {
            if layout.existing.is_some()
                && sys.info(&path).is_ok_and(|i| i.kind == FileKind::Link)
                && resolve(sys, &path).is_ok_and(|(real, _)| k.same(&real, &master))
            {
                continue;
            }
            let other = inv.found.iter().find(|o| k.same(&o.folder, &path)).ok_or(CHANGED)?;
            if other.managed_by.is_some()
                || !other.aliases.is_empty()
                || other.name != f.name
                || !k.same(&other.real, &path)
            {
                return Err(MANAGED.into());
            }
            Some(identical(sys, &dirs, &path, &p.digest)?)
        };
        layout.sites.push(Site { key: key.clone(), path, parent, original, link });
    }
    for r in &inv.roots {
        if r.incomplete && r.readers.iter().any(|a| readers.contains(a)) {
            return Err(format!("Incomplete search folder {}.", r.folder));
        }
    }
    for other in inv.found.iter().filter(|other| other.name.eq_ignore_ascii_case(&f.name)) {
        if k.same(&other.real, &master) || layout.sites.iter().any(|s| k.same(&s.path, &other.real)) {
            continue;
        }
        if other.agents.iter().any(|agent| readers.contains(agent)) {
            return Err(format!("Conflicting installation in {}. Compare the copies first.", other.folder));
        }
        layout.independent.push((other.folder.clone(), other.agents.clone()));
    }
    if let Some(pref) = preference(sys, &f.name)? {
        if layout.sites.iter().any(|s| k.same(&s.path, &pref.source) && s.original.as_ref() == Some(&pref.source_id)) {
            p.warnings.push("Your preferred source will follow the verified master until you undo this change.".into());
        }
        if pref.digest != p.digest {
            p.warnings.push("The selected contents differ from the saved preference. Compare them first.".into());
        }
    }
    if layout.existing.is_none() || !layout.sites.is_empty() {
        p.operation = Operation::Centralize;
        p.id = unique_id(sys, &p.store, &master)?;
    }
    p.roots = selected.into_iter().collect();
    p.readers = readers.into_iter().collect();
    p.central = Some(layout);
    Ok(p)
}

fn link_matches(sys: &dyn System, path: &str, target: &str, id: &str) -> bool {
    sys.directory_entry_id(path, true).is_ok_and(|v| v == id)
        && sys.info(path).ok().and_then(|i| i.link_target).is_some_and(|to| sys.kind().same(&to, target))
}

fn checked_move(sys: &dyn System, dirs: &Dirs, p: &Plan, m: &Move) -> Result<()> {
    let k = sys.kind();
    for path in [&m.from, &m.to] {
        let parent = k.parent(path).ok_or(CHANGED)?;
        if !k.same(&guard(sys, dirs, &parent, false)?.0, &parent) {
            return Err(CHANGED.into());
        }
    }
    let check = |path: &str| {
        if m.link {
            link_matches(sys, path, &p.destination, &m.id)
        } else {
            identical(sys, dirs, path, &p.digest).is_ok_and(|id| id == m.id)
        }
    };
    if !absent(sys, &m.to)? || !check(&m.from) {
        return Err(CHANGED.into());
    }
    sys.publish_folder(&m.from, &m.to).map_err(|e| format!("Could not move {} to {}: {e}", m.from, m.to))?;
    if !check(&m.to) {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn recheck(sys: &dyn System, p: &Plan) -> Result<()> {
    let layout = p.central.as_ref().ok_or(CHANGED)?;
    let mut fresh = centralize(sys, &p.source, layout.mode, &layout.requested)?;
    fresh.id = p.id.clone();
    // Reserving the receipt can create the data directory for the first
    // time. Only allow this known new ancestor of the selective library.
    let k = sys.kind();
    if layout.mode == Mode::Selective
        && fresh.anchor != p.anchor
        && k.is_under(&p.store, &fresh.anchor.0)
        && k.is_under(&fresh.anchor.0, &p.anchor.0)
        && guard(sys, &Dirs::read(sys), &p.anchor.0, false)? == p.anchor
    {
        fresh.anchor = p.anchor.clone();
    }
    if fresh != *p {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn stage(sys: &dyn System, p: &Plan, folder: &str) -> Result<Journal> {
    let k = sys.kind();
    let dirs = Dirs::read(sys);
    let layout = p.central.as_ref().ok_or(CHANGED)?;
    ensure(sys, &dirs, &p.store)?;
    sys.create_private_folder(folder).map_err(|e| format!("Could not reserve recovery storage: {e}"))?;
    save(sys, &k.join(folder, "plan.json"), p)?;
    let master = if let Some(id) = &layout.existing {
        id.clone()
    } else {
        let staged = k.join(folder, "stage");
        sys.create_private_folder(&staged).map_err(|e| e.to_string())?;
        write_stage(sys, p, &staged)?;
        sys.folder_id(&staged).map_err(|e| e.to_string())?
    };
    let mut link_ids = vec![];
    for (i, s) in layout.sites.iter().enumerate() {
        if !s.link {
            link_ids.push(None);
            continue;
        }
        let link = k.join(folder, &format!("link-{i}"));
        sys.link_folder(&p.destination, &link).map_err(|e| {
            format!("Could not create a directory link: {e}. Check link permissions or use an independent copy.")
        })?;
        let id = sys.directory_entry_id(&link, true).map_err(|e| e.to_string())?;
        if !link_matches(sys, &link, &p.destination, &id) {
            return Err(CHANGED.into());
        }
        link_ids.push(Some(id));
    }
    recheck(sys, p)?;
    let mut journal = Journal { plan: p.clone(), master, link_ids };
    let parent = k.parent(&p.destination).ok_or(CHANGED)?;
    ensure(sys, &dirs, &parent)?;
    journal.plan.anchor = guard(sys, &dirs, &parent, false)?;
    for s in &mut journal.plan.central.as_mut().ok_or(CHANGED)?.sites {
        let parent = k.parent(&s.path).ok_or(CHANGED)?;
        ensure(sys, &dirs, &parent)?;
        let anchor = guard(sys, &dirs, &parent, false)?;
        if k.same(&s.parent.0, &parent) && anchor != s.parent {
            return Err(CHANGED.into());
        }
        s.parent = anchor;
    }
    save(sys, &k.join(folder, "migration.json"), &journal)?;
    Ok(journal)
}

fn publish(sys: &dyn System, j: &Journal, folder: &str) -> Result<()> {
    let p = &j.plan;
    let layout = p.central.as_ref().ok_or(CHANGED)?;
    let k = sys.kind();
    let dirs = Dirs::read(sys);
    if layout.existing.is_none() {
        checked_move(
            sys,
            &dirs,
            p,
            &Move { from: k.join(folder, "stage"), to: p.destination.clone(), id: j.master.clone(), link: false },
        )?;
    }
    if identical(sys, &dirs, &p.destination, &p.digest)? != j.master {
        return Err(CHANGED.into());
    }
    // Ensure the staged links work before moving the first original.
    for (i, id) in j.link_ids.iter().enumerate() {
        if let Some(id) = id {
            let link = k.join(folder, &format!("link-{i}"));
            if !link_matches(sys, &link, &p.destination, id)
                || !resolve(sys, &link).is_ok_and(|(path, _)| k.same(&path, &p.destination))
            {
                return Err("The staged link does not resolve to the master.".into());
            }
        }
    }
    for (i, s) in layout.sites.iter().enumerate() {
        if guard(sys, &dirs, &s.parent.0, false)? != s.parent {
            return Err(CHANGED.into());
        }
        if let Some(id) = &s.original {
            checked_move(
                sys,
                &dirs,
                p,
                &Move {
                    from: s.path.clone(),
                    to: k.join(folder, &format!("original-{i}")),
                    id: id.clone(),
                    link: false,
                },
            )?;
        }
        if let Some(id) = &j.link_ids[i] {
            checked_move(
                sys,
                &dirs,
                p,
                &Move { from: k.join(folder, &format!("link-{i}")), to: s.path.clone(), id: id.clone(), link: true },
            )?;
        }
    }
    let inv = discover::inventory(sys, &dirs);
    let found = inv.found.iter().find(|f| k.same(&f.real, &p.destination) && f.name == p.name).ok_or(CHANGED)?;
    if layout.sites.iter().any(|s| s.link && !found.agents.contains(&s.key)) {
        return Err(CHANGED.into());
    }
    let recovered = recovery(sys, &p.id, &inv)?;
    if recovered.central.ok_or(CHANGED)?.reverse.len() != j.moves() {
        return Err(CHANGED.into());
    }
    sys.write_new(&k.join(folder, "verified"), b"1").map_err(|e| e.to_string())
}

impl Journal {
    fn moves(&self) -> usize {
        self.plan.central.as_ref().map_or(0, |l| {
            usize::from(l.existing.is_none())
                + l.sites.iter().map(|s| usize::from(s.original.is_some()) + usize::from(s.link)).sum::<usize>()
        })
    }
}

pub(super) fn apply_migration(sys: &dyn System, p: &Plan) -> Result<String> {
    recheck(sys, p)?;
    let folder = receipt_dir(sys, &Dirs::read(sys), &p.id)?;
    let journal = stage(sys, p, &folder).map_err(|e| format!("{e}\nNo original was moved. Check {folder}."))?;
    if let Err(e) = publish(sys, &journal, &folder) {
        let rollback = undo(sys, &p.id).and_then(|plan| restore(sys, &plan));
        return match rollback {
            Ok(_) => Err(format!("{e}\nRolled back the migration. Originals restored.")),
            Err(_) => {
                Err(format!("{e}\nMigration interrupted. Check muster skills history and {folder} before retrying."))
            }
        };
    }
    Ok(format!("Verified one master for {}.\n{}\nUndo with muster skills undo {}", p.name, p.destination, p.id))
}

/// Reconstruct the reverse moves from identities, including interrupted
/// migrations. Never trust paths in a receipt without deriving them again.
pub(super) fn recovery(sys: &dyn System, id: &str, inv: &Inventory) -> Result<Plan> {
    let k = sys.kind();
    let dirs = Dirs::read(sys);
    let folder = receipt_dir(sys, &dirs, id)?;
    let j: Journal = json(sys, &k.join(&folder, "migration.json"))?;
    let mut p = j.plan.clone();
    let mut layout = p.central.take().ok_or(EDITED)?;
    let leaf = k.file_name(&p.destination);
    if p.operation != Operation::Centralize
        || p.id != id
        || p.environment != env(sys)
        || p.store != store(sys, &dirs)?
        || layout.mode == Mode::Independent
        || !layout.reverse.is_empty()
        || layout.sites.len() != j.link_ids.len()
        || !component(&leaf)
        || leaf.starts_with('.')
        || leaf.ends_with(['.', ' '])
        || master_path(sys, &dirs, inv, layout.mode, &leaf)? != p.destination
        || !absent(sys, &k.join(&folder, "restored"))?
    {
        return Err("This migration is no longer active in this environment.".into());
    }
    outside_search_paths(sys, inv, &p.store)?;
    if guard(sys, &dirs, &k.parent(&p.destination).ok_or(EDITED)?, false)? != p.anchor {
        return Err(EDITED.into());
    }
    let master_present = !absent(sys, &p.destination)?;
    let staged = k.join(&folder, "stage");
    let path = if master_present { &p.destination } else { &staged };
    if identical(sys, &dirs, path, &p.digest)? != j.master || (layout.existing.is_some() && !master_present) {
        return Err(EDITED.into());
    }
    if layout.mode == Mode::Universal {
        check_root(sys, &dirs, inv, root(inv, "shared")?, &leaf)?;
    }
    let mut seen = BTreeSet::new();
    let mut readers = BTreeSet::new();
    for key in &p.roots {
        readers.extend(root(inv, key)?.readers.clone());
    }
    p.readers = readers.into_iter().collect();
    for (i, s) in layout.sites.iter().enumerate().rev() {
        let r = root(inv, &s.key)?;
        if s.key == "shared"
            || !seen.insert(s.key.clone())
            || !p.roots.contains(&s.key)
            || s.path != k.join(&r.folder, &leaf)
            || check_root(sys, &dirs, inv, r, &leaf)? != s.parent
            || s.link != j.link_ids[i].is_some()
        {
            return Err(EDITED.into());
        }
        let saved = k.join(&folder, &format!("original-{i}"));
        let link = k.join(&folder, &format!("link-{i}"));
        let mut live = false;
        if let Some(link_id) = &j.link_ids[i] {
            live = absent(sys, &link)?;
            if !link_matches(sys, if live { &s.path } else { &link }, &p.destination, link_id) {
                return Err(EDITED.into());
            }
            if live {
                layout.reverse.push(Move { from: s.path.clone(), to: link, id: link_id.clone(), link: true });
            }
        }
        if let Some(original) = &s.original {
            if !absent(sys, &saved)? {
                if (!live && !absent(sys, &s.path)?) || identical(sys, &dirs, &saved, &p.digest)? != *original {
                    return Err(EDITED.into());
                }
                layout.reverse.push(Move { from: saved, to: s.path.clone(), id: original.clone(), link: false });
            } else if live || identical(sys, &dirs, &s.path, &p.digest)? != *original {
                return Err(EDITED.into());
            }
        } else if !live && !absent(sys, &s.path)? {
            return Err(EDITED.into());
        }
    }
    if master_present && layout.existing.is_none() {
        if !absent(sys, &staged)? {
            return Err(EDITED.into());
        }
        // Additional links from later actions must be undone first.
        for found in inv.found.iter().filter(|f| k.same(&f.real, &p.destination)) {
            if found.managed_by.is_some()
                || std::iter::once(&found.folder).chain(&found.aliases).any(|path| {
                    !k.same(path, &p.destination) && !layout.sites.iter().any(|s| s.link && k.same(path, &s.path))
                })
            {
                return Err("Other readers now depend on this master. Review newer placements first.".into());
            }
        }
        layout.reverse.push(Move { from: p.destination.clone(), to: staged, id: j.master.clone(), link: false });
    }
    if !absent(sys, &k.join(&folder, "verified"))?
        && absent(sys, &k.join(&folder, "restoring"))?
        && layout.reverse.len() != j.moves()
    {
        return Err(EDITED.into());
    }
    p.operation = Operation::Restore;
    p.central = Some(layout);
    Ok(p)
}

pub(super) fn restore(sys: &dyn System, p: &Plan) -> Result<String> {
    let dirs = Dirs::read(sys);
    let folder = receipt_dir(sys, &dirs, &p.id)?;
    let k = sys.kind();
    if undo(sys, &p.id)? != *p {
        return Err(CHANGED.into());
    }
    let marker = k.join(&folder, "restoring");
    if absent(sys, &marker)? {
        sys.write_new(&marker, b"1").map_err(|e| e.to_string())?;
    }
    for m in &p.central.as_ref().ok_or(CHANGED)?.reverse {
        checked_move(sys, &dirs, p, m).map_err(|e| format!("{e}\nRecovery paused. Review muster skills history."))?;
    }
    if !undo(sys, &p.id)?.central.ok_or(CHANGED)?.reverse.is_empty() {
        return Err(CHANGED.into());
    }
    sys.write_new(&k.join(&folder, "restored"), b"1").map_err(|e| e.to_string())?;
    Ok(format!("Restored the original layout of {}. Recovery records remain at {folder}.", p.name))
}

pub(super) fn status(sys: &dyn System, folder: &str, id: &str, p: &Plan, inv: &Inventory) -> Result<Placement> {
    let k = sys.kind();
    let mut destination = p.destination.clone();
    let status = if !absent(sys, &k.join(folder, "restored"))? {
        "Original layout restored"
    } else if absent(sys, &k.join(folder, "migration.json"))? {
        destination = folder.into();
        "Staging interrupted · originals kept"
    } else if recovery(sys, id, inv).is_err() {
        "Changed or missing · review"
    } else if absent(sys, &k.join(folder, "verified"))? || !absent(sys, &k.join(folder, "restoring"))? {
        "Interrupted · recovery available"
    } else {
        "Centralized · recovery available"
    };
    Ok(Placement { id: id.to_string(), destination, status: status.into() })
}

/// Keep the original preference record immutable. Resolve it only through
/// a completed migration of that exact folder, so undo restores it too.
pub(super) fn follow_preference(sys: &dyn System, name: &str, mut pref: Preference) -> Result<Preference> {
    if sys.folder_id(&pref.source).ok().as_ref() == Some(&pref.source_id) {
        return Ok(pref);
    }
    if let Some((master, id)) = migrated_master(sys, &pref.source, Some((name, &pref.source_id)))? {
        pref.source = master;
        pref.source_id = id;
    }
    Ok(pref)
}

fn migrated_master(
    sys: &dyn System,
    source: &str,
    preferred: Option<(&str, &str)>,
) -> Result<Option<(String, String)>> {
    let k = sys.kind();
    let dirs = Dirs::read(sys);
    if !dirs.in_home(source) {
        return Ok(None);
    }
    let base = store(sys, &dirs)?;
    for id in entries(sys, &base)?.into_iter().rev().filter(|v| v.starts_with(|c: char| c.is_ascii_digit())) {
        let folder = receipt_dir(sys, &dirs, &id)?;
        if absent(sys, &k.join(&folder, "verified"))? || !absent(sys, &k.join(&folder, "restoring"))? {
            continue;
        }
        let Ok(j) = json::<Journal>(sys, &k.join(&folder, "migration.json")) else {
            continue;
        };
        let Some(l) = j.plan.central.as_ref() else {
            continue;
        };
        let matches = l.sites.iter().any(|s| {
            k.same(&s.path, source)
                && match preferred {
                    Some((name, original)) => j.plan.name == name && s.original.as_deref() == Some(original),
                    None => l.mode == Mode::Universal && !s.link && s.original.is_some(),
                }
        });
        if matches
            && j.plan.operation == Operation::Centralize
            && j.plan.environment == env(sys)
            && j.plan.id == id
            && guard(sys, &dirs, &j.plan.destination, false)
                .is_ok_and(|(path, id)| k.same(&path, &j.plan.destination) && id == j.master)
        {
            return Ok(Some((j.plan.destination, j.master)));
        }
    }
    Ok(None)
}
