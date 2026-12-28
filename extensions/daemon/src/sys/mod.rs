//! Operating system calls. Unix code goes through rustix and is safe; `windows.rs` holds every
//! FFI call of the crate.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
pub use windows::{fill_random, memory_bytes, parent_pid, process, process_alive};

/// A running process.
pub struct Process {
    /// The id of the process that started it.
    pub parent: u32,
    /// Its executable. macOS knows only the name of a program that was started without a path.
    pub exe: std::path::PathBuf,
}
