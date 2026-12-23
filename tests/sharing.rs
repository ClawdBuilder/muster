//! Isolated, invented machines. These tests never touch the user's skill roots.
mod common;

use clap::Parser;
use muster::actions::sharing::{apply, history, prefer, preference, share, undo};
use muster::cli::{self, Cli};
use muster::platform::Dirs;
use muster::platform::SystemKind::{self, Linux, Windows};
use muster::skills::coverage::inspect;
use muster::system::{System, fake::FakeSystem};
use std::sync::Arc;

const HOME: &str = "/home/sam";
const SOURCE: &str = "/home/sam/.claude/skills/inspect";
const TARGET: &str = "/home/sam/.pi/agent/skills/inspect";
const DOC: &str = "---\nname: inspect\ndescription: Check the garden.\n---\nCheck the leaves.\n";

fn machine(kind: SystemKind) -> FakeSystem {
    let mut sys = FakeSystem::new(kind);
    let home = match kind {
        Windows => {
            sys.set_env("USERPROFILE", r"C:\Users\sam");
            sys.set_env("LOCALAPPDATA", r"C:\Users\sam\AppData\Local");
            sys.set_env("APPDATA", r"C:\Users\sam\AppData\Roaming");
            r"C:\Users\sam"
        }
        Linux => {
            sys.set_env("HOME", HOME);
            HOME
        }
    };
    sys.add_file(&kind.join(home, ".claude/skills/inspect/SKILL.md"), DOC);
    sys.add_binary(&kind.join(home, ".claude/skills/inspect/bin/tool"), b"\0garden");
    sys.add_folder(&kind.join(home, ".pi/agent/skills"));
    sys
}

#[test]
fn compare_local_bytes_aliases_eol_and_line_edits_separately() {
    let mut sys = machine(Linux);
    sys.add_link("/home/sam/.cursor/skills/inspect", SOURCE);
    sys.add_file(&format!("{TARGET}/SKILL.md"), &DOC.replace('\n', "\r\n"));
    sys.add_binary(&format!("{TARGET}/bin/tool"), b"\0garden");
    let first = inspect(&sys, SOURCE, false).unwrap();
    assert_eq!(first.copies.len(), 2);
    assert!(first.text().contains("line endings"), "{}", first.text());
    sys.add_file(&format!("{TARGET}/SKILL.md"), &DOC.replace("leaves", "flowers"));
    sys.add_binary(&format!("{TARGET}/bin/tool"), b"\0changed");
    let text = inspect(&sys, SOURCE, false).unwrap().text();
    for part in ["SKILL.md", "5", "leaves", "flowers", "bin/tool", "cursor"] {
        assert!(text.contains(part), "{part} missing in {text}");
    }
    sys.assert_clean();
}

#[test]
fn share_missing_only_verify_and_move_aside_on_both_platforms() {
    for kind in [Linux, Windows] {
        let sys = machine(kind);
        let plan = share(&sys, "inspect", "pi").unwrap();
        assert!(sys.info(&plan.destination).is_err());
        assert!(plan.preview().contains(&plan.destination));
        let doc = kind.join(&plan.destination, "SKILL.md");
        apply(&sys, &plan).unwrap();
        assert_eq!(sys.text_of(&doc).as_deref(), Some(DOC));
        assert_eq!(sys.read(&kind.join(&plan.destination, "bin/tool"), 10).unwrap(), b"\0garden");
        assert!(share(&sys, &plan.source, "pi").unwrap().unchanged());
        assert!(share(&sys, "inspect", "pi").unwrap().unchanged());
        let reverse = undo(&sys, &plan.id).unwrap();
        apply(&sys, &reverse).unwrap();
        assert!(sys.info(&plan.destination).is_err());
        assert_eq!(sys.text_of(&kind.join(&plan.source, "SKILL.md")).as_deref(), Some(DOC));
        assert!(undo(&sys, &plan.id).is_err());
        sys.assert_clean();
    }
}

#[test]
fn refuse_source_edits_destination_races_and_later_edits() {
    let mut sys = machine(Linux);
    let p = share(&sys, SOURCE, "pi").unwrap();
    sys.add_file(&format!("{SOURCE}/extra.txt"), "unexpected");
    assert!(apply(&sys, &p).is_err());
    assert!(sys.info(TARGET).is_err());
    let p = share(&sys, SOURCE, "pi").unwrap();
    sys.add_folder(TARGET);
    assert!(apply(&sys, &p).is_err());
    sys.delete(TARGET);
    let p = share(&sys, SOURCE, "pi").unwrap();
    apply(&sys, &p).unwrap();
    let revert = undo(&sys, &p.id).unwrap();
    let edit = format!("{TARGET}/SKILL.md");
    sys.add_file(&edit, "my later edits");
    assert!(apply(&sys, &revert).is_err());
    assert!(undo(&sys, &p.id).is_err());
    assert_eq!(sys.text_of(&edit).as_deref(), Some("my later edits"));
}

#[test]
fn never_follow_changed_parents_or_treat_broken_links_as_absence() {
    let mut sys = machine(Linux);
    let plan = share(&sys, SOURCE, "pi").unwrap();
    sys.add_folder("/home/sam/elsewhere");
    sys.add_link("/home/sam/.pi/agent/skills", "/home/sam/elsewhere");
    assert!(apply(&sys, &plan).is_err());
    assert!(sys.list("/home/sam/elsewhere").unwrap().is_empty());
    let mut sys = machine(Linux);
    sys.add_link(TARGET, "/missing");
    assert!(share(&sys, SOURCE, "pi").is_err());
    sys.delete(TARGET);
    sys.add_link(&format!("{SOURCE}/payload"), "/other");
    assert!(share(&sys, SOURCE, "pi").is_err());
}

#[test]
fn defaults_follow_the_environment_and_never_promote_a_surviving_copy() {
    let mut sys = machine(Linux);
    sys.set_env("WSL_DISTRO_NAME", "Ubuntu");
    let defaults = ["pi".into(), "cursor".into()];
    let p = prefer(&sys, SOURCE, &defaults).unwrap();
    apply(&sys, &p).unwrap();
    assert!(sys.info(TARGET).is_err());
    assert!(prefer(&sys, SOURCE, &defaults).unwrap().unchanged());
    let plan = share(&sys, "inspect", "pi").unwrap();
    apply(&sys, &plan).unwrap();
    let report = inspect(&sys, "inspect", false).unwrap();
    assert_eq!(report.locations.iter().filter(|r| r.preferred).count(), 2);
    sys.set_env("WSL_DISTRO_NAME", "Debian");
    assert!(preference(&sys, "inspect").unwrap().is_none());
    assert!(share(&sys, "inspect", "cursor").is_err());
    assert!(undo(&sys, &plan.id).is_err());
    sys.set_env("WSL_DISTRO_NAME", "Ubuntu");
    assert_eq!(share(&sys, "inspect", "cursor").unwrap().source, SOURCE);
    sys.delete(SOURCE);
    let report = inspect(&sys, "inspect", false).unwrap();
    assert!(report.text().contains("Preferred source missing"));
    assert!(share(&sys, "inspect", "cursor").is_err());
    assert_eq!(sys.text_of(&format!("{TARGET}/SKILL.md")).as_deref(), Some(DOC));
    apply(&sys, &prefer(&sys, TARGET, &defaults).unwrap()).unwrap();
    assert_eq!(share(&sys, "inspect", "cursor").unwrap().source, TARGET);
    sys.add_file(&format!("{TARGET}/SKILL.md"), &DOC.replace("leaves", "branches"));
    assert!(inspect(&sys, "inspect", false).unwrap().text().contains("has changed"));
    assert!(share(&sys, "inspect", "cursor").unwrap().preview().contains("has changed"));
}

#[test]
fn interrupted_verification_allows_recovery_but_recreated_copies_do_not() {
    let mut sys = machine(Linux);
    let p = share(&sys, SOURCE, "pi").unwrap();
    apply(&sys, &p).unwrap();
    let base = Dirs::read(&sys).data.unwrap();
    sys.remove_file(&format!("{base}/skill-shares/{}/verified", p.id)).unwrap();
    assert!(history(&sys, None).unwrap()[0].status.contains("Interrupted after placement"));
    let revert = undo(&sys, &p.id).unwrap();
    sys.delete(TARGET);
    sys.add_file(&format!("{TARGET}/SKILL.md"), DOC);
    sys.add_binary(&format!("{TARGET}/bin/tool"), b"\0garden");
    assert!(apply(&sys, &revert).is_err());
    assert!(undo(&sys, &p.id).is_err());
    assert!(sys.info(TARGET).is_ok());
}

#[test]
fn refuse_vendor_skills_partial_scans_and_conflicts_in_other_search_paths() {
    let mut sys = machine(Linux);
    for name in ["hooks.json", ".git/config", "hooks/install.sh", ".env"] {
        let path = format!("{SOURCE}/{name}");
        sys.add_file(&path, "local configuration");
        assert!(share(&sys, SOURCE, "pi").is_err(), "{name}");
        sys.delete(&format!("{SOURCE}/{}", name.split('/').next().unwrap()));
    }
    let synced = "/home/sam/.claude/skills/synced/vendor/example";
    sys.add_file(&format!("{synced}/SKILL.md"), DOC);
    assert!(share(&sys, synced, "pi").is_err());
    let shared = "/home/sam/.agents/skills/other/SKILL.md";
    sys.add_file(shared, &DOC.replace("leaves", "fruit"));
    assert!(share(&sys, SOURCE, "pi").is_err());
    sys.delete("/home/sam/.agents");
    for n in 0..129 {
        sys.add_folder(&format!("{HOME}/.pi/agent/skills/cache{n}"));
    }
    let report = inspect(&sys, SOURCE, false).unwrap();
    assert!(report.locations.iter().find(|r| r.key == "pi").unwrap().status.contains("Unknown"));
    assert!(share(&sys, SOURCE, "pi").is_err());
    sys.assert_clean();
}

#[test]
fn configured_roots_and_shared_readers_are_visible_before_approval() {
    let mut sys = machine(Linux);
    let p = share(&sys, SOURCE, "shared").unwrap();
    for agent in ["pi", "codex", "opencode", "antigravity"] {
        assert!(p.readers.iter().any(|r| r == agent));
    }
    sys.set_env("PI_CODING_AGENT_DIR", "/home/sam/.codex");
    let p = share(&sys, SOURCE, "pi").unwrap();
    assert_eq!(p.destination, "/home/sam/.codex/skills/inspect");
    assert!(p.readers.iter().any(|r| r == "codex"));
    sys.set_env("PI_CODING_AGENT_DIR", "relative");
    assert!(share(&sys, SOURCE, "pi").is_err());
    sys.set_env("PI_CODING_AGENT_DIR", "/opt/package");
    assert!(share(&sys, SOURCE, "pi").is_err());
}

fn command(sys: Arc<FakeSystem>, args: &[&str], prompt: &mut common::Scripted) -> Result<String, String> {
    let cli = Cli::try_parse_from(["muster", "--offline", "skills"].into_iter().chain(args.iter().copied())).unwrap();
    let mut out = Vec::new();
    assert_eq!(cli::run(&cli, sys, &mut out, prompt, false)?, 0);
    Ok(String::from_utf8(out).unwrap())
}

#[test]
fn command_previews_cancel_and_local_only_confirmation() {
    let sys = Arc::new(machine(Linux));
    let mut prompt = common::Scripted::new(false);
    let preview = command(sys.clone(), &["share", "inspect", "--to", "pi", "--dry-run"], &mut prompt).unwrap();
    assert!(preview.contains(TARGET) && prompt.asked.is_empty());
    let args = ["share", "inspect", "--to", "pi"];
    assert!(command(sys.clone(), &args, &mut prompt).unwrap().contains("Cancelled"));
    assert_eq!(prompt.asked.len(), 1);
    assert!(sys.info(TARGET).is_err());
    assert!(history(sys.as_ref(), None).unwrap().is_empty());
    let mut prompt = common::Scripted::new(true);
    assert!(command(sys.clone(), &["share", "inspect", "--to", "pi", "--wsl"], &mut prompt).is_err());
    assert!(prompt.asked.is_empty());
    assert!(command(sys.clone(), &args, &mut prompt).unwrap().contains("Verified"));
    let json = command(sys.clone(), &["show", "inspect", "--json"], &mut prompt).unwrap();
    let report: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["copies"][1]["relation"], "Same files");
    let id = report["placements"][0]["id"].as_str().unwrap();
    command(sys.clone(), &["undo", id], &mut prompt).unwrap();
    assert!(sys.info(TARGET).is_err());
    sys.assert_clean();
}

#[test]
fn wsl_comparison_is_bounded_offline_and_failure_is_unknown() {
    let mut win = machine(Windows);
    assert!(inspect(&win, "inspect", true).unwrap().text().contains("WSL comparison unavailable"));
    let mut linux = machine(Linux);
    linux.set_env("WSL_DISTRO_NAME", "Debian");
    linux.add_file(&format!("{SOURCE}/SKILL.md"), &DOC.replace("leaves", "buds"));
    let key = muster::actions::own::sha256_hex(b"inspect");
    let mut prompt = common::Scripted::new(false);
    let linux = Arc::new(linux);
    assert!(command(linux.clone(), &["snapshot", "bad-key"], &mut prompt).is_err());
    let response = command(linux.clone(), &["snapshot", &key], &mut prompt).unwrap();
    linux.assert_clean();
    let wsl = r"C:\Windows\System32\wsl.exe";
    win.set_env("SystemRoot", r"C:\Windows").add_file(wsl, "");
    let shell = format!(
        "s=$(getent passwd $(id -u) | cut -d: -f7); [ -x $s ] || s=/bin/sh; exec $s -lic 'muster --offline skills snapshot {key}'"
    );
    let args = ["-e", "sh", "-c", &shell];
    win.add_simple_run(wsl, &args, &format!("greeting\n{response}"));
    let report = inspect(&win, "inspect", true).unwrap();
    assert_eq!(report.copies.len(), 2, "{}", report.text());
    assert!(report.text().contains("wsl: Debian") && report.text().contains("buds"));
    win.add_simple_run(wsl, &args, "older version");
    assert!(inspect(&win, "inspect", true).unwrap().text().contains("WSL comparison unavailable"));
    win.assert_clean();
}

/// A child process keeps the test's home and config overrides out of other tests.
#[test]
fn native_placement_never_replaces_an_existing_directory() {
    use muster::system::real::RealSystem;
    use std::{env, fs, process};
    let Ok(root) = env::var("MUSTER_TEST_ISOLATED_SHARE_HOME") else {
        let temp = env::temp_dir().join(format!("muster-skill-test-{}", process::id()));
        fs::create_dir(&temp).unwrap();
        let mut child = process::Command::new(env::current_exe().unwrap());
        child.args(["--exact", "native_placement_never_replaces_an_existing_directory"]);
        for key in ["HOME", "USERPROFILE", "MUSTER_TEST_ISOLATED_SHARE_HOME"] {
            child.env(key, &temp);
        }
        for (key, folder) in [
            ("LOCALAPPDATA", "Local"),
            ("APPDATA", "Roaming"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_CONFIG_HOME", "config"),
            ("PI_CODING_AGENT_DIR", "pi"),
            ("CODEX_HOME", "codex"),
            ("CLAUDE_CONFIG_DIR", "claude"),
        ] {
            child.env(key, temp.join(folder));
        }
        let result = child.output();
        fs::remove_dir_all(&temp).unwrap();
        let output = result.unwrap();
        assert!(
            output.status.success(),
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    let sys = RealSystem::new();
    let dirs = Dirs::read(&sys);
    assert_eq!(dirs.home.as_deref(), Some(root.as_str()));
    let source = sys.kind().join(&root, "claude/skills/inspect");
    let doc = sys.kind().join(&source, "SKILL.md");
    fs::create_dir_all(&source).unwrap();
    fs::File::create_new(&doc).unwrap();
    fs::write(&doc, DOC).unwrap();
    let script = sys.kind().join(&source, "run.sh");
    fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(target_os = "linux")]
    sys.make_executable(&script).unwrap();
    let p = share(&sys, &source, "pi").unwrap();
    assert!(!std::path::Path::new(&p.destination).exists());
    apply(&sys, &p).unwrap();
    let copy = sys.kind().join(&p.destination, "SKILL.md");
    assert_eq!(fs::read_to_string(&copy).unwrap(), DOC);
    #[cfg(target_os = "linux")]
    assert!(sys.info(&sys.kind().join(&p.destination, "run.sh")).unwrap().executable);
    let occupied = sys.kind().join(&root, "occupied");
    fs::create_dir(&occupied).unwrap();
    assert!(sys.publish_folder(&p.destination, &occupied).is_err());
    assert!(fs::read_dir(&occupied).unwrap().next().is_none());
    let revert = undo(&sys, &p.id).unwrap();
    apply(&sys, &revert).unwrap();
    assert!(!std::path::Path::new(&copy).exists());
    assert_eq!(fs::read_to_string(&doc).unwrap(), DOC);

    use muster::actions::sharing::{Mode, centralize};
    for mode in [Mode::Universal, Mode::Selective] {
        let plan = centralize(&sys, &source, mode, &["codex".into()]).unwrap();
        let master = sys.kind().join(&plan.destination, "SKILL.md");
        apply(&sys, &plan).unwrap();
        assert_eq!(fs::read_to_string(&master).unwrap(), DOC);
        assert_eq!(fs::read_to_string(&doc).unwrap(), DOC);
        assert_eq!(sys.info(&source).unwrap().kind, muster::system::FileKind::Link);
        assert!(centralize(&sys, &source, mode, &["codex".into()]).unwrap().unchanged());
        let r = inspect(&sys, "inspect", false).unwrap();
        assert_eq!(r.copies.len(), 1);
        apply(&sys, &undo(&sys, &plan.id).unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), DOC);
        assert!(!std::path::Path::new(&master).exists());
        assert_eq!(sys.info(&source).unwrap().kind, muster::system::FileKind::Folder);
    }
}

#[test]
fn avoid_sensitive_previews_and_preserve_uncertain_destinations() {
    let mut sys = machine(Linux);
    let original = format!("{SOURCE}/.env.local");
    sys.add_file(&original, "private value");
    let other = format!("{TARGET}/.env.local");
    sys.add_file(&format!("{TARGET}/SKILL.md"), DOC);
    sys.add_file(&other, "different private value");
    let text = inspect(&sys, SOURCE, false).unwrap().text();
    assert!(text.contains(".env.local") && !text.contains("private value"));
    assert!(share(&sys, SOURCE, "cursor").is_err());
    sys.delete(&original);
    sys.delete("/home/sam/.pi");
    sys.add_link("/home/sam/.pi", "/home/sam/gone");
    let report = inspect(&sys, SOURCE, false).unwrap();
    assert!(report.locations.iter().find(|r| r.key == "pi").unwrap().status.contains("Unknown"));
    assert!(share(&sys, SOURCE, "pi").is_err());
    sys.add_read_only("/home/sam/.cursor").add_folder("/home/sam/.cursor/skills");
    assert!(share(&sys, SOURCE, "cursor").is_err());
}

#[test]
fn shared_coverage_includes_additional_readers_and_blocks_managed_collisions() {
    let mut sys = machine(Linux);
    let first = inspect(&sys, SOURCE, false).unwrap();
    let via_claude = first.locations.iter().find(|r| r.key == "opencode").unwrap();
    assert!(via_claude.status.contains("may use claude"));
    let common = "/home/sam/.agents/skills";
    sys.add_folder(common);
    sys.add_link("/home/sam/.cursor/skills", common);
    let plan = share(&sys, SOURCE, "shared").unwrap();
    assert!(plan.readers.iter().any(|a| a == "cursor"));
    sys.add_file(
        "/home/sam/.codex/plugins/installed_plugins.json",
        r#"{"plugins":{"sample":[{"installPath":"/home/sam/.codex/plugins/sample"}]}}"#,
    );
    sys.add_file("/home/sam/.codex/plugins/sample/skills/inspect/SKILL.md", DOC);
    assert!(apply(&sys, &plan).is_err());
    assert!(share(&sys, SOURCE, "codex").is_err());
    sys.set_env("PI_CODING_AGENT_DIR", "/home/sam/.codex/plugins/sample");
    assert!(share(&sys, SOURCE, "pi").is_err());
    assert!(sys.info(&plan.destination).is_err());
}

#[test]
fn first_use_centralization_is_local_confirmed_and_undoable() {
    for kind in [Linux, Windows] {
        let sys = Arc::new(machine(kind));
        let args = ["centralize", "inspect", "--mode", "selective", "--to", "codex,pi"];
        let mut prompt = common::Scripted::new(false);
        let mut dry = args.to_vec();
        dry.push("--dry-run");
        let preview = command(sys.clone(), &dry, &mut prompt).unwrap();
        assert!(preview.contains("Selective") && preview.contains("opencode"));
        assert!(prompt.asked.is_empty());
        assert!(command(sys.clone(), &args, &mut prompt).unwrap().contains("Cancelled"));
        assert!(history(sys.as_ref(), None).unwrap().is_empty());
        let mut prompt = common::Scripted::new(true);
        assert!(command(sys.clone(), &["centralize", "inspect", "--wsl"], &mut prompt).is_err());
        assert!(
            command(sys.clone(), &["centralize", "inspect", "--mode", "independent"], &mut prompt)
                .unwrap()
                .contains("No changes")
        );
        assert!(prompt.asked.is_empty());
        command(sys.clone(), &args, &mut prompt).unwrap();
        let r = inspect(sys.as_ref(), "inspect", false).unwrap();
        assert_eq!(r.copies.len(), 1);
        assert_eq!(r.copies[0].agents.len(), 3);
        assert_eq!(r.copies[0].mode.as_deref(), Some("Selective"));
        assert!(r.placements[0].status.contains("recovery available"));
        command(sys.clone(), &args, &mut prompt).unwrap();
        assert_eq!(prompt.asked.len(), 1);
        command(sys.clone(), &["undo", &r.placements[0].id], &mut prompt).unwrap();
        assert_eq!(inspect(sys.as_ref(), "inspect", false).unwrap().copies[0].agents, ["claude"]);
        sys.assert_clean();
    }
}

#[test]
fn migration_follows_saved_identity_and_undo_restores_it() {
    use muster::actions::sharing::{Mode, centralize};
    let sys = machine(Linux);
    let saved = prefer(&sys, SOURCE, &["pi".into()]).unwrap();
    apply(&sys, &saved).unwrap();
    let p = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    apply(&sys, &p).unwrap();
    let report = inspect(&sys, "inspect", false).unwrap();
    assert_eq!(report.preferred.unwrap().source, p.destination);
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    let extra = centralize(&sys, "inspect", Mode::Universal, &["cursor".into()]).unwrap();
    apply(&sys, &extra).unwrap();
    assert!(undo(&sys, &p.id).is_err());
    apply(&sys, &undo(&sys, &extra.id).unwrap()).unwrap();
    apply(&sys, &undo(&sys, &p.id).unwrap()).unwrap();
    assert_eq!(preference(&sys, "inspect").unwrap().unwrap().source, SOURCE);
}

#[test]
fn interrupted_centralization_can_restore_an_original_before_linking() {
    use muster::actions::sharing::{Mode, centralize};
    let sys = machine(Linux);
    let p = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    apply(&sys, &p).unwrap();
    let folder = format!("{}/skill-shares/{}", Dirs::read(&sys).data.unwrap(), p.id);
    // Recreate the on-disk state just after preserving the original.
    sys.remove_file(&format!("{folder}/verified")).unwrap();
    sys.publish_folder(SOURCE, &format!("{folder}/link-0")).unwrap();
    assert!(history(&sys, None).unwrap()[0].status.contains("Interrupted"));
    apply(&sys, &undo(&sys, &p.id).unwrap()).unwrap();
    assert_eq!(sys.text_of(&format!("{SOURCE}/SKILL.md")).as_deref(), Some(DOC));
    assert!(sys.info(&p.destination).is_err());
}
