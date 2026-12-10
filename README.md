# muster

A terminal tool that shows what is installed on a machine, what has an update, and lets you update or remove it. It covers agent CLIs, hand-installed programs, agent skills, plugins and system packages, on Windows and on Linux (WSL first).

The name: a muster is a roll call. An item that is current "passes muster".

It reads what already exists. Nothing has to be installed through it.

## Status

The first stage is built: agent CLIs and hand-installed programs, on Windows and on Linux. Skills, plugins and system packages are later stages.

Ready-made programs for Windows and Linux are attached to the releases of this repository, with their SHA-256 checksums. See Install. Or build it from this folder.

The licence is MIT; see `LICENSE`.

## What the first stage does

*   Lists every program in your own PATH folders in one of these groups: agents, programs, your scripts, leftovers of updates, unknown programs, and programs that something else manages.
*   Shows the installed version, the latest version and a status for each agent and program it identifies.
*   Reads the tools of mise's global config, npm global packages, `uv tool` tools and `cargo install` crates from those managers' own records, with no catalog entry needed.
*   Updates an item through the item's own command or through the manager that installed it (npm, mise, uv, cargo), after showing the exact command and getting a "yes". A manager's command and muster's own update run inside the screen, which shows a moving bar and the time so far.
*   Removes a package through its manager. Moves a hand-copied program to a restore folder instead of deleting it. Deletes a leftover of an update (an old copy that the updater left beside the program) after a "yes".
*   Hands a program you copied into your home folder to mise (`muster adopt`), when the catalog names its mise tool. mise installs it, muster checks that mise's copy starts, and only then moves your copy to the restore folder.
*   Holds a row at its version (`muster hold`). A held row is shown quietly, is not counted as needing you, and is not updated until you release it.
*   Reads the Go build information inside an unknown program, without running it: the module, the Go version and the version built in. When the module is on GitHub it shows the `mise use` line that could manage it.
*   On Windows, adds the rows of the WSL system with `--wsl`.
*   Prints the same facts as JSON.

What it does not do: it never runs a file it has not identified, never acts without asking, never asks for administrator or sudo rights, and never acts on what another manager owns, except through that manager's own command.

## Install

Windows, in PowerShell:

```
irm https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.ps1 | iex
```

Linux, and inside WSL:

```
curl -fsSL https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.sh | sh
```

Each script downloads the newest release, checks the file against `SHA256SUMS` and puts it in `~/.local/bin` (`%USERPROFILE%\.local\bin` on Windows). It uses no administrator or sudo rights. On Windows it adds that folder to your user PATH when it is missing. On Linux it prints the line to add. Then open a new terminal and run `muster`.

There is no setup window. muster is one file and has nothing else to set up.

*   **Update:** run `muster self-update`, or press `u` on muster's own row in the screen. muster downloads its newest release, checks the file against `SHA256SUMS`, makes sure it runs and then replaces its own file. muster lists itself under Programs and shows when a newer release exists. A muster older than 0.1.3 has no `self-update`: run the install line again.
*   **Remove:** delete the file. The folders muster writes to are listed under "Where muster keeps its files".
*   **By hand:** download `muster-windows-x86_64.exe` or `muster-linux-x86_64` from the [releases](https://github.com/ClawdBuilder/muster/releases), check it against `SHA256SUMS`, name it `muster.exe` or `muster` and copy it to a folder on your PATH. The Windows file is not signed, so Windows may warn before running a copy that a browser downloaded.
*   **Settings:** `MUSTER_INSTALL_DIR` names another folder, `MUSTER_VERSION` names a release tag such as `v0.1.1`, and `MUSTER_NO_MODIFY_PATH=1` (Windows) leaves PATH alone.

## Build

Rust 1.100.1 is needed. `rust-toolchain.toml` makes rustup install it.

```
cargo build --release
```

The result is `target/release/muster` (`muster.exe` on Windows). It is one file. Copy it to a folder on your PATH.

For a Linux file that does not depend on the system's C library, build the musl target. It needs a musl C compiler: either the `musl-tools` package, or zig through `cargo-zigbuild`:

```
cargo build --release --target x86_64-unknown-linux-musl
cargo zigbuild --release --target x86_64-unknown-linux-musl
```

On Windows the build needs a C compiler for one dependency: either the Visual Studio Build Tools (the default `msvc` toolchain) or the `x86_64-pc-windows-gnu` toolchain with a MinGW gcc on PATH.

## Use

| Command | What it does |
| --- | --- |
| `muster` | Opens the screen. When the output is not a terminal, prints the list. |
| `muster list` | Prints the list. `--json` prints JSON. `--kind agents` (or `programs`, `scripts`, `leftovers`, `unknown`) shows one group. |
| `muster update <id>` | Shows the command, asks, runs it, reads the item again. |
| `muster remove <id>` | The same for removal. |
| `muster restore` | Lists what was moved aside. `muster restore <entry>` puts one back. |
| `muster adopt <id>` | Has mise install the program, checks mise's copy, then moves your copy aside. `--version 3` asks mise for that version instead of the newest. |
| `muster hold <id>` | Keeps the row at its version. `--reason "…"` says why. |
| `muster unhold <id>` | Releases a hold. |
| `muster holds` | Lists what is held. |
| `muster self-update` | Updates muster itself to the newest release. |
| `muster catalog` | Shows where the catalog files are and checks them. |

`<id>` is a row's id from `muster list --json`, its path, or its catalog id or name when that names one row (`muster update codex`).

Two options work with every command: `--offline` makes no web requests, and `--wsl` (on Windows) adds the rows of the WSL system. For `--wsl` the Linux muster must be on PATH inside WSL: run the Linux install line there.

### Keys in the screen

| Key | What it does |
| --- | --- |
| up, down, `k`, `j`, page up, page down, home, end | Move |
| tab, shift+tab | Go to the next group, or the one before |
| `/` | Filter by name, status, owner, system or path |
| enter | Open or close the detail of the row |
| `u` | Update the row: shows the command and asks first |
| `x` | Remove the row: shows what will happen and asks first |
| `a` | Hand the row to mise: shows the command and asks first |
| `h` | Hold the row at its version, or release it |
| `r` | Read everything again |
| `m` | List the programs that something else manages |
| `n` | Show the notes |
| `?` | Help |
| `q` | Quit |

### Colours

The screen uses the palette in `docs/design-reference.md` on a terminal with 24-bit colour, the nearest of 256 colours where that is all there is, and the terminal's own 16 colours otherwise. `NO_COLOR` turns colour off. `MUSTER_THEME=light` or `MUSTER_THEME=dark` sets the background when muster guesses it wrong.

Colour means something needs you. A row that is current or held is plain text, a row with an update or an unfinished check is amber, and a broken row is coral. Lime marks the row you have open and nothing else. A box with a dashed edge is waiting: the confirmation before an action, or a list with nothing in it yet.

In a window of 132 columns or more a sidebar lists the groups with their counts. In a window of 192 columns or more the record of the open row is beside the list. In a narrower window it is under the list.

## Where muster keeps its files

| What | Windows | Linux |
| --- | --- | --- |
| Your catalog entries | `%AppData%\muster\catalog\` | `~/.config/muster/catalog/` |
| Holds | `%AppData%\muster\holds.toml` | `~/.config/muster/holds.toml` |
| Restore folder, action log | `%LocalAppData%\muster\` | `~/.local/share/muster/` |

## Tests

```
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

No test touches the real machine or the network. The tests run against two made-up machines in `tests/fixtures/`.

## Documents

- `docs/catalog.md`: how to add an agent or a program to the catalog.
- `docs/json-format.md`: the JSON output.
- `docs/designs/muster-first-stage.md`: the design of the item model and the first stage, with a section on what was built and how it differs from the plan.
- `concepts_brief.md`: the concept, the review by six independent reviewers, the edge cases, the decisions taken and the open questions.
- `docs/skills-problems.md`: the owner's notes on what the skills part must solve.
- `docs/design-reference.md`: colours and shapes taken from the Jig workbench.
- `experiments/skill-fingerprint/`: the scripts behind the skill-matching experiment.
- `docs/private/`: facts measured on the owner's machines. Not tracked by git.
