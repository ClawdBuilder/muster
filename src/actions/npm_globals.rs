//! Reinstall explicitly confirmed public packages into another nvm prefix.
//! Keep the old installation intact. Removal is always a separate action.
use super::{Action, Dirs, FileKind, How, InstallKind, Item, Plan, System, SystemKind, Verb, npm, nvm};
use crate::system::resolve;

const PUBLIC: &str = "https://registry.npmjs.org";

fn prefix<'a>(sys: &dyn System, root: &str, node: &'a str) -> Option<&'a str> {
    let dir = node.strip_suffix("/bin/node")?;
    let version = dir.strip_prefix(&format!("{root}/versions/node/v"))?;
    semver::Version::parse(version).ok()?;
    let (real, info) = resolve(sys, node).ok()?;
    (info.kind == FileKind::File && real == node).then_some(dir)
}

fn names(sys: &dyn System, dir: &str) -> Result<Vec<String>, String> {
    let folder = format!("{dir}/lib/node_modules");
    let mut names = Vec::new();
    let read = |p: &str| sys.list(p).map_err(|_| "Could not read the global npm packages.".to_owned());
    let entries = match sys.info(&folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(names),
        _ if resolve(sys, &folder).is_ok_and(|(real, info)| real == folder && info.kind == FileKind::Folder) => {
            read(&folder)?
        }
        _ => return Err("Cannot verify the global npm folder.".into()),
    };
    for name in entries {
        if name.starts_with('.') || matches!(name.as_str(), "npm" | "corepack") {
            continue;
        }
        if name.starts_with('@') {
            let scope = format!("{folder}/{name}");
            if !sys.info(&scope).is_ok_and(|info| info.kind == FileKind::Folder) {
                return Err("Cannot verify a linked npm scope.".into());
            }
            for part in read(&scope)? {
                if !part.starts_with('.') {
                    names.push(format!("{name}/{part}"));
                }
            }
        } else {
            names.push(name);
        }
    }
    if names.len() > 512 || names.iter().any(|s| s.len() > 214 || !crate::catalog::is_package(s)) {
        return Err("Check the package names in this installation manually.".into());
    }
    names.sort();
    Ok(names)
}

fn record(sys: &dyn System, dir: &str, name: &str) -> Option<npm::Record> {
    let file = format!("{dir}/lib/node_modules/{name}/package.json");
    let (real, info) = resolve(sys, &file).ok()?;
    if file != real || info.kind != FileKind::File {
        return None;
    }
    let raw = sys.read(&file, 1024 * 1024).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    if json
        .get("_resolved")
        .is_some_and(|s| !s.as_str().is_some_and(|url| url.starts_with("https://registry.npmjs.org/")))
        || json.get("_from").is_some_and(|s| {
            !s.as_str().is_some_and(|from| {
                from == name
                    || from
                        .strip_prefix(name)
                        .and_then(|tail| tail.strip_prefix('@'))
                        .is_some_and(|v| semver::Version::parse(v).is_ok())
            })
        })
    {
        return None;
    }
    let record = npm::parse_record(&json)?;
    (record.name == name && semver::Version::parse(&record.version).is_ok()).then_some(record)
}

pub(super) fn removal_warning(sys: &dyn System, item: &Item) -> Option<String> {
    let from = item.paths.found.strip_suffix("/bin/node")?;
    let names = match names(sys, from) {
        Ok(names) if names.is_empty() => return None,
        Ok(names) => names,
        Err(why) => return Some(format!("{why} Removal can delete global packages.")),
    };
    Some(format!(
        "This version contains {} global packages including any private or linked copies. Review them before removing it. {}",
        names.len(),
        names.join(", ")
    ))
}

pub(super) fn plan(sys: &dyn System, dirs: &Dirs, item: &Item) -> Result<Plan, String> {
    let invalid = "Select an inactive version from the same Linux or WSL nvm installation as the active Node.js.";
    if sys.kind() != SystemKind::Linux || item.install.kind != InstallKind::Nvm || item.system.kind != sys.kind() {
        return Err(invalid.into());
    }
    let root = nvm::root_folder(sys, dirs).ok_or(invalid)?;
    let node = item.paths.shadowed_by.as_deref().ok_or(invalid)?;
    let from = prefix(sys, &root, &item.paths.found).ok_or(invalid)?;
    let to = prefix(sys, &root, node).ok_or(invalid)?;
    if from == to || item.install.prefix.as_deref() != Some(&root) || !dirs.in_home(to) || !sys.can_write(to) {
        return Err(invalid.into());
    }
    let path = sys.env("PATH").unwrap_or_default();
    let active = path
        .split(':')
        .map(|bin| format!("{}/node", bin.trim_end_matches('/')))
        .find(|p| resolve(sys, p).is_ok_and(|(_, i)| i.kind == FileKind::File && i.executable));
    if active.as_deref() != Some(node) {
        return Err("The active Node.js version changed. Refresh and try again.".into());
    }
    if item.is_held()
        || crate::holds::read(sys, dirs)?
            .iter()
            .any(|entry| entry.path().is_some_and(|p| p == node || p == item.paths.found))
    {
        return Err("One of the Node.js versions is held. Review the hold first.".into());
    }
    let cli = format!("{to}/lib/node_modules/npm/bin/npm-cli.js");
    if !resolve(sys, &cli).is_ok_and(|(real, i)| real == cli && i.kind == FileKind::File) {
        return Err("Cannot verify npm in the active Node.js installation.".into());
    }
    let mut specs = Vec::new();
    let mut skipped = Vec::new();
    let dest = names(sys, to)?;
    for name in names(sys, from)? {
        if dest.contains(&name) {
            continue;
        }
        let source = record(sys, from, &name).filter(|r| {
            !r.private
                && [from, to].iter().all(|dir| matches!(npm::policy(sys, dir, r, None), npm::RegistryPolicy::Public))
        });
        if let Some(r) = source {
            specs.push(format!("{}@{}", r.name, r.version));
        } else {
            skipped.push(name);
        }
    }
    if specs.is_empty() {
        return Err(if skipped.is_empty() {
            "No missing packages. The original version has been kept.".into()
        } else {
            format!(
                "Only private, linked or unverified packages remain. Check these manually before removing Node.js.\n{}",
                skipped.join(", ")
            )
        });
    }
    let mut command = vec![
        node.to_owned(),
        cli,
        "install".into(),
        "--global".into(),
        "--prefix".into(),
        to.into(),
        format!("--registry={PUBLIC}"),
        "--no-audit".into(),
        "--no-fund".into(),
        "--".into(),
    ];
    command.extend(specs.clone());
    let source = sys.kind().file_name(from);
    let target = sys.kind().file_name(to);
    let action = Action {
        verb: Verb::Migrate,
        how: How::Run,
        command,
        display: Some(format!("npm install -g --prefix {to} {}", specs.join(" "))),
        text: None,
    };
    let mut warnings =
        vec!["Only confirm if these packages came from public npm. Installation scripts may run.".into()];
    if !skipped.is_empty() {
        warnings.push(format!("Skipped. Review separately before removal: {}", skipped.join(", ")));
    }
    Ok(Plan {
        verb: Verb::Migrate,
        item: item.clone(),
        action,
        changes: vec![
            format!("Reinstall {} missing packages from public npm for Node.js {target}.", specs.len()),
            format!("Keep Node.js {source}, its packages and the current default."),
        ],
        warnings,
        blocked: None,
        path_setup: None,
        fingerprint: None,
    })
}

pub(super) fn verify(sys: &dyn System, plan: &Plan) -> Result<String, String> {
    let command = &plan.action.command;
    let to = command.first().and_then(|p| p.strip_suffix("/bin/node")).ok_or("Missing destination")?;
    let specs = command.iter().skip_while(|s| s.as_str() != "--").skip(1);
    let mut count = 0;
    for spec in specs {
        let (name, version) = spec.rsplit_once('@').ok_or("Missing package version")?;
        if !record(sys, to, name).is_some_and(|r| r.version == version) {
            return Err(format!(
                "npm finished but {spec} could not be verified. Check both installations before removing anything."
            ));
        }
        count += 1;
    }
    Ok(format!(
        "Verified {count} global packages on Node.js {}. The original installation was kept.",
        sys.kind().file_name(to)
    ))
}
