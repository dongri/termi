//! Key presses -> actions.

use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use crate::action::Action;
use crate::platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindKey {
    /// A character key, lowercase.
    Char(char),
    Named(NamedKey),
}

/// A key together with the modifiers held while pressing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub mods: ModifiersState,
    pub key: BindKey,
}

impl Chord {
    /// Parse a chord such as `cmd+shift+d`, `ctrl+pageup` or `cmd++`.
    fn parse(spec: &str) -> Option<Self> {
        let spec = spec.trim().to_lowercase();
        // The last `+` separates modifiers from the key, unless the key is `+` itself.
        let (modifiers, key) = if spec == "+" {
            ("", "+")
        } else if let Some(modifiers) = spec.strip_suffix("++") {
            (modifiers, "+")
        } else {
            spec.rsplit_once('+').unwrap_or(("", &spec))
        };

        let mut mods = ModifiersState::empty();
        for modifier in modifiers.split('+').filter(|part| !part.is_empty()) {
            mods |= match modifier {
                "cmd" | "super" | "win" => ModifiersState::SUPER,
                "ctrl" | "control" => ModifiersState::CONTROL,
                "alt" | "option" | "opt" => ModifiersState::ALT,
                "shift" => ModifiersState::SHIFT,
                _ => return None,
            };
        }

        let mut chars = key.chars();
        let key = match (chars.next(), chars.next()) {
            (Some(ch), None) => BindKey::Char(ch),
            _ => BindKey::Named(match key {
                "enter" | "return" => NamedKey::Enter,
                "tab" => NamedKey::Tab,
                "space" => NamedKey::Space,
                "backspace" => NamedKey::Backspace,
                "delete" => NamedKey::Delete,
                "escape" | "esc" => NamedKey::Escape,
                "up" => NamedKey::ArrowUp,
                "down" => NamedKey::ArrowDown,
                "left" => NamedKey::ArrowLeft,
                "right" => NamedKey::ArrowRight,
                "home" => NamedKey::Home,
                "end" => NamedKey::End,
                "pageup" => NamedKey::PageUp,
                "pagedown" => NamedKey::PageDown,
                _ => return None,
            }),
        };
        Some(Self { mods, key })
    }
}

impl Chord {
    /// The chord as shown to the user: `⌘⇧D` with `symbols`, else `Ctrl+Shift+D`.
    fn label(&self, symbols: bool) -> String {
        let modifiers = [
            (ModifiersState::CONTROL, "⌃", "Ctrl+"),
            (ModifiersState::ALT, "⌥", "Alt+"),
            (ModifiersState::SHIFT, "⇧", "Shift+"),
            (ModifiersState::SUPER, "⌘", "Super+"),
        ];
        let mut label = String::new();
        for (modifier, symbol, name) in modifiers {
            if self.mods.contains(modifier) {
                label.push_str(if symbols { symbol } else { name });
            }
        }
        let (symbol, name) = match self.key {
            BindKey::Char(ch) => {
                label.extend(ch.to_uppercase());
                return label;
            }
            BindKey::Named(NamedKey::Enter) => ("↩", "Enter"),
            BindKey::Named(NamedKey::Tab) => ("⇥", "Tab"),
            BindKey::Named(NamedKey::Space) => ("Space", "Space"),
            BindKey::Named(NamedKey::Backspace) => ("⌫", "Backspace"),
            BindKey::Named(NamedKey::Delete) => ("⌦", "Delete"),
            BindKey::Named(NamedKey::Escape) => ("⎋", "Esc"),
            BindKey::Named(NamedKey::ArrowUp) => ("↑", "Up"),
            BindKey::Named(NamedKey::ArrowDown) => ("↓", "Down"),
            BindKey::Named(NamedKey::ArrowLeft) => ("←", "Left"),
            BindKey::Named(NamedKey::ArrowRight) => ("→", "Right"),
            BindKey::Named(NamedKey::Home) => ("↖", "Home"),
            BindKey::Named(NamedKey::End) => ("↘", "End"),
            BindKey::Named(NamedKey::PageUp) => ("⇞", "PageUp"),
            BindKey::Named(NamedKey::PageDown) => ("⇟", "PageDown"),
            // `parse` produces no other keys.
            BindKey::Named(_) => ("?", "?"),
        };
        label.push_str(if symbols { symbol } else { name });
        label
    }
}

/// A line of `[keybinds]` in the settings file: keys bound to an action, or
/// to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    chord: Chord,
    /// `None` takes the keys away from the action they had (`"none"`).
    pub action: Option<Action>,
}

impl Binding {
    /// Read `"cmd+shift+k" = "clear_scrollback"`. `Err` says what is wrong.
    pub fn parse(keys: &str, action: &str) -> Result<Self, String> {
        let chord = Chord::parse(keys).ok_or("cannot read this key combination")?;
        let action = match action {
            "none" => None,
            name => Some(Action::named(name).ok_or_else(|| format!("unknown action `{name}`"))?),
        };
        Ok(Self { chord, action })
    }
}

pub struct Keybinds {
    bindings: Vec<(Chord, Action)>,
}

impl Keybinds {
    /// The built-in bindings for this OS, changed by the user's.
    pub fn new(changes: &[Binding]) -> Self {
        let mut built_in: Vec<(Chord, Action)> = platform::DEFAULT_KEYBINDS
            .iter()
            .filter_map(|&(spec, action)| {
                let chord = Chord::parse(spec);
                debug_assert!(chord.is_some(), "invalid default key binding {spec:?}");
                Some((chord?, action))
            })
            .collect();
        // The user's bindings go first, so that the palette shows their
        // shortcut for an action.
        let mut bindings: Vec<(Chord, Action)> = Vec::new();
        for change in changes {
            // The keys no longer do what they did.
            built_in.retain(|(chord, _)| *chord != change.chord);
            bindings.retain(|(chord, _)| *chord != change.chord);
            if let Some(action) = change.action {
                bindings.push((change.chord, action));
            }
        }
        bindings.extend(built_in);
        Self { bindings }
    }

    /// The shortcut for an action as shown to the user: the first one bound.
    pub fn shortcut(&self, action: Action) -> Option<String> {
        self.chord(action)
            .map(|chord| chord.label(platform::SHORTCUT_SYMBOLS))
    }

    /// The keys that stand for an action in menus: the first ones bound.
    pub fn chord(&self, action: Action) -> Option<Chord> {
        self.bindings
            .iter()
            .find(|(_, bound)| *bound == action)
            .map(|&(chord, _)| chord)
    }

    /// The action bound to a key press, if any.
    pub fn action(&self, event: &KeyEvent, mods: ModifiersState) -> Option<Action> {
        let named = match event.logical_key {
            Key::Named(key) => Some(key),
            _ => None,
        };
        let plain = single_char(&event.key_without_modifiers());
        let typed = single_char(&event.logical_key);
        self.lookup(mods, named, plain, typed)
    }

    /// `plain` is the key's character ignoring modifiers; `typed` is the character
    /// the key produces with Shift applied.
    fn lookup(
        &self,
        mods: ModifiersState,
        named: Option<NamedKey>,
        plain: Option<char>,
        typed: Option<char>,
    ) -> Option<Action> {
        let lower = |ch: char| ch.to_lowercase().next().unwrap_or(ch);
        let candidates = [
            named.map(|key| Chord {
                mods,
                key: BindKey::Named(key),
            }),
            plain.map(|ch| Chord {
                mods,
                key: BindKey::Char(lower(ch)),
            }),
            // A symbol that needs Shift on this layout (`+`, or `=` on a JIS keyboard)
            // matches a binding written as the symbol itself.
            typed.filter(|ch| !ch.is_alphanumeric()).map(|ch| Chord {
                mods: mods - ModifiersState::SHIFT,
                key: BindKey::Char(ch),
            }),
        ];
        self.bindings
            .iter()
            .find(|(chord, _)| candidates.contains(&Some(*chord)))
            .map(|&(_, action)| action)
    }
}

fn single_char(key: &Key) -> Option<char> {
    let Key::Character(text) = key else {
        return None;
    };
    let mut chars = text.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: ModifiersState = ModifiersState::SUPER;
    const SHIFT: ModifiersState = ModifiersState::SHIFT;

    fn binds(specs: &[(&str, Action)]) -> Keybinds {
        let bindings = specs
            .iter()
            .map(|&(spec, action)| (Chord::parse(spec).unwrap(), action))
            .collect();
        Keybinds { bindings }
    }

    #[test]
    fn parses_chords() {
        let chord = Chord::parse("Cmd+Shift+D").unwrap();
        assert_eq!(chord.mods, CMD | SHIFT);
        assert_eq!(chord.key, BindKey::Char('d'));

        let chord = Chord::parse("shift+pageup").unwrap();
        assert_eq!(chord.key, BindKey::Named(NamedKey::PageUp));

        assert_eq!(Chord::parse("cmd++").unwrap().key, BindKey::Char('+'));
        assert_eq!(Chord::parse("cmd+-").unwrap().key, BindKey::Char('-'));
        assert_eq!(
            Chord::parse("ctrl+=").unwrap().mods,
            ModifiersState::CONTROL
        );
        assert!(Chord::parse("hyper+x").is_none());
        assert!(Chord::parse("cmd+nosuchkey").is_none());
    }

    #[test]
    fn shortcuts_are_written_for_the_platform() {
        let label = |spec: &str, symbols| Chord::parse(spec).unwrap().label(symbols);
        assert_eq!(label("cmd+d", true), "⌘D");
        assert_eq!(label("cmd+shift+d", true), "⇧⌘D");
        assert_eq!(label("cmd+shift+enter", true), "⇧⌘↩");
        assert_eq!(label("cmd+ctrl+left", true), "⌃⌘←");
        assert_eq!(label("cmd+shift+]", true), "⇧⌘]");
        assert_eq!(label("ctrl+shift+d", false), "Ctrl+Shift+D");
        assert_eq!(label("ctrl+alt+left", false), "Ctrl+Alt+Left");
        assert_eq!(label("shift+pageup", false), "Shift+PageUp");
        assert_eq!(label("ctrl+=", false), "Ctrl+=");

        let keys = binds(&[("cmd+=", Action::FontSizeUp), ("cmd++", Action::FontSizeUp)]);
        assert_eq!(
            keys.shortcut(Action::FontSizeUp),
            Some(
                Chord::parse("cmd+=")
                    .unwrap()
                    .label(platform::SHORTCUT_SYMBOLS)
            )
        );
        assert_eq!(keys.shortcut(Action::Copy), None);
    }

    #[test]
    fn user_bindings_add_replace_and_remove() {
        let (split, _) = platform::DEFAULT_KEYBINDS
            .iter()
            .find(|(_, action)| *action == Action::SplitRight)
            .unwrap();
        let chord = Chord::parse(split).unwrap();
        let press = |keys: &Keybinds| match chord.key {
            BindKey::Char(ch) => keys.lookup(chord.mods, None, Some(ch), Some(ch)),
            BindKey::Named(key) => keys.lookup(chord.mods, Some(key), None, None),
        };
        assert_eq!(press(&Keybinds::new(&[])), Some(Action::SplitRight));

        // Taken away.
        let keys = Keybinds::new(&[Binding::parse(split, "none").unwrap()]);
        assert_eq!(press(&keys), None);
        assert_eq!(keys.shortcut(Action::SplitRight), None);

        // Given to another action.
        let keys = Keybinds::new(&[Binding::parse(split, "new_tab").unwrap()]);
        assert_eq!(press(&keys), Some(Action::NewTab));
        assert_eq!(keys.shortcut(Action::SplitRight), None);

        // A second shortcut for an action is the one shown; the built-in one stays.
        let keys = Keybinds::new(&[Binding::parse("ctrl+alt+shift+home", "split_right").unwrap()]);
        assert_eq!(press(&keys), Some(Action::SplitRight));
        assert_eq!(
            keys.lookup(
                ModifiersState::CONTROL | ModifiersState::ALT | SHIFT,
                Some(NamedKey::Home),
                None,
                None
            ),
            Some(Action::SplitRight)
        );
        assert_eq!(
            keys.shortcut(Action::SplitRight),
            Some(
                Chord::parse("ctrl+alt+shift+home")
                    .unwrap()
                    .label(platform::SHORTCUT_SYMBOLS)
            )
        );

        // Later lines win over earlier ones.
        let keys = Keybinds::new(&[
            Binding::parse("ctrl+alt+shift+home", "copy").unwrap(),
            Binding::parse("ctrl+alt+shift+home", "none").unwrap(),
        ]);
        assert_eq!(
            keys.shortcut(Action::Copy),
            Keybinds::new(&[]).shortcut(Action::Copy)
        );
    }

    #[test]
    fn bindings_say_what_is_wrong_with_them() {
        assert_eq!(
            Binding::parse("hyper+x", "copy"),
            Err("cannot read this key combination".to_owned())
        );
        assert_eq!(
            Binding::parse("cmd+x", "fly"),
            Err("unknown action `fly`".to_owned())
        );
        assert_eq!(Binding::parse("cmd+x", "none").unwrap().action, None);
    }

    #[test]
    fn default_bindings_are_valid() {
        let mut seen = Vec::new();
        for (spec, _) in platform::DEFAULT_KEYBINDS {
            let chord = Chord::parse(spec);
            assert!(chord.is_some(), "{spec}");
            assert!(!seen.contains(&chord), "{spec} is bound twice");
            seen.push(chord);
        }
    }

    #[test]
    fn brackets_with_and_without_shift_are_different_keys() {
        let keys = binds(&[
            ("cmd+shift+]", Action::NextTab),
            ("cmd+]", Action::FocusNextPane),
            ("cmd+shift+[", Action::PreviousTab),
            ("cmd+[", Action::FocusPreviousPane),
        ]);
        assert_eq!(
            keys.lookup(CMD | SHIFT, None, Some(']'), Some('}')),
            Some(Action::NextTab)
        );
        assert_eq!(
            keys.lookup(CMD, None, Some(']'), Some(']')),
            Some(Action::FocusNextPane)
        );
        assert_eq!(
            keys.lookup(CMD | SHIFT, None, Some('['), Some('{')),
            Some(Action::PreviousTab)
        );
        assert_eq!(
            keys.lookup(CMD, None, Some('['), Some('[')),
            Some(Action::FocusPreviousPane)
        );
    }

    #[test]
    fn matches_plain_and_named_keys() {
        let keys = binds(&[
            ("cmd+0", Action::FontSizeReset),
            ("shift+pageup", Action::ScrollPageUp),
        ]);
        assert_eq!(
            keys.lookup(CMD, None, Some('0'), Some('0')),
            Some(Action::FontSizeReset)
        );
        assert_eq!(keys.lookup(CMD | SHIFT, None, Some('0'), Some(')')), None);
        assert_eq!(
            keys.lookup(SHIFT, Some(NamedKey::PageUp), None, None),
            Some(Action::ScrollPageUp)
        );
        assert_eq!(
            keys.lookup(ModifiersState::empty(), Some(NamedKey::PageUp), None, None),
            None
        );
    }

    #[test]
    fn shifted_symbols_match_by_the_symbol_typed() {
        let keys = binds(&[
            ("cmd+=", Action::FontSizeUp),
            ("cmd++", Action::FontSizeUp),
            ("cmd+-", Action::FontSizeDown),
        ]);
        // US layout: `=` unshifted, `+` is Shift+`=`.
        assert_eq!(
            keys.lookup(CMD, None, Some('='), Some('=')),
            Some(Action::FontSizeUp)
        );
        assert_eq!(
            keys.lookup(CMD | SHIFT, None, Some('='), Some('+')),
            Some(Action::FontSizeUp)
        );
        // JIS layout: `=` is Shift+`-`, and must not shrink the font.
        assert_eq!(
            keys.lookup(CMD | SHIFT, None, Some('-'), Some('=')),
            Some(Action::FontSizeUp)
        );
        assert_eq!(
            keys.lookup(CMD, None, Some('-'), Some('-')),
            Some(Action::FontSizeDown)
        );
    }
}
