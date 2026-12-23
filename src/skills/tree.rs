//! One bounded tree walk for upstream checks, comparisons and copying.
//! Nested links, special files and partial reads invalidate the whole snapshot.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::platform::SystemKind;
use crate::system::{FileKind, System};

pub(super) const MAX_FILES: usize = 512;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_TEXT: usize = 96 * 1024;
const INCOMPLETE: &str = "Could not read the entire folder. Check permissions, links and size limits.";

pub(crate) fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn lf_text(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    (!text.contains('\0') && text.contains("\r\n")).then(|| text.replace("\r\n", "\n"))
}

fn sensitive(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == ".env"
        || name.starts_with(".env.")
        || matches!(name.as_str(), ".git" | ".npmrc" | ".netrc" | ".ssh" | "credentials.json" | "id_rsa" | "id_ed25519")
        || name.ends_with(".pem")
        || name.ends_with(".key")
}

pub(crate) fn component(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\', ':', '\u{fffd}'])
        && !name.chars().any(char::is_control)
}

pub(super) fn walk(
    sys: &dyn System,
    root: &str,
    mut visit: impl FnMut(String, Option<&[u8]>, bool),
) -> Result<(), String> {
    let mut stack = vec![(root.to_owned(), String::new())];
    let mut entries = 0;
    let mut remaining = MAX_BYTES;
    let mut skill = false;
    while let Some((folder, prefix)) = stack.pop() {
        if !sys.info(&folder).is_ok_and(|i| i.kind == FileKind::Folder) {
            return Err(INCOMPLETE.into());
        }
        for name in sys.list(&folder).map_err(|_| INCOMPLETE)? {
            entries += 1;
            if entries > MAX_FILES || !component(&name) {
                return Err(INCOMPLETE.into());
            }
            let absolute = sys.kind().join(&folder, &name);
            let relative = format!("{prefix}{name}");
            let info = sys.info(&absolute).map_err(|_| INCOMPLETE)?;
            match info.kind {
                FileKind::Folder if relative.matches('/').count() < 12 => {
                    stack.push((absolute, format!("{relative}/")));
                    visit(relative, None, false);
                }
                FileKind::File if info.size <= remaining as u64 => {
                    let bytes = sys.read(&absolute, info.size as usize + 1).map_err(|_| INCOMPLETE)?;
                    if bytes.len() as u64 != info.size {
                        return Err(INCOMPLETE.into());
                    }
                    remaining -= bytes.len();
                    skill |= relative == "SKILL.md";
                    visit(relative, Some(&bytes), sys.kind() == SystemKind::Linux && info.executable);
                }
                _ => return Err(format!("{INCOMPLETE} Check {relative}.")),
            }
        }
    }
    if !skill {
        return Err("Missing SKILL.md.".into());
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Snapshot {
    pub digest: String,
    entries: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Entry {
    raw: String,
    lf: Option<String>,
    executable: Option<bool>,
    text: Option<String>,
}

#[derive(Default)]
pub(crate) struct Tree {
    pub files: BTreeMap<String, (Vec<u8>, bool)>,
    pub folders: Vec<String>,
}

impl Tree {
    pub fn read(sys: &dyn System, root: &str) -> Result<Self, String> {
        let mut tree = Self::default();
        walk(sys, root, |path, bytes, executable| match bytes {
            Some(bytes) => {
                tree.files.insert(path, (bytes.to_vec(), executable));
            }
            None => tree.folders.push(path),
        })?;
        tree.folders.sort();
        Ok(tree)
    }

    pub fn digest(&self) -> String {
        let mut digest = Sha256::new();
        for path in &self.folders {
            digest.update(b"d\0");
            digest.update(path.as_bytes());
            digest.update([0]);
        }
        for (path, (bytes, x)) in &self.files {
            digest.update(b"f\0");
            digest.update(path.as_bytes());
            digest.update([0, *x as u8]);
            digest.update(Sha256::digest(bytes));
        }
        digest.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn protected(&self) -> bool {
        let Some((md, _)) = self.files.get("SKILL.md") else { return true };
        let Ok(text) = std::str::from_utf8(md) else { return true };
        let lower = text.to_ascii_lowercase();
        lower.contains("<!-- installed by")
            || lower.lines().any(|s| s.trim_start().starts_with("hooks:"))
            || self.folders.iter().chain(self.files.keys()).any(|p| {
                p.split('/').any(|part| {
                    sensitive(part)
                        || matches!(
                            part.to_ascii_lowercase().as_str(),
                            ".claude-plugin" | ".codex-plugin" | "hooks.json" | "hooks"
                        )
                })
            })
    }

    pub(super) fn snapshot(&self, kind: SystemKind) -> Snapshot {
        let mut entries = BTreeMap::new();
        let mut left = MAX_TEXT;
        for dir in &self.folders {
            entries.insert(dir.clone(), Entry { raw: "folder".into(), lf: None, executable: None, text: None });
        }
        // Prioritize the instructions. Other files still take part in the
        // comparison even if a textual preview is inappropriate or too big.
        let mut files: Vec<_> = self.files.iter().collect();
        files.sort_by_key(|(path, _)| path.as_str() != "SKILL.md");
        for (path, (bytes, x)) in files {
            let preview = !path.split('/').any(sensitive)
                && path.rsplit_once('.').is_some_and(|(_, ext)| {
                    matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "md" | "txt"
                            | "yaml"
                            | "yml"
                            | "sh"
                            | "ps1"
                            | "py"
                            | "ts"
                            | "js"
                            | "toml"
                            | "tmpl"
                            | "html"
                            | "jinja"
                            | "j2"
                    )
                });
            let text =
                std::str::from_utf8(bytes).ok().filter(|s| preview && !s.contains('\0') && s.len() <= left).map(|s| {
                    left -= s.len();
                    s.replace("\r\n", "\n")
                });
            let lf = lf_text(bytes).map(|s| hash(s.as_bytes()));
            entries.insert(
                path.clone(),
                Entry { raw: hash(bytes), lf, executable: (kind == SystemKind::Linux).then_some(*x), text },
            );
        }
        Snapshot { digest: self.digest(), entries }
    }
}

/// Keep text previews bounded and terminal-safe. Exact digests drive decisions.
fn line(s: &str) -> String {
    s.chars().take(240).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

impl Snapshot {
    pub fn diff(&self, other: &Self) -> Vec<String> {
        let mut changes = Vec::new();
        let names = self.entries.keys().chain(other.entries.keys()).collect::<BTreeSet<_>>();
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort_by_key(|path| path.as_str() != "SKILL.md");
        for name in names {
            if changes.len() >= 80 {
                changes.push("More changes omitted.".into());
                break;
            }
            match (self.entries.get(name), other.entries.get(name)) {
                (Some(a), Some(b)) => {
                    if a.executable.zip(b.executable).is_some_and(|(x, y)| x != y) {
                        changes.push(format!("{name} · executable permission changed"));
                    }
                    if a.raw == b.raw {
                        continue;
                    }
                    if a.lf.as_ref().unwrap_or(&a.raw) == b.lf.as_ref().unwrap_or(&b.raw) {
                        changes.push(format!("{name} · line endings only"));
                        continue;
                    }
                    let (Some(old), Some(new)) = (&a.text, &b.text) else {
                        changes.push(format!("{name} · contents differ"));
                        continue;
                    };
                    let a: Vec<_> = old.split('\n').collect();
                    let b: Vec<_> = new.split('\n').collect();
                    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
                    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
                    changes.push(format!("{name} · line {}", start + 1));
                    for (mark, lines) in [("-", &a[start..a.len() - end]), ("+", &b[start..b.len() - end])] {
                        for s in lines.iter().take(8) {
                            changes.push(format!("  {mark} {}", line(s)));
                        }
                        if lines.len() > 8 {
                            changes.push(format!("  … {} lines omitted", lines.len() - 8));
                        }
                    }
                }
                (Some(_), None) => changes.push(format!("- {name}")),
                (None, Some(_)) => changes.push(format!("+ {name}")),
                _ => unreachable!(),
            }
        }
        changes
    }
}
