//! Tools installed with `uv tool install`.
//!
//! uv keeps each tool in a folder of its own with a receipt,
//! `uv-receipt.toml`, that names the package and the commands it put on
//! PATH. The installed version is in the package's `METADATA` file. Nothing
//! is run.

use super::{LatestSource, ManagerClaim, manager_actions};
use crate::catalog::Catalog;
use crate::latest::{self, LIMIT};
use crate::model::{Evidence, Install, InstallKind, Installed, Latest, Owner};
use crate::platform::{Dirs, SystemKind};
use crate::probe::LatestJobKind;
use crate::probe::path_scan::Found;
use crate::probe::version::looks_like_version;
use crate::system::System;

/// The most muster reads of a receipt or of a `METADATA` file.
const FILE_CAP: usize = 256 * 1024;

/// uv's tools folder: `UV_TOOL_DIR`, else its default.
pub fn tools_folder(sys: &dyn System, dirs: &Dirs) -> Option<String> {
    let kind = sys.kind();
    let var = |name: &str| sys.env(name).filter(|value| !value.trim().is_empty());
    if let Some(folder) = var("UV_TOOL_DIR") {
        return Some(kind.clean(&folder));
    }
    match kind {
        SystemKind::Linux => var("XDG_DATA_HOME")
            .map(|base| kind.join(&base, "uv/tools"))
            .or_else(|| dirs.expand("~/.local/share/uv/tools")),
        SystemKind::Windows => dirs.expand("{appdata}/uv/tools"),
    }
}

/// True for a Python package name that is safe to pass as one argument and
/// to put in an address.
fn is_python_package(name: &str) -> bool {
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A Python package name in the form used for comparing: lower case, with
/// `-`, `_` and `.` the same.
fn normalised(name: &str) -> String {
    name.to_lowercase().replace(['-', '.'], "_")
}

/// One tool in uv's tools folder.
struct Tool {
    folder: String,
    package: String,
    /// The commands uv put on PATH, as written in the receipt.
    entrypoints: Vec<String>,
    /// A package name in the receipt, independently of the folder name.
    verified: bool,
    /// True only when the receipt clearly names a package from the public
    /// PyPI index alone.
    public_pypi: bool,
    /// The installed version and the file it was read from, or why it could
    /// not be read.
    version: Result<(String, String), String>,
}

fn is_public_index(value: &str) -> bool {
    matches!(value.trim().trim_end_matches('/'), "https://pypi.org/simple" | "https://pypi.org")
}

fn requirement_is_public(req: &toml::Table) -> bool {
    for (key, value) in req {
        match key.as_str() {
            "name" | "extras" | "marker" | "features" => {}
            "specifier" if value.as_str().is_some_and(|s| !s.contains([':', '/', '@'])) => {}
            "editable" => {
                if value.as_bool() != Some(false) {
                    return false;
                }
            }
            "index" | "registry" => {
                let Some(url) = value.as_str() else { return false };
                if !is_public_index(url) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

fn public_options(table: &toml::Table) -> bool {
    table.iter().all(|(key, value)| match key.as_str() {
        "index" | "default-index" | "index-url" | "registry" => value.as_str().is_some_and(is_public_index),
        "options" => value.as_table().is_some_and(public_options),
        "requirements" | "entrypoints" => true,
        "no-index" => value.as_bool() == Some(false),
        _ => {
            !key.contains("index")
                && !matches!(key.as_str(), "find-links" | "sources" | "source" | "path" | "git" | "url")
        }
    })
}

/// What muster read about `uv tool`.
pub struct Inventory {
    tools: Vec<Tool>,
    /// The uv that PATH leads to.
    uv: Option<String>,
}

impl Inventory {
    /// Reads every tool's receipt and version.
    pub fn load(sys: &dyn System, dirs: &Dirs, uv: Option<String>) -> Option<Inventory> {
        let kind = sys.kind();
        let root = tools_folder(sys, dirs)?;
        let private_index_env = [
            "UV_DEFAULT_INDEX",
            "UV_INDEX_URL",
            "UV_INDEX",
            "UV_EXTRA_INDEX_URL",
            "UV_FIND_LINKS",
            "UV_NO_INDEX",
            "PIP_INDEX_URL",
            "PIP_EXTRA_INDEX_URL",
        ]
        .into_iter()
        .filter_map(|key| sys.env(key))
        .any(|value| !value.trim().is_empty() && !is_public_index(&value));
        let mut tools = Vec::new();
        for name in sys.list(&root).ok()? {
            let folder = kind.join(&root, &name);
            let receipt = kind.join(&folder, "uv-receipt.toml");
            let Ok(content) = sys.read(&receipt, FILE_CAP + 1) else { continue };
            if content.len() > FILE_CAP {
                continue;
            }
            let Some(table) = std::str::from_utf8(&content).ok().and_then(|text| text.parse::<toml::Table>().ok())
            else {
                continue;
            };
            let tool = table.get("tool");
            let requirements = tool.and_then(|tool| tool.get("requirements")).and_then(toml::Value::as_array);
            let requirement = requirements
                .filter(|requirements| requirements.len() == 1)
                .and_then(|requirements| requirements.first())
                .and_then(toml::Value::as_table);
            let requirement_name = requirement
                .and_then(|first| first.get("name"))
                .and_then(toml::Value::as_str)
                .filter(|package| is_python_package(package));
            let package = requirement_name.unwrap_or(&name).to_string();
            let entrypoint_values =
                tool.and_then(|tool| tool.get("entrypoints")).and_then(toml::Value::as_array).into_iter().flatten();
            let mut entrypoints = Vec::new();
            let mut entrypoints_agree = true;
            for entry in entrypoint_values {
                if let Some(path) = entry.get("install-path").and_then(toml::Value::as_str) {
                    entrypoints.push(kind.clean(path));
                }
                if let Some(from) = entry.get("from").and_then(toml::Value::as_str)
                    && normalised(from) != normalised(&package)
                {
                    entrypoints_agree = false;
                }
            }
            let verified = requirement_name.is_some() && entrypoints_agree;
            let public_pypi = verified
                && requirement.is_some_and(requirement_is_public)
                && tool.and_then(toml::Value::as_table).is_some_and(public_options)
                && !private_index_env;
            let version = read_version(sys, &folder, &package);
            tools.push(Tool { folder, package, entrypoints, verified, public_pypi, version });
        }
        Some(Inventory { tools, uv })
    }

    /// Claims a command that uv put on PATH: a link into a tool's folder, or
    /// a file a receipt names.
    pub fn claim<'a>(&self, sys: &dyn System, catalog: &'a Catalog, found: &Found) -> Option<ManagerClaim<'a>> {
        let kind = sys.kind();
        let paths = || std::iter::once(&found.path).chain(&found.also);
        let tool = self.tools.iter().find(|tool| {
            let by_link = found.is_link && found.real.as_ref().is_ok_and(|real| kind.is_under(real, &tool.folder));
            by_link || paths().any(|path| tool.entrypoints.iter().any(|entry| kind.same(entry, path)))
        })?;
        let package = &tool.package;
        let receipt = kind.join(&tool.folder, "uv-receipt.toml");
        let mut evidence = vec![
            Evidence::new("identified", format!("uv tool {package}"), format!("read from {receipt}")),
            Evidence::new("owner", "uv tool", "uv installed it into a folder of its own"),
        ];
        let installed = match &tool.version {
            Ok((version, file)) => {
                evidence.push(Evidence::new("installed version", version.clone(), format!("read from {file}")));
                Installed::read(version.clone())
            }
            Err(reason) => Installed::cannot_tell(reason.clone()),
        };
        let safe = is_python_package(package);
        let actions = if safe {
            manager_actions(
                self.uv.as_deref(),
                "uv",
                Some(&["tool", "upgrade", package]),
                &["tool", "uninstall", package],
            )
        } else {
            Vec::new()
        };
        let latest = if safe && tool.public_pypi {
            LatestSource::Job(LatestJobKind::PyPi { package: package.clone() })
        } else {
            LatestSource::None
        };
        Some(ManagerClaim {
            group: format!("uv:{}", kind.key(&tool.folder)),
            main: kind.file_name(&tool.folder),
            display_name: None,
            entry: catalog.entries_named(kind, &found.name).into_iter().find(|entry| {
                tool.verified && entry.uv_tool.as_ref().is_some_and(|name| normalised(name) == normalised(package))
            }),
            owner: Owner::Manager { id: "uv-tools".to_string(), name: "uv tool".to_string() },
            install: Install {
                kind: InstallKind::UvTool,
                package: Some(package.clone()),
                prefix: None,
                requested: None,
            },
            installed,
            evidence,
            latest,
            actions,
            passive: None,
        })
    }
}

/// The installed version of a tool's package, from the `METADATA` file of
/// its `.dist-info` folder.
fn read_version(sys: &dyn System, folder: &str, package: &str) -> Result<(String, String), String> {
    let kind = sys.kind();
    let sites: Vec<String> = match kind {
        SystemKind::Windows => vec![kind.join(folder, "Lib/site-packages")],
        SystemKind::Linux => {
            let lib = kind.join(folder, "lib");
            let mut pythons: Vec<String> = sys.list(&lib).unwrap_or_default();
            pythons.sort();
            pythons
                .iter()
                .filter(|name| name.starts_with("python"))
                .map(|name| kind.join(&kind.join(&lib, name), "site-packages"))
                .collect()
        }
    };
    let wanted = normalised(package);
    for site in &sites {
        for name in sys.list(site).unwrap_or_default() {
            let Some(stem) = name.strip_suffix(".dist-info") else { continue };
            if !stem
                .match_indices('-')
                .any(|(at, _)| at > 0 && at + 1 < stem.len() && normalised(&stem[..at]) == wanted)
            {
                continue;
            }
            let file = kind.join(&kind.join(site, &name), "METADATA");
            let Ok(content) = sys.read(&file, FILE_CAP) else { continue };
            let text = String::from_utf8_lossy(&content);
            let version = text
                .lines()
                .take_while(|line| !line.is_empty())
                .find_map(|line| line.strip_prefix("Version:"))
                .map(str::trim)
                .filter(|version| looks_like_version(version));
            if let Some(version) = version {
                return Ok((version.to_string(), file));
            }
        }
    }
    Err(format!("no METADATA file of {package} with a version was found in {folder}"))
}

/// Reads the newest release of a package on PyPI.
pub fn check_latest(sys: &dyn System, package: &str) -> (Latest, Vec<Evidence>) {
    let url = format!("https://pypi.org/pypi/{package}/json");
    let answer = match sys.web_get(&url, LIMIT, true) {
        Ok(answer) => answer,
        Err(error) => return (latest::not_reached(&url, error), Vec::new()),
    };
    if let Some(refused) = latest::refused(&url, &answer) {
        return (refused, Vec::new());
    }
    let json: Option<serde_json::Value> = serde_json::from_str(&answer.body).ok();
    let version = json.as_ref().and_then(|json| json.get("info")?.get("version")?.as_str().map(str::to_string));
    let (mut latest, evidence) = match version {
        Some(version) if looks_like_version(&version) => {
            let evidence = Evidence::new("latest version", version.clone(), format!("from {url}"));
            (Latest::read(version), vec![evidence])
        }
        Some(_) => {
            (Latest::cannot_tell(format!("the newest release of {package} on pypi.org is not a version")), Vec::new())
        }
        None => (Latest::cannot_tell("the answer from pypi.org does not name a version"), Vec::new()),
    };
    latest.source = Some("pypi.org".to_string());
    (latest, evidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_python_names_the_way_pip_does() {
        assert_eq!(normalised("Typing-Extensions"), normalised("typing_extensions"));
        assert_eq!(normalised("zope.interface"), "zope_interface");
        assert!(is_python_package("ruff") && is_python_package("zope.interface"));
        assert!(!is_python_package("-r") && !is_python_package("a b") && !is_python_package("x/y"));
    }
}
