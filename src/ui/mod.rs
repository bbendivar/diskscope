//! Interactive terminal interface.
//!
//! [`app::App`] holds all state and never touches the terminal, `layout` and
//! `screens` draw it, and `events` runs the loop that connects both.

pub mod app;
mod events;
mod layout;
mod screens;
#[cfg(test)]
mod tests;
mod theme;
mod widgets;

use std::path::PathBuf;

use crate::config::Config;
use crate::errors::Result;

/// Runs the UI until the user quits. With `root`, scanning starts at once.
pub fn run(config: Config, root: Option<PathBuf>) -> Result<()> {
    let mut app = app::App::new(config, Config::path());
    app.refresh_drives();
    if let Some(root) = root {
        app.start_scan(root);
    }
    let outcome = events::run(&mut app);
    // Freeing a huge folder tree takes a moment; don't make the user wait.
    app.cancel_all();
    std::thread::spawn(move || drop(app));
    outcome
}
