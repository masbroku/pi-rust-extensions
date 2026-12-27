//! The threads that move one pi's bytes and report its exit.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use super::Daemon;
use super::session::Session;
use crate::pty;

/// How long the output that pi wrote before it exited may take to reach the clients. Programs
/// that pi left behind may keep the terminal open; they do not hold up the exit.
const DRAIN_AFTER_EXIT: Duration = Duration::from_secs(1);

impl Daemon {
    /// Moves the bytes of `spawned` until pi exits. `pending` reaches pi before later input, as
    /// the input that a handover carried. Call with the session locked, so output waits for the
    /// session's `Live`.
    #[cfg(unix)]
    pub(super) fn run_io(
        self: &Arc<Self>,
        session: &Arc<Session>,
        spawned: pty::Spawned,
        generation: u64,
        pending: Vec<u8>,
    ) -> io::Result<pty::Input> {
        let reading = session.clone();
        let control = spawned.control.clone();
        let daemon = self.clone();
        let waiting = session.clone();
        let runtime = tokio::runtime::Handle::current();
        pty::pump::start(
            &session.id,
            spawned.io,
            pending,
            move |bytes| reading.on_output(generation, bytes),
            move |exit, pump| {
                control.hangup();
                pump.wait_reader_done(DRAIN_AFTER_EXIT);
                // On this thread, so a handover waits for the exit to be recorded.
                let _runtime = runtime.enter();
                daemon.on_exit(&waiting, exit);
            },
        )
    }

    #[cfg(windows)]
    pub(super) fn run_io(
        self: &Arc<Self>,
        session: &Arc<Session>,
        spawned: pty::Spawned,
        generation: u64,
        pending: Vec<u8>,
    ) -> io::Result<pty::Input> {
        use std::io::Write;
        let (input_tx, input_rx) = std::sync::mpsc::channel::<Vec<u8>>();
        if !pending.is_empty() {
            let _ = input_tx.send(pending);
        }
        let mut writer = spawned.writer;
        std::thread::Builder::new()
            .name(format!("pi-daemon-in-{}", session.id))
            .spawn(move || {
                while let Ok(bytes) = input_rx.recv() {
                    if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                        return;
                    }
                }
            })?;
        let mut reader = spawned.reader;
        let reading = session.clone();
        let (drained_tx, drained_rx) = std::sync::mpsc::channel::<()>();
        std::thread::Builder::new()
            .name(format!("pi-daemon-out-{}", session.id))
            .spawn(move || {
                let mut buf = vec![0u8; 32 * 1024];
                loop {
                    match pty::read_chunk(reader.as_mut(), &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => reading.on_output(generation, &buf[..n]),
                    }
                }
                let _ = drained_tx.send(());
            })?;
        let wait = spawned.wait;
        let control = spawned.control.clone();
        let daemon = self.clone();
        let waiting = session.clone();
        let runtime = tokio::runtime::Handle::current();
        std::thread::Builder::new()
            .name(format!("pi-daemon-wait-{}", session.id))
            .spawn(move || {
                let exit = wait();
                control.hangup();
                let _ = drained_rx.recv_timeout(DRAIN_AFTER_EXIT);
                runtime.spawn(async move { daemon.on_exit(&waiting, exit) });
            })?;
        Ok(pty::Input(input_tx))
    }
}
