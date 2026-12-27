use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;

/// The wake socket is shared by every pump of the process, so these tests run one at a time.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

/// `sh -c script` on pipes, as an RPC session's pi runs.
fn spawn_sh(script: &str) -> Io {
    let mut child = Command::new("sh")
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let stdin: OwnedFd = child.stdin.take().unwrap().into();
    let stdout: OwnedFd = child.stdout.take().unwrap().into();
    drop(child);
    Io {
        output: Arc::new(stdout),
        input: Arc::new(stdin),
        pid,
        reaped: Arc::new(AtomicBool::new(false)),
    }
}

fn collect(rx: &mpsc::Receiver<Vec<u8>>, want: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while out.len() < want {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(chunk) => out.extend(chunk),
            Err(_) => break,
        }
    }
    out
}

#[test]
fn input_reaches_pi_in_order_and_its_exit_is_reported() {
    let _serial = serial();
    let (out_tx, out_rx) = mpsc::channel();
    let (exit_tx, exit_rx) = mpsc::channel();
    let io = spawn_sh("cat; exit 7");
    let reaped = io.reaped.clone();
    let input = start(
        "order",
        io,
        b"first ".to_vec(),
        move |bytes| out_tx.send(bytes.to_vec()).unwrap(),
        move |exit, _| exit_tx.send(exit).unwrap(),
    )
    .unwrap();
    let big: Vec<u8> = (0..300_000u32).map(|i| b'a' + (i % 26) as u8).collect();
    assert!(input.send(big.clone()));
    assert!(input.send(b" last".to_vec()));
    let mut want = b"first ".to_vec();
    want.extend(&big);
    want.extend(b" last");
    assert_eq!(collect(&out_rx, want.len()), want);
    drop(input);
    let exit = exit_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(exit.code, Some(7));
    assert!(reaped.load(Ordering::Acquire));
}

#[test]
fn a_frozen_pump_keeps_the_input_pi_did_not_read_and_goes_on_after_a_thaw() {
    let _serial = serial();
    let (out_tx, out_rx) = mpsc::channel();
    // pi reads nothing until `go` exists, so the pipe fills and input waits in the pump.
    let dir = tempfile::tempdir().unwrap();
    let go = dir.path().join("go");
    let script = format!(
        "while [ ! -e '{}' ]; do sleep 0.02; done; cat",
        go.display()
    );
    let input = start(
        "freeze",
        spawn_sh(&script),
        Vec::new(),
        move |bytes| {
            let _ = out_tx.send(bytes.to_vec());
        },
        |_, _| {},
    )
    .unwrap();
    let big = vec![b'x'; 1 << 20];
    assert!(input.send(big.clone()));
    std::thread::sleep(Duration::from_millis(100));

    let pump = input.pump().clone();
    pump.request_freeze();
    raise_wake().unwrap();
    assert!(pump.wait_frozen(Instant::now() + Duration::from_secs(5)));
    let pending = pump.pending_input();
    assert!(
        !pending.is_empty() && pending.len() < big.len(),
        "{}",
        pending.len()
    );
    assert!(pending.iter().all(|b| *b == b'x'));
    // Input sent while frozen queues behind the pending bytes.
    assert!(input.send(b"!".to_vec()));
    assert_eq!(pump.pending_input().len(), pending.len() + 1);

    clear_wake();
    pump.thaw();
    std::fs::write(&go, b"").unwrap();
    let mut want = big;
    want.push(b'!');
    assert_eq!(collect(&out_rx, want.len()), want);
}

#[test]
fn an_exit_during_a_freeze_waits_for_the_thaw() {
    let _serial = serial();
    let (exit_tx, exit_rx) = mpsc::channel();
    let input = start(
        "exit",
        spawn_sh("read line; exit 3"),
        Vec::new(),
        |_| {},
        move |exit, _| exit_tx.send(exit).unwrap(),
    )
    .unwrap();
    let pump = input.pump().clone();
    pump.request_freeze();
    raise_wake().unwrap();
    assert!(pump.wait_frozen(Instant::now() + Duration::from_secs(5)));
    // The line stays queued, so pi does not exit while frozen.
    assert!(input.send(b"done\n".to_vec()));
    assert!(exit_rx.recv_timeout(Duration::from_millis(300)).is_err());
    clear_wake();
    pump.thaw();
    let exit = exit_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(exit.code, Some(3));
}
