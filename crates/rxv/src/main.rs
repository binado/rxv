mod cli;
mod commands;
mod service;

use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use cli::{Cli, Command};

fn run(cli: Cli) -> anyhow::Result<()> {
    let Some(cmd) = cli.cmd else {
        return commands::interactive::run(None);
    };
    match cmd {
        Command::Get(args) => commands::get::run(args),
        Command::View(args) => commands::view::run(args),
        Command::Cite(args) => commands::cite::run(args),
        Command::Search(args) => commands::search::run(args),
        Command::Feed(args) => commands::feed::run(args),
        Command::Serve(args) => service::serve(args),
        Command::Server(command) => command.run(),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.cmd.is_none() && !commands::interactive::is_terminal() {
        eprint!("{}", Cli::command().render_help());
        return ExitCode::from(2);
    }
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
