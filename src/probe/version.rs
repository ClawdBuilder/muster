//! Reading the installed version: from a file where one holds it, otherwise
//! by running the identified program with the catalog's arguments.

use std::time::Duration;

use regex_lite::Regex;

use crate::model::{Evidence, Installed};
use crate::system::{RunRequest, System};

/// How long an identified program gets to print its version, unless its
/// catalog entry gives it longer.
pub const RUN_LIMIT: Duration = Duration::from_secs(5);
/// The longest any entry can give.
pub const MAX_RUN_LIMIT: Duration = Duration::from_secs(crate::catalog::MAX_VERSION_SECONDS);
/// How much of its output muster keeps.
pub const OUTPUT_CAP: usize = 64 * 1024;

/// An installed version that needs the program to be run.
#[derive(Clone, Debug)]
pub struct VersionJob {
    /// The item's id.
    pub id: String,
    pub program: String,
    pub args: Vec<String>,
    /// The pattern whose first group is the version.
    pub pattern: String,
    /// How long the program gets to answer.
    pub limit: Duration,
}

/// True for text that can be shown as a version: short, one word, no control
/// characters.
pub fn looks_like_version(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text.chars().any(|c| c.is_ascii_digit())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// The `name` and `version` of a `package.json`.
pub fn read_package_json(sys: &dyn System, path: &str) -> Option<(String, String)> {
    let content = sys.read(path, 1024 * 1024).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&content).ok()?;
    let name = json.get("name")?.as_str()?.to_string();
    let version = json.get("version")?.as_str()?.to_string();
    Some((name, version))
}

/// A file that holds the version and nothing else.
pub fn read_version_file(sys: &dyn System, path: &str) -> Result<String, String> {
    let content = sys.read(path, 256).map_err(|error| format!("{path} could not be read: {error}"))?;
    let text = String::from_utf8_lossy(&content).trim().to_string();
    if looks_like_version(&text) { Ok(text) } else { Err(format!("{path} does not hold a version")) }
}

/// Removes the colour codes some programs print.
fn without_colour_codes(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for code in chars.by_ref() {
                if code.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    plain
}

/// Runs the identified program and reads its version from the output.
pub fn read_by_running(sys: &dyn System, job: &VersionJob) -> (Installed, Vec<Evidence>) {
    let command = std::iter::once(crate::platform::SystemKind::file_name(sys.kind(), &job.program))
        .chain(job.args.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ");
    let request = RunRequest { program: &job.program, args: &job.args, time_limit: job.limit, output_cap: OUTPUT_CAP };
    let output = match sys.run(&request) {
        Ok(output) => output,
        Err(error) => return (Installed::broken(format!("it could not be started: {error}")), Vec::new()),
    };
    if output.timed_out {
        let seconds = job.limit.as_secs();
        return (Installed::cannot_tell(format!("`{command}` did not answer within {seconds} seconds")), Vec::new());
    }
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    let text = without_colour_codes(&text).replace('\r', "");
    let found = Regex::new(&format!("(?m){}", job.pattern)).ok().and_then(|regex| {
        regex.captures(&text).and_then(|groups| groups.get(1).map(|group| group.as_str().to_string()))
    });
    match found {
        Some(version) if looks_like_version(&version) => {
            let evidence = Evidence::new("installed version", version.clone(), format!("ran `{command}`"));
            (Installed::read(version), vec![evidence])
        }
        _ => (Installed::cannot_tell(format!("the output of `{command}` was not understood")), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::InstalledState;
    use crate::platform::SystemKind;
    use crate::system::fake::{FakeRun, FakeSystem};

    fn job(pattern: &str) -> VersionJob {
        VersionJob {
            id: "x".into(),
            program: "/home/sam/.local/bin/tool".into(),
            args: vec!["--version".into()],
            pattern: pattern.into(),
            limit: RUN_LIMIT,
        }
    }

    #[test]
    fn reads_a_version_from_the_output() {
        let mut sys = FakeSystem::new(SystemKind::Linux);
        sys.add_simple_run("/home/sam/.local/bin/tool", &["--version"], "\u{1b}[1m2.1.334\u{1b}[0m (Claude Code)\r\n");
        let (installed, evidence) = read_by_running(&sys, &job(r"^(\S+) \(Claude Code\)"));
        assert_eq!(installed.version.as_deref(), Some("2.1.334"));
        assert_eq!(evidence[0].source, "ran `tool --version`");
    }

    #[test]
    fn output_that_does_not_match_gives_cannot_tell() {
        let mut sys = FakeSystem::new(SystemKind::Linux);
        sys.add_simple_run("/home/sam/.local/bin/tool", &["--version"], "usage: tool <command>\n");
        let (installed, _) = read_by_running(&sys, &job(r"^tool (\S+)"));
        assert_eq!(installed.state, InstalledState::CannotTell);
    }

    #[test]
    fn a_program_that_does_not_start_is_broken_and_a_slow_one_is_cannot_tell() {
        let mut sys = FakeSystem::new(SystemKind::Linux);
        sys.add_run(FakeRun {
            program: "/home/sam/.local/bin/tool".into(),
            args: vec!["--version".into()],
            fails: Some("exec format error".into()),
            ..FakeRun::default()
        });
        assert_eq!(read_by_running(&sys, &job(r"(\S+)")).0.state, InstalledState::Broken);

        let mut sys = FakeSystem::new(SystemKind::Linux);
        sys.add_run(FakeRun {
            program: "/home/sam/.local/bin/tool".into(),
            args: vec!["--version".into()],
            times_out: true,
            ..FakeRun::default()
        });
        assert_eq!(read_by_running(&sys, &job(r"(\S+)")).0.state, InstalledState::CannotTell);

        // The reason names the limit this program was given.
        let slow = VersionJob { limit: Duration::from_secs(15), ..job(r"(\S+)") };
        let reason = read_by_running(&sys, &slow).0.reason;
        assert_eq!(reason.as_deref(), Some("`tool --version` did not answer within 15 seconds"));
    }
}
