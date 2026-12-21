# muster

A terminal tool that shows the command-line programs installed on a machine, which of them have an update, and lets you update or remove them. It runs on Windows and on Linux, including WSL.

The name: a muster is a roll call. An item that is current "passes muster".

muster reads what already exists. Nothing has to be installed through it. It is one file with nothing else to set up.

![muster terminal screen listing coding agents, programs, status badges, and selected item details with update actions](docs/muster-tui.png)

The licence is MIT; see `LICENSE`.

## Overview

muster looks at every folder on your PATH and sorts each program it finds into one of these groups: agents, programs, your own scripts, leftovers of updates, unknown programs, and programs that something else manages. For each program it can name, it shows the installed version, the latest version and a status: `current`, `update available`, `not checked`, `cannot tell`, `broken` or `no version`.

It covers programs in three ways:

1.  **Through the manager that installed them.** muster reads the records of seven managers and needs no entry for their programs:
    *   **mise:** the tools of mise's global config, and the shims that start them.
    *   **npm:** every global package.
    *   **uv tool:** every tool installed with `uv tool install`.
    *   **cargo install:** every crate installed with `cargo install`.
    *   **SDKMAN** (Linux): the candidate in use, such as Java or Gradle. Java is updated only to the newest build of the same major version and vendor.
    *   **nvm:** the Node.js in use, on the line its default alias names (such as `lts/*`), with `npm`, `npx` and `corepack` listed as coming with it. nvm-windows too.
    *   **rustup:** one "Rust" row for the toolchain in use; `cargo`, `rustc` and the other proxies come with it.

    The installed version comes from the manager's records, and updates and removals go through the manager's own commands.
2.  **Through a small built-in catalog.** Coding agents (claude, codex, pi and others), programs that update themselves, and programs with special rules, such as Concourse `fly`, which must match its server. The catalog says how to recognise each one and where its latest version is published. You can add your own entries; see `docs/catalog.md`.
3.  **Safely, when nobody manages them.** A program you copied by hand is never run unless the catalog identifies it. For an unknown Go program, muster reads the build information Go writes into the file, without running it. A program the catalog names can be handed to winget (on Windows) or mise with `muster adopt`, so that the manager updates it from then on.

You can also hold a program at its version (`muster hold`), so that it stops asking for an update. On Windows, `--wsl` adds the programs of the WSL system to the same list.

## Safety rules

*   **It never runs a file it has not identified.** A file is identified only when its name matches a catalog entry and one more sign matches, or when a manager's own records name it. A file that matches by name alone is shown as "likely", gets no version and is never run.
*   **It never acts without asking.** Every update, removal, adoption and deletion shows the exact command or change first, and waits for a "yes".
*   **It never runs as administrator or with sudo.** On Windows, a system-wide program with a `winget` ID can be updated through `winget` from your normal account: muster asks first, hands the terminal to `winget`, and Windows prompts for UAC permission for the installer each time. On Linux, commands that need sudo are only shown for you to run.
*   **It never sends private names over the network.** An npm package marked `"private": true` is never looked up on the public registry. A package with its own registry is asked about there only. The module path of an unknown Go program is never sent anywhere.
*   **It moves instead of deleting.** Removing a program you copied by hand moves it to muster's restore folder. `muster restore` puts it back. Only a leftover of an update (an old copy an updater left beside the program) is deleted, after a "yes".

## Install

The install scripts download the newest release, check it against the release's `SHA256SUMS` file and put it in `~/.local/bin` (`%USERPROFILE%\.local\bin` on Windows). They use no administrator or sudo rights.

### Windows

1.  In PowerShell, run:

    ```powershell
    irm https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.ps1 | iex
    ```

2.  The script adds `%USERPROFILE%\.local\bin` to your user PATH when it is missing. Terminals that were already open do not see the change: open a new one.
3.  Run `muster`.

To install by hand instead:

1.  Download `muster-windows-x86_64.exe` and `SHA256SUMS` from the [releases](https://github.com/ClawdBuilder/muster/releases).
2.  Compare the checksums. The value printed must be the one on the `muster-windows-x86_64.exe` line of `SHA256SUMS`:

    ```powershell
    (Get-FileHash .\muster-windows-x86_64.exe -Algorithm SHA256).Hash.ToLower()
    ```

3.  Rename the file to `muster.exe` and copy it to a folder on your PATH.

The Windows file is not signed. When a browser downloaded it, Windows SmartScreen may warn before the first run ("Windows protected your PC"). Choose "More info", then "Run anyway", once you have checked the checksum. A copy fetched by the install script carries no such mark.

### Linux and WSL

1.  In a terminal, run:

    ```sh
    curl -fsSL https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.sh | sh
    ```

2.  When `~/.local/bin` is not on your PATH, the script says so. Add this line to `~/.bashrc` (bash) or `~/.zshrc` (zsh), then open a new terminal:

    ```sh
    export PATH="$HOME/.local/bin:$PATH"
    ```

3.  Run `muster`.

The Linux program is one static file. It needs no libraries from the system.

To install by hand instead:

1.  Download `muster-linux-x86_64` and `SHA256SUMS` from the [releases](https://github.com/ClawdBuilder/muster/releases).
2.  Check it. This prints `OK` when the file is right:

    ```sh
    grep ' muster-linux-x86_64$' SHA256SUMS | sha256sum -c -
    ```

3.  Install it:

    ```sh
    install -m 755 muster-linux-x86_64 ~/.local/bin/muster
    ```

### Windows and WSL together

`muster --wsl` on Windows adds the programs of the WSL system to the list. For this, the Linux muster must be installed inside WSL: run the Linux install line in a WSL terminal, and check that `muster` starts in a new WSL terminal. Windows muster calls it through `wsl.exe`, in your login shell, so the PATH line from your startup file applies. The WSL rows are read-only from Windows; to update one, run muster inside WSL.

### Update muster

Run `muster self-update`, or press `u` on muster's own row in the screen. muster downloads its newest release, checks it against `SHA256SUMS`, makes sure the new file runs, and only then replaces its own file. muster lists itself under Programs, so you see when a newer release exists.

A muster older than 0.1.3 has no `self-update`: run the install line again.

### Uninstall

1.  Delete the program: `%USERPROFILE%\.local\bin\muster.exe` on Windows, `~/.local/bin/muster` on Linux.
2.  If you want, delete muster's folders too. They are listed under "Where muster keeps its files". The restore folder holds the programs muster moved aside: put back any you want to keep (`muster restore`) before you delete it.

### Installer settings

Set these before you run an install script:

| Variable | What it does |
| --- | --- |
| `MUSTER_INSTALL_DIR` | Install into this folder instead of `~/.local/bin`. |
| `MUSTER_VERSION` | Install this release tag, such as `v0.2.0`, instead of the newest. |
| `MUSTER_NO_MODIFY_PATH` | Windows only. `1` leaves your PATH alone. |

For example, in PowerShell: `$env:MUSTER_VERSION = 'v0.2.0'; irm https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.ps1 | iex`. On Linux: `curl -fsSL https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.sh | MUSTER_VERSION=v0.2.0 sh`.

## Hand programs copied by hand to winget (Windows)

On Windows, a program you copied by hand can also be handed to `winget`, the package manager that comes with Windows. There is nothing to set up: muster uses the `winget` on your PATH, and only for programs whose catalog entry names a winget id (`gh`, `helm`, `kubectl`, `mongosh` and `pandoc`; see the `winget` field in `docs/catalog.md`).

```powershell
muster adopt helm
```

muster shows what it will do and asks first. Then:

1.  `winget install --id Helm.Helm --exact` runs in the terminal, from your normal account. When the installer needs administrator rights, Windows asks you for them (UAC); muster never asks for them itself.
2.  muster finds winget's copy (in winget's `Links` or `Packages` folder, on PATH, or in the folder the installer chose, such as `C:\Program Files\...`) and starts it by its full path, to check that it runs.
3.  Only then does muster move your hand copy to its restore folder.

If winget fails, or you decline the UAC prompt, or its copy does not start, your hand copy is not touched. When the installer added a new folder to PATH, open a new terminal so that the updated PATH takes effect. A program in winget's own folders is then shown as managed by winget, and `u` and `x` run `winget upgrade` and `winget uninstall` for it.

When both winget and mise can take a program, winget is the default. Name the manager to choose:

```powershell
muster adopt helm --to mise     # user-scope, no UAC, can stay on a major version
muster adopt helm --to winget
```

In the screen, `a` on such a row opens a chooser: press `1` or `2`, then confirm. winget installs exact versions only (`--version 3.14.0`); mise can keep a program on a major version (`--version 3`).

To undo a winget adoption: `muster restore <entry>`, then `winget uninstall --id <id> --exact`.

## Optional setup: manage hand-installed programs with mise

A program you downloaded and copied into a folder yourself (`gh`, `helm`, `kubectl` and the like) has nobody to update it. muster can hand it to [mise](https://mise.jdx.dev), which installs programs from their publishers' releases and keeps them up to date. You need this only if you want muster to update such programs for you.

### 1. Install mise

Linux and WSL:

```sh
curl https://mise.run | sh
```

Windows:

```powershell
winget install jdx.mise
```

Other ways are on [mise's install page](https://mise.jdx.dev/getting-started.html). muster does not install mise for you.

### 2. Put mise's shims folder on PATH

mise starts its programs through small launchers called shims, kept in one folder. That folder must be on your PATH, before the folders that hold your hand copies.

`muster adopt` does this for you when the folder is not on PATH yet. The confirmation shows a `PATH` line first. After mise has installed the program and its shim has started, muster adds the line below to your shell's startup file (`~/.bashrc`, `~/.zshrc`, or `~/.config/fish/config.fish` for fish, chosen from `$SHELL`), or puts the folder at the front of your user `Path` on Windows. Only then is the hand copy moved aside. A startup file that already names mise's shims or `mise activate` is left as it is.

To do it by hand instead, on Linux and WSL add this line to `~/.bashrc` or `~/.zshrc`, then open a new terminal:

```sh
export PATH="$HOME/.local/share/mise/shims:$PATH"
```

Windows: open "Edit environment variables for your account", select `Path`, choose "New", enter the line below, move it up above `%USERPROFILE%\.local\bin`, then open a new terminal:

```
%LOCALAPPDATA%\mise\shims
```

When mise has global tools and its shims folder is not on PATH, muster says so in its notes, with the line to add. When muster cannot write the startup file, `muster adopt` refuses to run until the folder is on PATH, because your program would otherwise stop being found.

### 3. Avoid GitHub's rate limit

mise reads many programs' releases from GitHub's API. Without a sign-in, GitHub allows 60 requests an hour from one address. Behind a VPN or a shared office address that limit is often used up by others, and mise then fails with a 403 error. Give mise a token. If you use the GitHub CLI, add this line to `~/.bashrc` or `~/.zshrc`:

```sh
export GITHUB_TOKEN="$(gh auth token)"
```

On Windows, set a user environment variable `GITHUB_TOKEN` to the output of `gh auth token`. muster names this fix when mise reports a 403.

### 4. Adopt a program

```sh
muster adopt gh
```

muster shows what it will do and asks first. Then:

1.  mise installs the newest `gh` and adds it to its global config.
2.  muster starts mise's new shim by its full path, to check that it runs.
3.  Only then does muster move your hand copy to its restore folder.

If mise fails, or its copy does not start, your hand copy is not touched. When the newest release is a new major version, muster warns first. To stay on a major version, name it:

```sh
muster adopt helm --version 3
```

mise then keeps `helm` on 3.x, and muster's latest version for it follows that.

`adopt` works for a program the catalog names a mise tool for (see the `mise` field in `docs/catalog.md`), whose file is in your home folder and that nothing else manages. In the screen, press `a` on its row. On Windows, when winget can take the program too, `muster adopt` uses winget unless you add `--to mise`, and `a` in the screen asks which.

To undo an adoption:

```sh
muster restore                  # lists what was moved aside
muster restore <entry>          # puts your hand copy back
mise unuse --global gh          # removes mise's copy from its config
```

On Linux, run `hash -r` afterwards if your shell still remembers the old path.

## Hold a program at its version

Some programs must not be updated to the newest release: Concourse `fly` must match the version of its server, and you may keep `kubectl` on the version of your cluster. A hold keeps such a row quiet:

```sh
muster hold fly --reason "matches Concourse server"
muster holds              # lists what is held
muster unhold fly         # releases it
```

A held row is still read in full, so its latest version stays in sight. It is shown in plain text, is not counted as needing you, and muster refuses to update it until you release it. In the screen, `h` holds the row or releases it. Holds are kept in `holds.toml`; see "Where muster keeps its files".

## Use

| Command | What it does |
| --- | --- |
| `muster` | Opens the screen. When the output is not a terminal, prints the list. |
| `muster list` | Prints the list. `--json` prints JSON (see `docs/json-format.md`). `--kind agents` (or `programs`, `scripts`, `leftovers`, `unknown`) shows one group. |
| `muster update <id>` | Shows the command, asks, runs it, reads the item again. |
| `muster remove <id>` | Shows what will happen, asks, then does it. |
| `muster adopt <id>` | Has a manager (winget on Windows, or mise) install the program, checks its copy, then moves your copy aside. `--to winget` or `--to mise` names the manager; without it, winget comes first on Windows. `--version 3` asks for that version instead of the newest (winget needs an exact one, such as `3.14.0`). |
| `muster hold <id>` | Keeps the row at its version. `--reason "…"` says why. |
| `muster unhold <id>` | Releases a hold. Works also when the row is gone. |
| `muster holds` | Lists what is held. |
| `muster restore` | Lists what was moved aside. `muster restore <entry>` puts one back. |
| `muster self-update` | Updates muster itself to the newest release. |
| `muster catalog` | Shows where the catalog files are and checks them. |

`<id>` is a row's id from `muster list --json`, its path, or its catalog id or name when that names one row (`muster update codex`).

Use `--offline` to skip online version checks and block updates, self-updates and adoptions. On Windows, `--wsl` adds read-only rows from WSL.

### Keys in the screen

| Key | What it does |
| --- | --- |
| up, down, `k`, `j`, page up, page down, home, end | Move |
| tab, shift+tab | Go to the next group, or the one before |
| `1` to `6` | Go to the group at that place in the sidebar. `6` also lists the programs that something else manages |
| `!` | List only the rows that need you: an update, a broken file, or a check that did not end. `!` or esc lists all rows again |
| `]`, `[` | Go to the next or the previous row that needs you |
| `/` | Filter by name, status, owner, system or path. Esc clears the filter first, then the `!` view |
| enter | Open or close the detail of the row |
| `J`, `K` | Open and scroll the selected row’s details |
| `u` | Update the row: shows the command and asks first |
| `x` | Remove the row: shows what will happen and asks first |
| `a` | Hand the row to winget or mise: when both can take it, a chooser asks which (`1`, `2`); then shows the command and asks first |
| `h` | Hold the row at its version, or release it |
| `r` | Read everything again |
| `m` | List the programs that something else manages |
| `n` | Show the notes |
| `?` | Help |
| `q` | Quit |

A manager's command, muster's own update, an adoption by mise, and a move or deletion stay inside the screen, which shows a moving bar and the time so far. A program's own updater may ask questions, and winget may bring up the Windows administrator prompt (UAC), so these run in the terminal, and the screen comes back when they end.

Press Esc to cancel while muster checks an installation. In a long confirmation, help panel or notice, use the arrow keys, Page Up, Page Down, Home or End to scroll. You can confirm once the end of the plan is visible. If the window is smaller than 60 × 12, resize it to resume.

### Colours and layout

The screen uses the palette in `docs/design-reference.md` on a terminal with 24-bit colour, the nearest of 256 colours where that is all there is, and the terminal's own 16 colours otherwise. `NO_COLOR` turns colour off. `MUSTER_THEME=light` or `MUSTER_THEME=dark` sets the background when muster guesses it wrong.

Mint marks the selection. Amber highlights updates and unfinished checks. Coral marks broken programs. The text labels also work with colour turned off.

The selected row summarizes the version, manager and next action. Press Enter for paths, commands and the evidence behind each check. At 132 columns the sidebar shows group counts. At 192 columns the preview moves beside the list. Short windows give the list the full height.

## Where muster keeps its files

| What | Windows | Linux |
| --- | --- | --- |
| Your catalog entries | `%AppData%\muster\catalog\` | `~/.config/muster/catalog/` |
| Holds | `%AppData%\muster\holds.toml` | `~/.config/muster/holds.toml` |
| Restore folder | `%LocalAppData%\muster\restore\` | `~/.local/share/muster/restore/` |
| Action log | `%LocalAppData%\muster\log.jsonl` | `~/.local/share/muster/log.jsonl` |

On Linux, `XDG_CONFIG_HOME` and `XDG_DATA_HOME` move these folders as usual.

## Build from source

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

## Tests

```
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

No test touches the real machine or the network. The tests run against two made-up machines, one Windows and one Linux in WSL, in `tests/fixtures/`.

## Documents

- `docs/catalog.md`: how to add an agent or a program to the catalog, and what the manager adapters read.
- `docs/json-format.md`: the JSON output.
- `docs/designs/scalable-cli-management.md`: how muster covers any number of programs: manager adapters, the small catalog, and programs nobody manages.
- `docs/designs/muster-first-stage.md`: the design of the item model and the first stage, with a section on what was built and how it differs from the plan.
- `concepts_brief.md`: the concept, the review by six independent reviewers, the edge cases, the decisions taken and the open questions.
- `docs/skills-problems.md`: the owner's notes on what the skills part must solve.
- `docs/design-reference.md`: colours and shapes taken from the Jig workbench.
- `experiments/skill-fingerprint/`: the scripts behind the skill-matching experiment.
