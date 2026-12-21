//! mise: the tools of its global config, and the shims that start them.
//!
//! Each shim in mise's shims folder is one row: the tool that mise says
//! provides the command. The tool's version comes from `mise ls --global
//! --json`, and the latest versions of all its tools from one call to
//! `mise outdated --global --json`, which keeps to the version each tool's
//! config asks for.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;

use super::{LatestSource, ManagerClaim, manager_actions};
use crate::catalog::{Catalog, Entry, is_mise_tool};
use crate::model::{Evidence, Install, InstallKind, Installed, Latest, Note, Owner};
use crate::platform::{Dirs, SystemKind};
use crate::probe::path_scan::{Found, Scan};
use crate::probe::version::looks_like_version;
use crate::system::{FileKind, RunRequest, System};

/// The catalog id of mise itself.
pub const ID: &str = "mise";

/// How long `mise ls` may take. It reads only files.
const LIST_LIMIT: Duration = Duration::from_secs(5);
/// How long `mise outdated` may take. It asks the web for every tool.
pub const OUTDATED_LIMIT: Duration = Duration::from_secs(30);
/// How much of mise's answer muster keeps.
const OUTPUT_CAP: usize = 1024 * 1024;

/// Added to the reason when mise was refused by GitHub.
pub const RATE_LIMIT: &str =
    "GitHub API rate limit reached; set GITHUB_TOKEN (e.g. export GITHUB_TOKEN=$(gh auth token)).";

/// mise's data folder: `MISE_DATA_DIR`, else its default.
pub fn data_folder(sys: &dyn System, dirs: &Dirs) -> Option<String> {
    let kind = sys.kind();
    let var = |name: &str| sys.env(name).filter(|value| !value.trim().is_empty());
    if let Some(folder) = var("MISE_DATA_DIR") {
        return Some(kind.clean(&folder));
    }
    match kind {
        SystemKind::Linux => {
            var("XDG_DATA_HOME").map(|base| kind.join(&base, "mise")).or_else(|| dirs.expand("~/.local/share/mise"))
        }
        SystemKind::Windows => dirs.expand("{localappdata}/mise"),
    }
}

/// The folder of mise's shims.
pub fn shims_folder(sys: &dyn System, dirs: &Dirs) -> Option<String> {
    data_folder(sys, dirs).map(|folder| sys.kind().join(&folder, "shims"))
}

/// The mise program PATH leads to: its place among the scan's rows when it
/// is one of them, and its path. The catalog still has to identify it.
pub fn find_program(sys: &dyn System, scan: &Scan) -> Option<(Option<usize>, String)> {
    let kind = sys.kind();
    let path = super::on_path(sys, scan, "mise")?;
    let index = scan
        .found
        .iter()
        .position(|found| kind.same(&found.path, &path) || found.also.iter().any(|also| kind.same(also, &path)));
    Some((index, path))
}

/// The last part of a tool's name: `cli` for `aqua:cli/cli`, `biome` for
/// `npm:@biomejs/biome`.
pub fn short_name(tool: &str) -> &str {
    tool.rsplit([':', '/']).next().unwrap_or(tool)
}

/// One tool of mise's global config, as `mise ls` reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    /// The tool as mise names it: `jq`, `aqua:cli/cli`.
    pub name: String,
    pub version: String,
    /// What the config asks for: `latest`, `3`, `1.7`.
    pub requested: Option<String>,
    pub install_path: Option<String>,
    /// The commands its install folder holds.
    pub commands: Vec<String>,
}

impl Tool {
    /// The command that is the tool's own: the one named like the tool,
    /// else the first it has.
    fn main(&self, kind: SystemKind) -> String {
        let short = short_name(&self.name);
        let own = self.commands.iter().any(|command| kind.name_key(command) == kind.name_key(short));
        match self.commands.first() {
            Some(first) if !own => first.clone(),
            _ => short.to_string(),
        }
    }
}

/// One entry of `mise ls --global --json`.
#[derive(Deserialize)]
struct Listed {
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    requested_version: Option<String>,
    #[serde(default)]
    install_path: Option<String>,
    #[serde(default)]
    installed: bool,
    #[serde(default)]
    active: bool,
}

/// What muster read about mise.
pub struct Inventory {
    /// The mise program, when the catalog identified it.
    pub program: Option<String>,
    shims: String,
    tools: Vec<Tool>,
}

impl Inventory {
    /// Reads mise's global tools. Without an identified mise program there
    /// are none, and its shims are only listed as managed by mise.
    pub fn load(sys: &dyn System, dirs: &Dirs, program: Option<String>, notes: &mut Vec<Note>) -> Option<Inventory> {
        let kind = sys.kind();
        let data = data_folder(sys, dirs)?;
        let shims = kind.join(&data, "shims");
        let mut tools = match program.as_deref().map(|program| list_tools(sys, program)) {
            None => Vec::new(),
            Some(Ok(tools)) => tools,
            Some(Err(reason)) => {
                notes.push(Note::new(
                    "mise-list-failed",
                    format!(
                        "muster could not read mise's global tools: {reason}. Its shims are listed as managed by mise."
                    ),
                ));
                Vec::new()
            }
        };
        for tool in &mut tools {
            if let Some(path) = &tool.install_path {
                tool.commands = commands_in(sys, path);
            }
        }
        if !tools.is_empty() && !reachable(sys, &data, &shims) {
            let count = tools.len();
            let noun = if count == 1 { "tool" } else { "tools" };
            let how = match kind {
                SystemKind::Linux => format!("in your shell's startup file: export PATH=\"{shims}:$PATH\""),
                SystemKind::Windows => {
                    "to your user Path in the Windows settings for environment variables.".to_string()
                }
            };
            notes.push(Note::new(
                "mise-shims-not-on-path",
                format!(
                    "mise has {count} global {noun}, and its shims folder {shims} is not on PATH, so their \
                     commands do not start here. Add the folder {how}"
                ),
            ));
        }
        Some(Inventory { program, shims, tools })
    }

    /// The tool that provides a command.
    fn tool_for(&self, kind: SystemKind, command: &str) -> Option<&Tool> {
        let key = kind.name_key(command);
        let provides = |tool: &&Tool| tool.commands.iter().any(|known| kind.name_key(known) == key);
        let named = |tool: &&Tool| kind.name_key(short_name(&tool.name)) == key;
        let tools = || self.tools.iter();
        tools()
            .find(|tool| provides(tool) && named(tool))
            .or_else(|| tools().find(provides))
            .or_else(|| tools().find(named))
    }

    /// Claims a shim of mise, or a file in a tool's install folder when
    /// `mise activate` put that folder on PATH.
    pub fn claim<'a>(&self, sys: &dyn System, catalog: &'a Catalog, found: &Found) -> Option<ManagerClaim<'a>> {
        let kind = sys.kind();
        let owner = Owner::Manager { id: ID.to_string(), name: "mise".to_string() };
        let in_shims = kind.same(&found.folder, &self.shims);
        let tool = if in_shims {
            self.tool_for(kind, &found.name)
        } else {
            self.tools
                .iter()
                .find(|tool| tool.install_path.as_ref().is_some_and(|path| kind.is_under(&found.path, path)))
        };
        let Some(tool) = tool else {
            return in_shims.then(|| ManagerClaim::passive(owner, found, "managed by mise".to_string()));
        };
        // An npm global installed inside mise's Node keeps npm's ownership
        // instead of becoming a passive companion of Node.
        let is_node = short_name(&tool.name).eq_ignore_ascii_case("node");
        if is_node
            && !in_shims
            && !matches!(found.name.to_ascii_lowercase().as_str(), "node" | "npm" | "npx" | "corepack")
            && super::npm::locate(sys, found, None).is_some()
        {
            return None;
        }

        let entry = catalog_entry(kind, catalog, tool, &found.name);
        let place = if in_shims {
            format!("its shim is in {}", self.shims)
        } else {
            format!("it is in the tool's folder {}", tool.install_path.clone().unwrap_or_default())
        };
        let mut evidence = vec![Evidence::new(
            "identified",
            format!("mise tool {}", tool.name),
            format!("{place}, and `mise ls --global --json` names the tool"),
        )];
        if let Some(entry) = entry {
            let why = if entry.is_mise_tool(&tool.name) {
                "the catalog names this mise tool"
            } else {
                "the catalog entry with this command name"
            };
            evidence.push(Evidence::new("catalog", entry.name.clone(), why));
        }
        evidence.push(Evidence::new("owner", "mise", "it is a tool of mise's global config"));
        let installed = if looks_like_version(&tool.version) {
            evidence.push(Evidence::new("installed version", tool.version.clone(), "`mise ls --global --json`"));
            Installed::read(tool.version.clone())
        } else {
            Installed::cannot_tell(format!("mise names the version {:?}, which is not a version", tool.version))
        };
        if let Some(requested) = &tool.requested {
            evidence.push(Evidence::new("requested", requested.clone(), "mise's global config"));
        }
        let name = tool.name.as_str();
        let actions = manager_actions(
            self.program.as_deref(),
            "mise",
            Some(&["upgrade", "--global", name]),
            &["unuse", "--global", "--no-prune", name],
        );
        Some(ManagerClaim {
            group: format!("mise:{name}"),
            main: tool.main(kind),
            display_name: None,
            entry,
            owner,
            install: Install {
                kind: InstallKind::Mise,
                package: Some(tool.name.clone()),
                prefix: None,
                requested: tool.requested.clone(),
            },
            installed,
            evidence,
            latest: LatestSource::Mise(tool.clone()),
            actions,
            passive: None,
        })
    }
}

/// The catalog entry a tool's row is shown as: the one that names the tool,
/// else the only one with the command's name.
fn catalog_entry<'a>(kind: SystemKind, catalog: &'a Catalog, tool: &Tool, command: &str) -> Option<&'a Entry> {
    if let Some(entry) = catalog.entries.iter().find(|entry| entry.is_mise_tool(&tool.name)) {
        return Some(entry);
    }
    match catalog.entries_named(kind, command).as_slice() {
        [only] => Some(only),
        _ => None,
    }
}

/// True when PATH has mise's shims, or a tool folder that `mise activate`
/// put there.
fn reachable(sys: &dyn System, data: &str, shims: &str) -> bool {
    let kind = sys.kind();
    let installs = kind.join(data, "installs");
    let path = sys.env("PATH").unwrap_or_default();
    kind.split_list(&path).iter().any(|folder| kind.same(folder, shims) || kind.is_under(folder, &installs))
}

/// The commands in a tool's install folder and its `bin` folder.
fn commands_in(sys: &dyn System, install_path: &str) -> Vec<String> {
    let kind = sys.kind();
    let mut commands: Vec<String> = Vec::new();
    for folder in [kind.join(install_path, "bin"), install_path.to_string()] {
        for name in sys.list(&folder).unwrap_or_default() {
            let Some((command, _)) = kind.command_of(&name) else { continue };
            let runs = sys.info(&kind.join(&folder, &name)).is_ok_and(|info| match info.kind {
                FileKind::File => info.executable,
                FileKind::Link => true,
                FileKind::Folder | FileKind::Other => false,
            });
            if runs && !commands.iter().any(|known| kind.name_key(known) == kind.name_key(&command)) {
                commands.push(command);
            }
        }
    }
    commands
}

/// Runs mise and returns what it printed. On a failure, the reason.
fn ask(sys: &dyn System, program: &str, args: &[&str], limit: Duration) -> Result<Vec<u8>, String> {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let shown = format!("mise {}", args.join(" "));
    let request = RunRequest { program, args: &args, time_limit: limit, output_cap: OUTPUT_CAP };
    let output = sys.run(&request).map_err(|error| format!("`{shown}` could not be started: {error}"))?;
    if output.timed_out {
        return Err(format!("`{shown}` did not answer within {} seconds", limit.as_secs()));
    }
    if output.code != Some(0) {
        let said = String::from_utf8_lossy(&output.stderr).to_lowercase();
        let code = output.code.map_or("no exit code".to_string(), |code| format!("exit code {code}"));
        let mut reason = format!("`{shown}` ended with {code}");
        if said.contains("403") || said.contains("rate limit") {
            reason = format!("{reason}; {RATE_LIMIT}");
        }
        return Err(reason);
    }
    Ok(output.stdout)
}

/// The tools of mise's global config that are installed, one version each.
fn list_tools(sys: &dyn System, program: &str) -> Result<Vec<Tool>, String> {
    let answer = ask(sys, program, &["ls", "--global", "--json"], LIST_LIMIT)?;
    let listed: BTreeMap<String, Vec<Listed>> = serde_json::from_slice(&answer)
        .map_err(|_| "the answer of `mise ls --global --json` is not the JSON muster expects".to_string())?;
    let mut tools = Vec::new();
    for (name, versions) in listed {
        // A name that could be read as an option, or as more than one
        // argument, is not passed to mise.
        if !is_mise_tool(&name) {
            continue;
        }
        let installed = || versions.iter().filter(|listed| listed.installed);
        let Some(chosen) = installed().find(|listed| listed.active).or_else(|| installed().next()) else { continue };
        let Some(version) = chosen.version.clone().filter(|version| !version.trim().is_empty()) else { continue };
        tools.push(Tool {
            name,
            version,
            requested: chosen.requested_version.clone().filter(|requested| !requested.trim().is_empty()),
            install_path: chosen.install_path.clone(),
            commands: Vec::new(),
        });
    }
    Ok(tools)
}

/// The mise tools whose latest versions one call reads.
#[derive(Clone, Debug)]
pub struct LatestBatch {
    /// The mise program.
    pub program: String,
    pub tools: Vec<BatchTool>,
}

#[derive(Clone, Debug)]
pub struct BatchTool {
    /// The row's id.
    pub id: String,
    pub tool: String,
    /// The installed version.
    pub version: String,
    pub requested: Option<String>,
}

/// The channel shown beside a latest version: what the config asks for,
/// unless that is simply the newest.
fn channel_of(requested: &Option<String>) -> Option<String> {
    requested.clone().filter(|requested| requested != "latest")
}

/// Reads the latest version of every tool with one `mise outdated` call.
/// A tool mise does not list is at the newest version its config allows.
/// When the call fails, no tool is called current.
pub fn check_latest(sys: &dyn System, batch: &LatestBatch) -> Vec<(String, Latest, Vec<Evidence>)> {
    let command = "`mise outdated --global --json`";
    let answer = ask(sys, &batch.program, &["outdated", "--global", "--json"], OUTDATED_LIMIT).and_then(|answer| {
        serde_json::from_slice::<BTreeMap<String, serde_json::Value>>(&answer)
            .map_err(|_| format!("the answer of {command} is not the JSON muster expects"))
    });
    batch
        .tools
        .iter()
        .map(|tool| {
            let outdated = match &answer {
                Ok(outdated) => outdated,
                Err(reason) => return (tool.id.clone(), Latest::not_checked(reason.clone()), Vec::new()),
            };
            let (version, source) = match outdated.get(&tool.tool) {
                None => (
                    tool.version.clone(),
                    format!("{command} does not list the tool, so it is the newest its config allows"),
                ),
                Some(entry) => match entry.get("latest").and_then(serde_json::Value::as_str) {
                    Some(version) => (version.to_string(), format!("{command} names it")),
                    None => {
                        let reason = format!("{command} lists {} without a latest version", tool.tool);
                        return (tool.id.clone(), Latest::not_checked(reason), Vec::new());
                    }
                },
            };
            if !looks_like_version(&version) {
                let reason = format!("mise names the latest version {version:?}, which is not a version");
                return (tool.id.clone(), Latest::cannot_tell(reason), Vec::new());
            }
            let mut latest = Latest::read(version.clone());
            latest.source = Some("mise".to_string());
            latest.channel = channel_of(&tool.requested);
            (tool.id.clone(), latest, vec![Evidence::new("latest version", version, source)])
        })
        .collect()
}

/// mise as the manager that takes over programs copied by hand:
/// `mise use --global <tool>@<spec>` installs the tool and adds it to the
/// global config, and its shim starts it.
pub struct Adoption;

impl super::Adopter for Adoption {
    fn name(&self) -> &'static str {
        "mise"
    }

    fn homepage(&self) -> &'static str {
        "https://mise.jdx.dev"
    }

    fn summary(&self) -> &'static str {
        "user-scope, no UAC, version pinning"
    }

    fn package_word(&self) -> &'static str {
        "mise tool"
    }

    fn package(&self, entry: &Entry) -> Option<String> {
        entry.mise.clone().filter(|tool| is_mise_tool(tool))
    }

    fn install_command(&self, program: &str, package: &str, spec: &str) -> Vec<String> {
        vec![program.to_string(), "use".to_string(), "--global".to_string(), format!("{package}@{spec}")]
    }

    fn undo_command(&self, package: &str) -> String {
        format!("mise unuse --global {package}")
    }

    fn asks_while_running(&self) -> bool {
        false
    }
}

impl Adoption {
    /// How to put mise's shims folder on PATH, in words. The line to copy
    /// goes last.
    pub fn path_advice(&self, sys: &dyn System, dirs: &Dirs, folder: &str) -> String {
        let kind = sys.kind();
        // The folder as the user would write it: from the home folder, or
        // from the local application data folder on Windows.
        let written = |base: Option<String>, name: &str| {
            let base = base.filter(|base| kind.is_under(folder, base))?;
            let rest = folder.get(base.len()..)?;
            Some(format!("{name}{rest}"))
        };
        match kind {
            SystemKind::Linux => {
                let shown = written(dirs.home.clone(), "$HOME").unwrap_or_else(|| folder.to_string());
                format!(
                    "Add this line to your shell's startup file (such as ~/.bashrc), then open a new terminal: \
                     export PATH=\"{shown}:$PATH\""
                )
            }
            SystemKind::Windows => {
                let shown =
                    written(dirs.expand("{localappdata}"), "%LOCALAPPDATA%").unwrap_or_else(|| folder.to_string());
                format!(
                    "Add this folder to your user Path in the Windows settings for environment variables, then \
                     open a new terminal: {shown}"
                )
            }
        }
    }
}

/// The shell startup file that gets the line putting mise's shims on PATH,
/// on Linux.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileTarget {
    /// The file as the user would write it: `~/.bashrc`.
    pub display: String,
    /// The file's full path.
    pub path: String,
    /// The line that goes into it.
    pub line: String,
}

/// The line muster writes above the one it adds to a startup file.
const PROFILE_MARK: &str = "# Added by muster for mise shims";

/// The startup file of the user's shell (`$SHELL`): `~/.zshrc` for zsh,
/// `~/.config/fish/config.fish` for fish, `~/.bashrc` for bash and any other
/// shell. None on Windows, without a home folder, or for a shims folder that
/// cannot be written into a shell's line as it is.
pub fn profile_target(sys: &dyn System, dirs: &Dirs, shims: &str) -> Option<ProfileTarget> {
    let kind = sys.kind();
    if kind != SystemKind::Linux {
        return None;
    }
    let home = dirs.home.clone()?;
    let shell = sys.env("SHELL").unwrap_or_default();
    let shell = shell.rsplit('/').next().unwrap_or_default();
    let usual = kind.same(shims, &kind.join(&home, ".local/share/mise/shims"));
    let fish = shell == "fish";
    let folder = if usual {
        "$HOME/.local/share/mise/shims".to_string()
    } else if shims.chars().any(|letter| letter.is_control() || "\"'$`\\".contains(letter)) {
        return None;
    } else if fish {
        format!("'{shims}'")
    } else {
        shims.to_string()
    };
    let (display, line) = match shell {
        "zsh" => ("~/.zshrc", format!("export PATH=\"{folder}:$PATH\"")),
        "fish" => ("~/.config/fish/config.fish", format!("fish_add_path {folder}")),
        _ => ("~/.bashrc", format!("export PATH=\"{folder}:$PATH\"")),
    };
    let path = dirs.expand(display)?;
    Some(ProfileTarget { display: display.to_string(), path, line })
}

/// Puts mise's shims folder on PATH for new terminals: a line in the shell's
/// startup file on Linux, the user's Path on Windows. This process's PATH
/// gets it too, so the rows read next find mise's shims. Returns what was
/// done, in words.
pub fn ensure_shims_on_path(sys: &dyn System, dirs: &Dirs, shims: &str) -> Result<String, String> {
    if sys.kind() == SystemKind::Windows {
        let added = sys
            .add_user_path(shims)
            .map_err(|error| format!("{shims} could not be added to your Windows user PATH: {error}"))?;
        sys.prepend_path(shims);
        return Ok(if added {
            "Added mise shims to your Windows user PATH. Open a new terminal for other shells.".to_string()
        } else {
            "mise shims are already in your Windows user PATH.".to_string()
        });
    }
    let target = profile_target(sys, dirs, shims)
        .ok_or_else(|| "muster does not know which shell startup file to change".to_string())?;
    let shown = &target.display;
    let content = match sys.read(&target.path, 1024 * 1024) {
        Ok(content) => Some(String::from_utf8_lossy(&content).into_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("{shown} could not be read: {error}")),
    };
    let present = content
        .as_deref()
        .is_some_and(|text| text.contains(shims) || text.contains("mise/shims") || text.contains("mise activate"));
    if present {
        sys.prepend_path(shims);
        return Ok(format!("mise shims are already in {shown} (run `source {shown}` or open a new terminal)."));
    }
    let failed = |error: std::io::Error| format!("{shown} could not be changed: {error}");
    let block = format!("{PROFILE_MARK}\n{}\n", target.line);
    match content {
        Some(text) => {
            let lead = if text.is_empty() || text.ends_with('\n') { "\n" } else { "\n\n" };
            sys.append(&target.path, format!("{lead}{block}").as_bytes()).map_err(failed)?;
        }
        None => {
            if let Some(folder) = sys.kind().parent(&target.path) {
                sys.create_folder(&folder).map_err(failed)?;
            }
            sys.write_new(&target.path, block.as_bytes()).map_err(failed)?;
        }
    }
    sys.prepend_path(shims);
    Ok(if target.line.starts_with("fish_add_path") {
        format!("Added mise shims to {shown}. Open a new terminal.")
    } else {
        format!("Added mise shims to {shown}. Run `source {shown}` or open a new terminal.")
    })
}

/// The command that removes all installed versions of a tool and its shim
/// after `mise unuse`.
pub fn uninstall_command(program: &str, tool: &str) -> Option<Vec<String>> {
    is_mise_tool(tool)
        .then(|| vec![program.to_string(), "uninstall".to_string(), "--all".to_string(), tool.to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_tool_by_the_last_part_of_its_name() {
        assert_eq!(short_name("jq"), "jq");
        assert_eq!(short_name("aqua:cli/cli"), "cli");
        assert_eq!(short_name("npm:@biomejs/biome"), "biome");
        assert_eq!(short_name("cargo:ripgrep"), "ripgrep");
    }

    #[test]
    fn the_newest_channel_is_not_shown() {
        assert_eq!(channel_of(&Some("latest".to_string())), None);
        assert_eq!(channel_of(&Some("3".to_string())).as_deref(), Some("3"));
        assert_eq!(channel_of(&None), None);
    }

    #[test]
    fn uninstall_needs_a_plain_tool_name() {
        assert_eq!(
            uninstall_command("/bin/mise", "jq"),
            Some(vec!["/bin/mise".to_string(), "uninstall".to_string(), "--all".to_string(), "jq".to_string()])
        );
        assert_eq!(uninstall_command("/bin/mise", "-rf"), None);
    }
}
