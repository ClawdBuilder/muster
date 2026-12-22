# Installing Muster

For the one-line commands, see [Install](../README.md#install). Each [release](https://github.com/ClawdBuilder/muster/releases/latest) includes a Windows executable, a Linux executable that also runs in WSL, and `SHA256SUMS`. Both builds target x86-64.

The scripts download the selected release, compare the executable with its SHA-256 checksum and install it for the current user. You can read the [PowerShell script](../install.ps1) and [shell script](../install.sh) before running them.

## Windows

The PowerShell installer puts `muster.exe` in `%USERPROFILE%\.local\bin`. It adds this folder to your user PATH if needed. Open a fresh terminal and run `muster --version`.

To install manually, download `muster-windows-x86_64.exe` and `SHA256SUMS` from the same release. In the download directory, run the following PowerShell command.

```powershell
(Get-FileHash .\muster-windows-x86_64.exe -Algorithm SHA256).Hash.ToLower()
```

Compare the output with the `muster-windows-x86_64.exe` entry in `SHA256SUMS`. If they differ, stop. If they match, rename the file to `muster.exe` and place it in a directory on your PATH.

The Windows executable is unsigned. Windows SmartScreen may warn you when you first run a file downloaded through a browser.

## Linux and WSL

The installer uses `~/.local/bin`. If your shell cannot find `muster`, add this line to `~/.bashrc` or `~/.zshrc` and open a new terminal.

```sh
export PATH="$HOME/.local/bin:$PATH"
```

For a manual install, download `muster-linux-x86_64` and `SHA256SUMS` from the same release. In the download directory, check the file first.

```sh
grep ' muster-linux-x86_64$' SHA256SUMS | sha256sum -c -
```

Once the check prints `OK`, install the executable.

```sh
mkdir -p "$HOME/.local/bin"
install -m 755 muster-linux-x86_64 "$HOME/.local/bin/muster"
muster --version
```

To see both Windows and WSL in the same list, [set up both copies](guide.md#offline-and-wsl).

## Installer settings

Set these environment variables before running the installer.

| Variable | Effect |
| --- | --- |
| `MUSTER_INSTALL_DIR` | Choose a different installation directory. |
| `MUSTER_VERSION` | Choose a specific tag, such as `v0.3.0`. The default is the latest published release. |
| `MUSTER_NO_MODIFY_PATH` | On Windows, set to `1` to leave your PATH unchanged. |

## Updating and uninstalling

Run `muster self-update` or press `u` on the Muster row. After you confirm, Muster checks the release, verifies the downloaded file against `SHA256SUMS` and runs the new executable to check its version before replacing the old one. Reopen Muster to use the new version. For a version older than 0.1.3, run the install script again.

To uninstall, run `muster restore` first and recover any moved files you want to keep. Delete the executable from the installation directory. You can also remove the [settings and data directories](guide.md#files) when you no longer need the restore folder or action history.

## Building from source

The repository pins the Rust toolchain in [rust-toolchain.toml](../rust-toolchain.toml). On Windows, use Visual Studio Build Tools for the MSVC target or MinGW GCC with the GNU target. On Linux, a static release build needs a musl C compiler such as the one in `musl-tools`.

```sh
cargo build --locked --release
cargo build --locked --release --target x86_64-unknown-linux-musl
```

The native build writes `target/release/muster` or `target/release/muster.exe`. The musl build writes `target/x86_64-unknown-linux-musl/release/muster`.

Run these checks before submitting a change.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The inventory tests use [sample machines](../tests/fixtures). The [terminal tests](../tests/terminal.rs) also launch real child processes in a pseudoterminal to check prompts, resizing and exit codes without updating any installed tools.
