//! npm global packages.
//!
//! This is the one place that knows how a command on PATH leads to an npm
//! global package, and the one place that builds npm's update and remove
//! commands. Both the catalog (for an entry that names its npm package) and
//! the npm adapter (for any other global package) use it.
//!
//! A command belongs to a package when it leads into the package's folder
//! under `node_modules`: by a link on Linux, by the launcher npm writes on
//! Windows. The package's own `package.json` gives its name and version;
//! nothing is run.

use super::{LatestSource, ManagerClaim, manager_actions};
use crate::catalog::is_package;
use crate::model::{Action, Evidence, Install, InstallKind, Installed, Owner};
use crate::platform::SystemKind;
use crate::probe::LatestJobKind;
use crate::probe::path_scan::Found;
use crate::probe::version::looks_like_version;
use crate::system::System;

/// npm's own commands and the package of Node.js's package managers. They
/// stay with whatever installed Node.js.
const NOT_CLAIMED: [&str; 3] = ["npm", "npx", "corepack"];

/// How much of a launcher is read.
const LAUNCHER_CAP: usize = 16 * 1024;

/// What a package's `package.json` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub name: String,
    pub version: String,
    /// True when `package.json` marks the package as private (not published
    /// to the public npm registry).
    pub private: bool,
    /// The registry it is published to, when it is not the public one.
    pub registry: Option<String>,
}

/// An npm global package that a command on PATH leads to.
#[derive(Clone, Debug)]
pub struct Located {
    /// The package's name, such as `prettier` or `@openai/codex`.
    pub package: String,
    /// The package's own folder, inside `node_modules`.
    pub root: String,
    /// The npm folder the package is installed under.
    pub prefix: String,
    /// The `package.json` the package was confirmed by.
    pub file: String,
    pub record: Record,
}

/// The package a path inside `node_modules` belongs to: the first folder
/// after `node_modules`, or the first two for a scoped package.
fn package_in(kind: SystemKind, path: &str) -> Option<String> {
    let sep = kind.sep();
    let marker = format!("{sep}node_modules{sep}");
    let position = kind.name_key(path).find(&kind.name_key(&marker))?;
    let mut parts = path[position + marker.len()..].split(sep);
    let first = parts.next()?;
    let package = if first.starts_with('@') { format!("{first}/{}", parts.next()?) } else { first.to_string() };
    is_package(&package).then_some(package)
}

/// For a file inside `.../node_modules/<package>/...`: the package's folder
/// and the npm folder it is installed under.
fn package_folder(kind: SystemKind, real: &str, package: &str) -> Option<(String, String)> {
    let sep = kind.sep();
    let package = package.replace('/', &sep.to_string());
    let marker = format!("{sep}node_modules{sep}{package}{sep}");
    let position = kind.name_key(real).find(&kind.name_key(&marker))?;
    let root = real[..position + marker.len() - 1].to_string();
    let above = &real[..position];
    let prefix = match kind.file_name(above).as_str() {
        "lib" => kind.parent(above)?,
        _ => above.to_string(),
    };
    Some((root, prefix))
}

/// The package a launcher starts, from the path written in it. With
/// `wanted`, only that package counts.
fn package_of_launcher(sys: &dyn System, found: &Found, wanted: Option<&str>) -> Option<String> {
    let launcher = sys.read(&found.path, LAUNCHER_CAP).ok()?;
    let text = String::from_utf8_lossy(&launcher).replace('/', "\\");
    if let Some(wanted) = wanted {
        let marker = format!("\\node_modules\\{}\\", wanted.replace('/', "\\")).to_lowercase();
        return text.to_lowercase().contains(&marker).then(|| wanted.to_string());
    }
    let start = text.to_lowercase().find("\\node_modules\\")?;
    let rest: String = text[start..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'')).collect();
    package_in(SystemKind::Windows, &rest)
}

/// Reads a `package.json`. It must hold a name and a version.
fn read_record(sys: &dyn System, path: &str) -> Option<Record> {
    let content = sys.read(path, 1024 * 1024).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&content).ok()?;
    let private = json.get("private").and_then(serde_json::Value::as_bool).unwrap_or(false);
    let registry = json
        .get("publishConfig")
        .and_then(|config| config.get("registry"))
        .and_then(serde_json::Value::as_str)
        .filter(|url| url.starts_with("https://") && url.len() > "https://".len() && !url.contains(char::is_whitespace))
        .map(str::to_string);
    Some(Record {
        name: json.get("name")?.as_str()?.to_string(),
        version: json.get("version")?.as_str()?.to_string(),
        private,
        registry,
    })
}

/// The npm global package a command on PATH leads to, confirmed by the
/// package's own `package.json`.
///
/// `wanted` is the package a catalog entry names. Without it, the package is
/// read from the path, and only a Windows `.cmd` or `.ps1` file is read as a
/// launcher. With it, only that package counts, and any file of the entry's
/// name is read as a launcher, as npm on Windows also writes one without an
/// extension.
pub fn locate(sys: &dyn System, found: &Found, wanted: Option<&str>) -> Option<Located> {
    let kind = sys.kind();
    let by_link = || {
        let real = found.real.as_ref().ok()?;
        let package = match wanted {
            Some(wanted) => wanted.to_string(),
            None => package_in(kind, real)?,
        };
        let (root, prefix) = package_folder(kind, real, &package)?;
        Some((package, root, prefix))
    };
    let by_launcher = || {
        let lower = found.path.to_lowercase();
        let windows_launcher = kind == SystemKind::Windows && [".cmd", ".ps1"].iter().any(|ext| lower.ends_with(ext));
        if wanted.is_none() && !windows_launcher {
            return None;
        }
        let package = package_of_launcher(sys, found, wanted)?;
        let root = kind.join(&found.folder, &format!("node_modules/{package}"));
        Some((package, root, found.folder.clone()))
    };
    let (package, root, prefix) = by_link().or_else(by_launcher)?;
    let file = kind.join(&root, "package.json");
    let record = read_record(sys, &file).filter(|record| record.name == package)?;
    Some(Located { package, root, prefix, file, record })
}

/// npm's update and remove for a global package: `npm install -g
/// <package>@<tag>` and `npm uninstall -g <package>`. Without npm on PATH,
/// a hint with the command. `allow_update` is false for a package that is
/// not published anywhere npm can update it from.
pub fn actions(npm: Option<&str>, package: &str, tag: &str, allow_update: bool) -> Vec<Action> {
    let target = format!("{package}@{tag}");
    let update = ["install", "-g", target.as_str()];
    manager_actions(npm, "npm", allow_update.then_some(update.as_slice()), &["uninstall", "-g", package])
}

/// Claims a command that leads into an npm global package. `npm` is the
/// npm PATH leads to, which updates and removes it.
pub fn claim<'a>(sys: &dyn System, npm: Option<&str>, found: &Found) -> Option<ManagerClaim<'a>> {
    let kind = sys.kind();
    if NOT_CLAIMED.iter().any(|name| kind.name_key(name) == kind.name_key(&found.name)) {
        return None;
    }
    let Located { package, prefix, file, record, .. } = locate(sys, found, None)?;
    if NOT_CLAIMED.contains(&package.as_str()) {
        return None;
    }

    let mut evidence = vec![
        Evidence::new("identified", format!("npm package {package}"), format!("read from {file}")),
        Evidence::new("owner", "npm", "it is an npm global package"),
    ];
    let installed = if looks_like_version(&record.version) {
        evidence.push(Evidence::new("installed version", record.version.clone(), format!("read from {file}")));
        Installed::read(record.version.clone())
    } else {
        Installed::cannot_tell(format!("{file} does not hold a version"))
    };
    if let Some(registry) = &record.registry {
        evidence.push(Evidence::new("registry", registry.clone(), format!("`publishConfig` in {file}")));
    }
    // A private package is never asked about on the public registry.
    let unpublished = record.private && record.registry.is_none();
    if unpublished {
        evidence.push(Evidence::new("private", "true", format!("`private` in {file}")));
    }
    let actions = actions(npm, &package, "latest", !unpublished);
    let main = package.rsplit('/').next().unwrap_or(&package).to_string();
    let latest = if unpublished {
        LatestSource::None
    } else {
        LatestSource::Job(LatestJobKind::Npm { package: package.clone(), registry: record.registry })
    };
    Some(ManagerClaim {
        group: format!("npm:{}:{package}", kind.key(&prefix)),
        main,
        display_name: None,
        entry: None,
        owner: Owner::Npm,
        install: Install { kind: InstallKind::Npm, package: Some(package), prefix: Some(prefix), requested: None },
        installed,
        evidence,
        latest,
        actions,
        passive: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{How, Verb};
    use crate::system::fake::FakeSystem;

    #[test]
    fn finds_the_package_of_a_path() {
        let linux = "/home/sam/.nvm/versions/node/v26.1.0/lib/node_modules/@biomejs/biome/bin/biome";
        assert_eq!(package_in(SystemKind::Linux, linux).as_deref(), Some("@biomejs/biome"));
        let nested = "/usr/lib/node_modules/prettier/node_modules/other/x.js";
        assert_eq!(package_in(SystemKind::Linux, nested).as_deref(), Some("prettier"));
        let windows = r"C:\Users\sam\AppData\Roaming\npm\node_modules\prettier\bin\prettier.cjs";
        assert_eq!(package_in(SystemKind::Windows, windows).as_deref(), Some("prettier"));
        assert_eq!(package_in(SystemKind::Linux, "/home/sam/.local/bin/tool"), None);
        assert_eq!(package_in(SystemKind::Linux, "/x/node_modules/Bad Name/y"), None);
    }

    #[test]
    fn finds_the_package_folder_on_both_systems() {
        let linux = package_folder(
            SystemKind::Linux,
            "/home/sam/.nvm/versions/node/v26.1.0/lib/node_modules/@openai/codex/bin/codex.js",
            "@openai/codex",
        );
        assert_eq!(
            linux,
            Some((
                "/home/sam/.nvm/versions/node/v26.1.0/lib/node_modules/@openai/codex".to_string(),
                "/home/sam/.nvm/versions/node/v26.1.0".to_string()
            ))
        );
        let windows = package_folder(
            SystemKind::Windows,
            r"C:\Users\sam\AppData\Roaming\npm\node_modules\droid\bin\droid.js",
            "droid",
        );
        assert_eq!(
            windows,
            Some((
                r"C:\Users\sam\AppData\Roaming\npm\node_modules\droid".to_string(),
                r"C:\Users\sam\AppData\Roaming\npm".to_string()
            ))
        );
        assert_eq!(package_folder(SystemKind::Linux, "/usr/lib/node_modules/droid-extra/x.js", "droid"), None);
    }

    #[test]
    fn reads_a_package_json() {
        let mut sys = FakeSystem::new(SystemKind::Linux);
        let path = "/lib/node_modules/tool/package.json";
        sys.add_file(path, r#"{"name": "tool", "version": "1.2.3", "private": true}"#);
        let record = read_record(&sys, path).unwrap();
        assert_eq!((record.name.as_str(), record.version.as_str(), record.private), ("tool", "1.2.3", true));
        assert_eq!(record.registry, None);

        sys.add_file(path, r#"{"name": "tool", "publishConfig": {"registry": "https://npm.example.com/"}}"#);
        assert_eq!(read_record(&sys, path), None, "a package.json without a version is not read");

        let registry = r#"{"name": "t", "version": "1", "publishConfig": {"registry": "http://npm.example.com/"}}"#;
        sys.add_file(path, registry);
        assert_eq!(read_record(&sys, path).unwrap().registry, None, "only an https registry is kept");
    }

    #[test]
    fn builds_npm_commands_or_a_hint() {
        let run = actions(Some("/usr/bin/npm"), "@openai/codex", "latest", true);
        let commands: Vec<_> = run.iter().map(|action| (action.verb, action.command.join(" "))).collect();
        assert_eq!(
            commands,
            [
                (Verb::Update, "/usr/bin/npm install -g @openai/codex@latest".to_string()),
                (Verb::Remove, "/usr/bin/npm uninstall -g @openai/codex".to_string())
            ]
        );

        let private = actions(Some("/usr/bin/npm"), "tool", "latest", false);
        assert_eq!(private.len(), 1);
        assert_eq!(private[0].verb, Verb::Remove);

        let hint = actions(None, "droid", "next", true);
        assert_eq!(hint.len(), 1);
        assert_eq!((hint[0].verb, hint[0].how), (Verb::Update, How::Hint));
        assert_eq!(
            hint[0].text.as_deref(),
            Some("npm was not found on PATH. With npm, the command is: npm install -g droid@next")
        );
    }
}
