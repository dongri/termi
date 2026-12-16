//! A pane: one terminal (`Term`) and the shell running in its PTY.

mod pty;
pub mod tree;

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{Msg, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{self, MIN_COLUMNS, MIN_SCREEN_LINES, Term, TermMode};
use alacritty_terminal::vte::ansi::{ClearMode, CursorShape, CursorStyle, Handler};
use anyhow::Result;

use crate::cli::Command;
use crate::config::{self, Config};
use crate::platform::{Foreground, PtyProcess};
use crate::term_bridge::EventProxy;

/// How long after its first output a shell that never enables bracketed
/// paste counts as started.
const STARTUP_LIMIT: Duration = Duration::from_secs(5);

/// Identifies a pane for as long as the app runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaneId(u64);

impl PaneId {
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The rectangle grown by `margin` on every side.
    pub fn inflate(&self, margin: f32) -> Self {
        Self::new(
            self.x - margin,
            self.y - margin,
            self.width + 2.0 * margin,
            self.height + 2.0 * margin,
        )
    }
}

/// Size of a pane's grid, and of one cell in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl PaneSize {
    /// The largest grid that fits in `width` x `height` pixels.
    pub fn fit(width: f32, height: f32, cell_width: f32, cell_height: f32) -> Self {
        let cols = (width / cell_width)
            .floor()
            .clamp(MIN_COLUMNS as f32, f32::from(u16::MAX));
        let rows = (height / cell_height)
            .floor()
            .clamp(MIN_SCREEN_LINES as f32, f32::from(u16::MAX));
        Self {
            cols: cols as u16,
            rows: rows as u16,
            cell_width: cell_width as u16,
            cell_height: cell_height as u16,
        }
    }
}

impl Dimensions for PaneSize {
    fn total_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.cols)
    }
}

impl From<PaneSize> for WindowSize {
    fn from(size: PaneSize) -> Self {
        Self {
            num_lines: size.rows,
            num_cols: size.cols,
            cell_width: size.cell_width,
            cell_height: size.cell_height,
        }
    }
}

pub struct Pane {
    pub term: Arc<FairMutex<Term<EventProxy>>>,
    pub events: EventProxy,
    notifier: Notifier,
    /// For asking the OS which directory the shell is in.
    process: Option<PtyProcess>,
    /// It runs a command given on the command line instead of the shell.
    runs_command: bool,
    size: PaneSize,
    /// Title set by the shell or the application (OSC 0 / 2).
    pub title: Option<String>,
    /// The shell is at its prompt: it enabled bracketed paste, which line
    /// editors do when they start reading a line.
    at_prompt: bool,
    /// When the shell first printed something.
    first_output: Option<Instant>,
    /// When this pane's visual bell flash ends.
    pub bell_until: Option<Instant>,
}

/// The shape `Term` has for a cursor no application asked a shape for. No
/// escape sequence selects it, so it cannot be mistaken for a request.
///
/// `Term` is not given the configured shape itself, because it copies its
/// default when an application switches the blinking (`CSI ? 12 l` is part of
/// terminfo's `cnorm`, which `vim` and `less` send as they leave) and would
/// then show the copy whatever the settings change to.
const UNSET_CURSOR: CursorShape = CursorShape::HollowBlock;

/// The shape to draw a cursor in that `Term` has in `shape`: the configured
/// one unless the application asked for a shape.
pub fn cursor_shape(shape: CursorShape, configured: config::CursorStyle) -> CursorShape {
    if shape != UNSET_CURSOR {
        return shape;
    }
    match configured {
        config::CursorStyle::Block => CursorShape::Block,
        config::CursorStyle::Bar => CursorShape::Beam,
        config::CursorStyle::Underline => CursorShape::Underline,
    }
}

/// The settings `alacritty_terminal` takes.
fn term_options(config: &Config) -> term::Config {
    term::Config {
        scrolling_history: config.scrollback,
        // Blinking is the window's business, and follows the settings alone.
        default_cursor_style: CursorStyle {
            shape: UNSET_CURSOR,
            blinking: false,
        },
        ..Default::default()
    }
}

impl Pane {
    /// Start the shell, or `command` in its place, in a new PTY, in `cwd` or
    /// else the home directory. `id` is exported to the shell as its window id.
    pub fn spawn(
        config: &Config,
        events: EventProxy,
        size: PaneSize,
        id: u64,
        cwd: Option<PathBuf>,
        command: Option<&Command>,
    ) -> Result<Self> {
        let term = Arc::new(FairMutex::new(Term::new(
            term_options(config),
            &size,
            events.clone(),
        )));
        let (notifier, process) =
            pty::spawn(config, term.clone(), events.clone(), size, id, cwd, command)?;
        Ok(Self {
            term,
            events,
            notifier,
            process,
            runs_command: command.is_some(),
            size,
            title: None,
            at_prompt: false,
            first_output: None,
            bell_until: None,
        })
    }

    pub fn note_output(&mut self, now: Instant) {
        self.first_output.get_or_insert(now);
    }

    /// The shell is still starting up, as far as can be told. The terminal's
    /// mode is read here rather than on output, which is coalesced. A shell
    /// whose line editor never enables bracketed paste is taken to be ready
    /// `STARTUP_LIMIT` after its first output.
    pub fn starting(&mut self, now: Instant) -> bool {
        if !self.at_prompt && self.term.lock().mode().contains(TermMode::BRACKETED_PASTE) {
            self.at_prompt = true;
            log::debug!(
                "shell is at its prompt after {:?}",
                now - self.first_output.unwrap_or(now)
            );
        }
        !self.at_prompt
            && self
                .first_output
                .is_none_or(|first| now < first + STARTUP_LIMIT)
    }

    /// Take over the setting a running terminal can change: the length of the
    /// scrollback.
    pub fn apply_config(&self, config: &Config) {
        self.term.lock().set_options(term_options(config));
    }

    /// Forget the lines that scrolled off the top.
    pub fn clear_scrollback(&self) {
        self.term.lock().clear_screen(ClearMode::Saved);
    }

    /// The text of the line the cursor is on, where programs draw their
    /// progress bars.
    pub fn cursor_line(&self) -> String {
        let term = self.term.lock();
        let line = term.grid().cursor.point.line;
        let last = Column(term.columns().saturating_sub(1));
        term.bounds_to_string(Point::new(line, Column(0)), Point::new(line, last))
    }

    /// A full-screen program (an editor, a pager, `top`) is showing.
    pub fn full_screen(&self) -> bool {
        self.term.lock().mode().contains(TermMode::ALT_SCREEN)
    }

    /// The program in the foreground (the shell, or what it is running), if the
    /// OS can tell.
    pub fn foreground(&self) -> Option<Foreground> {
        self.process.as_ref()?.foreground()
    }

    /// The name of the program the user would lose by closing the pane: what
    /// the shell is running, or the command the pane was started with. `None`
    /// while the shell is at its prompt, or if the OS cannot tell.
    pub fn running_program(&self) -> Option<String> {
        let foreground = self.foreground()?;
        if foreground.is_shell && !self.runs_command {
            return None;
        }
        Some(foreground.name.unwrap_or_else(|| "A program".to_owned()))
    }

    /// The directory the shell (or the program running in it) is in.
    pub fn cwd(&self) -> Option<PathBuf> {
        self.foreground()?.cwd
    }

    pub fn size(&self) -> PaneSize {
        self.size
    }

    /// Send bytes to the shell.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.notifier.notify(bytes);
    }

    pub fn resize(&mut self, size: PaneSize) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.term.lock().resize(size);
        self.notifier.on_resize(size.into());
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        // Stops the I/O thread, which drops the PTY and hangs up the shell.
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;

    /// The shape the cursor is drawn in after the application sent `output`
    /// and the settings then changed to `configured`.
    fn cursor_after(output: &[u8], configured: config::CursorStyle) -> CursorShape {
        let size = PaneSize::fit(800.0, 400.0, 10.0, 20.0);
        let mut config = Config::default();
        let mut term = Term::new(term_options(&config), &size, VoidListener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        parser.advance(&mut term, output);
        config.cursor_style = configured;
        term.set_options(term_options(&config));
        cursor_shape(term.renderable_content().cursor.shape, configured)
    }

    #[test]
    fn a_new_cursor_setting_shows_after_a_program_switched_the_blinking() {
        // terminfo's `cvvis` and `cnorm`, as `vim` sends them.
        let vim = b"\x1b[?12;25h\x1b[?12l\x1b[?25h";
        assert_eq!(
            cursor_after(vim, config::CursorStyle::Bar),
            CursorShape::Beam
        );
        assert_eq!(
            cursor_after(b"", config::CursorStyle::Underline),
            CursorShape::Underline
        );
    }

    #[test]
    fn a_shape_the_application_asked_for_outlives_a_new_setting() {
        assert_eq!(
            cursor_after(b"\x1b[4 q", config::CursorStyle::Bar),
            CursorShape::Underline
        );
        // ... until it gives the cursor back.
        assert_eq!(
            cursor_after(b"\x1b[4 q\x1b[0 q", config::CursorStyle::Bar),
            CursorShape::Beam
        );
        // A hidden cursor stays hidden.
        assert_eq!(
            cursor_after(b"\x1b[?25l", config::CursorStyle::Bar),
            CursorShape::Hidden
        );
    }

    #[test]
    fn fit_rounds_down_to_whole_cells() {
        let size = PaneSize::fit(805.0, 409.0, 10.0, 17.0);
        assert_eq!((size.cols, size.rows), (80, 24));
        assert_eq!((size.cell_width, size.cell_height), (10, 17));
    }

    #[test]
    fn fit_never_goes_below_the_minimum_grid() {
        let size = PaneSize::fit(-20.0, 3.0, 10.0, 17.0);
        assert_eq!(
            (size.cols, size.rows),
            (MIN_COLUMNS as u16, MIN_SCREEN_LINES as u16)
        );
    }
}
