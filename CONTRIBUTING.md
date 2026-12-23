# Contributing to Muster

A useful first contribution can be as small as a clearer error message, a sample installation that Muster misidentified, or a fix to a catalog entry. Please follow the [code of conduct](CODE_OF_CONDUCT.md).

## Choose where to start

- **Found a bug or missing tool?** Search [existing issues](https://github.com/ClawdBuilder/muster/issues) or [open a report](https://github.com/ClawdBuilder/muster/issues/new/choose). Include the install method and a small, redacted example.
- **Found a security problem?** [Report it privately](SECURITY.md) before sharing details or opening a pull request.
- **Changing how a manager works?** An issue describing a real installation and the expected action helps settle the behaviour before a large change. A small fix can go straight to a pull request.

## Run a checkout

Fork the repository, clone your fork, and create a branch from an up-to-date `main`. With [rustup](https://rustup.rs/) installed, Cargo picks up the [pinned Rust toolchain](rust-toolchain.toml). See the [build guide](docs/installation.md#building-from-source) for Windows and Linux prerequisites.

```sh
git switch -c fix-tool-detection
cargo build --locked
cargo run --locked -- --version
cargo test --locked --test catalog
```

To preview the interface on your own machine, run `cargo run --locked -- --offline`. This skips online checks. Local version probes can still run. Use fixtures for tests that would update, remove, adopt or restore a program.

## Find the right code

| Change | Start here | Focused tests |
| --- | --- | --- |
| Add a coding agent or program | [Catalog guide](docs/catalog.md#a-first-example), [built-in entries](catalog/) | `cargo test --test catalog --test probe` |
| Identify a file or resolve a link | [Discovery and classification](src/probe/) | `cargo test --test probe` |
| Read installation records or check versions | [Managers](src/managers/), [version sources](src/latest.rs) | `cargo test --test managers --test latest` |
| Change skill comparison, sharing or recovery | [Skills](src/skills/), [planner](src/actions/sharing.rs), [migrations](src/actions/sharing/central.rs) | `cargo test --test skills --test sharing --test centralize` |
| Change a confirmation, update or removal | [Actions](src/actions/) | `cargo test --test actions --test adopt --test own` |
| Change the terminal interface | [UI](src/ui/), [design reference](docs/design-reference.md) | `cargo test --test screen --test terminal` |
| Change command output | [Output](src/output/), [JSON format](docs/json-format.md) | `cargo test --test output` |

### Example PR for a new tool

1. Check whether an existing manager already recognizes the installation. For a catalog entry, choose [agents](catalog/agents.toml) or [programs](catalog/programs.toml) and include evidence beyond the filename.
2. Show how to read the installed version and where the publisher provides the latest version. If there is no reliable source, leave the check unavailable.
3. Add one case that matches the real installation and one unrelated file with the same name. Verify the unrelated file never runs. A good starting point is `a_name_only_match_is_likely_and_is_not_run` in [tests/probe.rs](tests/probe.rs).
4. Run `cargo run --locked -- catalog` to check the built-in entries alongside any local entries. Mention the installation method and platforms you tested in the PR.

## Protect the user's machine

Use the [Windows and Linux fixtures](tests/fixtures/) and [FakeSystem](src/system/fake.rs) for reproducible examples. The [test helpers](tests/common/mod.rs) load them. Add only the files, command results and web responses the test needs. Use invented names and paths. Preserve the original line endings in fixture files.

When a change touches these behaviours, test the corresponding failure case too.

- **Identification and ownership.** Preserve the package manager's record when a catalog name also matches. Check links, duplicate commands and the selected installation root.
- **Privacy.** Use `ran()` and `fetched()` to check what the scan actually did. Keep local and private package names out of public registries. Check offline behaviour and use `assert_clean()` to catch unexpected calls.
- **Changes to files.** Show the command and its effects before confirmation. Respect holds. Recheck files before permanent deletion and verify an independent replacement before moving a manual copy.
- **Agent skills.** Use invented skills and isolated homes for migrations. Test cancellation, failed publication, recovery and later edits. Never include real skill text or comparison excerpts in fixtures or screenshots.
- **Terminal behaviour.** Keep slow work off the input loop. Check small windows, keyboard navigation, cancellation and failures. A hidden confirmation must never accept input.

## Before opening a pull request

Keep the diff focused. For a bug fix, include a test that reproduces the problem. For a visible change, update the relevant guide and include a screenshot with sample data when it helps. For documentation changes, check the examples and links you changed.

For code changes, run the checks used by [CI](.github/workflows/ci.yml).

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Open the pull request against `main`. Describe what someone will notice, how you verified it and any platform you could not test. GitHub runs checks on Windows and Linux. You can contribute from either one.

Muster is distributed under the [MIT licence](LICENSE).
