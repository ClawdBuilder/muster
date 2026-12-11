//! Differences between Windows and Linux: paths, the PATH list, and muster's
//! own folders.
//!
//! Paths are handled as text with the rules of the system being looked at, not
//! the rules of the system muster was built for. That lets the tests check a
//! Windows machine from Linux and the other way round.

use serde::{Deserialize, Serialize};

use crate::system::System;

/// The kind of system an item lives on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemKind {
    Windows,
    Linux,
}

/// File extensions Windows treats as programs, in the order muster prefers them.
pub const WINDOWS_PROGRAM_EXTENSIONS: [&str; 5] = [".exe", ".com", ".cmd", ".bat", ".ps1"];

/// What a pattern matched. `version` is the text matched by `{version}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatternMatch {
    pub version: Option<String>,
}

impl SystemKind {
    /// The system this program was built for.
    pub fn host() -> SystemKind {
        if cfg!(windows) { SystemKind::Windows } else { SystemKind::Linux }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SystemKind::Windows => "windows",
            SystemKind::Linux => "linux",
        }
    }

    pub fn sep(self) -> char {
        match self {
            SystemKind::Windows => '\\',
            SystemKind::Linux => '/',
        }
    }

    pub fn list_sep(self) -> char {
        match self {
            SystemKind::Windows => ';',
            SystemKind::Linux => ':',
        }
    }

    /// Splits a path into its root (for example `C:\`, `\\server\share\` or `/`)
    /// and its parts, resolving `.` and `..` in the text.
    fn split(self, path: &str) -> (String, Vec<String>) {
        let (root, rest) = match self {
            SystemKind::Linux => {
                if path.starts_with('/') {
                    ("/".to_string(), path)
                } else {
                    (String::new(), path)
                }
            }
            SystemKind::Windows => windows_root(path),
        };
        let absolute = !root.is_empty();
        let mut parts: Vec<String> = Vec::new();
        let separators: &[char] = match self {
            SystemKind::Windows => &['\\', '/'],
            SystemKind::Linux => &['/'],
        };
        for part in rest.split(separators) {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.last().is_some_and(|last| last != "..") {
                        parts.pop();
                    } else if !absolute {
                        parts.push("..".to_string());
                    }
                }
                other => parts.push(other.to_string()),
            }
        }
        (root, parts)
    }

    /// Tidies a path: one kind of separator, no trailing separator, `.` and
    /// `..` resolved in the text. Links are not followed.
    pub fn clean(self, path: &str) -> String {
        let (root, parts) = self.split(path);
        let body = parts.join(&self.sep().to_string());
        if root.is_empty() { if body.is_empty() { ".".to_string() } else { body } } else { format!("{root}{body}") }
    }

    pub fn is_absolute(self, path: &str) -> bool {
        !self.split(path).0.is_empty()
    }

    /// Joins `rest` to `base`. An absolute `rest` replaces `base`.
    pub fn join(self, base: &str, rest: &str) -> String {
        if self.is_absolute(rest) { self.clean(rest) } else { self.clean(&format!("{base}{}{rest}", self.sep())) }
    }

    /// The folder that holds `path`. None for a root.
    pub fn parent(self, path: &str) -> Option<String> {
        let (root, mut parts) = self.split(path);
        parts.pop()?;
        let body = parts.join(&self.sep().to_string());
        if root.is_empty() && body.is_empty() {
            return None;
        }
        Some(format!("{root}{body}"))
    }

    /// The last part of `path`.
    pub fn file_name(self, path: &str) -> String {
        self.split(path).1.pop().unwrap_or_default()
    }

    /// A form of the path for comparing: Windows ignores letter case.
    pub fn key(self, path: &str) -> String {
        let clean = self.clean(path);
        match self {
            SystemKind::Windows => clean.to_lowercase(),
            SystemKind::Linux => clean,
        }
    }

    /// A form of a file or command name for comparing.
    pub fn name_key(self, name: &str) -> String {
        match self {
            SystemKind::Windows => name.to_lowercase(),
            SystemKind::Linux => name.to_string(),
        }
    }

    pub fn same(self, a: &str, b: &str) -> bool {
        self.key(a) == self.key(b)
    }

    /// True when `path` is `folder` or lies inside it.
    pub fn is_under(self, path: &str, folder: &str) -> bool {
        let path = self.key(path);
        let folder = self.key(folder);
        if path == folder {
            return true;
        }
        let prefix = if folder.ends_with(self.sep()) { folder } else { format!("{folder}{}", self.sep()) };
        path.starts_with(&prefix)
    }

    /// Splits the value of PATH into folders, as written.
    pub fn split_list(self, value: &str) -> Vec<String> {
        value
            .split(self.list_sep())
            .map(|part| part.trim().trim_matches('"').trim())
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// For a file name, the command it answers to and how strongly the system
    /// prefers it (lower is preferred). None when the name is not a program
    /// by its name alone. On Linux every name qualifies; the permission
    /// decides.
    pub fn command_of(self, file_name: &str) -> Option<(String, usize)> {
        match self {
            SystemKind::Linux => Some((file_name.to_string(), 0)),
            SystemKind::Windows => {
                let lower = file_name.to_lowercase();
                WINDOWS_PROGRAM_EXTENSIONS.iter().enumerate().find_map(|(rank, ext)| {
                    let stem_len = lower.strip_suffix(ext)?.len();
                    (stem_len > 0).then(|| (file_name[..stem_len].to_string(), rank))
                })
            }
        }
    }

    /// Matches one file or folder name against a pattern. `*` stands for any
    /// text; `{version}` stands for any text and is returned.
    pub fn match_name(self, pattern: &str, name: &str) -> Option<PatternMatch> {
        let tokens = tokens_of(pattern);
        let text: Vec<char> = name.chars().collect();
        let mut version = None;
        match_tokens(&tokens, &text, self == SystemKind::Windows, &mut version).then_some(PatternMatch { version })
    }

    /// Matches a whole path against a pattern, part by part. A last part of
    /// `**` stands for anything below that folder, and the folder itself.
    pub fn match_path(self, pattern: &str, path: &str) -> Option<PatternMatch> {
        let (pattern_root, mut pattern_parts) = self.split(pattern);
        let (path_root, path_parts) = self.split(path);
        if self.name_key(&pattern_root) != self.name_key(&path_root) {
            return None;
        }
        let open_ended = pattern_parts.last().is_some_and(|last| last == "**");
        if open_ended {
            pattern_parts.pop();
            if path_parts.len() < pattern_parts.len() {
                return None;
            }
        } else if path_parts.len() != pattern_parts.len() {
            return None;
        }
        let mut found = PatternMatch::default();
        for (pattern_part, path_part) in pattern_parts.iter().zip(&path_parts) {
            let part = self.match_name(pattern_part, path_part)?;
            if part.version.is_some() {
                found.version = part.version;
            }
        }
        Some(found)
    }
}

/// The root of a Windows path and the rest of it.
fn windows_root(path: &str) -> (String, &str) {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let bytes = path.as_bytes();
    let is_sep = |b: u8| b == b'\\' || b == b'/';
    if bytes.len() >= 2 && is_sep(bytes[0]) && is_sep(bytes[1]) {
        // \\server\share\rest
        let mut pieces = path[2..].splitn(3, ['\\', '/']);
        let server = pieces.next().unwrap_or_default();
        let share = pieces.next().unwrap_or_default();
        let rest_len = pieces.next().map_or(0, str::len);
        return (format!(r"\\{server}\{share}\"), &path[path.len() - rest_len..]);
    }
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        if bytes.len() == 2 || is_sep(bytes[2]) {
            return (format!(r"{}:\", &path[..1]), &path[2..]);
        }
        return (String::new(), path);
    }
    if !bytes.is_empty() && is_sep(bytes[0]) {
        return (r"\".to_string(), path);
    }
    (String::new(), path)
}

enum Token {
    Text(String),
    Any,
    Version,
}

fn tokens_of(pattern: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut text = String::new();
    let mut rest = pattern;
    while !rest.is_empty() {
        let (token, used) = if rest.starts_with("{version}") {
            (Some(Token::Version), "{version}".len())
        } else if rest.starts_with('*') {
            (Some(Token::Any), 1)
        } else {
            (None, rest.chars().next().map_or(1, char::len_utf8))
        };
        match token {
            Some(token) => {
                if !text.is_empty() {
                    tokens.push(Token::Text(std::mem::take(&mut text)));
                }
                tokens.push(token);
            }
            None => text.push_str(&rest[..used]),
        }
        rest = &rest[used..];
    }
    if !text.is_empty() {
        tokens.push(Token::Text(text));
    }
    tokens
}

fn match_tokens(tokens: &[Token], text: &[char], ignore_case: bool, version: &mut Option<String>) -> bool {
    let Some((first, rest)) = tokens.split_first() else {
        return text.is_empty();
    };
    match first {
        Token::Text(wanted) => {
            let wanted: Vec<char> = wanted.chars().collect();
            if text.len() < wanted.len() {
                return false;
            }
            let same = wanted
                .iter()
                .zip(text)
                .all(|(a, b)| if ignore_case { a.to_lowercase().eq(b.to_lowercase()) } else { a == b });
            same && match_tokens(rest, &text[wanted.len()..], ignore_case, version)
        }
        Token::Any => (0..=text.len()).any(|taken| match_tokens(rest, &text[taken..], ignore_case, version)),
        Token::Version => (1..=text.len()).any(|taken| {
            if match_tokens(rest, &text[taken..], ignore_case, version) {
                *version = Some(text[..taken].iter().collect());
                true
            } else {
                false
            }
        }),
    }
}

/// The folders muster needs to know: the user's home, and where muster keeps
/// its own files.
#[derive(Clone, Debug)]
pub struct Dirs {
    pub kind: SystemKind,
    pub home: Option<String>,
    /// The user's catalog entries and settings.
    pub settings: Option<String>,
    /// The restore folder and the log.
    pub data: Option<String>,
    vars: Vec<(&'static str, String)>,
}

impl Dirs {
    pub fn read(sys: &dyn System) -> Dirs {
        let kind = sys.kind();
        let var = |name: &str| sys.env(name).filter(|value| !value.trim().is_empty());
        let mut vars = Vec::new();
        let (home, settings, data) = match kind {
            SystemKind::Windows => {
                for (key, name) in [
                    ("appdata", "APPDATA"),
                    ("localappdata", "LOCALAPPDATA"),
                    ("programfiles", "ProgramFiles"),
                    ("programfiles86", "ProgramFiles(x86)"),
                    ("programdata", "ProgramData"),
                    ("systemroot", "SystemRoot"),
                ] {
                    if let Some(value) = var(name) {
                        vars.push((key, kind.clean(&value)));
                    }
                }
                (
                    var("USERPROFILE").map(|home| kind.clean(&home)),
                    var("APPDATA").map(|base| kind.join(&base, "muster")),
                    var("LOCALAPPDATA").map(|base| kind.join(&base, "muster")),
                )
            }
            SystemKind::Linux => {
                let home = var("HOME").map(|home| kind.clean(&home));
                let under_home = |rest: &str| home.as_ref().map(|home| kind.join(home, rest));
                let settings = var("XDG_CONFIG_HOME")
                    .map(|base| kind.join(&base, "muster"))
                    .or_else(|| under_home(".config/muster"));
                let data = var("XDG_DATA_HOME")
                    .map(|base| kind.join(&base, "muster"))
                    .or_else(|| under_home(".local/share/muster"));
                (home, settings, data)
            }
        };
        Dirs { kind, home, settings, data, vars }
    }

    /// Fills in `~` and the folder names in braces (`{appdata}` and so on) of
    /// a catalog pattern. `{version}`, `{channel}` and `*` are left as they
    /// are. None when the pattern names a folder this system does not have.
    pub fn expand(&self, pattern: &str) -> Option<String> {
        let mut text = pattern.to_string();
        if text == "~" || text.starts_with("~/") || text.starts_with("~\\") {
            text = format!("{}{}", self.home.as_ref()?, &text[1..]);
        }
        for (key, value) in &self.vars {
            text = text.replace(&format!("{{{key}}}"), value);
        }
        let leftover = text.replace("{version}", "").replace("{channel}", "");
        if leftover.contains('{') {
            return None;
        }
        Some(self.kind.clean(&text))
    }

    pub fn in_home(&self, path: &str) -> bool {
        self.home.as_ref().is_some_and(|home| self.kind.is_under(path, home))
    }

    /// The path with the home folder written as `~`, for display.
    pub fn shorten(&self, path: &str) -> String {
        match &self.home {
            Some(home) if self.kind.is_under(path, home) => match path.get(home.len()..) {
                Some(rest) => format!("~{rest}"),
                None => path.to_string(),
            },
            _ => path.to_string(),
        }
    }

    /// Where the user's own catalog files go.
    pub fn user_catalog(&self) -> Option<String> {
        self.settings.as_ref().map(|base| self.kind.join(base, "catalog"))
    }

    /// The rows the user holds.
    pub fn holds_file(&self) -> Option<String> {
        self.settings.as_ref().map(|base| self.kind.join(base, "holds.toml"))
    }

    pub fn restore_folder(&self) -> Option<String> {
        self.data.as_ref().map(|base| self.kind.join(base, "restore"))
    }

    pub fn log_file(&self) -> Option<String> {
        self.data.as_ref().map(|base| self.kind.join(base, "log.jsonl"))
    }
}

/// Seconds since 1970 as a date and time in UTC.
fn civil(seconds: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Days to a calendar date, after Howard Hinnant's "civil_from_days".
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day, (rest / 3_600) as u32, (rest % 3_600 / 60) as u32, (rest % 60) as u32)
}

/// A time as `2026-12-03T10:00:00Z`.
pub fn rfc3339(seconds: i64) -> String {
    let (year, month, day, hour, minute, second) = civil(seconds);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// A time as `20261203-100000`, for folder names.
pub fn stamp(seconds: i64) -> String {
    let (year, month, day, hour, minute, second) = civil(seconds);
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use SystemKind::{Linux, Windows};

    #[test]
    fn cleans_paths_by_the_rules_of_each_system() {
        assert_eq!(Linux.clean("/home/sam//bin/"), "/home/sam/bin");
        assert_eq!(Linux.clean("/home/sam/../kim/./bin"), "/home/kim/bin");
        assert_eq!(Linux.clean("/"), "/");
        assert_eq!(Windows.clean("C:/Users/sam/"), r"C:\Users\sam");
        assert_eq!(Windows.clean(r"C:\Program Files\Gpg4win\..\GnuPG\bin"), r"C:\Program Files\GnuPG\bin");
        assert_eq!(Windows.clean(r"C:\"), r"C:\");
        assert_eq!(Windows.clean(r"\\?\C:\Users\sam"), r"C:\Users\sam");
        assert_eq!(Windows.clean(r"\\host\share\a\"), r"\\host\share\a");
    }

    #[test]
    fn finds_parents_and_names() {
        assert_eq!(Linux.parent("/home/sam/bin").as_deref(), Some("/home/sam"));
        assert_eq!(Linux.parent("/home").as_deref(), Some("/"));
        assert_eq!(Linux.parent("/"), None);
        assert_eq!(Windows.parent(r"C:\Users").as_deref(), Some(r"C:\"));
        assert_eq!(Windows.parent(r"C:\"), None);
        assert_eq!(Windows.file_name(r"C:\Users\sam\codex.cmd"), "codex.cmd");
        assert_eq!(Linux.join("/home/sam/bin", "../lib/x"), "/home/sam/lib/x");
        assert_eq!(Linux.join("/home/sam", "/usr/bin/fd"), "/usr/bin/fd");
    }

    #[test]
    fn windows_ignores_letter_case_and_linux_does_not() {
        assert!(Windows.same(r"C:\Users\Sam", r"c:\users\sam\"));
        assert!(!Linux.same("/home/Sam", "/home/sam"));
        assert!(Windows.is_under(r"C:\WINDOWS\System32\Wbem", r"C:\Windows"));
        assert!(!Windows.is_under(r"C:\WindowsApps", r"C:\Windows"));
    }

    #[test]
    fn splits_the_path_list() {
        assert_eq!(Linux.split_list("/a:/b::/c"), ["/a", "/b", "/c"]);
        assert_eq!(Windows.split_list(r#"C:\a;"C:\b c";"#), [r"C:\a", r"C:\b c"]);
    }

    #[test]
    fn knows_which_windows_files_are_programs() {
        assert_eq!(Windows.command_of("codex.CMD"), Some(("codex".to_string(), 2)));
        assert_eq!(Windows.command_of("claude.exe"), Some(("claude".to_string(), 0)));
        assert_eq!(Windows.command_of("codex"), None);
        assert_eq!(Windows.command_of("notes.txt"), None);
        assert_eq!(Linux.command_of("codex"), Some(("codex".to_string(), 0)));
    }

    #[test]
    fn matches_patterns() {
        let found = Linux.match_path(
            "/home/sam/.local/share/claude/versions/{version}",
            "/home/sam/.local/share/claude/versions/2.1.334",
        );
        assert_eq!(found.and_then(|m| m.version).as_deref(), Some("2.1.334"));
        assert!(
            Linux
                .match_path("/home/sam/.nvm/versions/node/*/bin", "/home/sam/.nvm/versions/node/v26.1.0/bin")
                .is_some()
        );
        assert!(
            Linux.match_path("/home/sam/.nvm/versions/node/*/bin", "/home/sam/.nvm/versions/node/v26.1.0").is_none()
        );
        assert!(Windows.match_path(r"C:\Windows\**", r"c:\windows\System32\Wbem").is_some());
        assert!(Windows.match_path(r"C:\Windows\**", r"C:\WINDOWS").is_some());
        assert!(Linux.match_name("agy.*.old", "agy.1796228513240919936.old").is_some());
        assert!(Linux.match_name("agy.*.old", "agy").is_none());
        assert_eq!(Linux.match_name("pandoc-{version}", "pandoc-3.9").and_then(|m| m.version).as_deref(), Some("3.9"));
    }

    #[test]
    fn writes_times() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_796_292_000), "2026-12-03T10:00:00Z");
        assert_eq!(stamp(1_796_292_000), "20261203-100000");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }
}
