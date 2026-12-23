//! Isolated, invented machines for the centralize API. These tests never
//! touch the user's skill roots.

use muster::actions::sharing::{Mode, apply, centralize, undo};
use muster::platform::SystemKind::{Linux, Windows};
use muster::platform::{Dirs, SystemKind};
use muster::system::{System, fake::FakeSystem};

const HOME: &str = "/home/sam";
const WIN_HOME: &str = r"C:\Users\sam";
const SOURCE: &str = "/home/sam/.claude/skills/inspect";
const CODEX: &str = "/home/sam/.codex/skills/inspect";
const MASTER: &str = "/home/sam/.agents/skills/inspect";
const DOC: &str = "---\nname: inspect\ndescription: Check the garden.\n---\nCheck the leaves.\n";

fn machine(kind: SystemKind) -> FakeSystem {
    let mut sys = FakeSystem::new(kind);
    let home = match kind {
        Windows => {
            sys.set_env("USERPROFILE", WIN_HOME);
            sys.set_env("LOCALAPPDATA", r"C:\Users\sam\AppData\Local");
            sys.set_env("APPDATA", r"C:\Users\sam\AppData\Roaming");
            WIN_HOME
        }
        Linux => {
            sys.set_env("HOME", HOME);
            HOME
        }
    };
    sys.add_file(&kind.join(home, ".claude/skills/inspect/SKILL.md"), DOC);
    sys.add_folder(&kind.join(home, ".agents/skills"));
    sys
}

#[test]
fn universal_centralizes_into_agents_and_undo_restores_both_copies() {
    let mut sys = machine(Linux);
    sys.add_file(&format!("{CODEX}/SKILL.md"), DOC);
    assert!(sys.info(MASTER).is_err());
    let p = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    assert_eq!(p.destination, MASTER);
    assert!(!p.unchanged());
    assert!(p.preview().contains(MASTER));
    apply(&sys, &p).unwrap();
    assert_eq!(sys.text_of(&format!("{MASTER}/SKILL.md")).as_deref(), Some(DOC));
    assert_eq!(sys.text_of(&format!("{SOURCE}/SKILL.md")).as_deref(), Some(DOC));
    assert!(sys.info(SOURCE).unwrap().link_target.is_some());
    assert!(sys.info(CODEX).is_err());
    assert!(centralize(&sys, CODEX, Mode::Universal, &[]).unwrap().unchanged());
    let revert = undo(&sys, &p.id).unwrap();
    apply(&sys, &revert).unwrap();
    assert!(sys.info(MASTER).is_err());
    assert!(sys.info(SOURCE).unwrap().link_target.is_none());
    assert_eq!(sys.text_of(&format!("{SOURCE}/SKILL.md")).as_deref(), Some(DOC));
    assert_eq!(sys.text_of(&format!("{CODEX}/SKILL.md")).as_deref(), Some(DOC));
    assert!(undo(&sys, &p.id).is_err());
    sys.assert_clean();
}

#[test]
fn retired_path_never_selects_a_replacement_master_with_identical_files() {
    let mut sys = machine(Linux);
    sys.add_file(&format!("{CODEX}/SKILL.md"), DOC);
    let plan = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    apply(&sys, &plan).unwrap();
    let original = sys.folder_id(MASTER).unwrap();
    sys.delete(MASTER);
    sys.add_file(&format!("{MASTER}/SKILL.md"), DOC);
    assert_ne!(sys.folder_id(MASTER).unwrap(), original);
    assert!(centralize(&sys, CODEX, Mode::Universal, &[]).is_err());
    assert!(sys.info(CODEX).is_err());
    sys.assert_clean();
}

#[test]
fn failed_link_publication_restores_the_originals_and_retires_the_master() {
    let mut sys = machine(Linux);
    sys.add_file(&format!("{CODEX}/SKILL.md"), DOC);
    let plan = centralize(&sys, SOURCE, Mode::Selective, &["codex".into()]).unwrap();
    sys.fail_next_publication(CODEX);
    let error = apply(&sys, &plan).unwrap_err();
    assert!(error.contains("Rolled back"), "{error}");
    for path in [SOURCE, CODEX] {
        assert!(sys.info(path).unwrap().link_target.is_none());
        assert_eq!(sys.text_of(&format!("{path}/SKILL.md")).as_deref(), Some(DOC));
    }
    assert!(sys.info(&plan.destination).is_err());
    assert!(undo(&sys, &plan.id).is_err());
    sys.assert_clean();
}

#[test]
fn selective_refuses_a_shared_alias_and_undo_refuses_a_replaced_link() {
    let mut sys = machine(Linux);
    sys.add_folder("/home/sam/.codex/skills");
    sys.add_link("/home/sam/.agents/skills", "/home/sam/.codex/skills");
    assert!(centralize(&sys, SOURCE, Mode::Selective, &["codex".into()]).is_err());
    let mut sys = machine(Linux);
    let p = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    apply(&sys, &p).unwrap();
    let undo_plan = undo(&sys, &p.id).unwrap();
    sys.delete(SOURCE).add_link(SOURCE, MASTER);
    assert!(apply(&sys, &undo_plan).is_err());
    assert!(undo(&sys, &p.id).is_err());
    assert!(sys.info(SOURCE).unwrap().link_target.is_some());
    assert!(sys.info(MASTER).is_ok());
}

#[test]
fn selective_links_both_personal_roots_to_a_master_under_data() {
    let sys = machine(Linux);
    let base = Dirs::read(&sys).data.unwrap();
    let keys: [String; 2] = ["claude".into(), "codex".into()];
    let p = centralize(&sys, SOURCE, Mode::Selective, &keys).unwrap();
    assert!(!p.unchanged());
    assert!(p.destination.starts_with(&base), "{}", p.destination);
    assert!(p.preview().contains(&p.destination));
    assert!(sys.info(&p.destination).is_err());
    apply(&sys, &p).unwrap();
    assert_eq!(sys.text_of(&Linux.join(&p.destination, "SKILL.md")).as_deref(), Some(DOC));
    for root in [SOURCE, CODEX] {
        assert!(sys.info(root).unwrap().link_target.is_some(), "{root}");
        assert_eq!(sys.text_of(&format!("{root}/SKILL.md")).as_deref(), Some(DOC));
    }
    let revert = undo(&sys, &p.id).unwrap();
    apply(&sys, &revert).unwrap();
    assert!(sys.info(&p.destination).is_err());
    assert!(sys.info(SOURCE).unwrap().link_target.is_none());
    assert!(sys.info(CODEX).is_err());
    assert_eq!(sys.text_of(&format!("{SOURCE}/SKILL.md")).as_deref(), Some(DOC));
    assert!(undo(&sys, &p.id).is_err());
    sys.assert_clean();
}

#[test]
fn identical_existing_master_is_reused_and_survives_recovery() {
    let mut sys = machine(Linux);
    sys.add_file(&format!("{MASTER}/SKILL.md"), DOC);
    let id = sys.folder_id(MASTER).unwrap();
    let p = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    assert!(!p.unchanged());
    apply(&sys, &p).unwrap();
    assert!(sys.info(SOURCE).unwrap().link_target.is_some());
    assert!(centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap().unchanged());
    apply(&sys, &undo(&sys, &p.id).unwrap()).unwrap();
    assert_eq!(sys.folder_id(MASTER).unwrap(), id);
    assert_eq!(sys.text_of(&format!("{MASTER}/SKILL.md")).as_deref(), Some(DOC));
    assert_eq!(sys.text_of(&format!("{SOURCE}/SKILL.md")).as_deref(), Some(DOC));
    assert!(sys.info(SOURCE).unwrap().link_target.is_none());
    sys.assert_clean();
}

#[test]
fn divergent_codex_copy_blocks_universal_migration() {
    let mut sys = machine(Linux);
    let fruit = DOC.replace("leaves", "fruit");
    sys.add_file(&format!("{CODEX}/SKILL.md"), &fruit);
    assert!(centralize(&sys, SOURCE, Mode::Universal, &[]).is_err());
    assert!(sys.info(MASTER).is_err());
    assert!(sys.info(SOURCE).unwrap().link_target.is_none());
    assert_eq!(sys.text_of(&format!("{CODEX}/SKILL.md")).as_deref(), Some(fruit.as_str()));
    sys.assert_clean();
}

#[test]
fn stale_plans_races_and_edited_masters_are_refused() {
    let mut sys = machine(Linux);
    let p = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    sys.add_file(&format!("{SOURCE}/extra.txt"), "unexpected");
    assert!(apply(&sys, &p).is_err());
    assert!(sys.info(MASTER).is_err());
    let p = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    sys.add_folder(MASTER);
    assert!(apply(&sys, &p).is_err());
    sys.delete(MASTER);
    let p = centralize(&sys, SOURCE, Mode::Universal, &[]).unwrap();
    apply(&sys, &p).unwrap();
    let fruit = DOC.replace("leaves", "fruit");
    sys.add_file(&format!("{MASTER}/SKILL.md"), &fruit);
    assert!(undo(&sys, &p.id).is_err());
    assert_eq!(sys.text_of(&format!("{MASTER}/SKILL.md")).as_deref(), Some(fruit.as_str()));
    sys.assert_clean();
}

#[test]
fn protected_trees_are_refused() {
    let mut sys = machine(Linux);
    for name in ["hooks.json", ".env", "hooks/install.sh"] {
        sys.add_file(&format!("{SOURCE}/{name}"), "local configuration");
        assert!(centralize(&sys, SOURCE, Mode::Universal, &[]).is_err(), "{name}");
        assert!(centralize(&sys, SOURCE, Mode::Selective, &["claude".into(), "codex".into()]).is_err(), "{name}");
        sys.delete(&format!("{SOURCE}/{}", name.split('/').next().unwrap()));
    }
    assert!(sys.info(MASTER).is_err());
    sys.assert_clean();
}

#[test]
fn windows_universal_migration_round_trips() {
    let mut sys = machine(Windows);
    let source = Windows.join(WIN_HOME, ".claude/skills/inspect");
    let codex = Windows.join(WIN_HOME, ".codex/skills/inspect");
    let master = Windows.join(WIN_HOME, ".agents/skills/inspect");
    sys.add_file(&Windows.join(&codex, "SKILL.md"), DOC);
    let p = centralize(&sys, &source, Mode::Universal, &[]).unwrap();
    assert!(Windows.same(&p.destination, &master), "{}", p.destination);
    assert!(!p.unchanged());
    assert!(sys.info(&p.destination).is_err());
    apply(&sys, &p).unwrap();
    assert_eq!(sys.text_of(&Windows.join(&p.destination, "SKILL.md")).as_deref(), Some(DOC));
    assert_eq!(sys.text_of(&Windows.join(&source, "SKILL.md")).as_deref(), Some(DOC));
    assert!(sys.info(&source).unwrap().link_target.is_some());
    assert!(sys.info(&codex).is_err());
    assert!(centralize(&sys, &codex, Mode::Universal, &[]).unwrap().unchanged());
    let revert = undo(&sys, &p.id).unwrap();
    apply(&sys, &revert).unwrap();
    assert!(sys.info(&p.destination).is_err());
    assert!(sys.info(&source).unwrap().link_target.is_none());
    assert_eq!(sys.text_of(&Windows.join(&source, "SKILL.md")).as_deref(), Some(DOC));
    assert_eq!(sys.text_of(&Windows.join(&codex, "SKILL.md")).as_deref(), Some(DOC));
    assert!(undo(&sys, &p.id).is_err());
    sys.assert_clean();
}
