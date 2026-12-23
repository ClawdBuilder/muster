# Security policy

## Report a vulnerability privately

[Report a vulnerability to the maintainers on GitHub](https://github.com/ClawdBuilder/muster/security/advisories/new). You can also open the repository's **Security** tab and choose **Report a vulnerability**.

Keep sensitive details out of public issues, discussions and pull requests. If the problem involves a real credential, revoke or rotate it before sharing a redacted example.

A useful report includes the following information when available.

- The output of `muster --version` or the affected commit, operating system, shell and relevant manager.
- The smallest steps that demonstrate the problem with invented paths, package names and data.
- What Muster did, what you expected, and which files or information were affected.
- Whether a confirmation appeared and whether `--offline` or a hold was active.

Please leave out live secrets, private registry addresses, full inventories and unedited logs. Describe a destructive effect without repeating it on a real installation. Use the private report for follow-up and coordinate disclosure there.

## What to report

Examples include a scan running an unrelated executable, a private package name reaching a public registry, an action modifying the wrong installation, or a confirmation or checksum check being bypassed.

For ordinary installation errors or feature requests, use [Support](SUPPORT.md). When the impact is unclear, start with a private report.

## Versions and trust

Start with the [latest stable release](https://github.com/ClawdBuilder/muster/releases/latest) when it is safe to reproduce an issue. Reports about older versions or the development branch are welcome. Include the affected version even if you cannot retest it. This project does not promise backports to older releases.

Muster can run version probes and, after confirmation, invoke external managers and updaters. Review local catalog entries and the proposed command before trusting them. The [installation guide](docs/installation.md) explains how to check release files against `SHA256SUMS`. The Windows binary is unsigned.

## Skill sharing

Report unexpected writes, replaced links or unapproved exposure to other agents privately. Use invented names and text to demonstrate a problem. Skill comparisons can include private file excerpts. Avoid posting their full output or recovery records.

A shared master is writable through its links. Confirm who may read the folder and review scripts before sharing. See [skill centralization](docs/guide.md#centralize-a-skill) for the difference between shared discovery and selective links.
