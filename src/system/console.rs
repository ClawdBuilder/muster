//! The in-memory terminal of one confirmed action. Only its cells are
//! painted by Muster. Escape sequences never reach the outer terminal.

use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::Duration;

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

use super::{RunOutput, RunRequest};

fn terminal_command(request: &RunRequest) -> io::Result<CommandBuilder> {
    #[cfg(windows)]
    if std::path::Path::new(request.program)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    {
        return batch_command(request);
    }
    let mut command = CommandBuilder::new(request.program);
    command.args(request.args);
    Ok(command)
}

// ConPTY starts executables directly. Windows batch launchers need the
// system command interpreter in the same PTY. Disable AutoRun and delayed
// expansion. Expand quoted paths only once, so spaces, & and % in a folder
// name cannot turn into syntax or a second environment lookup.
#[cfg(windows)]
fn batch_command(request: &RunRequest) -> io::Result<CommandBuilder> {
    use std::path::{Path, PathBuf};
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("Cannot locate the Windows system directory."))?;
    if !Path::new(request.program).is_absolute() {
        return Err(io::Error::other("A batch launcher needs an absolute path."));
    }
    let mut command = CommandBuilder::new(root.join("System32").join("cmd.exe"));
    command.args(["/D", "/V:OFF", "/S", "/C"]);
    let values = std::iter::once(request.program).chain(request.args.iter().map(String::as_str));
    for (index, value) in values.enumerate() {
        if value.contains('"') || value.chars().any(char::is_control) {
            return Err(io::Error::other("Cannot safely pass quotes or control characters to a batch launcher."));
        }
        // Preserve ordinary arguments as-is for scripts that compare %1.
        if index > 0 && !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@=+".contains(c))
        {
            command.arg(value);
        } else {
            let key = format!("MUSTER_BATCH_{index}");
            command.env(&key, format!("\"{value}\""));
            command.arg(format!("%{key}%"));
        }
    }
    Ok(command)
}

#[derive(Clone)]
pub struct Console {
    interactive: bool,
    state: Arc<Mutex<State>>,
}

struct State {
    parser: vt100::Parser<TerminalInput>,
    started: bool,
    fallback: bool,
    refreshing: bool,
    progress: Option<String>,
}

#[derive(Default)]
struct TerminalInput {
    sender: Option<mpsc::SyncSender<Vec<u8>>>,
}

impl vt100::Callbacks for TerminalInput {
    // ConPTY requests the initial cursor position before it prints. Let
    // the parser recognize this query even when it spans several reads.
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        _: Option<u8>,
        params: &[&[u16]],
        code: char,
    ) {
        if first.is_none()
            && code == 'n'
            && params == [&[6u16][..]]
            && let Some(sender) = &self.sender
        {
            let (row, col) = screen.cursor_position();
            let _ = sender.try_send(format!("\x1b[{};{}R", row + 1, col + 1).into_bytes());
        }
    }
}

impl std::fmt::Debug for Console {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A command may have displayed private information.
        f.debug_struct("Console").field("interactive", &self.interactive).finish_non_exhaustive()
    }
}

impl Console {
    pub fn new(interactive: bool, rows: u16, cols: u16) -> Self {
        Self {
            interactive,
            state: Arc::new(Mutex::new(State {
                parser: vt100::Parser::new_with_callbacks(
                    NonZeroU16::new(rows).unwrap_or(NonZeroU16::MIN),
                    NonZeroU16::new(cols).unwrap_or(NonZeroU16::MIN),
                    400,
                    TerminalInput::default(),
                ),
                started: false,
                fallback: false,
                refreshing: false,
                progress: None,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn interactive(&self) -> bool {
        self.interactive
    }

    pub fn needs_terminal(&self) -> bool {
        self.lock().fallback
    }

    pub fn refreshing(&self) {
        let mut state = self.lock();
        state.refreshing = true;
        state.progress = None;
    }

    pub fn is_refreshing(&self) -> bool {
        self.lock().refreshing
    }

    pub fn progress(&self) -> Option<String> {
        self.lock().progress.clone()
    }

    pub(crate) fn set_progress(&self, progress: Option<String>) {
        self.lock().progress = progress;
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        let mut state = self.lock();
        if let (Some(rows), Some(cols)) = (NonZeroU16::new(rows), NonZeroU16::new(cols))
            && state.parser.screen().size() != (rows, cols)
        {
            state.parser.screen_mut().set_scrollback(0);
            state.parser.set_size(rows, cols);
        }
    }

    pub fn with_screen<T>(&self, draw: impl FnOnce(&vt100::Screen) -> T) -> T {
        draw(self.lock().parser.screen())
    }

    pub fn scroll(&self, up: bool) {
        let mut state = self.lock();
        let screen = state.parser.screen();
        let step = usize::from(screen.size().0.get().saturating_sub(1).max(1));
        let offset = screen.scrollback();
        state.parser.screen_mut().set_scrollback(if up { offset + step } else { offset.saturating_sub(step) });
    }

    pub fn send(&self, bytes: Vec<u8>) {
        let mut state = self.lock();
        if state.parser.screen().scrollback() > 0 {
            // Do not answer a prompt while looking at old output.
            state.parser.screen_mut().set_scrollback(0);
        } else if let Some(input) = &state.parser.callbacks().sender {
            let _ = input.try_send(bytes);
        }
    }

    /// Piped commands use LF without a terminal driver's CR translation.
    pub(crate) fn pipe(&self, bytes: &[u8]) {
        let mut state = self.lock();
        for part in bytes.split_inclusive(|&byte| byte == b'\n') {
            if part.ends_with(b"\n") {
                state.parser.process(&part[..part.len() - 1]);
                state.parser.process(b"\r\n");
            } else {
                state.parser.process(part);
            }
        }
    }

    fn size(&self) -> PtySize {
        let (rows, cols) = self.with_screen(|s| s.size());
        PtySize { rows: rows.get(), cols: cols.get(), ..PtySize::default() }
    }

    fn read_pty(&self, mut reader: impl Read) {
        let mut buf = [0; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => self.lock().parser.process(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    /// Only failure to set up the first terminal permits a handoff to
    /// the original terminal.
    pub(super) fn run_pty(&self, request: &RunRequest, path: Option<String>) -> io::Result<RunOutput> {
        let mut command = terminal_command(request)?;
        command.cwd(std::env::current_dir()?);
        if let Some(path) = path {
            command.env("PATH", path);
        }
        command.env("TERM", "xterm-256color");
        let mut size = self.size();
        let setup = || {
            let pair = native_pty_system().openpty(size).map_err(io::Error::other)?;
            let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
            let writer = pair.master.take_writer().map_err(io::Error::other)?;
            Ok((pair, reader, writer))
        };
        let (pair, reader, mut writer) = setup().inspect_err(|_: &io::Error| {
            let mut state = self.lock();
            state.fallback = !state.started;
        })?;

        let (send, input) = mpsc::sync_channel::<Vec<u8>>(512);
        thread::spawn(move || {
            while let Ok(bytes) = input.recv() {
                if writer.write_all(&bytes).and_then(|()| writer.flush()).is_err() {
                    break;
                }
            }
        });
        let (drained, done) = mpsc::channel();
        let view = self.clone();
        self.lock().parser.callbacks_mut().sender = Some(send);
        thread::spawn(move || {
            view.read_pty(reader);
            let _ = drained.send(());
        });

        let mut child = pair.slave.spawn_command(command).map_err(|error| {
            self.lock().parser.callbacks_mut().sender = None;
            io::Error::other(error)
        })?;
        drop(pair.slave);
        self.lock().started = true;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Err(error) => break Err(error),
                Ok(None) => {}
            }
            let desired = self.size();
            if (desired.rows, desired.cols) != (size.rows, size.cols) && pair.master.resize(desired).is_ok() {
                size = desired;
            }
            thread::sleep(Duration::from_millis(40));
        };
        self.lock().parser.callbacks_mut().sender = None;
        // Closing the master flushes ConPTY. A descendant may retain its
        // output handle, so bound the final wait for the reader.
        drop(pair.master);
        let _ = done.recv_timeout(Duration::from_millis(500));
        let status = status?;
        let code = status.signal().is_none().then(|| status.exit_code() as i32);
        let mut state = self.lock();
        state.parser.screen_mut().set_scrollback(0);
        let stdout = state.parser.screen().contents().into_bytes();
        Ok(RunOutput { code, stdout, stderr: Vec::new(), timed_out: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_spans_many_pages_and_resize_keeps_the_prompt() {
        let console = Console::new(true, 10, 60);
        for n in 0..50 {
            console.pipe(format!("line {n}\n").as_bytes());
        }
        console.pipe(b"Continue? ");
        for _ in 0..6 {
            console.scroll(true);
        }
        assert!(console.with_screen(|s| s.contents().starts_with("line 0\n")));
        console.resize(6, 52);
        assert!(console.with_screen(|s| s.scrollback() == 0 && s.contents().contains("Continue?")));
        console.resize(16, 80);
        assert!(console.with_screen(|s| s.contents().contains("Continue?")));
    }

    #[test]
    fn answer_a_split_cursor_query_at_its_position() {
        let console = Console::new(true, 8, 60);
        let (sender, replies) = mpsc::sync_channel(1);
        console.lock().parser.callbacks_mut().sender = Some(sender);
        console.pipe(b"prompt\nab\x1b[");
        console.pipe(b"6ncd");
        assert_eq!(replies.try_recv().unwrap(), b"\x1b[2;3R");
    }
}
