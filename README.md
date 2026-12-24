<h1 align="center">muster</h1>

<p align="center"><strong>Find your command-line tools, check for updates and manage agent skills.</strong></p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#update-a-tool">Walkthrough</a> ·
  <a href="#compare-centralize-and-share-agent-skills">Skills</a> ·
  <a href="docs/guide.md#keys">Keys</a> ·
  <a href="docs/guide.md#commands">Commands</a> ·
  <a href="#contributing">Contribute</a> ·
  <a href="https://github.com/ClawdBuilder/muster/releases/latest">Latest release</a> ·
  <a href="LICENSE">MIT</a>
</p>

<picture>
  <source media="(max-width: 700px)" srcset="docs/muster-compact.png">
  <img src="docs/muster-tui.png" width="100%" alt="Muster's Windows inventory groups coding agents and programs. GitHub CLI is selected, with 2.106.1 installed and 2.108.0 available.">
</picture>

**New in [0.6.0](https://github.com/ClawdBuilder/muster/releases/tag/v0.6.0)** · Press <kbd>v</kbd> to expand grouped skills, <kbd>d</kbd> for details during a review and <kbd>t</kbd> to [customize colours](docs/guide.md#layout-and-colours).

You installed Codex with npm, downloaded Helm by hand, and set up Pi with its own installer. Months later, which command updates each one?

**Muster reads your existing PATH and installation records.** It groups coding agents, programs, skills and scripts in one terminal view, checks for updates, and shows the command it would run. You can keep using the tools and managers you already have.

One executable for **Windows, Linux or WSL**. Run it when you need it. No background service.

## Install

**Windows** · PowerShell

```powershell
irm https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.ps1 | iex
```

**Linux and WSL** · Shell

```sh
curl -fsSL https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.sh | sh
```

Open a new terminal and run `muster`. Press <kbd>!</kbd> to see what needs attention, <kbd>/</kbd> to filter, or <kbd>?</kbd> for help.

The installers verify the release checksum and put the x86-64 executable in your user's `.local/bin` directory. Already installed? Run `muster self-update`. For manual downloads, PATH setup or uninstall steps, see the [installation guide](docs/installation.md).

## Update a tool

Select **GitHub CLI** and press <kbd>u</kbd>. On this sample Windows machine, winget can install version 2.108.0. Muster checks what winget actually offers, so a newer upstream release alone won't trigger an update.

<p align="center">
  <img src="docs/review-update.png" width="660" alt="Review GitHub CLI 2.106.1 to 2.108.0. The confirmation shows the winget command and warns about the administrator prompt.">
</p>

Press <kbd>d</kbd> for paths and technical details. Back in the review, press <kbd>y</kbd> to proceed or <kbd>n</kbd> to cancel. If the updater asks a question, answer it in the popup. For quieter updates, press <kbd>d</kbd> to see the output.

![Live winget output in Muster shows the download, installer verification and elapsed time. The footer lists keys for history and hiding the popup.](docs/live-update.png)

Muster refreshes the inventory and shows the result. Press <kbd>d</kbd> for the command and output. If Muster saved a previous copy, press <kbd>r</kbd> to review recovery. Press <kbd>Enter</kbd> to close the summary.

## Compare, centralize and share agent skills

**Using the same skill in Claude, Codex and Pi?** Muster groups installations with matching labels. Press <kbd>v</kbd> to see each copy, <kbd>s</kbd> to compare their files and <kbd>d</kbd> for the differences. Run changes on the system that holds the files.

![Muster compares three identical copies of garden-check. Claude is selected and an upstream update is available.](docs/ui-compare.png)

Press <kbd>c</kbd> in the comparison to [centralize a skill](docs/guide.md#centralize-a-skill). **Universal** keeps one master in `~/.agents/skills`. **Selective** keeps it in Muster’s data folder. Choose folders with <kbd>Space</kbd>, then press <kbd>Enter</kbd> to review who may read the skill. Press <kbd>d</kbd> for exact paths and recovery instructions.

For an [independent copy](docs/guide.md#compare-and-share), press <kbd>s</kbd> again. Edits stay local to each copy. Windows and WSL keep separate settings and recovery records.

Looking for upstream updates? Press <kbd>Enter</kbd> to see the result of the separate read-only check against a known public repository. [Check a skill you copied](docs/guide.md#checking-a-skill-you-copied).

## What else can I do?

| I want to… | In Muster |
| --- | --- |
| Change the colours | Press <kbd>t</kbd> to [try a background and custom colours](docs/guide.md#layout-and-colours). Enter saves the preview. Esc cancels. |
| Find out which copy runs | Press <kbd>Enter</kbd> for paths, ownership and the evidence behind a version check. |
| Keep a tool at its current version | Press <kbd>h</kbd> to [hold it](docs/guide.md#holds). Press again to release it. |
| Review older Node.js versions | Press <kbd>v</kbd> on a grouped nvm row. On Linux or WSL, select an inactive version and press <kbd>p</kbd> to [review its global packages](docs/guide.md#nodejs-versions). |
| Start managing a downloaded binary | Press <kbd>a</kbd> to [adopt it](docs/guide.md#adoption) with mise or winget when supported. |
| Remove a tool | Press <kbd>x</kbd> to review the uninstall, move or deletion before confirming. |
| Recover a file moved aside | Run `muster restore` to [list recoverable files](docs/guide.md#recovery). |
| See Windows and WSL together | [Install in both](docs/guide.md#offline-and-wsl) and run `muster --wsl` from Windows. WSL rows are read-only there. |

## What Muster recognizes

Muster reads installation records from **mise, npm, uv tool, Cargo, SDKMAN, nvm and rustup**. It also works with **winget** on Windows. Package ownership determines which updater to use, even when a tool has its own update command.

The [catalog](docs/catalog.md) identifies tools such as Claude Code, Codex CLI, Pi, Hermes Agent, Freehand and GitHub CLI. You can [add a tool](docs/catalog.md#a-first-example) in a local TOML file.

- **Unknown files** stay visible. A matching filename alone isn't enough for Muster to run a version check.
- **Private packages** get separate treatment. Muster skips public lookups for private npm packages and for local, Git or private-index uv tools.
- **Manual copies** can move to the restore folder. Manager uninstalls follow the manager's rules. Deleting a confirmed update leftover is permanent.

## From the command line

```sh
muster list --kind agents         # Show coding agents
muster list --kind skills         # Check installed skills
muster skills show garden-check   # Compare copies of an example skill
muster skills centralize garden-check --dry-run  # Preview the shared layout
muster --offline list --json      # Read local information without online checks
muster update gh                  # Review an update before running it
muster hold fly --reason "Matches the Concourse server"
```

[All commands](docs/guide.md#commands) · [JSON format](docs/json-format.md) · [Settings and files](docs/guide.md#files) · [Colour and layout](docs/guide.md#layout-and-colours)

## Build

```sh
cargo build --locked --release
```

The executable is in `target/release/`. See [build requirements and tests](docs/installation.md#building-from-source) for the pinned Rust toolchain, Windows and static Linux builds.

## Contributing

Found a tool that Muster missed? [Request tool support](https://github.com/ClawdBuilder/muster/issues/new?template=tool.yml) or follow the [contributing guide](CONTRIBUTING.md) to add a catalog entry and test it with sample installations.

For setup questions and bug reports, start with [Support](SUPPORT.md). Please [report security and privacy issues privately](SECURITY.md).

[Changelog](CHANGELOG.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [Design notes](docs/designs/scalable-cli-management.md) · [Skill design](docs/designs/skill-centralization.md) · [Jig design reference](docs/design-reference.md) · [MIT licence](LICENSE)
