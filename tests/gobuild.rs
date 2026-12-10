//! Go build information, read from made-up ELF and PE files without running
//! them and without asking any server.

mod common;

use common::{gather, row};
use muster::model::{Kind, StatusWord};
use muster::platform::SystemKind;
use muster::probe::gobuild::{self, BuildInfo, MAGIC, MAX_SIZE};
use muster::probe::identify::BLOCK;
use muster::system::fake::FakeSystem;

/// The markers Go writes around the module information.
const INFO_START: [u8; 16] =
    [0x30, 0x77, 0xaf, 0x0c, 0x92, 0x74, 0x08, 0x02, 0x41, 0xe1, 0xc1, 0x07, 0xe6, 0xd6, 0x18, 0xe6];
const INFO_END: [u8; 16] =
    [0xf9, 0x32, 0x43, 0x31, 0x86, 0x18, 0x20, 0x72, 0x00, 0x82, 0x42, 0x10, 0x41, 0x16, 0xd8, 0xf2];

const WIDGET: &str = "/home/sam/.local/bin/widget";

fn varint(mut value: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// The module information of a program built from a module at a version.
fn modinfo(module: &str, version: &str) -> String {
    format!(
        "path\t{module}/cmd/widget\nmod\t{module}\t{version}\th1:abc=\ndep\tgolang.org/x/sys\tv0.30.0\th1:def=\nbuild\t-compiler=gc\n"
    )
}

/// A build information block as Go 1.18 and later write it.
fn block(go: &str, info: &str) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.push(8);
    out.push(2);
    out.resize(32, 0);
    out.extend(varint(go.len()));
    out.extend(go.as_bytes());
    let mut framed = INFO_START.to_vec();
    framed.extend(info.as_bytes());
    framed.extend(INFO_END);
    out.extend(varint(framed.len()));
    out.extend(framed);
    out
}

/// A program file: its magic bytes, zeros up to `at`, the block, and more
/// zeros.
fn program(magic: &[u8], at: usize, block: &[u8]) -> Vec<u8> {
    let mut out = magic.to_vec();
    out.resize(at, 0);
    out.extend(block);
    out.extend([0u8; 256]);
    out
}

fn elf(block: &[u8]) -> Vec<u8> {
    program(b"\x7fELF\x02\x01\x01", 4096, block)
}

fn read(content: &[u8]) -> Option<BuildInfo> {
    let mut sys = FakeSystem::new(SystemKind::Linux);
    sys.add_binary(WIDGET, content);
    gobuild::read_file(&sys, WIDGET, content.len() as u64)
}

/// A Linux machine with one program in ~/.local/bin.
fn linux_with(name: &str, content: &[u8]) -> FakeSystem {
    let mut sys = FakeSystem::new(SystemKind::Linux);
    sys.set_env("HOME", "/home/sam").set_env("PATH", "/home/sam/.local/bin");
    sys.add_binary(&format!("/home/sam/.local/bin/{name}"), content);
    sys
}

#[test]
fn reads_the_module_and_version_of_an_elf_program() {
    let info = read(&elf(&block("go1.26.2", &modinfo("github.com/acme/widget", "v1.2.3")))).expect("build info");
    assert_eq!(info.go_version, "go1.26.2");
    assert_eq!(info.module.as_deref(), Some("github.com/acme/widget"));
    assert_eq!(info.version.as_deref(), Some("v1.2.3"));
    assert_eq!(info.package.as_deref(), Some("github.com/acme/widget/cmd/widget"));
    assert_eq!(info.release(), Some("v1.2.3"));
}

#[test]
fn reads_a_pe_program_with_a_pseudo_version() {
    let pseudo = "v0.0.0-20261201120000-0123456789ab";
    let content = program(b"MZ\x90\x00", 1024, &block("go1.25.4", &modinfo("github.com/acme/tool/v2", pseudo)));
    let info = read(&content).expect("build info");
    assert_eq!(info.module.as_deref(), Some("github.com/acme/tool/v2"));
    assert_eq!(info.release(), Some(pseudo));

    let mut sys = FakeSystem::new(SystemKind::Windows);
    sys.set_env("USERPROFILE", r"C:\Users\sam").set_env("Path", r"C:\Users\sam\bin");
    sys.add_binary(r"C:\Users\sam\bin\tool.exe", &content);
    let (sys, report) = gather(sys);
    let tool = row(&report, "tool");
    assert_eq!((tool.kind, tool.status.word), (Kind::Unknown, StatusWord::NoVersion));
    let embedded = tool.evidence.iter().find(|fact| fact.fact == "embedded version").expect("the version");
    assert_eq!(embedded.value, "0.0.0-20261201120000-0123456789ab", "without the v");
    let hint = tool.evidence.iter().find(|fact| fact.fact == "adopt hint").expect("a hint");
    assert_eq!(hint.value, "mise use --global github:acme/tool", "without the major version suffix");
    assert!(sys.ran().is_empty() && sys.fetched().is_empty());
}

#[test]
fn a_devel_build_has_no_version() {
    let info = read(&elf(&block("go1.27.0", &modinfo("github.com/acme/widget", "(devel)")))).expect("build info");
    assert_eq!(info.version.as_deref(), Some("(devel)"));
    assert_eq!(info.release(), None);

    let (_, report) =
        gather(linux_with("widget", &elf(&block("go1.27.0", &modinfo("github.com/acme/widget", "(devel)")))));
    let widget = row(&report, "widget");
    assert_eq!(
        widget.status.reason,
        "Go program (github.com/acme/widget); not in the catalog, and muster has not run it"
    );
    assert!(widget.evidence.iter().all(|fact| fact.fact != "embedded version"));
}

#[test]
fn a_program_without_a_module_line_names_its_package() {
    let info = read(&elf(&block("go1.26.2", "path\tcommand-line-arguments\nbuild\t-compiler=gc\n"))).expect("info");
    assert_eq!((info.module.as_deref(), info.main_path()), (None, Some("command-line-arguments")));
}

#[test]
fn a_block_across_two_reads_is_found() {
    // The magic bytes start 7 bytes before the end of the first read.
    let content = program(b"\x7fELF", BLOCK - 7, &block("go1.26.2", &modinfo("github.com/acme/widget", "v1.2.3")));
    assert!(content.len() > BLOCK);
    let info = read(&content).expect("build info");
    assert_eq!(info.version.as_deref(), Some("v1.2.3"));
}

#[test]
fn files_that_are_not_go_programs_give_nothing() {
    // A program with no block, and a text file that holds one.
    assert_eq!(read(&program(b"\x7fELF", 512, b"no build info here")), None);
    let text = [b"#!/bin/sh\n".as_slice(), &block("go1.26.2", &modinfo("github.com/acme/w", "v1.0.0"))].concat();
    assert_eq!(read(&text), None);
    // Too small, and too large to search.
    assert_eq!(read(b"\x7fELF"), None);
    let mut sys = FakeSystem::new(SystemKind::Linux);
    sys.add_binary(WIDGET, &elf(&block("go1.26.2", &modinfo("github.com/acme/w", "v1.0.0"))));
    assert_eq!(gobuild::read_file(&sys, WIDGET, MAX_SIZE + 1), None);
}

#[test]
fn corrupt_blocks_are_refused() {
    let good = block("go1.26.2", &modinfo("github.com/acme/widget", "v1.2.3"));
    // A length that never ends.
    let mut endless = good[..32].to_vec();
    endless.extend([0x80u8; 12]);
    assert_eq!(read(&elf(&endless)), None);
    // A length longer than the file.
    let mut long = good[..32].to_vec();
    long.extend(varint(60));
    long.extend(b"go1.26.2");
    assert_eq!(gobuild::parse(&long), None);
    // The format before Go 1.18, a strange pointer size, and a version that
    // is not a Go version.
    let mut old = good.clone();
    old[15] = 0;
    assert_eq!(read(&elf(&old)), None);
    let mut odd = good.clone();
    odd[14] = 3;
    assert_eq!(read(&elf(&odd)), None);
    assert_eq!(read(&elf(&block("rust1.90", &modinfo("github.com/acme/widget", "v1.2.3")))), None);
    // A module path with control characters is not shown.
    let info = read(&elf(&block("go1.26.2", "mod\tgithub.com/acme/\u{1b}[31mred\tv1.0.0\th1:x=\n"))).expect("info");
    assert_eq!(info.module, None);
}

#[test]
fn a_copy_of_the_magic_bytes_before_the_block_is_passed_over() {
    // The `go` command holds the magic bytes as text, too.
    let mut content = b"\x7fELF".to_vec();
    content.resize(256, 0);
    content.extend(MAGIC);
    content.extend(b" is what the reader looks for");
    content.resize(4096, 0);
    content.extend(block("go1.26.2", &modinfo("github.com/acme/widget", "v1.2.3")));
    assert_eq!(read(&content).and_then(|info| info.module).as_deref(), Some("github.com/acme/widget"));
}

#[test]
fn an_unknown_go_program_stays_unknown_and_is_never_run_or_looked_up() {
    let content = elf(&block("go1.26.2", &modinfo("github.com/acme/widget", "v1.2.3")));
    let (sys, report) = gather(linux_with("widget", &content));
    let widget = row(&report, "widget");
    assert_eq!(widget.kind, Kind::Unknown);
    assert_eq!(widget.status.word, StatusWord::NoVersion);
    assert_eq!(
        widget.status.reason,
        "Go program (github.com/acme/widget, v1.2.3); not in the catalog, and muster has not run it"
    );
    assert!(widget.actions.is_empty() && widget.catalog.is_none());
    let fact = |name: &str| widget.evidence.iter().find(|fact| fact.fact == name).map(|fact| fact.value.as_str());
    assert_eq!(fact("go module"), Some("github.com/acme/widget"));
    assert_eq!(fact("go toolchain"), Some("go1.26.2"));
    assert_eq!(fact("embedded version"), Some("1.2.3"));
    assert_eq!(fact("adopt hint"), Some("mise use --global github:acme/widget"));
    assert!(sys.ran().is_empty(), "nothing is run: {:?}", sys.ran());
    assert!(sys.fetched().is_empty(), "no server is asked: {:?}", sys.fetched());
    assert_eq!(report.summary.no_version, 1);
}

#[test]
fn a_private_module_gets_no_hint_and_is_sent_nowhere() {
    let content = elf(&block("go1.26.2", &modinfo("git.corp.example/team/deploy", "v3.1.0")));
    let (sys, report) = gather(linux_with("deploy", &content));
    let deploy = row(&report, "deploy");
    assert!(
        deploy.evidence.iter().any(|fact| fact.fact == "go module" && fact.value == "git.corp.example/team/deploy")
    );
    assert!(deploy.evidence.iter().all(|fact| fact.fact != "adopt hint"));
    assert!(sys.ran().is_empty() && sys.fetched().is_empty());
}

#[test]
fn a_program_outside_the_home_folder_is_not_read() {
    let content = elf(&block("go1.26.2", &modinfo("github.com/acme/widget", "v1.2.3")));
    let mut sys = linux_with("widget", &content);
    // A link in the home folder to a file outside it is managed elsewhere.
    sys.add_binary("/opt/acme/widget2", &content);
    sys.add_link("/home/sam/.local/bin/widget2", "/opt/acme/widget2");
    let (_, report) = gather(sys);
    let outside = row(&report, "widget2");
    assert!(outside.evidence.iter().all(|fact| !fact.fact.starts_with("go ")), "{:?}", outside.evidence);
}
