//! npm global packages that no catalog entry names.
//!
//! A command belongs to a package when it leads into the package's folder
//! under `node_modules`: by a link on Linux, by the launcher npm writes on
//! Windows. The package's own `package.json` gives its name and version;
//! nothing is run.

use super::{LatestSource, ManagerClaim, manager_actions};
use crate::catalog::is_package;
use crate::model::{Evidence, Install, InstallKind, Installed, Owner};
use crate::platform::SystemKind;
use crate::probe::LatestJobKind;
use crate::probe::identify::package_folder;
use crate::probe::path_scan::Found;
use crate::probe::version::looks_like_version;
use crate::system::System;

/// npm's own commands and the package of Node.js's package managers. They
/// stay with whatever installed Node.js.
const NOT_CLAIMED: [&str; 3] = ["npm", "npx", "corepack"];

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

/// The package a Windows launcher starts, from the path written in it.
fn package_of_launcher(sys: &dyn System, found: &Found) -> Option<String> {
    let lower = found.path.to_lowercase();
    if ![".cmd", ".ps1"].iter().any(|ext| lower.ends_with(ext)) {
        return None;
    }
    let launcher = sys.read(&found.path, 16 * 1024).ok()?;
    let text = String::from_utf8_lossy(&launcher).replace('/', "\\");
    let start = text.to_lowercase().find("\\node_modules\\")?;
    let rest: String = text[start..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'')).collect();
    package_in(SystemKind::Windows, &rest)
}

/// What a package's `package.json` says.
struct Record {
    name: String,
    version: String,
    /// True when `package.json` marks the package as private (not published to
    /// the public npm registry).
    private: bool,
    /// The registry it is published to, when it is not the public one.
    registry: Option<String>,
}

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

/// Claims a command that leads into an npm global package. `npm` is the
/// npm PATH leads to, which updates and removes it.
pub fn claim<'a>(sys: &dyn System, npm: Option<&str>, found: &Found) -> Option<ManagerClaim<'a>> {
    let kind = sys.kind();
    if NOT_CLAIMED.iter().any(|name| kind.name_key(name) == kind.name_key(&found.name)) {
        return None;
    }
    let by_link = || {
        let real = found.real.as_ref().ok()?;
        let package = package_in(kind, real)?;
        let (root, prefix) = package_folder(kind, real, &package)?;
        Some((package, root, prefix))
    };
    let by_launcher = || {
        if kind != SystemKind::Windows {
            return None;
        }
        let package = package_of_launcher(sys, found)?;
        let root = kind.join(&found.folder, &format!("node_modules/{package}"));
        Some((package, root, found.folder.clone()))
    };
    let (package, root, prefix) = by_link().or_else(by_launcher)?;
    if NOT_CLAIMED.contains(&package.as_str()) {
        return None;
    }
    let file = kind.join(&root, "package.json");
    let record = read_record(sys, &file).filter(|record| record.name == package)?;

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
    let unpublished = record.private && record.registry.is_none();
    if unpublished {
        evidence.push(Evidence::new("private", "true", format!("`private` in {file}")));
    }
    let target = format!("{package}@latest");
    let update = ["install", "-g", target.as_str()];
    let actions =
        manager_actions(npm, "npm", (!unpublished).then_some(update.as_slice()), &["uninstall", "-g", &package]);
    let main = package.rsplit('/').next().unwrap_or(&package).to_string();
    let latest = if unpublished {
        LatestSource::None
    } else {
        LatestSource::Job(LatestJobKind::Npm { package: package.clone(), registry: record.registry })
    };
    Some(ManagerClaim {
        group: format!("npm:{}:{package}", kind.key(&prefix)),
        main,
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
}
