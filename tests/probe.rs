//! Finding items, against both made-up machines.

mod common;

use common::{fixture, gather, row, row_at};
use muster::model::{How, InstallKind, Item, Kind, Owner, Report, StatusWord, Verb};
use muster::system::System;
use muster::system::fake::FakeWeb;

fn installed(item: &Item) -> &str {
    item.installed.version.as_deref().unwrap_or("(none)")
}

fn note<'a>(report: &'a Report, code: &str) -> &'a str {
    report
        .notes
        .iter()
        .find(|note| note.code == code)
        .map(|note| note.text.as_str())
        .unwrap_or_else(|| panic!("no note {code}: {:?}", report.notes))
}

#[test]
fn every_windows_agent_is_found_with_its_install_owner_and_version() {
    let (_, report) = gather(fixture("windows"));
    let expected = [
        ("Claude Code", InstallKind::File, Owner::Itself, "2.1.331", r"C:\Users\sam\.local\bin\claude.exe"),
        ("Codex CLI", InstallKind::Npm, Owner::Npm, "0.166.0", r"C:\Users\sam\AppData\Roaming\npm\codex.cmd"),
        ("Droid", InstallKind::Npm, Owner::Npm, "0.233.0", r"C:\Users\sam\AppData\Roaming\npm\droid.cmd"),
        ("Pi", InstallKind::Folder, Owner::Itself, "0.99.1", r"C:\Users\sam\.pi\agent\bin\pi.cmd"),
        ("Antigravity", InstallKind::File, Owner::Itself, "1.5.23", r"C:\Users\sam\AppData\Local\agy\bin\agy.exe"),
        (
            "Hermes Agent",
            InstallKind::Git,
            Owner::Itself,
            "0.23.6",
            r"C:\Users\sam\AppData\Local\hermes\bin\hermes.exe",
        ),
    ];
    let count = expected.len();
    for (name, install, owner, version, path) in expected {
        let item = row(&report, name);
        assert_eq!(item.kind, Kind::Agent, "{name}");
        assert_eq!(item.install.kind, install, "{name}");
        assert_eq!(item.owner, owner, "{name}");
        assert_eq!(installed(item), version, "{name}");
        assert_eq!(item.paths.found, path, "{name}");
        assert!(item.catalog.is_some(), "{name}");
    }
    assert_eq!(report.items.iter().filter(|item| item.kind == Kind::Agent).count(), count);
}

#[test]
fn every_linux_agent_is_found_with_its_install_owner_and_version() {
    let (_, report) = gather(fixture("linux-wsl"));
    let bin = "/home/sam/.nvm/versions/node/v26.1.0/bin";
    let expected = [
        ("Claude Code", InstallKind::File, Owner::Itself, "2.1.334", "/home/sam/.local/bin/claude".to_string()),
        ("Antigravity", InstallKind::File, Owner::Itself, "1.5.22", "/home/sam/.local/bin/agy".to_string()),
        ("Pi", InstallKind::Npm, Owner::Npm, "1.7.0", format!("{bin}/pi")),
        ("opencode", InstallKind::Npm, Owner::Npm, "2.5.0", format!("{bin}/opencode")),
        ("dsh", InstallKind::Npm, Owner::Npm, "0.2.1-rc.5", format!("{bin}/dsh")),
    ];
    for (name, install, owner, version, path) in expected {
        let item = row_at(&report, &path);
        assert_eq!(item.name, name);
        assert_eq!(item.kind, Kind::Agent, "{name}");
        assert_eq!(item.install.kind, install, "{name}");
        assert_eq!(item.owner, owner, "{name}");
        assert_eq!(installed(item), version, "{name}");
        assert_eq!(item.system.wsl.as_deref(), Some("Ubuntu-24.04"));
    }
    let claude = row(&report, "Claude Code");
    assert_eq!(claude.paths.real, "/home/sam/.local/share/claude/versions/2.1.334");
    let pi = row_at(&report, &format!("{bin}/pi"));
    assert_eq!(pi.install.prefix.as_deref(), Some("/home/sam/.nvm/versions/node/v26.1.0"));
}

#[test]
fn a_version_held_by_a_file_is_read_without_running_the_program() {
    let (sys, report) = gather(fixture("linux-wsl"));
    let ran = sys.ran();
    assert!(!ran.iter().any(|line| line.contains("claude")), "claude's version is in its link: {ran:?}");
    assert!(
        !ran.iter().any(|line| line.contains("/bin/pi") || line.contains("dsh")),
        "npm records hold these: {ran:?}"
    );
    let claude = row(&report, "Claude Code");
    assert!(
        claude
            .evidence
            .iter()
            .any(|fact| fact.fact == "installed version" && fact.source.contains("the link points to"))
    );

    let (sys, report) = gather(fixture("windows"));
    assert!(!sys.ran().iter().any(|line| line.contains("pi.cmd") || line.contains("codex")), "{:?}", sys.ran());
    let pi = row(&report, "Pi");
    assert!(pi.evidence.iter().any(|fact| fact.source == r"read from C:\Users\sam\.pi\agent\install\current-version"));
}

#[test]
fn only_identified_files_are_run() {
    for name in ["windows", "linux-wsl"] {
        let (sys, report) = gather(fixture(name));
        let identified: Vec<&str> =
            report.items.iter().filter(|item| item.catalog.is_some()).map(|item| item.paths.found.as_str()).collect();
        // winget is asked what it can install for a row it updates.
        let winget_show: Vec<String> = report
            .items
            .iter()
            .filter_map(muster::managers::winget::upgrade_target)
            .map(|(program, id)| format!("{program} show --id {id} "))
            .collect();
        for line in sys.ran() {
            let program = identified.iter().find(|path| line.starts_with(**path));
            let asked = winget_show.iter().any(|start| line.starts_with(start.as_str()));
            assert!(program.is_some() || asked, "{line:?} was run, and it is not an identified file");
        }
        assert!(!sys.ran().is_empty());
    }
}

#[test]
fn a_name_only_match_is_likely_and_is_not_run() {
    let (sys, report) = gather(fixture("windows"));
    let kubectl = row_at(&report, r"C:\Users\sam\.local\bin\kubectl.exe");
    assert_eq!(kubectl.kind, Kind::Unknown);
    assert_eq!(kubectl.catalog, None);
    assert_eq!(kubectl.likely, ["kubectl"]);
    assert_eq!(kubectl.status.word, StatusWord::NoVersion);
    assert!(kubectl.status.reason.ends_with("likely kubectl, not confirmed"), "{}", kubectl.status.reason);
    assert!(kubectl.actions.is_empty());
    assert_eq!(kubectl.installed.version, None);
    // The detail says which sign would confirm it.
    assert!(
        kubectl
            .evidence
            .iter()
            .any(|fact| fact.fact == "would confirm kubectl" && fact.value.contains("k8s.io/kubectl"))
    );
    assert!(!sys.ran().iter().any(|line| line.to_lowercase().contains("kubectl")));

    let (sys, report) = gather(fixture("linux-wsl"));
    let helm = row_at(&report, "/home/sam/.local/bin/helm");
    assert_eq!((helm.kind, helm.likely.as_slice()), (Kind::Unknown, ["helm".to_string()].as_slice()));
    // The user's own script is called pi. It is not the agent.
    let script = row_at(&report, "/home/sam/.local/bin/pi");
    assert_eq!(script.kind, Kind::Script);
    assert_eq!(script.owner, Owner::User);
    assert_eq!(script.likely, ["pi"]);
    assert!(script.actions.is_empty());
    assert!(!sys.ran().iter().any(|line| line.starts_with("/home/sam/.local/bin/pi") || line.contains("helm")));
}

#[test]
fn an_unknown_file_is_listed_with_its_size_and_date_and_is_not_run() {
    let (sys, report) = gather(fixture("windows"));
    let unknown = row_at(&report, r"C:\Users\sam\.local\bin\birdtool.exe");
    assert_eq!(unknown.kind, Kind::Unknown);
    assert_eq!(unknown.owner, Owner::Unknown);
    assert_eq!(unknown.file.size, 16_937_472);
    assert_eq!(unknown.file.modified.as_deref(), Some("2026-05-13T00:00:00Z"));
    assert_eq!(unknown.status.word, StatusWord::NoVersion);
    assert!(unknown.status.reason.contains("has not run it"));
    assert!(unknown.actions.is_empty() && unknown.likely.is_empty());
    assert!(!sys.ran().iter().any(|line| line.contains("birdtool")));

    let (sys, report) = gather(fixture("linux-wsl"));
    assert_eq!(row_at(&report, "/home/sam/.local/bin/mytool").kind, Kind::Unknown);
    assert!(!sys.ran().iter().any(|line| line.contains("mytool")));
}

#[test]
fn each_group_has_its_case_on_linux() {
    let (_, report) = gather(fixture("linux-wsl"));
    // 1. Identified by the catalog.
    assert_eq!(row(&report, "GitHub CLI").kind, Kind::Program);
    // 2. Claimed from a manager's records: an npm global package no catalog
    // entry names.
    let prettier = row_at(&report, "/home/sam/.nvm/versions/node/v26.1.0/bin/prettier");
    assert_eq!((prettier.kind, &prettier.owner, prettier.install.kind), (Kind::Program, &Owner::Npm, InstallKind::Npm));
    assert_eq!((installed(prettier), prettier.status.word), ("3.6.2", StatusWord::Current));
    // 3. In a manager's folder.
    let cargo = row_at(&report, "/home/sam/.cargo/bin/cargo");
    assert_eq!(cargo.owner, Owner::Manager { id: "cargo".into(), name: "cargo".into() });
    assert_eq!(cargo.status.reason, "managed by cargo");
    // nvm's Node.js is read from its folder. Without nvm.sh, its commands are
    // only shown.
    let node = row_at(&report, "/home/sam/.nvm/versions/node/v26.1.0/bin/node");
    assert_eq!((node.name.as_str(), node.install.kind), ("Node.js", InstallKind::Nvm));
    assert_eq!(node.owner, Owner::Manager { id: "nvm".into(), name: "nvm".into() });
    assert_eq!((installed(node), node.status.word), ("26.1.0", StatusWord::Current));
    assert!(node.actions.iter().all(|action| action.how == muster::model::How::Hint), "{:?}", node.actions);
    // 4. Outside the home folder, or a link that leads outside it.
    let fd = row_at(&report, "/home/sam/.local/bin/fd");
    assert_eq!(fd.status.reason, "managed elsewhere: it is a link to /usr/bin/fdfind");
    let helper = row_at(&report, "/usr/local/bin/helper");
    assert_eq!(helper.status.reason, "managed elsewhere: it is outside your home folder");
    for item in [cargo, fd, helper] {
        assert_eq!(item.kind, Kind::Program);
        assert!(item.actions.is_empty(), "{} is managed by something else", item.name);
    }
    // 4. The user's own script.
    let script = row_at(&report, "/home/sam/bin/backup.sh");
    assert_eq!((script.kind, &script.owner), (Kind::Script, &Owner::User));
    // 5. A leftover of an identified item.
    let leftover = row_at(&report, "/home/sam/.local/bin/agy.1796228513240919936.old");
    assert_eq!(leftover.kind, Kind::Leftover);
    assert_eq!(leftover.owner, Owner::Manager { id: "agy".into(), name: "Antigravity".into() });
    assert_eq!(leftover.file.size, 281_662_176);
    // 6. Unknown.
    assert_eq!(row_at(&report, "/home/sam/.local/bin/mytool").kind, Kind::Unknown);
}

#[test]
fn each_group_has_its_case_on_windows() {
    let (_, report) = gather(fixture("windows"));
    assert_eq!(row(&report, "Helm").owner, Owner::Nobody);
    // npm's launcher leads into a package that no catalog entry names.
    let prettier = row_at(&report, r"C:\Users\sam\AppData\Roaming\npm\prettier.cmd");
    assert_eq!((&prettier.owner, prettier.install.kind), (&Owner::Npm, InstallKind::Npm));
    assert_eq!(prettier.status.reason, "3.6.2 to 3.7.4");
    // npm's own commands stay with what installed Node.js.
    let npx = row_at(&report, r"C:\Program Files\nodejs\npx.cmd");
    assert_eq!(npx.status.reason, "managed by the Node.js installer");
    let alias = row_at(&report, r"C:\Users\sam\AppData\Local\Microsoft\WindowsApps\winget.exe");
    assert_eq!(alias.status.reason, "managed by Windows app aliases");
    let node = row_at(&report, r"C:\Program Files\nodejs\node.exe");
    assert_eq!(node.status.reason, "managed by the Node.js installer");
    let script = row_at(&report, r"C:\Users\sam\.local\bin\notes.cmd");
    assert_eq!((script.kind, script.name.as_str()), (Kind::Script, "notes"));
    // Leftovers are found though Windows does not count them as programs.
    let old_claude = row_at(&report, r"C:\Users\sam\.local\bin\claude.exe.old.1796263646097.11992");
    assert_eq!(old_claude.kind, Kind::Leftover);
    assert_eq!(old_claude.owner, Owner::Manager { id: "claude".into(), name: "Claude Code".into() });
    assert_eq!(old_claude.file.size, 419_112_096);
    let old_agy = row_at(&report, r"C:\Users\sam\AppData\Local\agy\bin\agy.exe.1796284242656119300.old");
    assert_eq!(old_agy.status.reason, "left behind by an update of Antigravity");
}

#[test]
fn parent_steps_in_link_targets_use_the_resolved_directory() {
    let mut sys = fixture("linux-wsl");
    sys.add_link("/home/sam/tools", "/opt/shared/bin");
    sys.add_folder("/opt/shared/bin");
    sys.add_file("/opt/shared/helm", "shared");
    sys.add_file("/home/sam/helm", "personal");
    sys.add_link("/home/sam/link", "tools/../helm");
    let (resolved, _) = muster::system::resolve(&sys, "/home/sam/link").unwrap();
    assert_eq!(resolved, "/opt/shared/helm");
}

#[test]
fn shared_tools_behind_a_home_folder_link_are_not_personal() {
    let mut sys = fixture("linux-wsl");
    sys.set_env("PATH", "/home/sam/bin");
    sys.add_link("/home/sam/bin", "/opt/shared/bin");
    sys.add_file("/opt/shared/bin/helm", "\u{0}ELF helm.sh/helm/v3\u{0}");
    sys.add_simple_run("/home/sam/bin/helm", &["version", "--short"], "v3.14.0\n");
    let (_, report) = common::gather_with(sys, muster::checks::Options { offline: true });
    let helm = row_at(&report, "/home/sam/bin/helm");
    assert_eq!(helm.paths.real, "/opt/shared/bin/helm");
    assert_ne!(helm.owner, Owner::Nobody);
    assert!(helm.action(Verb::Remove).is_none());
    assert!(helm.action(Verb::Adopt).is_none());
}

#[test]
fn an_identified_program_outside_the_home_folder_gets_a_version_and_no_removal() {
    let (_, report) = gather(fixture("windows"));
    let gh = row(&report, "GitHub CLI");
    assert_eq!(gh.paths.found, r"C:\Program Files\GitHub CLI\gh.exe", "the folder was written with .. on PATH");
    assert_eq!(installed(gh), "2.92.0");
    assert_eq!(gh.owner, Owner::Manager { id: "system".into(), name: "a system-wide install".into() });
    assert!(gh.action(muster::model::Verb::Remove).is_none());
}

#[test]
fn postman_cli_is_identified_from_npm_and_from_its_own_installer() {
    use muster::model::Verb;
    use muster::system::fake::FakeWeb;
    let published = || FakeWeb {
        url: "https://registry.npmjs.org/-/package/postman-cli/dist-tags".to_string(),
        body: r#"{"canary": "1.98.0-canary-1", "latest": "1.97.2"}"#.to_string(),
        ..FakeWeb::default()
    };

    // From npm, under nvm.
    let node = "/home/sam/.nvm/versions/node/v26.1.0";
    let mut sys = fixture("linux-wsl");
    sys.add_file(
        &format!("{node}/lib/node_modules/postman-cli/package.json"),
        r#"{"name": "postman-cli", "version": "1.69.0"}"#,
    );
    sys.add_file_with(
        &format!("{node}/lib/node_modules/postman-cli/bin/postman.js"),
        "#!/usr/bin/env node\n",
        1183,
        true,
    );
    sys.add_link(&format!("{node}/bin/postman"), "../lib/node_modules/postman-cli/bin/postman.js");
    sys.add_web(published());
    let (_, report) = gather(sys);
    let postman = row(&report, "Postman CLI");
    assert_eq!((postman.kind, postman.install.kind), (Kind::Program, InstallKind::Npm));
    assert_eq!((installed(postman), postman.status.word), ("1.69.0", StatusWord::UpdateAvailable));
    assert_eq!(postman.status.reason, "1.69.0 to 1.97.2");
    let update = postman.action(Verb::Update).expect("npm updates it");
    assert_eq!(update.command[1..], ["install", "-g", "postman-cli@latest"]);

    // From Postman's own installer on Windows: one file among the app
    // aliases, which muster otherwise leaves to Windows.
    let exe = r"C:\Users\sam\AppData\Local\Microsoft\WindowsApps\postman.exe";
    let mut sys = fixture("windows");
    sys.add_file_with(exe, "MZ", 204_072_272, false);
    sys.add_simple_run(exe, &["--version"], "1.74.0\n");
    sys.add_web(published());
    let (_, report) = gather(sys);
    let postman = row(&report, "Postman CLI");
    assert_eq!(postman.paths.found, exe);
    assert_eq!((installed(postman), postman.status.word), ("1.74.0", StatusWord::UpdateAvailable));
    let update = postman.action(Verb::Update).expect("its own command updates it");
    assert_eq!(update.command, [exe, "update"]);
}

#[test]
fn files_that_come_with_an_item_are_tied_to_it() {
    let (_, report) = gather(fixture("windows"));
    for name in ["fd", "rg"] {
        let item = row(&report, name);
        assert_eq!(item.status.reason, "comes with Pi");
        assert_eq!(item.owner, Owner::Manager { id: "pi".into(), name: "Pi".into() });
    }
    assert_eq!(row(&report, "hermes-acp").status.reason, "comes with Hermes Agent");

    let (_, report) = gather(fixture("linux-wsl"));
    assert_eq!(row(&report, "uvx").status.reason, "comes with uv");
}

#[test]
fn atuin_updates_itself_only_in_its_own_folder() {
    let latest = FakeWeb {
        url: "https://github.com/atuinsh/atuin/releases/latest".to_string(),
        location: Some("https://github.com/atuinsh/atuin/releases/tag/v18.11.0".to_string()),
        ..FakeWeb::default()
    };
    // From Atuin's install script: ~/.atuin/bin, and `atuin update`.
    let own = "/home/sam/.atuin/bin/atuin";
    let mut sys = fixture("linux-wsl");
    let path = format!("/home/sam/.atuin/bin:{}", sys.env("PATH").unwrap_or_default());
    sys.set_env("PATH", &path);
    sys.add_file(own, "\u{0}ELF https://github.com/atuinsh/atuin\u{0}");
    sys.add_simple_run(own, &["--version"], "atuin 18.10.0\n");
    sys.add_web(latest.clone());
    let (_, report) = gather(sys);
    let atuin = row(&report, "Atuin");
    assert_eq!((atuin.kind, &atuin.owner), (Kind::Program, &Owner::Itself));
    assert_eq!((installed(atuin), atuin.status.reason.as_str()), ("18.10.0", "18.10.0 to 18.11.0"));
    let update = atuin.action(Verb::Update).expect("its own command updates it");
    assert_eq!(update.command, [own, "update"]);
    assert!(atuin.action(Verb::Adopt).is_none(), "{:?}", atuin.actions);

    // A copy put anywhere else by hand has no updater: mise can take it.
    let copy = "/home/sam/.local/bin/atuin";
    let mut sys = fixture("linux-wsl");
    sys.add_file(copy, "\u{0}ELF https://github.com/atuinsh/atuin\u{0}");
    sys.add_simple_run(copy, &["--version"], "atuin 18.10.0\n");
    sys.add_web(latest);
    let (_, report) = gather(sys);
    let atuin = row(&report, "Atuin");
    assert_eq!((&atuin.owner, installed(atuin)), (&Owner::Nobody, "18.10.0"));
    assert!(atuin.action(Verb::Update).is_none_or(|action| action.how == How::Hint), "{:?}", atuin.actions);
    let adopt = atuin.action(Verb::Adopt).expect("an adoption");
    assert!(adopt.text.as_deref().is_some_and(|text| text.contains("mise")), "{adopt:?}");
}

#[test]
fn pandoc_s_server_and_lua_commands_come_with_it() {
    let mut sys = fixture("linux-wsl");
    sys.add_file("/home/sam/.local/bin/pandoc", "\u{0}ELF https://pandoc.org\u{0}");
    sys.add_simple_run("/home/sam/.local/bin/pandoc", &["--version"], "pandoc 3.8.3\nFeatures: +server +lua\n");
    sys.add_web(FakeWeb {
        url: "https://github.com/jgm/pandoc/releases/latest".to_string(),
        location: Some("https://github.com/jgm/pandoc/releases/tag/3.8.3".to_string()),
        ..FakeWeb::default()
    });
    // Copied beside it, the two are rows of their own, tied to pandoc.
    for name in ["pandoc-server", "pandoc-lua"] {
        sys.add_file(&format!("/home/sam/.local/bin/{name}"), "\u{0}ELF https://pandoc.org\u{0}");
    }
    let (sys, report) = gather(sys);
    assert_eq!(installed(row(&report, "pandoc")), "3.8.3");
    for name in ["pandoc-server", "pandoc-lua"] {
        let item = row(&report, name);
        assert_eq!(item.status.reason, "comes with pandoc", "{name}");
        assert!(item.actions.is_empty(), "{name}: {:?}", item.actions);
    }
    assert!(!sys.ran().iter().any(|line| line.contains("pandoc-")), "{:?}", sys.ran());

    // As links to pandoc, as its release archive has them, they are one row.
    let mut sys = fixture("linux-wsl");
    sys.add_file("/home/sam/.local/bin/pandoc", "\u{0}ELF https://pandoc.org\u{0}");
    sys.add_simple_run("/home/sam/.local/bin/pandoc", &["--version"], "pandoc 3.8.3\n");
    sys.add_web(FakeWeb {
        url: "https://github.com/jgm/pandoc/releases/latest".to_string(),
        location: Some("https://github.com/jgm/pandoc/releases/tag/3.8.3".to_string()),
        ..FakeWeb::default()
    });
    for name in ["pandoc-server", "pandoc-lua"] {
        sys.add_link(&format!("/home/sam/.local/bin/{name}"), "pandoc");
    }
    let (_, report) = gather(sys);
    let mut also = row(&report, "pandoc").paths.also.clone();
    also.sort();
    assert_eq!(also, ["/home/sam/.local/bin/pandoc-lua", "/home/sam/.local/bin/pandoc-server"]);
}

#[test]
fn the_launchers_of_one_command_are_one_row() {
    let (_, report) = gather(fixture("windows"));
    let codex = row(&report, "Codex CLI");
    assert_eq!(
        codex.paths.also,
        [r"C:\Users\sam\AppData\Roaming\npm\codex.ps1", r"C:\Users\sam\AppData\Roaming\npm\codex"]
    );
    assert_eq!(codex.install.prefix.as_deref(), Some(r"C:\Users\sam\AppData\Roaming\npm"));
    assert_eq!(report.items.iter().filter(|item| item.paths.found.to_lowercase().contains("codex")).count(), 1);
    // npm itself is one row, not three.
    assert_eq!(report.items.iter().filter(|item| item.name == "npm").count(), 1);
}

#[test]
fn another_name_for_the_same_file_is_not_a_second_row() {
    let (_, report) = gather(fixture("linux-wsl"));
    let gh = row(&report, "GitHub CLI");
    assert_eq!(gh.paths.found, "/home/sam/.local/bin/gh");
    assert_eq!(gh.paths.also, ["/home/sam/.local/bin/ghx"]);
    assert!(!report.items.iter().any(|item| item.paths.found.ends_with("/ghx")));
}

#[test]
fn two_programs_with_one_name_are_told_apart_by_the_sign() {
    let (_, report) = gather(fixture("linux-wsl"));
    let fly = row_at(&report, "/home/sam/.local/bin/fly");
    assert_eq!(fly.catalog.as_deref(), Some("concourse-fly"));
    assert_eq!(installed(fly), "7.11.2");
}

#[test]
fn fly_gets_its_update_command_from_the_one_target_its_settings_name() {
    use muster::model::{How, Verb};
    let fly = "/home/sam/.local/bin/fly";
    let target = |name: &str| format!("  {name}:\n    api: https://ci.example.com\n    token:\n      type: bearer\n");
    let update_of = |mut sys: muster::system::fake::FakeSystem| {
        // The one Concourse server of the targets names fly's latest version.
        sys.add_web(muster::system::fake::FakeWeb {
            url: "https://ci.example.com/api/v1/info".to_string(),
            body: r#"{"version":"7.11.2"}"#.to_string(),
            ..Default::default()
        });
        let (_, report) = gather(sys);
        let item = row_at(&report, fly).clone();
        let update = item.action(Verb::Update).cloned().expect("an update is offered");
        (item, update)
    };

    // No settings file: the command is shown with the place to fill in.
    let (_, update) = update_of(fixture("linux-wsl"));
    let text = update.text.unwrap_or_default();
    assert_eq!(update.how, How::Hint);
    assert!(text.contains("~/.flyrc names no target yet"), "{text}");
    assert!(text.ends_with("fly -t TARGET sync"), "{text}");

    // One target: the command is whole, and muster can run it.
    let mut sys = fixture("linux-wsl");
    sys.add_file("/home/sam/.flyrc", &format!("targets:\n{}", target("ci")));
    let (item, update) = update_of(sys);
    assert_eq!(item.owner, Owner::Itself);
    assert_eq!((update.how, update.command), (How::Run, [fly, "-t", "ci", "sync"].map(String::from).to_vec()));
    assert!(update.text.unwrap_or_default().contains("the Concourse server behind the target"));
    let read = item.evidence.iter().find(|evidence| evidence.fact == "update target").expect("the target is shown");
    assert_eq!((read.value.as_str(), read.source.as_str()), ("ci", "read from ~/.flyrc"));

    // Several targets, one with a name that YAML puts in quotes, and one
    // that fly would read as an option: muster does not choose.
    let mut sys = fixture("linux-wsl");
    sys.add_file("/home/sam/.flyrc", &format!("targets:\n{}{}{}", target("ci"), target("\"2\""), target("--force")));
    let (_, update) = update_of(sys);
    let text = update.text.unwrap_or_default();
    assert_eq!((update.how, update.command.len()), (How::Hint, 0));
    assert!(text.contains("~/.flyrc names 2 targets (ci, 2), and muster does not choose between them"), "{text}");
    assert!(text.ends_with("fly -t TARGET sync"), "{text}");
}

#[test]
fn a_shadowed_name_is_marked() {
    let (_, report) = gather(fixture("linux-wsl"));
    let pi = row_at(&report, "/home/sam/.nvm/versions/node/v26.1.0/bin/pi");
    assert_eq!(pi.paths.shadowed_by.as_deref(), Some("/home/sam/.local/bin/pi"));
    assert_eq!(row_at(&report, "/home/sam/.local/bin/pi").paths.shadowed_by, None);
    assert_eq!(row(&report, "Claude Code").paths.shadowed_by, None);
}

#[test]
fn missing_and_repeated_path_folders_become_notes() {
    let (_, report) = gather(fixture("windows"));
    assert_eq!(
        note(&report, "path-missing"),
        r"1 folder on PATH does not exist: C:\Users\sam\AppData\Local\Programs\gone\bin"
    );
    assert_eq!(
        note(&report, "path-duplicate"),
        r"1 folder is on PATH more than once: C:\Users\sam\AppData\Local\Microsoft\WindowsApps"
    );

    let (_, report) = gather(fixture("linux-wsl"));
    assert_eq!(note(&report, "path-missing"), "1 folder on PATH does not exist: /home/sam/gone/bin");
    assert_eq!(note(&report, "path-duplicate"), "1 folder is on PATH more than once: /home/sam/.local/bin");
}

#[test]
fn wsl_lists_verified_system_yazi_once_and_leaves_it_under_system_management() {
    let mut sys = fixture("linux-wsl");
    sys.set_env("PATH", "/usr/bin:/bin");
    sys.add_link("/bin", "usr/bin");
    sys.add_file("/usr/bin/yazi", "\u{0}ELF yazi-fm/src/main.rs\u{0}");
    sys.add_file("/usr/bin/ya", "\u{0}ELF yazi-cli/src/main.rs\u{0}");
    // Never enable a self-updater intended for a standalone binary here.
    sys.add_file("/usr/bin/uv", "\u{0}ELF astral-sh/uv\u{0}");
    sys.add_simple_run(
        "/usr/bin/yazi",
        &["--version"],
        "Yazi\n    Version: 26.9.1 (8dd895c 2026-09-01)\n    Rustc  : 1.98.0\n",
    );
    let (sys, report) = common::gather_with(sys, muster::checks::Options { offline: true });
    let yazi = row(&report, "Yazi");
    assert_eq!(yazi.kind, Kind::Program);
    assert!(!muster::output::table::is_managed(yazi));
    assert_eq!(yazi.paths.found, "/usr/bin/yazi");
    assert_eq!(installed(yazi), "26.9.1");
    assert!(matches!(&yazi.owner, Owner::Manager { id, .. } if id == "system"));
    assert!(yazi.actions.iter().all(|a| a.how == How::Hint));
    assert_eq!(sys.ran(), ["/usr/bin/yazi --version"]);
    assert_eq!(report.items.len(), 1);
}

#[test]
fn a_system_command_named_yazi_is_not_enough_to_list_or_run_it() {
    let mut sys = fixture("linux-wsl");
    sys.set_env("PATH", "/usr/bin:/home/sam/bin");
    sys.add_file("/usr/bin/yazi", "\u{0}ELF unrelated program");
    sys.add_file("/home/sam/bin/yazi", "\u{0}ELF yazi-fm/src/main.rs");
    sys.add_simple_run("/home/sam/bin/yazi", &["--version"], "Yazi 25.5.31 (build)\n");
    sys.add_web(FakeWeb {
        url: "https://github.com/sxyazi/yazi/releases/latest".into(),
        location: Some("https://github.com/sxyazi/yazi/releases/tag/v26.9.1".into()),
        ..Default::default()
    });
    let (sys, report) = gather(sys);
    let copy = row(&report, "Yazi");
    assert_eq!(installed(copy), "25.5.31");
    assert_eq!(copy.latest.version.as_deref(), Some("26.9.1"));
    assert_eq!(copy.status.word, StatusWord::UpdateAvailable);
    assert_eq!(copy.paths.shadowed_by.as_deref(), Some("/usr/bin/yazi"));
    assert!(!report.items.iter().any(|i| i.paths.found == "/usr/bin/yazi"));
    assert!(!sys.ran().iter().any(|line| line.starts_with("/usr/bin/yazi")));
}

#[test]
fn system_folders_count_unrecognized_commands_without_listing_them() {
    let (_, report) = gather(fixture("windows"));
    assert_eq!(note(&report, "system-folders"), "2 system folders with 4 programs are counted and not listed.");
    assert!(!report.items.iter().any(|item| item.paths.found.starts_with(r"C:\Windows")));

    let (_, report) = gather(fixture("linux-wsl"));
    assert_eq!(
        note(&report, "system-folders"),
        "2 system folders contain 3 commands. Only verified catalog programs are listed."
    );
    assert!(
        !report
            .items
            .iter()
            .any(|item| item.paths.found.starts_with("/usr/bin") || item.paths.found.starts_with("/bin"))
    );
}

#[test]
fn a_command_that_resolves_to_a_windows_file_is_broken() {
    let (sys, report) = gather(fixture("linux-wsl"));
    for (name, path) in [
        ("Codex CLI", "/mnt/c/Users/sam/AppData/Roaming/npm/codex"),
        ("Droid", "/mnt/c/Users/sam/AppData/Roaming/npm/droid"),
    ] {
        let item = row(&report, name);
        assert_eq!(item.kind, Kind::Agent);
        assert_eq!(item.paths.found, path);
        assert_eq!(item.status.word, StatusWord::Broken);
        assert_eq!(item.status.reason, "resolves to the Windows copy; does not start here");
        assert!(item.actions.is_empty(), "a broken row offers no update");
    }
    // pi has a Linux file first on PATH, so its Windows copy is not a row.
    assert!(!report.items.iter().any(|item| item.paths.found.starts_with("/mnt/c/Users/sam/.pi")));
    assert_eq!(
        note(&report, "windows-folders"),
        "4 Windows folders are on PATH here. Their files are not Linux programs and are not listed."
    );
    assert!(!sys.ran().iter().any(|line| line.contains("/mnt/c")));
}

#[test]
fn a_link_with_a_missing_target_is_broken() {
    let (_, report) = gather(fixture("linux-wsl"));
    let stale = row(&report, "stale");
    assert_eq!(stale.status.word, StatusWord::Broken);
    assert_eq!(stale.status.reason, "the link's target is missing: /home/sam/old/tool");
}

#[test]
fn files_that_are_not_programs_are_not_listed() {
    let (_, report) = gather(fixture("linux-wsl"));
    assert!(!report.items.iter().any(|item| item.paths.found.ends_with("notes.txt")));
    let (_, report) = gather(fixture("windows"));
    assert!(!report.items.iter().any(|item| item.paths.found.ends_with("readme.txt")));
    assert!(!report.items.iter().any(|item| item.paths.found.ends_with("pi-launcher.js")));
}

#[test]
fn a_file_belongs_to_one_row_and_ids_are_unique() {
    for name in ["windows", "linux-wsl"] {
        let (_, report) = gather(fixture(name));
        let mut paths: Vec<&String> =
            report.items.iter().flat_map(|item| std::iter::once(&item.paths.found).chain(&item.paths.also)).collect();
        let count = paths.len();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), count, "a file is in two rows");
        let mut ids: Vec<&String> = report.items.iter().map(|item| &item.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), report.items.len());
    }
}
