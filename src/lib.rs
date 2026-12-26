//! DiskScope: a fast disk space analyzer.
//!
//! The library holds everything except argument parsing glue, so the scanner,
//! analyzers and exporters can be tested without a terminal.

pub mod analyzer;
pub mod cli;
pub mod config;
pub mod errors;
pub mod export;
pub mod filesystem;
pub mod gui;
pub mod models;
pub mod scanner;
pub mod text;
pub mod ui;
