//! Terminal setup and the event loop.

use std::io::{self, Stdout};
use std::panic;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::thread;
use std::time::Duration;

use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use super::app::App;
use crate::errors::{Error, Result};

const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// True while the terminal is in raw mode on the alternate screen.
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn restore() {
    if ACTIVE.swap(false, SeqCst) {
        let _ = execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
        let _ = disable_raw_mode();
    }
}

/// Restores the terminal on every way out of [`run`], including errors.
struct Session;

impl Session {
    fn start() -> io::Result<(Self, Terminal<CrosstermBackend<Stdout>>)> {
        install_panic_hook();
        ACTIVE.store(true, SeqCst);
        let session = Self;
        enable_raw_mode()?;
        execute!(io::stdout(), EnterAlternateScreen)?;
        let terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        Ok((session, terminal))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        restore();
    }
}

/// A panic on the UI thread restores the terminal before it is printed. One
/// on a worker thread must not write over the running UI: its channel closes
/// and the UI reports that instead.
fn install_panic_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let ui_thread = thread::current().id();
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if thread::current().id() == ui_thread {
                restore();
            }
            if !ACTIVE.load(SeqCst) {
                previous(info);
            }
        }));
    });
}

pub fn run(app: &mut App) -> Result<()> {
    event_loop(app).map_err(|e| Error::io("terminal", e))
}

fn event_loop(app: &mut App) -> io::Result<()> {
    let (_session, mut terminal) = Session::start()?;
    let mut dirty = true;
    while !app.should_quit() {
        if dirty {
            terminal.draw(|frame| app.draw(frame))?;
            dirty = false;
        }
        // Take everything that is queued before drawing again, so held-down
        // keys do not lag behind.
        let mut wait = POLL_INTERVAL;
        while !app.should_quit() && event::poll(wait)? {
            wait = Duration::ZERO;
            match event::read()? {
                // Windows also reports key releases.
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    app.handle_key(key);
                    dirty = true;
                }
                Event::Resize(..) => dirty = true,
                _ => {}
            }
        }
        dirty |= app.tick();
    }
    Ok(())
}
