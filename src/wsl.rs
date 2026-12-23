//! On Windows: the rows of the WSL system, read by asking the muster inside
//! WSL for its list.
//!
//! The muster inside WSL is started through the user's login shell, because
//! a plain shell there does not have the user's PATH. A login shell can print
//! text of its own first, so the inner muster prints a marker line and this
//! side reads from the marker.

use std::time::Duration;

use crate::model::{Item, Kind, Note, Report};
use crate::platform::{Dirs, SystemKind};
use crate::system::{RunRequest, System, exists};

/// The line the inner muster prints before its JSON.
pub const MARKER: &str = "muster-json-begin 1";

/// What the inner muster is asked to run, through the user's login shell.
/// It holds no double quote, so nothing needs escaping on the way.
const LOGIN_SHELL: &str = "s=$(getent passwd $(id -u) | cut -d: -f7); [ -x $s ] || s=/bin/sh; exec $s -lic ";

const TIME_LIMIT: Duration = Duration::from_secs(60);
const OUTPUT_CAP: usize = 32 * 1024 * 1024;

/// The rows and notes of the default WSL distribution.
pub struct WslRows {
    pub items: Vec<Item>,
    pub notes: Vec<Note>,
}

/// `wsl.exe` prints UTF-16 for its own messages.
fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16_lossy(&units).replace('\u{feff}', "")
}

/// Reads the JSON that follows the marker line. Text before the marker is
/// ignored.
pub fn read_marked(output: &str) -> Result<Report, String> {
    let mut lines = output.split_inclusive('\n');
    let mut seen = 0usize;
    let mut found = false;
    for line in lines.by_ref() {
        seen += line.len();
        if line.trim() == MARKER {
            found = true;
            break;
        }
    }
    if !found {
        return Err("the marker line never arrived".to_string());
    }
    serde_json::from_str::<Report>(&output[seen..])
        .map_err(|error| format!("the list from WSL could not be read: {error}"))
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    lines[lines.len().saturating_sub(count)..].join(" / ")
}

/// Asks the muster inside the default WSL distribution for its list. Its rows
/// come back marked with the distribution's name and with no actions: from
/// Windows they are read-only.
pub fn read(sys: &dyn System, offline: bool) -> WslRows {
    read_list(sys, offline, None)
}

pub(crate) fn read_list(sys: &dyn System, offline: bool, kind: Option<Kind>) -> WslRows {
    let note = |code: &str, text: String| WslRows { items: Vec::new(), notes: vec![Note::new(code, text)] };
    if sys.kind() != SystemKind::Windows {
        return note("wsl-not-windows", "WSL rows can only be added on Windows.".to_string());
    }
    let dirs = Dirs::read(sys);
    let Some(wsl) = dirs.expand("{systemroot}/System32/wsl.exe").filter(|path| exists(sys, path)) else {
        return note("wsl-missing", "WSL is not installed on this system.".to_string());
    };

    let list_args = ["-l".to_string(), "-q".to_string()];
    let request =
        RunRequest { program: &wsl, args: &list_args, time_limit: Duration::from_secs(15), output_cap: 64 * 1024 };
    let distributions: Vec<String> = match sys.run(&request) {
        Ok(output) if output.code == Some(0) => decode_utf16(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    if distributions.is_empty() {
        return note("wsl-missing", "WSL has no Linux distribution installed.".to_string());
    }

    let inner = if offline { "muster list --json --marker --offline" } else { "muster list --json --marker" };
    let filter = match kind {
        Some(Kind::Skill) => " --kind skills",
        Some(Kind::Agent) => " --kind agents",
        Some(Kind::Program) => " --kind programs",
        Some(Kind::Script) => " --kind scripts",
        Some(Kind::Leftover) => " --kind leftovers",
        Some(Kind::Unknown) => " --kind unknown",
        None => "",
    };
    let args = ["-e".to_string(), "sh".to_string(), "-c".to_string(), format!("{LOGIN_SHELL}'{inner}{filter}'")];
    let request = RunRequest { program: &wsl, args: &args, time_limit: TIME_LIMIT, output_cap: OUTPUT_CAP };
    let output = match sys.run(&request) {
        Ok(output) => output,
        Err(error) => return note("wsl-failed", format!("WSL could not be started: {error}")),
    };
    if output.timed_out {
        return note("wsl-failed", format!("WSL did not answer within {} seconds.", TIME_LIMIT.as_secs()));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    match read_marked(&text) {
        Ok(report) => {
            let name = report.system.wsl.clone().unwrap_or_else(|| distributions[0].clone());
            let mut items = report.items;
            for item in &mut items {
                item.system.wsl = Some(name.clone());
                item.actions.clear();
            }
            let notes = report
                .notes
                .into_iter()
                .map(|inner| Note::new(&inner.code, format!("WSL ({name}): {}", inner.text)))
                .collect();
            WslRows { items, notes }
        }
        Err(reason) => {
            let said = last_lines(&String::from_utf8_lossy(&output.stderr), 2);
            let said = if said.is_empty() { String::new() } else { format!(" WSL said: {said}") };
            note(
                "wsl-muster-missing",
                format!(
                    "muster was not found inside WSL ({}): {reason}. Copy the Linux muster to ~/.local/bin/muster there.{said}",
                    distributions[0]
                ),
            )
        }
    }
}

/// A separate protocol keeps tree contents out of list --json and normal scans.
pub(crate) const SKILL_MARKER: &str = "muster-skill-snapshot 1";
pub(crate) const SKILL_LIMIT: usize = 4 * 1024 * 1024;

pub(crate) fn valid_key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn skill_snapshot(sys: &dyn System, key: &str) -> Result<Vec<crate::skills::coverage::Candidate>, String> {
    const UNKNOWN: &str = "WSL comparison unavailable. Check the distro and its Muster version. No changes requested.";
    if sys.kind() != SystemKind::Windows || !valid_key(key) {
        return Err(UNKNOWN.into());
    }
    let program = Dirs::read(sys).expand("{systemroot}/System32/wsl.exe").filter(|p| exists(sys, p)).ok_or(UNKNOWN)?;
    let args =
        ["-e".into(), "sh".into(), "-c".into(), format!("{LOGIN_SHELL}'muster --offline skills snapshot {key}'")];
    let output = sys
        .run(&RunRequest { program: &program, args: &args, time_limit: TIME_LIMIT, output_cap: SKILL_LIMIT + 1024 })
        .map_err(|_| UNKNOWN)?;
    if output.timed_out || output.code != Some(0) || output.stdout.len() >= SKILL_LIMIT + 1024 {
        return Err(UNKNOWN.into());
    }
    let text = std::str::from_utf8(&output.stdout).map_err(|_| UNKNOWN)?;
    let mut lines = text.lines();
    if !lines.any(|l| l.trim() == SKILL_MARKER) {
        return Err(UNKNOWN.into());
    }
    serde_json::from_str(lines.next().ok_or(UNKNOWN)?).map_err(|_| UNKNOWN.into())
}
