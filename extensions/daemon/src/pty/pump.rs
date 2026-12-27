//! The I/O threads of one pi process on Unix: a reader, a writer, and a waiter.
//!
//! The file descriptors are nonblocking, and the reader and writer wait in `poll` beside one wake
//! socket that all pumps share. A handover freezes every pump at a point where no thread holds
//! bytes that it took from pi or from a client, so the descriptors and the queued input move to
//! the next image of the daemon byte for byte. Without a handover the wake socket stays silent.

use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use rustix::process::{Pid, WaitId, WaitIdOptions, WaitOptions};

use super::ExitInfo;

const READ_CHUNK: usize = 32 * 1024;
const READER: u8 = 1;
const WRITER: u8 = 2;

/// Readable while a freeze is requested, so every pump thread in `poll` notices it.
struct Wake {
    rx: UnixStream,
    tx: UnixStream,
}

fn wake() -> io::Result<&'static Wake> {
    static WAKE: OnceLock<Result<Wake, String>> = OnceLock::new();
    let made = WAKE.get_or_init(|| {
        let (rx, tx) = UnixStream::pair().map_err(|err| err.to_string())?;
        for end in [&rx, &tx] {
            end.set_nonblocking(true).map_err(|err| err.to_string())?;
        }
        Ok(Wake { rx, tx })
    });
    made.as_ref().map_err(|err| io::Error::other(err.clone()))
}

/// The descriptors of one pi: its output, its input, and its process id. In a terminal session
/// both descriptors are the terminal's master side.
pub struct Io {
    pub output: Arc<OwnedFd>,
    pub input: Arc<OwnedFd>,
    pub pid: u32,
    /// Set once pi is reaped, so no signal reaches a process that reused its id.
    pub reaped: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    input: VecDeque<Vec<u8>>,
    /// Bytes of the first input chunk that pi already has.
    offset: usize,
    freeze: bool,
    closed: bool,
    parked: u8,
    done: u8,
    /// The waiter handles pi's exit; a freeze waits for it.
    exiting: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Waits here while a freeze is requested. The reader goes on while pi's exit is handled, so
    /// the rest of pi's output reaches the clients before the exit notice.
    fn pause_point(&self, bit: u8) {
        let mut state = self.lock();
        while state.freeze && !(bit == READER && state.exiting) {
            state.parked |= bit;
            self.changed.notify_all();
            state = self.changed.wait(state).unwrap_or_else(|p| p.into_inner());
        }
        state.parked &= !bit;
    }

    fn finish(&self, bit: u8) {
        let mut state = self.lock();
        state.done |= bit;
        if bit == WRITER {
            state.closed = true;
            state.input.clear();
            state.offset = 0;
        }
        self.changed.notify_all();
    }

    /// The next input chunk and how much of it pi already has; `None` once input is closed.
    fn next_input(&self) -> Option<(Vec<u8>, usize)> {
        let mut state = self.lock();
        loop {
            if state.freeze {
                state.parked |= WRITER;
                self.changed.notify_all();
                state = self.changed.wait(state).unwrap_or_else(|p| p.into_inner());
                continue;
            }
            state.parked &= !WRITER;
            if let Some(chunk) = state.input.pop_front() {
                let offset = std::mem::take(&mut state.offset);
                return Some((chunk, offset));
            }
            if state.closed {
                return None;
            }
            state = self.changed.wait(state).unwrap_or_else(|p| p.into_inner());
        }
    }
}

/// A handle on the threads of one pi. Clones share them.
#[derive(Clone)]
pub struct Pump {
    shared: Arc<Shared>,
    /// Weak, so the descriptors close when the threads are done with them, as without a pump.
    output: Weak<OwnedFd>,
    input: Weak<OwnedFd>,
    one_fd: bool,
}

/// The input side of a pump, held by the live session. Dropping it closes pi's input queue.
pub struct Input(Pump);

impl Input {
    /// Queues bytes for pi. False once its input is closed.
    pub fn send(&self, bytes: Vec<u8>) -> bool {
        let mut state = self.0.shared.lock();
        if state.closed {
            return false;
        }
        if !bytes.is_empty() {
            state.input.push_back(bytes);
            self.0.shared.changed.notify_all();
        }
        true
    }

    pub fn pump(&self) -> &Pump {
        &self.0
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        let mut state = self.0.shared.lock();
        state.closed = true;
        self.0.shared.changed.notify_all();
    }
}

enum Ready {
    Fd,
    Wake,
    Failed,
}

/// Waits until `fd` is ready for `events` or the wake socket is readable.
fn wait_ready(fd: &OwnedFd, events: PollFlags, wake: &Wake) -> Ready {
    loop {
        let mut fds = [
            PollFd::new(fd, events),
            PollFd::new(&wake.rx, PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Ok(_) if !fds[0].revents().is_empty() => return Ready::Fd,
            Ok(_) if !fds[1].revents().is_empty() => return Ready::Wake,
            Ok(_) | Err(Errno::INTR) => continue,
            Err(_) => return Ready::Failed,
        }
    }
}

fn set_nonblocking(fd: &OwnedFd) -> io::Result<()> {
    let flags = rustix::fs::fcntl_getfl(fd)?;
    rustix::fs::fcntl_setfl(fd, flags | rustix::fs::OFlags::NONBLOCK)?;
    Ok(())
}

/// The exit of `pid`, left unreaped so that the exit survives a handover.
fn wait_exit(pid: u32) -> ExitInfo {
    let none = ExitInfo {
        code: None,
        signal: None,
    };
    let Some(pid) = Pid::from_raw(pid as i32) else {
        return none;
    };
    loop {
        match rustix::process::waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
        ) {
            Ok(Some(status)) if status.exited() => {
                return ExitInfo {
                    code: status.exit_status(),
                    signal: None,
                };
            }
            Ok(Some(status)) if status.killed() || status.dumped() => {
                return ExitInfo {
                    code: None,
                    signal: status.terminating_signal(),
                };
            }
            Ok(_) | Err(Errno::INTR) => continue,
            Err(_) => return none,
        }
    }
}

fn reap(pid: u32, reaped: &AtomicBool) {
    reaped.store(true, Ordering::Release);
    if let Some(pid) = Pid::from_raw(pid as i32) {
        let _ = rustix::process::waitpid(Some(pid), WaitOptions::empty());
    }
}

/// Starts the reader, writer, and waiter of `io`. `pending` goes to pi before later input.
/// `on_output` runs on the reader thread and may block, which slows pi down as a pipe would.
/// `on_exit` runs on the waiter thread once pi exited and was reaped.
pub fn start(
    name: &str,
    io: Io,
    pending: Vec<u8>,
    on_output: impl Fn(&[u8]) + Send + 'static,
    on_exit: impl FnOnce(ExitInfo, &Pump) + Send + 'static,
) -> io::Result<Input> {
    let wake = wake()?;
    set_nonblocking(&io.output)?;
    set_nonblocking(&io.input)?;
    let mut state = State::default();
    if !pending.is_empty() {
        state.input.push_back(pending);
    }
    let pump = Pump {
        shared: Arc::new(Shared {
            state: Mutex::new(state),
            changed: Condvar::new(),
        }),
        output: Arc::downgrade(&io.output),
        input: Arc::downgrade(&io.input),
        one_fd: Arc::ptr_eq(&io.output, &io.input),
    };
    let Io {
        output,
        input,
        pid,
        reaped,
    } = io;

    let reading = pump.clone();
    std::thread::Builder::new()
        .name(format!("pi-daemon-out-{name}"))
        .spawn(move || {
            read_loop(&reading.shared, &output, wake, on_output);
            reading.shared.finish(READER);
        })?;
    let writing = pump.clone();
    let writer = std::thread::Builder::new()
        .name(format!("pi-daemon-in-{name}"))
        .spawn(move || {
            write_loop(&writing.shared, &input, wake);
            writing.shared.finish(WRITER);
        });
    let waiting = pump.clone();
    let waiter = writer.and_then(|_| {
        std::thread::Builder::new()
            .name(format!("pi-daemon-wait-{name}"))
            .spawn(move || {
                let exit = wait_exit(pid);
                {
                    let shared = &waiting.shared;
                    let mut state = shared.lock();
                    while state.freeze {
                        state = shared
                            .changed
                            .wait(state)
                            .unwrap_or_else(|p| p.into_inner());
                    }
                    state.exiting = true;
                }
                reap(pid, &reaped);
                on_exit(exit, &waiting);
                let mut state = waiting.shared.lock();
                state.exiting = false;
                waiting.shared.changed.notify_all();
            })
    });
    // On an error the reader ends with pi, and the writer once the input below drops.
    let input = Input(pump);
    waiter?;
    Ok(input)
}

fn read_loop(shared: &Shared, output: &OwnedFd, wake: &Wake, on_output: impl Fn(&[u8])) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        shared.pause_point(READER);
        match wait_ready(output, PollFlags::IN, wake) {
            Ready::Fd => {}
            Ready::Wake => continue,
            Ready::Failed => return,
        }
        match rustix::io::read(output, &mut buf) {
            Ok(0) => return,
            Ok(n) => on_output(&buf[..n]),
            Err(Errno::AGAIN | Errno::INTR) => {}
            // Also EIO, with which Linux ends a terminal whose program closed it.
            Err(_) => return,
        }
    }
}

fn write_loop(shared: &Shared, input: &OwnedFd, wake: &Wake) {
    'chunks: while let Some((chunk, mut offset)) = shared.next_input() {
        while offset < chunk.len() {
            match rustix::io::write(input, &chunk[offset..]) {
                Ok(n) => offset += n,
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => match wait_ready(input, PollFlags::OUT, wake) {
                    Ready::Fd => {}
                    Ready::Wake => {
                        let mut state = shared.lock();
                        if state.freeze {
                            state.input.push_front(chunk);
                            state.offset = offset;
                            continue 'chunks;
                        }
                    }
                    Ready::Failed => return,
                },
                // pi closed its input.
                Err(_) => return,
            }
        }
    }
}

impl Pump {
    /// pi's output and input while the threads use them; one terminal in a terminal session.
    pub fn fds(&self) -> (Option<Arc<OwnedFd>>, Option<Arc<OwnedFd>>) {
        (self.output.upgrade(), self.input.upgrade())
    }

    /// Whether output and input are one descriptor, as a terminal's.
    pub fn one_fd(&self) -> bool {
        self.one_fd
    }

    /// Asks the threads to stop at their next safe point. [`raise_wake`] wakes those in `poll`.
    pub fn request_freeze(&self) {
        self.shared.lock().freeze = true;
        self.shared.changed.notify_all();
    }

    /// Waits until the reader and the writer are parked or ended and no exit is being handled.
    /// The reader parks only after its current chunk reached the clients.
    pub fn wait_frozen(&self, deadline: Instant) -> bool {
        let settled = |state: &State| {
            let still = |bit| state.parked & bit == 0 && state.done & bit == 0;
            !still(READER) && !still(WRITER) && !state.exiting
        };
        let mut state = self.shared.lock();
        while !settled(&state) {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        true
    }

    /// The input that pi has not read yet, in order. Valid while frozen.
    pub fn pending_input(&self) -> Vec<u8> {
        let state = self.shared.lock();
        let mut out = Vec::new();
        for (i, chunk) in state.input.iter().enumerate() {
            let from = if i == 0 {
                state.offset.min(chunk.len())
            } else {
                0
            };
            out.extend_from_slice(&chunk[from..]);
        }
        out
    }

    /// Lets the threads go on after a freeze. Call [`clear_wake`] first.
    pub fn thaw(&self) {
        let mut state = self.shared.lock();
        state.freeze = false;
        self.shared.changed.notify_all();
    }

    /// Waits up to `timeout` for the reader to reach the end of pi's output.
    pub fn wait_reader_done(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.lock();
        while state.done & READER == 0 {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
}

/// Wakes the pump threads that wait in `poll`, after [`Pump::request_freeze`] on each pump.
pub fn raise_wake() -> io::Result<()> {
    let wake = wake()?;
    match rustix::io::write(&wake.tx, &[1]) {
        Ok(_) | Err(Errno::AGAIN) => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// Silences the wake socket before [`Pump::thaw`].
pub fn clear_wake() {
    let Ok(wake) = wake() else { return };
    let mut buf = [0u8; 64];
    while matches!(rustix::io::read(&wake.rx, &mut buf), Ok(n) if n > 0) {}
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;
