# muster: managing any number of command-line programs

*   **Author:** Mriganka
*   **Status:** Built (v0.2.0)
*   **Date:** 2026-12-11

--------------------------------------------------------------------------------

## Overview

The first stage of muster (see `./muster-first-stage.md`) knows a program
through a catalog entry: how to recognise its file, how to read its version,
where its latest version is published and how to update it. That works for
the twenty or so programs the catalog names. It cannot work for every
command-line program a person may install.

This document describes how muster covers any number of programs with a
catalog that stays small. It has three tiers:

1.  **Manager adapters.** muster reads the records of the managers that
    installed a program (mise, npm, `uv tool`, `cargo install`) and acts
    through those managers. A program installed this way needs no catalog
    entry.
2.  **A small curated catalog.** Kept for programs that no manager covers
    well: coding agents, programs that update themselves, and programs with
    special rules, such as Concourse `fly`.
3.  **Programs nobody manages.** muster reads what a Go program says about
    itself without running it, can hand a known program to winget on
    Windows or to mise (`muster adopt`), and lets the user hold a program at its version
    (`muster hold`).

Everything here was built in v0.2.0. JSON format 1 is unchanged: every new
fact is a new field or a new value.

## The Problem

A catalog entry is a promise about one program: this text is inside its
file, this command prints its version, this address publishes its latest
version. Each promise was checked by hand, on both systems, for the first
stage. That is what makes the safety rule hold: muster runs only a file it
has identified.

Three facts make a catalog the wrong tool for most programs:

*   **There are too many programs.** npm alone has millions of packages,
    crates.io and PyPI hundreds of thousands each. A person who installs
    `prettier`, `ruff` and `ripgrep` should not wait for someone to write
    three entries.
*   **Most programs already have an owner.** A program installed with npm,
    mise, `uv tool` or `cargo install` is recorded by that manager: its name,
    its version and the commands it put on PATH. A catalog entry would only
    repeat those records, and could disagree with them.
*   **A manager updates better than muster can.** It knows where the
    program is published, which version the user asked for, and how to
    replace the files it put down. muster updating such a program by itself
    would fight the manager.

What is left after the managers is small: programs that update themselves,
programs whose update has special rules, and files a person copied by hand.
Only the first two need a catalog entry. The third needs a safe way to be
handed to a manager.

## Goals

*   **No entry per program for managed programs.** A program installed by
    mise, npm, `uv tool` or `cargo install` appears with its installed
    version, its latest version and the manager's update and remove
    commands, with no catalog entry.
*   **One row per install.** A file has one owner. A package that puts
    several commands on PATH is one row, with the other commands listed as
    "comes with" it.
*   **The safety rule still holds.** Nothing new is run without being
    identified. mise is the only manager muster runs to read its records,
    and only when the catalog identifies the mise file.
*   **No private names leave the machine.** A package or module that may
    name a private project is never sent to a public server.
*   **A hand copy can join a manager safely.** The user's working copy is
    never lost: it is moved aside only after the manager's copy is known to
    start, and it can be put back.
*   **A program can stay at its version.** A program that must match a
    server is not shown as needing an update for good.

## Non-Goals

*   **Every manager.** apt, winget, Homebrew, scoop, pipx and others are
    listed as passive owners ("managed by X") and get no actions. Each can
    become an adapter later; see "Left open".
*   **Installing managers.** muster never installs mise, npm, uv or cargo.
*   **Guessing.** muster never picks a mise tool, an npm package or a
    release from a file's name.
*   **A catalog from the network.** The catalog still decides what muster
    may run, so it is still compiled in or written by the user.

## Technical Plan (Architecture)

### Where each file goes

Each file on PATH goes into one group, and the first match wins
(`src/probe/classify.rs`):

1.  A shim of mise, or a file in a tool folder of mise: mise's tool.
2.  Identified by the catalog: an agent or a program.
3.  Claimed by a manager from its own records: a crate of `cargo install`,
    a tool of `uv tool`, an npm global package.
4.  In a folder that belongs to a manager the catalog lists: "managed by"
    that manager, passive.
5.  Outside the user's home folder, or a link that leads outside it.
6.  A text script that no manager put there: the user's own.
7.  A file left behind by the updater of an identified item: a leftover.
8.  Otherwise unknown. For a Go program, its build information is read and
    shown.

mise comes before the catalog because a shim is not the program: every shim
leads to the one mise program, which starts whatever tool mise chose. The
catalog cannot identify a shim by its contents. The other adapters come
after the catalog, so that an identified agent installed through npm (codex,
for example) keeps its entry's name, settings and latest-version source.

### Tier 1: manager adapters (`src/managers/`)

Each adapter reads the manager's own records, once per scan, and answers one
question for a file on PATH: is this yours? A "yes" is a claim.

| Part | What it is |
| --- | --- |
| `ManagerInventory` | What every adapter read, loaded once per scan. Holds mise's tools, uv's receipts, cargo's record, rustup's default toolchain, SDKMAN's candidates, nvm's folder and default alias, and the npm on PATH. |
| `ManagerClaim` | An adapter's answer for one file: the owner, the package, the installed version, the evidence, where the latest version comes from, and the actions. Its `group` is the same for every file of one install. `display_name` names the row when the command's name is not the program's (`node` is "Node.js", `rustup` is "Rust"); the row's `id` keeps the command. |
| `LatestSource` | Where a claimed row's latest version is read: a job of its own (npm registry, PyPI, crates.io index, SDKMAN's API, Node.js's `index.tab`, Rust's channel manifest), one batched call to mise, or nowhere. An SDKMAN or nvm job also returns the exact update command once it knows the version, and the checks replace the row's update with it. |
| `Adopter` | A manager that can take over a program copied by hand: its name, what sets it apart, the catalog field it reads, its install and undo commands, and whether its install can ask the user something while it runs. `AdopterKind` lists the two (winget on Windows, mise on both systems) in the order they are offered. How the new copy is found differs, so that part is in `actions::adopt`. |
| `manager_actions` | Builds the manager's update and remove commands, or a hint with the command when the manager is not on PATH. Every adapter uses it, so the wording of a hint is the same for all. |

The seven adapters. mise is asked first, before the catalog, since its shims
are its own. A file the catalog does not identify is then offered to cargo,
rustup, uv, SDKMAN, nvm and npm, in that order: cargo before rustup so that a
crate of `cargo install` stays cargo's, and nvm before npm so that Node.js's
own commands are not read as npm packages.

| Adapter | Records it reads | Latest version | Update; remove |
| --- | --- | --- | --- |
| mise (`mise.rs`) | `mise ls --global --json`, run once, and the commands in each tool's install folder | One `mise outdated --global --json` for all tools | `mise upgrade --global <tool>`; `mise unuse --global --no-prune <tool>`, then `mise uninstall --all <tool>` |
| npm (`npm.rs`) | The `package.json` of the package a command leads into | The package's registry | `npm install -g <package>@latest`; `npm uninstall -g <package>` |
| uv tool (`uv_tool.rs`) | `uv-receipt.toml` and the package's `METADATA` in uv's tools folder (`UV_TOOL_DIR`) | `https://pypi.org/pypi/<package>/json` | `uv tool upgrade <package>`; `uv tool uninstall <package>` |
| cargo (`cargo.rs`) | `.crates2.json` in cargo's home (`CARGO_HOME`) | The crates.io index, for crates from crates.io only | `cargo install <crate>`; `cargo uninstall <crate>` |
| rustup (`rustup.rs`) | `settings.toml` in `RUSTUP_HOME`, and the toolchain's `multirust-channel-manifest.toml`. Proxies in cargo's `bin`: links to `rustup` (Linux) or copies of `rustup.exe` (Windows) | `static.rust-lang.org/dist/channel-rust-<channel>.toml` (about 0.9 MB, read up to 4 MB) | `rustup update <channel>`; removal is a hint, `rustup self uninstall` |
| SDKMAN (`sdkman.rs`, Linux) | Each candidate's `current` link in `SDKMAN_DIR` | `api.sdkman.io/2`: Java's full list for the platform, filtered to the installed major version and vendor; the default version for other candidates | `sdk install <c> <v>` and `sdk default`; `sdk uninstall <c> <v>` |
| nvm (`nvm.rs`) | The `versions/node/v<version>` folder of `node`, and `alias/default`, in `NVM_DIR`; nvm-windows' folders in `NVM_HOME` | `nodejs.org/dist/index.tab` (about 0.2 MB), on the line the alias names | `nvm install` with `--reinstall-packages-from`; `nvm uninstall <version>`. On Windows, `nvm install` then `nvm use` |

Only mise is run, and only after the catalog identifies its file by the text
`mise.jdx.dev` inside it. Every other record is a file muster reads.

**Runtimes are programs.** Java, Node.js and Rust are rows under Programs,
not a kind of their own. Their other commands (`javac`, `npm`, `cargo`) are
"comes with" rows, tucked into "Managed by something else".

**Shell functions run with fixed scripts.** `sdk` and `nvm` are bash
functions, not programs. muster runs `bash -c '<script>' -- <values>`: the
script is a constant in the source and every value (the manager's folder, the
candidate, the version) is a separate argument, checked by `is_safe_token`
first. The action's `display` field holds the command as the user would type
it, which is what the screen and `--json` show. Without bash or the
manager's script file, the action is a hint.

**A runtime update keeps its line.** Java is never moved to a new major
version or vendor: offline, before the list is read, its update is a hint.
nvm keeps to its default alias; a pinned version waits for the check to name
the exact version. After an nvm update muster puts the new version's folder
first on its own PATH, reads the row again from there, and says that open
shells keep the old version.

**npm is one module.** `src/managers/npm.rs` is the only code that follows a
command to an npm package and the only code that builds npm's commands. Both
the catalog (for an entry such as codex that names its package) and the npm
adapter (for any other global package) call it:

*   `npm::locate` follows a command to `node_modules/<package>`: by a link on
    Linux, or by the path written in the launcher npm writes on Windows
    (`.cmd`, `.ps1`). It then reads the package's `package.json`, which must
    name the same package. The result is the package, its folder, the npm
    folder it is installed under, and the record.
*   `npm::actions` builds `npm install -g <package>@<tag>` and
    `npm uninstall -g <package>`, or the hint when npm is not on PATH.

`npm`, `npx` and `corepack` themselves are left to whatever installed
Node.js: the nvm adapter for nvm's, the passive rules for others.

**One owner per file.** A claim is made once per file, and the first group
that takes a file keeps it. Files whose claims share a `group` are one
install: the command named like the package (or, for mise, like the tool)
gets the row, and the others are listed as "comes with" it. The extra
commands of an npm package, a uv tool or a crate are collapsed this way.

**A catalog entry can name a managed program.** An entry's `mise` field
names its mise tool. A mise shim of that tool is shown with the entry's name;
mise stays its owner, and its update and removal go through mise.

### Tier 2: a small curated catalog

The catalog (`catalog/*.toml`, `docs/catalog.md`) keeps entries only where a
manager's records are not enough:

*   **Coding agents** (claude, codex, pi, droid and others). Several install
    themselves into a folder of their own, publish more than one channel, or
    keep settings muster must name when the agent is removed.
*   **Programs that update themselves** (mise, uv, muster). Their own command
    is the right one.
*   **Programs with special rules.** Concourse `fly` (`concourse-fly`) must
    match the version of its server. Its update, `fly -t TARGET sync`, takes
    a target name read from `~/.flyrc`.
*   **Programs people copy by hand** (gh, helm, kubectl and others). Their
    entries carry a `mise` field, so they can be adopted.

`catalog/managers.toml` lists the folders of other managers. A file there is
passive ("managed by X") unless one of the seven adapters claims it from its
records.

### Tier 3: programs nobody manages

**Go build information** (`src/probe/gobuild.rs`). Go 1.18 and later write a
block of build information into every program: the Go version, the main
module's path and its version. For an unknown plain file in the home folder,
muster searches the file for the block's 14-byte start, `\xff Go buildinf:`,
and reads the strings that follow. Nothing is run. The facts are shown as
evidence: `go module`, `go toolchain` and `embedded version`. When the module
is a GitHub repository, an `adopt hint` names the `mise use --global
github:owner/repo` line that could manage it. The file stays unknown: muster
does not promote it to a program, and the module path is never sent
anywhere.

**Adoption** (`src/actions/adopt.rs`). `muster adopt <id>` hands a program
the catalog knows to a manager: winget on Windows, or mise. It is offered only
when all of these hold:

*   The catalog identified the file, and the entry has a `winget` field (on
    Windows) or a `mise` field. The id or tool comes from that field only.
*   The file is a plain file in the home folder, or a link there to a file
    there.
*   Nothing else manages it, and it has no update command of its own.
*   The manager is on PATH (mise also identified). One action is offered
    for each such manager, winget first on Windows. With none on PATH, one
    hint names what to install.

**Holds** (`src/holds.rs`). `muster hold <id>` writes the row's id, name,
version, reason and date to `holds.toml`. A held row is read in full but
shown quietly, is not counted as needing the user, and its update is
refused until `muster unhold`.

## Key design details and edge cases

### Shims are never merged

The PATH scan merges files that lead to the same real file into one row, with
the other names under `also` (`src/probe/path_scan.rs`). For mise this would
be wrong: every shim leads to the one mise program, so all of mise's tools
would become one row named after the first. A folder whose last part is
`shims` is never merged, neither with itself nor with other files. The list
of such folders comes from `managers::shim_folders`: the catalog's manager
folders named `shims`, and mise's own shims folder.

### Privacy

*   **npm.** A package whose `package.json` says `"private": true` and names
    no `publishConfig.registry` is never looked up on the public registry. Its
    row has no latest version and no update, only removal. A package with
    `publishConfig.registry` (an https address) is asked about at that
    registry only.
*   **Go.** No request is made for an unknown Go program. Its module path may
    name a private repository. The `adopt hint` is shown only for a module on
    github.com, and nothing is asked about it; a module on any other host
    gets no hint.
*   **The catalog.** Requests still go only to the addresses entries name,
    and carry public names. A private registry named in a user's own entry
    receives only that entry's package.

### mise in practice

*   **Identified before it is run.** `mise ls` and `mise outdated` are run
    only when the catalog identifies the mise file by `mise.jdx.dev` inside
    it. A file named `mise` without that text gets no rows of its tools; its
    shims are listed as "managed by mise".
*   **One call for all latest versions.** `mise outdated --global --json`
    reads every tool in one call, with a 30-second limit. It keeps to the
    version the config asks for: a tool pinned to `3` is compared with the
    newest 3.x. A tool mise does not list is at the newest its config allows.
    When the call fails, no tool is called current; each says "not checked"
    with the reason.
*   **Removal that asks nothing.** `mise unuse --global --no-prune <tool>`
    takes the tool out of the global config without prompting. muster then
    runs `mise uninstall --all <tool>`, which deletes every installed version
    and the shim. Without the second command mise keeps the files and prunes
    them only later.
*   **GitHub's rate limit.** Without a token, GitHub allows 60 API requests
    an hour from one address, and a VPN or shared address often uses them
    up. When mise reports a 403 or a rate limit, muster's reason and its
    adoption failure name the fix: `export GITHUB_TOKEN="$(gh auth token)"`.
*   **Shims not on PATH.** When mise has global tools and neither its shims
    folder nor a tool folder from `mise activate` is on PATH, a note
    (`mise-shims-not-on-path`) says so with the line to add.

### The adoption protocol

The plan (`adopt::plan_with`) takes the manager the user named (`--to`, or
the choice on the screen), or the first the row offers. It refuses `--to
winget` on Linux ("winget is only available on Windows.") and explains a
manager the row does not offer: the catalog names no id for it, or it is not
on PATH. It checks, before it is shown:

*   The row is still a hand copy in the home folder, and is not held.
*   The version asked for is `latest` or plain numbers such as `3` or
    `3.14.0`. For winget a version other than `latest` becomes
    `--version <version>`, which winget matches exactly.
*   **For mise, its shims folder is on PATH.** Otherwise the plan is blocked
    with the line to add: once the hand copy is moved, the command would not
    be found. winget has no such folder, and the plan asks for none.
*   The hand copy's folder can be written.
*   **Version warnings.** For `latest`, when the newest release crosses a
    major version, a warning gives the command that stays on the current one
    (`muster adopt helm --version 3`; for winget, which installs exact
    versions only, `--to mise --version 3` when the entry has a mise tool).
    When the published version is older than the hand copy, a warning says
    the manager would install the older one.
*   For winget chosen by default while mise is offered too, a last line names
    the other way: `muster adopt <id> --to mise`.
*   A running copy is named, with its process numbers.

Then, each step only after the one before it worked (`adopt::carry_out`):

1.  `mise use --global <tool>@<version>` or `winget install --id <id>
    --exact` installs the program. On a failure the hand copy is not touched,
    and the last lines of the output are shown. The GitHub token tip is
    mise's only. winget runs on the plain terminal (`Plan::asks_nothing` is
    false), so the Windows administrator prompt (UAC), winget's source
    agreement and its progress are seen; declining UAC is a failure like any
    other.
2.  muster finds the manager's new copy and starts it **by its full path**,
    with the catalog's version arguments and a 10-second limit. By full path,
    so that PATH cannot run the hand copy instead. For mise it is the shim.
    For winget (`winget::find_new_copy`), any file other than the hand copy,
    in this order: winget's `Links` folder; a folder of its `Packages` folder
    whose name holds the id, up to three levels down; a folder on PATH; a
    folder directly inside Program Files, Program Files (x86), the local
    application data folder or its `Programs` folder, or its `bin`. The last
    two only when the catalog confirms the file, so another program of the
    same name is never started. When there is no copy, or it does not start,
    the hand copy is not touched and the message gives the manager's undo
    command.
3.  The hand copy goes to the restore folder (`restore::move_aside`). A link
    inside the home folder to a file inside it is moved as a link, never
    followed; the file it leads to stays. If the move fails, the half-made
    restore entry is removed.
4.  muster reads the rows again, logs the action, and names the undo:
    `muster restore <entry>`, then `mise unuse --global <tool>` or
    `winget uninstall --id <id> --exact`. An installer that added a folder to
    PATH changed it for new terminals only; when the new row is not found,
    muster says where winget put the program and to open a new terminal. On
    Linux it adds `hash -r`, because a running shell may still remember the
    old path.

### Choosing a manager

On Windows a program can be offered to both winget and mise. Its row then
has two `adopt` actions, winget first; JSON format 1 is unchanged. winget is
the default, as the manager that comes with Windows; mise is the choice for
a user-scope install with no administrator prompt, or for staying on a major
version.

*   **Command line.** `muster adopt <id> --to winget` or `--to mise`. Without
    `--to`, the first action is planned.
*   **Screen.** `a` on a row with two or more adoptions opens a chooser
    (`Overlay::Choose`): one plan for each manager, with its command and a
    muted "(blocked: ...)" when it cannot run here. A number picks one: a
    blocked plan opens a notice with the reason, any other the confirmation.
    Esc, `q` or `n` close it and change nothing. The chooser is a solid
    panel: it is a choice, and the confirmation after it is the dashed gate.
    With one adoption, `a` goes straight to the confirmation, as before.
*   **The record.** The detail of the row lists every adoption under
    "Adopt", with the key `(a)` on the first.

### Files in a manager's folder

A single file with no update command of its own, identified by the
catalog, in a folder of a `[[manager]]` entry is that manager's
(`classify::identified_item` asks `manager_of` before it calls the file a
hand copy or a system-wide install). It is not moved aside or adopted. For
winget's `Links` and `Packages` folders and an entry with a `winget` id, its
actions are `winget upgrade --id <id> --exact` and
`winget uninstall --id <id> --exact`, on the terminal, or a hint when winget
is not on PATH. Any other manager's file (scoop, chocolatey, Homebrew) gets
no action, as before for files the catalog did not identify. After a
portable winget adoption the new row is therefore winget's, and offers no
adoption.

### Latest versions of rows that winget updates

A row whose update is a runnable `winget upgrade --id <id> --exact` (a file
in winget's folders, or a system-wide install, with winget on PATH) is
compared with what winget can install, not with the publisher's releases.
A publisher's release can reach GitHub days before winget's source has it;
the row would then show an update, and `winget upgrade` would end with
`0x8A15002B` (APPINSTALLER_CLI_ERROR_UPDATE_NOT_APPLICABLE).

*   `classify` queues `LatestJobKind::Winget` for such a row in place of the
    catalog's `latest` (`winget::upgrade_target` decides). Without winget on
    PATH the update is a hint, and the catalog's source is read as before.
*   `winget::check_latest` runs
    `winget show --id <id> --exact --versions --accept-source-agreements --disable-interactivity`
    (20 seconds at most) and takes the first line after the line of dashes,
    so the translated heading does not matter. The source of the version is
    `winget`. A failed or unreadable answer is "cannot tell"; a run that
    could not start or timed out is "not checked". With `--offline` winget
    is not asked.
*   When `winget upgrade` still ends with `0x8A15002B`, the result says
    "winget has no newer version published for this package yet." in place
    of the exit code.

### Holds

*   Holds are kept in `holds.toml` in muster's settings folder, by row id.
    A hold stays when its row is gone, so it can still be released.
*   A held row keeps its status word; the screen shows it as plain text and
    the summary counts it as not needing the user.
*   `muster update` and `u` refuse a held row with the reason and the
    command that releases it. `muster adopt` refuses it too.
*   When `holds.toml` cannot be read, no row is held and a note
    (`holds-unreadable`) says why.
*   JSON format 1 gains the item field `held` and the summary field `held`.
    Both are left out when nothing is held, so the output of a machine with
    no holds is the same as before.

## Alternatives Considered

### Alternative A: Grow the catalog

Write an entry for every program people use.

*   **Why not:** no one can check hundreds of thousands of programs, and an
    unchecked entry breaks the safety rule. An entry would also repeat what a
    manager already records, and could disagree with it.

### Alternative B: Download releases directly

muster could fetch a hand-copied program's release from its publisher, as it
does for itself.

*   **Why not:** every program would need a download address, an archive
    layout and a checksum address in the catalog. mise already knows these
    for thousands of programs, and updates them afterwards.

### Alternative C: Look up unknown Go modules

Ask GitHub or the Go module proxy about the module of an unknown Go program,
to show its latest version.

*   **Why not:** the module path may name a private repository, and asking
    about it tells a public server that it exists. The `adopt hint` gives the
    user the same reach without a request.

### Alternative D: Remove a mise tool with `mise unuse --global` alone

*   **Why not:** without `--no-prune`, `mise unuse` may stop to ask a
    question, and a command muster runs inside its screen has no one to
    answer it. The installed versions it leaves are cleared only by a later
    prune, after mise's retention time (24 hours by default), so the files
    stay on disk. `--no-prune` followed by `mise uninstall --all <tool>`
    asks nothing and removes exactly the tool that was removed.

## Verification

### Tests

All tests use `FakeSystem` (`src/system/fake.rs`): a made-up machine with its
own files, links, environment, programs and web answers. No test touches the
real machine or the network. There are 314 tests, run on Windows and in WSL.
The ones for this design:

*   `tests/managers.rs`: claims by mise, npm, uv and cargo on both systems;
    SDKMAN's Java with its companions and Gradle, the exact-build update run
    and read again through the moved link, offline Java kept to a hint, and
    a missing init script; nvm's Node.js with `npm`, `npx` and `corepack`,
    global packages kept by npm, `lts/*` and a pinned default, the update
    with PATH moved to the new folder, and nvm-windows' `nvm use`; rustup's
    proxies as one row on Linux and Windows, a pinned toolchain, and crates
    of `cargo install` kept by cargo;
    mise shims kept as separate rows; a mise the catalog does not identify
    never run; a package checked at its own registry, and a private one not
    asked about; a failed `mise outdated` never making a tool current; the
    shims-not-on-PATH note; the JSON keeping its old shape.
*   `tests/adopt.rs`: the offered command; the full adoption; links into and
    out of the home folder; no mise, no shims on PATH, no verified tool and a
    held row each refused; a failing mise and a shim that does not start each
    leaving the hand copy in place; the major-version and older-version
    warnings; `--version`; the token tip; `a` in the screen. For winget: the
    offered command and plan; adoption through a link, a package folder and
    Program Files, with and without the folder on PATH; a failing winget, a
    missing copy and a copy that does not start each leaving the hand copy
    in place, with no token tip; both managers offered, `--to` on both
    systems; the row in winget's folders afterwards.
*   `tests/gobuild.rs`: build information read from made-up Linux and
    Windows programs, a block across two reads, damaged blocks, a program
    outside the home folder not read, and an unknown Go program never run or
    looked up.
*   `tests/holds.rs`: hold, unhold, holds; a refused update; a held row
    quiet in the table and the screen; an unreadable `holds.toml`; JSON with
    and without holds.
*   `src/managers/npm.rs`: the package of a path, the package folder on both
    systems, `package.json` reading, and npm's commands and hint.
*   `tests/golden/`: the full JSON of both made-up machines, unchanged in
    format.

### Live checks to repeat for each release

*   On Windows and in WSL, with a test home folder: a mise tool, an npm
    package, a `uv tool` tool and a `cargo install` crate each show their
    versions, update and remove.
*   In WSL: SDKMAN's Java and Gradle, nvm's Node.js and rustup's Rust show
    their versions and channels; `muster update` of each runs the command
    shown.
*   `muster adopt` of a hand copy, then `muster restore` and `mise unuse`.
*   On Windows, `muster adopt helm` through winget (a portable package) and
    `muster adopt pandoc` (an installer in Program Files, with UAC), then
    `muster restore` and `winget uninstall`. The chooser in the screen with
    both winget and mise on PATH.
*   A Go program built from a public module shows its build information and
    the `adopt hint`.
*   `muster hold`, then `muster update` refused, then `muster unhold`.
*   `--wsl` on Windows shows the WSL rows of the same.

## Left open

*   **More adapters.** pipx, Homebrew and scoop are passive today, and
    winget acts only on files in its own folders and system-wide installs
    with a catalog id; muster reads none of its records. Each would answer
    the same questions as the seven adapters.
*   **More adopters.** winget and mise take over hand copies. The `Adopter`
    trait and `AdopterKind` are the place for another.
*   **Adopting an unknown Go program.** The `adopt hint` names a mise line
    but muster does not run it, because the tool would be guessed from the
    file's build information rather than named by the catalog.

--------------------------------------------------------------------------------

<!-- Provenance: Indicates initial structural drafting via EGM. -->

*Drafted with EGM*
