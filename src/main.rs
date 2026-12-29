use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use overpass::folders::Folders;
use overpass::game::{self, Stop};
use overpass::{app, register, report, telemetry, versions};

/// A Linux launcher for PengVIn. Without a command it opens the app.
#[derive(Parser)]
#[command(version)]
struct Overpass {
    #[command(subcommand)]
    part: Option<Part>,
}

#[derive(Subcommand)]
enum Part {
    /// Start the game with this local build, or prepare and check it
    Vi(game::Arguments),
    /// Update the local PengVIn build, or go back to an earlier one
    Update(versions::Arguments),
    /// Summarize real game frames in local logs, excluding low-draw menus
    Report { logs: Vec<PathBuf> },
    /// Remember the game folder and add Overpass to the application menu
    #[command(hide = true)]
    Register { game: PathBuf },
    /// Summarize each minute of a sensor log, the newest by default
    Telemetry { log: Option<PathBuf> },
}

fn run() -> Result<u8, Stop> {
    let part = Overpass::parse().part;
    let folders = Folders::current()?;
    let Some(part) = part else {
        return match app::main(folders) {
            Ok(()) => Ok(0),
            Err(error) => Err(io::Error::other(format!("Cannot open the window. {error}")).into()),
        };
    };
    match part {
        Part::Vi(args) => game::run(&folders, &args)?,
        Part::Update(args) => return Ok(versions::main(folders, &args)),
        Part::Report { logs } => report::print(&folders, logs)?,
        Part::Register { game } => register::run(&folders, &game)?,
        Part::Telemetry { log } => telemetry::print(&folders, log)?,
    }
    Ok(0)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(stop) => {
            eprintln!("{}", stop.message);
            ExitCode::from(stop.code)
        }
    }
}
