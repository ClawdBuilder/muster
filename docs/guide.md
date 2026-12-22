# Muster guide

[Install](../README.md#install) · [Keys](#keys) · [Commands](#commands) · [Holds](#holds) · [Adoption](#adoption) · [Recovery](#recovery) · [Files](#files)

## Reading the inventory

Muster looks through the folders on your `PATH`. It groups coding agents, programs, scripts, leftovers from updates and unknown files separately. Launchers that come with another tool, such as `cargo` with Rust, normally stay folded under **Managed elsewhere**. Press `m` to see them.

The list shows the installed version, the latest version Muster could verify, and who manages the installation. Press **Enter** to inspect the executable path, the command Muster would use and the evidence behind each reading. If you have several copies, check the path before acting.

| Status | What it means |
| --- | --- |
| `current` | The check found no newer applicable version. |
| `update` | A newer version is available from the selected source. |
| `not checked` | Muster skipped the check, for example because you used `--offline`. |
| `cannot tell` | The available information was insufficient. Look at the row's evidence and notes. |
| `broken` | Muster found a problem with the installation. Open the details to see what failed. |
| Blank | The row has no version to compare, such as a script. |

A package's latest applicable version can differ from the newest release on its project page. For example, a Windows copy of GitHub CLI updated through winget is checked against the versions winget offers. A tool pinned to a major version in mise follows that line.

## Keys

| Key | Action |
| --- | --- |
| `↑` `↓` or `k` `j` | Move through the list. Page Up, Page Down, Home and End also work. |
| `Tab` / `Shift+Tab` | Jump to the next or previous group. |
| `1` through `6` | Select a group by its position in the sidebar. |
| `!` | Toggle the view of rows that need attention. |
| `]` / `[` | Jump to the next or previous row that needs attention. |
| `/` | Filter by name, status, owner, system or path. Enter keeps the filter. Esc clears it. |
| `Enter` | Open or close the selected row's details. |
| `J` / `K` | Open the details and scroll down or up. |
| `u` / `x` | Review an update or removal. |
| `a` | Review adoption by a manager. Choose `1` or `2` if both are available. |
| `h` | Hold the current version or release the hold. |
| `r` | Scan again. |
| `m` | Show or hide commands managed by another program. |
| `n` | Read scan notes. |
| `?` / `q` | Open help or quit. |

Press Esc to cancel while Muster prepares an action. In a long confirmation, help panel or notice, use the arrows, Page Up, Page Down, Home or End. Scroll to the end of a plan before confirming. Below 60 × 12, enlarge the terminal to resume.

### While an update runs

A quiet update shows a timer and progress. Press `d` to show or hide its output. Page Up and Page Down scroll the output.

An interactive updater opens its terminal automatically. Type answers directly into the popup. While it's open, ordinary keys such as `q` and `d` go to the updater. Use **Shift+Page Up** and **Shift+Page Down** to read history. **F2** hides the terminal and `d` reopens it. Hiding the terminal leaves the command running.

Windows may display an administrator prompt separately. If Muster cannot open an embedded terminal, it hands control to the original terminal before the updater starts. Commands you run directly, such as `muster update gh`, use your shell's terminal.

Muster refreshes the inventory after the command finishes. Successful updates briefly show the version change. Errors and recovery instructions stay open for review.

### Layout and colours

Mint marks the selection. Amber marks decisions, available updates and unfinished checks. Coral marks errors. Set `MUSTER_THEME=light` or `MUSTER_THEME=dark` to choose a background, or set `NO_COLOR=1` to turn off colours.

The sidebar appears at 132 columns. At 192 columns the preview moves beside the list. Short terminals use the available height for the list. See the [design reference](design-reference.md) for the palettes.

## Commands

| Command | Use |
| --- | --- |
| `muster` | Open the interactive inventory. Redirecting standard output prints the list. |
| `muster list` | Print the inventory. Use `--kind agents`, `programs`, `scripts`, `leftovers` or `unknown` to select a group. |
| `muster list --json` | Print the [JSON report](json-format.md). |
| `muster update <id>` | Review and run the appropriate updater. |
| `muster remove <id>` | Review a manager uninstall, a move to the restore folder or a leftover deletion. |
| `muster adopt <id>` | Install and verify a managed replacement for a manual copy. |
| `muster hold <id>` | Keep the installed version. Add `--reason "…"` to explain why. |
| `muster holds` | List holds. |
| `muster unhold <id>` | Release a hold even if the program is gone. |
| `muster restore` | List files moved aside. Use `muster restore <entry>` to put one back. |
| `muster self-update` | Ask before checking for and installing a newer Muster release. |
| `muster catalog` | Locate and check your catalog entries. |

For `<id>` use a name or catalog ID that identifies one row, an executable path, or the full row ID from `muster list --json`. Use `muster --help` or `muster adopt --help` for the complete options.

### Offline and WSL

`muster --offline` skips online version checks and blocks updates, self-updates and adoption. For a local inventory that you can pipe into another tool, use `muster --offline list --json`.

Install Muster in both Windows and the WSL distribution you use. Check that `muster --version` works in a fresh WSL login shell. Then run `muster --wsl` from Windows. Muster calls the Linux executable through `wsl.exe`. The WSL rows are read-only in this view. Run Muster inside WSL to change them.

## Holds

For example, you may need the Concourse `fly` client to match its server.

```sh
muster hold fly --reason "Matches the Concourse server"
muster holds
muster unhold fly
```

A held row still shows the latest version. Muster leaves it out of **Needs attention** and refuses to update it until you release the hold. A hold only affects actions taken through Muster.

## Adoption

If you downloaded a program and put it in your home folder, a package manager may have no record of it. Press `a` on an eligible row to see which managers can take it over. The [catalog](catalog.md) specifies the supported tools.

Muster shows the install command and any planned PATH change. After you confirm, the manager installs the replacement. Muster checks that the new copy starts before moving the old file into the restore folder. A failed install or check leaves the original in place. A manager may already have installed files of its own.

### Windows with winget

```powershell
muster adopt helm --to winget
```

If both managers are available, winget is the default on Windows. Muster asks winget to install the exact package ID from the catalog. Windows may ask for administrator permission. A version specified with `--version` must be exact, such as `3.14.0`.

Open a new terminal if the installer changed PATH. To undo the adoption, restore your original file and uninstall the managed package, for example with `winget uninstall --id Helm.Helm --exact`.

### Windows, Linux or WSL with mise

[Install mise](https://mise.jdx.dev/getting-started.html) first. Choose a major version if you need to keep an existing workflow compatible.

```sh
muster adopt helm --to mise --version 3
```

Mise uses small launchers called shims. Their directory should come before manual copies on PATH. If it is missing, the confirmation describes the change to your Windows user PATH or to your shell startup file. Muster checks the new shim before moving your original file. If it cannot set up PATH, fix the reported problem and retry.

For manual setup in bash or zsh, add the following line to `~/.bashrc` or `~/.zshrc` and start a new shell.

```sh
export PATH="$HOME/.local/share/mise/shims:$PATH"
```

On Windows, add `%LOCALAPPDATA%\mise\shims` to your user Path above `%USERPROFILE%\.local\bin` and open a new terminal.

If mise reports a GitHub rate limit, retry later or use your existing GitHub authentication for the current session. When using GitHub CLI, you can set `GITHUB_TOKEN` with `export GITHUB_TOKEN="$(gh auth token)"` in bash or `$env:GITHUB_TOKEN = gh auth token` in PowerShell.

To undo this example, restore the original and run `mise unuse --global helm` to remove Helm from the global config. Use `hash -r` if your shell still remembers the previous path.

## Recovery

```sh
muster restore
```

Choose an entry from the list and run `muster restore <entry>`. This restores files that Muster moved aside. A manager uninstall follows that manager's own rules. A confirmed deletion of an update leftover is permanent.

## Files

| Contents | Windows | Linux and WSL |
| --- | --- | --- |
| Custom catalog | `%AppData%\muster\catalog\` | `~/.config/muster/catalog/` |
| Holds | `%AppData%\muster\holds.toml` | `~/.config/muster/holds.toml` |
| Restore folder | `%LocalAppData%\muster\restore\` | `~/.local/share/muster/restore/` |
| Action log | `%LocalAppData%\muster\log.jsonl` | `~/.local/share/muster/log.jsonl` |

On Linux, `XDG_CONFIG_HOME` and `XDG_DATA_HOME` override these default locations. See [the catalog guide](catalog.md) to add tools.
