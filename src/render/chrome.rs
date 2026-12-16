//! Window chrome drawn by the renderer: the tab bar and the overlays.

use alacritty_terminal::vte::ansi::Rgb;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::atlas::AtlasFull;
use super::gpu::{self, Batch, Instance};
use super::text::Style;
use super::{Renderer, quad};
use crate::input::ime::Preedit;
use crate::pane::Rect;
use crate::tab::{KEYS_GAP, TAB_PADDING, TabBar, TabHit};
use crate::theme::Theme;
use crate::ui::confirm::{CANCEL, ConfirmLayout};
use crate::ui::menu::MenuLayout;
use crate::ui::palette::PaletteLayout;
use crate::ui::search::SearchBar;
use crate::ui::toast::ToastLayout;

/// Corner radius of a tab in logical pixels.
const TAB_RADIUS: f32 = 6.0;
/// Width and height of the `+` of the new tab button, and the thickness of
/// its bars.
const PLUS_SIZE: f32 = 12.0;
const PLUS_STROKE: f32 = 1.5;
/// Width and height of the × that closes a tab, and the thickness of its bars.
const CLOSE_SIZE: f32 = 9.0;
const CLOSE_STROKE: f32 = 1.5;
const SEARCH_RADIUS: f32 = 6.0;
const PALETTE_RADIUS: f32 = 8.0;
const CONFIRM_RADIUS: f32 = 8.0;
const BUTTON_RADIUS: f32 = 5.0;
const MENU_RADIUS: f32 = 6.0;
/// Corner radius of the highlight of a menu item.
const MENU_ROW_RADIUS: f32 = 4.0;

/// How to draw the tab bar.
pub struct TabBarScene<'a> {
    pub theme: &'a Theme,
    pub bar: &'a TabBar,
    /// Index of the tab being shown.
    pub active: usize,
    /// What the pointer is over.
    pub hover: Option<TabHit>,
    /// How far the active tab is drawn from its slot while being dragged.
    pub drag: Option<f32>,
    /// The tab whose name is being typed, the name so far, and whether all of
    /// it is selected.
    pub rename: Option<(usize, &'a str, bool)>,
    /// Text being composed by the input method, shown after the name.
    pub preedit: Option<&'a Preedit>,
    /// Which of the loader's dots is lit, in tabs whose shell is starting up.
    pub loader_phase: usize,
}

/// How to draw the search bar.
pub struct SearchBarScene<'a> {
    pub theme: &'a Theme,
    pub bar: &'a SearchBar,
    /// The pane the bar belongs to; nothing is drawn outside it.
    pub pane: Rect,
    pub query: &'a str,
    /// Text being composed by the input method, shown after the query.
    pub preedit: Option<&'a Preedit>,
}

/// One candidate in the command palette.
pub struct PaletteRow {
    pub name: &'static str,
    pub shortcut: Option<String>,
    pub selected: bool,
}

/// How to draw the command palette.
pub struct PaletteScene<'a> {
    pub theme: &'a Theme,
    pub layout: &'a PaletteLayout,
    pub query: &'a str,
    /// Text being composed by the input method, shown after the query.
    pub preedit: Option<&'a Preedit>,
    /// The candidates shown; `layout` has a rectangle for each.
    pub rows: &'a [PaletteRow],
}

/// How to draw the notice under the tab bar.
pub struct ToastScene<'a> {
    pub theme: &'a Theme,
    pub layout: &'a ToastLayout,
    pub text: &'a str,
}

/// How to draw the question asked before closing.
pub struct ConfirmScene<'a> {
    pub theme: &'a Theme,
    pub layout: &'a ConfirmLayout,
    pub question: &'a str,
    pub detail: &'a str,
    /// The label of the button that closes.
    pub accept: &'a str,
}

/// One line of the context menu: an item, or a separator without a name.
pub struct MenuRow<'a> {
    pub name: Option<&'a str>,
    pub shortcut: Option<String>,
    pub enabled: bool,
    pub highlighted: bool,
}

/// How to draw the context menu.
pub struct MenuScene<'a> {
    pub theme: &'a Theme,
    pub layout: &'a MenuLayout,
    /// One per rectangle of `layout`.
    pub rows: &'a [MenuRow<'a>],
}

/// The end of `text` that fits in `columns` cells.
fn suffix_within(text: &str, columns: usize) -> &str {
    let mut used = 0;
    for (index, ch) in text.char_indices().rev() {
        used += ch.width().unwrap_or(0);
        if used > columns {
            return &text[index + ch.len_utf8()..];
        }
    }
    text
}

/// The start of `text` that, drawn from `x` in cells of width `cell`, ends at
/// or before `limit`.
fn prefix_before(text: &str, x: f32, cell: f32, limit: f32) -> &str {
    let mut columns = 0;
    for (index, ch) in text.char_indices() {
        columns += ch.width().unwrap_or(0);
        if x + columns as f32 * cell > limit {
            return &text[..index];
        }
    }
    text
}

fn rounded(rect: Rect, radius: f32, color: Rgb) -> Instance {
    Instance {
        kind: gpu::round_kind(radius.min(rect.width / 2.0).min(rect.height / 2.0)),
        ..quad(rect, color, 255)
    }
}

impl Renderer {
    /// Add the tab bar to the frame. Returns the caret's area while a tab is
    /// being renamed, for the input method.
    pub fn draw_tab_bar(&mut self, scene: &TabBarScene<'_>) -> Result<Option<[f32; 4]>, AtlasFull> {
        let TabBarScene {
            theme,
            bar,
            active,
            hover,
            drag,
            rename,
            preedit,
            loader_phase,
        } = *scene;
        let mut caret = None;
        let metrics = self.fonts.ui_metrics();
        let style = Style {
            ui: true,
            ..Style::default()
        };
        let radius = TAB_RADIUS * self.scale;
        let line = self.line_px();
        let start = self.instances.len() as u32;

        // The line under the bar.
        self.instances.push(quad(
            Rect::new(bar.rect.x, bar.rect.bottom() - line, bar.rect.width, line),
            theme.divider,
            255,
        ));
        // Faint lines between the tabs, under a tab dragged across them.
        for divider in bar.dividers(active, line, self.scale) {
            self.instances.push(quad(divider, theme.divider, 255));
        }

        // Text sits in the middle of a tab.
        let baseline = |rect: &Rect| {
            rect.y + ((rect.height - metrics.height) / 2.0).round() + metrics.baseline
        };
        // The active tab is drawn last, over the tabs it is dragged across.
        let order = (0..bar.tabs.len())
            .filter(|&index| index != active)
            .chain(std::iter::once(active).filter(|&index| index < bar.tabs.len()));
        for index in order {
            let is_active = index == active;
            let dragged;
            let slot = match drag.filter(|_| is_active) {
                Some(offset) => {
                    dragged = bar.tabs[index].shifted(offset);
                    &dragged
                }
                None => &bar.tabs[index],
            };
            if let Some((_, name, selected)) = rename.filter(|&(renamed, ..)| renamed == index) {
                // The name is typed in place of the title: centered like it,
                // within the padding, until it outgrows the tab.
                self.panel(slot.rect, radius, theme);
                let padding = (TAB_PADDING * self.scale).round();
                let (left, right) = (slot.rect.x + padding, slot.rect.right() - padding);
                let room = ((right - left) / metrics.width).floor().max(1.0);
                let composing = preedit.map_or(0, |preedit| preedit.text.width());
                // The caret takes a cell of its own.
                let cells = ((name.width() + composing + 1) as f32).min(room);
                let x = left + (((right - left) - cells * metrics.width) / 2.0).floor();
                if selected {
                    let top = slot.rect.y + ((slot.rect.height - metrics.height) / 2.0).round();
                    let width = (cells - 1.0) * metrics.width;
                    self.instances.push(quad(
                        Rect::new(x, top, width, metrics.height),
                        theme.selection,
                        255,
                    ));
                }
                caret = Some(self.input(name, preedit, (x, right), &slot.rect, theme)?);
                continue;
            }
            let color = if is_active {
                self.instances
                    .push(rounded(slot.rect, radius, theme.tab_active));
                theme.tab_active_text
            } else {
                theme.muted
            };

            // The close button appears while the pointer is over the tab, in
            // place of whatever would be under it.
            let on_close = hover == Some(TabHit::Close(index));
            let hovered = on_close || hover == Some(TabHit::Tab(index));
            let title = if hovered {
                prefix_before(&slot.title, slot.text_x, metrics.width, slot.close.x)
            } else {
                &slot.title
            };
            self.text(title, slot.text_x, baseline(&slot.rect), color, style)?;
            if let Some(dots) = slot.loader {
                for (n, dot) in dots.into_iter().enumerate() {
                    let color = if n == loader_phase {
                        theme.accent
                    } else {
                        theme.muted
                    };
                    self.instances.push(rounded(dot, dot.width / 2.0, color));
                }
            }
            if let Some(dot) = slot.dot.filter(|_| !hovered) {
                self.instances
                    .push(rounded(dot, dot.width / 2.0, theme.accent));
            }
            if hovered {
                let close = slot.close;
                let color = if on_close {
                    theme.tab_active_text
                } else {
                    theme.muted
                };
                // Drawn rather than the glyph, which is small at the tab
                // font's size.
                let stroke = (CLOSE_STROKE * self.scale).round().max(1.0);
                let size = (CLOSE_SIZE * self.scale).round().min(close.width);
                let x = close.x + ((close.width - size) / 2.0).round();
                let y = close.y + ((close.height - size) / 2.0).round();
                self.instances.push(Instance {
                    kind: gpu::cross_kind(stroke),
                    ..quad(Rect::new(x, y, size, size), color, 255)
                });
            } else if let Some((keys, x)) = &slot.shortcut {
                // Key by key, a little apart, as the layout measured them.
                let gap = (KEYS_GAP * self.scale).round();
                let mut x = *x;
                for key in keys.chars().filter(|key| key.width().unwrap_or(0) > 0) {
                    let mut buffer = [0; 4];
                    let key_text = key.encode_utf8(&mut buffer);
                    self.text(key_text, x, baseline(&slot.rect), theme.muted, style)?;
                    x += key_text.width() as f32 * metrics.width + gap;
                }
            }
        }

        let color = if hover == Some(TabHit::New) {
            theme.tab_active_text
        } else {
            theme.muted
        };
        // Two bars rather than the glyph, which is small at the tab font's size.
        let stroke = (PLUS_STROKE * self.scale).round().max(1.0);
        let size = (PLUS_SIZE * self.scale).round();
        // As many pixels on each side of the stroke, so that it sits in the
        // middle.
        let size = size - (size - stroke) % 2.0;
        let arm = (size - stroke) / 2.0;
        let x = bar.plus.x + ((bar.plus.width - size) / 2.0).round();
        let y = bar.plus.y + ((bar.plus.height - size) / 2.0).round();
        self.instances
            .push(quad(Rect::new(x, y + arm, size, stroke), color, 255));
        self.instances
            .push(quad(Rect::new(x + arm, y, stroke, size), color, 255));

        self.batches.push(Batch {
            start,
            end: self.instances.len() as u32,
            clip: self.clip(bar.rect),
        });
        Ok(caret)
    }
}

impl Renderer {
    /// A rounded box with a hairline border, for overlays.
    fn panel(&mut self, rect: Rect, radius: f32, theme: &Theme) {
        let line = self.line_px();
        self.instances.push(rounded(rect, radius, theme.divider));
        self.instances.push(rounded(
            rect.inflate(-line),
            radius - line,
            theme.tab_active,
        ));
    }

    /// A one-line text field: `text`, then the text being composed, then the
    /// caret. When it is too long for the space between `x` and `right`, its
    /// end is shown. Returns the caret's area, for the input method.
    fn input(
        &mut self,
        text: &str,
        preedit: Option<&Preedit>,
        (x, right): (f32, f32),
        row: &Rect,
        theme: &Theme,
    ) -> Result<[f32; 4], AtlasFull> {
        let metrics = self.fonts.ui_metrics();
        let style = Style {
            ui: true,
            ..Style::default()
        };
        let top = row.y + ((row.height - metrics.height) / 2.0).round();
        let baseline = top + metrics.baseline;
        let line = self.line_px();
        // Leave a cell for the caret.
        let columns = (((right - x) / metrics.width).floor() as usize).saturating_sub(1);

        let composing = preedit.map_or("", |preedit| preedit.text.as_str());
        let composing = suffix_within(composing, columns);
        let text = suffix_within(text, columns - composing.width());
        self.text(text, x, baseline, theme.tab_active_text, style)?;
        let mut caret = x + text.width() as f32 * metrics.width;
        if !composing.is_empty() {
            let width = composing.width() as f32 * metrics.width;
            self.text(composing, caret, baseline, theme.tab_active_text, style)?;
            self.instances.push(quad(
                Rect::new(caret, top + metrics.underline, width, line),
                theme.tab_active_text,
                255,
            ));
            caret += width;
        }
        self.instances.push(quad(
            Rect::new(caret, top, line, metrics.height),
            theme.accent,
            255,
        ));
        Ok([caret, top, metrics.width, metrics.height])
    }

    /// Add the search bar to the frame. Returns where its text is being
    /// entered.
    pub fn draw_search_bar(&mut self, scene: &SearchBarScene<'_>) -> Result<[f32; 4], AtlasFull> {
        let SearchBarScene {
            theme,
            bar,
            pane,
            query,
            preedit,
        } = *scene;
        let metrics = self.fonts.ui_metrics();
        let style = Style {
            ui: true,
            ..Style::default()
        };
        let start = self.instances.len() as u32;
        self.panel(bar.rect, SEARCH_RADIUS * self.scale, theme);

        let caret = self.input(
            query,
            preedit,
            (bar.text_x, bar.text_right),
            &bar.rect,
            theme,
        )?;
        let baseline =
            bar.rect.y + ((bar.rect.height - metrics.height) / 2.0).round() + metrics.baseline;
        // In a bar squeezed into a narrow pane the input goes first.
        if bar.text_right > bar.text_x {
            self.text(&bar.count, bar.count_x, baseline, theme.muted, style)?;
        }
        for (arrow, button) in [("↑", &bar.up), ("↓", &bar.down)] {
            let x = button.x + ((button.width - metrics.width) / 2.0).round();
            self.text(arrow, x, baseline, theme.muted, style)?;
        }

        self.batches.push(Batch {
            start,
            end: self.instances.len() as u32,
            clip: self.clip(pane),
        });
        Ok(caret)
    }
}

impl Renderer {
    /// Add the notice to the frame, over the panes.
    pub fn draw_toast(&mut self, scene: &ToastScene<'_>) -> Result<(), AtlasFull> {
        let ToastScene {
            theme,
            layout,
            text,
        } = *scene;
        let metrics = self.fonts.ui_metrics();
        let rect = layout.rect;
        let line = self.line_px();
        let start = self.instances.len() as u32;
        self.instances.push(quad(rect, theme.tab_active, 255));
        self.instances.push(quad(
            Rect::new(rect.x, rect.bottom() - line, rect.width, line),
            theme.divider,
            255,
        ));

        let baseline = rect.y + ((rect.height - metrics.height) / 2.0).round() + metrics.baseline;
        self.text_within(
            text,
            (layout.text_x, layout.text_right),
            baseline,
            theme.foreground,
        )?;

        self.batches.push(Batch {
            start,
            end: self.instances.len() as u32,
            clip: self.clip(rect),
        });
        Ok(())
    }

    /// A line of UI text from `x`, cut short with an ellipsis where it would
    /// cross `right`.
    fn text_within(
        &mut self,
        text: &str,
        (x, right): (f32, f32),
        baseline: f32,
        color: Rgb,
    ) -> Result<(), AtlasFull> {
        let cell = self.fonts.ui_metrics().width;
        let style = Style {
            ui: true,
            ..Style::default()
        };
        let shown = prefix_before(text, x, cell, right);
        if shown.len() == text.len() {
            return self.text(text, x, baseline, color, style);
        }
        // End with an ellipsis in the last cell that fits.
        let shown = prefix_before(text, x, cell, right - cell);
        self.text(shown, x, baseline, color, style)?;
        let end = x + shown.width() as f32 * cell;
        self.text("…", end, baseline, color, style)
    }

    /// Add the question asked before closing to the frame, over everything
    /// else.
    pub fn draw_confirm(&mut self, scene: &ConfirmScene<'_>) -> Result<(), AtlasFull> {
        let ConfirmScene {
            theme,
            layout,
            question,
            detail,
            accept,
        } = *scene;
        let metrics = self.fonts.ui_metrics();
        let style = Style {
            ui: true,
            ..Style::default()
        };
        let start = self.instances.len() as u32;
        self.panel(layout.rect, CONFIRM_RADIUS * self.scale, theme);

        let span = (layout.text_x, layout.text_right);
        let bold = Style {
            bold: true,
            ..style
        };
        let shown = prefix_before(question, layout.text_x, metrics.width, layout.text_right);
        self.text(
            shown,
            layout.text_x,
            layout.question_y + metrics.baseline,
            theme.foreground,
            bold,
        )?;
        self.text_within(
            detail,
            span,
            layout.detail_y + metrics.baseline,
            theme.muted,
        )?;

        let radius = BUTTON_RADIUS * self.scale;
        for (button, label, fill, color) in [
            (
                layout.cancel,
                CANCEL,
                theme.overlay_selected,
                theme.foreground,
            ),
            (layout.accept, accept, theme.accent, theme.background),
        ] {
            self.instances.push(rounded(button, radius, fill));
            let baseline =
                button.y + ((button.height - metrics.height) / 2.0).round() + metrics.baseline;
            self.text(
                label,
                button.x + layout.button_padding,
                baseline,
                color,
                style,
            )?;
        }

        self.batches.push(Batch {
            start,
            end: self.instances.len() as u32,
            clip: self.clip(self.surface_rect()),
        });
        Ok(())
    }

    /// Add the context menu to the frame, over everything else.
    pub fn draw_menu(&mut self, scene: &MenuScene<'_>) -> Result<(), AtlasFull> {
        let MenuScene {
            theme,
            layout,
            rows,
        } = *scene;
        let metrics = self.fonts.ui_metrics();
        let style = Style {
            ui: true,
            ..Style::default()
        };
        let line = self.line_px();
        let inset = (4.0 * self.scale).round();
        let start = self.instances.len() as u32;
        self.panel(layout.rect, MENU_RADIUS * self.scale, theme);

        for (rect, row) in layout.rows.iter().zip(rows) {
            let Some(name) = row.name else {
                let y = (rect.y + (rect.height - line) / 2.0).round();
                self.instances.push(quad(
                    Rect::new(rect.x + inset, y, rect.width - 2.0 * inset, line),
                    theme.divider,
                    255,
                ));
                continue;
            };
            if row.highlighted && row.enabled {
                self.instances.push(rounded(
                    Rect::new(
                        rect.x + inset,
                        rect.y,
                        rect.width - 2.0 * inset,
                        rect.height,
                    ),
                    MENU_ROW_RADIUS * self.scale,
                    theme.overlay_selected,
                ));
            }
            let baseline =
                rect.y + ((rect.height - metrics.height) / 2.0).round() + metrics.baseline;
            let color = if row.enabled {
                theme.foreground
            } else {
                theme.muted
            };
            self.text(name, rect.x + layout.padding, baseline, color, style)?;
            if let Some(shortcut) = &row.shortcut {
                let x = rect.right() - layout.padding - shortcut.width() as f32 * metrics.width;
                self.text(shortcut, x, baseline, theme.muted, style)?;
            }
        }

        self.batches.push(Batch {
            start,
            end: self.instances.len() as u32,
            clip: self.clip(self.surface_rect()),
        });
        Ok(())
    }

    /// Add the command palette to the frame, over everything else. Returns
    /// where its text is being entered.
    pub fn draw_palette(&mut self, scene: &PaletteScene<'_>) -> Result<[f32; 4], AtlasFull> {
        let PaletteScene {
            theme,
            layout,
            query,
            preedit,
            rows,
        } = *scene;
        let metrics = self.fonts.ui_metrics();
        let style = Style {
            ui: true,
            ..Style::default()
        };
        let line = self.line_px();
        let padding = layout.padding;
        let baseline =
            |row: &Rect| row.y + ((row.height - metrics.height) / 2.0).round() + metrics.baseline;
        let start = self.instances.len() as u32;
        self.panel(layout.rect, PALETTE_RADIUS * self.scale, theme);

        let input = layout.input;
        let caret = self.input(
            query,
            preedit,
            (input.x + padding, input.right() - padding),
            &input,
            theme,
        )?;
        self.instances.push(quad(
            Rect::new(
                input.x + line,
                input.bottom() - line,
                input.width - 2.0 * line,
                line,
            ),
            theme.divider,
            255,
        ));

        if rows.is_empty()
            && let Some(row) = layout.rows.first()
        {
            self.text(
                "No matching commands",
                row.x + padding,
                baseline(row),
                theme.muted,
                style,
            )?;
        }
        for (row, candidate) in layout.rows.iter().zip(rows) {
            if candidate.selected {
                // Inside the border.
                self.instances.push(quad(
                    Rect::new(row.x + line, row.y, row.width - 2.0 * line, row.height),
                    theme.overlay_selected,
                    255,
                ));
            }
            self.text(
                candidate.name,
                row.x + padding,
                baseline(row),
                theme.foreground,
                style,
            )?;
            if let Some(shortcut) = &candidate.shortcut {
                let x = row.right() - padding - shortcut.width() as f32 * metrics.width;
                self.text(shortcut, x, baseline(row), theme.muted, style)?;
            }
        }

        self.batches.push(Batch {
            start,
            end: self.instances.len() as u32,
            clip: self.clip(self.surface_rect()),
        });
        Ok(caret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_cut_at_a_character_boundary_before_the_close_button() {
        // Three cells of 8 px from x = 12 end at 36.
        assert_eq!(prefix_before("api", 12.0, 8.0, 36.0), "api");
        assert_eq!(prefix_before("api", 12.0, 8.0, 35.0), "ap");
        // A wide character is kept or dropped whole.
        assert_eq!(prefix_before("日本語", 0.0, 8.0, 40.0), "日本");
        assert_eq!(prefix_before("日本語", 0.0, 8.0, 15.0), "");
    }

    #[test]
    fn a_long_query_shows_its_end() {
        assert_eq!(suffix_within("webhook", 10), "webhook");
        assert_eq!(suffix_within("webhook", 4), "hook");
        // A wide character is kept or dropped whole.
        assert_eq!(suffix_within("検索語", 5), "索語");
        assert_eq!(suffix_within("abc", 0), "");
    }
}
