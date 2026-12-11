//! Each latest-version source reads its recorded answer.

mod common;

use muster::catalog::{LatestSpec, Source};
use muster::latest::check;
use muster::model::{Latest, LatestState};
use muster::platform::{Dirs, SystemKind};
use muster::system::fake::{FakeSystem, FakeWeb};

fn web(url: &str, body: &str) -> FakeWeb {
    FakeWeb { url: url.to_string(), body: body.to_string(), ..FakeWeb::default() }
}

fn redirect(url: &str, location: &str) -> FakeWeb {
    FakeWeb { url: url.to_string(), location: Some(location.to_string()), ..FakeWeb::default() }
}

fn machine() -> FakeSystem {
    let mut sys = FakeSystem::new(SystemKind::Linux);
    sys.set_env("HOME", "/home/sam");
    sys
}

fn read(sys: &FakeSystem, spec: &LatestSpec) -> Latest {
    let (latest, _) = check(sys, &Dirs::read(sys), spec);
    sys.assert_clean();
    latest
}

fn npm(package: &str) -> LatestSpec {
    LatestSpec { source: Source::Npm, package: Some(package.to_string()), ..LatestSpec::default() }
}

fn text(url: &str) -> LatestSpec {
    LatestSpec { source: Source::Text, url: Some(url.to_string()), ..LatestSpec::default() }
}

fn github(repo: &str) -> LatestSpec {
    LatestSpec { source: Source::Github, repo: Some(repo.to_string()), ..LatestSpec::default() }
}

const TAGS: &str = "https://registry.npmjs.org/-/package/@openai%2fcodex/dist-tags";

#[test]
fn npm_reads_the_publishers_tag() {
    let mut sys = machine();
    sys.add_web(web(TAGS, r#"{"latest": "0.173.0", "alpha": "0.174.0-alpha.2"}"#));
    let latest = read(&sys, &npm("@openai/codex"));
    assert_eq!(latest.state, LatestState::Read);
    assert_eq!(latest.version.as_deref(), Some("0.173.0"));
    assert_eq!(latest.source.as_deref(), Some("registry.npmjs.org"));
    assert_eq!(latest.channel, None);
    assert_eq!(sys.fetched(), [TAGS], "one request, to the address the catalog names");
}

#[test]
fn npm_reads_another_tag_when_the_catalog_names_one() {
    let mut sys = machine();
    sys.add_web(web(TAGS, r#"{"latest": "0.173.0", "alpha": "0.174.0-alpha.2"}"#));
    let spec = LatestSpec { tag: Some("alpha".to_string()), ..npm("@openai/codex") };
    let latest = read(&sys, &spec);
    assert_eq!(latest.version.as_deref(), Some("0.174.0-alpha.2"));
    assert_eq!(latest.channel.as_deref(), Some("alpha"));

    let spec = LatestSpec { tag: Some("nightly".to_string()), ..npm("@openai/codex") };
    let latest = read(&sys, &spec);
    assert_eq!(latest.state, LatestState::CannotTell);
    assert_eq!(latest.reason.as_deref(), Some("@openai/codex has no tag nightly"));
}

#[test]
fn a_private_package_is_asked_of_its_own_registry_only() {
    let mut sys = machine();
    sys.add_web(web("https://npm.example.com/-/package/@corp%2ftool/dist-tags", r#"{"latest": "3.1.0"}"#));
    let spec = LatestSpec { registry: Some("https://npm.example.com/".to_string()), ..npm("@corp/tool") };
    let latest = read(&sys, &spec);
    assert_eq!(latest.version.as_deref(), Some("3.1.0"));
    assert_eq!(latest.source.as_deref(), Some("npm.example.com"));
    assert!(sys.fetched().iter().all(|url| !url.contains("registry.npmjs.org")), "{:?}", sys.fetched());
}

#[test]
fn plain_text_is_read_with_its_trailing_newline() {
    let mut sys = machine();
    sys.add_web(web("https://dl.k8s.io/release/stable.txt", "v1.37.3\n"));
    let latest = read(&sys, &text("https://dl.k8s.io/release/stable.txt"));
    assert_eq!(latest.version.as_deref(), Some("1.37.3"));
    assert_eq!(latest.source.as_deref(), Some("dl.k8s.io"));
}

#[test]
fn plain_text_follows_the_users_channel() {
    let spec = LatestSpec {
        channel_file: Some("~/.claude/settings.json".to_string()),
        channel_key: Some("autoUpdatesChannel".to_string()),
        channel_default: Some("latest".to_string()),
        ..text("https://downloads.claude.ai/claude-code-releases/{channel}")
    };
    let mut sys = machine();
    sys.add_web(web("https://downloads.claude.ai/claude-code-releases/latest", "2.1.334"));
    sys.add_web(web("https://downloads.claude.ai/claude-code-releases/stable", "2.1.331"));

    let latest = read(&sys, &spec);
    assert_eq!((latest.version.as_deref(), latest.channel.as_deref()), (Some("2.1.334"), Some("latest")));

    sys.add_file("/home/sam/.claude/settings.json", r#"{"autoUpdatesChannel": "stable"}"#);
    let (latest, evidence) = check(&sys, &Dirs::read(&sys), &spec);
    assert_eq!((latest.version.as_deref(), latest.channel.as_deref()), (Some("2.1.331"), Some("stable")));
    assert!(evidence.iter().any(|fact| fact.fact == "channel" && fact.value == "stable"));
    assert!(evidence.iter().any(|fact| fact.fact == "latest version" && fact.source.ends_with("/stable")));

    // A channel name that is not a plain word is not put into an address.
    sys.add_file("/home/sam/.claude/settings.json", r#"{"autoUpdatesChannel": "../../evil?x="}"#);
    let latest = read(&sys, &spec);
    assert_eq!(latest.channel.as_deref(), Some("latest"));
}

#[test]
fn the_release_redirect_gives_the_tag() {
    let mut sys = machine();
    sys.add_web(redirect(
        "https://github.com/cli/cli/releases/latest",
        "https://github.com/cli/cli/releases/tag/v2.106.0",
    ));
    let latest = read(&sys, &github("cli/cli"));
    assert_eq!(latest.version.as_deref(), Some("2.106.0"));
    assert_eq!(latest.source.as_deref(), Some("github.com/cli/cli"));
    assert_eq!(sys.fetched(), ["https://github.com/cli/cli/releases/latest"], "the redirect is read, not followed");
}

#[test]
fn a_tag_prefix_from_the_catalog_is_removed() {
    let mut sys = machine();
    sys.add_web(redirect(
        "https://github.com/acme/tool/releases/latest",
        "https://github.com/acme/tool/releases/tag/tool-4.2.0",
    ));
    let spec = LatestSpec { tag_prefix: Some("tool-".to_string()), ..github("acme/tool") };
    assert_eq!(read(&sys, &spec).version.as_deref(), Some("4.2.0"));
    // Without the prefix the tag is still one word, so it is shown as it is.
    assert_eq!(read(&sys, &github("acme/tool")).version.as_deref(), Some("tool-4.2.0"));
}

#[test]
fn an_answer_that_is_not_a_version_cannot_be_told() {
    let mut sys = machine();
    sys.add_web(web("https://example.com/latest", "<html><body>Service temporarily unavailable</body></html>"));
    let latest = read(&sys, &text("https://example.com/latest"));
    assert_eq!(latest.state, LatestState::CannotTell);
    assert_eq!(latest.reason.as_deref(), Some("the answer from example.com is not a version"));
    assert_eq!(latest.version, None);

    sys.add_web(web(TAGS, "<html>sign in</html>"));
    let latest = read(&sys, &npm("@openai/codex"));
    assert_eq!(latest.state, LatestState::CannotTell);

    sys.add_web(redirect("https://github.com/acme/none/releases/latest", "https://github.com/acme/none/releases"));
    let latest = read(&sys, &github("acme/none"));
    assert_eq!(latest.reason.as_deref(), Some("acme/none has no published release"));
}

#[test]
fn a_refusal_cannot_be_told_and_a_server_fault_is_not_checked() {
    let mut sys = machine();
    sys.add_web(FakeWeb { url: TAGS.to_string(), status: Some(404), body: "{}".to_string(), ..FakeWeb::default() });
    let latest = read(&sys, &npm("@openai/codex"));
    assert_eq!(latest.state, LatestState::CannotTell);
    assert_eq!(latest.reason.as_deref(), Some("registry.npmjs.org does not know it (status 404)"));

    sys.add_web(FakeWeb { url: TAGS.to_string(), status: Some(503), ..FakeWeb::default() });
    let latest = read(&sys, &npm("@openai/codex"));
    assert_eq!(latest.state, LatestState::NotChecked);
    assert_eq!(latest.reason.as_deref(), Some("registry.npmjs.org answered with status 503"));
}

#[test]
fn offline_and_slow_answers_are_not_checked() {
    let mut sys = machine();
    sys.add_web(FakeWeb { url: TAGS.to_string(), error: Some("offline".to_string()), ..FakeWeb::default() });
    let latest = read(&sys, &npm("@openai/codex"));
    assert_eq!(latest.state, LatestState::NotChecked);
    assert_eq!(latest.reason.as_deref(), Some("offline: registry.npmjs.org could not be reached"));

    sys.add_web(FakeWeb { url: TAGS.to_string(), error: Some("timeout".to_string()), ..FakeWeb::default() });
    let latest = read(&sys, &npm("@openai/codex"));
    assert_eq!(latest.reason.as_deref(), Some("timed out: registry.npmjs.org did not answer in 10 seconds"));
}

#[test]
fn no_source_makes_no_request() {
    let sys = machine();
    let latest = read(&sys, &LatestSpec::default());
    assert_eq!(latest.state, LatestState::NoSource);
    assert_eq!(sys.fetched(), Vec::<String>::new());
}

/// Concourse fly's latest version: the one its server runs.
fn fly() -> LatestSpec {
    LatestSpec { concourse_flyrc: Some("~/.flyrc".to_string()), ..github("concourse/concourse") }
}

const FLYRC: &str = "/home/sam/.flyrc";
const INFO: &str = "https://concourse.example.com/api/v1/info";
const RELEASES: &str = "https://github.com/concourse/concourse/releases/latest";

/// One target of a `~/.flyrc`.
fn target(name: &str, api: &str) -> String {
    format!("  {name}:\n    api: {api}\n    team: main\n    token:\n      type: bearer\n      value: x\n")
}

#[test]
fn fly_reads_the_version_of_the_one_server_its_flyrc_names() {
    let mut sys = machine();
    // Two targets, two teams, one server.
    let both = format!(
        "targets:\n{}{}",
        target("ci", "https://concourse.example.com"),
        target("ci-other", "\"https://concourse.example.com/\"")
    );
    sys.add_file(FLYRC, &both);
    sys.add_web(web(
        INFO,
        r#"{"version":"7.11.2","worker_version":"2.5","external_url":"https://concourse.example.com"}"#,
    ));
    let (latest, evidence) = check(&sys, &Dirs::read(&sys), &fly());
    sys.assert_clean();
    assert_eq!(latest.state, LatestState::Read);
    assert_eq!(latest.version.as_deref(), Some("7.11.2"));
    assert_eq!(latest.source.as_deref(), Some("concourse.example.com"));
    assert_eq!(sys.fetched(), [INFO], "the server, and not GitHub");
    let has = |fact: &str, value: &str, source: &str| {
        evidence.iter().any(|known| known.fact == fact && known.value == value && known.source == source)
    };
    assert!(has("server", "concourse.example.com", "read from ~/.flyrc"), "{evidence:?}");
    assert!(has("latest version", "7.11.2", &format!("from {INFO}")), "{evidence:?}");
}

#[test]
fn an_unreachable_concourse_server_is_not_checked_and_github_is_not_asked() {
    let mut sys = machine();
    sys.add_file(FLYRC, &format!("targets:\n{}", target("ci", "https://concourse.example.com")));
    sys.add_web(FakeWeb { url: INFO.to_string(), error: Some("offline".to_string()), ..FakeWeb::default() });
    let latest = read(&sys, &fly());
    assert_eq!(latest.state, LatestState::NotChecked);
    assert_eq!(latest.reason.as_deref(), Some("offline: concourse.example.com could not be reached"));
    assert_eq!(latest.source.as_deref(), Some("concourse.example.com"));
    assert_eq!(sys.fetched(), [INFO]);

    // A server that refuses is a "cannot tell", also without GitHub.
    let mut sys = machine();
    sys.add_file(FLYRC, &format!("targets:\n{}", target("ci", "https://concourse.example.com")));
    sys.add_web(FakeWeb { url: INFO.to_string(), status: Some(403), ..FakeWeb::default() });
    let latest = read(&sys, &fly());
    assert_eq!(latest.state, LatestState::CannotTell);
    assert_eq!(sys.fetched(), [INFO]);
}

#[test]
fn without_one_concourse_server_fly_reads_the_newest_release() {
    // No ~/.flyrc at all.
    let mut sys = machine();
    sys.add_web(redirect(RELEASES, "https://github.com/concourse/concourse/releases/tag/v8.3.4"));
    let (latest, evidence) = check(&sys, &Dirs::read(&sys), &fly());
    sys.assert_clean();
    assert_eq!(latest.version.as_deref(), Some("8.3.4"));
    assert_eq!(latest.source.as_deref(), Some("github.com/concourse/concourse"));
    assert!(evidence.iter().all(|fact| fact.fact != "server"), "{evidence:?}");

    // A ~/.flyrc with no target.
    sys.add_file(FLYRC, "targets: {}\n");
    assert_eq!(read(&sys, &fly()).version.as_deref(), Some("8.3.4"));

    // Two servers: muster does not choose, and says so.
    let two = format!(
        "targets:\n{}{}",
        target("ci", "https://concourse.example.com"),
        target("old", "https://old-concourse.example.com")
    );
    sys.add_file(FLYRC, &two);
    let (latest, evidence) = check(&sys, &Dirs::read(&sys), &fly());
    sys.assert_clean();
    assert_eq!(latest.version.as_deref(), Some("8.3.4"));
    let note = evidence.iter().find(|fact| fact.fact == "server").expect("a note about the servers");
    assert_eq!((note.value.as_str(), note.source.as_str()), ("multiple targets in ~/.flyrc", "falling back to GitHub"));
    assert!(sys.fetched().iter().all(|url| !url.contains("example.com")), "{:?}", sys.fetched());
}
