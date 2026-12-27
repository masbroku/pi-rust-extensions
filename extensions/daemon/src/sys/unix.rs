use std::io::{self, Read};
use std::path::PathBuf;

pub fn fill_random(out: &mut [u8]) -> io::Result<()> {
    std::fs::File::open("/dev/urandom")?.read_exact(out)
}

pub fn parent_pid() -> u32 {
    std::os::unix::process::parent_id()
}

/// The parent and the executable of a process. `None` when it is gone or hides them.
pub fn process(pid: u32) -> Option<super::Process> {
    if std::path::Path::new("/proc/self/exe").exists() {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let parent = status.lines().find_map(|l| l.strip_prefix("PPid:"))?;
        let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        // An update that replaced the file leaves ` (deleted)` after the path.
        let replaced = exe.to_str().and_then(|p| p.strip_suffix(" (deleted)"));
        return Some(super::Process {
            parent: parent.trim().parse().ok()?,
            exe: replaced.map(PathBuf::from).unwrap_or(exe),
        });
    }
    let output = std::process::Command::new("ps")
        .args(["-o", "ppid=,comm=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let line = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let (parent, exe) = line.split_once(' ')?;
    Some(super::Process {
        parent: parent.parse().ok()?,
        exe: exe.trim_start().into(),
    })
}

/// Whether a process with this id exists (it may belong to another user).
pub fn process_alive(pid: u32) -> bool {
    let Some(pid) = rustix::process::Pid::from_raw(pid as i32) else {
        return false;
    };
    match rustix::process::test_kill_process(pid) {
        Ok(()) => true,
        Err(err) => err == rustix::io::Errno::PERM,
    }
}

/// The resident memory of this process.
pub fn memory_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
        let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb * 1024)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let out = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .ok()?;
        let kb: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        Some(kb * 1024)
    }
}
