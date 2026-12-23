//! Read-only discovery of the skills installed for the common coding agents.
//!
//! [`scan`] looks only at each agent's own skills folder and at the `skills`
//! folders of the plugins that `installed_plugins.json` names. Nothing is
//! run and nothing is changed. One [`Found`] is one physical skill folder:
//! other paths that resolve to the same folder, such as links from another
//! agent's folder, become [`Found::aliases`].

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;

use crate::platform::{Dirs, SystemKind};
use crate::system::{FileKind, System, resolve};

/// How deep below a skills root categories may nest.
const MAX_DEPTH: usize = 3;
/// The entries of one folder looked at; more are ignored.
pub(crate) const MAX_ENTRIES: usize = 128;
/// Bound the walk even when a root holds only empty category trees.
const MAX_CATEGORIES: usize = 512;
/// The skills recorded in one scan; more are ignored.
const MAX_SKILLS: usize = 512;
/// The bytes of a SKILL.md read.
const READ_LIMIT: usize = 32 * 1024;
/// The bytes of an installed_plugins.json read.
const PLUGINS_LIMIT: usize = 512 * 1024;
/// The plugin install paths walked per agent.
const MAX_PLUGINS: usize = 32;
/// The bounds of the display text.
const NAME_LIMIT: usize = 120;
const DESCRIPTION_LIMIT: usize = 400;

/// One physical skill folder and the agents that offer it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// The skill's name, from SKILL.md or the folder name.
    pub name: String,
    /// One display line about what the skill does.
    pub description: String,
    /// The agents whose skills folders offer the skill.
    pub agents: Vec<String>,
    /// The skill folder as first found: the one holding SKILL.md.
    pub folder: String,
    /// The same folder with links followed.
    pub real: String,
    /// The other paths that resolve to the same folder.
    pub aliases: Vec<String>,
    /// The agent whose installation keeps the skill, when the skill is not the user's own.
    pub managed_by: Option<String>,
}

/// One skills root to walk.
struct Source {
    root: String,
    agent: &'static str,
    /// Set for skills an installation, not the user, put there.
    managed: Option<&'static str>,
    /// The top-level entries of a user root whose skills are managed.
    specials: &'static [&'static str],
}

/// One skill path found, before the paths are grouped.
struct Raw {
    folder: String,
    real: String,
    agent: &'static str,
    managed: Option<&'static str>,
    name: String,
    description: String,
}

struct Ctx<'a> {
    sys: &'a dyn System,
    kind: SystemKind,
    /// The real folders already walked, to stop loops and repeated walks.
    visited: HashSet<String>,
    raws: Vec<Raw>,
    incomplete: bool,
}

/// Finds the skills in the user's own locations, in a fixed order.
pub(super) fn scan(sys: &dyn System, dirs: &Dirs) -> Vec<Found> {
    inventory(sys, dirs).found
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Root {
    pub key: String,
    pub folder: String,
    pub readers: Vec<String>,
    pub incomplete: bool,
}

pub(crate) struct Inventory {
    pub found: Vec<Found>,
    pub roots: Vec<Root>,
    pub managed_roots: Vec<String>,
}

pub(crate) fn inventory(sys: &dyn System, dirs: &Dirs) -> Inventory {
    let kind = sys.kind();
    let home = dirs.home.as_deref();
    let mut ctx = Ctx { sys, kind, visited: HashSet::new(), raws: Vec::new(), incomplete: false };

    // The user's own skill folders, in a fixed order.
    let mut sources: Vec<Source> = Vec::new();
    let mut plugin_jsons: Vec<(String, &'static str)> = Vec::new();
    if let Some(base) = agent_base(sys, kind, "CODEX_HOME", home, ".codex") {
        sources.push(Source {
            root: kind.join(&base, "skills"),
            agent: "codex",
            managed: None,
            specials: &[".system"],
        });
        plugin_jsons.push((kind.join(&base, "plugins/installed_plugins.json"), "codex"));
    }
    if let Some(base) = agent_base(sys, kind, "CLAUDE_CONFIG_DIR", home, ".claude") {
        sources.push(Source {
            root: kind.join(&base, "skills"),
            agent: "claude",
            managed: None,
            specials: &["synced"],
        });
        plugin_jsons.push((kind.join(&base, "plugins/installed_plugins.json"), "claude"));
    }
    if let Some(base) = agent_base(sys, kind, "PI_CODING_AGENT_DIR", home, ".pi/agent") {
        sources.push(Source { root: kind.join(&base, "skills"), agent: "pi", managed: None, specials: &[] });
    }
    if let Some(home) = home {
        for (folder, agent) in
            [(".agents/skills", "Shared"), (".hermes/skills", "hermes"), (".cursor/skills", "cursor")]
        {
            sources.push(Source { root: kind.join(home, folder), agent, managed: None, specials: &[] });
        }
    }
    if let Some(base) = agent_base(sys, kind, "XDG_CONFIG_HOME", home, ".config") {
        sources.push(Source {
            root: kind.join(&base, "opencode/skills"),
            agent: "opencode",
            managed: None,
            specials: &[],
        });
    }

    let mut roots = Vec::new();
    for source in &sources {
        ctx.incomplete = false;
        walk_root(&mut ctx, source);
        let key = source.agent.to_ascii_lowercase();
        // These are possible readers, never proof of invocation. A root
        // may have further readers via local configuration or a new agent.
        let readers = match source.agent {
            "Shared" => vec!["codex", "pi", "opencode", "antigravity"],
            "claude" if home.is_some_and(|p| kind.same(&source.root, &kind.join(p, ".claude/skills"))) => {
                vec!["claude", "opencode"]
            }
            other => vec![other],
        };
        roots.push(Root {
            key,
            folder: source.root.clone(),
            readers: readers.into_iter().map(String::from).collect(),
            incomplete: ctx.incomplete,
        });
    }
    let physical: Vec<_> = roots
        .iter()
        .map(|r| {
            if !remote_unc(kind, &r.folder)
                && let Ok((real, _)) = resolve(sys, &r.folder)
            {
                return kind.key(&real);
            }
            kind.key(&r.folder)
        })
        .collect();
    for i in 0..roots.len() {
        let readers: Vec<_> = roots
            .iter()
            .zip(&physical)
            .filter(|(_, id)| **id == physical[i])
            .flat_map(|(r, _)| r.readers.clone())
            .collect();
        for reader in readers {
            if !roots[i].readers.contains(&reader) {
                roots[i].readers.push(reader);
            }
        }
    }
    let mut managed_roots: Vec<_> =
        sources.iter().flat_map(|s| s.specials.iter().map(|special| kind.join(&s.root, special))).collect();
    for (json, agent) in &plugin_jsons {
        if let Some(plugins) = kind.parent(json) {
            managed_roots.push(plugins);
        }
        for root in plugin_skill_roots(sys, kind, json) {
            managed_roots.push(root.clone());
            walk_root(&mut ctx, &Source { root, agent, managed: Some(agent), specials: &[] });
        }
    }

    let mut found = group(ctx.raws, kind);
    for f in &mut found {
        if f.managed_by.is_none() && managed_roots.iter().any(|managed| kind.is_under(&f.real, managed)) {
            f.managed_by = Some("installer".into());
        }
    }
    Inventory { found, roots, managed_roots }
}

/// The agent's own base folder: its env override, or the given home folder.
fn agent_base(sys: &dyn System, kind: SystemKind, env_name: &str, home: Option<&str>, in_home: &str) -> Option<String> {
    match sys.env(env_name).filter(|s| !s.is_empty()) {
        Some(value) => {
            (kind.is_absolute(&value) && !kind.components(&value).1.any(|p| p == "..")).then(|| kind.clean(&value))
        }
        None => home.map(|home| kind.join(home, in_home)),
    }
}

/// Walks one skills root: the entries themselves and the categories below.
fn walk_root(ctx: &mut Ctx<'_>, source: &Source) {
    if !ctx.kind.is_absolute(&source.root) || remote_unc(ctx.kind, &source.root) {
        ctx.incomplete = true;
        return;
    }
    let Ok((real_root, root_info)) = resolve(ctx.sys, &source.root) else {
        // Absence must be distinguishable from a broken or inaccessible parent.
        let (mut current, parts) = ctx.kind.components(&source.root);
        ctx.incomplete = true;
        for part in parts {
            current = ctx.kind.join(&current, part);
            match ctx.sys.info(&current) {
                Ok(i) if i.kind == FileKind::Folder => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    ctx.incomplete = false;
                    break;
                }
                _ => break,
            }
        }
        return;
    };
    if root_info.kind != FileKind::Folder || remote_unc(ctx.kind, &real_root) {
        ctx.incomplete = true;
        return;
    }
    // A second agent can be configured to read the same physical root.
    ctx.visited.clear();
    walk_entries(ctx, &source.root, &real_root, 0, source.managed, source.agent, source.specials);
}

/// Walks the entries of one folder: skills are recorded, categories are
/// entered up to [`MAX_DEPTH`]. A link is followed into its own tree only
/// while it stays inside the root; a link out of the root is followed only
/// when it is one single skill.
fn walk_entries(
    ctx: &mut Ctx<'_>,
    folder: &str,
    real_root: &str,
    depth: usize,
    managed: Option<&'static str>,
    agent: &'static str,
    specials: &'static [&'static str],
) {
    if depth > MAX_DEPTH || ctx.raws.len() >= MAX_SKILLS || ctx.visited.len() >= MAX_CATEGORIES {
        ctx.incomplete = true;
        return;
    }
    let kind = ctx.kind;
    let Ok((real, info)) = resolve(ctx.sys, folder) else {
        ctx.incomplete = true;
        return;
    };
    if info.kind != FileKind::Folder || remote_unc(kind, &real) || !ctx.visited.insert(kind.key(&real)) {
        return;
    }
    let Ok(mut names) = ctx.sys.list(folder) else {
        ctx.incomplete = true;
        return;
    };
    ctx.incomplete |= names.len() > MAX_ENTRIES;
    names.sort();
    names.truncate(MAX_ENTRIES);
    for name in names {
        if ctx.raws.len() >= MAX_SKILLS {
            ctx.incomplete = true;
            return;
        }
        let is_special = depth == 0 && specials.iter().any(|special| kind.name_key(special) == kind.name_key(&name));
        if name.starts_with('.') && !is_special {
            continue;
        }
        let managed = if is_special { Some(agent) } else { managed };
        let path = kind.join(folder, &name);
        let Ok(info) = ctx.sys.info(&path) else {
            ctx.incomplete = true;
            continue;
        };
        match info.kind {
            FileKind::Link => {
                let Ok((real, real_info)) = resolve(ctx.sys, &path) else {
                    ctx.incomplete = true;
                    continue;
                };
                if remote_unc(kind, &real) {
                    ctx.incomplete = true;
                    continue;
                }
                if real_info.kind != FileKind::Folder {
                    continue;
                }
                if has_skill_md(ctx, &real) {
                    record(ctx, &path, &real, agent, managed);
                } else if depth < MAX_DEPTH && kind.is_under(&real, real_root) {
                    walk_entries(ctx, &path, real_root, depth + 1, managed, agent, specials);
                } else {
                    ctx.incomplete = true;
                }
            }
            FileKind::Folder => {
                if has_skill_md(ctx, &path) {
                    let Ok((real, _)) = resolve(ctx.sys, &path) else {
                        ctx.incomplete = true;
                        continue;
                    };
                    record(ctx, &path, &real, agent, managed);
                } else if depth < MAX_DEPTH {
                    walk_entries(ctx, &path, real_root, depth + 1, managed, agent, specials);
                } else {
                    ctx.incomplete = true;
                }
            }
            _ => {}
        }
    }
}

/// Records one path to a skill and reads its SKILL.md.
fn record(ctx: &mut Ctx<'_>, folder: &str, real: &str, agent: &'static str, managed: Option<&'static str>) {
    let (name, description) = read_skill(ctx.sys, ctx.kind, folder).unwrap_or_else(|| {
        ctx.incomplete = true;
        (display_name(&ctx.kind.file_name(folder)), String::new())
    });
    ctx.raws.push(Raw { folder: folder.to_string(), real: real.to_string(), agent, managed, name, description });
}

/// Read only a plain skill manifest. A linked folder is resolved separately.
fn has_skill_md(ctx: &mut Ctx<'_>, folder: &str) -> bool {
    match ctx.sys.info(&ctx.kind.join(folder, "SKILL.md")) {
        Ok(info) if info.kind == FileKind::File => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        _ => {
            ctx.incomplete = true;
            false
        }
    }
}

/// A skill's name and description: the YAML frontmatter of its SKILL.md, or
/// a fallback when there is none or it does not parse.
fn read_skill(sys: &dyn System, kind: SystemKind, folder: &str) -> Option<(String, String)> {
    let fallback = display_name(&kind.file_name(folder));
    let path = kind.join(folder, "SKILL.md");
    let bytes = sys.read(&path, READ_LIMIT).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let (mut name, mut description, mut body) = (None, None, None);
    if let Some((yaml, rest)) = split_frontmatter(&text) {
        body = Some(rest);
        if let Ok(front) = serde_yaml_ng::from_str::<Frontmatter>(&yaml) {
            name = front.name.map(|name| clean_text(&name, NAME_LIMIT)).filter(|name| !name.is_empty());
            description = front
                .description
                .map(|description| clean_text(&description, DESCRIPTION_LIMIT))
                .filter(|description| !description.is_empty());
        }
    }
    let body = body.as_deref().unwrap_or(text.as_ref());
    let name =
        name.unwrap_or_else(|| first_heading(body).map(|line| clean_text(&line, NAME_LIMIT)).unwrap_or(fallback));
    let description = description
        .unwrap_or_else(|| first_body_line(body).map(|line| clean_text(&line, DESCRIPTION_LIMIT)).unwrap_or_default());
    Some((name, description))
}

/// Splits the YAML frontmatter between the opening `---` and a closing `---`
/// or `...` from the body. None when the file does not open one.
fn split_frontmatter(text: &str) -> Option<(String, String)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    if lines.next()?.trim_end_matches(['\r', '\n']) != "---" {
        return None;
    }
    let mut yaml = String::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if matches!(line.trim_end_matches(['\r', '\n']), "---" | "...") {
            closed = true;
            break;
        }
        yaml.push_str(line);
    }
    closed.then(|| (yaml, lines.collect()))
}

#[derive(Default, Deserialize)]
struct Frontmatter {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

/// The first `# Heading` in the body, without its hashes.
fn first_heading(body: &str) -> Option<String> {
    body.lines().find_map(|line| {
        let rest = line.trim().strip_prefix('#')?.trim_start_matches('#').trim();
        (!rest.is_empty()).then(|| rest.to_string())
    })
}

/// The first line of the body that says something.
fn first_body_line(body: &str) -> Option<String> {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("---"))
        .map(str::to_string)
}

/// A folder name as a display name: separators become spaces.
fn display_name(folder: &str) -> String {
    let text: String = folder.chars().map(|c| if matches!(c, '-' | '_') { ' ' } else { c }).collect();
    clean_text(&text, NAME_LIMIT)
}

/// One display line: control characters become spaces, whitespace runs are
/// collapsed, and the text is cut at `limit` characters.
fn clean_text(text: &str, limit: usize) -> String {
    let mut cleaned = String::new();
    let mut space = false;
    for c in text.chars() {
        if cleaned.len() >= limit {
            break;
        }
        if c.is_control() || c.is_whitespace() {
            if !space {
                cleaned.push(' ');
                space = true;
            }
        } else {
            cleaned.push(c);
            space = false;
        }
    }
    cleaned.trim().to_string()
}

/// A Windows UNC path leads to another machine: never scanned.
fn remote_unc(kind: SystemKind, path: &str) -> bool {
    kind == SystemKind::Windows && path.starts_with(r"\\")
}

/// The `skills` folders of the plugins whose install paths
/// `installed_plugins.json` names, at most [`MAX_PLUGINS`].
fn plugin_skill_roots(sys: &dyn System, kind: SystemKind, json_path: &str) -> Vec<String> {
    if !kind.is_absolute(json_path) || remote_unc(kind, json_path) {
        return vec![];
    }
    let Ok(bytes) = sys.read(json_path, PLUGINS_LIMIT) else { return Vec::new() };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return Vec::new() };
    let Some(entries) = value.get("plugins").unwrap_or(&value).as_object() else { return Vec::new() };
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for plugin in entries.values().flat_map(|v| v.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(v))) {
        let Some(install) = plugin.get("installPath").and_then(serde_json::Value::as_str) else { continue };
        if !kind.is_absolute(install) || remote_unc(kind, install) {
            continue;
        }
        let root = kind.join(&kind.clean(install), "skills");
        if seen.insert(kind.key(&root)) {
            roots.push(root);
            if roots.len() >= MAX_PLUGINS {
                break;
            }
        }
    }
    roots
}

/// Groups the paths by the real folder they resolve to. The first path found
/// names the row; the others are its aliases.
fn group(raws: Vec<Raw>, kind: SystemKind) -> Vec<Found> {
    let mut by_real: BTreeMap<String, Vec<Raw>> = BTreeMap::new();
    for raw in raws {
        by_real.entry(kind.key(&raw.real)).or_default().push(raw);
    }
    let mut found: Vec<Found> = by_real
        .into_values()
        .filter_map(|group| {
            let mut group = group.into_iter();
            let first = group.next()?;
            let mut agents = vec![first.agent.to_string()];
            let mut aliases: Vec<String> = Vec::new();
            let mut managed = first.managed;
            for raw in group {
                if !agents.contains(&raw.agent.to_string()) {
                    agents.push(raw.agent.to_string());
                }
                if !kind.same(&raw.folder, &first.folder) && !aliases.iter().any(|alias| kind.same(alias, &raw.folder))
                {
                    aliases.push(raw.folder.clone());
                }
                if managed.is_none() {
                    managed = raw.managed;
                }
            }
            Some(Found {
                name: first.name,
                description: first.description,
                agents,
                folder: first.folder,
                real: first.real,
                aliases,
                managed_by: managed.map(str::to_string),
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| kind.key(&a.folder).cmp(&kind.key(&b.folder))));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Dirs;
    use crate::system::fake::FakeSystem;

    fn linux() -> FakeSystem {
        let mut sys = FakeSystem::new(SystemKind::Linux);
        sys.set_env("HOME", "/home/sam");
        sys
    }

    #[test]
    fn finds_a_user_skill_and_reads_its_frontmatter() {
        let mut sys = linux();
        sys.add_file(
            "/home/sam/.claude/skills/web-search/SKILL.md",
            "---\nname: web-search\ndescription: |\n  Searches the web\n  for pages.\n---\n\nUse it.\n",
        );
        let found = scan(&sys, &Dirs::read(&sys));
        assert_eq!(found.len(), 1);
        let skill = &found[0];
        assert_eq!(skill.name, "web-search");
        assert_eq!(skill.description, "Searches the web for pages.");
        assert_eq!(skill.agents, ["claude"]);
        assert_eq!(skill.folder, "/home/sam/.claude/skills/web-search");
        assert_eq!(skill.real, "/home/sam/.claude/skills/web-search");
        assert!(skill.aliases.is_empty());
        assert_eq!(skill.managed_by, None);
    }

    #[test]
    fn paths_that_resolve_to_one_folder_are_aliases_of_one_skill() {
        let mut sys = linux();
        sys.add_file(
            "/home/sam/.claude/skills/web-search/SKILL.md",
            "---\nname: web-search\ndescription: Searches.\n---\n",
        );
        sys.add_link("/home/sam/.pi/agent/skills/web-search", "/home/sam/.claude/skills/web-search");
        sys.add_link("/home/sam/.pi/agent/skills/search", "/home/sam/.claude/skills/web-search");
        let found = scan(&sys, &Dirs::read(&sys));
        assert_eq!(found.len(), 1);
        let skill = &found[0];
        assert_eq!(skill.agents, ["claude", "pi"]);
        assert_eq!(skill.folder, "/home/sam/.claude/skills/web-search");
        assert_eq!(skill.aliases, ["/home/sam/.pi/agent/skills/search", "/home/sam/.pi/agent/skills/web-search"]);
    }

    #[test]
    fn synced_and_system_skills_are_managed_by_their_agent() {
        let mut sys = linux();
        sys.add_file(
            "/home/sam/.claude/skills/synced/bucket/report/SKILL.md",
            "---\nname: report\ndescription: Write reports.\n---\n",
        );
        sys.add_file(
            "/home/sam/.codex/skills/.system/plugins/acme/slides/SKILL.md",
            "---\nname: slides\ndescription: Build slides.\n---\n",
        );
        sys.add_file("/home/sam/.codex/skills/.hidden/secret/SKILL.md", "---\nname: secret\n---\n");
        let found = scan(&sys, &Dirs::read(&sys));
        let names: Vec<&str> = found.iter().map(|skill| skill.name.as_str()).collect();
        assert_eq!(names, ["report", "slides"]);
        let report = found.iter().find(|skill| skill.name == "report").unwrap();
        assert_eq!(report.agents, ["claude"]);
        assert_eq!(report.managed_by.as_deref(), Some("claude"));
        let slides = found.iter().find(|skill| skill.name == "slides").unwrap();
        assert_eq!(slides.agents, ["codex"]);
        assert_eq!(slides.managed_by.as_deref(), Some("codex"));
    }

    #[test]
    fn plugin_skills_are_read_from_install_paths_only() {
        let mut sys = linux();
        sys.add_file(
            "/home/sam/.claude/plugins/installed_plugins.json",
            r#"{"version":2,"plugins":{"acme@market": [{"installPath": "/home/sam/.claude/plugins/acme/market/1.2.3", "version": "1.2.3"}]}}"#,
        );
        sys.add_file(
            "/home/sam/.claude/plugins/acme/market/1.2.3/skills/slides/SKILL.md",
            "---\nname: slides\ndescription: Build slides.\n---\n",
        );
        sys.add_file("/home/sam/.claude/plugins/acme/market/1.0.0/skills/old/SKILL.md", "---\nname: old\n---\n");
        sys.add_file("/home/sam/.codex/plugins/installed_plugins.json", "not json");
        let found = scan(&sys, &Dirs::read(&sys));
        assert_eq!(found.len(), 1);
        let skill = &found[0];
        assert_eq!(skill.name, "slides");
        assert_eq!(skill.agents, ["claude"]);
        assert_eq!(skill.managed_by.as_deref(), Some("claude"));
    }

    #[test]
    fn env_overrides_move_the_roots() {
        let mut sys = linux();
        sys.set_env("CODEX_HOME", "/opt/codex");
        sys.add_file("/opt/codex/skills/thing/SKILL.md", "---\nname: thing\n---\n");
        sys.add_file("/home/sam/.codex/skills/other/SKILL.md", "---\nname: other\n---\n");
        let found = scan(&sys, &Dirs::read(&sys));
        let names: Vec<&str> = found.iter().map(|skill| skill.name.as_str()).collect();
        assert_eq!(names, ["thing"]);
    }

    #[test]
    fn falls_back_when_the_frontmatter_is_missing_or_malformed() {
        let mut sys = linux();
        sys.add_file("/home/sam/.claude/skills/web-search/SKILL.md", "# Web Search\n\nSearches the web.\n");
        sys.add_file("/home/sam/.claude/skills/my-cool_skill/SKILL.md", "---\nname: [\n---\n\nWrites poems.\n");
        let found = scan(&sys, &Dirs::read(&sys));
        assert_eq!(found.len(), 2);
        let web = found.iter().find(|skill| skill.folder.ends_with("web-search")).unwrap();
        assert_eq!(web.name, "Web Search");
        assert_eq!(web.description, "Searches the web.");
        let poems = found.iter().find(|skill| skill.folder.ends_with("my-cool_skill")).unwrap();
        assert_eq!(poems.name, "my cool skill");
        assert_eq!(poems.description, "Writes poems.");
    }

    #[test]
    fn depth_and_entry_caps_bound_the_scan() {
        let mut sys = linux();
        sys.add_file("/home/sam/.claude/skills/p/q/r/ok/SKILL.md", "---\nname: deep-ok\n---\n");
        sys.add_file("/home/sam/.claude/skills/p/q/r/s/deep/SKILL.md", "---\nname: too-deep\n---\n");
        for i in 0..200 {
            sys.add_file(
                &format!("/home/sam/.agents/skills/{i:03}/SKILL.md"),
                &format!("---\nname: skill-{i:03}\n---\n"),
            );
        }
        let found = scan(&sys, &Dirs::read(&sys));
        let names: Vec<&str> = found.iter().map(|skill| skill.name.as_str()).collect();
        assert!(names.contains(&"deep-ok"));
        assert!(!names.contains(&"too-deep"));
        assert!(names.contains(&"skill-000"));
        assert!(!names.contains(&"skill-199"));
        assert_eq!(found.len(), 129);
    }

    #[test]
    fn links_outside_the_root_are_followed_only_to_a_single_skill() {
        let mut sys = linux();
        sys.add_file("/home/sam/elsewhere/demo/SKILL.md", "---\nname: demo\n---\n");
        sys.add_link("/home/sam/.pi/agent/skills/demo", "/home/sam/elsewhere/demo");
        sys.add_file("/home/sam/elsewhere/bag/inside/SKILL.md", "---\nname: hidden\n---\n");
        sys.add_link("/home/sam/.pi/agent/skills/bag", "/home/sam/elsewhere/bag");
        sys.add_link("/home/sam/.pi/agent/skills/back", "/home/sam/.pi/agent/skills");
        let found = scan(&sys, &Dirs::read(&sys));
        let names: Vec<&str> = found.iter().map(|skill| skill.name.as_str()).collect();
        assert_eq!(names, ["demo"]);
        assert_eq!(found[0].folder, "/home/sam/.pi/agent/skills/demo");
        assert_eq!(found[0].real, "/home/sam/elsewhere/demo");
        assert_eq!(found[0].agents, ["pi"]);
    }

    #[test]
    fn windows_skips_unc_roots_and_groups_case_insensitively() {
        let mut sys = FakeSystem::new(SystemKind::Windows);
        sys.set_env("USERPROFILE", r"C:\Users\sam");
        sys.set_env("CODEX_HOME", r"\\server\share\codex");
        sys.add_file(r"C:\Users\sam\.claude\skills\slides\SKILL.md", "---\nname: slides\n---\n");
        sys.add_link(r"C:\Users\sam\.pi\agent\skills\SLIDES", r"c:\users\sam\.claude\skills\slides");
        sys.add_file(r"\\server\share\codex\skills\remote\SKILL.md", "---\nname: remote\n---\n");
        let found = scan(&sys, &Dirs::read(&sys));
        assert_eq!(found.len(), 1);
        let skill = &found[0];
        assert_eq!(skill.name, "slides");
        assert_eq!(skill.folder, r"C:\Users\sam\.claude\skills\slides");
        assert_eq!(skill.aliases, [r"C:\Users\sam\.pi\agent\skills\SLIDES"]);
        assert_eq!(skill.agents, ["claude", "pi"]);
    }

    #[test]
    fn display_text_is_cleaned_and_bounded() {
        let mut sys = linux();
        let long = "x".repeat(200);
        sys.add_file(
            "/home/sam/.claude/skills/format/SKILL.md",
            &format!("---\nname: {long}\ndescription: Short.\n---\n"),
        );
        sys.add_file("/home/sam/.claude/skills/clean/SKILL.md", "# Clean\n\nhas \u{1b}red\u{7} text\n");
        let found = scan(&sys, &Dirs::read(&sys));
        let format = found.iter().find(|skill| skill.folder.ends_with("format")).unwrap();
        assert_eq!(format.name, "x".repeat(120));
        assert_eq!(format.description, "Short.");
        let clean = found.iter().find(|skill| skill.folder.ends_with("clean")).unwrap();
        assert_eq!(clean.name, "Clean");
        assert_eq!(clean.description, "has red text");
    }

    #[test]
    fn nothing_is_found_without_a_home() {
        let sys = FakeSystem::new(SystemKind::Linux);
        assert!(scan(&sys, &Dirs::read(&sys)).is_empty());
    }
}
