# Muster guide

[Install](../README.md#install) · [Skills](#skills) · [Keys](#keys) · [Commands](#commands) · [Holds](#holds) · [Adoption](#adoption) · [Recovery](#recovery) · [Files](#files)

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

## Skills

Use **Skills** to see what your agents can use and which copies have changed upstream. Press **Enter** for the description, agents, folder, verified source and names of changed files. Search with `/` to find a skill by purpose or agent. Scanning and upstream checks are read-only. Muster never runs a skill's scripts. Press `s` to [compare copies and preview changes](#compare-and-share).

Muster looks for `SKILL.md` in the user skill directories for Codex, Claude Code, Pi, OpenCode, Hermes and Cursor, in `~/.agents/skills` and in plugins listed in Codex and Claude installation records. It skips project directories. A **Shared** label means the skill lives in the shared directory. It does not establish which agents have loaded it.

```sh
muster list --kind skills
muster --offline list --kind skills --json
```

The skills-only command skips the search for executable programs. It reports each installation separately, combining links that resolve to the same folder.

In the interactive list, `garden-check (3)` groups three installations with the same name, system, owner, source and displayed status. The counts follow the grouped rows. Press `v` to see each installation and choose one. Grouping alone does not tell you whether the files match. Press `s` to compare them.

| Status | Meaning |
| --- | --- |
| `current` | All files match the published folder on the default branch. |
| `update` | The files match an earlier version of that folder. Open the details to see what differs. |
| `differs` | No exact match in the recent versions checked. Check for local edits, extra files or a different source. |
| `managed` | A plugin or another provider owns this skill. Check with that provider. |
| `no source` | There is no configured candidate for this skill. |
| `not checked` | The check was offline, incomplete, too large or could not safely inspect every file. |

### Compare and share

Select the copy you want to keep in **Skills** and press `s`. Muster compares folders with the same skill name. The selected copy is the comparison base. A matching name alone tells you very little about the instructions inside.

| In the availability panel | What happens |
| --- | --- |
| `d` | See paths, aliases, changed files and short text excerpts. Line endings are reported separately. Press `d` again to return. |
| `c` | [Centralize a skill](#centralize-a-skill) so several agents can use one master. |
| `f` | Use Space to toggle default destinations and Enter to review them. A star marks a default when choosing where to copy. |
| `s` | Select a destination with ↑ or ↓, then Enter to review the copy. Press `d` for paths. Return to the review before confirming with `y`. |
| `r` | Review a previous placement. Undo a centralization or move an unchanged independent copy into recovery storage. |
| Esc | Go back or cancel. |

For example, imagine you keep a skill called `garden-check` in Claude Code and want a copy in Pi. Use the folder printed by `show` if the name is ambiguous. This example uses a Linux path.

```sh
muster skills show garden-check
muster skills prefer "$HOME/.claude/skills/garden-check" --to pi,cursor
muster skills share garden-check --to pi --dry-run
muster skills share garden-check --to pi
muster skills history
muster skills undo 1796000000-abc012345678-0 --dry-run  # Replace with the ID from history
```

Remove `--dry-run` to review and confirm the change. Defaults are suggestions. They never copy files in the background. If the preferred source disappears, other copies stay in place. Choose another installation and press `f`, or run `prefer` with its full path. Each environment keeps its own choices.

**Check the readers.** A folder can serve several agents, even one you install later. For example, [Codex](https://developers.openai.com/codex/skills/), [Pi](https://github.com/badlogic/pi-mono/blob/main/packages/coding-agent/docs/skills.md) and [OpenCode](https://opencode.ai/docs/skills/) can discover skills in `~/.agents/skills`. OpenCode can also search the [Claude Code personal folder](https://code.claude.com/docs/en/skills). The panel lists possible readers for each folder. Agent settings, project skills and search order can change which copy loads. Muster never enables an agent, installs hooks or runs a skill.

**Check the files.** The `share` command copies one complete local folder into an empty slot under your home directory. Review scripts first. Muster refuses existing conflicts, links, incomplete scans and recognized managed installations. Repeating an identical placement changes nothing. The copy becomes independent, so edits do not propagate. Keep using the owning installer for plugins, synced skills and vendor integrations.

**Compare across systems.** From Windows, run `muster --wsl skills show garden-check` with a build supporting comparisons on both sides. The default WSL distro returns a bounded file comparison including text previews. An older or unreachable peer leaves its result unknown. Run `prefer`, `share`, `centralize` and `undo` inside the environment you want to change. These commands work offline.

**Recover a copy.** Use `muster skills history` to find the placement ID, including any interrupted work. Undo verifies the directory and contents before moving it aside. Edited or replaced copies stay put. The destination and Muster’s [data directory](#files) must be on the same filesystem. If staging is interrupted, inspect the path in history before retrying. Recovery cannot reverse work an agent already performed.

### Centralize a skill

Imagine Claude Code and Codex each have a copy of `garden-check`. You want both to see the next edit you make. Open **Skills**, select the Claude copy and press `s`, then `d` to compare the files. Press Esc to go back and `c` to choose how to keep them.

| Key | Choice | Where the skill lives |
| --- | --- | --- |
| `u` | Universal (recommended for broadly shared skills) | One master in `~/.agents/skills/garden-check`. Current and future readers of that folder can discover it. |
| `s` | Selective | One master under Muster’s data directory. The source and chosen personal folders link to it. Other agents may read those folders too. |
| `i` | Independent | Leave the current folders unchanged. To reverse an earlier migration, use recovery. |

You can also select a mode with ↑ or ↓ and Enter. **Included** lists agents already covered. Use Space to toggle extra folders, then press Enter to review. Number keys still work. Check which folders will link to the master, which remain separate and who else might read the skill.

![Selective sharing links Claude and Codex, leaves Pi separate and flags OpenCode as another possible reader.](ui-review.png)

Press `d` for paths and recovery commands. Return with Esc. Scroll to the end of the review before pressing `y`, or cancel with `n`. Centralizing uses your local version. An available upstream update stays available.

From the CLI, preview either approach with a name or the full source path.

```sh
muster skills centralize garden-check --dry-run
muster skills centralize "$HOME/.claude/skills/garden-check" --mode selective --to codex --dry-run
```

With Universal, Muster preserves the matching originals in recovery storage. Codex, Pi and OpenCode can use the shared folder directly. The [Claude Code personal skill](https://code.claude.com/docs/en/skills) becomes a directory link to that same master. If Claude has no copy yet, add `--to claude`. To add another personal folder later, run the same mode again with `--to` and review the new links.

Only identical, top-level personal folders qualify for consolidation. A different script, a line-ending change or a conflicting installation can block it. Compare those copies and reconcile intentional differences yourself, or keep them independent. A matching master already on disk stays in place. Muster never edits the instructions to combine them.

**Review before editing.** Editing through a link changes the master for every reader. Upstream checks stay read-only. To undo, press `r` in the availability panel or use `muster skills history` followed by `muster skills undo` with the ID. Undo newer links first. Muster verifies the master, links and preserved originals. It stops if they changed. A saved preference follows a verified migration and returns to its original folder on undo.

Muster requires permission to create directory links for linked readers. On Windows, the system may restrict this. If staging fails, use independent copies. Keep all affected directories on the same filesystem. Apply changes inside the relevant environment, even when comparing Windows and WSL together.

### Checking a skill you copied

The [built-in list](../catalog/skills.toml) maps known names to **public GitHub repositories**. For another source, create `skills.toml` in `%APPDATA%\muster` on Windows or `$XDG_CONFIG_HOME/muster` (normally `~/.config/muster`) on Linux. Map the installed folder name to `owner/repository/folder`. Omit the folder if `SKILL.md` is in the repository root. An empty value skips the check for that name.

```toml
[sources]
my-review = "mattpocock/skills/skills/engineering/code-review"
private-helper = ""
```

Online checks send configured repository names and paths to GitHub. Keep private sources out of this file. Muster compares file names and Git blob IDs locally, accounting for Windows line endings in text. It never uploads the skill or searches GitHub for unknown names. A matching name alone never establishes the source.

Checks cover the current folder and up to four earlier changes. Each scan has a shared request and time limit. Rate limits, incomplete trees, nested links or folders over 512 entries or 32 MiB can leave a check unfinished. Use `--offline` to skip all remote checks.

## Keys

| Key | Action |
| --- | --- |
| `↑` `↓` or `k` `j` | Move through the list. Page Up, Page Down, Home and End also work. |
| `Tab` / `Shift+Tab` | Jump to the next or previous group. |
| `1` through `7` | Select a group by its position in the sidebar. |
| Left click | Select a group, view or row. Confirmations still require the keyboard. |
| Mouse wheel | Move between groups over the sidebar or scroll over the list and details. |
| `!` | Toggle the view of rows that need attention. |
| `]` / `[` | Jump to the next or previous row that needs attention. |
| `/` | Filter by name, status, owner, system or path. Enter keeps the filter. Esc clears it. |
| `Enter` | Open or close the selected row's details. |
| `v` on a skill | Expand or collapse matching installations. |
| `s` on a skill | [Compare copies and review sharing](#compare-and-share). |
| `J` / `K` | Open the details and scroll down or up. |
| `u` / `x` | Review an update or removal. If a manual installation has no direct updater, press `a` when offered to review adoption. |
| `v` / `p` | Expand or collapse nvm versions. On an inactive Linux or WSL version, review global package migration. |
| `a` | Review adoption by a manager. Choose `1` or `2` if both are available. |
| `h` | Hold the current version or release the hold. |
| `r` | Scan again. |
| `m` | Show or hide commands managed by another program. |
| `n` | Read scan notes. |
| `t` | [Preview and save colours](#layout-and-colours). |
| `?` / `q` | Open help or quit. |

Press Esc to cancel while Muster prepares an action. The review shows the command, changes and warnings. Press `d` for technical details such as the executable path. Press `d` again or Esc to return to the review. In a long confirmation, help panel or notice, use the arrows, Page Up, Page Down, Home or End. Scroll to the end of a plan before confirming. Below 60 × 12, enlarge the terminal to resume.

### While an update runs

A quiet update shows a timer and progress. Press `d` to show or hide its output. Page Up and Page Down scroll the output.

An interactive updater opens its terminal automatically. Type answers directly into the popup. While it's open, ordinary keys such as `q` and `d` go to the updater. Use **Shift+Page Up** and **Shift+Page Down** to read history. **F2** hides the terminal and `d` reopens it. Hiding the terminal leaves the command running.

Windows may display an administrator prompt separately. If Muster cannot open an embedded terminal, it hands control to the original terminal before the updater starts. Commands you run directly, such as `muster update gh`, use your shell's terminal.

### After an action

Muster refreshes the inventory and shows the outcome, version and elapsed time. A green check means success, amber flags something to review, and a red cross marks a failure. The text carries the same information with colour disabled.

- Press `d` to read paths, commands and output. Use the arrow keys to scroll and Esc to go back.
- When an original copy was saved, press `r` for recovery. Enter shows the destination and `y` confirms restoring the file. If you adopted the tool, removing the manager's copy is a separate step. The recovery view shows that command.
- Press Enter or Esc on the summary to return to the list.

### Node.js versions

When multiple versions from the same nvm installation appear on PATH, the list shows the active version first. Press `v` to expand the group. The CLI and JSON still list the individual installations.

On Linux or WSL, select an inactive version and press `p` to review global npm packages missing from the active version. You can also press `p` from the removal confirmation. Review the exact names and versions before confirming. Only proceed if they came from the public npm registry. npm can run package installation scripts.

The migration skips bundled npm and Corepack, existing destination packages, links, private packages and packages with unsupported registry settings. Check skipped packages separately. Muster verifies the requested versions after installation. Migration leaves both Node.js versions in place. Use `x` separately only after checking that you no longer need the original. Windows nvm and read-only WSL rows viewed from Windows do not offer migration.

### Layout and colours

The sidebar appears at 132 columns. An exclamation mark flags groups that need attention. At 150 columns the preview moves beside the list. Short terminals give the space to the list. Press Enter for the full record.

Press `t` to try colours on the live screen. Choose a row with ↑ or ↓. Use ← or → to cycle through options. **Black** pairs a near-black background with lime highlights. Pick **Accent**, **Warning** or **Error** and type `#` followed by six hex digits for a custom colour. Press Enter to preview that value, then Enter to save. Esc cancels the current edit. Press `r` to preview the defaults.

![Colour picker with a black background, lime accent and samples for the selection, updates and errors.](ui-colours.png)

You can also edit [`theme.toml`](#files) directly. Each environment has its own preferences.

```toml
base = "black"
accent = "#B9ED78"
warning = "#FFCF81"
error = "#FF9F99"
```

The background accepts `auto`, `dark`, `black` and `light`. Omit a colour to keep its default. In `auto`, `MUSTER_THEME=light` or `MUSTER_THEME=dark` overrides terminal detection. Muster adjusts low-contrast text for readability. Terminals with 256 colours approximate the palette. Basic terminals use their own colours. Set `NO_COLOR=1` to disable colour. See the [design reference](design-reference.md) for the default palettes.

## Commands

| Command | Use |
| --- | --- |
| `muster` | Open the interactive inventory. Redirecting standard output prints the list. |
| `muster list` | Print the inventory. Use `--kind agents`, `programs`, `skills`, `scripts`, `leftovers` or `unknown` to select a group. |
| `muster skills` | [Compare, centralize, share a copy or review recovery](#compare-and-share). |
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

For a combined skills inventory, use version 0.4.0 or later on both sides and run `muster --wsl list --kind skills`.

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
| Colours | `%AppData%\muster\theme.toml` | `~/.config/muster/theme.toml` |
| Skill sources | `%AppData%\muster\skills.toml` | `~/.config/muster/skills.toml` |
| Selective skill masters | `%LocalAppData%\muster\skills\` | `~/.local/share/muster/skills/` |
| Skill defaults, receipts and recovered copies | `%LocalAppData%\muster\skill-shares\` | `~/.local/share/muster/skill-shares/` |
| Holds | `%AppData%\muster\holds.toml` | `~/.config/muster/holds.toml` |
| Restore folder | `%LocalAppData%\muster\restore\` | `~/.local/share/muster/restore/` |
| Action log | `%LocalAppData%\muster\log.jsonl` | `~/.local/share/muster/log.jsonl` |

On Linux, `XDG_CONFIG_HOME` and `XDG_DATA_HOME` override these default locations. See [the catalog guide](catalog.md) to add tools.
