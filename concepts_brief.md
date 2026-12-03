# Muster: terminal update observer

* **Author:** Mriganka
* **Date:** 2026-12-03

## Overview

**What is proposed.** A terminal tool for Windows PowerShell and for bash in WSL, one executable per operating system. It lists what is installed and what has an update. It covers agent CLIs, hand-installed programs, agent skills, Claude Code plugins, pi extensions, and apt, npm and winget packages. It updates or removes an item through whatever manages that item, and shows the command first. Skills do not have to be installed through it. It finds a skill's source repository by comparing file content. A `check` command prints pending updates in one line.

**Who it is for.** Anyone. It is built and tested on Windows and WSL first, because the owner has no Mac: his machine is Windows 11 with one WSL Ubuntu 24.04 distribution and six agent CLIs. macOS waits until someone can test it.

**How it is used.** On demand. The owner opens it when he wants to check for updates. After the review he said a `check` line at shell start or in a status bar is not something he needs. See "Owner's answers received after the review" under Key Decisions.

**Review verdict.** Six reviewers read the concept and the measured facts. None found that the concept can be built as written. Their main objections, in order:

1. **The safety argument fails where the tool writes.** The owner relies on the sudo password and Windows confirmation. Skill folders, `~/.local/bin`, npm under nvm and the Windows npm globals need neither. Those folders also hold a Claude-managed folder, company-managed links, the owner's own scripts and backup files.
2. **The skill update rule is untested and does not fit the GitHub limit.** The experiment compared one file per skill at the current head. It read no history. Reading history through the GitHub API costs an estimated 1,350 to 4,000 requests against a limit of 60 per hour.
3. **The tool can say "up to date" when it does not know.** A stale apt list, a rate limit, a renamed package and a failed parse would all show as "nothing to update". The owner acts on that signal alone.
4. **The build order reverses the stated priority.** Agents and hand-installed programs are ranked first but built in stages 2 and 3. Stage 1 rebuilds package listing that GlazePKG and mpm already do.
5. **The data file runs commands on other people's machines.** It is to be kept current by contributions. A similar list in agentmanager already names an outdated package for pi.

**What is new compared with existing tools.** Two parts are covered by no tool in the owner's survey: naming the source of a hand-copied skill, and checking updates for hand-installed programs. The rest overlaps with GlazePKG, agentmanager, mpm and topgrade.

## Analysis

**How to read this section.** Six reviewers worked from the concept and the measured facts only. No reviewer ran a command, opened a network connection or inspected any named tool. Each claim carries one of these labels:

* **(measured)**: stated in the owner's measurements of 2026-12-02.
* **(general knowledge)**: a reviewer's knowledge of apt, npm, winget, GitHub, WSL, Go or Windows. Not verified in this review.
* **(estimate)**: a reviewer's arithmetic from stated inputs.
* **(assumption)**: a reviewer's guess.

Each edge case is typed as **False report**, **Damage** or **Fails**.

### Main objections

**1. No ownership test before the tool acts. Raised by all six reviewers. Blocker.**

* The tool "acts itself" on copied skill folders and hand-installed programs. Those sit in the home directory. No password and no Windows prompt applies there (general knowledge).
* npm under nvm needs no password. Neither do user-scope winget packages (general knowledge).
* sudo remembers the password for some minutes, so a second command runs with no prompt (general knowledge).
* A prompt asks "may this program have admin rights". It does not ask "is this the right item".
* The same folders hold things the tool must not change (measured): the `synced` skills folder that the Claude app manages, links into a company-managed folder, the owner's scripts `vpn`, `jig` and `pi-sb`, and backups such as `pi.bak-20261108-1129`.
* A read-only scan is also an action. Reading a version by running `vpn --version` may run the script's main job.
* Reviewers' proposed rule: deny by default. The tool executes and writes only items it has identified and whose owner it has established. Everything else is listed with no action. A hand-kept never-touch list is the weaker fix, because its exceptions will be incomplete. A hold list is still needed for pinned items.

**2. The skill update rule is unproven. Raised by all six reviewers. Blocker.**

* The experiment shows one thing: 59 of 77 `SKILL.md` files equal the current head of one of 8 repositories (measured). Those 59 need no update, as far as that one file shows.
* It did not read history. "Equals a past version, so update" has been shown on zero copies.
* It did not compare the other files in each folder. A folder with a matching `SKILL.md` can hold an edited script.
* The only update candidates measured are the 6 same-name copies. They could be old versions, local edits, line-ending changes or unrelated skills with a common name. The experiment cannot tell which.
* The rule has a gap. "Matches no past version, show the difference against the current repo version" names no repository. A copy that matched nothing has no known source.
* The 8 repositories were picked by someone who knew this machine. 59 of 77 is not a forecast for other users.

**3. No "unknown" state and no stored evidence. Raised by all six reviewers. Blocker.**

* Every likely failure looks like good news. An empty or failed lookup reads as "nothing to update".
* The measured machines already need more than two states: update available, current, updates itself, not checked (with reason), cannot tell, matches no known version, not recognised, broken, managed by something else.
* The summary must never say "everything is up to date" while any item is not checked. Proposed wording: "No updates found in 41 items checked. 19 not checked. 14 cannot tell."

**4. No rule for what one item is or who owns it. Raised by five reviewers. Major.**

* Codex, Droid, pi and OpenCode are both agents and global npm packages (measured). They would appear twice and be counted twice.
* pi is a file at `~/.pi/agent/bin/pi` on Windows, an npm package in WSL, and has a backup file and a wrapper script in `~/.local/bin` (measured).
* "Through whatever installed it" cannot be known. The tool can only see what claims an item now.
* Proposed rule: one item per resolved location. Each item has one owner: a named package manager, the item's own updater, another named manager, nobody, or unknown. Unknown means read-only.
* This must be fixed in stage 1. The JSON output published in stage 1 freezes it.

**5. The build order contradicts the priority. Raised by four reviewers. Major.**

* If work stops after stage 1, the result is a second GlazePKG with fewer sources.
* uv is in stage 1. It is not installed on Windows and has no tools in WSL (measured). Its code would be untested.
* No stage says when skills or packages get update and uninstall.

**6. Formats become public promises at first release, with no version marker. Raised by three reviewers. Blocker for publishing.**

* These are the data file, the JSON output, the Windows-to-WSL exchange, the cache and the undo store. See "Migration and backward compatibility" below.

### Experiment 2: whole folders and repository history (measured 2026-12-03)

This experiment was run after the review, in answer to main objection 2. Everything in this section is measured on the owner's machines.

**Method.** The 8 repositories were copied locally without file contents (9.5 seconds in total). Every past version of every `SKILL.md` in them was indexed (1.7 seconds, 4,093 distinct versions). Each local skill folder was fingerprinted file by file, on Windows and in WSL (13 seconds, 588 files). Each folder was then compared with every past state of its source folder on the repository's main branch (46 seconds, 594 git commands run through a shell; a built-in git library would be faster). No GitHub API request was made and no token was used.

**Result for 96 copies (78 on Windows, 18 in WSL).**

| Outcome | Copies | Meaning |
| --- | --- | --- |
| Whole folder equals the newest version | 63 | Current |
| Whole folder equals a past version | 15 | The update rule applies. 22 to 74 days old, 1 to 3 folder changes behind |
| Equals a past version, plus extra local files | 3 | `impeccable` in three agents: 126 of 170 folder changes behind. The extra file is `scripts/bin/windows-x64/impeccable.exe`, a program the skill fetched for itself |
| `SKILL.md` equals a version, other files differ | 3 | `design-taste-frontend` (two agents) is packaged differently from its repository folder. `humanizer` is a partial copy of a repository whose skill sits at the top level |
| Same name, content never matched any version | 3 | pi's `playwright-cli` (6 of 11 files differ), the WSL `pr` (`SKILL.md` differs), the WSL pi `humanizer`. Edited, or from another source |
| No source found | 9 | The owner's own skills and two from sources outside the 8 repositories |

**What this settles.**

* The rule "equals a past version, so update" has now been shown on 15 copies. History can be read from a local copy of the repository. The API estimate of 1,350 to 4,000 requests does not apply.
* Comparing only `SKILL.md` gives false "current" answers. 8 of the 15 outdated copies have a `SKILL.md` equal to the newest one while other files in the folder are old. The match must cover every file.
* Line endings must be ignored. 57 copies matched only after Windows line endings were converted. An exact-bytes rule would have matched almost nothing on Windows.
* No copy matched two repositories.

**New edge cases found.**

* A skill that downloads a program into its own folder (`impeccable.exe`) never equals any version exactly. A rule that stops on any extra file would leave it flagged for ever. The rule needs a way to treat files the repository never contained as local additions that an update keeps.
* A skill that is the top level of its repository (`humanizer`) is copied without the repository's other files. "Whole folder" has no clear meaning there.
* A skill whose installed layout differs from its repository folder (`design-taste-frontend`, installed through a plugin) cannot be matched by folder. Its plugin record is the better source.
* "Behind" counts changes on the main branch only. A copy taken from another branch or a release tag would show as "never matched".
* One skill folder is a link (`monthly-reimbursement` in the Windows Claude folder). The tool must not follow a link and then write through it.
* The 9 unmatched copies stay "no source found". The tool cannot tell the owner's own skill from a skill whose repository it does not know.

**Proposed answers to open questions, not yet confirmed by the owner.**

* Question 16: a match covers every file in the folder. Line endings and file permission bits are ignored. Files the repository never contained at any version are local additions: they do not block a match and an update keeps them. A file that the repository did contain and that differs locally blocks the match.
* Question 22: history is read from a local copy of each repository, made without file contents. No token and no API request is needed. (First proposed through a git library built into the executable. Changed on 2026-12-03 to the git installed on the machine, which the owner accepted.)
* Question 5: in the first version the tool runs an update itself only where the item has its own update command (an agent's updater, npm, apt, winget) and for skills that pass the match rule. For hand-installed programs it reports the newer version and prints the command or link.

### Lens: Contrarian / YAGNI

**Can existing tools cover 90 percent?** For packages and agent versions, yes, by the owner's own survey. The table shows what each combination leaves uncovered. The reviewer did not test any of these tools.

| Combination | Covers | Leaves uncovered |
|---|---|---|
| Native commands (`winget upgrade`, `npm outdated -g`, `apt list --upgradable`) | All pending package updates. The npm-installed agents. | Skills, hand-installed programs, plugins, one summary line |
| GlazePKG + agentmanager | Packages with a screen and uninstall. Agent versions, update, remove. | Hand-copied skills. Update checks for hand-installed programs. Plugins and pi extensions. One screen. A fast check. |
| The above + topgrade | Running the updates, including plugins and pi | A report of what is pending before it runs |
| mpm | Outdated report for npm, winget, apt, uv | Skills, plugins, pi, hand-installed programs, agents not on npm |
| mise or vendor apt repositories | Turns hand-installed programs into managed ones | Needs a one-time reinstall of about 11 programs |

**The measured need is small.**

* About 60 pending package updates: 21 winget, about 30 apt, 8 npm. Three native commands list them.
* 12 global npm packages, 2 plugins, 6 agents, about 11 hand-installed programs.
* Skills: at most 6 copies with a possible pending update, plus 12 unmatched.
* The facts record no missed update that cost anything and no request from another user.

**The usage pattern does not call for a full-screen interface.** The owner does not use such a tool daily and updates as soon as he knows. That is a notification followed by one command. `check` fits that pattern best, yet `check` is still an unconfirmed assumption while the screen is in stage 1.

**Agent CLIs need little new code on these machines.** Four of the six named agents are npm globals on at least one side. Claude Code updates itself. agy has an `.old` file beside it, which points to a self-updater.

**Hand-installed programs are a short list.** All 11 measured are in WSL. None is listed on Windows. A local file of names and a short script would print installed and latest versions.

**In the design but never asked for:** uv, JSON output for every view, the combined Windows + WSL screen (the owner accepted separate installs), a user-extended repository list.

**Smallest new piece:** a read-only report that names, for each skill folder, its source repository and whether it is current, behind, changed or unknown.

**Reviewers disagree here.** The scope reviewer says write no package code and no screen in the first version. The design reviewer says keep npm in the first stage, because the agents arrive through npm, and move apt, winget and uv last. The owner must choose.

### Lens: Cost and quota

**GitHub requests for skill matching.** Inputs: 96 local copies (77 Windows, 19 WSL) and 8 repositories (measured). The reviewer assumed 150 skill folders across the repositories, 5 files per folder, 8 commits per skill and 1,500 to 4,000 commits in total. All request counts are estimates.

| Approach | Requests, first scan | Fits in 60 per hour | Sees history | Other cost |
|---|---|---|---|---|
| One contents call per file | 480 to 768 | No | No | Works only when the folder name equals the repository path |
| One recursive tree per repository at head | 8 to 16 | Yes | No | Gives a hash for every file |
| History, one tree per commit, whole repositories | 1,500 to 4,000 | No. 25 to 67 hours without a token. | Yes | |
| History per skill path | about 1,350 | No. About 22 hours. | Yes | |
| History only for the 3 same-name skills | 35 to 59 | Once, with no margin | Partly | Cannot place the 12 unmatched copies |
| Head archive per repository | 0 API requests | Yes | No | Gives content, so line-ending comparison and differences cost nothing more |
| Git clone without file contents | 0 API requests | Yes | Yes | Needs git or a Go git library. First-run time and disk. |
| Index built by the owner and downloaded by the tool | 0 API requests | Yes | Yes | Covers the built-in list only. The owner runs a scheduled job. A new point of trust. |

* **The two sides share one budget.** Windows and WSL use one public address (general knowledge). A full refresh of both costs about 27 requests (estimate). That allows two refreshes an hour.
* **Shared addresses.** The limit without a token is per public address (general knowledge). Behind an office network or a VPN the budget can be zero before the tool starts. The owner has a `vpn` script and a company-managed folder (measured), so this applies to him.
* **User-added repositories bring the cost back.** An index cannot cover them.
* **Steady state is cheap** once the tool records which commit a copy matched. That means the tool keeps state.

**Cost of `check`.** All timings are estimates.

| Step | Time |
|---|---|
| `winget upgrade` | 2 to 8 s |
| `npm outdated -g` | 1.5 to 4 s |
| `apt list --upgradable` | 0.3 to 1 s, no network |
| Reading 70 entries in `~/.local/bin` | under 5 ms |
| Running a version command on about 15 known programs | 0.5 to 2 s |
| Cold start of `wsl.exe` | 1 to 5 s |
| Full refresh of both sides | 5 to 15 s |

* `check` cannot be both fast and fresh. At shell start it can read one cache file and nothing else.
* Something else must refresh the cache. The owner does not open the tool daily. If nothing refreshes, `check` says "no updates" from old data.
* Five restored terminal tabs would start five refreshes. A lock is needed.
* A status bar that calls `wsl.exe` on a timer keeps the WSL machine running (general knowledge).

**What a stale cache reports wrongly:** a pending update that a self-updater already applied; "all current" after a newer release; a WSL list from a machine that is now stopped; a rate-limit failure stored as "no update".

### Lens: UX and ergonomics

**Words in the concept that read two ways.**

| Words | The other reading | What must be stated |
|---|---|---|
| "single-executable for Windows and WSL" | One download covers both | Two downloads, installed twice |
| "the screen" | Not introduced before use | Running with no arguments opens a full-screen interface |
| "has an update" | Includes prereleases and new major versions | Which release channel. How new majors are treated. |
| "hand-installed" | winget lists programs it did not install. The owner's scripts are hand-installed too. | How the tool decides. What it does with files it cannot identify. |
| "removes" | Program only, or settings and logins too | Program only, with a list of what stays |
| "through whatever installed them" | The tool cannot know what installed something | "Through whatever manages it now" |
| "matched by content" | Any repository on GitHub | A fixed list plus user additions |
| "an edited copy" | The tool infers this | Say "matches no known version". Never tell the user he edited something. |
| "shows the difference and stops" | Stops this skill, the batch or the program | Which one, and what the user can do next |
| "always showing the command first" | Shows and waits, or shows and runs | For the tool's own actions there is no command |

**First run.** The concept does not say what a new user sees with no token and no settings. Reviewers' requirement: local facts first with no network, then network results fill in per row. A row still being checked must not look like a row with a clean result.

**sudo and Windows elevation under a full-screen interface.** sudo reads the password from the terminal. A full-screen program holds the terminal (general knowledge). The prompt is hidden or drawn over the interface, and the tool looks frozen. The Windows elevation prompt can open behind the terminal. Requirement: leave full-screen mode before every external command and hand the terminal to the manager.

**"Shows the command first" for the tool's own actions.** There is no command for a skill folder swap or a binary replace. Requirement: show a plan with the folder, the source commit, the files changed, the local files kept and the undo location.

**"Shows the difference and stops" is a dead end.** The item stays flagged. On the owner's machine that is 6 of 77 from the first day. The `check` line never clears and gets ignored. The difference also mixes the user's changes with upstream changes, because the base version is unknown. Requirement: offer choices after the difference: keep mine and stop reporting, replace with upstream after a separate confirmation, save the difference to a file, or set the source.

**The `check` line.**

* "21 winget, 30 apt" is a number that rarely reaches zero. It hides the one agent update.
* Proposed line: `updates: claude 2.3.1 -> 2.4.0, gh 2.81 -> 2.83, 2 skills, 51 packages (checked 3 h ago)`.
* When it could not check: `updates: not checked since 2 Dec (offline)`. It must not stay silent because the check failed.
* Exit code 0 by default. A non-zero exit in a shell profile shows as a failed command in prompt themes (general knowledge).

**Batches.** Twenty commands on one screen are not read. One y/N gives an npm update and an apt removal the same weight. Requirement: group by manager and side; keep uninstalls, new majors and uncertain rows out by default.

**PowerShell and older consoles.** Windows PowerShell 5.1 re-encodes piped output and writes UTF-16 on redirect, which breaks JSON (general knowledge). The older console lacks tick and spinner glyphs (general knowledge). Requirement: status as a word, colour as an extra, an ASCII fallback, no control codes when output is not a terminal.

### Lens: Migration and backward compatibility

**The tool needs state the concept does not name.** "Nothing has to be installed through it" still holds if one rule is kept: deleting all of the tool's state changes no answer about what is installed or pending.

| Store | Needed for | Safe to delete |
|---|---|---|
| Latest-version cache | `check` speed, the rate limit | Yes |
| Fingerprint-to-source cache | Cost of skill matching | Yes |
| User settings (extra repositories, chosen source, "mine, ignore" marks) | Other people's machines, the owner's own skills | No |
| Action log | Rollback of npm items, diagnosis | Loses rollback only |
| Undo store | Rollback of the tool's own writes | Loses rollback only |

**Formats that become promises at first release.**

| Format | Reader | What breaks | Needed from the first release |
|---|---|---|---|
| Data file | A program of any age | An old program misreads a new entry | A schema number. Refuse a newer major. Ignore unknown fields. |
| JSON output | Scripts, status bars | Renamed fields | A schema number, fixed status words, stable item ids, additive changes only |
| Windows-to-WSL exchange | The other side's program | Dropped rows or a parse error | A version exchange first. On mismatch, one row naming both versions. |
| Cache | The same program after upgrade or downgrade | An old shape read as valid | Version in the cache. Discard on mismatch. |
| Undo store | Later versions | Copies that cannot be restored | A format number per copy. Restore must work across versions. |

**Other tools' records after this tool writes.**

| Item | Record held elsewhere | Rule proposed |
|---|---|---|
| Skill with a lock entry or manager record | Lock hash, the manager's source copy | Act through that manager, or stay read-only |
| Self-updating agent | Versions folder, symlink, `.old` file | Call only its own update command |
| Agent whose vendor left npm | npm metadata | Do not migrate. Show the vendor's command. |
| Claude plugin | Claude Code's plugin records | Act only through Claude Code |
| Program in a versioned folder | The folder name | New folder beside it, then re-point the link |

**Rollback per kind.**

| Kind | Way back | Limit |
|---|---|---|
| apt | Reinstall the older version if the archive has it | Often not possible |
| npm | Reinstall the recorded old version | The tool must record it first |
| winget | Reinstall a named version if one exists | Often not possible |
| Self-updating agent | Whatever the agent keeps | Its updater moves forward again |
| Skill that matched a past version | Fetch that commit again | Fails if the repository is deleted or rewritten |
| Skill with no known source | The undo copy is the only copy | Must not expire on a timer |
| Single binary | The previous file | |
| Folder plus links (JDK, mongosh) | The old folder stays and links point back | Size |

**The tool's own update is not in the design.** The install channel on each side is undefined. On Windows a running executable cannot be overwritten (general knowledge). The owner runs the tool rarely, so the program and any built-in data are old at most runs.

### Lens: Observability and debuggability

**"Why does it say that?"** A per-item explanation is needed, with the same data in JSON. It shows how the item was found, which data entry matched and by which rule, how the installed version was read, where the latest version came from and when, whether it came from cache, and which other copies of the name are on PATH. This evidence must be stored from stage 1. It cannot be rebuilt later.

**Half-finished operations.** The design has no log. A record written before each step and completed after it is the only account of a partial failure. On the next start an unfinished record is reported, for example "stopped at step 3 of 5; new folder unpacked, link not switched". Adding the log later changes the executor.

**Bug reports from strangers.** A report command writes a text file the user reads before posting. It prints in clear only names found in the public data file. Everything else becomes a count or a short hash. A deny-list would miss the next company name. JSON output needs the same switch, because people paste it into issues.

**A wrong data file entry.** Without tests it is found by complaint only. Three layers are proposed: the tool reports "entry problem" in place of "up to date"; tests parse recorded version output; a scheduled job resolves every latest-version source.

**Skill matching.** For each skill the explanation shows the files hashed, the repositories consulted, whether history was searched and why it stopped, and the nearest candidates, for example "3 of 5 files equal repo X at commit Y".

**Network states that must be told apart from "no updates":** offline; rate limited, with reset time; certificate not trusted; HTML returned where JSON was expected; token rejected; not found; timed out.

**Testing.** Split detection, planning and execution. The planner's output is data and can be compared with stored files. Detection reads from a root that tests can replace. Destructive paths run in temporary folders with a fault after each step.

### Lens: Long-term maintenance

* **The data file ages.** agentmanager keeps 309 entries and still names pi's old npm package (measured). The owner does not use this tool daily, so he will not notice drift. Users will meet broken rows before he does.
* **The recipe has the wrong unit.** "Read version, find latest, update, remove" assumes one item, one path, one owner. With one recipe per tool, the cases multiply as tools times install methods times operating systems. Proposed split: install-method logic in code, once per method; per-tool facts in the data file.
* **The data file cannot absorb a parsing change.** The tool reads six agents' folder layouts, two plugin systems, package manager output and other managers' lock files. Several change through background self-updates.
* **Failures with no visible sign in two years:** a renamed npm package reports "current" under the old name; an agent moves from npm to its own installer; winget or apt output changes and the parser returns zero rows; a release tag format changes; an agent adds a skill folder location; a skill repository is renamed or transferred.
* **Proposed standing costs:** a last-verified date per entry; a scheduled job that runs every latest-version lookup; a `doctor` command that prints each source's health.

### Edge cases: skills

1. **Only `SKILL.md` is compared.** *Damage.* A script in the folder was edited. `SKILL.md` still matches. The tool calls the copy clean and replaces the folder. The edit is lost. Basis: the experiment compared `SKILL.md` only (measured). Guard: fingerprint every file. Any difference means stop.
2. **Local files that upstream never had.** *False report, Damage.* Notes, a settings file with keys, or a cache sit in the folder. The tool calls the copy "edited", or a folder swap deletes them. Basis: assumption. Guard: class each file as identical, modified or local-only. Replace only files in the matched version. Keep and list the rest.
3. **Line endings and byte order marks.** *False report.* A copy with Windows line endings hashes differently. A clean copy shows as edited, with a difference that looks empty. Basis: general knowledge. Guard: compare again after normalising. Report "differs only in line endings". This needs file content, which the cheap tree request does not give.
4. **File modes.** *False report, Fails.* Windows has no executable bit. A script written back in WSL without it fails with "permission denied". Basis: general knowledge. Guard: ignore modes when comparing. Write modes as the repository records them.
5. **Same name, unrelated skill.** *False report, Damage.* "implement" in three agents differs from the repository skill of that name (measured). The tool shows a difference against an unrelated skill and invites the user to replace his own. Guard: a name match is a hint. It gives no action.
6. **"Edited" said of a copy that is old or from elsewhere.** *False report.* The 6 same-name copies were never sorted, because no history was read (measured). The user is told he edited a file he never touched. Guard: the wording is "matches no known version".
7. **No match.** *False report.* 12 copies matched nothing (measured). Some are the owner's own. With two states they show as "up to date", and on every run. Guard: a state "no source found in 8 repositories", and a local "mine, ignore" mark.
8. **No repository to compare against.** *Fails.* The rule says to show the difference against the current repo version. An unmatched copy has no known repository. Guard: decide what links it: a user choice, a stored earlier match, or a name hint labelled as unconfirmed.
9. **Same content in two repositories.** *False report, then Damage.* Forks and collections carry the same file (general knowledge). The tool picks one, and later updates come from another lineage. The experiment did not report whether any copy matched twice. Guard: show every match, ask once, store the answer.
10. **History not fully read.** *False report.* The search stops at the rate limit or a depth limit, or upstream rewrote history. An old clean copy shows as "edited". Guard: a state "history not fully searched", with the reason.
11. **Rate limit reached in mid-scan.** *False report.* Skills not yet looked up look the same as skills with no match. Basis: 60 requests per hour (measured). Guard: a "not checked" state with the reset time.
12. **The `synced` folder.** *Damage.* The Claude app manages it (measured). The tool updates or removes it. The app then overwrites the change or its sync breaks. Guard: a built-in list of managed subfolders per agent, shown with no actions. One reviewer believes Codex keeps a similar managed folder (general knowledge, to be checked).
13. **A lock file from another installer.** *Damage.* `~/.agents/.skill-lock.json` holds one entry (measured). The tool replaces that folder. The lock no longer matches and the other installer acts on wrong data. Guard: an item named in a lock file belongs to that installer. Read the file. Never write or repair it.
14. **The same skill as a plugin and as a copy.** *False report, Damage.* taste-skill is an installed plugin and its repository is on the skill list (measured). A recursive scan finds plugin-bundled skills and treats them as loose copies. Two rows appear. Guard: anything under a plugin folder belongs to the plugin.
15. **Copies that differ on purpose.** *False report, Damage.* playwright-cli differs between the Claude and pi copies. youtube-research differs between Codex and pi (measured). One status per name is false for one copy. "Update all copies" removes a change made for one agent. Guard: one item is one folder in one agent. No sync between agents.
16. **A skill tied to a program version.** *Damage.* The playwright-cli skill may ship with the `@playwright/cli` npm package, which is installed (measured; the link is an assumption). A skill from the repository head could describe commands the installed program lacks. Guard: a data flag "shipped by package X", updated only with it.
17. **Moved or removed upstream.** *False report, Damage.* Some local folder names differ from the repository's (measured). A copy equals a past version at a path that no longer exists. "Update" has no meaning, and a naive sync deletes the copy. Guard: a state "moved or removed upstream". No action.
18. **An exact-match update brings unread content.** *Damage.* The rule updates a clean copy with no difference shown. A skill is instructions and scripts that an agent runs with the user's rights. A repository can change hands, and a freed GitHub name can be registered again (general knowledge). Guard: show the change for every skill update. Record the commit. Store the repository's numeric id and stop if it changes.
19. **Linked skill folders on other machines.** *Damage.* The owner has no symlinks (measured), so his testing will not show this. Other skill managers link agent folders to one shared copy (general knowledge). An update through a link changes every agent. A remove through a link deletes the shared copy. Guard: resolve links and Windows junctions first. Act on the real path once. Remove deletes the link only.
20. **Interrupted folder swap.** *Damage, False report.* Ctrl-C or an open file on Windows leaves half a folder. It then matches no version and the tool refuses it from then on. Guard: stage beside the target, verify, swap by rename, and record the steps so the next run reports them.
21. **Removing a skill with no source.** *Damage.* The undo copy is the only copy. Guard: do not expire it on a timer.
22. **Two folders unaccounted for.** *False report.* The Windows folders sum to 79 (23 + 31 + 24 + 1). The experiment counted 77 copies (measured). Guard: the inventory accounts for every folder, including any with no `SKILL.md`.

### Edge cases: agent CLIs

1. **Self-updating agents shown as pending.** *False report.* claude and agy update themselves (measured). The tool shows "pending". The agent would update at next start, or its own channel lags the published version (general knowledge). Pressing update changes nothing and the row stays pending. Guard: a state "updates itself", left out of the `check` count by default. After a run, read the version again and record "updater reports nothing to do".
2. **Race with a self-updater.** *False report, Damage.* claude is a link into a versions folder (measured). A cached version reports an update that already happened. A second writer in that folder can break it. Guard: read the link at the time of asking. Never write into an agent's own folders.
3. **Renamed or retired package.** *False report, Damage.* npm reports the old name as current, or the abandoned package gets installed. Basis: agentmanager still names pi's old package (measured). Guard: a "replaced by" field per entry. Show npm's deprecation notice. When the installed version is newer than the known latest, say "entry may be out of date".
4. **Several copies of one agent.** *False report, Damage.* pi exists in three forms (measured). The tool updates a copy that is not first on PATH and the version does not change. Or it uses the wrong install method and creates a second install. Guard: list every copy, mark the one PATH resolves, act on that one only. Detect the method per machine.
5. **One agent, two rows.** *False report.* Codex and Droid on Windows, pi and OpenCode in WSL, are also npm globals (measured). Each is counted twice in `check`. Guard: one row per installed location. The npm row yields to the agent entry that claims the package.
6. **Name collision.** *False report.* The Windows npm global is named `droid` (measured). The facts do not say it is the Droid agent. Guard: match on package name plus a second fact.
7. **Reading the version by running the program.** *Fails, False report.* A version call can open a first-run prompt, start an update check, or fail as codex does in WSL (measured). `check` stalls. Guard: read versions from files first: the link target, `package.json`. Otherwise closed input, a 2 to 3 second limit, and "installed, version unreadable" with the error text.
8. **Updating an agent that is running.** *Fails, Damage.* Windows will not replace a running program. npm can stop half way and leave a command that is on PATH and does not run (general knowledge). The tool may be started from inside the agent it updates. Guard: check for running processes, including the tool's own parents, and refuse. Run the version command afterwards. On failure print the reinstall command.
9. **Uninstall removes the agent's folder.** *Damage.* `~/.codex` holds 31 skills. pi's program sits in `~/.pi/agent/bin`, beside 24 skills (measured). Guard: remove the program only. List what stays, with paths.
10. **Updater leftovers and backups.** *False report, Damage.* `agy.<number>.old` and `pi.bak-20261108-1129` (measured) are listed as agents or offered for removal. Removing them breaks an agent's own rollback or the owner's backup. Guard: a "leftover" class, shown with no actions.
11. **Pre-release installed.** *False report.* The installed version is ahead of "latest". The tool offers a downgrade as an update. Basis: general knowledge. Guard: show "ahead". Never offer a lower version.
12. **Mechanisms not measured.** *Fails.* The facts do not say how Claude plugins or pi extensions expose installed and latest versions, or where Droid and agy publish a latest version. Guard: measure before design.

### Edge cases: hand-installed programs

1. **Running unknown files to read a version.** *Damage.* `vpn`, `jig` and `pi-sb` are the owner's scripts (measured). Links to company tools sit beside them. A script that ignores its arguments does its real job when probed. Guard: execute only files matched to a data entry by path and file type. Never scripts.
2. **Name collision.** *False report, Damage.* `fly` names two unrelated public programs (general knowledge). An update replaces one with the other. Guard: confirm identity by a second signal: file type, version output pattern, or the Go module path inside the binary. Show "identified as X because ...".
3. **Company-managed links.** *Damage.* Links point into a company-managed folder under `~/.local/share` (measured). The tool replaces or removes one. No password is asked. Company tooling breaks. Guard: a link whose target is outside folders the user declared his own is "managed elsewhere", with no actions.
4. **The JDK is a folder with many links.** *Damage.* java, javac and jar link into `~/.local/opt` (measured). Re-pointing some links mixes JDK versions. Replacing a link with a file breaks the JDK. A `JAVA_HOME` in a shell profile then points nowhere (general knowledge). Guard: the item is the folder. Put the new folder beside the old. Re-point all links or none. Check that every link resolves.
5. **A folder name that records a version.** *False report.* Replacing files inside `mongosh-2.8.3-linux-x64` (measured) makes the name false. Guard: a new versioned folder beside it. The old one is the undo copy.
6. **"Latest" crosses a major line.** *False report, wrong action.* Temurin JDK 21 shows as outdated against a newer major. kubectl should stay near the cluster's version. helm has a new major (general knowledge). Guard: follow the installed major line by default. A new major is a separate notice and never part of a batch.
7. **A stateful server.** *Damage.* mongod is in the list (measured). A major upgrade changes its data files on first start (general knowledge). The undo copy restores the program, not the data. Guard: a "report only" flag per entry.
8. **A bad download.** *Damage, Fails.* A dropped connection, a file for the wrong processor, or a login page from a captive network is saved as the program. Basis: general knowledge. Guard: download to a temporary file. Check checksum, size and file type. Run the new file's version command. Then swap by rename. A pattern that matches zero or several release files is an error.
9. **Tag formats.** *False report.* Formats differ and some repositories publish several products (general knowledge). "Latest release" may be another product, or a parse failure becomes "up to date". Guard: a tag pattern per entry. A failed parse gives "unknown".
10. **Version commands differ.** *Fails.* `kubectl version` contacts a cluster unless told otherwise. `java -version` writes to the error stream (general knowledge). Guard: arguments, stream and time limit per entry.
11. **Programs with their own updater.** *Fails.* uv was downloaded by hand (measured). Its self-update works only for copies placed by its own installer (general knowledge). Guard: a non-zero exit with an unchanged version is "updater refused", with its output shown.
12. **Two copies on PATH.** *False report.* One copy is in `/usr/bin` and one in `~/.local/bin`. The tool updates one and the shell runs the other. Basis: general knowledge. Guard: mark which copy the shell resolves.
13. **Windows has no measured facts.** *Fails.* No hand-installed program is listed on Windows, and there is no agreed place for them there. GlazePKG covers them on Linux only (measured). Guard: state the Windows scope as known folders only.
14. **Undo size.** *Fails.* A JDK copy is hundreds of megabytes (general knowledge). Guard: a size limit. Print the size.
15. **Uninstall has no defined extent.** *Damage.* Removing one link leaves the rest dangling. Removing the target folder can delete files other links depend on. Guard: remove a folder only when every link into it belongs to the same item.

### Edge cases: packages (apt, npm, winget, uv)

1. **apt: stale list.** *False report.* The count of about 30 came from a list that had not been refreshed (measured). It is a floor. "0 upgradable" from such a list would read as current. A refresh needs sudo. Guard: print the list's age beside every apt figure. Never refresh without the user.
2. **apt: counts that never reach zero.** *False report.* Ubuntu defers some listed upgrades in phases, and held packages stay listed (general knowledge). After an upgrade the user sees a count and runs it again. Guard: count from a simulated upgrade. Show a separate "held back" group.
3. **apt: package from a local file.** *False report.* It has no repository, so it reads "up to date" from then on (general knowledge). yazi in `/usr/bin` may be such a case (assumption). Guard: flag packages with no repository origin as "source unknown".
4. **apt: remove pulls dependents.** *Damage.* The shown command does not show the extra packages apt will remove (general knowledge). A yes flag added to fit the screen removes apt's own prompt. Guard: run the simulation first and show the full list. Never pass a yes flag.
5. **apt: busy or interrupted.** *Fails.* Another process holds the lock, or a killed run leaves dpkg needing repair (general knowledge). Guard: recognise both messages. Do not retry or kill.
6. **npm: exit code.** *Fails.* `npm outdated` exits non-zero when anything is outdated (general knowledge). The tool treats that as failure. Guard: parse the output regardless.
7. **npm: updating npm itself.** *Damage.* npm is listed as a global package in WSL (measured). A release that does not support the active Node breaks npm (general knowledge). bun is an npm global with its own upgrader. Guard: mark such rows and keep them out of batches.
8. **npm: private registry.** *False report.* A company-named package is installed (measured; private is an assumption). Asking the public registry gives a wrong answer and sends an internal name outside. One package behind the VPN can hang the whole source. Guard: ask through the user's npm, which reads his registry settings. Time limits per package.
9. **npm: nvm not loaded.** *False report, Damage.* nvm loads only in interactive shells (general knowledge). Called without it, `npm` in WSL is missing or resolves to the Windows copy, as `codex` and `bun` already do (measured). The WSL list shows Windows packages, and an update changes Windows. Guard: read nvm's version folders directly. Label rows with the Node version. Reject any manager found under `/mnt/`.
10. **npm: a fresh malicious release.** *Damage.* The owner updates as soon as he knows. Guard: show the publish age. Install the exact version shown.
11. **npm: removing a Node version.** *Damage.* It removes the agents installed through its npm. pi and OpenCode are installed that way in WSL (measured). Guard: name the dependents in the confirmation.
12. **winget: text table.** *False report, Damage.* Output is cut to the window width and translated (general knowledge). A cut id passed to upgrade can address the wrong package. Or the parser returns zero rows, which reads as "nothing pending". Guard: use a structured source where one exists. Pass exact ids only. A parse failure is "unknown".
13. **winget: permanent pending.** *False report.* winget lists programs it did not install, entries with unknown versions, and apps that update themselves (general knowledge). 21 were pending (measured). How many are real is not known. Guard: separate "winget can upgrade" from "winget cannot tell". Respect winget pins.
14. **winget: system parts.** *Damage.* Runtimes, drivers, the WSL component and the Ubuntu app are in the same list (general knowledge). Per-user apps raise no prompt. One reviewer believes removing the Ubuntu app deletes the Linux file system; this is not verified and should be tested on a spare distribution. Guard: a built-in protected set.
15. **winget: stops for input.** *Fails.* A first-use agreement, an installer window or "close the app" blocks a background call (general knowledge). Guard: `check` never calls a command that can prompt. Time limits. Do not accept terms for the user.
16. **winget: finishes with no change.** *False report.* A reboot is needed, the app is in use, or the prompt was declined (general knowledge). The item stays pending with no reason. Guard: map known exit codes. Keep a "restart needed" state.
17. **Upgrading the host.** *Fails.* winget upgrades the terminal, PowerShell or WSL the tool is running in (general knowledge). The session dies in mid-batch. Guard: detect the tool's own host. Run it last and alone.
18. **One item, two sources.** *False report.* gh or an agent appears on PATH and in winget (general knowledge). A self-update leaves winget's record old. Guard: one item, one owner. Other sightings are notes.
19. **uv: untested.** *Fails.* uv has no tools on either side (measured). Guard: do not build it in the first version.

### Edge cases: Windows + WSL

1. **Windows programs seen from WSL.** *False report, Damage.* `codex` and `bun` in WSL resolve to the Windows copies under `/mnt/c`, and codex fails (measured). The WSL side lists codex as installed. Or it runs npm in WSL to "update" it and creates a second install. Guard: a rule in the core from stage 1. A real path under `/mnt/<drive>` is "Windows copy seen through PATH, does not run here". No row and no action on the WSL side.
2. **A different environment through `wsl.exe`.** *False report.* The call runs without the user's shell setup, so nvm and `~/.local/bin` are missing (general knowledge). The combined screen shows fewer items than the WSL screen. Guard: discovery does not depend on PATH. Call the program by absolute path.
3. **`check` starts WSL.** *Fails.* `wsl.exe` boots a stopped distribution (general knowledge). Every new PowerShell would do this. Guard: `check` never calls `wsl.exe`. It shows the last WSL result with its age.
4. **Text encoding and stray output.** *Fails.* `wsl.exe` writes its own messages in UTF-16. Profile banners add text (general knowledge). JSON parsing fails. Guard: run the program directly, read standard output only, and treat anything that is not JSON as an error state.
5. **A failed exchange shown as an empty list.** *False report.* The tool is missing in WSL or not on the path used. Guard: three states: not reachable, tool missing, tool answered.
6. **Version skew between the two installs.** *Fails.* They are installed separately (measured). Guard: a version exchange before any data.
7. **Several distributions.** *False report, Fails.* The owner has one (measured). Other users have several, and the default may belong to Docker Desktop (general knowledge). Guard: name the distribution on every row. Let the user choose which to include.
8. **Acting across the boundary.** *Fails, Damage.* A sudo prompt through a pipe has no terminal. The screen hangs and the user kills apt in mid-upgrade. Guard: the other side is read-only on the combined screen. Print the command to run there.
9. **Root with no password.** *Damage.* The Windows side can run WSL commands as root with no password (general knowledge). The sudo barrier the owner relies on is absent from that direction. Guard: never do this.
10. **One folder shared by both sides.** *False report, Damage.* A user links the WSL `~/.claude` to the Windows folder (assumption). The same skills are counted twice and written from both sides. Guard: resolve real paths. The WSL side never writes under `/mnt`.
11. **Same name on both sides.** *False report, Damage.* claude, pi and npm exist on both sides. `~/.claude/skills` holds 23 folders on Windows and 17 in WSL (measured). "~" is ambiguous on a combined screen, and the user updates the wrong side. Guard: a side column on every row and in every confirmation. Full paths in the form native to their side.
12. **The Windows program started from a WSL shell.** *False report.* The codex case applied to the tool itself. The user reads Windows state as WSL state. Guard: every screen and every JSON document names the machine it describes.
13. **Locked files and rejected paths on Windows.** *Fails.* A folder swap fails when a file is open or a terminal sits inside the folder. A repository path can use a reserved name, be too long, or differ from another only by case (general knowledge). Guard: staged copy, then rename. Check paths before writing. On failure leave the original untouched and say so.
14. **Network differences inside WSL.** *Fails.* Clock drift after sleep and name lookup under a VPN break requests in WSL but not Windows (general knowledge). Guard: short time limits and a status per source.

### Edge cases: publishing

1. **Unsigned Windows build.** *Fails.* GlazePKG's unsigned build can be blocked by antivirus or company policy (measured). This tool starts with the same defect. A program that downloads and replaces executables may draw more flags, and certificates cost money each year (general knowledge). The owner's own machine has company-managed tooling. Guard: decide signing and the install channel before publishing. Publish checksums.
2. **The data file as a command channel.** *Damage.* Whoever gets a change merged ships commands to every user. If the file is fetched at run time, a remote edit changes what runs. Showing the command is a weak guard, because users approve by habit. Guard: entries hold facts and a fixed set of actions, with no free shell text. Arguments are passed as a list. The file ships inside the release.
3. **A stale entry reported with confidence.** *False report.* Basis: the agentmanager and pi fact (measured). Guard: a last-verified date per entry. Old entries become read-only.
4. **Built-in repository names.** *Damage.* A freed account name can be registered by someone else (general knowledge). Their repository becomes the source of users' skills. Guard: store numeric ids and commit ids.
5. **No token on a shared address.** *Fails.* See "Cost and quota". Guard: read a token from the environment or from gh when present. Never store one. Show the reset time.
6. **Managers the owner does not have.** *False report, Damage.* scoop, chocolatey, mise, cargo and Go are absent on his machines (measured). Their launcher files would be listed as hand-installed programs, or replaced, which breaks that manager's records. Guard: recognise their folders by path. Mark them "managed by X (not supported)", with no actions.
7. **Linux without apt.** *False report.* The package section is empty, which reads as "nothing to update". Guard: "package manager dnf: not supported".
8. **Different folder locations.** *False report.* Agents moved by environment variables, or skills kept in project folders, are reported as absent (general knowledge). Guard: say "not detected", never "not installed". Allow user-added folders.
9. **No password at all.** *Damage.* Some WSL setups run as root or with passwordless sudo (general knowledge). The owner's safety argument then fails for apt too. Guard: the tool's own confirmation never relies on the system asking.
10. **Diagnostics leak.** *Damage.* A pasted report or JSON names the employer's tools and private repositories. Basis: the company-named folder and package (measured). Guard: the redaction rule under "Observability".
11. **Proxy, certificate and token failures.** *False report.* An inspecting proxy breaks every request. A rejected token fails every request (general knowledge). Each ends up shown as "no updates". Guard: classify the error per source.
12. **Other languages and paths with spaces.** *False report, Fails.* Manager output is translated on non-English systems. A user name with a space breaks a shown command when pasted (general knowledge). Guard: force one language for parsed output. Quote for the target shell.
13. **Nobody updates the updater.** *False report, Fails.* The tool is itself a hand-installed program. Built-in data is frozen at the user's version. On Windows it cannot overwrite itself while running. Guard: the tool lists itself on both sides. `check` reports its own age and the data file's age.
14. **Agents as operators.** *Damage.* JSON output invites agents to drive the tool (assumption). An agent runs uninstall with a yes flag, or updates skills that change its own instructions. Guard: no yes flag in the first version. Changes need a terminal and a typed confirmation.
15. **`check` in the shell profile.** *Fails.* A crash, a hang or a corrupt cache hits every new shell. Shells that start together race on the cache. Output in non-interactive shells can break file copy tools (general knowledge). Guard: a hard time limit, a lock, an atomic write, no output when there is no terminal, and a switch to turn it off.
16. **macOS later.** *Fails.* The data file needs operating system and processor keys from the first version, or a breaking change later.
17. **Machines with one side only.** *Fails.* Guard: nothing in the core assumes `wsl.exe` or `/mnt/c` exists.

### Edge cases: safety of update and uninstall

1. **No system prompt guards the first-priority items.** *Damage.* See main objection 1. Guard: write only to items positively identified with an established owner. The tool's own confirmation names the item, the path and the side. Honour `apt-mark hold` and winget pins. Keep a hold list.
2. **No command to show.** *False report.* For the tool's own actions "shows the command first" shows nothing useful. For apt the command does not show the effect. Guard: show the file plan for the tool's actions and the manager's own dry run for manager actions.
3. **The shown command differs from the executed command.** *Damage.* Quoting differs between PowerShell and bash. On Windows npm is a batch script, and argument escaping for those is a known injection class (general knowledge). Guard: argument lists, no shell, and a strict character check on identifiers.
4. **Stale screen.** *Damage.* State is read, and minutes later the user presses update. A self-updater or another terminal changed the item in between. Guard: detect and hash again just before acting. Stop on any change.
5. **Interrupted run.** *Damage.* Ctrl-C, a closed terminal, laptop sleep or a WSL shutdown stops a package manager in mid-step and leaves packages half installed. Guard: do not pass the interrupt to a running manager. Write the intent to the log before each step.
6. **"Update all" takes too much.** *Damage.* It mixes skills, agents and system packages, new majors, items with uncertain identity, and both sides. Item 7 of 20 fails and it is unclear what ran. Guard: no batch across sources. A batch holds only rows with "update available" and a confirmed identity. Stop on first failure. Print a result per item.
7. **Success taken from the exit code.** *False report.* Exit 0 is shown as done while the version is unchanged or the program no longer runs. Uninstalling an npm package that is not there can report success (general knowledge). Guard: detect again and run the version command after every action. Report "was 2.3.1, now 2.4.0" or "still 2.3.1".
8. **Undo that the user assumes.** *Damage.* A file copy cannot reverse apt, npm or winget actions. It cannot reverse data or settings a newer version already converted. Guard: every confirmation carries one of three labels: reversible, can be reinstalled, not reversible.
9. **Undo copy in the wrong place.** *False report, Damage.* A backup folder inside a skills folder is loaded by the agent as a second skill (assumption). A backup in `~/.local/bin` is on PATH and becomes another `pi.bak` (measured precedent). Guard: one undo folder per side, outside every scanned folder and on the same volume as the target.
10. **Restore goes wrong.** *Damage.* A restore lands on an item that changed again and overwrites newer work. Or the disk fills while the undo copy is made. Guard: restore only if the current content equals what the tool wrote. Verify the undo copy before touching the original.
11. **Running elevated.** *Damage.* Under sudo or an admin terminal every relied-on prompt is gone. The tool writes root-owned files into the home directory and later normal runs fail (general knowledge). Guard: refuse the tool's own file actions when elevated.
12. **A child process needs the terminal.** *Fails.* See "sudo and Windows elevation" under UX.
13. **Deleting through a link.** *Damage.* A recursive delete that follows a link or a Windows junction empties the target (general knowledge). Guard: never follow links when deleting.
14. **Auto-yes flags.** *Damage.* The owner relies on the managers' own prompts. A `-y` or silent flag removes them. Guard: never pass such flags.

### Gaps in the supplied facts

* 79 Windows skill folders against 77 copies compared. Two are unexplained.
* The 19 WSL copies were not fingerprinted. Every percentage is Windows-only.
* The experiment does not say whether any copy matched more than one repository, or whether any miss differs only in line endings.
* 77 counts copies. The number of distinct skills is not given.
* git is not listed as installed on either side.
* No facts on Claude plugin or pi extension version mechanisms, on the number of pi extensions, on where Droid and agy publish a latest version, or on hand-installed programs on Windows.

### What holds up

* Content matching names a source for about three quarters of the copies on one machine with 8 repositories. This supports identification. It does not yet support update.
* No reviewer objected to three design elements: read-only by default, no merging of edited skills, and acting through the owning manager where one exists.
* No tool in the owner's survey checks updates for hand-installed programs or names the source of a hand-copied skill.
* Some versions can be read without running anything. The WSL claude link target carries the version (measured).
* The tool needs no server and no model tokens. GitHub is the only quota.

## Goals vs. Non-Goals

* **In-Scope Goals:**
  * Stated or confirmed by the owner:
    * A terminal-only tool for Windows PowerShell and for bash in WSL. A separate install per side is acceptable.
    * One place to see what is installed and what has a pending update, and to uninstall.
    * Coverage: agent CLIs (Claude Code, Codex, pi, agy, Droid, OpenCode), agent skills, Claude Code plugins, pi extensions, apt, npm and winget packages, and hand-installed programs such as a JDK, mongosh, gh, helm and kubectl.
    * Agents and hand-installed programs come first.
    * Skills do not have to be installed through the tool.
    * Skill rule: a copy that equals a past repository version can be updated. A copy that matches none shows the difference and stops.
    * The tool is published for other people.
  * Proposed by reviewers as conditions for the above. Not yet confirmed by the owner:
    * A closed set of status words with "not checked" and "cannot tell" distinct from "current", used in the screen, in `check` and in JSON.
    * One item per resolved location, with one owner. Unknown owner means read-only.
    * The tool executes and writes only items it has positively identified.
    * A per-item explanation of how each answer was reached.
    * A plan shown before every action the tool performs itself, and a log of every command and file change.
    * `check` reads a cache and prints the age of its data.
    * Version markers in the data file, the JSON output, the cache and the undo store from the first release.
    * The `/mnt/<drive>` boundary rule in the core from stage 1.

* **Out-of-Scope Non-Goals:**
  * Confirmed by the owner:
    * Merging an edited skill with the upstream version.
    * Requiring that anything be installed through the tool.
    * A windowed application.
  * Unconfirmed assumption in the supplied facts:
    * macOS in the first version.
  * Proposed by reviewers for the first version. The owner must confirm or reject each:
    * The tool's own update of hand-installed programs that are folders with links (JDK, mongosh) or stateful servers (mongod). Report and print the steps only.
    * Running any file the tool has not identified, including to read a version.
    * Writing or repairing another tool's records: lock files, plugin records, an agent's version folders.
    * Moving an agent from one install method to another.
    * Copying or syncing a skill between agents.
    * Removing an agent's settings, skills or login data on uninstall.
    * Actions on the WSL side from the Windows screen, and any use of root without a password.
    * A flag that skips confirmation, and batches across sources.
    * Free shell text in the data file, and a data file fetched at run time that can change actions.
    * uv support.
    * Disputed between reviewers: the tool's own apt, npm and winget code; the full-screen interface; the combined Windows + WSL screen; JSON for every view; publishing in the first version.

## Key Decisions & Staging for Next Steps

### Decisions already fixed by the owner

* Skills are matched by content and do not have to be installed through the tool.
* **Accepted 2026-12-03: language and git.** muster is written in Rust, with ratatui for the terminal screen (the library yazi uses). It stays one executable per system. The skills update check uses the git installed on the machine; without git that check shows "not checked" and everything else works. This answers question 22.
* No merging of edited skills.
* Agents and hand-installed programs are the first priority.
* The tool is meant to be published.
* **Accepted 2026-12-03, in answer to the main objections:**
    * Safety: the tool acts only on items it has positively identified and that nothing else manages. Everything else is listed with no action. It never runs an unidentified file to read its version. This answers questions 9 and 12.
    * Unknown state: every item has a status that separates "current" from "not checked" and "cannot tell". The summary never says everything is up to date while any item is unchecked.
    * Build order: agent CLIs and hand-installed programs first, then skills, then packages. This answers question 1.
    * Skills: the fingerprint experiment is finished before design, with whole folders and with history read from local copies of the repositories. The update rule stays only if the experiment supports it.

### Owner's answers received after the review

The reviewers worked from two assumptions that the owner has since corrected. Their analysis is left as written; read it with these changes.

* **Audience: anyone, Windows and WSL first.** This answers question 32. Linux without apt and macOS are in the intended audience but are not built or tested in the first version. The data file still needs operating system and processor keys from the first version (publishing edge case 16).
* **Use: on demand.** The owner opens the tool when he wants to check. He does not want a notifier. The `check` command is no longer a goal. It may exist as plain command-line output of the same data, but nothing is designed around shell start or a status bar.
* **What this removes.** The objection that the usage pattern calls for a notification and not a screen (UX lens). The cost and risk of `check` at shell start: the cache-refresh problem, `check` starting WSL, and `check` in the shell profile. Questions 28 and 29 no longer apply. Questions 11 and 24 change from "count in `check`" to "count in the summary line of the screen".
* **What this adds.** The moment the tool is opened is the whole use. It must show cached results at once, mark their age, and refresh while the owner watches. A refresh that takes minutes (winget, apt, GitHub history) must not block the first screen.
* **Count of copies.** The Windows folders hold 79 entries and the experiment compared 77. The difference: `~/.agents/skills` (1 entry) was not scanned, and the Claude-managed `synced` folder has no `SKILL.md`.

### Owner's notes on skills, received 2026-12-03 from another session

The owner raised these while trying to see the skills his Claude Code can use. The full notes are in `docs/skills-problems.md`; machine facts are in `docs/private/skills-on-this-machine.md`. No decision above was changed because of them.

**What the notes ask for.**

* **Show what each skill does.** Claude Code's `/skills` lists a name, a source (user, plugin, claude.ai sync), flags and a token estimate. It shows no description. The owner cannot tell what a skill is for without opening its `SKILL.md`.
* **No dependence on Herdr.** Seven Herdr add-ons for skills were tried and rejected for this reason. This agrees with the single executable. A Herdr panel on top of the JSON output stays optional.
* **A list is not enough.** The owner wants to act on each skill. The notes do not say which actions.
* **The look follows the Jig workbench.** Its colours are recorded in `docs/design-reference.md`. Its screens were not seen: the app needs a one-time address from `jig ui`.

**What this changes in the analysis.**

* **Experiment 2 covered less than `/skills` shows.** It scanned the user skill folders only. In WSL that is 16 of the 38 skills Claude Code lists there. The other 22 are 15 synced from claude.ai and 7 from a plugin (measured). A fourth kind, skills inside the repository the agent runs in, was not scanned either.
* **Where skills live depends on a setting.** Claude Code reads them from the folder named by `CLAUDE_CONFIG_DIR`, else `~/.claude`. The owner also runs Claude with a second folder, `~/.claude-jig` (measured from his `claude-jig-sync` script). One machine can hold several sets of Claude skills.
* **"Which skills do I have" has no single answer.** It depends on the machine, on the config folder in use, and on the repository the agent is started in. An inventory per machine does not answer "what can this agent use here".
* **Descriptions need a real YAML reader.** They sit in the front matter of `SKILL.md` and can run over several lines in two different forms.
* **It strains the accepted safety rule.** Plugin skills and synced skills are managed by something else. Under the rule they are listed with no action. For those, "control" can be no more than what their manager offers: a plugin can be updated or removed as a whole through `claude plugin`; a synced skill cannot be changed from this machine.
* **It strains the accepted build order.** Skills come third, after agent CLIs and hand-installed programs. These notes describe a problem the owner has today.
* **It widens the product.** The concept was an update observer. Reading descriptions and acting on single skills is a skill browser. Main objection 5 (the first stage must not become a second copy of an existing tool) applies with more force: two products in one screen need two first stages.

**Owner's answers, 2026-12-03.**

* **Build order stays as accepted** (agent CLIs and hand-installed programs, then skills, then packages). Question 37 is answered.
* **Control over skills is wanted for all agents, from an existing tool if one does it without reinstalling.** Two were checked against their own documentation, not run:
    * **asm** (luongnv89/asm, MIT, needs Node.js 22+). Reads skills where they already are, across 21 agents. Lists, searches by description, shows one skill, turns one off and on (it renames `SKILL.md`), removes one. It has a terminal screen. Its update check works from its own lock file, so it covers only skills installed through it. Its pi folder is `~/.pi/skills`; the owner's is `~/.pi/agent/skills`, which needs a custom entry in its config. Its README does not mention Windows.
    * **skillshare** (runkids/skillshare, v0.36.2, one executable). Does not work in place. It keeps one central folder and replaces each agent's skill folders with links to it (`backup`, `collect --all`, `sync`). Nothing is downloaded again. Where a name exists in several agents it keeps one copy and reports the rest; the owner has such names, some with differing content (Experiment 2). Adopted skills count as "local" and its update check skips them. Its Codex folder is `~/.agents/skills`; the owner's is `~/.codex/skills`. After adoption it offers the most control: on/off, per-agent filters, manual-only, removal to a 7-day trash.
    * **Neither** reports updates for skills it did not install. Neither changes skills synced from claude.ai.
* **Owner's direction, 2026-12-03 (later message):** muster closes these gaps itself; asm and skillshare are not adopted. The skills stage therefore covers control in place as well as update status. Proposed, not yet confirmed:
    * **Actions on a skill in an agent's own folder:** read the description and full text, turn off and on, remove, update under the accepted match rule, copy to another agent. Answers question 35.
    * **Plugin skills and claude.ai-synced skills:** shown with description and the name of what manages them; no action on a single skill. Answers question 36.
    * **Limits that stay:** a skill whose source repository is not in the catalog shows "cannot tell" for updates (9 of 96 copies in Experiment 2); synced skills cannot be changed from the machine.
* **Checked for the choice of language, 2026-12-03.** Reading repository history without a git install (proposed answer to question 22) needs a git library that can fetch without file contents. go-git has this only in v6 (v6.0.0-beta.2, released 2026-12-02); its stable v5.19.4 does not. It cannot fetch a withheld file later, so the files of a new skill version must be downloaded another way. Rust's gitoxide lists this kind of fetch as not done. Terminal screen libraries: Bubble Tea v2.2.0 and Lip Gloss v2.1.1 (Go), ratatui v0.30.2 (Rust).
* **Cost of fetching without that ability, measured 2026-12-03 on the eight repositories of Experiment 2.** History only: 15 MB, 10 seconds. Whole repositories: more than 449 MB and more than 4.7 minutes; one repository (`pbakaus/impeccable`) had passed 381 MB and was stopped unfinished. libgit2, the other git library usable from Rust, has had this ability as an open request since 2020. gitoxide can send the request at its lowest level (`gix-protocol`) but does not handle the result.
* **Git is already present** on both of the owner's systems, and Claude Code on Windows needs it. If the skills update check may require an installed git (showing "not checked" without it), no git library is needed and the language choice no longer depends on this point. The owner has raised Rust (yazi is written in it, on ratatui). Neither Go nor Rust is installed on the owner's systems. **The owner accepted this condition and chose Rust on 2026-12-03.**

### Owner's answers and a new idea, 2026-12-03

* **Question 5 is confirmed and question 31 is answered** (see both in the list of open questions).
* **New idea from the owner: offer to switch how a program is installed**, for example from a copied-in or npm-installed program to winget, so that it is easier to keep updated. Measured the same day on Windows:
    * **Most programs need no switch.** 60 of 119 installed programs are already tied to a winget package. A program installed by its installer is usually recognised by winget (Zed, Git, GitHub CLI). For these muster only has to show "managed by winget".
    * **winget has packages for two of the agent CLIs:** `Anthropic.ClaudeCode` (2.1.334) and `OpenAI.Codex` (0.173.0). None was found for opencode, pi, hermes or agy's command-line program.
    * **Searching by name is unsafe.** "Codex" returns an unrelated program first (`jcv8000.Codex`). "Hermes" returns a "Hermes Agent" from another publisher (`fathah.HermesDesktop`).
* **Edge cases of a switch.**
    1. **Wrong match.** *Damage.* The package is a different program with the same name. Guard: offer a switch only where the catalog names the package; never from a name search.
    2. **The program updates itself.** *False report.* claude and agy replace their own files; the package manager's record then shows the wrong version. Guard: no switch for a program with its own updater.
    3. **The package is older.** *Damage.* The switch would be a downgrade. Guard: compare versions first; refuse when the package is older.
    4. **Files kept beside the old copy.** *Damage.* Removing the old copy removes them. Guard: move the old copy aside; do not delete it.
    5. **Two copies during the switch.** *False report.* PATH order decides which one runs. Guard: after installing, check which file the name resolves to before touching the old copy.
    6. **Linux.** apt is often far behind the publisher, so a switch there usually means a downgrade, or adding a third-party source with sudo.
* **Proposed, not yet confirmed: two steps.** First a read-only hint, "also available from winget as <id>", with the exact command. Later a guided switch under the guards above. Both belong to the packages stage, because they need the winget support built there.


### First-stage facts, measured 2026-12-03

Details are in `docs/private/stage1-facts.md`. This covers most of staging step 2. Still not measured: where agy and hermes publish a latest version, and how many winget and apt items are real.

* **Every agent CLI found reports its version.** Eight agents on two systems: claude, codex, pi, droid, agy, hermes, opencode, dsh.
* **Six of the eight have a known place for the latest version.** Five use the npm registry. claude uses a plain-text address of its own. agy offers only its own `agy update`; hermes is a git checkout.
* **Behind on the day of measurement:** codex (0.166.0, latest 0.173.0), pi on Windows (0.99.1, latest 1.7.0), droid (0.233.0, latest 1.25.0), opencode (2.0.27, latest 2.4.3), dsh. claude was current on both systems.

**Edge cases this adds.**

1. **The same name runs different programs depending on how the shell starts.** *False report.* In WSL, a plain shell started through `wsl.exe` does not see `~/.local/bin` or nvm; a login shell does. `pi` resolves to two different files. Guard: the combined Windows and WSL view starts the Linux side in a login shell, and each row shows the full path it was read from.
2. **Release channels.** *False report.* claude publishes "latest" and "stable" (2.1.334 and 2.1.331 on the day). Comparing against the wrong one reports a false update or a false "current". Guard: read the channel from the agent's own settings; show the channel beside the version.
3. **"Latest" is not the highest number.** *False report.* dsh's "latest" tag is a release candidate and its "alpha" tag is numbered higher. Guard: follow the publisher's tag; never sort versions to find the newest.
4. **A third kind of install.** pi on Windows is neither an npm global nor a single file. It keeps its version in a text file and its releases in its own folder. Guard: the catalog describes, for each agent, each known way it can be installed and how to read the version in each.
5. **An agent that is a git checkout.** hermes. Guard: its version comes from its own output or its checkout; updating is left to its own command.
6. **Leftovers beside the program.** agy leaves a 282 MB `.old` copy in the PATH folder after it updates itself. Guard: recognise the pattern and list it as a leftover of that agent, not as a program.
7. **PATH is unreliable as an inventory.** The Windows user PATH names 4 folders that do not exist and one folder twice. Guard: report these; do not fail on them.
8. **A manager wrongly recorded as absent.** proto is installed on Windows with nothing in it. Edge case 6 under "Managers the owner does not have" must include it.
9. **One skill folder used by two agents.** pi in WSL loads three skills by path from Claude's skill folder. Turning off or removing one there changes pi too. Guard: before any action on a skill, show every agent that reads that folder.
10. **A fourth agent with skills.** hermes has its own skills folder, which Experiment 2 did not count.

### Open questions the owner must answer

**Scope and order**

1. Which wins: the stated priority (agents and hand-installed programs first) or the proposed build order (packages and skills first)? Was the build order chosen on purpose, for example to prove skill matching early?
2. Should the tool carry its own apt, npm and winget code, or leave packages to native commands and existing tools?
3. Is a full-screen interface needed in the first version, or do `check` plus a plain list cover the use?
4. Is the combined Windows + WSL screen your requirement, or is one tool per side enough?
5. **Answered 2026-12-03:** muster runs an update itself only where the item has its own update command, after showing the command; for a hand-installed program with no updater it shows the link or command and stops. The question read: For which kinds must the tool run the update itself, and for which is "report and print the command" enough? Is report-only acceptable for hand-installed programs in the first published version?
6. How do you learn about updates today? When did a missed update last cost you something? Do you ever decline an update? If never, would a scheduled topgrade run be enough?
7. Why were gh, helm, kubectl, the JDK and mongosh installed by hand? Would you move them under mise or vendor apt repositories once?
8. Is uv in scope? May the tool ever install something new, such as a Linux copy of codex?

**Safety**

9. Home-directory items raise no sudo or Windows prompt. Do you accept "act only on what is positively identified and owned by nobody else" in place of a never-touch list?
10. Does "no never-touch list" also rule out a small built-in set of "managed by something else" entries: the `synced` folder, company-managed links, the WSL and Ubuntu entries in winget?
11. Do you accept a hold list for pinned or company-managed items, so they do not keep `check` above zero?
12. May the tool ever execute a file it cannot identify, given that `vpn` and the company tools sit in the scanned folder?
13. Is a flag that skips confirmation allowed? May an agent drive update and uninstall?
14. Does removing an agent mean the program only, or its settings, skills, history and login data too?
15. How long are undo copies kept, and what size limit applies?

**Skills**

16. Does a match need every file in the folder, or `SKILL.md` only? Does "exactly equals" allow line-ending differences and extra local files? What happens to extra local files on update?
17. For a copy that matches nothing, which repository is the difference taken against?
18. After the difference is shown, may the tool replace the copy with upstream on explicit request, with an undo copy? Or does "stops" mean never?
19. Should an exact-match update show what changed before it runs?
20. Is one skill one folder in one agent, so three copies are judged separately? Are the per-agent copies meant to differ?
21. For skills covered by another tool's record (a lock file, asm, skillshare, a plugin), should the tool stay out or act through that tool?
22. **Answered 2026-12-03:** through the git installed on the machine, with no token and no API request. The question read: How should history be read: git on the user's machine, an index you build and host, or a required GitHub token? May the tool read an existing token from the environment or from gh, and must it ask first?
23. May the tool keep a small state file that records which commit each copy matched, and marks for "mine, ignore"?

**Agents and hand-installed programs**

24. Should self-updating agents (claude, agy) count as pending in `check`?
25. For the JDK, kubectl, helm and mongod: stay on the installed major line by default, or report the newest overall? May a new major ever be in a batch?
26. Is the Windows npm package `droid` the Droid agent?
27. Should company-managed items appear at all, and may any output name them?

**`check` and state**

28. Should `check` include apt and winget counts? Is a cached answer acceptable at shell start, how old may it be, and what delay is acceptable?
29. What refreshes the cache, given that you do not open the tool daily?

**Windows + WSL**

30. Should the Windows screen act on WSL items or only show them? May it start a stopped WSL?

**Publishing**

31. **Answered 2026-12-03:** the first release is source on GitHub with ready-made programs for Windows and Linux, with no signed Windows build and no support promise until the owner has used it for a while. The question read: Does "publish" mean source on GitHub with no promises, or a supported tool with signed Windows builds? Will you pay for code signing, or accept that the build may be blocked on company machines, including your own?
32. Is the published tool for people with a setup like yours, or for anyone? This decides Linux without apt and other managers.
33. Is the data file built into the executable or fetched? Who reviews contributed entries, and how many will you keep verified?
34. How is the tool installed and updated on each side?

**Skills notes (added 2026-12-03)**

35. Which actions make up "control" over a skill? Candidates: read the description and the full text, update, remove, turn off without removing, copy to another agent or to the other machine.
36. For skills managed by a plugin or by claude.ai sync, is "listed, with no action" acceptable, as the accepted safety rule implies?
37. Answered 2026-12-03: no, the accepted build order stays.
38. Should the skills view answer "what can this agent use in this folder" (config folder and repository skills included) or "what is on this machine"?
39. Which agents' skills must show descriptions in the first version: Claude Code only, or Codex and pi too?
40. Is the Jig workbench look required in the first version? Its screens have not been seen; a `jig ui` address or screenshots are needed first.

### Staging for next steps

**2026-12-03:** the design of the item model and the first stage is in `docs/designs/muster-first-stage.md`.

**2026-12-03:** the first stage is built and tested on Windows and in WSL. What was built, what was checked and how it differs from the plan is in the section "What was built" of that document.

1. **Done 2026-12-03: see "Experiment 2" in Analysis.** The original step read: **Finish the fingerprint experiment before design.** Fingerprint every file in each folder. Read history for the 6 same-name copies and the 12 unmatched. Include the 19 WSL copies. Record the request count against the 60 per hour limit. Record how many copies match two repositories and how many differ only in line endings. Explain the 79 against 77.
2. **Mostly done 2026-12-03: see "First-stage facts".** The original step read: **Measure the missing facts.** How Claude plugins and pi extensions expose versions. Where Droid and agy publish a latest version. Whether git is installed. Hand-installed programs on Windows. How many of the 21 winget and 30 apt items are real.
3. **Answer questions 5, 16 and 31.** Questions 1 and 9 are answered (see "Decisions already fixed by the owner"). Question 22 was answered on 2026-12-03. Questions 5 and 16 have proposed answers in "Experiment 2" that the owner has not confirmed. Question 31 is open. These block the design. The others can be settled during `/egm-draft`.
4. **Fix the item model first.** Item identity, the owner field, the status words and the stored evidence go into the first build stage, whatever that stage covers.
5. **Decide on publishing after a period of the owner's own use**, as the scope reviewer proposes, or settle signing and the data file model now, as the other reviewers require for a published release.
