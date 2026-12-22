//! The catalog: the built-in files pass, a user's entry replaces a built-in
//! one, and each check rejects its bad example.

mod common;

use muster::catalog::{Catalog, EntryKind, Source};
use muster::cli::catalog_report;
use muster::platform::{Dirs, SystemKind};
use muster::system::fake::FakeSystem;

const GOOD: &str = r#"
format = 1

[[program]]
id = "ripgrep"
name = "ripgrep"
commands = ["rg"]
homepage = "https://github.com/BurntSushi/ripgrep/releases"

  [[program.install]]
  kind = "file"
  contains = "ripgrep/"
  version_args = ["--version"]
  version_pattern = '^ripgrep (\S+)'

  [program.latest]
  source = "github"
  repo = "BurntSushi/ripgrep"
"#;

/// The reason a catalog text is skipped.
fn problem_of(text: &str) -> String {
    let mut catalog = Catalog::default();
    catalog.add_file("test.toml", text, false);
    catalog.files[0].problem.clone().unwrap_or_else(|| panic!("the file passed its checks:\n{text}"))
}

#[test]
fn the_built_in_catalog_passes_its_checks() {
    let catalog = Catalog::built_in();
    assert_eq!(catalog.problems(), Vec::<(&str, &str)>::new());
    let agents: Vec<&str> =
        catalog.entries.iter().filter(|entry| entry.kind == EntryKind::Agent).map(|entry| entry.id.as_str()).collect();
    assert_eq!(agents, ["claude", "codex", "pi", "droid", "agy", "hermes", "opencode", "dsh", "freehand"]);
    assert!(catalog.entry("winget").is_some());
    assert_eq!(catalog.entry("freehand").map(|entry| entry.kind), Some(EntryKind::Agent));
    assert!(catalog.entries.iter().filter(|entry| entry.kind == EntryKind::Program).count() >= 9);
    for manager in [
        "npm",
        "nvm",
        "winget",
        "windows-apps",
        "proto",
        "scoop",
        "chocolatey",
        "mise",
        "cargo",
        "go",
        "pipx",
        "bun",
        "snap",
    ] {
        assert!(catalog.managers.iter().any(|known| known.id == manager), "the manager {manager} is missing");
    }
    assert!(!catalog.system_folders.windows.is_empty() && !catalog.system_folders.linux.is_empty());
}

#[test]
fn two_entries_may_share_a_command_name() {
    let catalog = Catalog::built_in();
    let named: Vec<&str> =
        catalog.entries_named(SystemKind::Linux, "fly").iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(named, ["flyctl", "concourse-fly"]);
    // Windows ignores letter case in names.
    assert_eq!(catalog.entries_named(SystemKind::Windows, "CODEX").len(), 1);
    assert_eq!(catalog.entries_named(SystemKind::Linux, "CODEX").len(), 0);
}

#[test]
fn a_good_file_is_read() {
    let mut catalog = Catalog::default();
    catalog.add_file("own.toml", GOOD, false);
    assert_eq!(catalog.files[0].problem, None);
    let entry = catalog.entry("ripgrep").expect("the entry is there");
    assert_eq!(entry.kind, EntryKind::Program);
    assert_eq!(entry.latest.source, Source::Github);
}

#[test]
fn a_users_entry_replaces_the_built_in_one() {
    let mut catalog = Catalog::built_in();
    let before = catalog.entries.len();
    let own = r#"
format = 1

[[agent]]
id = "codex"
name = "Codex (company build)"
commands = ["codex"]

  [[agent.install]]
  kind = "npm"
  package = "@example/codex"

  [agent.latest]
  source = "npm"
  package = "@example/codex"
  registry = "https://npm.example.com"
"#;
    catalog.add_file("own.toml", own, false);
    assert_eq!(catalog.problems(), Vec::<(&str, &str)>::new());
    assert_eq!(catalog.entries.len(), before, "the entry was replaced, not added");
    let entry = catalog.entry("codex").expect("codex is still there");
    assert_eq!(entry.name, "Codex (company build)");
    assert_eq!(entry.installs[0].package.as_deref(), Some("@example/codex"));
    assert_eq!(catalog.files.last().map(|file| file.replaced.clone()), Some(vec!["codex".to_string()]));
}

#[test]
fn a_shell_line_is_rejected() {
    let text = GOOD.replace(r#"version_args = ["--version"]"#, r#"version_args = "rg --version | head -1""#);
    let problem = problem_of(&text);
    assert!(problem.contains("must be a list of arguments") && problem.contains("not a shell line"), "{problem}");

    let text = GOOD.replace(r#"version_args = ["--version"]"#, "update = \"curl https://example.com/install.sh | sh\"");
    assert!(problem_of(&text).contains("not a shell line"));
}

#[test]
fn the_time_to_print_a_version_has_bounds() {
    let slow =
        GOOD.replace(r#"version_args = ["--version"]"#, "version_args = [\"--version\"]\n  version_seconds = 15");
    let mut catalog = Catalog::default();
    catalog.add_file("own.toml", &slow, false);
    assert_eq!(catalog.problems(), Vec::<(&str, &str)>::new());
    assert_eq!(catalog.entry("ripgrep").expect("the entry").installs[0].version_seconds, Some(15));

    for bad in ["0", "600"] {
        let problem = problem_of(&slow.replace("version_seconds = 15", &format!("version_seconds = {bad}")));
        assert!(problem.contains("`version_seconds` must be from 1 to 30"), "{problem}");
    }
}

#[test]
fn a_command_must_be_a_plain_name() {
    let problem = problem_of(&GOOD.replace(r#"commands = ["rg"]"#, r#"commands = ["/usr/bin/rg --files"]"#));
    assert!(problem.contains("must be a plain name"), "{problem}");
}

#[test]
fn an_http_address_is_rejected() {
    let text = GOOD.replace(
        "source = \"github\"\n  repo = \"BurntSushi/ripgrep\"",
        "source = \"text\"\n  url = \"http://example.com/latest\"",
    );
    let problem = problem_of(&text);
    assert!(problem.contains("must be an https address"), "{problem}");

    let problem = problem_of(&GOOD.replace("https://github.com/BurntSushi/ripgrep/releases", "http://example.com"));
    assert!(problem.contains("homepage") && problem.contains("https"), "{problem}");
}

#[test]
fn a_winget_id_must_be_a_plain_id() {
    let with = |id: &str| GOOD.replace("homepage = ", &format!("winget = {id:?}\nhomepage = "));
    let mut catalog = Catalog::default();
    catalog.add_file("test.toml", &with("BurntSushi.ripgrep.MSVC"), false);
    assert!(catalog.files[0].problem.is_none(), "{:?}", catalog.files[0].problem);
    assert_eq!(catalog.entry("ripgrep").and_then(|entry| entry.winget.as_deref()), Some("BurntSushi.ripgrep.MSVC"));

    let problem = problem_of(&with("GitHub.cli --override /quiet"));
    assert!(problem.contains("winget id"), "{problem}");
}

#[test]
fn an_install_without_a_sign_is_rejected() {
    let problem = problem_of(&GOOD.replace("  contains = \"ripgrep/\"\n", ""));
    assert!(problem.contains("needs a sign that identifies the program"), "{problem}");

    // A text of a few letters would match by chance.
    let problem = problem_of(&GOOD.replace("contains = \"ripgrep/\"", "contains = \"rg\""));
    assert!(problem.contains("at least 6 characters"), "{problem}");
}

#[test]
fn a_wrong_format_number_is_rejected() {
    let newer = problem_of(&GOOD.replace("format = 1", "format = 2"));
    assert!(newer.contains("format 2") && newer.contains("A newer muster is needed"), "{newer}");
    let missing = problem_of(&GOOD.replace("format = 1", ""));
    assert!(missing.contains("no `format` number"), "{missing}");
    let wrong = problem_of(&GOOD.replace("format = 1", "format = \"one\""));
    assert!(wrong.contains("reads format 1"), "{wrong}");
}

#[test]
fn other_mistakes_are_named() {
    let unknown = problem_of("format = 1\nunknown_section = true\n");
    assert!(unknown.contains("unknown_section"), "{unknown}");

    let twice = format!("{GOOD}\n{}", GOOD.replace("format = 1", ""));
    assert!(problem_of(&twice).contains("the id ripgrep is used twice"));

    let no_group = problem_of(&GOOD.replace(r"'^ripgrep (\S+)'", r"'^ripgrep \S+'"));
    assert!(no_group.contains("needs a group"), "{no_group}");

    let bad_repo = problem_of(&GOOD.replace("BurntSushi/ripgrep\"\n", "https://github.com/BurntSushi/ripgrep\"\n"));
    assert!(bad_repo.contains("owner/name"), "{bad_repo}");

    let unknown_field = problem_of(&GOOD.replace("commands = [\"rg\"]", "commands = [\"rg\"]\nshell = \"bash\""));
    assert!(unknown_field.contains("shell"), "{unknown_field}");

    assert!(problem_of("format = 1\n[[agent]\n").contains("not valid TOML"));
}

#[test]
fn a_value_for_the_update_command_must_fit_the_command() {
    let with = |lines: &str| {
        GOOD.replace("  version_args = [\"--version\"]", &format!("  version_args = [\"--version\"]\n{lines}"))
    };
    let value = |name: &str, pattern: &str| {
        format!("  update_value = {{ name = \"{name}\", file = \"~/.rgrc\", pattern = '{pattern}' }}")
    };

    let good = with(&format!(
        "  update = [\"--to\", \"{{profile}}\"]\n{}\n  update_note = \"It follows the profile.\"",
        value("profile", r"^(\S+):$")
    ));
    let mut catalog = Catalog::default();
    catalog.add_file("test.toml", &good, false);
    assert_eq!(catalog.problems(), Vec::<(&str, &str)>::new());

    let unused = problem_of(&with(&format!("  update = [\"self-update\"]\n{}", value("profile", r"^(\S+):$"))));
    assert!(unused.contains("no argument of `update` has {profile}"), "{unused}");

    let no_update = problem_of(&with(&value("profile", r"^(\S+):$")));
    assert!(no_update.contains("no argument of `update` has {profile}"), "{no_update}");

    let name = problem_of(&with(&format!("  update = [\"{{My Profile}}\"]\n{}", value("My Profile", r"^(\S+):$"))));
    assert!(name.contains("must be one lower-case word"), "{name}");

    let no_group = problem_of(&with(&format!("  update = [\"{{profile}}\"]\n{}", value("profile", r"^\S+:$"))));
    assert!(no_group.contains("needs a group in brackets around the value"), "{no_group}");

    let note = problem_of(&with("  update_note = \" \""));
    assert!(note.contains("`update_note` must be one line of text"), "{note}");
}

#[test]
fn a_bad_file_is_skipped_and_the_others_are_still_read() {
    let mut sys = FakeSystem::new(SystemKind::Linux);
    sys.set_env("HOME", "/home/sam");
    sys.add_file("/home/sam/.config/muster/catalog/a-good.toml", GOOD);
    sys.add_file("/home/sam/.config/muster/catalog/b-bad.toml", &GOOD.replace("format = 1", "format = 7"));
    sys.add_file("/home/sam/.config/muster/catalog/notes.txt", "not a catalog file");
    let dirs = Dirs::read(&sys);
    let catalog = Catalog::load(&sys, &dirs);

    assert!(catalog.entry("ripgrep").is_some());
    assert!(catalog.entry("claude").is_some(), "the built-in entries are still there");
    let problems = catalog.problems();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].0, "/home/sam/.config/muster/catalog/b-bad.toml");
    assert!(problems[0].1.contains("format 7"));

    let (text, passed) = catalog_report(&catalog, &dirs);
    assert!(!passed);
    assert!(text.contains("agents.toml: 9 agents"), "{text}");
    assert!(text.contains("*.toml in /home/sam/.config/muster/catalog"), "{text}");
    assert!(text.contains("a-good.toml: 1 programs"), "{text}");
    assert!(text.contains("SKIPPED: it has format 7"), "{text}");
    assert!(text.contains("1 catalog file was skipped"), "{text}");
}

#[test]
fn the_settings_folder_follows_the_system() {
    let mut windows = FakeSystem::new(SystemKind::Windows);
    windows.set_env("APPDATA", r"C:\Users\sam\AppData\Roaming").set_env("LOCALAPPDATA", r"C:\Users\sam\AppData\Local");
    let dirs = Dirs::read(&windows);
    assert_eq!(dirs.user_catalog().as_deref(), Some(r"C:\Users\sam\AppData\Roaming\muster\catalog"));
    assert_eq!(dirs.restore_folder().as_deref(), Some(r"C:\Users\sam\AppData\Local\muster\restore"));

    let mut linux = FakeSystem::new(SystemKind::Linux);
    linux.set_env("HOME", "/home/sam").set_env("XDG_DATA_HOME", "/data");
    let dirs = Dirs::read(&linux);
    assert_eq!(dirs.user_catalog().as_deref(), Some("/home/sam/.config/muster/catalog"));
    assert_eq!(dirs.log_file().as_deref(), Some("/data/muster/log.jsonl"));
}

#[test]
fn a_concourse_flyrc_is_a_path_from_the_home_folder_or_an_absolute_one() {
    let with = |value: &str| {
        GOOD.replace(
            r#"repo = "BurntSushi/ripgrep""#,
            &format!("repo = \"BurntSushi/ripgrep\"\n  concourse_flyrc = {value:?}"),
        )
    };
    for bad in ["flyrc", "", "  ", "~/.fly\nrc", "../.flyrc"] {
        let problem = problem_of(&with(bad));
        assert!(problem.contains("concourse_flyrc"), "{bad:?}: {problem}");
    }
    for good in ["~/.flyrc", "/etc/concourse/flyrc", r"C:\Users\sam\.flyrc"] {
        let mut catalog = Catalog::default();
        catalog.add_file("test.toml", &with(good), false);
        assert_eq!(catalog.files[0].problem, None, "{good:?}");
    }
    let catalog = Catalog::built_in();
    let fly = catalog.entry("concourse-fly").expect("fly is in the catalog");
    assert_eq!(fly.latest.source, Source::Github);
    assert_eq!(fly.latest.concourse_flyrc.as_deref(), Some("~/.flyrc"));
}
