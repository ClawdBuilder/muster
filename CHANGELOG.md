# Changelog

Released versions link to downloads and checksums. See [installation and upgrades](docs/installation.md) for setup instructions.

## [0.6.0](https://github.com/ClawdBuilder/muster/releases/tag/v0.6.0) · 2026-12-24

- Preview a tool beside the list from 150 columns. Each sidebar group now takes one line. Reviews keep commands and warnings in view, with technical details under `d`.
- Group matching skill installations. Press `v` to expand, `s` to compare and `c` to choose a shared layout. The review names the linked folders, separate copies and other possible readers.
- Press `t` for a live colour preview. Save a background and custom accent, warning and error colours per environment.

## [0.5.0](https://github.com/ClawdBuilder/muster/releases/tag/v0.5.0) · 2026-12-24

- Compare local copies from **Skills** with `s`, then `d`. The comparison separates text edits from line endings and can include the default WSL distribution. Run changes inside the environment that holds the files.
- Press `c` in that panel to [centralize matching copies](docs/guide.md#centralize-a-skill). Universal uses `~/.agents/skills`. Selective links personal folders to a master in Muster’s data directory. Independent leaves the current layout alone.
- Use `muster skills share` to make one independent copy or `prefer` to save a local source and default destinations. Preview with `--dry-run` before confirming.
- Review `muster skills history` and use `muster skills undo` to restore an unchanged layout. Recovery checks the master, links and preserved originals.
- `muster skills show --json` provides a [separate comparison report](docs/json-format.md#skill-comparison-report). The format 1 inventory remains compatible.

## [0.4.1](https://github.com/ClawdBuilder/muster/releases/tag/v0.4.1) · 2026-12-22

- Yazi now appears in Programs on Linux and WSL, including verified installations in `/usr/bin`. System packages stay under their existing manager.
- Action results show the outcome, version and elapsed time. Press `d` for details or `r` to review recovery when Muster saved the previous copy. If a manual installation has no updater, Muster points you to adoption when available.
- Node.js versions from the same nvm installation share a row. Press `v` to expand it. On Linux and WSL, press `p` on an inactive version to review missing public npm packages before reinstalling them on the active version. The original installation stays in place.

## [0.4.0](https://github.com/ClawdBuilder/muster/releases/tag/v0.4.0) · 2026-12-22

- The new [Skills group](docs/guide.md#skills) shows installed agent skills. Linked folders share a row. Independent copies are checked separately.
- Muster compares whole folders with known public GitHub sources. Press Enter to see changed files. Checks are read-only and `--offline` skips network requests.
- Click a group, view or row and scroll with the mouse wheel. All keyboard controls remain available. Confirmations still require the keyboard.
- Run `muster list --kind skills` for a skills-only scan. JSON consumers can now receive items with `kind` set to `skill` and a [skill details object](docs/json-format.md).

## [0.3.0](https://github.com/ClawdBuilder/muster/releases/tag/v0.3.0) · 2026-12-22

- Interactive updaters now open over the inventory, including Windows batch launchers such as Pi. Quiet updates show progress. Press `d` for output or `F2` to hide the interactive terminal.
- Successful actions refresh related rows. Failure reports keep the final lines of command output. Long confirmations and help panels scroll, and narrow windows keep the status column visible.
- Freehand appears in Agents. Cargo-installed tools keep their manager actions when they match the catalog. Global npm packages remain separate from a mise-managed Node.js runtime.
- Registry checks account for npm privacy settings and skip public PyPI lookups for local, Git and private-index uv tools.
- Self-updates ask for confirmation and respect holds. Offline mode blocks updates and adoption. Muster rechecks leftovers before deletion and verifies the replacement before moving a manual copy.

## [0.2.6](https://github.com/ClawdBuilder/muster/releases/tag/v0.2.6) · 2026-12-11

- Windows installations updated through winget now use its available versions for update checks. Muster explains when winget has no applicable upgrade.

## [0.2.5](https://github.com/ClawdBuilder/muster/releases/tag/v0.2.5) · 2026-12-11

- Added support for SDKMAN, nvm, nvm-windows and rustup. Added Atuin to the catalog.

## [0.2.4](https://github.com/ClawdBuilder/muster/releases/tag/v0.2.4) · 2026-12-11

- Simplified list labels and status information. Added PATH setup for mise adoption and checked Concourse `fly` against its configured server.

## [0.2.3](https://github.com/ClawdBuilder/muster/releases/tag/v0.2.3) · 2026-12-11

- Separated available actions from the evidence behind each check in the detail panel.

## [0.2.2](https://github.com/ClawdBuilder/muster/releases/tag/v0.2.2) · 2026-12-11

- Added Windows updates and adoption through winget, with a manager chooser when both winget and mise are available.

## [0.2.1](https://github.com/ClawdBuilder/muster/releases/tag/v0.2.1) · 2026-12-10

- Added keyboard shortcuts for finding rows that need attention and improved the inventory layout and npm handling.

## [0.2.0](https://github.com/ClawdBuilder/muster/releases/tag/v0.2.0) · 2026-12-10

- Added installation records for mise, npm, uv tool and Cargo, plus holds and adoption through mise. Muster can read Go build information without executing an unknown program.

## [0.1.4](https://github.com/ClawdBuilder/muster/releases/tag/v0.1.4) · 2026-12-10

- Added Postman CLI and read the Concourse target for `fly` from `~/.flyrc`.

## [0.1.3](https://github.com/ClawdBuilder/muster/releases/tag/v0.1.3) · 2026-12-10

- Added `muster self-update`, winget command hints and removal of update leftovers.

## [0.1.2](https://github.com/ClawdBuilder/muster/releases/tag/v0.1.2) · 2026-12-09

- Kept the inventory visible while npm ran, showed download progress in the installers and added a Linux download connection timeout.

## [0.1.1](https://github.com/ClawdBuilder/muster/releases/tag/v0.1.1) · 2026-12-08

- Introduced the Windows and Linux installers for the terminal inventory, including coding agents and manually installed programs.
