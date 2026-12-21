//! Candidates installed with SDKMAN: Java, Gradle, Maven, Kotlin and the
//! rest, on Linux.
//!
//! SDKMAN keeps each candidate in `~/.sdkman/candidates/<candidate>`: one
//! folder for each installed version, and a link `current` to the version in
//! use. `current/bin` is on PATH. The installed version is the name of the
//! folder `current` leads to, so nothing is run while scanning.
//!
//! `sdk` is a shell function that `bin/sdkman-init.sh` defines. muster runs
//! it through bash with a script that never changes: SDKMAN's folder, the
//! candidate and the version are passed to bash as arguments, never written
//! into the script.
//!
//! Java is updated within its major version and vendor only: 21.0.11-tem
//! goes to the newest 21 build of Temurin, never to 25. The exact build is
//! known only after the latest-version check, so until then the update is a
//! hint and not a command.

use super::{LatestSource, ManagerClaim, find_bash, is_safe_token};
use crate::latest::{self, LIMIT};
use crate::model::{Action, Evidence, How, Install, InstallKind, Installed, Latest, Owner, Verb};
use crate::platform::{Dirs, SystemKind};
use crate::probe::LatestJobKind;
use crate::probe::path_scan::{Found, Scan};
use crate::probe::version::looks_like_version;
use crate::system::{FileKind, System, exists, resolve};

pub const ID: &str = "sdkman";
const NAME: &str = "SDKMAN";
const API: &str = "https://api.sdkman.io/2";

/// Installs version $3 of candidate $2 and makes it the one in use. `sdk
/// default` also points `current` at it when the version was installed
/// already.
const INSTALL: &str = r#"export SDKMAN_DIR="$1" && source "$SDKMAN_DIR/bin/sdkman-init.sh" && sdkman_auto_answer=true sdk install "$2" "$3" && sdk default "$2" "$3""#;
/// Upgrades candidate $2 to SDKMAN's default version.
const UPGRADE: &str =
    r#"export SDKMAN_DIR="$1" && source "$SDKMAN_DIR/bin/sdkman-init.sh" && sdkman_auto_answer=true sdk upgrade "$2""#;
/// Uninstalls version $3 of candidate $2.
const UNINSTALL: &str =
    r#"export SDKMAN_DIR="$1" && source "$SDKMAN_DIR/bin/sdkman-init.sh" && sdk uninstall "$2" "$3""#;

/// SDKMAN's folder: `SDKMAN_DIR`, else `~/.sdkman`.
pub fn root_folder(sys: &dyn System, dirs: &Dirs) -> Option<String> {
    match sys.env("SDKMAN_DIR").filter(|value| !value.trim().is_empty()) {
        Some(folder) => Some(sys.kind().clean(&folder)),
        None => dirs.expand("~/.sdkman"),
    }
}

/// The command that is a candidate's own, and the row's name.
pub fn names(candidate: &str) -> (&str, &str) {
    match candidate {
        "java" => ("java", "Java"),
        "gradle" => ("gradle", "Gradle"),
        "maven" => ("mvn", "Maven"),
        "kotlin" => ("kotlin", "Kotlin"),
        "scala" => ("scala", "Scala"),
        "groovy" => ("groovy", "Groovy"),
        "sbt" => ("sbt", "sbt"),
        "ant" => ("ant", "Ant"),
        "jbang" => ("jbang", "JBang"),
        "mvnd" => ("mvnd", "mvnd"),
        other => (other, other),
    }
}

/// SDKMAN's name for the platform of this machine.
fn platform() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "linuxarm64",
        "arm" => "linuxarm32hf",
        "x86" => "linuxx32",
        _ => "linuxx64",
    }
}

/// What a latest-version check of a candidate needs, and what the update
/// command that follows it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub candidate: String,
    pub installed: String,
    pub platform: String,
    /// SDKMAN's folder.
    pub root: String,
    /// The bash that runs `sdk`, when bash and `sdkman-init.sh` are there.
    pub bash: Option<String>,
}

/// One candidate with a version in use.
#[derive(Clone, Debug)]
struct Candidate {
    name: String,
    /// `<root>/candidates/<name>/current`.
    current: String,
    /// The folder `current` leads to.
    real: String,
    version: String,
}

/// What muster read in SDKMAN's folder.
pub struct Inventory {
    root: String,
    bash: Option<String>,
    candidates: Vec<Candidate>,
}

impl Inventory {
    /// Reads the version in use of each candidate. None on Windows, or when
    /// SDKMAN has no candidates folder.
    pub fn load(sys: &dyn System, dirs: &Dirs, scan: &Scan) -> Option<Inventory> {
        let kind = sys.kind();
        if kind != SystemKind::Linux {
            return None;
        }
        let root = root_folder(sys, dirs)?;
        let folder = kind.join(&root, "candidates");
        let mut candidates = Vec::new();
        for name in sys.list(&folder).ok()? {
            if !is_safe_token(&name) {
                continue;
            }
            let current = kind.join(&kind.join(&folder, &name), "current");
            let Ok((real, info)) = resolve(sys, &current) else { continue };
            let version = kind.file_name(&real);
            if info.kind != FileKind::Folder || kind.same(&real, &current) || !is_safe_token(&version) {
                continue;
            }
            candidates.push(Candidate { name, current, real, version });
        }
        let init = kind.join(&root, "bin/sdkman-init.sh");
        let bash = exists(sys, &init).then(|| find_bash(sys, scan)).flatten();
        Some(Inventory { root, bash, candidates })
    }

    /// Claims a command in the `bin` folder of a candidate's version in use.
    pub fn claim<'a>(&self, sys: &dyn System, found: &Found) -> Option<ManagerClaim<'a>> {
        let kind = sys.kind();
        let candidate = self.candidates.iter().find(|candidate| {
            let bin = kind.join(&candidate.current, "bin");
            let real_bin = kind.join(&candidate.real, "bin");
            kind.same(&found.folder, &bin)
                || kind.same(&found.folder, &real_bin)
                || found.real.as_ref().is_ok_and(|real| kind.is_under(real, &real_bin))
        })?;
        let (name, version, current, root) = (&candidate.name, &candidate.version, &candidate.current, &self.root);
        let (main, display) = names(name);
        let mut evidence = vec![
            Evidence::new("identified", format!("SDKMAN candidate {name}"), format!("{current} leads to {version}")),
            Evidence::new("owner", NAME, format!("inside {root}/candidates")),
        ];
        let installed = if looks_like_version(version) {
            evidence.push(Evidence::new("installed version", version.clone(), format!("read from {current}")));
            Installed::read(version.clone())
        } else {
            Installed::cannot_tell(format!("{current} leads to {version}, which is not a version"))
        };
        let job = Job {
            candidate: name.clone(),
            installed: version.clone(),
            platform: platform().to_string(),
            root: root.clone(),
            bash: self.bash.clone(),
        };
        Some(ManagerClaim {
            group: format!("{ID}:{name}"),
            main: main.to_string(),
            display_name: Some(display.to_string()),
            entry: None,
            owner: owner(),
            install: Install {
                kind: InstallKind::Sdkman,
                package: Some(name.clone()),
                prefix: Some(root.clone()),
                requested: None,
            },
            installed,
            evidence,
            latest: LatestSource::Job(LatestJobKind::Sdkman(job.clone())),
            actions: vec![provisional_update(&job), remove_action(&job)],
            passive: None,
        })
    }
}

pub fn owner() -> Owner {
    Owner::Manager { id: ID.to_string(), name: NAME.to_string() }
}

fn hint(verb: Verb, text: String) -> Action {
    Action { verb, how: How::Hint, command: Vec::new(), text: Some(text), display: None }
}

/// A command through bash: the script, then its arguments.
fn through_bash(verb: Verb, bash: &str, script: &str, args: &[&str], display: String) -> Action {
    let mut command = vec![bash.to_string(), "-c".to_string(), script.to_string(), "--".to_string()];
    command.extend(args.iter().map(|arg| arg.to_string()));
    Action { verb, how: How::Run, command, text: None, display: Some(display) }
}

/// Why `sdk` cannot be run, in words.
fn not_runnable(job: &Job) -> String {
    format!("SDKMAN's sdk command needs bash and {}/bin/sdkman-init.sh, and one of them was not found.", job.root)
}

/// The Java line an install keeps to, in words: "21 (tem)".
fn java_line(installed: &str) -> Option<String> {
    let build = JavaBuild::parse(installed)?;
    Some(match build.vendor {
        Some(vendor) => format!("{} ({vendor})", build.major()),
        None => build.major().to_string(),
    })
}

/// The update before the latest version is known. Java waits for it; any
/// other candidate goes to SDKMAN's default version with `sdk upgrade`.
pub fn provisional_update(job: &Job) -> Action {
    let candidate = &job.candidate;
    if candidate == "java" {
        let line = java_line(&job.installed).unwrap_or_else(|| job.installed.clone());
        return hint(
            Verb::Update,
            format!(
                "muster updates Java only to the newest {line} build, so that its major version and vendor stay \
                 the same, and names that build once the latest version is checked. Then the command is: sdk \
                 install java <version>"
            ),
        );
    }
    match &job.bash {
        Some(bash) => {
            through_bash(Verb::Update, bash, UPGRADE, &[&job.root, candidate], format!("sdk upgrade {candidate}"))
        }
        None => {
            hint(Verb::Update, format!("{} With SDKMAN, the command is: sdk upgrade {candidate}", not_runnable(job)))
        }
    }
}

/// The update to a version the latest-version check named. None when the
/// version is not safe to pass on.
pub fn update_to(job: &Job, version: &str) -> Option<Action> {
    if !is_safe_token(version) {
        return None;
    }
    let candidate = &job.candidate;
    if version == job.installed {
        // Java names its build only after the check; any other candidate
        // keeps `sdk upgrade`, which has nothing to do.
        let line = java_line(version).unwrap_or_else(|| version.to_string());
        return (candidate == "java").then(|| {
            hint(Verb::Update, format!("Java {version} is the newest {line} build. There is nothing to update."))
        });
    }
    let typed = format!("sdk install {candidate} {version}");
    Some(match &job.bash {
        Some(bash) => through_bash(Verb::Update, bash, INSTALL, &[&job.root, candidate, version], typed),
        None => hint(Verb::Update, format!("{} With SDKMAN, the command is: {typed}", not_runnable(job))),
    })
}

fn remove_action(job: &Job) -> Action {
    let (candidate, installed) = (&job.candidate, &job.installed);
    let typed = format!("sdk uninstall {candidate} {installed}");
    match &job.bash {
        Some(bash) => through_bash(Verb::Remove, bash, UNINSTALL, &[&job.root, candidate, installed], typed),
        None => hint(Verb::Remove, format!("{} With SDKMAN, the command is: {typed}", not_runnable(job))),
    }
}

/// A Java version as SDKMAN names it, such as `21.0.13.1+2-tem`: its
/// numbers, its labels (`fx`, `crac`, `ea`) and its vendor.
#[derive(Clone, Debug, PartialEq, Eq)]
struct JavaBuild<'a> {
    numbers: Vec<u64>,
    labels: Vec<&'a str>,
    vendor: Option<&'a str>,
}

impl<'a> JavaBuild<'a> {
    fn parse(id: &'a str) -> Option<JavaBuild<'a>> {
        let id = id.trim();
        let (body, vendor) = match id.rsplit_once('-') {
            Some((body, vendor))
                if vendor.starts_with(|c: char| c.is_ascii_alphabetic())
                    && vendor.chars().all(|c| c.is_ascii_alphanumeric()) =>
            {
                (body, Some(vendor))
            }
            _ => (id, None),
        };
        let mut parts = body.split(['.', '+', '-']);
        let first = parts.next()?;
        if first.is_empty() || !first.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let (mut numbers, mut labels) = (vec![first.parse().ok()?], Vec::new());
        for part in parts {
            if part.is_empty() {
                return None;
            }
            match part.parse::<u64>() {
                Ok(number) => numbers.push(number),
                Err(_) if part.chars().all(|c| c.is_ascii_alphanumeric()) => labels.push(part),
                Err(_) => return None,
            }
        }
        Some(JavaBuild { numbers, labels, vendor })
    }

    fn major(&self) -> u64 {
        self.numbers[0]
    }

    /// True for a build of the same line: the same major version, labels
    /// and vendor. An early-access build is only of the line of another one.
    fn same_line(&self, other: &JavaBuild) -> bool {
        self.major() == other.major() && self.labels == other.labels && self.vendor == other.vendor
    }
}

/// The newest build on the line of the installed Java, from SDKMAN's
/// comma-separated list. Builds compare by their numbers, one by one.
fn newest_java<'a>(installed: &str, list: &'a str) -> Result<&'a str, String> {
    let Some(have) = JavaBuild::parse(installed) else {
        return Err(format!("muster cannot tell the major version and vendor of Java {installed}"));
    };
    list.split([',', '\n'])
        .map(str::trim)
        .filter_map(|id| Some((id, JavaBuild::parse(id)?)))
        .filter(|(_, build)| build.same_line(&have))
        .max_by(|(_, a), (_, b)| a.numbers.cmp(&b.numbers))
        .map(|(id, _)| id)
        .ok_or_else(|| format!("SDKMAN lists no Java build of the line of {installed}"))
}

/// Reads the newest version of a candidate from SDKMAN, and the update to
/// it.
pub fn check_latest(sys: &dyn System, job: &Job) -> (Latest, Vec<Evidence>, Option<Action>) {
    let java = job.candidate == "java";
    let url = if java {
        format!("{API}/candidates/java/{}/versions/all", job.platform)
    } else {
        format!("{API}/candidates/default/{}", job.candidate)
    };
    let answer = match sys.web_get(&url, LIMIT, true) {
        Ok(answer) => answer,
        Err(error) => return (latest::not_reached(&url, error), Vec::new(), None),
    };
    if let Some(refused) = latest::refused(&url, &answer) {
        return (refused, Vec::new(), None);
    }
    let named = if java {
        newest_java(&job.installed, &answer.body).and_then(|best| {
            let (have, newest) = (JavaBuild::parse(&job.installed), JavaBuild::parse(best));
            match (have, newest) {
                (Some(have), Some(newest)) if have.numbers > newest.numbers => Err(format!(
                    "installed {} is newer than the newest build SDKMAN lists on its line ({best})",
                    job.installed
                )),
                _ => Ok(best.to_string()),
            }
        })
    } else {
        let text = answer.body.trim();
        if looks_like_version(text) {
            Ok(text.to_string())
        } else {
            Err(format!("the answer from api.sdkman.io for {} is not a version", job.candidate))
        }
    };
    let (mut latest, evidence, update) = match named {
        Ok(version) => {
            let evidence = vec![Evidence::new("latest version", version.clone(), format!("from {url}"))];
            let update = update_to(job, &version);
            (Latest::read(version), evidence, update)
        }
        Err(reason) => (Latest::cannot_tell(reason), Vec::new(), None),
    };
    latest.source = Some("api.sdkman.io".to_string());
    if java && let Some(build) = JavaBuild::parse(&job.installed) {
        latest.channel = Some(match build.vendor {
            Some(vendor) => format!("{}-{vendor}", build.major()),
            None => build.major().to_string(),
        });
    }
    (latest, evidence, update)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::fake::{FakeSystem, FakeWeb};

    const ROOT: &str = "/home/sam/.sdkman";

    fn job(candidate: &str, installed: &str, bash: Option<&str>) -> Job {
        Job {
            candidate: candidate.to_string(),
            installed: installed.to_string(),
            platform: "linuxx64".to_string(),
            root: ROOT.to_string(),
            bash: bash.map(str::to_string),
        }
    }

    #[test]
    fn reads_a_java_build_into_numbers_labels_and_vendor() {
        let build = JavaBuild::parse("21.0.13.1+2-tem").expect("a build");
        assert_eq!((build.numbers, build.labels, build.vendor), (vec![21, 0, 13, 1, 2], vec![], Some("tem")));
        let fx = JavaBuild::parse("21.0.13.1-fx+5-librca").expect("a build");
        assert_eq!((fx.major(), fx.labels.clone(), fx.vendor), (21, vec!["fx"], Some("librca")));
        let early = JavaBuild::parse("28.0.0.0+ea.28-open").expect("a build");
        assert_eq!((early.labels, early.vendor), (vec!["ea"], Some("open")));
        assert_eq!(JavaBuild::parse("17.0.12").map(|build| build.vendor), Some(None));
        assert_eq!(JavaBuild::parse("tem-21"), None);
        assert_eq!(JavaBuild::parse("21..0-tem"), None);
        assert_eq!(JavaBuild::parse("8u392-tem"), None);
        assert_eq!(java_line("21.0.11-tem").as_deref(), Some("21 (tem)"));
    }

    #[test]
    fn the_newest_java_keeps_its_major_version_and_vendor() {
        let list = "21.0.9-tem,21.0.13.1+2-tem,25.0.5.1+2-tem,21.0.13-zulu,21.0.11-tem,21.0.14.1-fx+5-tem,\
                    21.0.20.0+ea.1-tem,17.0.21.1+2-tem";
        assert_eq!(newest_java("21.0.11-tem", list), Ok("21.0.13.1+2-tem"));
        assert_eq!(newest_java("17.0.12-tem", list), Ok("17.0.21.1+2-tem"));
        assert_eq!(newest_java("21.0.5-zulu", list), Ok("21.0.13-zulu"));
        // Numbers compare as numbers: 21.0.9 is older than 21.0.11.
        assert_eq!(newest_java("21.0.9-tem", "21.0.9-tem,21.0.11-tem,21.0.10-tem"), Ok("21.0.11-tem"));
        // An early-access build is only chosen for another one.
        assert_eq!(newest_java("21.0.19.0+ea.3-tem", list), Ok("21.0.20.0+ea.1-tem"));
        assert!(newest_java("11.0.30-sapmchn", list).is_err(), "no build of that line");
        assert!(newest_java("not-a-version", list).is_err());
    }

    #[test]
    fn sdk_runs_through_bash_with_its_values_as_arguments() {
        let update =
            update_to(&job("java", "21.0.11-tem", Some("/usr/bin/bash")), "21.0.13.1+2-tem").expect("an update");
        assert_eq!(update.how, How::Run);
        assert_eq!(
            update.command,
            ["/usr/bin/bash", "-c", INSTALL, "--", ROOT, "java", "21.0.13.1+2-tem"].map(str::to_string)
        );
        assert_eq!(update.short_command().as_deref(), Some("sdk install java 21.0.13.1+2-tem"));
        // The script never holds a value.
        for script in [INSTALL, UPGRADE, UNINSTALL] {
            assert!(!script.contains("java") && !script.contains(ROOT), "{script}");
        }
        assert_eq!(update_to(&job("java", "21.0.11-tem", Some("/usr/bin/bash")), "21; rm -rf ~"), None);
        assert_eq!(update_to(&job("java", "21.0.11-tem", Some("/usr/bin/bash")), "--help"), None);

        let remove = remove_action(&job("gradle", "9.5.1", Some("/usr/bin/bash")));
        assert_eq!(remove.command[2], UNINSTALL);
        assert_eq!(&remove.command[3..], ["--", ROOT, "gradle", "9.5.1"]);
        assert_eq!(remove.short_command().as_deref(), Some("sdk uninstall gradle 9.5.1"));
    }

    #[test]
    fn java_waits_for_its_latest_version_and_other_candidates_upgrade() {
        let java = provisional_update(&job("java", "21.0.11-tem", Some("/usr/bin/bash")));
        assert_eq!(java.how, How::Hint);
        assert!(java.text.as_deref().is_some_and(|text| text.contains("newest 21 (tem) build")), "{java:?}");
        let gradle = provisional_update(&job("gradle", "9.5.1", Some("/usr/bin/bash")));
        assert_eq!((gradle.how, gradle.short_command().as_deref()), (How::Run, Some("sdk upgrade gradle")));
        // Without bash or sdkman-init.sh the command is only shown.
        let shown = provisional_update(&job("gradle", "9.5.1", None));
        assert_eq!(shown.how, How::Hint);
        assert!(shown.text.as_deref().is_some_and(|text| text.ends_with("the command is: sdk upgrade gradle")));
        let shown = update_to(&job("gradle", "9.5.1", None), "9.9.4").expect("a hint");
        assert!(shown.text.as_deref().is_some_and(|text| text.ends_with("the command is: sdk install gradle 9.9.4")));
    }

    #[test]
    fn the_latest_version_comes_from_sdkman() {
        let mut sys = FakeSystem::new(SystemKind::Linux);
        sys.add_web(FakeWeb {
            url: format!("{API}/candidates/default/gradle"),
            body: "9.9.4".to_string(),
            ..FakeWeb::default()
        });
        sys.add_web(FakeWeb {
            url: format!("{API}/candidates/java/linuxx64/versions/all"),
            body: "21.0.9-tem,21.0.13.1+2-tem,25.0.5.1+2-tem,21.0.13-zulu".to_string(),
            ..FakeWeb::default()
        });
        let (latest, evidence, update) = check_latest(&sys, &job("gradle", "9.5.1", Some("/usr/bin/bash")));
        assert_eq!((latest.version.as_deref(), latest.source.as_deref()), (Some("9.9.4"), Some("api.sdkman.io")));
        assert_eq!(evidence[0].source, format!("from {API}/candidates/default/gradle"));
        assert_eq!(update.and_then(|update| update.short_command()).as_deref(), Some("sdk install gradle 9.9.4"));

        let (latest, _, update) = check_latest(&sys, &job("java", "21.0.11-tem", Some("/usr/bin/bash")));
        assert_eq!((latest.version.as_deref(), latest.channel.as_deref()), (Some("21.0.13.1+2-tem"), Some("21-tem")));
        assert_eq!(
            update.and_then(|update| update.short_command()).as_deref(),
            Some("sdk install java 21.0.13.1+2-tem")
        );

        // A line SDKMAN does not list cannot be told, and nothing is offered.
        let (latest, _, update) = check_latest(&sys, &job("java", "17.0.12-graal", Some("/usr/bin/bash")));
        assert_eq!(latest.state, crate::model::LatestState::CannotTell);
        assert_eq!(update, None);
        // An installed build newer than every listed one is not "updated" back.
        let (latest, _, update) = check_latest(&sys, &job("java", "21.0.14-tem", Some("/usr/bin/bash")));
        assert_eq!(latest.state, crate::model::LatestState::CannotTell);
        assert!(update.is_none());
        sys.assert_clean();
    }
}
