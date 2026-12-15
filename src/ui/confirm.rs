//! The question asked before closing something a program is still running in.

use unicode_width::UnicodeWidthStr;

use crate::action::Action;
use crate::pane::{PaneId, Rect};

// Dimensions in logical pixels.
const MIN_WIDTH: f32 = 300.0;
/// Distance from the tab bar, and at least from the window's sides.
const MARGIN: f32 = 20.0;
const PADDING: f32 = 16.0;
/// Between the question and the line under it.
const LINE_GAP: f32 = 4.0;
/// Between the text and the buttons.
const BUTTONS_GAP: f32 = 14.0;
const BUTTON_PADDING_X: f32 = 12.0;
const BUTTON_PADDING_Y: f32 = 5.0;
/// Between the two buttons.
const BUTTON_SPACING: f32 = 8.0;

pub const CANCEL: &str = "Cancel";

/// What closes if the user says yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    Pane(PaneId),
    /// The tab that holds this pane.
    Tab(PaneId),
    Window,
    /// Every window: the app quits.
    App,
}

/// The open question.
#[derive(Debug)]
pub struct Confirm {
    pub closing: Closing,
    /// What is asked, such as "Close this tab?".
    pub question: String,
    /// Why it is asked: what is running.
    pub detail: String,
    /// The label of the button that closes.
    pub accept: &'static str,
    /// The action that asked, if one did; doing it again says yes.
    pub repeat: Option<Action>,
}

impl Confirm {
    pub fn new(closing: Closing, programs: &[String], repeat: Option<Action>) -> Self {
        let (question, accept) = match closing {
            Closing::Pane(_) => ("Close this pane?", "Close"),
            Closing::Tab(_) => ("Close this tab?", "Close"),
            Closing::Window => ("Close this window?", "Close"),
            Closing::App => ("Quit Termi?", "Quit"),
        };
        Self {
            closing,
            question: question.to_owned(),
            detail: running(programs),
            accept,
            repeat,
        }
    }
}

/// "vim is still running.", "vim and cargo are still running.", and so on,
/// naming each program once.
pub fn running(programs: &[String]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for program in programs {
        if !names.contains(&program.as_str()) {
            names.push(program);
        }
    }
    match names.as_slice() {
        [] => "A program is still running.".to_owned(),
        [one] => format!("{one} is still running."),
        [one, two] => format!("{one} and {two} are still running."),
        [one, two, three] => format!("{one}, {two} and {three} are still running."),
        [one, two, rest @ ..] => {
            format!("{one}, {two} and {} more are still running.", rest.len())
        }
    }
}

/// Where the question is, in physical pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConfirmLayout {
    pub rect: Rect,
    /// Where the text starts, and the right end it must not cross.
    pub text_x: f32,
    pub text_right: f32,
    /// The top of the question's line and of the detail's.
    pub question_y: f32,
    pub detail_y: f32,
    pub cancel: Rect,
    pub accept: Rect,
    /// Space left and right of a button's label.
    pub button_padding: f32,
}

/// What a point in the question is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmHit {
    Accept,
    Cancel,
    /// Anything else in the panel.
    Panel,
}

impl ConfirmLayout {
    /// Center the question under the tab bar, which ends at `top`, in a window
    /// `width` wide. `cell` is the size of a cell of UI text.
    pub fn new(confirm: &Confirm, width: f32, top: f32, scale: f32, cell: [f32; 2]) -> Self {
        let px = |logical: f32| (logical * scale).round();
        let [cell_width, line] = cell;
        let text_width = |text: &str| text.width() as f32 * cell_width;
        let padding = px(PADDING);
        let button_padding = px(BUTTON_PADDING_X);
        let button = |label: &str| text_width(label) + 2.0 * button_padding;
        let buttons = button(CANCEL) + px(BUTTON_SPACING) + button(confirm.accept);
        let content = text_width(&confirm.question)
            .max(text_width(&confirm.detail))
            .max(buttons);
        let margin = px(MARGIN);
        let panel_width = (content + 2.0 * padding)
            .max(px(MIN_WIDTH))
            .min(width - 2.0 * margin)
            .max(0.0);
        let x = ((width - panel_width) / 2.0).round();
        let y = top + margin;

        let question_y = y + padding;
        let detail_y = question_y + line + px(LINE_GAP);
        let button_height = line + 2.0 * px(BUTTON_PADDING_Y);
        let buttons_y = detail_y + line + px(BUTTONS_GAP);
        let right = x + panel_width - padding;
        let accept_width = button(confirm.accept);
        let accept = Rect::new(right - accept_width, buttons_y, accept_width, button_height);
        let cancel_width = button(CANCEL);
        let cancel = Rect::new(
            accept.x - px(BUTTON_SPACING) - cancel_width,
            buttons_y,
            cancel_width,
            button_height,
        );
        let bottom = buttons_y + button_height + padding;
        Self {
            rect: Rect::new(x, y, panel_width, bottom - y),
            text_x: x + padding,
            text_right: right,
            question_y,
            detail_y,
            cancel,
            accept,
            button_padding,
        }
    }

    /// What is at a point. `None` outside the panel.
    pub fn hit(&self, x: f32, y: f32) -> Option<ConfirmHit> {
        if self.accept.contains(x, y) {
            Some(ConfirmHit::Accept)
        } else if self.cancel.contains(x, y) {
            Some(ConfirmHit::Cancel)
        } else if self.rect.contains(x, y) {
            Some(ConfirmHit::Panel)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn the_detail_names_each_program_once() {
        assert_eq!(running(&[]), "A program is still running.");
        assert_eq!(running(&names(&["vim"])), "vim is still running.");
        assert_eq!(
            running(&names(&["vim", "cargo", "vim"])),
            "vim and cargo are still running."
        );
        assert_eq!(
            running(&names(&["vim", "cargo", "ssh"])),
            "vim, cargo and ssh are still running."
        );
        assert_eq!(
            running(&names(&["vim", "cargo", "ssh", "htop", "top"])),
            "vim, cargo and 3 more are still running."
        );
    }

    #[test]
    fn the_question_says_what_closes() {
        let pane = PaneId::next();
        let programs = names(&["vim"]);
        let ask = |closing| Confirm::new(closing, &programs, Some(Action::ClosePane));
        assert_eq!(ask(Closing::Pane(pane)).question, "Close this pane?");
        assert_eq!(ask(Closing::Tab(pane)).question, "Close this tab?");
        assert_eq!(ask(Closing::Window).question, "Close this window?");
        let quit = ask(Closing::App);
        assert_eq!(
            (quit.question.as_str(), quit.accept),
            ("Quit Termi?", "Quit")
        );
    }

    #[test]
    fn the_buttons_sit_bottom_right_and_answer_clicks() {
        let confirm = Confirm::new(Closing::Window, &names(&["vim"]), Some(Action::ClosePane));
        let layout = ConfirmLayout::new(&confirm, 1000.0, 40.0, 1.0, [8.0, 16.0]);
        // At least the minimum width, centered.
        assert_eq!(layout.rect.width, 300.0);
        assert_eq!(layout.rect.x, 350.0);
        assert_eq!(layout.rect.y, 60.0);
        assert_eq!(layout.accept.right(), layout.rect.right() - 16.0);
        assert!(layout.cancel.right() < layout.accept.x);
        assert_eq!(layout.rect.bottom(), layout.accept.bottom() + 16.0);

        let (x, y) = layout.accept.center();
        assert_eq!(layout.hit(x, y), Some(ConfirmHit::Accept));
        let (x, y) = layout.cancel.center();
        assert_eq!(layout.hit(x, y), Some(ConfirmHit::Cancel));
        assert_eq!(
            layout.hit(layout.text_x, layout.question_y),
            Some(ConfirmHit::Panel)
        );
        assert_eq!(layout.hit(10.0, 10.0), None);
    }

    #[test]
    fn a_narrow_window_squeezes_the_panel() {
        let confirm = Confirm::new(Closing::Window, &names(&["vim"]), Some(Action::ClosePane));
        let layout = ConfirmLayout::new(&confirm, 200.0, 40.0, 1.0, [8.0, 16.0]);
        assert_eq!(layout.rect.width, 160.0);
        assert_eq!(layout.rect.x, 20.0);
    }
}
