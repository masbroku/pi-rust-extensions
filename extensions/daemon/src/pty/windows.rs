use std::io;
use std::sync::Arc;

use super::{Control, ExitInfo, Spawned, Spec};
use crate::sys::windows::ConPty;

impl Control for ConPty {
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        ConPty::resize(self, cols, rows)
    }

    fn terminate(&self) {
        self.close();
    }

    fn kill(&self) {
        ConPty::kill(self);
    }

    /// The output pipe of a pseudo console ends only when the console closes.
    fn hangup(&self) {
        self.close();
    }

    fn pid(&self) -> u32 {
        ConPty::pid(self)
    }
}

pub fn spawn(spec: &Spec) -> io::Result<Spawned> {
    let cmd = crate::sys::windows::system_cmd();
    let line = super::cmdline::command_line(&spec.program, &spec.args, &cmd)?;
    let (console, input, output) =
        ConPty::spawn(&line, &spec.cwd, &spec.env, spec.cols, spec.rows)?;
    let console = Arc::new(console);
    let waiter = console.clone();
    Ok(Spawned {
        reader: Box::new(output),
        writer: Box::new(input),
        control: console,
        wait: Box::new(move || ExitInfo {
            code: waiter.wait(),
            signal: None,
        }),
    })
}
