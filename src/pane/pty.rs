//! PTY creation and the I/O thread, both provided by `alacritty_terminal`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use alacritty_terminal::event_loop::{EventLoop, Notifier};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Term;
use alacritty_terminal::tty::{self, Options, Shell};
use anyhow::{Context, Result};

use super::PaneSize;
use crate::cli::Command;
use crate::config::Config;
use crate::platform::{self, PtyProcess};
use crate::term_bridge::EventProxy;

/// Start the shell, or `command` in its place, in `cwd` (the home directory if
/// `None`) and the thread that pumps its output into `term`. The returned
/// notifier sends input and resize requests to that thread.
pub fn spawn(
    config: &Config,
    term: Arc<FairMutex<Term<EventProxy>>>,
    events: EventProxy,
    size: PaneSize,
    id: u64,
    cwd: Option<PathBuf>,
    command: Option<&Command>,
) -> Result<(Notifier, Option<PtyProcess>)> {
    let shell = match command {
        Some(command) => Some(Shell::new(command.program.clone(), command.args.clone())),
        None => (!config.shell.is_empty())
            .then(|| Shell::new(config.shell.clone(), platform::login_shell_args())),
    };

    let env = HashMap::from([
        ("TERM".to_owned(), "xterm-256color".to_owned()),
        ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ("TERM_PROGRAM".to_owned(), "Termi".to_owned()),
        (
            "TERM_PROGRAM_VERSION".to_owned(),
            env!("CARGO_PKG_VERSION").to_owned(),
        ),
    ]);

    // `Options` has an extra field on Windows, hence the struct update.
    #[allow(clippy::needless_update)]
    let options = Options {
        shell,
        // A terminal opened from the GUI has no meaningful directory of its own.
        working_directory: cwd.or_else(std::env::home_dir),
        // Show what a short-lived command printed before the pane closes.
        drain_on_exit: true,
        env,
        ..Default::default()
    };

    let pty = tty::new(&options, size.into(), id).with_context(|| match command {
        Some(command) => format!("failed to start {}", command.program),
        None => "failed to start the shell".to_owned(),
    })?;
    let process = PtyProcess::new(&pty);
    let event_loop = EventLoop::new(term, events, pty, options.drain_on_exit, false)
        .context("failed to create the PTY event loop")?;
    let notifier = Notifier(event_loop.channel());
    // The thread ends on `Msg::Shutdown` or when the shell exits; nothing joins it.
    event_loop.spawn();
    Ok((notifier, process))
}
