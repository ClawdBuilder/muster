# Share agent skills across Windows and WSL

**Decision · 2026-12-23 · Based on Muster 0.4.1**

**Keep existing folders until the user explicitly chooses to centralize.**
Save preferences separately in each environment. Defaults suggest what to
review and never authorize changes. [Independent sharing](#architecture-review--2026-12-23)
preserves the original. [Centralization](#one-master-per-environment) gives
multiple readers the same files. The original planning brief follows.

## The job

I want to install a skill once, choose which agents should see it by default
and know when a copy has drifted. If I add an agent or set up another WSL
distribution later, I want to see what it would inherit before I change it.
This should work from any terminal, including Rex and Herdr.

Start with a concrete case. A developer has three identical copies of a
review skill on Windows. Their Ubuntu copy has a one-line edit. They want
to make the skill available to another agent in both environments.

1. Find the existing installations and explain which agents can discover
   each one. Show the evidence and any uncertainty.
2. Show the changed line and any differences in scripts or templates.
3. Let the developer keep the Ubuntu variant, pick a source for each
   environment or deliberately reconcile the two.
4. Preview paths, affected agents and recovery options. After confirmation,
   verify the result. Repeating the same operation should propose no changes.

## What Muster already knows

The [Skills guide](../guide.md#skills) describes the current read-only scan.
[Discovery](../../src/skills/discover.rs) groups links to one physical folder
and keeps independent copies separate. [Comparison](../../src/skills/compare.rs)
checks complete folders against published sources. A local difference and
an upstream update answer different questions. Keep those results separate.

The [WSL inventory](../../src/wsl.rs) already brings Linux rows into the
Windows view. Those rows are read-only there. The current [JSON contract](../json-format.md)
says skills have no actions. Review both constraints before adding writes.

## A possible first release

Add a **Where is this skill available?** view to the existing Skills group.
Keep the underlying installation rows and expose the same evidence in the
CLI. The following is an example with invented data.

| Environment | Agent or location | What Muster found | Proposed action |
| --- | --- | --- | --- |
| Windows | Claude Code | User copy A | Keep as a possible source |
| Windows | Codex and Pi | Two independent copies matching A | Offer to share after review |
| Ubuntu | Claude Code | Copy B differs from A | Show diff and preserve B |
| Ubuntu | Shared folder | No copy found | Preview which agents would see B |

Distinguish a file found on disk, an agent known to search that path and a
skill confirmed by the agent. A shared folder alone proves only the first.
If two agents read the same folder, explain that changing it can affect both.
Do not offer individual exclusions that the agent cannot enforce.

The smallest useful action could be **Share** into a missing, user-owned
destination on one system. Compare this against shipping a read-only view
first. A preview-only milestone should still help someone decide which copy
to keep. Replacing existing copies with links is a separate, riskier action.

## Decisions for the design review

| Question | Alternatives to compare |
| --- | --- |
| Where does the authoritative copy live? | Keep the selected original, use a shared directory per environment, or introduce a Muster library with a manifest. Compare portability and what survives uninstalling Muster. |
| What counts as the same skill? | Use a name to find candidates, then compare provenance, full contents and resolved paths. Decide how to present unrelated skills with the same name and line-ending-only differences. |
| How should sharing work? | Use an existing shared search path, directory links or managed copies. Consider Windows junctions, Linux symlinks, unsupported links, custom config roots, precedence and stale copies. |
| What does “default” mean? | A one-time selection, a saved list of agents, or a policy for newly detected agents. Explain who else gains access when a new reader appears. |
| Who applies WSL changes? | Keep each system responsible for its own writes, or let Windows request a reviewed plan from Muster inside a named distro. Compare offline behaviour, permissions and a partial failure. |
| What is safe to manage? | Treat plugins, synced folders and vendor integrations separately. For example, Rex setup can install hooks as well as a skill. Copying a folder cannot reproduce that setup. |
| Which interface comes first? | Compare an action on existing rows with a dedicated skills command. Decide how to preserve existing JSON consumers and whether the TUI and CLI share one plan. |

## Guardrails and tests to agree on

- Scan offline without running skill scripts or fetching private skill names.
  Test with [FakeSystem](../../src/system/fake.rs) and invented paths.
- Cover identical folders, links to a single folder, a script-only edit,
  a locally edited instruction, a broken link and an unreadable destination.
  A failed scan must not be presented as a missing skill.
- Preview exact paths and affected readers. Cancel without writes. If the
  source, destination or link target changes after preview, stop and rescan.
- Preserve managed installations and local edits. Test an interrupted
  operation and recovery without overwriting edits made after sharing.
- Confirm a second run is a no-op. Test Windows and WSL separately, including
  an unavailable distro. Keep the existing read-only paths working.

Start with [skill tests](../../tests/skills.rs), [output tests](../../tests/output.rs)
and [screen tests](../../tests/screen.rs). Review the current restrictions in
[actions](../../src/actions/mod.rs), [holds](../../src/holds.rs) and the
[terminal UI](../../src/ui/mod.rs) before changing behaviour.

## Handoff for the planning session

Ask one model to argue for keeping the existing folders and another to
argue for a central library. Have both walk through the same edited Ubuntu
copy, a new agent, an unavailable distro and a rollback. Compare user effort,
coverage accuracy, data loss risk, maintenance cost and recovery.

Record the chosen design, rejected alternatives and reasons here. Define
the first end-to-end user journey, its acceptance tests, affected modules
and what stays out of scope. Decide separately when to tackle deduplication,
cross-system sync, profiles and Git-backed portability. Then implement the
agreed plan using fixtures before trying any changes on real skill folders.

## Architecture review · 2026-12-23

**First journey.** Select an installation in Skills, compare it with its
namesakes, inspect differences, then review one missing destination. Show the
source, destination, readers, conflicts and recovery path before asking.
Apply locally and verify. Repeating the plan should do nothing. Preserve
independent Windows and Linux variants, including a single edited instruction.

### What the two designs buy

| Choice | Everyday use | If the original disappears | Maintenance and recovery |
| --- | --- | --- | --- |
| Per-environment library | Import first, then publish from a stable master | The imported version survives | Own another copy, reconcile edits in two directions and protect stored originals |
| Keep a selected source in place | Pick an existing folder once, then review missing destinations | Flag the lost source and let the user choose another | Record intent and the last verified placement. No implicit merge base |
| One-time copies with receipts | Choose a source and target every time | Other copies still work | Simplest recovery, but no way to predict defaults for a new agent |

The library argument was strongest when another installer changes the
source, the user edits the destination and the original is later deleted.
A digest can reveal both changes but cannot reconstruct either old file.
That rules out promising a three-way merge from receipts. The argument for
existing folders was strongest when a user already has several independent
copies and an intentional variant. Importing all of them creates a new
ownership decision before the user can even compare them.

### Decisions shared by both designs

- Linux and Windows apply the same rules locally. Windows can compare against
  the default WSL distro. An unavailable or older peer is unknown. Never queue
  writes or silently substitute a different distro.
- Compare whole folders on demand. Group aliases by resolved location. Treat
  a name as a search key, identical bytes as evidence and text line endings
  as a separate difference. Keep local differences independent of upstream
  version checks. Never run a skill to discover it.
- Show the possible readers of the actual destination. Two agents using the
  same folder cannot be given independent exclusions. An agent installed
  later might already see the skill. A search path makes no promise about
  invocation. If precedence is uncertain, show the conflict.
- Start with copies into a missing directory. A default link would make an
  edit through one agent change every reader. Links also depend on agent
  support and local filesystem behavior. Replacing or removing originals
  requires a separate design.
- No terminal integration is needed. Presence of either, both or neither
  terminal environment variable has no effect on skill availability. Leave
  vendor setup, hooks, plugin caches and synced folders to their owners.
- Both interfaces use the same preview and confirmation. Keep the format 1
  inventory, holds and program actions separate. Recovery moves aside only
  an unchanged copy. It cannot reverse actions that an agent already took.

### Implementation and acceptance

1. Exercise discovery and comparison with invented Windows and Linux fixtures.
   Cover a shared physical folder, matching copies, a one-line edit, a changed
   script, line endings and unreadable or truncated scans. No missing result
   may depend on a failed scan.
2. In the skills and WSL modules expose bounded, read-only local comparisons.
   Test an absent distro and a peer without comparison support.
3. In actions and the system boundary stage a single copy off the search
   path, check the plan again, publish without replacing an existing path and
   verify the result. Exercise cancellation, races, interruption, repeated
   runs and a later edit before recovery.
4. Connect the CLI and the existing Skills view to the same operations.
   Test keyboard confirmation, narrow windows and compatibility with existing
   JSON consumers. Use temporary roots for end-to-end writes.

**Later work.** Cross-system sync needs an explicit conflict and failure
model. Profiles can build on recurring sets of choices. Git portability
needs separate review of secrets, history and what is safe to publish.

### Independent copy implementation

The [walkthrough](../guide.md#compare-and-share) covers both interfaces.
[Discovery](../../src/skills/discover.rs) describes the search folders and
their possible readers. [Coverage](../../src/skills/coverage.rs) compares
the selected folder against same-name candidates. A search path is a hint.
A folder, an alias and an actual invocation provide different evidence.

The [tree walker](../../src/skills/tree.rs) bounds a folder at 512 entries,
32 MiB and 12 levels of subdirectories. Raw bytes and executable flags drive
placement checks. Normalizing text line endings affects comparisons only.
A valid comparison can include files too large for the text preview.

[WSL](../../src/wsl.rs) uses a separate versioned response for a single
name on demand. The request contains a hex digest. The response can include
private excerpts, stays between the local environments and is limited to
12 candidates and 4 MiB. A missing response never authorizes a local write.
The ordinary inventory protocol carries no excerpts or actions.

The [planner](../../src/actions/sharing.rs) runs again at confirmation.
It stages the full folder away from the search paths and saves the intended
destination, content digest and directory identity before publishing. A
single filesystem rename must succeed without replacing anything. A
cross-volume move can fail here. The original remains intact. History
distinguishes unfinished staging, published copies with an incomplete
verification record, moved copies and copies needing manual review.

The [CLI](../../src/skills/command.rs) and [Skills panel](../../src/ui/skills.rs)
use this same code. [Sharing tests](../../tests/sharing.rs) cover simulated
machines and native filesystem operations in a temporary home. The
[screen tests](../../tests/screen.rs) exercise the keyboard, scroll gate,
cancellation, remote rows and managed copies.

## One master per environment

The follow-up design adds the explicit [Centralize action](../guide.md#centralize-a-skill)
to the comparison panel. The first decision still applies to independent
copies. A one-time share never turns into a link automatically.

**Universal** uses the shared user search folder as the master. This keeps
the files usable without Muster. Agents that discover that folder directly
need no extra personal entry. Claude can use a directory link. The tradeoff
is that future agents may see the skill automatically.

**Selective** keeps the master under the local Muster data directory and
uses directory links in the source and selected personal roots. A folder can
have several readers. The preview names those readers and warns about
overlap. A shared copy already visible to all readers blocks selective
migration. Removing a selective master would break its links, so this
directory must be retained across upgrades and cleanup.

**Independent** keeps the existing layout. Separate Windows and WSL masters
make intentional differences possible. The comparison protocol never accepts
a write request.

### Migration and recovery

The [migration planner](../../src/actions/sharing/central.rs) checks personal
roots, installer ownership, aliases, readers, directory identities and full
tree digests. It reuses an identical master and refuses to merge different
contents. After confirmation it prepares any new master and directory links
in private storage, rechecks the plan and writes a journal before moving
any originals. An existing preferred source follows its verified migration
by identity. Its original preference record remains available for undo.

Each rename refuses replacement. The whole operation spans several paths,
so it can be interrupted. The journal records which entries existed and
their identities. Muster verifies that links resolve before moving originals
aside and checks discovery after publishing. On failure it attempts to
reverse completed moves. Recovery reconstructs the remaining moves from
the journal and the filesystem. It preserves an existing master, rejects
replacements and later edits, and refuses to retire a master with additional
discovered links. No promise is made about links outside the scanned roots.

[Migration fixtures](../../tests/centralize.rs) cover both modes, conflicts,
failed publication, replaced links and undo. [Native tests](../../tests/sharing.rs)
exercise directory links, renames and recovery in a temporary home.
