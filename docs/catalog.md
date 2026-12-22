# The catalog

The catalog is the list of agents, programs and managers that muster knows.
It is data. Adding an agent or a program means adding an entry to a file. No
change to the program is needed.

Run `muster catalog` to see which files were read and whether each passed its
checks.

## Where the files are

| What | Where |
| --- | --- |
| Built-in entries | Compiled into muster from `catalog/agents.toml`, `catalog/programs.toml` and `catalog/managers.toml` in this repository. |
| Your entries on Windows | Every `*.toml` file in `%AppData%\muster\catalog\` |
| Your entries on Linux | Every `*.toml` file in `~/.config/muster/catalog/` (or `$XDG_CONFIG_HOME/muster/catalog/`) |

Your files are read after the built-in ones, in name order. An entry of yours
with the same `id` as a built-in entry replaces it.

A file that fails a check is skipped whole. The other files are still used.
`muster catalog` names the file and the reason and exits with code 1, and
`muster list` shows a note.

## A first example

A small npm package with a command:

```toml
format = 1

[[program]]
id = "semver-cli"
name = "semver (npm)"
commands = ["semver"]
homepage = "https://www.npmjs.com/package/semver"

  [[program.install]]
  kind = "npm"
  package = "semver"

  [program.latest]
  source = "npm"
  package = "semver"
```

A program copied by hand, identified by a text inside its file:

```toml
format = 1

[[program]]
id = "ripgrep"
name = "ripgrep"
commands = ["rg"]
homepage = "https://github.com/BurntSushi/ripgrep/releases"

  [[program.install]]
  kind = "file"
  contains = "ripgrep/"
  version_args = ["--version"]
  version_pattern = '^ripgrep (\S+)'

  [program.latest]
  source = "github"
  repo = "BurntSushi/ripgrep"
```

A private npm package. Its name is sent to its own registry and never to the
public one:

```toml
format = 1

[[agent]]
id = "corp-agent"
name = "Corp Agent"
commands = ["corp-agent"]

  [[agent.install]]
  kind = "npm"
  package = "@corp/agent"

  [agent.latest]
  source = "npm"
  package = "@corp/agent"
  registry = "https://npm.corp.example"
```

## The rule for identifying a program

A file is identified only when its name is one of the entry's `commands` **and**
one more sign matches. A file that matches by name alone is listed as "likely
X, not confirmed". It gets no version and no actions, and muster never runs it.

The signs:

| Field | The sign |
| --- | --- |
| `kind = "npm"` with `package` | The command leads into the npm global folder, and the package's `package.json` there names this package. |
| `path` | The file is at the place the program's own installer puts it. |
| `link_into` | The file is a link into a folder that matches this pattern. |
| `contains` | This text is found inside the file. At least 6 characters. |

Every install needs at least one sign. The signs of one install are
alternatives: any one of them identifies the file. So an install with an
`update` command that is right only in its installer's folder, such as Atuin's
`~/.atuin/bin/atuin`, should use `path` alone. A `contains` there would also
match a copy made by hand anywhere else, and give it that update command. Put
the `contains` sign on a second install without `update`, as the `atuin`
entry does; such a copy can then be adopted by mise.

A file in your own PATH folders that no entry identifies is listed under
unknown programs. muster never runs it. When it is a Go program, muster reads
the build information that Go writes into the file: the module, the Go version
and the version built in. These are shown as facts, and when the module is a
GitHub repository muster shows the `mise use --global github:owner/repo` line
that could manage it. That line is a suggestion for you, or for an entry of
your own; muster asks no server about it.

## Fields of an entry

An entry starts with `[[agent]]` or `[[program]]`. The two differ only in the
group the row is listed under.

| Field | Needed | Meaning |
| --- | --- | --- |
| `id` | yes | A short name, unique in the catalog. Used in `muster update <id>`. |
| `name` | yes | The name shown in the list. |
| `commands` | yes | The command names, as plain names without a path or an extension. Two entries may share a name (two programs are called `fly`); the sign tells them apart. |
| `homepage` | no | An https address, shown when muster has no update command. |
| `winget` | no | The program's id in winget, such as `GitHub.cli`. When the program is installed for all users on Windows and `winget` is on PATH, muster offers `winget upgrade --id <id> --exact` on the terminal (Windows prompts for UAC permission for the installer each time). When `winget` is not on PATH, muster shows the command as a hint. A copy you made by hand in your home folder can be handed to winget with `muster adopt` (`winget install --id <id> --exact`); a copy in winget's own folders is updated and removed through winget. Letters, digits and `._+-` only. |
| `settings` | no | Folders with the program's settings. muster never touches them. It names them when the program is removed. |
| `mise` | no | The program's tool name in mise, such as `gh` or `aqua:cli/cli`. A mise shim of this tool is shown with the entry's name; mise stays its owner, and its update and removal go through mise. It also lets `muster adopt` hand a copy of the program you made by hand to mise; see below. Letters, digits and `._+-/:@` only, not starting with `-`. |
| `uv_tool` | no | The package in a uv tool receipt, such as `freehand-ai`. Both the command and the package must match. uv keeps ownership of the installation. |
| `install` | unless `uv_tool` is given | One or more ways the program can be installed. See below. |
| `latest` | yes | Where the latest version is published. See below. |

### `[[agent.install]]` or `[[program.install]]`

| Field | Meaning |
| --- | --- |
| `kind` | `"file"` (one file), `"npm"` (an npm global package), `"folder"` (the program's own managed folder) or `"git"` (a git checkout). |
| `system` | `"windows"` or `"linux"`. Both when left out. |
| `package` | The npm package name. Needed for `kind = "npm"`. |
| `path`, `link_into`, `contains` | The signs described above. |
| `version_file` | A file that holds the installed version and nothing else. Read without running anything. |
| `version_args` | The arguments that make the program print its version, as a list. |
| `version_pattern` | A pattern whose first group is the version in that output. When left out, the first thing that looks like a version is taken. |
| `version_seconds` | How many seconds the program gets to print its version, from 1 to 30. 5 when left out. For a program that is slow to start. |
| `update` | The arguments of the program's own update command, as a list. |
| `update_value` | A value the update command needs and the program's own settings file holds, such as the name of a target: `{ name = "target", file = "~/.flyrc", pattern = '...' }`. `name` is one lower-case word; write it in curly brackets in `update` where the value goes (`["-t", "{target}", "sync"]`). Each match of the first group of `pattern` in `file` is one value. With exactly one value muster offers the command. With none or several it shows the command for you to fill in. |
| `update_note` | One line shown with the update, for a program whose update does not simply fetch the newest release. |
| `leftovers` | Names of files an updater leaves beside the program. `*` stands for any text. |
| `bundled` | Other commands the install puts in the same folder. They are listed as "comes with X". |

Path patterns may use `~` for the home folder, `*` for any text in one path
part, `{version}` for a part that is the installed version, and on Windows
`{appdata}`, `{localappdata}`, `{programfiles}`, `{programfiles86}`,
`{programdata}` and `{systemroot}`.

For an npm package the version comes from the package's `package.json`, and
update and removal go through the npm found on PATH. Nothing else is needed.

### `[agent.latest]` or `[program.latest]`

| `source` | Other fields | What muster asks |
| --- | --- | --- |
| `"npm"` | `package`, and if needed `tag` (default `latest`) and `registry` | The package's tags at the registry. The publisher's tag is used, not the highest number. |
| `"text"` | `url` | An https address that returns the version and nothing else. |
| `"github"` | `repo` as `owner/name`, and if needed `tag_prefix` | Where `releases/latest` redirects to. No sign-in and no API limit. |
| `"none"` | none | Nothing. The row says "cannot tell: no published latest version". |

A `text` address may contain `{channel}`. Then `channel_file` (a JSON file),
`channel_key` (a key in it) and `channel_default` say which channel the user
is on.

`concourse_flyrc` (Concourse `fly` only) names the `~/.flyrc` that lists
fly's targets. `fly` has to match the server it talks to, so when the
`api:` addresses of its targets name exactly one server, the latest version
is the one that server runs, read from `<api>/api/v1/info`. When that server
does not answer, the row is "not checked"; muster does not fall back to the
newest release then. With no target, or targets on two or more servers, the
`github` source is read as usual.

## Managers and system folders

`[[manager]]` entries name the folders that another installer owns. A file in
such a folder is listed as "managed by" that manager, and muster offers no
action on it, unless one of the seven managers below claims it from its own
records. The `sdkman`, `nvm` and `cargo` folder entries stay in
`catalog/managers.toml` for the files their adapters do not claim, such as a
candidate whose `current` link is broken. This holds also for a file a program entry identifies, when its
install is a single file with no `update` command: it is the manager's, not a
hand copy, so it is not moved aside or adopted. One exception: a file in
winget's folders (`Links` and `Packages` under
`%LOCALAPPDATA%\Microsoft\WinGet`) whose entry has a `winget` id is updated
with `winget upgrade --id <id> --exact` and removed with
`winget uninstall --id <id> --exact`. In the interactive inventory, these
commands use the [embedded terminal](guide.md#while-an-update-runs).

```toml
[[manager]]
id = "scoop"
name = "Scoop"

  [manager.folders]
  windows = ["~/scoop/shims"]
```

A manager whose commands are links into its own folders, such as pipx, uses
`link_into` instead of, or beside, `folders`: a link on PATH that leads into
one of those folders is "managed by" it. Both take a list per system
(`windows`, `linux`). A folder whose last part is `shims` holds launchers
that all lead to one program; its files are never merged into one row by the
target of their links.

`[system_folders]` lists folders owned by the operating system. Muster
counts their commands. On Linux and WSL, it also lists a program such as
Yazi when its first match on PATH is in a system folder and the catalog
verifies the executable by its contents. This requires a `file` install
with a `contains` marker, no `path` or `link_into` match and no self-update
command. Update system copies through the manager that installed them.

Muster can identify installations from the seven managers below without
individual catalog entries. It verifies mise before asking it to list
tools and verifies winget before checking the versions it offers.

| Manager | What muster reads | Update and removal |
| --- | --- | --- |
| mise | `mise ls --global --json`, once, and only when the `mise` entry identifies the file. Each shim is the tool that provides the command. Latest versions come from one `mise outdated --global --json`, which keeps to the version the config asks for. | `mise upgrade --global <tool>`; `mise unuse --global --no-prune <tool>`, then `mise uninstall --all <tool>` |
| npm | The global package's `package.json`, registry settings in `.npmrc`, environment and catalog. Private packages stay off the public registry. Unsafe or conflicting registry settings disable checks and updates. Custom registry updates include the registry used for the check. | `npm install -g <package>@latest` with `--registry` for a custom registry, `npm uninstall -g <package>` |
| uv tool | `uv-receipt.toml` and the package's `METADATA` in uv's tools folder (`UV_TOOL_DIR`). Local, Git and private sources skip public PyPI checks. Freehand (`freehand-ai`) appears in Agents and stays managed by uv. | `uv tool upgrade <package>`, `uv tool uninstall <package>` |
| cargo | `.crates2.json` in the installation root selected by `CARGO_INSTALL_ROOT`, Cargo's `install.root` or the Cargo home directory. A catalog match keeps Cargo's ownership and commands. | `cargo install --root <root> <crate>` (crates.io only), `cargo uninstall --root <root> <crate>` |
| SDKMAN (Linux) | The `current` link of each candidate in SDKMAN's folder (`SDKMAN_DIR`, else `~/.sdkman`); the version is the name of the folder it leads to. The command named like the candidate gets the row (`java` as "Java"); `javac` and the others come with it. Latest versions come from `api.sdkman.io`: for Java, the newest build of the installed major version and vendor (`21.0.11-tem` stays on 21 and Temurin); for other candidates, SDKMAN's default version. | `sdk install <candidate> <version>` and `sdk default`, run through bash with SDKMAN's `sdkman-init.sh`; `sdk uninstall <candidate> <version>`. Java is updated only once the exact build is known. |
| nvm | The `versions/node/v<version>` folder a `node` on PATH is in, under nvm's folder (`NVM_DIR`, else `~/.nvm`), and the `alias/default` file. The alias picks the line: `lts/*`, an LTS name such as `lts/jod`, `node`, or a major version; with no alias, or a pinned version, the installed major version. nvm-windows (`NVM_HOME`) is read the same way from its folders. Latest versions come from `nodejs.org/dist/index.tab`; pre-releases are skipped. Global npm packages in the same folder stay npm's. | `nvm install --lts --reinstall-packages-from=<installed>` (or the exact version and `nvm alias default` for a pinned one), run through bash with `nvm.sh`; on Windows `nvm install <version>`, then `nvm use <version>`, which can ask for UAC permission. After an update, muster puts the new folder first on PATH for itself; open shells keep the old version. `nvm uninstall <version>` only when another version is installed and the default does not pin this one. |
| rustup | `settings.toml` in rustup's home (`RUSTUP_HOME`) for the default toolchain, and its `multirust-channel-manifest.toml` for the version. rustup's proxies in cargo's `bin` folder are one "Rust" row: links to `rustup` on Linux, copies of `rustup.exe` on Windows. Latest versions come from `static.rust-lang.org` for `stable`, `beta` and `nightly`; a dated or numbered toolchain has none. | `rustup update <channel>`. Removal is shown, not run: `rustup self uninstall`. |

A command of an install that has a row of its own is listed as "comes with"
that row.

## What the checks refuse

| The mistake | What muster says |
| --- | --- |
| `format` is missing, is not a number, or is newer than this muster reads | The file is skipped. For a newer number: "A newer muster is needed." |
| `update` or `version_args` written as one string | Supply each argument separately. Shell pipelines and command chaining are unsupported. |
| A command written with a path, a space or an extension | "must be a plain name" |
| An address that does not start with `https://` | "must be an https address" |
| An install with no sign | "needs a sign that identifies the program" |
| `contains` shorter than 6 characters | "at least 6 characters" |
| An id used twice in one file | "the id ... is used twice" |
| A pattern without a group | "needs a group" |
| An `update_value` whose name is not in curly brackets in any argument of `update` | "no argument of `update` has {name}" |
| `version_seconds` below 1 or above 30 | "must be from 1 to 30" |
| A field muster does not know | The field is named. |

## What muster does with an entry

*   A version probe uses the entry's arguments, closes standard input,
    waits up to 5 seconds by default (`version_seconds` can raise this to
    30) and keeps at most 64 KB per output stream.
*   Version checks can contact the catalog's release source or the
    manager's registry. Use `--offline` to skip online checks.
*   It runs `update` and removal commands only after showing the exact
    command and getting a "yes".
*   It offers `adopt` only for a program identified by an entry with a
    `mise` field, or on Windows a `winget` field, whose file is in your home
    folder (or is a link there to a file there), that nothing else manages
    and that does not update itself. The tool or id comes from those fields
    only; muster never guesses one from the file name. It runs
    `mise use --global <tool>@<version>` or
    `winget install --id <id> --exact`, checks that the manager's copy
    starts with the install's `version_args`, and only then moves your copy
    to the restore folder. On Windows, when both managers are on PATH, both
    are offered and winget comes first.
*   It reads at most 256 KB of the `file` of an `update_value` and keeps
    only the values the pattern matches. A value that starts with `-` is
    left out, so that the program cannot read it as an option.
