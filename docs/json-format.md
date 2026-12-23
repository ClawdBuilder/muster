# The JSON output

`muster list --json` prints one JSON object and nothing else to standard
output. This page describes format 1.

## Format number

The object has a `format` number. It changes only when a field is removed or
changes its meaning. New fields may be added without a new number, so a
reader must ignore fields it does not know.

## The object

| Field | Type | Meaning |
| --- | --- | --- |
| `format` | number | 1 |
| `system` | object | The system muster ran on: `kind` (`"windows"` or `"linux"`) and `wsl` (the distribution name inside WSL, else `null`). |
| `items` | list | One object for each row. |
| `notes` | list | Things about the machine that are not rows: `code` and `text`. See "Notes" below. |
| `summary` | object | The count of each status. See below. |

With `--wsl` on Windows the items of the WSL system are added to `items`.
Each item says which system it is on.

### Notes

| `code` | When |
| --- | --- |
| `path-empty` | PATH is empty. |
| `path-missing` | Folders on PATH do not exist. |
| `path-duplicate` | Folders are on PATH more than once. |
| `system-folders` | How many system folders and commands were counted. Linux can list verified catalog programs from these folders. |
| `windows-folders` | Inside WSL: how many Windows folders are on PATH. Their files are not listed. |
| `catalog` | A catalog file was skipped, with the reason. |
| `skills` | The local skill sources file could not be read or validated. |
| `holds-unreadable` | `holds.toml` could not be read. Then no row is held. |
| `mise-list-failed` | `mise ls --global --json` failed. mise's shims are then listed as managed by mise. |
| `mise-shims-not-on-path` | mise has global tools and its shims folder is not on PATH. |
| `wsl-not-windows`, `wsl-missing`, `wsl-failed`, `wsl-muster-missing` | With `--wsl`: not on Windows, no WSL or no distribution, WSL did not start or answer, or muster is not installed inside WSL. |

With `--wsl`, the notes of the WSL system are added too, with the text
starting `WSL (<distribution>):`. New codes may be added.

## An item

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | text | Names the row: system, kind, catalog id or name, and the path found on PATH. Stable while the file stays where it is. Accepted by `muster update`, `muster remove`, `muster adopt`, `muster hold` and `muster unhold`, and the key of a hold in `holds.toml`. |
| `kind` | text | `agent`, `program`, `skill`, `script`, `leftover` or `unknown`. |
| `skill` | object | Only on a skill. Contains `agents`, `description`, a verified GitHub `source` (or null) and optional relative file names in `changes`. The paths refer to folders. Read `status` for the comparison result. Skill rows have no actions or synthetic version numbers. |
| `name` | text | The catalog's name for an identified item, else the command name. |
| `catalog` | text or null | The catalog id when the item is identified, or when a mise tool's row takes a catalog entry's name. |
| `likely` | list of text | Catalog ids that match by name only. The item is not identified as any of them. |
| `system` | object | `kind` and `wsl`, as above. |
| `paths` | object | `found`: the first match on PATH. `real`: the file after following links. `also`: other names that lead to the same program. `shadowed_by`: an earlier file on PATH with the same name, or `null`. |
| `file` | object | `size` in bytes and `modified` as a UTC time, or `null`. |
| `install` | object | `kind`: `file`, `npm`, `folder`, `git`, `mise` (a tool of mise's global config), `uv_tool` (a tool of `uv tool install`), `cargo` (a crate of `cargo install`), `sdkman` (an SDKMAN candidate), `nvm` (a Node.js of nvm), `rustup` (a rustup toolchain) or `unknown`. `package`: the npm package, the mise tool, the Python package of a uv tool, the crate, the SDKMAN candidate (such as `java`), `node` for nvm, or the toolchain's channel for rustup (such as `stable`). `prefix`: the npm folder of an npm package, or the manager's folder for SDKMAN, nvm and rustup. `requested`: for a mise tool, the version its global config asks for, such as `latest` or `3`; for nvm, the line muster keeps to, such as `lts/*` or `v26`; left out for other kinds. |
| `owner` | object | `type`: `itself`, `npm`, `manager`, `user`, `nobody` or `unknown`. A `manager` also has `id` and `name`: a manager adapter (`mise`, `uv-tools`, `cargo`, `sdkman`, `nvm`, `rustup`), a manager the catalog lists (such as `winget` or `scoop`), `system` for a program outside the home folder, or, for a leftover, the catalog entry whose updater left it. |
| `installed` | object | `state`: `read`, `cannot_tell`, `broken` or `none`. `version` when read. `reason` otherwise. |
| `latest` | object | `state`: `read`, `not_checked`, `cannot_tell`, `no_source` or `none`. `version`, `channel` and `source` when read. `reason` otherwise. For a mise tool `source` is `mise`, and `channel` is the version its config asks for unless that is `latest`. For SDKMAN's Java, `channel` is the major version and vendor kept to, such as `21-tem`; for nvm, the line, such as `lts/*`; for rustup, `stable`, `beta` or `nightly`. |
| `status` | object | `word` and `reason`. See below. |
| `evidence` | list | How each fact was learned: `fact`, `value`, `source`. For an unknown Go program, read without running it: `go module`, `go toolchain`, `embedded version`, and `adopt hint` (a `mise use --global github:owner/repo` line) when the module is on GitHub. |
| `actions` | list | What muster offers for the row. Empty when it offers nothing. |
| `held` | object | Only on a held row: `reason`, `version` (the version when it was held) and `since` (when it was held), each text or null. Left out when the row is not held. |

### Status words

| `word` | When |
| --- | --- |
| `current` | Both versions were read and are the same. |
| `update available` | Both versions were read and differ. |
| `not checked` | The latest version could not be asked for: offline, timed out, or the server failed. |
| `cannot tell` | A version could not be read or compared: no published latest version, output not understood, or the installed version is newer than the published one. |
| `broken` | The file does not start, or a link leads nowhere, or inside WSL the name resolves to a Windows file. |
| `no version` | muster reads no version for this row: a script, a leftover, an unknown file, or a program something else manages. |

`reason` says why in words. For `update available` it is "0.166.0 to 0.173.0".

### An action

| Field | Meaning |
| --- | --- |
| `verb` | `update`, `remove` or `adopt` |
| `how` | `run`: a command. `move_aside`: muster moves the file to its restore folder. `delete`: muster deletes the file; only for a leftover of an update. `hint`: muster runs nothing and shows a link, or a command for you to run. `adopt`: muster runs the command, which has a manager (mise, or winget on Windows) install the program, checks that the manager's copy starts, and only then moves the file to its restore folder. |
| `command` | For `run` and `adopt`: the program and its arguments, one per element. Empty otherwise. |
| `text` | For `move_aside`, `delete`, `hint` and `adopt`: what will happen, in words. For `run`: the catalog's note about the command, or null. |
| `display` | Only for a command that runs through a shell, such as SDKMAN's and nvm's, which are shell functions: the command as you would type it, such as `sdk install java 21.0.13.1+2-tem`. `command` then holds `bash -c` with a fixed script and the values as separate arguments. Left out otherwise, so the format stays 1. |

An item can have more than one action with the same verb. A program copied by hand that both winget and mise can take has two `adopt` actions, in the order muster offers them: winget first, then mise. The first is the one `muster adopt` uses when no manager is named; the `a` key asks which. This adds no field: it is still format 1.

Items read from WSL on Windows have no actions.

## The summary

`items` is the number of rows. `current`, `update_available`, `not_checked`,
`cannot_tell`, `broken` and `no_version` count each status and add up to
`items`. A held row is counted under its status as usual. `held` is the
number of held rows, and is left out when none is held. `all_current` is true
only when at least one row has a version and every such row is current or
held.

With `--kind` the items and the summary cover that kind only.

## Example

One item from the test machine in `tests/fixtures/windows`:

```json
{
  "id": "windows:agent:codex:C:\\Users\\sam\\AppData\\Roaming\\npm\\codex.cmd",
  "kind": "agent",
  "name": "Codex CLI",
  "catalog": "codex",
  "likely": [],
  "system": { "kind": "windows", "wsl": null },
  "paths": {
    "found": "C:\\Users\\sam\\AppData\\Roaming\\npm\\codex.cmd",
    "real": "C:\\Users\\sam\\AppData\\Roaming\\npm\\codex.cmd",
    "also": [
      "C:\\Users\\sam\\AppData\\Roaming\\npm\\codex.ps1",
      "C:\\Users\\sam\\AppData\\Roaming\\npm\\codex"
    ],
    "shadowed_by": null
  },
  "file": { "size": 68, "modified": "2026-09-21T14:13:20Z" },
  "install": { "kind": "npm", "package": "@openai/codex", "prefix": "C:\\Users\\sam\\AppData\\Roaming\\npm" },
  "owner": { "type": "npm" },
  "installed": { "state": "read", "version": "0.166.0", "reason": null },
  "latest": { "state": "read", "version": "0.173.0", "channel": null, "source": "registry.npmjs.org", "reason": null },
  "status": { "word": "update available", "reason": "0.166.0 to 0.173.0" },
  "evidence": [
    { "fact": "found", "value": "C:\\Users\\sam\\AppData\\Roaming\\npm\\codex.cmd", "source": "a folder on PATH" }
  ],
  "actions": [
    { "verb": "update", "how": "run", "command": ["C:\\Program Files\\nodejs\\npm.cmd", "install", "-g", "@openai/codex@latest"], "text": null },
    { "verb": "remove", "how": "run", "command": ["C:\\Program Files\\nodejs\\npm.cmd", "uninstall", "-g", "@openai/codex"], "text": null }
  ]
}
```

The full output for both test machines is in `tests/golden/`.

## Exit code

0 unless muster itself failed. Finding updates is not a failure.

## Skill comparison report

`muster skills show <name-or-path> --json` prints a separate report. The
format 1 inventory above keeps skill actions empty and contains no diff
excerpts. The comparison report uses its own `format` number, currently 1.

- `name` and `local` identify the selected skill and environment.
- `copies` lists the comparison base first. Each entry has an environment,
  a path, aliases, agents, an optional manager, a relation to the base and
  a bounded list of changes. These can include private lines from files.
  `linked` and `readable` describe the installation. When known, `mode`
  is `Universal` or `Selective` and `master` gives the resolved path. These
  fields describe the folder layout. They do not prove agent invocation.
- `locations` describes local search folders, their keys, possible readers,
  discovery status and whether each is a default. A missing result alone
  never grants permission to write.
- `preferred` holds the saved local choice, or null. `placements` contains
  local receipts. `notes` explains uncertainty such as an unavailable WSL
  comparison or a missing preferred source.

Treat the report as private. Use [the skills commands](guide.md#compare-and-share)
to create and confirm a fresh plan for each change.
