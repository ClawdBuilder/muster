//! On-demand local evidence. No agent invocation, catalog lookups or network.
use super::{
    discover::{self, Found},
    tree::{Snapshot, Tree, hash},
};
use crate::actions::sharing::{self, Placement, Preference};
use crate::model::SystemRef;
use crate::platform::{Dirs, SystemKind};
use crate::system::System;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Candidate {
    name: String,
    environment: String,
    path: String,
    aliases: Vec<String>,
    agents: Vec<String>,
    managed: Option<String>,
    linked: bool,
    #[serde(default)]
    master: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    snapshot: Option<Snapshot>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Copy {
    pub environment: String,
    pub path: String,
    pub aliases: Vec<String>,
    pub agents: Vec<String>,
    pub relation: String,
    pub changes: Vec<String>,
    pub managed: Option<String>,
    pub linked: bool,
    pub readable: bool,
    pub master: Option<String>,
    pub mode: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Location {
    pub key: String,
    pub path: String,
    pub readers: Vec<String>,
    pub status: String,
    pub preferred: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub format: u8,
    pub name: String,
    pub local: String,
    pub preferred: Option<Preference>,
    pub copies: Vec<Copy>,
    pub locations: Vec<Location>,
    pub placements: Vec<Placement>,
    pub notes: Vec<String>,
}

fn candidate(sys: &dyn System, f: &Found) -> Candidate {
    let mut managed = f.managed_by.clone();
    let snapshot = Tree::read(sys, &f.real).ok().map(|tree| {
        if tree.protected()
            || f.name.eq_ignore_ascii_case("rex")
            || sys.kind().file_name(&f.folder).eq_ignore_ascii_case("rex")
        {
            managed = Some("installer or integration".into());
        }
        tree.snapshot(sys.kind())
    });
    let dirs = Dirs::read(sys);
    let k = sys.kind();
    let mode = k.parent(&f.real).and_then(|parent| {
        if dirs.home.as_ref().is_some_and(|h| k.same(&parent, &k.join(h, ".agents/skills"))) {
            Some("Universal".to_string())
        } else if dirs.data.as_ref().is_some_and(|d| k.same(&parent, &k.join(d, "skills"))) {
            Some("Selective".to_string())
        } else {
            None
        }
    });
    Candidate {
        master: mode.as_ref().map(|_| f.real.clone()),
        mode,
        name: f.name.clone(),
        environment: SystemRef::read(sys).label(),
        path: f.folder.clone(),
        aliases: f.aliases.clone(),
        agents: f.agents.clone(),
        managed,
        linked: !f.aliases.is_empty() || !sys.kind().same(&f.folder, &f.real),
        snapshot,
    }
}

/// The WSL peer gets only a hex key, never an interpolated name or filesystem path.
pub(crate) fn export(sys: &dyn System, key: &str) -> Result<String, String> {
    if sys.kind() != SystemKind::Linux || !crate::wsl::valid_key(key) {
        return Err("Invalid comparison request.".into());
    }
    let inv = discover::inventory(sys, &Dirs::read(sys));
    let items: Vec<_> =
        inv.found.iter().filter(|f| hash(f.name.as_bytes()) == key).take(13).map(|f| candidate(sys, f)).collect();
    if items.len() > 12 {
        return Err("Too many WSL candidates.".into());
    }
    let data = serde_json::to_string(&items).map_err(|e| e.to_string())?;
    if data.len() > crate::wsl::SKILL_LIMIT {
        return Err("WSL preview is too large.".into());
    }
    Ok(format!("{}\n{data}", crate::wsl::SKILL_MARKER))
}

fn compare(c: &Candidate, reference: Option<&Snapshot>, first: bool) -> Copy {
    let mut changes = Vec::new();
    let relation = match (reference, &c.snapshot) {
        (_, None) => "Unreadable or incomplete",
        (_, Some(_)) if first => "Comparison base",
        (None, _) => "Cannot compare",
        (Some(a), Some(b)) => {
            changes = a.diff(b);
            if changes.is_empty() {
                "Same files"
            } else if changes.iter().all(|s| s.ends_with(" · line endings only")) {
                "Only line endings differ"
            } else {
                "Different"
            }
        }
    };
    Copy {
        environment: c.environment.clone(),
        path: c.path.clone(),
        aliases: c.aliases.clone(),
        agents: c.agents.clone(),
        managed: c.managed.clone(),
        linked: c.linked,
        master: c.master.clone(),
        mode: c.mode.clone(),
        readable: c.snapshot.is_some(),
        relation: relation.into(),
        changes,
    }
}

pub fn inspect(sys: &dyn System, selector: &str, wsl: bool) -> Result<Report, String> {
    let dirs = Dirs::read(sys);
    let k = sys.kind();
    let inv = discover::inventory(sys, &dirs);
    let explicit = inv.found.iter().find(|f| {
        k.same(&f.folder, selector) || k.same(&f.real, selector) || f.aliases.iter().any(|a| k.same(a, selector))
    });
    let name = explicit.map_or(selector, |f| &f.name).to_owned();
    let mut notes = Vec::new();
    let preferred = sharing::preference(sys, &name).unwrap_or_else(|e| {
        notes.push(e);
        None
    });
    let active = preferred.as_ref().and_then(|p| {
        inv.found.iter().find(|f| {
            f.name == name && k.same(&p.source, &f.real) && sys.folder_id(&f.real).ok().as_ref() == Some(&p.source_id)
        })
    });
    if preferred.is_some() && active.is_none() {
        notes.push(
            "Preferred source missing or replaced. Other copies are preserved. Choose a new source by path.".into(),
        );
    }
    let base = explicit.or(active);
    let mut found: Vec<_> = inv.found.iter().filter(|f| f.name == name).collect();
    found.sort_by_key(|f| !base.is_some_and(|b| b.folder == f.folder));
    if found.len() > 12 {
        notes.push("Showing the first 12 local copies. Select a folder for a specific comparison.".into());
    }
    let mut candidates: Vec<_> = found.iter().take(12).map(|f| candidate(sys, f)).collect();
    if let (Some(p), Some(_)) = (&preferred, active)
        && candidates.iter().any(|c| {
            (c.path == p.source || c.master.as_ref() == Some(&p.source))
                && c.snapshot.as_ref().is_some_and(|s| s.digest != p.digest)
        })
    {
        notes.push("Preferred source has changed since selection. Review before sharing.".into());
    }
    if wsl && k == SystemKind::Windows {
        match crate::wsl::skill_snapshot(sys, &hash(name.as_bytes())) {
            Ok(rows) => candidates.extend(rows.into_iter().filter(|c| c.name == name)),
            Err(e) => notes.push(e),
        }
    }
    if candidates.is_empty() && preferred.is_none() && notes.is_empty() {
        return Err("No matching installation found. Check the skill name or path.".into());
    }
    let first = candidates.first().and_then(|c| c.snapshot.as_ref());
    let copies = candidates.iter().enumerate().map(|(i, c)| compare(c, first, i == 0)).collect();
    let mut locations = Vec::new();
    for r in &inv.roots {
        let count = found
            .iter()
            .filter(|f| std::iter::once(&f.folder).chain(&f.aliases).any(|p| k.is_under(p, &r.folder)))
            .count();
        let linked =
            !r.incomplete && crate::system::resolve(sys, &r.folder).is_ok_and(|(real, _)| !k.same(&real, &r.folder));
        let occupied = !r.incomplete
            && found.first().is_some_and(|f| {
                let destination = k.join(&r.folder, &k.file_name(&f.folder));
                !matches!(sys.info(&destination),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            });
        let elsewhere: Vec<_> = inv
            .roots
            .iter()
            .filter(|other| {
                !k.same(&r.folder, &other.folder)
                    && other.readers.iter().any(|reader| r.readers.contains(reader))
                    && found
                        .iter()
                        .any(|f| std::iter::once(&f.folder).chain(&f.aliases).any(|p| k.is_under(p, &other.folder)))
            })
            .map(|other| other.key.as_str())
            .collect();
        let status = if count > 1 {
            "Multiple copies"
        } else if count > 0 {
            "Found"
        } else if r.incomplete || linked {
            "Unknown · check folder"
        } else if occupied {
            "Occupied · check folder"
        } else {
            "No copy found"
        };
        let default = preferred.as_ref().is_some_and(|p| p.roots.contains(&r.key));
        locations.push(Location {
            key: r.key.clone(),
            path: r.folder.clone(),
            readers: r.readers.clone(),
            status: if count == 0 && !elsewhere.is_empty() && !r.incomplete && !linked && !occupied {
                format!("No copy here · readers may use {}", elsewhere.join(", "))
            } else {
                status.into()
            },
            preferred: default,
        });
    }
    let placements = sharing::history(sys, Some(&name)).unwrap_or_else(|e| {
        notes.push(e);
        vec![]
    });
    Ok(Report { format: 1, name, local: SystemRef::read(sys).label(), preferred, copies, locations, placements, notes })
}

impl Report {
    pub fn summary(&self) -> String {
        let mut lines = self.notes.clone();
        if let Some(p) = &self.preferred {
            lines.push(format!("Preferred   {}\nDefaults    {}", p.source, p.roots.join(", ")));
        }
        for (i, c) in self.copies.iter().enumerate() {
            let managed = c.managed.as_ref().map(|s| format!(" · managed by {s}")).unwrap_or_default();
            let linked = match c.mode.as_deref() {
                Some("Universal") => " · Universal",
                Some("Selective") => " · Selective",
                _ if c.linked => " · linked",
                _ => "",
            };
            lines.push(format!(
                "{}  {} · {} · {}{managed}{linked}",
                i + 1,
                c.environment,
                c.agents.join(", "),
                c.relation
            ));
        }
        lines.push(format!("\nSearch folders · {}", self.local));
        for r in &self.locations {
            lines.push(format!(
                "{}{}   {} · {}",
                if r.preferred { "★ " } else { "" },
                r.key,
                r.status,
                r.readers.join(", ")
            ));
        }
        lines.push("Possible readers only. Custom settings and precedence can change what loads.".into());
        if !self.placements.is_empty() {
            lines.push(format!("Saved placements   {}", self.placements.len()));
        }
        lines.join("\n")
    }
    pub fn details(&self) -> String {
        let mut lines = vec![];
        for (i, c) in self.copies.iter().enumerate() {
            lines.push(format!("{}  {} · {}\n{}", i + 1, c.environment, c.relation, c.path));
            if let Some(master) = &c.master {
                lines.push(format!("Master   {master}"));
            }
            lines.extend(c.aliases.iter().map(|p| format!("Also   {p}")));
            lines.extend(c.changes.clone());
        }
        for p in &self.placements {
            lines.push(format!("{}   {}\n{}", p.id, p.status, p.destination));
        }
        lines.push("\nLocal search paths".into());
        for r in &self.locations {
            lines.push(format!("{}   {}", r.key, r.path));
        }
        lines.join("\n")
    }
    pub fn text(&self) -> String {
        format!("{}\n{}\n\n{}", self.name, self.summary(), self.details())
    }
}
