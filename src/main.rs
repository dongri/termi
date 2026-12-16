mod action;
mod app;
mod cli;
mod clipboard;
mod config;
mod input;
mod keybind;
mod pane;
mod platform;
mod render;
mod session;
mod status;
mod tab;
mod term_bridge;
mod theme;
mod ui;
mod window;

use std::process::ExitCode;
use std::time::Instant;

use winit::event_loop::EventLoop;

use crate::cli::{Args, Exit};

fn main() -> ExitCode {
    let started = Instant::now();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let parsed = Args::parse(std::env::args_os().skip(1)).and_then(|mut args| {
        args.resolve().map_err(Exit::Usage)?;
        Ok(args)
    });
    let args = match parsed {
        Ok(args) => args,
        Err(Exit::Help) => {
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(Exit::Version) => {
            println!("termi {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(Exit::DefaultConfig) => {
            print!("{}", config::defaults(config::path().as_deref()));
            return ExitCode::SUCCESS;
        }
        Err(Exit::Usage(problem)) => {
            eprintln!("termi: {problem}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };

    match run(args, started) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("termi: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args, started: Instant) -> anyhow::Result<()> {
    let mut builder = EventLoop::<app::UserEvent>::with_user_event();
    platform::configure_event_loop(&mut builder);
    let event_loop = builder.build()?;
    let mut app = app::App::new(&event_loop, args, started);
    event_loop.run_app(&mut app)?;
    match app.take_failure() {
        Some(err) => Err(err),
        None => Ok(()),
    }
}
