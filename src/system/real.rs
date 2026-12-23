//! The real machine.
//!
//! Probes and quiet actions run with standard input closed. Interactive
//! actions use the popup's terminal or the caller's terminal. Web requests
//! use the operating system's certificate store and proxy settings.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{FileInfo, FileKind, ProcessInfo, RunOutput, RunRequest, System, WebAnswer, WebError, console::Console};
use crate::platform::SystemKind;

/// The most text muster keeps from one web answer. A longer answer is an
/// error, not cut short. The largest answers muster reads are Rust's channel
/// manifests (`channel-rust-stable.toml`, about 0.9 MB in December 2026)
/// and Node.js's release list (`dist/index.tab`, about 0.2 MB); the cap
/// leaves room for both to grow.
const WEB_BODY_CAP: u64 = 4 * 1024 * 1024;
/// The largest file muster downloads.
const DOWNLOAD_CAP: u64 = 256 * 1024 * 1024;

#[derive(Default)]
pub struct RealSystem {
    agent: OnceLock<ureq::Agent>,
    /// Folders put in front of PATH by `prepend_path`, the first first.
    path_front: Mutex<Vec<String>>,
}

impl RealSystem {
    pub fn new() -> RealSystem {
        RealSystem::default()
    }

    /// A command for a program, with PATH as `env` gives it when folders were
    /// put in front of it.
    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        let changed = self.path_front.lock().is_ok_and(|front| !front.is_empty());
        if changed && let Some(path) = self.env("PATH") {
            command.env("PATH", path);
        }
        command
    }

    fn capture(&self, request: &RunRequest, tail: bool, console: Option<&Console>) -> io::Result<RunOutput> {
        let mut child = self
            .command(request.program)
            .args(request.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (stdout, stdout_done) =
            collect(child.stdout.take().expect("stdout is piped"), request.output_cap, tail, console.cloned());
        let (stderr, stderr_done) =
            collect(child.stderr.take().expect("stderr is piped"), request.output_cap, tail, console.cloned());

        let deadline = Instant::now() + request.time_limit;
        let mut timed_out = false;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                timed_out = true;
                let _ = child.kill();
                break child.wait()?;
            }
            thread::sleep(Duration::from_millis(5));
        };
        // A program started by the one we ran can keep the streams open after
        // it ends. Do not wait for that.
        let grace = Duration::from_millis(if timed_out { 50 } else { 500 });
        let _ = stdout_done.recv_timeout(grace);
        let _ = stderr_done.recv_timeout(grace);
        let take = |kept: &Arc<Mutex<Vec<u8>>>| kept.lock().map(|kept| kept.clone()).unwrap_or_default();
        Ok(RunOutput { code: status.code(), stdout: take(&stdout), stderr: take(&stderr), timed_out })
    }

    fn agent(&self) -> &ureq::Agent {
        self.agent.get_or_init(|| {
            let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
            ureq::Agent::config_builder()
                .tls_config(tls)
                .http_status_as_error(false)
                .max_redirects_will_error(false)
                .user_agent(concat!("muster/", env!("CARGO_PKG_VERSION")))
                .build()
                .into()
        })
    }
}

/// Reads a stream to its end, keeping at most `cap` bytes, and reports when
/// it is done.
fn collect<R: Read + Send + 'static>(
    mut stream: R,
    cap: usize,
    tail: bool,
    console: Option<Console>,
) -> (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>) {
    let kept = Arc::new(Mutex::new(Vec::new()));
    let (done, finished) = mpsc::channel();
    let writer = Arc::clone(&kept);
    thread::spawn(move || {
        let mut block = [0u8; 8192];
        loop {
            match stream.read(&mut block) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if let Some(console) = &console {
                        console.pipe(&block[..count]);
                    }
                    let mut kept = writer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    if tail {
                        let take = count.min(cap);
                        let discard = (kept.len() + take).saturating_sub(cap);
                        kept.drain(..discard);
                        kept.extend_from_slice(&block[count - take..count]);
                    } else {
                        let room = cap.saturating_sub(kept.len());
                        kept.extend_from_slice(&block[..count.min(room)]);
                    }
                }
            }
        }
        let _ = done.send(());
    });
    (kept, finished)
}

impl System for RealSystem {
    fn current_exe(&self) -> io::Result<String> {
        Ok(std::env::current_exe()?.to_string_lossy().into_owned())
    }

    fn kind(&self) -> SystemKind {
        SystemKind::host()
    }

    fn env(&self, name: &str) -> Option<String> {
        let value = std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
        let is_path = match self.kind() {
            SystemKind::Windows => name.eq_ignore_ascii_case("PATH"),
            SystemKind::Linux => name == "PATH",
        };
        if !is_path {
            return value;
        }
        let front = self.path_front.lock().map(|front| front.clone()).unwrap_or_default();
        if front.is_empty() {
            return value;
        }
        let sep = self.kind().list_sep().to_string();
        Some(front.into_iter().chain(value).collect::<Vec<_>>().join(&sep))
    }

    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(folder)? {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }

    fn info(&self, path: &str) -> io::Result<FileInfo> {
        let meta = fs::symlink_metadata(path)?;
        let file_type = meta.file_type();
        // Directory junctions are reparse points too. Unreadable targets
        // must not be treated as ordinary personal directories.
        #[cfg(windows)]
        let junction = {
            use std::os::windows::fs::MetadataExt;
            file_type.is_dir() && meta.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let junction = false;
        let kind = if file_type.is_symlink() || junction {
            FileKind::Link
        } else if file_type.is_dir() {
            FileKind::Folder
        } else if file_type.is_file() {
            FileKind::File
        } else {
            FileKind::Other
        };
        let link_target = match kind {
            FileKind::Link => fs::read_link(path).ok().map(|target| target.to_string_lossy().into_owned()),
            _ => None,
        };
        #[cfg(unix)]
        let executable = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o111 != 0
        };
        #[cfg(not(unix))]
        let executable = true;
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_secs() as i64);
        Ok(FileInfo { kind, size: meta.len(), modified, executable, link_target })
    }

    fn read(&self, path: &str, limit: usize) -> io::Result<Vec<u8>> {
        let mut content = Vec::new();
        fs::File::open(path)?.take(limit as u64).read_to_end(&mut content)?;
        Ok(content)
    }

    fn read_range(&self, path: &str, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut file = fs::File::open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut content = Vec::with_capacity(len);
        file.take(len as u64).read_to_end(&mut content)?;
        Ok(content)
    }

    fn run(&self, request: &RunRequest) -> io::Result<RunOutput> {
        self.capture(request, false, None)
    }

    fn fingerprint(&self, path: &str) -> io::Result<[u8; 32]> {
        use sha2::{Digest, Sha256};
        let mut file = fs::File::open(path)?;
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 256 * 1024];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                return Ok(digest.finalize().into());
            }
            digest.update(&buffer[..count]);
        }
    }

    fn run_tail(&self, request: &RunRequest) -> io::Result<RunOutput> {
        self.capture(request, true, None)
    }

    fn run_live(&self, request: &RunRequest, console: &Console) -> io::Result<RunOutput> {
        if console.interactive() {
            console.run_pty(request, self.env("PATH"))
        } else {
            self.capture(request, true, Some(console))
        }
    }

    fn run_attached(&self, program: &str, args: &[String]) -> io::Result<Option<i32>> {
        Ok(self.command(program).args(args).status()?.code())
    }

    fn web_get(&self, url: &str, time_limit: Duration, follow: bool) -> Result<WebAnswer, WebError> {
        let result = self
            .agent()
            .get(url)
            .config()
            .timeout_global(Some(time_limit))
            .max_redirects(if follow { 5 } else { 0 })
            .build()
            .call();
        let mut response = match result {
            Ok(response) => response,
            Err(error) => return Err(web_error(error)),
        };
        let status = response.status().as_u16();
        let location = response.headers().get("location").and_then(|value| value.to_str().ok()).map(str::to_string);
        let body = response.body_mut().with_config().limit(WEB_BODY_CAP).read_to_string().map_err(web_error)?;
        Ok(WebAnswer { status, body, location })
    }

    fn processes(&self) -> Vec<ProcessInfo> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let Ok(mut system) = sysinfo::System::new() else {
            return Vec::new();
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always).with_cmd(UpdateKind::Always),
        );
        system
            .processes()
            .iter()
            .map(|(pid, process)| ProcessInfo {
                pid: pid.as_u32(),
                exe: process.exe().map(|exe| exe.to_string_lossy().into_owned()),
                command_line: process.cmd().iter().map(|part| part.to_string_lossy().into_owned()).collect(),
            })
            .collect()
    }

    fn now(&self) -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
    }

    fn create_folder(&self, path: &str) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn create_private_folder(&self, path: &str) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(path)
        }
        #[cfg(not(unix))]
        fs::create_dir(path)
    }

    fn publish_folder(&self, from: &str, to: &str) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            use rustix::fs::{CWD, RenameFlags, renameat_with};
            Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Storage::FileSystem::MoveFileW;
            if from.contains('\0') || to.contains('\0') {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
            let (from, to) = (wide(from), wide(to));
            // SAFETY: both zero-terminated buffers live through this synchronous call.
            if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    fn link_folder(&self, target: &str, link: &str) -> io::Result<()> {
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_dir(target, link)
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link)
        }
        #[cfg(not(any(windows, unix)))]
        {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    fn directory_entry_id(&self, path: &str, link: bool) -> io::Result<String> {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = fs::symlink_metadata(path)?;
            if (if link { !meta.is_symlink() } else { !meta.is_dir() })
                || meta.uid() != rustix::process::geteuid().as_raw()
            {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(format!("{}-{}", meta.dev(), meta.ino()))
        }
        #[cfg(windows)]
        {
            use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
            use windows_sys::Win32::Storage::FileSystem::{
                BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
                FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, GetFileInformationByHandle,
            };
            let file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)?;
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            // SAFETY: the open file owns the handle and info is writable for this call.
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
                return Err(io::Error::last_os_error());
            }
            if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0
                || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0) != link
            {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            Ok(format!("{}-{}-{}", info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    fn move_file(&self, from: &str, to: &str) -> io::Result<()> {
        let renamed = fs::rename(from, to);
        if renamed.is_ok() {
            return Ok(());
        }
        // A link is moved as a link or not at all: a copy would follow it and
        // put the file it points to in its place.
        if fs::symlink_metadata(from).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return renamed;
        }
        // Another drive: copy, then remove the original.
        fs::copy(from, to)?;
        fs::remove_file(from)
    }

    fn write(&self, path: &str, content: &[u8]) -> io::Result<()> {
        fs::write(path, content)
    }

    fn write_new(&self, path: &str, content: &[u8]) -> io::Result<()> {
        fs::File::create_new(path)?.write_all(content)
    }

    fn append(&self, path: &str, content: &[u8]) -> io::Result<()> {
        fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(content)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_empty_folder(&self, path: &str) -> io::Result<()> {
        fs::remove_dir(path)
    }

    fn download(
        &self,
        url: &str,
        path: &str,
        time_limit: Duration,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<u64, WebError> {
        // The connect limit moves on to the host's next address when one
        // does not answer, well before the limit for the whole download.
        let result = self
            .agent()
            .get(url)
            .config()
            .timeout_global(Some(time_limit))
            .timeout_connect(Some(Duration::from_secs(20)))
            .max_redirects(5)
            .build()
            .call();
        let mut response = result.map_err(web_error)?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(WebError::Other(format!("the server answered with status {status}")));
        }
        let total = response.body().content_length();
        let mut reader = response.body_mut().with_config().limit(DOWNLOAD_CAP).reader();
        let unwritten = |error: io::Error| WebError::Other(format!("{path} could not be written: {error}"));
        let mut file = fs::File::create(path).map_err(unwritten)?;
        let mut buffer = vec![0u8; 64 * 1024];
        let mut done = 0u64;
        progress(done, total);
        loop {
            let count = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::TimedOut => return Err(WebError::TimedOut),
                Err(error) => return Err(WebError::Other(format!("the download stopped: {error}"))),
            };
            file.write_all(&buffer[..count]).map_err(unwritten)?;
            done += count as u64;
            progress(done, total);
        }
        file.flush().map_err(unwritten)?;
        match total {
            Some(total) if total != done => {
                Err(WebError::Other(format!("the download ended after {done} of {total} bytes")))
            }
            _ => Ok(done),
        }
    }

    fn make_executable(&self, path: &str) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        #[cfg(not(unix))]
        let _ = path;
        Ok(())
    }

    fn can_write(&self, folder: &str) -> bool {
        let probe = std::path::Path::new(folder).join(format!(".muster-write-check-{}", std::process::id()));
        match fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(_) => {
                let _ = fs::remove_file(&probe);
                true
            }
            Err(_) => false,
        }
    }

    fn prepend_path(&self, folder: &str) {
        let kind = self.kind();
        let mut front = self.path_front.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !front.iter().any(|known| kind.same(known, folder)) {
            front.insert(0, folder.to_string());
        }
    }

    fn add_user_path(&self, folder: &str) -> io::Result<bool> {
        if self.kind() != SystemKind::Windows {
            return Ok(false);
        }
        // The folder reaches PowerShell as an environment variable, never as
        // part of the script. The user Path is read without expanding its
        // %NAMES% and written back with its own kind, then a change of a
        // variable of muster's own tells Windows to read the environment
        // again.
        let script = "$ErrorActionPreference = 'Stop'; $f = $env:MUSTER_ADD_TO_PATH; \
            $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true); \
            $p = [string]$k.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames); \
            $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString; \
            if ($p -ne '') { $kind = $k.GetValueKind('Path') }; \
            $parts = @($p -split ';' | Where-Object { $_.Trim() -ne '' }); \
            if (@($parts | Where-Object { $_.Trim().TrimEnd('\\') -ieq $f.TrimEnd('\\') }).Count -gt 0) { 'present'; exit 0 }; \
            $expected = (@($f) + $parts) -join ';'; \
            $k.SetValue('Path', $expected, $kind); \
            $actual = $k.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames); \
            if ($actual -cne $expected) { throw 'The user Path was not saved' }; \
            [Environment]::SetEnvironmentVariable('MUSTER_PATH_CHANGED', '1', 'User'); \
            [Environment]::SetEnvironmentVariable('MUSTER_PATH_CHANGED', $null, 'User'); \
            'added'";
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("MUSTER_ADD_TO_PATH", folder)
            .stdin(Stdio::null())
            .output()?;
        let said = String::from_utf8_lossy(&output.stdout);
        match said.lines().map(str::trim).rfind(|line| !line.is_empty()) {
            Some("added") if output.status.success() => Ok(true),
            Some("present") if output.status.success() => Ok(false),
            _ => {
                let error = String::from_utf8_lossy(&output.stderr);
                let error = error.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("no reason was given");
                Err(io::Error::other(format!("PowerShell could not change the user Path: {error}")))
            }
        }
    }
}

#[test]
fn probes_keep_the_prefix_and_actions_keep_the_tail() {
    for tail in [false, true] {
        for cap in [0, 21, 65536] {
            let data = [vec![b'a'; 100_000], b"final error".to_vec()].concat();
            let (bytes, done) = collect(io::Cursor::new(data.clone()), cap, tail, None);
            done.recv().unwrap();
            let expected = if tail { &data[data.len() - cap..] } else { &data[..cap] };
            assert_eq!(bytes.lock().unwrap().as_slice(), expected);
        }
    }
}

fn web_error(error: ureq::Error) -> WebError {
    match error {
        ureq::Error::Timeout(_) => WebError::TimedOut,
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => WebError::Offline(error.to_string()),
        ureq::Error::Io(inner) => match inner.kind() {
            io::ErrorKind::TimedOut => WebError::TimedOut,
            _ => WebError::Offline(inner.to_string()),
        },
        other => WebError::Other(other.to_string()),
    }
}
