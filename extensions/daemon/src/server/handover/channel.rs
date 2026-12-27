//! The handover channel. The state goes in a file that no path names once it is open, and the
//! file and every other descriptor go over a socket that the next program image finds on fd 0.

use std::io::{self, IoSlice, IoSliceMut, Read, Seek, SeekFrom, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags,
};

const MAGIC: &[u8; 8] = b"pi-hand1";
/// One record per message: the magic, the descriptors in it, and the total.
const RECORD: usize = 16;
const PER_MESSAGE: usize = 64;

fn invalid(text: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("handover channel: {text}"),
    )
}

/// Writes `state` and `fds` into a new channel; the reading end is returned. Nothing waits for a
/// reader: a full socket fails the send instead.
pub fn send(state: &[u8], fds: &[OwnedFd], dir: &Path) -> io::Result<UnixStream> {
    let (tx, rx) = UnixStream::pair()?;
    let _ = rustix::net::sockopt::set_socket_send_buffer_size(&tx, 1 << 20);
    let _ = rustix::net::sockopt::set_socket_recv_buffer_size(&rx, 1 << 20);
    tx.set_nonblocking(true)?;
    let file = state_file(state, dir)?;
    let mut all: Vec<BorrowedFd<'_>> = vec![file.as_fd()];
    all.extend(fds.iter().map(AsFd::as_fd));
    // Darwin's unp_gc only scans sockets that are themselves in flight. Keep the
    // receiver on that list until the last record, or exec can flush the sockets
    // whose only remaining references are queued here.
    #[cfg(target_os = "macos")]
    all.push(rx.as_fd());
    let total = all.len() as u32;
    for chunk in all.chunks(PER_MESSAGE) {
        let mut record = Vec::with_capacity(RECORD);
        record.extend_from_slice(MAGIC);
        record.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
        record.extend_from_slice(&total.to_be_bytes());
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(PER_MESSAGE))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !control.push(SendAncillaryMessage::ScmRights(chunk)) {
            return Err(invalid("too many descriptors in one message"));
        }
        let sent = rustix::net::sendmsg(
            &tx,
            &[IoSlice::new(&record)],
            &mut control,
            SendFlags::empty(),
        )?;
        if sent != record.len() {
            return Err(invalid("a partial message"));
        }
    }
    Ok(rx)
}

fn state_file(state: &[u8], dir: &Path) -> io::Result<std::fs::File> {
    let path = dir.join(format!(".handover-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    file.write_all(state)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(file)
}

/// Reads the state and the descriptors, in the order they were sent.
pub fn receive(stream: &UnixStream) -> io::Result<(Vec<u8>, Vec<OwnedFd>)> {
    let mut records = Vec::new();
    let mut fds = Vec::new();
    loop {
        let mut data = [0u8; RECORD * 4];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(PER_MESSAGE))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let flags = RecvFlags::CMSG_CLOEXEC;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let flags = RecvFlags::empty();
        let got = rustix::net::recvmsg(
            stream,
            &mut [IoSliceMut::new(&mut data)],
            &mut control,
            flags,
        )?;
        if got.flags.contains(ReturnFlags::CTRUNC) {
            return Err(invalid("descriptors were cut off"));
        }
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(received) = message {
                for fd in received {
                    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
                    fds.push(fd);
                }
            }
        }
        if got.bytes == 0 {
            break;
        }
        records.extend_from_slice(&data[..got.bytes]);
    }
    if records.is_empty() || records.len() % RECORD != 0 {
        return Err(invalid("no complete records"));
    }
    let mut counted = 0usize;
    let mut total = None;
    for record in records.chunks(RECORD) {
        if &record[..8] != MAGIC {
            return Err(invalid("not a handover"));
        }
        counted += u32::from_be_bytes([record[8], record[9], record[10], record[11]]) as usize;
        total = Some(u32::from_be_bytes([record[12], record[13], record[14], record[15]]) as usize);
    }
    if total != Some(counted) || counted != fds.len() || fds.is_empty() {
        return Err(invalid("descriptors are missing"));
    }
    #[cfg(target_os = "macos")]
    if fds.len() < 2 {
        return Err(invalid("missing channel descriptor"));
    }
    #[cfg(target_os = "macos")]
    fds.pop();
    let mut file = std::fs::File::from(fds.remove(0));
    let mut state = Vec::new();
    file.read_to_end(&mut state)?;
    Ok((state, fds))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    #[test]
    fn the_state_and_every_descriptor_arrive_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut pipes = Vec::new();
        let mut fds = Vec::new();
        for _ in 0..150 {
            let (a, b) = UnixStream::pair().unwrap();
            fds.push(OwnedFd::from(a));
            pipes.push(b);
        }
        let state: Vec<u8> = (0..3_000_000u32).map(|i| i as u8).collect();
        let rx = send(&state, &fds, dir.path()).unwrap();
        drop(fds);
        let (got, received) = receive(&rx).unwrap();
        assert_eq!(got, state);
        assert_eq!(received.len(), 150);
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "no file stays"
        );
        for (i, (fd, mut other)) in received.into_iter().zip(pipes).enumerate() {
            let mut stream = UnixStream::from(fd);
            stream.write_all(&[i as u8]).unwrap();
            let mut byte = [0u8];
            other.read_exact(&mut byte).unwrap();
            assert_eq!(byte[0], i as u8);
        }
    }
}
