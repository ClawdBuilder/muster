//! Reading the latest version from the place the catalog names.
//!
//! The latest version is the one the publisher names on the user's channel.
//! muster does not look for the highest number.

use std::time::Duration;

use crate::catalog::{LatestSpec, Source};
use crate::model::{Evidence, Latest, tidy_version};
use crate::platform::Dirs;
use crate::probe::version::looks_like_version;
use crate::system::{System, WebAnswer, WebError};

/// How long one latest-version check may take.
pub const LIMIT: Duration = Duration::from_secs(10);

const NPM_REGISTRY: &str = "https://registry.npmjs.org";

/// The answer for every item when checks are turned off.
pub fn offline() -> Latest {
    Latest::not_checked("offline: checks were turned off")
}

/// The part of an address that names the server.
fn host_of(url: &str) -> &str {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    rest.split('/').next().unwrap_or(rest)
}

/// The most of `~/.flyrc` that is read.
const FLYRC_CAP: usize = 256 * 1024;

/// The different `api:` addresses of the targets in a `~/.flyrc`, in the
/// order they are written. An address that is not a plain http or https
/// address is left out.
fn flyrc_servers(text: &str) -> Vec<String> {
    let mut servers: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some(value) = line.trim().strip_prefix("api:") else { continue };
        let value = value.trim().trim_matches(['"', '\'']).trim_end_matches('/');
        let plain = (value.starts_with("https://") || value.starts_with("http://"))
            && !host_of(value).is_empty()
            && !value.chars().any(|letter| letter.is_whitespace() || letter.is_control());
        if plain && !servers.iter().any(|known| known == value) {
            servers.push(value.to_string());
        }
    }
    servers
}

/// The version the one Concourse server of `~/.flyrc` runs: `fly` must match
/// it, so it is the latest version for `fly`. None when the file names no
/// server or more than one: then the newest release is read instead.
fn from_concourse(
    sys: &dyn System,
    dirs: &Dirs,
    flyrc: &str,
    evidence: &mut Vec<Evidence>,
) -> Option<(Latest, String, String)> {
    let text = dirs
        .expand(flyrc)
        .and_then(|path| sys.read(&path, FLYRC_CAP).ok())
        .map(|content| String::from_utf8_lossy(&content).into_owned())?;
    let servers = flyrc_servers(&text);
    let api = match servers.as_slice() {
        [] => return None,
        [only] => only,
        _ => {
            evidence.push(Evidence::new("server", format!("multiple targets in {flyrc}"), "falling back to GitHub"));
            return None;
        }
    };
    let host = host_of(api).to_string();
    evidence.push(Evidence::new("server", host.clone(), format!("read from {flyrc}")));
    let url = format!("{api}/api/v1/info");
    let answer = match sys.web_get(&url, LIMIT, true) {
        Ok(answer) => answer,
        Err(error) => return Some((not_reached(&url, error), url, host)),
    };
    if let Some(latest) = refused(&url, &answer) {
        return Some((latest, url, host));
    }
    let named = serde_json::from_str::<serde_json::Value>(&answer.body)
        .ok()
        .and_then(|json| json.get("version")?.as_str().map(str::to_string));
    let latest = match named.as_deref().map(tidy_version) {
        Some(version) if looks_like_version(version) => Latest::read(version),
        Some(_) => Latest::cannot_tell(format!("the version {host} names is not a version")),
        None => Latest::cannot_tell(format!("the answer from {host} names no version")),
    };
    Some((latest, url, host))
}

/// The user's channel, from the settings file the catalog names.
fn channel_of(sys: &dyn System, dirs: &Dirs, spec: &LatestSpec) -> Option<(String, Evidence)> {
    let default = spec.channel_default.clone().unwrap_or_else(|| "latest".to_string());
    let (Some(file), Some(key)) = (&spec.channel_file, &spec.channel_key) else {
        return spec
            .url
            .as_ref()
            .filter(|url| url.contains("{channel}"))
            .map(|_| (default.clone(), Evidence::new("channel", default.clone(), "the catalog's default")));
    };
    let path = dirs.expand(file);
    let chosen = path
        .as_ref()
        .and_then(|path| sys.read(path, 1024 * 1024).ok())
        .and_then(|content| serde_json::from_slice::<serde_json::Value>(&content).ok())
        .and_then(|json| json.get(key)?.as_str().map(str::to_string))
        .filter(|channel| {
            !channel.is_empty() && channel.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        });
    let shown = path.unwrap_or_else(|| file.clone());
    Some(match chosen {
        Some(channel) => (channel.clone(), Evidence::new("channel", channel, format!("`{key}` in {shown}"))),
        None => {
            (default.clone(), Evidence::new("channel", default, format!("the default; {shown} does not set `{key}`")))
        }
    })
}

pub(crate) fn not_reached(url: &str, error: WebError) -> Latest {
    let host = host_of(url);
    match error {
        WebError::Offline(_) => Latest::not_checked(format!("offline: {host} could not be reached")),
        WebError::TimedOut => {
            Latest::not_checked(format!("timed out: {host} did not answer in {} seconds", LIMIT.as_secs()))
        }
        WebError::Other(message) => Latest::not_checked(format!("the request to {host} failed: {message}")),
    }
}

/// Sorts out answers that are not a plain success.
pub(crate) fn refused(url: &str, answer: &WebAnswer) -> Option<Latest> {
    let host = host_of(url);
    match answer.status {
        200..=399 => None,
        404 => Some(Latest::cannot_tell(format!("{host} does not know it (status 404)"))),
        status @ 400..=499 => Some(Latest::cannot_tell(format!("{host} refused the request (status {status})"))),
        status => Some(Latest::not_checked(format!("{host} answered with status {status}"))),
    }
}

fn from_npm(sys: &dyn System, spec: &LatestSpec) -> (Latest, String) {
    let package = spec.package.as_deref().unwrap_or_default();
    let registry = spec.registry.as_deref().unwrap_or(NPM_REGISTRY).trim_end_matches('/');
    let url = format!("{registry}/-/package/{}/dist-tags", package.replace('/', "%2f"));
    let tag = spec.npm_tag();
    let answer = match sys.web_get(&url, LIMIT, true) {
        Ok(answer) => answer,
        Err(error) => return (not_reached(&url, error), url),
    };
    if let Some(latest) = refused(&url, &answer) {
        return (latest, url);
    }
    let tags: Option<serde_json::Value> = serde_json::from_str(&answer.body).ok();
    let latest = match tags.as_ref().and_then(|tags| tags.as_object()) {
        None => Latest::cannot_tell(format!("the answer from {} is not a list of tags", host_of(&url))),
        Some(tags) => match tags.get(tag).and_then(|version| version.as_str()) {
            Some(version) if looks_like_version(version) => Latest::read(version),
            Some(_) => Latest::cannot_tell(format!("the tag {tag} of {package} is not a version")),
            None => Latest::cannot_tell(format!("{package} has no tag {tag}")),
        },
    };
    (latest, url)
}

fn from_text(sys: &dyn System, spec: &LatestSpec, channel: Option<&str>) -> (Latest, String) {
    let url = spec.url.as_deref().unwrap_or_default().replace("{channel}", channel.unwrap_or("latest"));
    let answer = match sys.web_get(&url, LIMIT, true) {
        Ok(answer) => answer,
        Err(error) => return (not_reached(&url, error), url),
    };
    if let Some(latest) = refused(&url, &answer) {
        return (latest, url);
    }
    let version = tidy_version(&answer.body);
    let latest = if looks_like_version(version) {
        Latest::read(version)
    } else {
        Latest::cannot_tell(format!("the answer from {} is not a version", host_of(&url)))
    };
    (latest, url)
}

/// The page that leads to a repository's newest release.
fn newest_release_page(repo: &str) -> String {
    format!("https://github.com/{repo}/releases/latest")
}

/// The tag of a repository's newest release on GitHub. On a failure, the
/// answer to show in place of a version.
pub fn newest_tag(sys: &dyn System, repo: &str) -> Result<String, Latest> {
    let url = newest_release_page(repo);
    // The page redirects to the newest release's tag. Reading the redirect
    // needs no API request, so there is no hourly limit.
    let answer = sys.web_get(&url, LIMIT, false).map_err(|error| not_reached(&url, error))?;
    if let Some(latest) = refused(&url, &answer) {
        return Err(latest);
    }
    let tag = answer.location.as_deref().and_then(|location| location.split("/releases/tag/").nth(1));
    match tag {
        None => Err(Latest::cannot_tell(format!("{repo} has no published release"))),
        Some(tag) => Ok(tag.split(['?', '#']).next().unwrap_or(tag).to_string()),
    }
}

fn from_github(sys: &dyn System, spec: &LatestSpec) -> (Latest, String) {
    let repo = spec.repo.as_deref().unwrap_or_default();
    let url = newest_release_page(repo);
    let tag = match newest_tag(sys, repo) {
        Ok(tag) => tag,
        Err(latest) => return (latest, url),
    };
    let version = spec.tag_prefix.as_deref().and_then(|prefix| tag.strip_prefix(prefix)).unwrap_or(&tag);
    let version = tidy_version(version);
    let latest = if looks_like_version(version) {
        Latest::read(version)
    } else {
        Latest::cannot_tell(format!("the newest release of {repo} is tagged {tag:?}, which is not a version"))
    };
    (latest, url)
}

/// Reads the latest version for one catalog entry. Makes at most one web
/// request: to the address the catalog names, or for Concourse `fly` to the
/// one server its `~/.flyrc` names.
pub fn check(sys: &dyn System, dirs: &Dirs, spec: &LatestSpec) -> (Latest, Vec<Evidence>) {
    let mut evidence = Vec::new();
    let channel = channel_of(sys, dirs, spec);
    if spec.source != Source::None
        && let Some(flyrc) = &spec.concourse_flyrc
        && let Some((mut latest, url, host)) = from_concourse(sys, dirs, flyrc, &mut evidence)
    {
        latest.source = Some(host);
        if let Some(version) = &latest.version {
            evidence.push(Evidence::new("latest version", version.clone(), format!("from {url}")));
        }
        return (latest, evidence);
    }
    let (mut latest, url) = match spec.source {
        Source::None => return (Latest::no_source(), evidence),
        Source::Npm => from_npm(sys, spec),
        Source::Text => from_text(sys, spec, channel.as_ref().map(|(channel, _)| channel.as_str())),
        Source::Github => from_github(sys, spec),
    };
    latest.source = Some(match spec.source {
        Source::Github => format!("github.com/{}", spec.repo.as_deref().unwrap_or_default()),
        _ => host_of(&url).to_string(),
    });
    match (spec.source, channel) {
        (Source::Npm, _) => latest.channel = spec.tag.clone(),
        (_, Some((name, proof))) => {
            latest.channel = Some(name);
            evidence.push(proof);
        }
        _ => {}
    }
    if let Some(version) = &latest.version {
        evidence.push(Evidence::new("latest version", version.clone(), format!("from {url}")));
    }
    (latest, evidence)
}
