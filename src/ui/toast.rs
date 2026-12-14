//! The notice: one quiet line under the tab bar that goes away by itself.

use std::time::{Duration, Instant};

use crate::pane::Rect;

/// How long a notice stays.
const DURATION: Duration = Duration::from_secs(3);
// Dimensions in logical pixels.
const HEIGHT: f32 = 28.0;
const PADDING_X: f32 = 14.0;

pub struct Toast {
    pub text: String,
    /// When it goes away.
    pub until: Instant,
}

impl Toast {
    pub fn new(text: String, now: Instant) -> Self {
        Self {
            text,
            until: now + DURATION,
        }
    }
}

/// One line for everything that is wrong with the settings file: the first
/// problem and how many more there are. `None` if nothing is wrong.
pub fn summary(problems: &[String]) -> Option<String> {
    let (first, rest) = problems.split_first()?;
    Some(match rest.len() {
        0 => format!("config.toml: {first}"),
        more => format!("config.toml: {first} (+{more} more)"),
    })
}

/// Where the notice is, in physical pixels.
pub struct ToastLayout {
    pub rect: Rect,
    pub text_x: f32,
    pub text_right: f32,
}

impl ToastLayout {
    /// A strip across a window `width` wide, right under the tab bar that ends
    /// at `top`.
    pub fn new(width: f32, top: f32, scale: f32) -> Self {
        let padding = (PADDING_X * scale).round();
        Self {
            rect: Rect::new(0.0, top, width, (HEIGHT * scale).round()),
            text_x: padding,
            text_right: (width - padding).max(padding),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_is_the_first_problem_and_a_count() {
        assert_eq!(summary(&[]), None);
        let problems = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(summary(&problems[..1]).unwrap(), "config.toml: a");
        assert_eq!(summary(&problems).unwrap(), "config.toml: a (+2 more)");
    }

    #[test]
    fn the_strip_spans_the_window_under_the_tab_bar() {
        let layout = ToastLayout::new(800.0, 72.0, 2.0);
        assert_eq!(layout.rect, Rect::new(0.0, 72.0, 800.0, 56.0));
        assert_eq!((layout.text_x, layout.text_right), (28.0, 772.0));
    }
}
