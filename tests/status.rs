//! Every status word, and the summary that never overclaims.

mod common;

use std::sync::Arc;

use common::{fixture, gather, gather_with, row, row_at};
use muster::catalog::Catalog;
use muster::checks::{self, Options};
use muster::model::{Installed, Item, Latest, LatestState, StatusWord, Summary, status_of};
use muster::system::fake::{FakeRun, FakeWeb};

#[test]
fn equal_versions_are_current() {
    let (_, report) = gather(fixture("linux-wsl"));
    let claude = row(&report, "Claude Code");
    assert_eq!(claude.status.word, StatusWord::Current);
    assert_eq!(claude.status.reason, "channel: latest");
    assert_eq!(claude.latest.channel.as_deref(), Some("latest"));
    // A tag written with a "v" is the same version.
    let (_, report) = gather(fixture("windows"));
    let hermes = row(&report, "Hermes Agent");
    assert_eq!((hermes.status.word, hermes.latest.version.as_deref()), (StatusWord::Current, Some("0.23.6")));
}

#[test]
fn different_versions_are_an_update() {
    let (_, report) = gather(fixture("windows"));
    let codex = row(&report, "Codex CLI");
    assert_eq!(codex.status.word, StatusWord::UpdateAvailable);
    assert_eq!(codex.status.reason, "0.166.0 to 0.173.0");
    assert_eq!(codex.latest.source.as_deref(), Some("registry.npmjs.org"));
    assert_eq!(row(&report, "Pi").status.reason, "0.99.1 to 1.7.0");
    assert_eq!(row(&report, "GitHub CLI").status.reason, "2.92.0 to 2.106.0");
    // Versions that are dates can only be equal or different.
    assert_eq!(row(&report, "yt-dlp").status.reason, "2026.06.09 to 2026.11.23");
}

#[test]
fn an_installed_version_newer_than_the_published_one_cannot_be_told() {
    let (_, report) = gather(fixture("linux-wsl"));
    let opencode = row(&report, "opencode");
    assert_eq!(opencode.status.word, StatusWord::CannotTell);
    assert_eq!(opencode.status.reason, "installed 2.5.0 is newer than the published 2.4.4");
}

#[test]
fn the_publishers_latest_wins_over_a_higher_numbered_tag() {
    let (_, report) = gather(fixture("linux-wsl"));
    let dsh = row(&report, "dsh");
    assert_eq!(dsh.latest.version.as_deref(), Some("0.2.2-rc.5"), "not the alpha, which is numbered higher");
    assert_eq!(dsh.status.word, StatusWord::UpdateAvailable);

    let (_, report) = gather(fixture("windows"));
    assert_eq!(row(&report, "Codex CLI").latest.version.as_deref(), Some("0.173.0"));
}

#[test]
fn the_users_channel_decides_what_latest_means() {
    // The settings file says "stable": 2.1.331 is the latest there.
    let (sys, report) = gather(fixture("windows"));
    let claude = row(&report, "Claude Code");
    assert_eq!(claude.status.word, StatusWord::Current);
    assert_eq!(claude.status.reason, "channel: stable");
    assert!(sys.fetched().contains(&"https://downloads.claude.ai/claude-code-releases/stable".to_string()));
    assert!(claude.evidence.iter().any(|fact| fact.fact == "channel" && fact.source.contains("autoUpdatesChannel")));

    // The same machine on "latest": 2.1.334 is published, 2.1.331 is behind.
    let mut sys = fixture("windows");
    sys.add_file(r"C:\Users\sam\.claude\settings.json", r#"{"autoUpdatesChannel": "latest"}"#);
    let (_, report) = gather(sys);
    let claude = row(&report, "Claude Code");
    assert_eq!(claude.status.word, StatusWord::UpdateAvailable);
    assert_eq!(claude.status.reason, "2.1.331 to 2.1.334");

    // No settings file: the catalog's default channel.
    let mut sys = fixture("windows");
    sys.delete(r"C:\Users\sam\.claude");
    let (_, report) = gather(sys);
    assert_eq!(row(&report, "Claude Code").latest.channel.as_deref(), Some("latest"));
}

#[test]
fn a_check_that_times_out_is_not_checked() {
    let (_, report) = gather(fixture("linux-wsl"));
    let uv = row(&report, "uv");
    assert_eq!(uv.status.word, StatusWord::NotChecked);
    assert_eq!(uv.status.reason, "timed out: github.com did not answer in 10 seconds");
    assert_eq!(uv.installed.version.as_deref(), Some("0.13.5"), "the installed side is still shown");
}

#[test]
fn offline_every_latest_version_is_not_checked() {
    let mut sys = fixture("windows");
    sys.go_offline();
    let (_, report) = gather(sys);
    let checked: Vec<&Item> = report.items.iter().filter(|item| item.latest.state != LatestState::None).collect();
    assert!(checked.len() >= 8);
    for item in &checked {
        if item.latest.state == LatestState::NoSource {
            continue;
        }
        // winget answers from its own copy of its source; muster makes no
        // web request for it. With --offline it is not asked either.
        if item.latest.source.as_deref() == Some("winget") {
            assert_eq!(item.name, "GitHub CLI");
            continue;
        }
        assert_eq!(item.status.word, StatusWord::NotChecked, "{}", item.name);
        assert!(item.status.reason.starts_with("offline"), "{}: {}", item.name, item.status.reason);
        assert!(item.installed.version.is_some(), "{}: installed versions are still shown", item.name);
    }
    assert_eq!(report.summary.current, 0);
    assert!(!report.summary.all_current);
    assert!(report.summary.line().contains("9 not checked"), "{}", report.summary.line());
}

#[test]
fn with_checks_turned_off_no_request_is_made() {
    let (sys, report) = gather_with(fixture("linux-wsl"), Options { offline: true });
    assert_eq!(sys.fetched(), Vec::<String>::new());
    let claude = row(&report, "Claude Code");
    assert_eq!(claude.status.word, StatusWord::NotChecked);
    assert_eq!(claude.status.reason, "offline: checks were turned off");
    assert_eq!(claude.installed.version.as_deref(), Some("2.1.334"));
}

#[test]
fn an_item_with_no_published_latest_cannot_be_told() {
    // A user's entry replaces the built-in one: this one publishes nothing.
    let mut catalog = Catalog::built_in();
    let own = r#"
format = 1

[[agent]]
id = "agy"
name = "Antigravity"
commands = ["agy"]

  [[agent.install]]
  kind = "file"
  system = "windows"
  path = "{localappdata}/agy/bin/agy.exe"
  version_args = ["--version"]
  update = ["update"]

  [agent.latest]
  source = "none"
"#;
    catalog.add_file("own.toml", own, false);
    assert_eq!(catalog.problems(), Vec::<(&str, &str)>::new());
    let sys = Arc::new(fixture("windows"));
    let report = checks::gather(sys.clone(), Arc::new(catalog), Options::default());
    sys.assert_clean();
    assert!(!sys.fetched().iter().any(|url| url.contains("antigravity")), "nothing is asked for it");
    let agy = row(&report, "Antigravity");
    assert_eq!(agy.status.word, StatusWord::CannotTell);
    assert_eq!(agy.status.reason, "no published latest version; update with `agy update`");
    assert_eq!(agy.latest.state, LatestState::NoSource);
}

#[test]
fn a_release_page_without_a_release_cannot_be_told() {
    let (_, report) = gather(fixture("linux-wsl"));
    let fly = row(&report, "Concourse fly");
    assert_eq!(fly.status.word, StatusWord::CannotTell);
    assert_eq!(fly.status.reason, "concourse/concourse has no published release");
}

#[test]
fn fly_is_compared_with_the_concourse_server_its_flyrc_names() {
    let info = "https://concourse.example.com/api/v1/info";
    let with_server = |answer: FakeWeb| {
        let mut sys = fixture("linux-wsl");
        sys.add_file("/home/sam/.flyrc", "targets:\n  ci:\n    api: https://concourse.example.com\n    team: main\n");
        sys.add_web(answer);
        let (sys, report) = gather(sys);
        assert!(sys.fetched().iter().all(|url| !url.contains("concourse/concourse")), "{:?}", sys.fetched());
        row(&report, "Concourse fly").clone()
    };
    let server = |version: &str| FakeWeb {
        url: info.to_string(),
        body: format!(r#"{{"version":"{version}","worker_version":"2.5"}}"#),
        ..FakeWeb::default()
    };
    // The server runs the version fly has.
    let fly = with_server(server("7.11.2"));
    assert_eq!(fly.status.word, StatusWord::Current);
    assert_eq!(fly.latest.source.as_deref(), Some("concourse.example.com"));
    // The server was upgraded.
    let fly = with_server(server("7.12.0"));
    assert_eq!((fly.status.word, fly.status.reason.as_str()), (StatusWord::UpdateAvailable, "7.11.2 to 7.12.0"));
    // Off the VPN the server does not answer, and no other version stands in.
    let fly = with_server(FakeWeb { url: info.to_string(), error: Some("offline".to_string()), ..FakeWeb::default() });
    assert_eq!(fly.status.word, StatusWord::NotChecked);
    assert_eq!(fly.latest.version, None);
}

#[test]
fn version_output_that_cannot_be_read_cannot_be_told() {
    let mut sys = fixture("windows");
    sys.add_simple_run(r"C:\Users\sam\AppData\Local\agy\bin\agy.exe", &["--version"], "usage: agy <command>\n");
    sys.add_run(FakeRun {
        program: r"C:\Program Files\GitHub CLI\gh.exe".into(),
        args: vec!["--version".into()],
        times_out: true,
        ..FakeRun::default()
    });
    let (_, report) = gather(sys);
    let agy = row(&report, "Antigravity");
    assert_eq!(agy.status.word, StatusWord::CannotTell);
    assert_eq!(agy.status.reason, "the output of `agy.exe --version` was not understood");
    assert_eq!(agy.latest.version.as_deref(), Some("1.5.24"), "the latest side is still shown");
    let gh = row(&report, "GitHub CLI");
    assert_eq!(gh.status.word, StatusWord::CannotTell);
    assert_eq!(gh.status.reason, "`gh.exe --version` did not answer within 5 seconds");
}

#[test]
fn a_program_that_does_not_start_is_broken() {
    let mut sys = fixture("windows");
    sys.add_run(FakeRun {
        program: r"C:\Users\sam\.local\bin\claude.exe".into(),
        args: vec!["--version".into()],
        fails: Some("%1 is not a valid Win32 application".into()),
        ..FakeRun::default()
    });
    let (_, report) = gather(sys);
    let claude = row(&report, "Claude Code");
    assert_eq!(claude.status.word, StatusWord::Broken);
    assert!(claude.status.reason.starts_with("it could not be started"), "{}", claude.status.reason);
}

#[test]
fn rows_without_a_version_say_what_they_are() {
    let (_, report) = gather(fixture("linux-wsl"));
    for (path, reason) in [
        ("/home/sam/bin/backup.sh", "your own script"),
        ("/home/sam/.local/bin/mytool", "muster does not know this program and has not run it"),
        ("/home/sam/.local/bin/agy.1796228513240919936.old", "left behind by an update of Antigravity"),
    ] {
        let item = row_at(&report, path);
        assert_eq!(item.status.word, StatusWord::NoVersion);
        assert_eq!(item.status.reason, reason);
        assert_eq!(item.latest.state, LatestState::None);
    }
}

#[test]
fn every_status_word_appears_and_the_summary_counts_each() {
    let (_, report) = gather(fixture("linux-wsl"));
    for word in StatusWord::ALL {
        assert!(report.items.iter().any(|item| item.status.word == word), "no row is {:?}", word.as_str());
    }
    let summary = &report.summary;
    assert_eq!(summary, &Summary::of(&report.items));
    let total: usize = StatusWord::ALL.iter().map(|word| summary.count(*word)).sum();
    assert_eq!(total, summary.items);
    assert_eq!(summary.items, report.items.len());
    assert!(!summary.all_current);
    let line = summary.line();
    for word in StatusWord::ALL {
        assert!(line.contains(&format!("{} {}", summary.count(word), word.as_str())), "{line}");
    }
    assert!(!line.to_lowercase().contains("all"), "{line}");
}

/// A row with only the fields the summary looks at.
fn stub(installed: Installed, latest: Latest) -> Item {
    let (_, report) = gather(fixture("linux-wsl"));
    let mut item = row(&report, "Claude Code").clone();
    item.installed = installed;
    item.latest = latest;
    item.status = status_of(&item.installed, &item.latest);
    item
}

#[test]
fn the_summary_says_all_current_only_when_every_versioned_row_is() {
    let current = || stub(Installed::read("1.0.0"), Latest::read("1.0.0"));
    let script = || stub(Installed::none(), Latest::none());

    let all = Summary::of(&[current(), current(), script()]);
    assert!(all.all_current);
    assert_eq!(all.line(), "All 2 rows with a version are current. 1 other row has no version.");

    for unsettled in [
        stub(Installed::read("1.0.0"), Latest::not_checked("offline")),
        stub(Installed::read("1.0.0"), Latest::pending()),
        stub(Installed::read("1.0.0"), Latest::no_source()),
        stub(Installed::read("1.0.0"), Latest::read("1.1.0")),
        stub(Installed::broken("gone"), Latest::none()),
        stub(Installed::pending(), Latest::read("1.0.0")),
    ] {
        let summary = Summary::of(&[current(), unsettled.clone()]);
        assert!(!summary.all_current, "{:?}", unsettled.status);
        assert!(!summary.line().starts_with("All"), "{}", summary.line());
    }

    // Rows without a version alone are not "all current".
    let none = Summary::of(&[script()]);
    assert!(!none.all_current);
    assert_eq!(none.line(), "1 row: 1 no version.");
    assert_eq!(Summary::of(&[]).line(), "No rows.");
}
