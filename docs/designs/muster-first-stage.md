# muster: item model and first stage (agent CLIs and hand-installed programs)

*   **Author:** Mriganka
*   **Status:** Proposed
*   **Date:** 2026-12-03

--------------------------------------------------------------------------------

## Overview

muster is a terminal tool that shows what is installed on a machine, what has an
update, and lets the user update or remove it. It reads what already exists.
Nothing has to be installed through it.

This document covers two things:

1.  **The parts every later stage reuses:** what an item is, the status words,
    the safety rule, the catalog file, and the output forms.
2.  **The first stage:** agent CLIs (claude, codex, pi and others) and
    hand-installed programs, on Windows and on Linux (WSL first).

Skills and plugins are the second stage. System packages (apt, npm, winget) are
the third. Each gets its own design document. The concept, the research and the
edge cases behind this document are in `../../concepts_brief.md`.

## The Problem

A person who works in the terminal with coding agents keeps many programs that
each update in a different way. Some update themselves (claude). Some say an
update is waiting (pi). Some say nothing. No single place shows all of them.

Measured on the owner's two systems on 2026-12-03: of eight agent CLIs, five
were behind their latest version and nothing had told the owner. The eight are
installed in five different ways: a single file, an npm global package, the
agent's own managed folder, the agent's own installer, and a git checkout.

No existing open-source terminal tool covers agent CLIs, hand-installed
programs, skills and packages together on Windows and Linux. Each covers one
group, and most require that items be installed through them.

Three facts make a simple list wrong:

*   **The same name can run different programs.** In WSL, `pi` resolves to one
    file in a login shell and to another otherwise. `codex` in WSL resolves to
    the Windows copy and fails.
*   **"Latest" depends on the publisher's channel.** claude publishes "latest"
    and "stable" with different versions.
*   **Many files on PATH are not programs muster knows.** The owner's own
    scripts, company-managed links and leftovers from updaters sit beside real
    programs.

## Goals

*   **One list.** Every agent CLI named in the catalog and present on the
    machine appears with: name, full path, how it is installed, installed
    version, latest version, status, and what manages it. Test: all eight of the
    owner's agents appear on the right system with the version each reports.
*   **Statuses that do not overclaim.** A row says "current" only when both the
    installed and the latest version were read and compared. Otherwise it says
    "update available", "not checked" or "cannot tell", with the reason. The
    summary line never says everything is current while any row is unchecked.
*   **Every program on PATH is accounted for.** Each executable in the
    user's own PATH folders is placed in one group: identified by the catalog,
    managed by something else (named), the user's own script, a leftover, or
    unknown. A file that is not identified is listed and is never run.
*   **Update through the item's own command.** Where an item has an update
    command (the agent's updater, or npm), muster shows the exact command, runs
    it after the user confirms, reads the version again and reports the result.
    For a hand-installed program with no updater it shows the link or command
    and stops.
*   **Remove under the same rule.** Where the item's manager has a remove
    command, muster shows it and runs it after confirmation. A hand-copied
    program that the catalog identifies is moved to a muster folder from which
    it can be restored. It is not deleted. A leftover of an update is the one
    exception: it is deleted, after the same confirmation (added 2026-12-10).
*   **Two systems.** One executable for Windows (PowerShell) and one for Linux
    (bash), with nothing else to install. From Windows, an option adds the WSL
    rows, read through a login shell.
*   **Machine-readable output.** Every view is also available as JSON, in a
    format that carries a version number.
*   **A catalog that is data.** Adding an agent or a program means adding an
    entry to a file. No program change is needed. A user can add entries of
    their own.
*   **Fast enough to use on demand.** Rows appear within 1 second. A version
    that needs a program to be run, and every latest version, fills in as it
    arrives. Checks run at the same time as each other. A latest-version check
    that takes longer than 10 seconds ends as "not checked".
*   **The Jig workbench look.** The palette in `docs/design-reference.md`, with
    fallbacks for terminals limited to 16 or 256 colours and for light
    backgrounds. Plain text when the output is not a terminal.

## Non-Goals

*   **Skills and plugins.** Second stage, separate document.
*   **Package inventories (apt, npm, winget).** Third stage. In this stage npm
    is used only as the update path for agents installed with it.
*   **Installing new things, or switching how a program is installed.** The
    switch idea is recorded in the brief for the packages stage.
*   **Background checks and notifications.** muster is run when the user wants
    to look.
*   **Acting without confirmation.** No update or removal starts on its own.
*   **Acting on what something else manages.** Company-managed links and
    programs owned by another manager are listed with no actions.
*   **Running unidentified files** to find out what they are.
*   **Asking for administrator or sudo rights.** A command that needs them is
    shown for the user to run.
*   **macOS.** Later.
*   **A signed Windows build or a support promise** in the first release.
*   **A Herdr panel.** It can be built later on the JSON output.

## Open Questions

*   **Latest version of agy.** Answered 2026-12-05: the newest release of
    `google-antigravity/antigravity-cli` on GitHub, tagged with the plain
    version. (hermes reads its latest version the same way from its own
    repository.)
*   **pi's managed install.** Answered 2026-12-05: `pi update --self` updates
    pi and leaves its extensions alone. muster offers that command. It was run
    through muster on a copy of the owner's install and then, with the owner's
    yes, on the install itself (0.99.1 to 1.8.0).
*   **The Jig workbench screens.** Answered 2026-12-05: the screens and the
    workbench's own design notes were seen, and the screen was reworked to
    follow them. See "The screen" and `docs/design-reference.md`.
*   **Removing hand-copied programs in this stage.** Proposed above (moved
    aside, restorable). The owner has not confirmed it.
*   **Licence.** Answered 2026-12-03: MIT.
*   **How muster itself is installed and updated.** Answered 2026-12-08: an
    install script for each system (`install.ps1`, `install.sh`) downloads the
    newest release, checks it against `SHA256SUMS` and puts it in
    `~/.local/bin`. Running the script again updates. muster lists itself and
    reads its latest version from its own releases. There is no setup window:
    muster is one file. Added 2026-12-10: `muster self-update` does the
    update from inside muster, and muster's own row offers it.

## Critical User Journeys (CUJs)

### CUJ 1: See what is behind

*   **Given**: The owner's Windows system. codex 0.166.0 is installed with npm;
    0.173.0 is published. claude is at 2.1.334 on the "latest" channel. agy is
    installed by its own installer.
*   **When**: The owner runs `muster`.
*   **Then**: Rows appear within 1 second with installed versions and paths.
    The latest versions fill in as checks finish. codex shows "update available,
    0.166.0 to 0.173.0, managed by npm". claude shows "current (channel:
    latest)". agy shows its installed version beside the newest release on
    GitHub. The summary counts each status and does not say "all current".

### CUJ 2: Update one item

*   **Given**: The list from CUJ 1.
*   **When**: The owner selects codex and chooses update.
*   **Then**: muster shows `npm install -g @openai/codex@latest` and waits.
    After confirmation it runs the command with its output visible, reads the
    version again and shows the row as current. If the command fails, muster
    shows the exit code and the output, and the row keeps its old state.

### CUJ 3: A file muster does not know

*   **Given**: A program copied by hand into `~/.local/bin`, absent from the
    catalog.
*   **When**: The owner opens the hand-installed view.
*   **Then**: The file is listed as "unknown program" with its path, size and
    date. It has no version and no actions. muster has not run it.

### CUJ 4: Windows and WSL together

*   **Given**: Windows with WSL. In WSL, `codex` resolves to the Windows npm
    copy and fails to start.
*   **When**: The owner runs muster on Windows with the option that adds WSL.
*   **Then**: WSL rows appear beside the Windows rows, each marked with its
    system and full path. The WSL side was read through a login shell, so
    `claude`, `agy` and `pi` are found. The WSL `codex` row says "resolves
    to the Windows copy; does not start here" and offers no update.

### CUJ 5: No network

*   **Given**: The machine is offline.
*   **When**: The owner runs `muster`.
*   **Then**: Installed versions and paths are shown. Every latest version is
    "not checked (offline)". The summary says how many rows were not checked.

### CUJ 6: Output for another program

*   **Given**: Any state.
*   **When**: The owner runs `muster list --json`.
*   **Then**: The same facts are printed as JSON with a format version, and
    nothing else is printed to standard output.

## Technical Plan (Architecture)

### Shape of the program

One Rust program, `muster`, built once for Windows and once for Linux. It has
no async runtime: local reading is done on the main thread, and each
latest-version check runs on its own thread and reports back over a channel.

| Part | What it does |
| --- | --- |
| `catalog` | Loads the built-in catalog and the user's own entries. Checks them. |
| `system` | The only part that touches the machine: reads files and PATH, runs a program, makes a web request. Everything else asks through it, so tests can replace it with recorded facts. |
| `probe` | Finds items: scans PATH, sorts each file into a group, reads installed versions. |
| `latest` | Reads the latest version from the place the catalog names. |
| `model` | The item, its status, its owner and its evidence. |
| `actions` | Builds the update or remove command, shows it, runs it, reads the item again. Keeps the restore folder and the log. |
| `wsl` | On Windows only: asks the muster inside WSL for its list and merges it. |
| `output` | Plain table and JSON. |
| `ui` | The terminal screen (ratatui with crossterm). |

```text
            catalog (built in + user's file)
                     |
 PATH, files --> probe --> items (installed side) ----+
                     |                                |
                     +--> latest (one thread each) ---+--> model --> ui / table / JSON
                                                      |
 wsl.exe --> muster in WSL --> JSON ------------------+
                                                      |
                         actions <-- user confirms <--+
                            |
                  runs the item's own command, then probe reads the item again
```

### The item model

Every row is one item. Later stages (skills, packages) add kinds; they do not
change these fields.

| Field | Meaning |
| --- | --- |
| `id` | System, kind, catalog id and real path joined. Stable between runs. |
| `kind` | `agent`, `program`, `script`, `leftover`, `unknown`. Later: `skill`, `plugin`, `package`. |
| `name` | The catalog's name, or the file name when there is no catalog entry. |
| `system` | `windows` or `linux`, with the WSL distribution name when read through WSL. |
| `paths` | The path found on PATH and the real file after following links. |
| `install` | How it is installed: single file, npm global, the agent's own folder, git checkout. |
| `owner` | What manages it. Exactly one of: itself (own updater), npm, another manager (named), the user (own script), nobody (hand-copied), unknown. |
| `installed` | The installed version, or why it could not be read. |
| `latest` | The latest version and its channel, or why it could not be read. |
| `status` | One status word (below). |
| `evidence` | Each fact with how muster learned it. |
| `actions` | What muster offers for this row: update, remove, or nothing, each with its exact command. |

**Two rules keep rows from doubling.** A file belongs to exactly one item. An
item has exactly one owner. When the packages stage lists npm globals, the
`@openai/codex` package will point to the codex agent row. It will not become a
second row with its own update.

**Status words.**

| Status | When |
| --- | --- |
| `current` | Installed and latest were both read and are the same. |
| `update available` | Both were read and differ, and the installed one is not newer. |
| `not checked` | muster did not finish a check: offline, timed out, or checks were turned off. |
| `cannot tell` | The check ran but the facts do not decide it: no published latest, a version that cannot be read, or an installed version newer than the published one. |
| `broken` | The name resolves to something that cannot run here. |
| `no version` | Scripts, leftovers and unknown files. Nothing to compare. |

Each status carries a reason in plain words. The summary line counts every
status. It says "all current" only when every versioned row is `current`.

**Versions are compared, not sorted.** muster takes the version the publisher
names as latest on the user's channel. It does not look for the highest number.
(One agent's "latest" tag is a release candidate while its "alpha" tag is
numbered higher.)

**Evidence.** Each fact records its source: "read from
`.../package.json`", "ran `claude --version`", "from
`registry.npmjs.org`". The detail pane and the JSON both show it, so a wrong
row can be traced.

### Identifying a program

This is the safety rule in practice. A file is **identified** only when its
name matches a catalog entry **and** one more sign matches:

| Sign | Example |
| --- | --- |
| It sits where the program's own installer puts it | `~/.local/bin/claude` |
| A package manager's records name it | `<npm prefix>/node_modules/@openai/codex/package.json` |
| It is a link into a folder with a known pattern | `~/.local/share/claude/versions/<version>` |
| A text the catalog names is found inside the file | A Go program's module path |

*   **Name only:** the row says "likely X, not confirmed". It has no version and
    no actions, and the detail pane says which sign would confirm it.
*   **Identified:** muster may run that file with the fixed arguments the
    catalog gives (for example `--version`), with no shell, no input, a
    5-second limit and a cap on the output it keeps.
*   **Anything else is never run.**

Looking for a text inside a large file takes time. In this stage it is done on
every run. A remembered result is added only if this proves slow.

### Finding items

muster reads the PATH it was started with. That is the PATH of the user's own
shell, so it sees what the user sees.

1.  **List the folders.** A folder that does not exist, or appears twice, is
    reported and skipped.
2.  **Leave system folders alone.** Folders owned by the operating system
    (`C:\Windows\...`, `/usr/bin`, `/bin`) are counted and not listed. On
    Linux, folders that belong to Windows (`/mnt/c/...`) are not Linux items.
3.  **List the executables** in the remaining folders: by file extension on
    Windows, by the executable permission on Linux.
4.  **Follow links** and keep both paths.
5.  **Mark shadowing.** When a name appears in more than one folder, the first
    is "active" and the others are "shadowed".
6.  **Sort each file into a group**, first match wins:
    1.  Identified by the catalog: an `agent` or `program` row.
    2.  Inside a folder that belongs to a manager the catalog lists (npm, nvm,
        winget links, Windows app aliases, proto, scoop, chocolatey, mise, cargo,
        go, pipx, uv, bun, snap): "managed by X", no actions.
    3.  A link that leads outside the user's home folder: "managed elsewhere",
        no actions.
    4.  A text script that no manager put there: `script`, the user's own.
    5.  A file whose name fits a leftover pattern of an identified item (for
        example `agy.<number>.old`): `leftover` of that item.
    6.  Otherwise `unknown`.

When a catalog command's first match on PATH is a Windows file seen from Linux,
muster adds a `broken` row that says so.

### Reading the installed version

In this order, stopping at the first that works:

1.  **From a file**, without running anything: the `package.json` of an npm
    global, pi's `current-version` file, the version in the name of the file
    that claude's link points to.
2.  **By running the identified program** with the catalog's arguments and
    matching the catalog's pattern against the output. Output that does not
    match gives `cannot tell`.

### Reading the latest version

The catalog names one source per item:

| Source | How it is read | Checked on |
| --- | --- | --- |
| npm tag | `https://registry.npmjs.org/-/package/<name>/dist-tags`, then the tag (default "latest") | 2026-12-03 |
| Plain text | A web address that returns only the version, for example claude's `.../claude-code-releases/<channel>` | 2026-12-03 |
| GitHub release | `https://github.com/<owner>/<repo>/releases/latest` redirects to the newest tag. No API request, so no hourly limit | 2026-12-03 |
| None | The row is `cannot tell` and shows the item's own update command | |

*   **Channel.** Where an agent has channels, the catalog says which settings
    file and key hold the user's choice. The row shows the channel beside the
    version.
*   **Web requests** use the operating system's certificate store and proxy
    settings (the `ureq` library with its `platform-verifier` and
    `win-system-proxy` features), so they work behind a company proxy.
*   **Limits.** All checks start together. Each has 10 seconds.
*   **No cache** in this stage. A dozen small requests finish in about a second.

### Actions

*   **Update.** The catalog gives each install kind its update: the item's own
    command (`claude update`, `agy update`), or npm (`npm install -g
    <package>@<tag>`). For npm, muster first checks that the `npm` on PATH owns
    the folder the item is in. If it does not, muster shows the command and does
    not run it.
*   **muster's own update.** muster's row has the command `muster
    self-update`. It reads the tag of the newest release, downloads that
    release's file for this system, checks it against the release's
    `SHA256SUMS`, and runs the new file once to see that it answers as
    muster. Only then does it replace its own file. On Linux that is one
    rename. On Windows a running program cannot be replaced, so the old file
    is first renamed to `muster.exe.old`; the next start of muster removes
    it. A failure before the swap removes the downloaded file and changes
    nothing. A muster older than 0.1.3 has no such command; for its row
    muster names the install page instead.
*   **Before running.** The confirmation shows the full command, the full path
    of the program that will run, and what it will change. If a process is
    running from the item's file, muster says so first: on Windows a running
    program cannot be replaced.
*   **Running.** npm, muster's own update and a move by muster ask the user
    nothing. For these the screen stays open and shows the command, a bar
    that moves and a clock. muster keeps the command's output and shows its
    last lines when the command fails. No key ends muster while the action
    runs, and a command that has not ended after 30 minutes is stopped.
    Another item's own update command may ask a question, so for it muster
    leaves its screen and runs the command attached to the terminal, then
    returns. Either way muster reads the item
    again afterwards. The new state comes from that reading, not from the
    exit code alone. `muster update` and `muster remove` on the command line
    always run attached.
*   **Remove.** Through the manager's command where there is one (`npm
    uninstall -g`). An identified hand-copied program is moved to muster's
    restore folder with a note of where it came from. Settings folders are left
    in place and named in the result.
*   **Removing a leftover.** A leftover of an update is deleted, not moved:
    in the restore folder an old copy would free no space. muster offers
    this only for a plain file in the user's home folder that lies beside an
    identified item and whose name fits a leftover pattern of that item. The
    question says that the file cannot be put back. The item itself is not
    touched. On Windows a leftover that a running program still uses cannot
    be deleted: muster names the process and stops. On Linux it is deleted
    with a warning, and the space is freed when that program ends.
*   **Restore.** `muster restore` lists what was moved and puts one back.
*   **Log.** Every action is added to a log file: time, command, exit code.
*   **No extra rights.** If the user cannot write to the folder, muster shows
    the command and stops. A program that is installed for all users on
    Windows and has no update command of its own gets the winget command,
    when its catalog entry names its winget id (GitHub CLI: `winget upgrade
    --id GitHub.cli --exact`). muster shows that command and does not run
    it: winget would bring up the Windows administrator prompt.
*   **No action** is offered for rows that are not identified, are managed by
    something else, or are `broken`.

### Windows and WSL together

*   The Windows program runs `muster list --json` inside WSL through the user's
    login shell, because a plain shell there does not see `~/.local/bin` or
    nvm (measured).
*   A login shell can print its own text first. muster inside WSL prints a
    marker line before the JSON, and the Windows side reads from the marker.
*   If muster is not installed inside WSL, one row says so and shows how to
    install it.
*   **WSL rows are read-only from Windows in this stage.** To act on them, run
    muster inside WSL.

### The catalog

*   **Format:** TOML, with a `format` number at the top.
*   **Where it lives:** the built-in catalog is compiled into the program. The
    user's own entries are files in muster's settings folder; an entry with the
    same `id` replaces the built-in one.
*   **No fetching in the first release.** A catalog can make muster run
    commands, so it does not arrive over the network. A new catalog comes with
    a new muster.
*   **What an entry may run:** only the item's own file with fixed arguments,
    or a manager's update in a fixed form. An entry cannot name another program
    or a shell line.

```toml
format = 1

[[agent]]
id = "codex"
name = "Codex CLI"
commands = ["codex"]

  [[agent.install]]
  kind = "npm"
  package = "@openai/codex"

  [agent.latest]
  source = "npm"
  package = "@openai/codex"

[[agent]]
id = "claude"
name = "Claude Code"
commands = ["claude"]

  [[agent.install]]
  kind = "file"
  system = "linux"
  path = "~/.local/bin/claude"
  link_into = "~/.local/share/claude/versions/{version}"
  update = ["update"]

  [[agent.install]]
  kind = "file"
  system = "windows"
  path = "~/.local/bin/claude.exe"
  version_args = ["--version"]
  version_pattern = '^(\S+) \(Claude Code\)'
  update = ["update"]

  [agent.latest]
  source = "text"
  url = "https://downloads.claude.ai/claude-code-releases/{channel}"
  channel_file = "~/.claude/settings.json"
  channel_key = "autoUpdatesChannel"
  channel_default = "latest"
```

The first catalog holds the eight agents measured on the owner's systems, the
hand-installed programs found there, and the list of managers' folders.

### Commands and output

| Command | What it does |
| --- | --- |
| `muster` | Opens the screen. When the output is not a terminal, behaves as `muster list`. |
| `muster list` | Prints the table. `--json`, `--wsl`, `--offline`, `--kind agents` or `programs`. |
| `muster update <id>` | Shows the command, asks, runs it. |
| `muster remove <id>` | The same for removal. |
| `muster restore` | Lists what was moved aside; restores one. |
| `muster catalog` | Shows where the catalog files are and checks them. |

*   **JSON:** one object with `format`, `system`, `items` and `notes`. Each
    item carries the fields of the item model.
*   **Exit code:** 0 unless muster itself failed. Finding updates is not a
    failure.

### The screen

The layout follows the Jig workbench screens. Its parts:

*   **A list** of rows, grouped by kind, with name, system, installed, latest
    and status. Each group has a label in capitals with its count.
*   **A record** of the selected row: paths, owner, the exact command of each
    action, and the evidence. It has the row's name on a lime tab. The
    evidence is a line with a node for each fact. A reading that stopped is a
    bar across that line.
*   **A sidebar** in a window of 132 columns or more: each group with its
    count and, under it, how many of its rows need the user. With two systems
    on the screen it also counts the rows of each.
*   **A status bar**: a square and a word for the state of the reading
    ("Reading", "Ready", "Offline"), the count of each status, the number of
    notes and muster's version. Under it, the keys.
*   **A confirmation** that shows the full command before anything runs. Its
    box has a dashed amber edge, the mark of something that waits.
*   **A running panel** while npm or a move runs: the command, a track with
    an amber run that moves from side to side, and the time so far. When the
    action ends, the panel gives the result and how long it took.

The record is under the list. In a window of 192 columns or more it is beside
the list. In a window too short for both, the list stays and enter opens the
record.

Three rules of the workbench decide the colours:

*   **Normal states are quiet.** "current" and "no version" are plain text.
    Only a row that needs the user is amber, and only a row that fails is
    coral.
*   **Lime marks the open row** and nothing else: its mark in the list, its tab
    and the rule under the tab. A key or a status is never lime.
*   **A solid edge means present and a dashed edge means waiting.** The
    confirmation, a reading still to come and an empty list are dashed.

Colours come from `docs/design-reference.md`. muster uses 24-bit colour where
the terminal has it, falls back to 256 or 16 colours, and prints no colour when
`NO_COLOR` is set or the output is not a terminal. With no colour the open row
is marked with `>` and reverse video.

### Where muster keeps its files

| What | Windows | Linux |
| --- | --- | --- |
| User's catalog entries, settings | `%AppData%\muster\` | `~/.config/muster/` |
| Restore folder, log | `%LocalAppData%\muster\` | `~/.local/share/muster/` |

## Alternatives Considered

### Alternative A: Combine existing tools

Use topgrade for updates, asm or skillshare for skills, a package viewer for
packages, and an agent manager for agent CLIs.

*   **Pros**: Nothing to build. Each tool is maintained by someone else.
*   **Cons**: No single list. None reports the status of hand-installed
    programs. Several need Node or Python. The agent catalogs looked at had
    stale entries. topgrade updates without first showing what is behind.
*   **Reason for Rejection**: The need is one place to look, on both systems,
    for items installed in any way.

### Alternative B: A manager that owns the installs

Install every agent and program through muster, as skillshare, asm and mise do
for their items.

*   **Pros**: muster would know exactly what it installed. No identification
    problem. Updating and removing become simple.
*   **Cons**: Everything already on the machine must be reinstalled. Programs
    that update themselves (claude, agy) would disagree with muster's records.
*   **Reason for Rejection**: The owner's first requirement is that nothing has
    to be installed through the tool.

### Alternative C: Run `--version` on everything found on PATH

Match by name only, run each file, and read what it prints.

*   **Pros**: Simple. Finds a version for more files.
*   **Cons**: Runs files nobody has identified. A name can belong to two
    unrelated programs. Slow with many files.
*   **Reason for Rejection**: The accepted safety rule: an unidentified file is
    never run.

### Alternative D: Go instead of Rust

*   **Pros**: Building for both systems from one machine takes one command. Its
    git library can read repository history without an installed git, which the
    skills stage would use.
*   **Cons**: That ability is only in a beta of the library. The owner prefers
    Rust and the screen library yazi uses.
*   **Reason for Rejection**: With an installed git accepted as a requirement
    for the skills check, Go's advantage no longer applies.

### Alternative E: Node.js or shell scripts

Write muster in TypeScript, or as one PowerShell script and one bash script.

*   **Pros**: Fast to write. No build step for the scripts.
*   **Cons**: A Node program depends on the Node install it is meant to report
    on; in WSL that install changes with nvm. Two scripts mean two programs with
    no shared model and no shared tests.
*   **Reason for Rejection**: The goal of one program per system with nothing
    else to install.

### Alternative F: Read latest versions from the GitHub API or a hosted index

*   **Pros**: More detail, such as release notes and download files. A hosted
    index could cover programs with no public version address.
*   **Cons**: The API allows 60 requests an hour without a token. A token must
    be stored and protected. A hosted index is a service to run and a new party
    to trust.
*   **Reason for Rejection**: npm tags, plain-text addresses and the release
    redirect cover six of the eight agents with no limit and no token.

### Alternative G: A catalog fetched from the network

*   **Pros**: A new agent can be supported without a new muster. Others can
    contribute entries.
*   **Cons**: A catalog entry decides which commands muster runs. Fetching it
    makes the network a way to run commands on the user's machine.
*   **Reason for Rejection**: Too much risk for the first release. It can
    return later with signed catalogs.

### Alternative H: Read WSL from Windows without a muster inside WSL

The Windows program would send shell commands through `wsl.exe` and read the
answers.

*   **Pros**: One install instead of two.
*   **Cons**: The Linux logic would exist twice, once as Rust and once as shell
    text. Quoting through `wsl.exe` is error-prone. The PATH problem remains.
*   **Reason for Rejection**: The owner accepted one install per system, and
    the Linux program already produces the JSON.

### Alternative I: Delete on remove

*   **Pros**: Simpler. Frees disk space at once.
*   **Cons**: A wrong identification cannot be undone.
*   **Reason for Rejection**: Moving the file aside costs little and makes the
    worst case recoverable.
*   **Changed on 2026-12-10 for leftovers only**: a leftover of an update is
    deleted; see "Actions". An identified program is still moved aside.

--------------------------------------------------------------------------------

## Non-Functional Requirements

*   **What muster runs.** Only identified files, with fixed arguments from the
    catalog, with no shell. Update and remove commands run only after the user
    confirms the exact command.
*   **What leaves the machine.** Requests to the addresses the catalog names,
    carrying public package names. No paths, no user name, no list of what is
    installed, no usage reporting. A user's own entry for a private package
    names its own address; muster does not send that name to the public npm
    registry.
*   **Unsigned Windows build.** The first release is not signed. Windows may
    warn before running it, and a company machine may block it.
*   **Undo.** muster can restore a program it moved aside. It cannot undo an
    update: the item's own updater or manager decides that.
*   **Formats.** The JSON output and the catalog each carry a `format` number.
    muster refuses a catalog file with a newer number and says why.
*   **Speed.** As stated in Goals. The time taken to read a text inside large
    files is measured on the owner's systems before anything is added to speed
    it up.

--------------------------------------------------------------------------------

### Additional Resources

*   `../../concepts_brief.md`: the concept, the review by six reviewers, the edge
    cases and the measured facts.
*   `../design-reference.md`: the Jig workbench colours.
*   `../skills-problems.md`: the owner's notes for the skills stage.

### Future Improvements

*   **Act on WSL rows from Windows.**
*   **Switch how a program is installed** (for example from npm to winget),
    with the guards recorded in the brief.
*   **Signed catalogs delivered over the network.**
*   **Release notes** beside an available update.
*   **macOS.**
*   **A Herdr panel** built on the JSON output.
*   **Three parts left out until an item needs them:** a git-tags source for
    latest versions, a Windows version-details sign for identifying a program,
    and remembered identifications if scanning proves slow.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

### Setup before the first build

*   **Rust:** stable 1.100.1, installed with rustup on both systems. The
    version is fixed in `rust-toolchain.toml`.
*   **Windows:** Rust's standard Windows toolchain needs the Microsoft C++
    Build Tools (several GB).
*   **WSL:** the `x86_64-unknown-linux-musl` target and the `musl-tools`
    package (`sudo apt install musl-tools`, run by the owner). The musl build
    is one file that does not depend on the system's C library.
*   **Git:** `git init` in the project folder. Nothing is pushed until the
    owner asks.

### Libraries (versions read from crates.io on 2026-12-03)

| Library | Version | Used for |
| --- | --- | --- |
| `ratatui` | 0.30.2 | The screen |
| `crossterm` | 0.29 | Terminal input and colours (the version ratatui 0.30 uses) |
| `ureq` | 3.5.2, features `rustls`, `platform-verifier`, `win-system-proxy` | Web requests with the system's certificates and proxy |
| `serde`, `serde_json` | 1.0.229, 1.0.154 | JSON output, npm answers |
| `toml` | 1.2.3 | The catalog |
| `semver` | 1.0.28 | Deciding whether the installed version is newer than the published one |
| `clap` | 4.6.10 | Command-line arguments and help |
| `sysinfo` | 0.40.5 | Finding a process that runs from an item's file |
| `memchr` | 2.8.3 | Finding a text inside a file |
| `tempfile` | 3.27.0, tests only | Temporary folders |

### Build order

Each step ends with something that can be run and checked.

1.  **Model, catalog, system layer.** `muster catalog` checks the built-in
    catalog.
2.  **Probe.** `muster list --offline` shows every item with its group, owner
    and installed version.
3.  **Latest versions and statuses.** `muster list` and `muster list --json`
    are complete. The read-only tool is usable from here.
4.  **Actions.** `muster update`, `muster remove`, `muster restore`.
5.  **WSL.** `muster list --wsl` on Windows.
6.  **Screen.** `muster` with no arguments, after the Jig workbench screens
    have been seen.
7.  **Release.** Built programs attached to a GitHub release.

### Target Files to Create/Modify

#### 1. `Cargo.toml` (Create)

*   **Type / Scope**: Build configuration.
*   **Proposed Changes**: One package, `muster`, edition 2024, with a library
    and a binary. The libraries above. Release profile: `opt-level = "s"`,
    `lto = true`, `strip = true`, `panic = "abort"`, to keep the file small.
    The `license` field stays unset until the owner chooses one.

#### 2. `Cargo.lock` (Create)

*   **Type / Scope**: Build configuration, written by cargo.
*   **Proposed Changes**: Committed, so every build uses the same library
    versions.

#### 3. `rust-toolchain.toml` (Create)

*   **Type / Scope**: Build configuration.
*   **Proposed Changes**: `channel = "1.100.1"`, components `rustfmt` and
    `clippy`, target `x86_64-unknown-linux-musl`.

#### 4. `.gitignore` (Modify)

*   **Type / Scope**: Repository configuration.
*   **Proposed Changes**: Add `target/`. Keep `docs/private/`.

#### 5. `README.md` (Modify)

*   **Type / Scope**: Documentation.
*   **Proposed Changes**: Replace "Concept. No code yet." with what the first
    stage does, the commands, how to build, and the safety rule in three lines.

#### 6. `catalog/agents.toml` (Create)

*   **Type / Scope**: Built-in catalog data, compiled into the program.
*   **Proposed Changes**: `format = 1` and one `[[agent]]` entry for each of
    claude, codex, pi, droid, agy, hermes, opencode and dsh. Each entry has
    `id`, `name`, `commands`, one `[[agent.install]]` per known way of
    installing it on each system, and one `[agent.latest]`. agy and hermes
    read theirs from GitHub releases. Leftover patterns sit on the install
    they belong to
    (`leftovers = ["agy.*.old"]`).

#### 7. `catalog/programs.toml` (Create)

*   **Type / Scope**: Built-in catalog data.
*   **Proposed Changes**: One `[[program]]` entry for each hand-installed
    program found on the owner's systems that is public (for example gh, helm,
    kubectl, skaffold, fly, yt-dlp, uv, mongosh, pandoc, and since 2026-12-10 Postman CLI). Each has `commands`,
    at least one identifying sign, the version arguments and pattern, and a
    latest source. Programs that are not public are left out; the owner adds
    them in his own catalog file.

#### 8. `catalog/managers.toml` (Create)

*   **Type / Scope**: Built-in catalog data.
*   **Proposed Changes**: One `[[manager]]` entry per manager with `id`,
    `name` and the folder patterns that belong to it on each system: npm, nvm,
    winget links, Windows app aliases, proto, scoop, chocolatey, mise, cargo, go,
    pipx, uv, bun, snap. Also the list of system folders that are counted and
    not listed.

#### 9. `src/main.rs` (Create)

*   **Type / Scope**: Program entry.
*   **Proposed Changes**: Parse arguments, build the real system layer, call the
    command, map errors to a message and exit code 1. With no command: open the
    screen if standard output is a terminal, otherwise run `list`.

#### 10. `src/lib.rs` (Create)

*   **Type / Scope**: Library root.
*   **Proposed Changes**: Declares the modules below so tests can use them.

#### 11. `src/cli.rs` (Create)

*   **Type / Scope**: Command-line definitions.
*   **Proposed Changes**: Commands `list`, `update <id>`, `remove <id>`,
    `restore [<entry>]`, `catalog`. Flags on `list`: `--json`, `--wsl`,
    `--offline`, `--kind <agents|programs>`, and the hidden
    `--marker` used by the Windows side. `--yes` does not exist: every action
    asks.

#### 12. `src/model.rs` (Create)

*   **Type / Scope**: Core types.
*   **Proposed Changes**: `Item`, `Kind`, `Install`, `Owner`,
    `Reading` (a value or a reason), `Latest` (version, channel, source),
    `Status`, `Evidence`, `Action`. One function, `status_of(installed,
    latest)`, holds the whole comparison rule: equal gives `current`; different
    gives `update available` unless both parse as versions and the installed
    one is higher, which gives `cannot tell`. One function builds the summary
    counts.

#### 13. `src/catalog.rs` (Create)

*   **Type / Scope**: Catalog loading.
*   **Proposed Changes**: Types that mirror the TOML. Load the three built-in
    files with `include_str!`, then every `*.toml` in the user's catalog
    folder; a user entry with the same `id` replaces the built-in one. Checks:
    `format` is 1; ids are unique within a file; every install has a sign that
    can identify it; `update` and `version_args` are argument lists, never a
    shell line; every web address is `https`. A file that fails is skipped
    with a message that names the file and the reason.

#### 14. `src/system/mod.rs` (Create)

*   **Type / Scope**: The boundary to the machine.
*   **Proposed Changes**: A trait `System` with: read environment variable,
    list folder, file details (size, change time, kind, link target), read file,
    read a range of a file, run a program (path, arguments, time limit, output
    cap) returning exit code and output, web GET (address, time limit, follow
    redirects or return the redirect address), list running processes with
    their file paths, and the current system kind. Every other module takes
    `&dyn System`.

#### 15. `src/system/real.rs` (Create)

*   **Type / Scope**: The real implementation of `System`.
*   **Proposed Changes**: Uses the standard library, `ureq` and `sysinfo`.
    Programs are started directly, never through a shell, with standard input
    closed.

#### 16. `src/system/fake.rs` (Create)

*   **Type / Scope**: Test implementation of `System`.
*   **Proposed Changes**: Built from a fixture folder (file 33). Any request the
    fixture does not answer fails the test, so a test cannot touch the real
    machine or the network.

#### 17. `src/platform.rs` (Create)

*   **Type / Scope**: Differences between Windows and Linux.
*   **Proposed Changes**: Split PATH; decide whether a file is executable
    (extension list on Windows, permission bit on Linux); expand `~`; the
    settings and data folders of the Technical Plan, computed from
    `APPDATA`, `LOCALAPPDATA`, `XDG_CONFIG_HOME` and `XDG_DATA_HOME`.

#### 18. `src/probe/mod.rs` (Create)

*   **Type / Scope**: Finding items.
*   **Proposed Changes**: Runs the scan, the sorting and the version reading in
    order and returns the items plus notes (missing folders, duplicates).

#### 19. `src/probe/path_scan.rs` (Create)

*   **Type / Scope**: PATH scan.
*   **Proposed Changes**: Steps 1 to 5 of "Finding items": folders, system
    folders, executables, links, shadowing.

#### 20. `src/probe/identify.rs` (Create)

*   **Type / Scope**: Identification.
*   **Proposed Changes**: For a file and the catalog entries that share its
    name, test each sign in the order of the table in "Identifying a program".
    Returns identified (with the sign as evidence), likely (name only), or no
    match. The text-inside-file sign reads the file in blocks.

#### 21. `src/probe/classify.rs` (Create)

*   **Type / Scope**: Sorting files into groups.
*   **Proposed Changes**: Step 6 of "Finding items", first match wins, and the
    `broken` row for a catalog command that resolves to a Windows file on
    Linux. Sets `kind`, `owner` and `install`.

#### 22. `src/probe/version.rs` (Create)

*   **Type / Scope**: Installed versions.
*   **Proposed Changes**: The readers named by the catalog: `package.json` of
    an npm global, a version file, the name of a link's target, and running the
    identified file with the catalog's arguments (5-second limit, 64 KB output
    cap) and matching its pattern.

#### 23. `src/latest.rs` (Create)

*   **Type / Scope**: Latest versions.
*   **Proposed Changes**: One function per source: npm tag, plain text, GitHub
    release redirect, none. Reads the channel from the settings file
    and key the catalog names. Starts one thread per item, each with a
    10-second limit, and sends results over a channel. With `--offline` it
    returns `not checked` for every item without making a request.

#### 24. `src/actions/mod.rs` (Create)

*   **Type / Scope**: Update and remove.
*   **Proposed Changes**: Build the command from the catalog. Checks before
    running: the row is identified and not managed by something else; for npm,
    `npm prefix -g` equals the item's folder; the user can write to the
    target; a process running from the file is reported. Show the command and
    ask. Run it attached to the terminal. Read the item again and report the
    old and new state.

#### 25. `src/actions/restore.rs` (Create)

*   **Type / Scope**: Moving programs aside and back.
*   **Proposed Changes**: Move the file to
    `<data folder>/restore/<time>-<name>/` beside an `origin.toml` that
    records the original path and the catalog id. `restore` lists these
    entries and moves one back, refusing when a file already exists at the
    original path.

#### 26. `src/actions/log.rs` (Create)

*   **Type / Scope**: Action log.
*   **Proposed Changes**: Append one JSON line per action to
    `<data folder>/log.jsonl`: time, item id, command, exit code, state before
    and after.

#### 27. `src/wsl.rs` (Create)

*   **Type / Scope**: Windows only.
*   **Proposed Changes**: List the WSL distributions with `wsl.exe -l -q`
    (its output is UTF-16). For the default one, run muster through the user's
    login shell with `list --json --marker`. Read from the line
    `muster-json-begin 1` onwards. Mark each item with the distribution name
    and no actions. If the marker never arrives, add one row that says muster
    was not found inside WSL and how to install it.

#### 28. `src/output/table.rs` (Create)

*   **Type / Scope**: Plain output.
*   **Proposed Changes**: Columns: name, system, installed, latest, status,
    owner. Rows grouped by kind. Notes and the summary line at the end. Colour
    only when standard output is a terminal and `NO_COLOR` is not set.

#### 29. `src/output/json.rs` (Create)

*   **Type / Scope**: JSON output.
*   **Proposed Changes**: `{ "format": 1, "system": {...}, "items": [...],
    "notes": [...], "summary": {...} }`. Items carry every field of the item
    model. With `--marker`, print the marker line first.

#### 30. `src/ui/mod.rs` (Create)

*   **Type / Scope**: Screen loop.
*   **Proposed Changes**: Draw at once from the probe's items; apply
    latest-version results as they arrive; handle keys: move, filter, open
    detail, update, remove, refresh, quit. For an action, leave the screen, call
    `actions`, return and refresh that row.

#### 31. `src/ui/view.rs` (Create)

*   **Type / Scope**: Screen drawing.
*   **Proposed Changes**: The list, the record, the sidebar, the status bar
    and the confirmation, as named in "The screen".

#### 32. `src/ui/theme.rs` (Create)

*   **Type / Scope**: Colours.
*   **Proposed Changes**: The palette of `docs/design-reference.md` in 24-bit
    form, a 256-colour and a 16-colour mapping, and a light-background set.
    Chosen from `COLORTERM`, `TERM` and `NO_COLOR`.

#### 33. `tests/fixtures/` (Create)

*   **Type / Scope**: Test data.
*   **Proposed Changes**: Two made-up systems modelled on the measured facts:
    `windows/` and `linux-wsl/`. Each holds `system.toml` (system kind,
    PATH, environment), `fs/` (a folder tree with small stand-in files and
    links), `runs.toml` (command line to output and exit code) and `web.toml`
    (address to answer or redirect). Only public program names appear; nothing
    from `docs/private/` is copied in.

#### 34. `tests/catalog.rs` (Create)

*   **Type / Scope**: Tests.
*   **Proposed Changes**: The built-in catalog passes its checks. A user entry
    replaces a built-in one. Each check rejects its bad example (shell line,
    `http` address, missing sign, wrong format number).

#### 35. `tests/probe.rs` (Create)

*   **Type / Scope**: Tests.
*   **Proposed Changes**: Against both fixtures: every agent is found with the
    right install kind, owner and version; each of the six groups has a case; a
    name-only match is "likely" and is not run; an unknown file is not run; a
    shadowed name is marked; missing and repeated PATH folders become notes; the
    Linux fixture gives a `broken` row for the command that resolves to a
    Windows file; the leftover is tied to its agent.

#### 36. `tests/status.rs` (Create)

*   **Type / Scope**: Tests.
*   **Proposed Changes**: Every status word: equal versions; different; installed
    newer than published; the publisher's "latest" lower than another tag;
    channel "stable" against "latest"; time-out; offline; no source; unreadable
    version output. The summary never says "all current" with an unchecked row.

#### 37. `tests/latest.rs` (Create)

*   **Type / Scope**: Tests.
*   **Proposed Changes**: Each source reads its recorded answer: npm tags,
    plain text with a trailing newline, the release redirect. An
    answer that is not a version (for example an error page) gives `cannot
    tell`.

#### 38. `tests/actions.rs` (Create)

*   **Type / Scope**: Tests.
*   **Proposed Changes**: The command built for each install kind. No action
    for rows that are likely, managed elsewhere, broken or unknown. The npm
    prefix check stops a mismatched npm. A failed command leaves the row
    unchanged and is logged. Move aside and restore return the file to its
    place; restore refuses to overwrite.

#### 39. `tests/output.rs` (Create)

*   **Type / Scope**: Tests.
*   **Proposed Changes**: The JSON for each fixture equals the stored files in
    `tests/golden/`. With `--json`, nothing but the JSON (and the marker when
    asked) is printed to standard output. The WSL reader ignores text before
    the marker and handles a missing marker.

#### 40. `tests/golden/list-windows.json`, `tests/golden/list-linux-wsl.json` (Create)

*   **Type / Scope**: Expected output.
*   **Proposed Changes**: The JSON of format 1 for the two fixtures.

#### 41. `docs/catalog.md` (Create)

*   **Type / Scope**: Documentation.
*   **Proposed Changes**: Every catalog field, the identifying signs, what an
    entry may and may not run, and a worked example of adding a program.

#### 42. `docs/json-format.md` (Create)

*   **Type / Scope**: Documentation.
*   **Proposed Changes**: Format 1 of the JSON output, field by field, and the
    rule for changing the format number.

#### 43. `.github/workflows/ci.yml` (Create)

*   **Type / Scope**: Continuous checks.
*   **Proposed Changes**: On each push: format check, clippy with warnings as
    errors, build and test on `windows-latest` and `ubuntu-latest`.

#### 44. `.github/workflows/release.yml` (Create)

*   **Type / Scope**: Release build.
*   **Proposed Changes**: On a version tag: build `muster.exe`
    (`x86_64-pc-windows-msvc`) and `muster` (`x86_64-unknown-linux-musl`),
    write a SHA-256 file for each, attach all four to the GitHub release.

#### 45. `LICENSE` (Create)

*   **Type / Scope**: Licence text.
*   **Proposed Changes**: Added when the owner chooses a licence (see Open
    Questions). It is needed before the source is published, not before the
    first build.

#### 46. `concepts_brief.md` (Modify)

*   **Type / Scope**: Documentation.
*   **Proposed Changes**: One line that points to this design document.

### Verification Plan

*   **Compilation/Build**: `cargo build --release` on Windows; `cargo build
    --release --target x86_64-unknown-linux-musl` in WSL.
*   **Unit Tests**: `cargo test` on both systems. No test touches the real
    machine or the network.
*   **Static Analysis & Linting**: `cargo fmt --check` and `cargo clippy
    --all-targets -- -D warnings`.
*   **Test Coverage Requirement**: No percentage. Every status word, every
    group of "Finding items", every latest source and every catalog check has
    at least one test.
*   **E2E/Integration**: On the owner's two systems, by hand:
    *   `muster list` shows all eight agents on the right system with the
        versions in `docs/private/stage1-facts.md`, or newer ones if they have
        been updated since.
    *   CUJs 1 to 6 are walked through and each "Then" is seen.
    *   One real update (codex through npm) and one move aside with restore.
    *   `muster list` with the network off shows "not checked" on every row.

## What was built (2026-12-03, screen reworked 2026-12-05, install scripts 2026-12-08, running panel 2026-12-09, self-update and leftovers 2026-12-10, managers and holds in v0.2.0)

Build-order steps 1 to 7 are done.

v0.2.0 went past this plan. It reads the records of mise, npm, `uv tool`
and `cargo install`, so their programs need no catalog entry; it reads the
build information of unknown Go programs without running them; it hands
programs copied by hand to mise (`muster adopt`); and it holds a row at its
version (`muster hold`). That work has its own design document:
`./scalable-cli-management.md`. The test count below is the one of the first
stage. For step 7 the source is on GitHub under
the MIT licence. The release workflow builds both programs for a version tag
and attaches them, with their SHA-256 checksums, to a draft release. The
owner publishes the draft.

### Checked

*   `cargo test`, `cargo fmt --check` and `cargo clippy --all-targets -- -D
    warnings` pass on Windows and in WSL. The same 158 tests run on both.
*   The same checks pass on GitHub's Linux and Windows machines. The Windows
    one uses the standard `msvc` toolchain, which could not be installed
    locally.
*   CUJs 1 to 6 were walked through on both systems, with the real screen
    driven in a pseudo-terminal.
*   The real update of the plan: codex through npm on Windows, 0.166.0 to
    0.173.0, with `muster update codex`. The row then read "current" and the
    action is in the log.
*   One more update through npm, one failing update, one removal through the
    screen, and one move aside with restore were done on each system. They
    used a small public npm package and a copy of `gh` in a throwaway folder,
    so the owner's other installs were not changed.
*   The real move aside of the plan: `muster remove skaffold` in WSL moved
    the owner's hand-installed file to the restore folder, the row left the
    list, and `muster restore` put it back. Its SHA-256, mode, size and
    change time were the same before and after. On Windows, with the owner's
    yes, `muster remove agy` moved the real `agy.exe` aside while it was
    running, and `muster restore` put it back with the same SHA-256, size and
    change time. Windows lets a running file be renamed, so the running
    program kept working. muster warned first that it was running.
*   pi's update command, run for real: `muster update pi` on a copy of the
    owner's managed Windows install in a throwaway home folder ran `pi update
    --self`. pi went from 0.99.1 to 1.8.0, the row read "current", and the
    action is in the log. The owner's own install was the same before and
    after. pi keeps the earlier release beside the new one. Then, with the
    owner's yes, the same command on the owner's own install: 0.99.1 to
    1.8.0, and the row read "current".
*   The reworked screen was driven in a pseudo-terminal on both systems: at
    200, 120 and 100 columns, with 24-bit colour and with no colour, with
    the tab key, the confirmation and a notice.
*   No network: `--offline` on both systems, a dead proxy on Windows, and a
    network-less namespace (`unshare -rn`) in WSL. Rows show "not checked".
*   The install scripts were run against a web server on the same machine:
    `install.ps1` in Windows PowerShell 5.1 and PowerShell 7, `install.sh`
    with `sh` and `bash` in WSL. The cases were a first install, an update,
    an update while the old program was running, a wrong checksum and a
    missing file. The PATH step was run on a scratch registry key, so the
    owner's PATH was not changed.
*   The install scripts show the download as it goes: in PowerShell a
    spinner while connecting and then a bar with the percentage and the
    size, on Linux curl's own bar. Both were watched in a pseudo-terminal
    against a slow web server.
*   The running panel was watched in a pseudo-terminal on both systems with
    a real npm update of a small public package in a throwaway folder: the
    bar moved, the clock ran, `q` and ctrl+c did nothing, and the result
    and the log entry were right.
*   muster's own update was run for real on both systems, in throwaway
    folders. A build numbered 0.1.0 was opened in a pseudo-terminal. Its row
    read "update available"; `u` and `y` showed the running panel; the row
    then read "current" with 0.1.2, the newest release on GitHub at the
    time. The new file had the published SHA-256 and the action was in the
    log. `muster self-update` was also run on the command line against a web
    server on the same machine. A wrong checksum, missing files, a server
    that does not answer and (in WSL) a folder that cannot be written each
    changed nothing and ended with exit code 1. With a slow server the bar,
    the percentage and the size were seen in a pseudo-terminal. On Windows
    the old file stayed as `muster.exe.old`, and the next start of muster
    removed it. The check for a muster older than 0.1.3 was added after
    those runs. The final build was then driven through the screen once
    more on both systems, with a test catalog entry and the web server on
    the same machine.
*   `muster update gh` on Windows, for a GitHub CLI that is installed for
    all users, shows the winget command and runs nothing.
*   Removing a leftover, in a throwaway folder on each system with a test
    catalog entry. In the screen, `x` and then `y` deleted a 5 MB leftover
    and its row left the list. The command line did the same after a `y`.
    On Windows a leftover that a running program used was refused with the
    process number, and was deleted once that program had ended. In WSL a
    leftover in use was deleted with the warning, and its program kept
    running. Each deletion is in the log.

### Measured on the owner's systems (release builds)

| | Windows | WSL |
| --- | --- | --- |
| First rows on screen | 0.8 to 0.9 s | 0.5 s |
| All versions read | 3.5 s | 4.4 s |
| `muster list` | 2.8 to 3.3 s; 7 to 10 s when hermes is slow to answer | 1.6 to 2.6 s |
| Size of the program | 2.7 MB | 3.0 MB |

`muster list` prints once every reading is in, so it waits for the slowest
program. The screen does not wait: each row fills in when its answer comes.

### Differences from the plan

*   **Windows toolchain.** Built with `stable-x86_64-pc-windows-gnu` and a
    MinGW gcc, because the Microsoft C++ Build Tools need administrator
    rights. The release workflow builds with the standard `msvc` toolchain.
*   **musl.** `musl-tools` needs sudo, so the musl file was built in WSL
    with zig as the C compiler: `uvx --with ziglang --from cargo-zigbuild
    cargo-zigbuild zigbuild --release --target x86_64-unknown-linux-musl`.
    The result is one statically linked file of 3.0 MB. All 129 tests also
    pass on that target. The release workflow uses `musl-tools`.
*   **Libraries added.** `regex-lite` for version patterns, `unicode-width`
    for column widths and `sha2` for the checksum of a downloaded release.
*   **`rustfmt.toml`.** Lines up to 120 characters.
*   **`.gitattributes`** keeps the files under `tests/fixtures/` byte for
    byte. Git had changed the line endings of the Windows fixture scripts,
    so a fresh checkout gave other file sizes than the stored JSON. The
    first CI run caught it.
*   **`src/checks.rs`** is new. It runs the slow readings (installed versions
    that need a program run, latest versions) on threads and reports each over
    a channel. The list and the screen both use it. Evidence is kept in one
    order whatever the order the answers arrive in.
*   **`src/platform.rs`** holds the path rules of each system and muster's own
    folders, so each system can be tested from the other.
*   **`src/ui/`** has three files: `mod.rs` (state, keys, session), `view.rs`
    (drawing) and `theme.rs` (colours). `tests/screen.rs` draws to a test
    backend.
*   **`--kind`** takes `agents`, `programs`, `scripts`, `leftovers` and
    `unknown`. The summary then covers that kind only.
*   **`update` and `remove` also take a path**, besides a row id, a catalog
    id or a name.
*   **`MUSTER_THEME=light|dark`** sets the background. Colour depth is read
    from `NO_COLOR`, `COLORTERM`, `TERM` and `WT_SESSION`.
*   **muster is in its own catalog**, so it lists itself as a program and not
    as an unknown file.
*   **muster updates itself.** The plan left muster's own update to the
    install scripts. `muster self-update` now does it and muster's own row
    offers it; see "Actions". The `System` boundary gained two calls for it:
    one downloads a file and reports the bytes as they arrive, and one makes
    a file runnable.
*   **One file is removed at start, on Windows only.** Each start of muster
    tries to delete `muster.exe.old` beside its own file. That is the file
    its own update, or the install script, leaves when the old muster was
    still running. muster deletes nothing else without being asked.
*   **Leftovers can be removed.** The plan listed leftovers and offered
    nothing for them. The owner asked to remove them, so their rows now
    offer a deletion; see "Removing a leftover" under "Actions".
*   **An update command can take a value from the program's settings.**
    Concourse fly has one update command, `fly -t TARGET sync`. It takes the
    version of the Concourse server behind the target, so that the two
    match, and that version can be older than the newest release. The
    catalog fields `update_value` and `update_note` say where the target's
    name is read from (`~/.flyrc`) and what the update does. With exactly one
    target muster offers the command. With none or several it shows the
    command for the user to fill in.
*   **The winget command is shown, not run.** See "No extra rights" under
    "Actions". The catalog field `winget` holds the id.
*   **npm hides part of a path.** npm prints `***` in place of a path part
    that looks like a secret. The check that npm's global folder is the one
    the item is in treats `***` as "any text".
*   **Running processes.** A process counts as the item running when its file
    is the item's file, when it runs from the item's npm package folder, or
    when the item's file is its first argument. A folder of the same name
    elsewhere does not count.
*   **Catalog fields added:** `settings`, `bundled`, `leftovers`,
    `version_file`, `version_seconds`, `tag_prefix`, `registry`, and the
    channel fields. All are in `docs/catalog.md`.
*   **The 5-second limit can be raised by an entry**, up to 30 seconds.
    `hermes --version` starts Python and looks for an update first; on the
    owner's Windows system it took 4.8 to 6.7 seconds, so its entry gives it
    15. The row then fills in later than the others; nothing waits for it.
*   **The screen was built twice.** The first layout was chosen before the
    Jig workbench screens could be opened. Once they were seen it was
    reworked to follow them, as "The screen" describes. Three things changed
    most: "current" is no longer green, lime is kept for the open row, and
    the confirmation is a dashed amber box.
*   **The tab key** moves to the next group, and shift+tab to the one before.
*   **agy has a latest version.** Its entry reads the newest GitHub release,
    so its row shows "current" or "update available" like the others.
*   **pi's managed install has an update command:** `pi update --self`.

### Left open

*   Signing the Windows file. Until then Windows may warn before running a
    copy that a browser downloaded. The install script's download carries no
    such mark.
*   A winget package.
*   Running winget from muster for a program that is installed for all
    users. winget brings up the Windows administrator prompt, and asking for
    administrator rights is a non-goal, so muster only shows the command.
*   An update for a hand-copied program that has no update command of its
    own, such as a GitHub CLI or Helm file in a home folder, is no longer
    open. It was built in v0.2.0 through a general manager, as the owner
    suggested on 2026-12-10:
    `muster adopt` hands the program to mise, which updates it from then on.
    The same release added the mise, npm, `uv tool` and `cargo install`
    adapters, holds, and the reading of Go build information. See
    `./scalable-cli-management.md`.

--------------------------------------------------------------------------------

<!-- Provenance: Indicates initial structural drafting via EGM. -->

*Drafted with EGM*
