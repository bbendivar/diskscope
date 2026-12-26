//! Command line interface.

mod commands;
mod console;

use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};

use crate::analyzer::large_files::FileSort;
use crate::config::Config;
use crate::errors::Result;
use crate::export::ExportFormat;
use crate::text;
use crate::ui;

/// Exit code after Ctrl+C, following shell convention.
const EXIT_CANCELLED: u8 = 130;

#[derive(Debug, Parser)]
#[command(
    name = "diskscope",
    version,
    about = "Fast terminal disk space analyzer",
    long_about = "Fast terminal disk space analyzer.\n\nRun without a command to open the interactive interface. \
                  These commands only read: they never delete or change scanned files."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    #[command(flatten)]
    global: Global,
}

#[derive(Debug, Args)]
struct Global {
    /// Worker threads (default: chosen for this machine)
    #[arg(long, global = true, value_name = "N", value_parser = clap::value_parser!(u8).range(1..=64))]
    threads: Option<u8>,

    /// List individual errors, not only a summary
    #[arg(short, long, global = true)]
    verbose: bool,

    /// Do not show progress
    #[arg(short, long, global = true)]
    quiet: bool,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Open the interactive interface, optionally scanning a path at once
    Tui { path: Option<PathBuf> },
    /// Scan a drive or folder and show totals and its largest subfolders
    Scan {
        path: PathBuf,
        /// Number of folders to show
        #[arg(long, default_value_t = 20, value_name = "N")]
        top: usize,
    },
    /// List the largest files
    Largest {
        path: PathBuf,
        /// Number of files to show
        #[arg(long, default_value_t = 20, value_name = "N", value_parser = parse_top)]
        top: usize,
        /// Ignore smaller files, e.g. 100MB
        #[arg(long, default_value = "0", value_name = "SIZE", value_parser = text::parse_size)]
        min_size: u64,
        /// Order of the listed files
        #[arg(long, value_enum, default_value_t = SortArg::Size)]
        sort: SortArg,
    },
    /// Find files with identical content (never deletes anything)
    Duplicates {
        path: PathBuf,
        /// Ignore smaller files, e.g. 64KB (default: 1MB, or the configured value)
        #[arg(long, value_name = "SIZE", value_parser = text::parse_size)]
        min_size: Option<u64>,
        /// Number of duplicate groups to show
        #[arg(long, default_value_t = 50, value_name = "N")]
        top: usize,
    },
    /// Show storage usage by file extension
    Extensions {
        path: PathBuf,
        /// Number of extensions to show
        #[arg(long, default_value_t = 30, value_name = "N")]
        top: usize,
    },
    /// Scan and write a report file
    Export {
        path: PathBuf,
        #[arg(long, value_enum, default_value_t = ExportFormat::Json)]
        format: ExportFormat,
        /// Report file (default: a dated name in the current directory)
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Replace an existing report file
        #[arg(long)]
        force: bool,
        /// Include every folder instead of the 1000 largest
        #[arg(long)]
        all_folders: bool,
        /// Number of largest files to include
        #[arg(long, default_value_t = 1000, value_name = "N", value_parser = parse_top)]
        top: usize,
        /// Also search for duplicate files
        #[arg(long)]
        duplicates: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SortArg {
    Size,
    Name,
    Extension,
}

impl From<SortArg> for FileSort {
    fn from(s: SortArg) -> Self {
        match s {
            SortArg::Size => Self::Size,
            SortArg::Name => Self::Name,
            SortArg::Extension => Self::Extension,
        }
    }
}

/// The scanner keeps this many paths in memory per worker, hence the limit.
fn parse_top(s: &str) -> std::result::Result<usize, String> {
    match s.parse() {
        Ok(n @ 1..=100_000) => Ok(n),
        _ => Err("expected a number from 1 to 100000".into()),
    }
}

pub fn run() -> ExitCode {
    let cli = Cli::parse();
    match dispatch(cli) {
        Ok(code) => code,
        // `diskscope ... | head` is not a failure.
        Err(e) if e.is_broken_pipe() => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {}", text::sanitize(&e.to_string()));
            ExitCode::FAILURE
        }
    }
}

fn load_config() -> Config {
    let Some(path) = Config::path() else {
        return Config::default();
    };
    Config::load(&path).unwrap_or_else(|e| {
        eprintln!("warning: {e}; using default settings");
        Config::default()
    })
}

fn dispatch(cli: Cli) -> Result<ExitCode> {
    let mut config = load_config();
    let command = match cli.command {
        Some(Command::Tui { path }) => return open_ui(config, cli.global.threads, path),
        None => return open_ui(config, cli.global.threads, None),
        Some(command) => command,
    };
    if let Some(n) = cli.global.threads {
        config.threads = n.into();
    }
    commands::Runner::new(config, cli.global.verbose, cli.global.quiet).run(command)
}

fn open_ui(mut config: Config, threads: Option<u8>, path: Option<PathBuf>) -> Result<ExitCode> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("The interactive interface needs a terminal. Use one of the commands instead:\n");
        eprintln!("{}", Cli::command().render_help());
        return Ok(ExitCode::from(2));
    }
    if let Some(n) = threads {
        config.threads = n.into();
    }
    let path = path
        .map(|p| crate::filesystem::paths::resolve_root(&p))
        .transpose()?;
    ui::run(config, path)?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn documented_commands_parse() {
        for line in [
            "diskscope",
            "diskscope scan C:",
            r"diskscope scan D:\Games",
            r"diskscope largest C:\ --top 50",
            "diskscope duplicates D:",
            "diskscope extensions C:",
            r"diskscope export C:\ --format json",
            "diskscope largest C: --min-size 1.5GB --sort name --threads 4 -v",
        ] {
            Cli::try_parse_from(line.split(' ')).unwrap_or_else(|e| panic!("{line}: {e}"));
        }
        for line in [
            "diskscope scan",
            "diskscope scan C: --threads 0",
            "diskscope largest C: --top 0",
            "diskscope export C: --format xml",
        ] {
            assert!(Cli::try_parse_from(line.split(' ')).is_err(), "{line}");
        }
    }
}
