mod cli;
mod commands;

use std::process::ExitCode;

use clap::Parser;

use cli::{Cli, Command};

fn run(cli: Cli) -> anyhow::Result<()> {
    match cli.cmd {
        Command::Get(args) => commands::get::run(args),
        Command::View(args) => commands::view::run(args),
        Command::Cite(args) => commands::cite::run(args),
        Command::Search(args) => commands::search::run(args),
        Command::Feed(args) => commands::feed::run(args),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
