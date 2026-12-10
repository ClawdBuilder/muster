//! What a Go program says about itself, read from its file without running
//! it.
//!
//! Go 1.18 and later put a block of build information into every program
//! they build: the Go version, the main module's path and the version it was
//! built from. muster reads that block for a file it would otherwise list as
//! unknown. The file stays unknown: it is not run, it is not promoted to a
//! program, and its module path is never sent anywhere, because it may name
//! a private repository.
//!
//! The block starts with the 14 bytes `\xff Go buildinf:`, then one byte for
//! the pointer size and one for flags. With flag 2 set, two strings follow
//! at byte 32, each as an unsigned LEB128 length and then its bytes: the Go
//! version, then the module information. Each line of the module
//! information is fields separated by tabs; `path` names the main package
//! and `mod` the main module and its version.

use super::identify::find_in_file;
use super::path_scan::Found;
use crate::model::{Evidence, Item, tidy_version};
use crate::platform::Dirs;
use crate::system::{FileKind, System};

/// The start of the block.
pub const MAGIC: &[u8; 14] = b"\xff Go buildinf:";
/// The fixed part of the block, before the strings.
const HEADER: usize = 32;
/// The flag for strings written in the block itself (Go 1.18 and later).
const INLINE: u8 = 2;
/// The longest Go version muster reads.
const GO_VERSION_CAP: usize = 128;
/// The most of the module information muster reads.
pub const MODINFO_CAP: usize = 64 * 1024;
/// An unsigned LEB128 number of up to 64 bits.
const VARINT_MAX: usize = 10;
/// The most of the file read from the start of a block.
const READ_CAP: usize = HEADER + VARINT_MAX + GO_VERSION_CAP + VARINT_MAX + MODINFO_CAP;
/// Smaller files are not programs.
pub const MIN_SIZE: u64 = 64;
/// Larger files are not searched.
pub const MAX_SIZE: u64 = 256 * 1024 * 1024;
/// How many copies of the magic bytes are tried. A program that reads build
/// information (the `go` command itself) holds them as text too.
const TRIES: usize = 8;

/// Go writes the module information between these two markers.
const INFO_START: [u8; 16] =
    [0x30, 0x77, 0xaf, 0x0c, 0x92, 0x74, 0x08, 0x02, 0x41, 0xe1, 0xc1, 0x07, 0xe6, 0xd6, 0x18, 0xe6];
const INFO_END: [u8; 16] =
    [0xf9, 0x32, 0x43, 0x31, 0x86, 0x18, 0x20, 0x72, 0x00, 0x82, 0x42, 0x10, 0x41, 0x16, 0xd8, 0xf2];

/// What the build information of a Go program says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildInfo {
    /// The Go version that built it, such as `go1.26.2`.
    pub go_version: String,
    /// The main module's path, from the `mod` line.
    pub module: Option<String>,
    /// The main module's version as Go wrote it: `v1.2.3`, a pseudo-version,
    /// or `(devel)`.
    pub version: Option<String>,
    /// The main package's path, from the `path` line.
    pub package: Option<String>,
}

impl BuildInfo {
    /// The module path, or the package path when there is no module line.
    pub fn main_path(&self) -> Option<&str> {
        self.module.as_deref().or(self.package.as_deref())
    }

    /// The version it was built from, when that is a release or a
    /// pseudo-version, not `(devel)`.
    pub fn release(&self) -> Option<&str> {
        self.version.as_deref().filter(|version| !version.is_empty() && *version != "(devel)")
    }
}

/// True for the first bytes of an ELF or PE program.
pub fn is_program(start: &[u8]) -> bool {
    start.starts_with(b"\x7fELF") || start.starts_with(b"MZ")
}

/// Reads the build information of a file the scan found, when it is a plain
/// program file in the user's home folder of a size a program can have.
pub fn read_found(sys: &dyn System, dirs: &Dirs, found: &Found) -> Option<BuildInfo> {
    let Ok(real) = &found.real else { return None };
    let fits = found.info.kind == FileKind::File
        && dirs.in_home(&found.path)
        && dirs.in_home(real)
        && (MIN_SIZE..=MAX_SIZE).contains(&found.info.size);
    if !fits {
        return None;
    }
    read_file(sys, real, found.info.size)
}

/// Reads the build information of a file of this size. Nothing is run.
pub fn read_file(sys: &dyn System, path: &str, size: u64) -> Option<BuildInfo> {
    if !(MIN_SIZE..=MAX_SIZE).contains(&size) || !is_program(&sys.read(path, 4).ok()?) {
        return None;
    }
    let mut from = 0;
    for _ in 0..TRIES {
        let at = find_in_file(sys, path, size, MAGIC, from)?;
        let block = sys.read_range(path, at, READ_CAP).ok()?;
        if let Some(info) = parse(&block) {
            return Some(info);
        }
        from = at + 1;
    }
    None
}

/// Reads one unsigned LEB128 number from the front of `bytes`.
fn take_varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for (index, byte) in bytes.iter().take(VARINT_MAX).enumerate() {
        let part = u64::from(byte & 0x7f);
        let shift = 7 * index as u32;
        if shift == 63 && part > 1 {
            return None;
        }
        value |= part << shift;
        if byte & 0x80 == 0 {
            *bytes = &bytes[index + 1..];
            return Some(value);
        }
    }
    None
}

/// Text that can be shown as it is: not empty, not too long, and with no
/// control characters that could move the cursor or change colours.
fn plain_text(bytes: &[u8], cap: usize) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?.trim();
    (!text.is_empty() && text.len() <= cap && !text.chars().any(char::is_control)).then(|| text.to_string())
}

/// Reads the block that starts at the front of `bytes`. None when it is not
/// a block of Go 1.18 or later, or does not read cleanly.
pub fn parse(bytes: &[u8]) -> Option<BuildInfo> {
    let header = bytes.get(..HEADER)?;
    if !header.starts_with(MAGIC) || !matches!(header[14], 4 | 8) || header[15] & INLINE == 0 {
        return None;
    }
    let mut rest = &bytes[HEADER..];

    let length = usize::try_from(take_varint(&mut rest)?).ok()?;
    if length > GO_VERSION_CAP || length > rest.len() {
        return None;
    }
    let go_version = plain_text(&rest[..length], GO_VERSION_CAP)?;
    if !(go_version.starts_with("go") || go_version.starts_with("devel ")) {
        return None;
    }
    rest = &rest[length..];

    let length = usize::try_from(take_varint(&mut rest)?).ok()?;
    // Longer module information is read as far as the cap. The main module
    // comes first, so nothing that is shown is lost.
    let modinfo = if length > MODINFO_CAP { &rest[..rest.len().min(MODINFO_CAP)] } else { rest.get(..length)? };
    let modinfo = modinfo.strip_prefix(&INFO_START[..]).unwrap_or(modinfo);
    let modinfo = modinfo.strip_suffix(&INFO_END[..]).unwrap_or(modinfo);
    let text = String::from_utf8_lossy(modinfo);

    let mut info = BuildInfo { go_version, module: None, version: None, package: None };
    for line in text.lines() {
        let mut fields = line.split('\t');
        match (fields.next(), fields.next(), fields.next()) {
            (Some("path"), Some(path), _) if info.package.is_none() => {
                info.package = plain_text(path.as_bytes(), 512);
            }
            (Some("mod"), Some(path), version) if info.module.is_none() => {
                info.module = plain_text(path.as_bytes(), 512);
                info.version = version.and_then(|version| plain_text(version.as_bytes(), 128));
            }
            _ => {}
        }
    }
    Some(info)
}

/// The owner and repository of a module path that names a public-looking
/// GitHub repository: `github.com/<owner>/<repo>`, maybe followed by `/vN`.
pub fn github_repo(module: &str) -> Option<(String, String)> {
    let rest = module.strip_prefix("github.com/")?;
    let mut parts = rest.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    let major =
        |part: &str| part.strip_prefix('v').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    match (parts.next(), parts.next()) {
        (None, _) => {}
        (Some(part), None) if major(part) => {}
        _ => return None,
    }
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (plain(owner) && plain(repo)).then(|| (owner.to_string(), repo.to_string()))
}

/// Adds what the build information says to the row of an unknown file. The
/// row stays unknown and without a version: muster still does not run it.
pub fn describe(item: &mut Item, info: &BuildInfo) {
    const WITHOUT_RUNNING: &str = "read from Go build info without running the file";
    let main = info.main_path();
    if let Some(main) = main {
        item.evidence.push(Evidence::new("go module", main, WITHOUT_RUNNING));
    }
    item.evidence.push(Evidence::new("go toolchain", info.go_version.clone(), "read from Go build info"));
    let release = info.release();
    if let Some(version) = release {
        item.evidence.push(Evidence::new("embedded version", tidy_version(version), WITHOUT_RUNNING));
    }
    let what = match (main, release) {
        (Some(main), Some(version)) => format!("Go program ({main}, {version})"),
        (Some(main), None) => format!("Go program ({main})"),
        (None, _) => "Go program".to_string(),
    };
    item.status.reason = format!("{what}; not in the catalog, and muster has not run it");
    if let Some((owner, repo)) = main.and_then(github_repo) {
        item.evidence.push(Evidence::new(
            "adopt hint",
            format!("mise use --global github:{owner}/{repo}"),
            "the module path looks like a public GitHub repository, so mise could manage it, or an entry in your \
             own catalog. muster asked no server",
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_unsigned_leb128() {
        let mut bytes: &[u8] = &[0x08, 0xff];
        assert_eq!(take_varint(&mut bytes), Some(8));
        assert_eq!(bytes, [0xff]);
        let mut bytes: &[u8] = &[0xe5, 0x8e, 0x26];
        assert_eq!(take_varint(&mut bytes), Some(624_485));
        let mut bytes: &[u8] = &[0x80; 11];
        assert_eq!(take_varint(&mut bytes), None, "more than ten bytes");
        let mut bytes: &[u8] = &[0x80, 0x80];
        assert_eq!(take_varint(&mut bytes), None, "it never ends");
    }

    #[test]
    fn knows_public_github_module_paths() {
        assert_eq!(github_repo("github.com/cli/cli"), Some(("cli".to_string(), "cli".to_string())));
        assert_eq!(github_repo("github.com/cli/cli/v2"), Some(("cli".to_string(), "cli".to_string())));
        assert_eq!(github_repo("github.com/cli/cli/cmd/gh"), None);
        assert_eq!(github_repo("github.com/cli/cli/vx"), None);
        assert_eq!(github_repo("github.com/cli"), None);
        assert_eq!(github_repo("gitlab.com/owner/repo"), None);
        assert_eq!(github_repo("github.com/owner/re po"), None);
    }
}
