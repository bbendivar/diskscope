//! Progress line on stderr and Ctrl+C handling.

use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use crossterm::cursor::MoveToColumn;
use crossterm::queue;
use crossterm::style::Print;
use crossterm::terminal::{Clear, ClearType};

use crate::errors::{Error, Result};
use crate::scanner::{Job, JobEvent};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// The first Ctrl+C asks for a clean stop with partial results, a second one
/// ends the process.
#[cfg(windows)]
pub fn handle_ctrl_c() {
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler,
    };
    unsafe extern "system" fn handler(event: u32) -> i32 {
        let ours = event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT;
        i32::from(ours && !INTERRUPTED.swap(true, Ordering::Relaxed))
    }
    // SAFETY: the handler is a static function that only touches an atomic.
    unsafe {
        SetConsoleCtrlHandler(Some(handler), 1);
    }
}

#[cfg(not(windows))]
pub fn handle_ctrl_c() {}

fn show(line: &str) {
    let mut err = io::stderr().lock();
    let _ = queue!(
        err,
        MoveToColumn(0),
        Clear(ClearType::CurrentLine),
        Print(line)
    );
    let _ = err.flush();
}

/// Waits for a job, showing `describe(progress)` when stderr is a terminal.
pub fn wait<P, R>(job: Job<P, R>, quiet: bool, describe: impl Fn(&P) -> String) -> Result<R> {
    let visible = !quiet && io::stderr().is_terminal();
    let result = loop {
        if INTERRUPTED.load(Ordering::Relaxed) {
            job.cancel.cancel();
        }
        match job.events.recv_timeout(Duration::from_millis(100)) {
            Ok(JobEvent::Progress(p)) if visible => show(&describe(&p)),
            Ok(JobEvent::Progress(_)) | Err(RecvTimeoutError::Timeout) => {}
            Ok(JobEvent::Finished(result)) => break result,
            Err(RecvTimeoutError::Disconnected) => {
                break Err(Error::Internal("the progress thread stopped".into()));
            }
        }
    };
    if visible {
        show("");
    }
    result
}
