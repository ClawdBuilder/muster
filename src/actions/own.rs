//! muster's own update.
//!
//! `muster self-update` fetches the newest release file for this system,
//! checks it against the release's SHA256SUMS, makes sure it runs, and then
//! puts it in place of the file muster runs from. Nothing is replaced before
//! the new file has passed those checks.

use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::latest;
use crate::model::tidy_version;
use crate::platform::SystemKind;
use crate::system::{RunRequest, System, WebError, exists};

/// muster's id in the catalog.
pub const ID: &str = "muster";
/// The argument that starts the update: `muster self-update`.
pub const COMMAND: &str = "self-update";
/// The repository whose releases muster updates from.
pub const REPO: &str = "ClawdBuilder/muster";
/// The first version that has `muster self-update`.
pub const FIRST: &str = "0.1.3";
/// Where the install lines are.
pub const INSTALL_PAGE: &str = "https://github.com/ClawdBuilder/muster#install";
/// Names another place to fetch the release files from (mirrors, tests).
pub const BASE_URL_VAR: &str = "MUSTER_BASE_URL";

const SUMS: &str = "SHA256SUMS";
const NOTHING: &str = "Nothing was changed.";
const SUMS_LIMIT: Duration = Duration::from_secs(30);
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(10 * 60);
const RUN_LIMIT: Duration = Duration::from_secs(20);
/// The largest release file muster reads back to check.
const FILE_CAP: usize = 256 * 1024 * 1024;

/// Told what the update is doing, so that a wait is seen to move.
pub trait Watcher {
    fn say(&mut self, text: &str);
    /// The bytes fetched so far, and the size of the file when it is known.
    fn fetched(&mut self, done: u64, total: Option<u64>);
}

/// How an update ended when nothing went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    /// This muster is not older than the newest release.
    Current {
        version: String,
        newest: String,
    },
    Updated {
        from: String,
        to: String,
    },
}

/// The release file for a system. muster publishes x86-64 builds.
pub fn asset(kind: SystemKind) -> &'static str {
    match kind {
        SystemKind::Windows => "muster-windows-x86_64.exe",
        SystemKind::Linux => "muster-linux-x86_64",
    }
}

/// The SHA-256 of some bytes, as SHA256SUMS writes it.
pub fn sha256_hex(content: &[u8]) -> String {
    Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// One line that shows how far a download is: a bar, the percentage and the
/// size. Without a known size, only what has arrived.
pub fn progress_line(done: u64, total: Option<u64>) -> String {
    const CELLS: u64 = 24;
    let mb = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.0);
    match total.filter(|total| *total > 0) {
        Some(total) => {
            let done = done.min(total);
            let filled = (done * CELLS / total) as usize;
            let bar = format!("{}{}", "█".repeat(filled), "░".repeat(CELLS as usize - filled));
            format!("{bar} {:>3}%  {} of {} MB", done * 100 / total, mb(done), mb(total))
        }
        None => format!("{} MB", mb(done)),
    }
}

/// The last line of `muster self-update`.
pub fn report(done: &Done, exe: &str) -> String {
    match done {
        Done::Current { version, newest } => {
            format!("muster {version} is current: the newest release is {newest}. {NOTHING}")
        }
        Done::Updated { from, to } => format!("muster {to} is installed at {exe} (it was {from})."),
    }
}

/// True when a muster of this version has `muster self-update`. A version
/// that does not read as numbers is taken to have it.
pub fn updates_itself(version: &str) -> bool {
    match (semver::Version::parse(version), semver::Version::parse(FIRST)) {
        (Ok(version), Ok(first)) => version >= first,
        _ => true,
    }
}

/// True when `newest` is a later version than `current`. Versions that do
/// not read as numbers count as later when they differ.
fn is_newer(newest: &str, current: &str) -> bool {
    match (semver::Version::parse(newest), semver::Version::parse(current)) {
        (Ok(newest), Ok(current)) => newest > current,
        _ => newest != current,
    }
}

fn why(error: &WebError) -> String {
    match error {
        WebError::Offline(_) => "the address could not be reached".to_string(),
        WebError::TimedOut => "it took too long".to_string(),
        WebError::Other(message) => message.clone(),
    }
}

/// Removes what earlier updates left beside the file on Windows:
/// `muster.exe.old` and the like. One that a running muster still uses stays.
fn clear_old(sys: &dyn System, kind: SystemKind, exe: &str) {
    let Some(folder) = kind.parent(exe) else { return };
    let prefix = format!("{}.old", kind.file_name(exe)).to_lowercase();
    for name in sys.list(&folder).unwrap_or_default() {
        if name.to_lowercase().starts_with(&prefix) {
            let _ = sys.remove_file(&kind.join(&folder, &name));
        }
    }
}

/// Replaces the muster at `exe`, which reports the version `current`, with
/// the newest release. An error says what went wrong and whether anything
/// was changed.
pub fn update(sys: &dyn System, exe: &str, current: &str, watcher: &mut dyn Watcher) -> Result<Done, String> {
    let kind = sys.kind();
    let name = asset(kind);

    // Where the files are, and which version they are when that is known.
    let (base, newest) = match sys.env(BASE_URL_VAR).map(|base| base.trim().to_string()).filter(|base| !base.is_empty())
    {
        Some(base) => (base.trim_end_matches('/').to_string(), None),
        None => {
            watcher.say("Reading the newest release of muster.");
            let tag = latest::newest_tag(sys, REPO).map_err(|latest| {
                format!("muster could not read its newest release ({}). {NOTHING}", latest.reason.unwrap_or_default())
            })?;
            let version = tidy_version(&tag).to_string();
            if !is_newer(&version, current) {
                return Ok(Done::Current { version: current.to_string(), newest: version });
            }
            (format!("https://github.com/{REPO}/releases/download/{tag}"), Some(version))
        }
    };

    let Some(folder) = kind.parent(exe) else {
        return Err(format!("muster does not know the folder of {exe}. {NOTHING}"));
    };
    if !sys.can_write(&folder) {
        return Err(format!(
            "You cannot write to {folder}, where this muster is. muster does not ask for more rights. {NOTHING}"
        ));
    }

    // The checksum first: without it the file is not fetched.
    let sums_url = format!("{base}/{SUMS}");
    let sums = match sys.web_get(&sums_url, SUMS_LIMIT, true) {
        Ok(answer) if (200..300).contains(&answer.status) => answer.body,
        Ok(answer) => return Err(format!("{sums_url} answered with status {}. {NOTHING}", answer.status)),
        Err(error) => return Err(format!("{sums_url} could not be fetched: {}. {NOTHING}", why(&error))),
    };
    let wanted = sums
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let (sum, file) = (parts.next()?, parts.next()?);
            let fits = file.trim_start_matches('*') == name
                && sum.len() == 64
                && sum.chars().all(|letter| letter.is_ascii_hexdigit());
            fits.then(|| sum.to_lowercase())
        })
        .ok_or_else(|| format!("{SUMS} has no line for {name}. {NOTHING}"))?;

    let url = format!("{base}/{name}");
    let new = format!("{exe}.new");
    watcher.say(&match &newest {
        Some(version) => format!("Downloading muster {version} from {url}"),
        None => format!("Downloading {url}"),
    });
    let fetched = sys.download(&url, &new, DOWNLOAD_LIMIT, &mut |done, total| watcher.fetched(done, total));

    // From here to the swap, a failure removes the fetched file.
    let fail = |message: String| -> Result<Done, String> {
        let _ = sys.remove_file(&new);
        Err(format!("{message} {NOTHING}"))
    };
    if let Err(error) = fetched {
        return fail(format!("{url} could not be downloaded: {}.", why(&error)));
    }
    let got = match sys.read(&new, FILE_CAP) {
        Ok(content) => sha256_hex(&content),
        Err(error) => return fail(format!("{new} could not be read: {error}.")),
    };
    if got != wanted {
        return fail(format!("The checksum of {name} does not match {SUMS} (got {got}, expected {wanted})."));
    }
    watcher.say(&format!("Checked against {SUMS}."));
    if let Err(error) = sys.make_executable(&new) {
        return fail(format!("{new} could not be made runnable: {error}."));
    }

    // The new file must run before it replaces the old one.
    let args = ["--version".to_string()];
    let request = RunRequest { program: &new, args: &args, time_limit: RUN_LIMIT, output_cap: 4096 };
    let to = match sys.run(&request) {
        Ok(ran) if ran.code == Some(0) => {
            let said = String::from_utf8_lossy(&ran.stdout).into_owned();
            let version = said.lines().next().and_then(|line| line.strip_prefix("muster ")).map(|rest| rest.trim());
            match version {
                Some(version) if !version.is_empty() => version.to_string(),
                _ => return fail("The downloaded file does not answer as muster.".to_string()),
            }
        }
        Ok(ran) => {
            let code = ran.code.map_or("no exit code".to_string(), |code| format!("exit code {code}"));
            return fail(format!("The downloaded file did not run ({code})."));
        }
        Err(error) => return fail(format!("The downloaded file did not run: {error}.")),
    };

    match kind {
        SystemKind::Linux => {
            // One step: a muster that is running keeps its old file.
            if let Err(error) = sys.move_file(&new, exe) {
                return fail(format!("The new file could not be put at {exe}: {error}."));
            }
        }
        SystemKind::Windows => {
            // A running program cannot be replaced on Windows, but it can be
            // renamed. The old file is moved aside and the new one takes its
            // name.
            clear_old(sys, kind, exe);
            let mut aside = format!("{exe}.old");
            if exists(sys, &aside) {
                aside = format!("{aside}.{}", sys.now());
            }
            if let Err(error) = sys.move_file(exe, &aside) {
                let _ = sys.remove_file(&aside);
                return fail(format!("{exe} could not be moved aside: {error}."));
            }
            if let Err(error) = sys.move_file(&new, exe) {
                let _ = sys.remove_file(&new);
                return Err(match sys.move_file(&aside, exe) {
                    Ok(()) => format!("The new file could not be put at {exe}: {error}. {NOTHING}"),
                    Err(_) => format!(
                        "The new file could not be put at {exe}: {error}. The muster that was there is now at {aside}. Rename it back."
                    ),
                });
            }
            // Gone at once when no muster runs from it. Otherwise it goes the
            // next time muster starts.
            let _ = sys.remove_file(&aside);
        }
    }
    Ok(Done::Updated { from: current.to_string(), to })
}
