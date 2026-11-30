#![cfg_attr(windows, windows_subsystem = "windows")]

use anyhow::{Context, Result};
use std::{path::PathBuf, process::ExitCode};

fn open() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(first) = args.next() else {
        return file_convert::desktop::open();
    };
    anyhow::ensure!(first == "--render-review", "Unknown File Convert option.");
    let path = args.next().context("Choose a new PNG destination.")?;
    let scenario = args.next().unwrap_or_else(|| "queue".into());
    file_convert::desktop::capture(PathBuf::from(path), &scenario.to_string_lossy())
}

fn main() -> ExitCode {
    match open() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            rfd::MessageDialog::new()
                .set_title("File Convert")
                .set_level(rfd::MessageLevel::Error)
                .set_description(format!("{error:#}"))
                .show();
            ExitCode::FAILURE
        }
    }
}
