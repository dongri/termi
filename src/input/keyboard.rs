//! Key presses -> the bytes a shell expects (xterm-compatible sequences).

use alacritty_terminal::term::TermMode;
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use crate::platform;

const ESC: u8 = 0x1b;

/// Bytes to send to the PTY for a key event, or `None` if the key sends nothing.
/// `alt_is_meta`: Alt + a character sends the character after an ESC.
pub fn encode(
    event: &KeyEvent,
    mods: ModifiersState,
    mode: TermMode,
    alt_is_meta: bool,
) -> Option<Vec<u8>> {
    if event.state != ElementState::Pressed {
        return None;
    }
    // Cmd / Win combinations belong to the app and the OS, never to the shell.
    if mods.super_key() {
        return None;
    }

    if let Key::Named(key) = event.logical_key {
        return encode_named(key, mods, mode);
    }

    let mut bytes = Vec::with_capacity(4);
    if mods.alt_key() && alt_is_meta {
        bytes.push(ESC);
    }

    // Ctrl + key is derived from the unmodified key, so it does not depend on what
    // text the platform reports while Ctrl (or Ctrl+Shift) is held.
    if mods.control_key()
        && let Key::Character(text) = event.key_without_modifiers()
        && let Some(byte) = single_char(&text).and_then(ctrl_byte)
    {
        bytes.push(byte);
        return Some(bytes);
    }

    let text = event.text.as_deref().filter(|text| !text.is_empty())?;
    bytes.extend_from_slice(text.as_bytes());
    Some(bytes)
}

/// Bytes to send for pasted text.
pub fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        // The application knows this is a paste. Strip the characters that could
        // end the bracket early or interrupt the program.
        let text = text.replace(['\x1b', '\x03'], "");
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        // The shell reads this as typing: Enter is a carriage return.
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

/// The control character produced by Ctrl + `key`.
fn ctrl_byte(key: char) -> Option<u8> {
    Some(match key {
        'a'..='z' | 'A'..='Z' => key as u8 & 0x1f,
        '@' | '2' | ' ' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

fn encode_named(key: NamedKey, mods: ModifiersState, mode: TermMode) -> Option<Vec<u8>> {
    let (shift, alt, ctrl) = (mods.shift_key(), mods.alt_key(), mods.control_key());

    // Keys that are a single byte, with Alt adding an ESC prefix.
    let byte = match key {
        NamedKey::Enter => Some(b'\r'),
        NamedKey::Backspace => Some(if ctrl { 0x08 } else { 0x7f }),
        NamedKey::Escape => Some(ESC),
        NamedKey::Space => Some(if ctrl { 0x00 } else { b' ' }),
        NamedKey::Tab if !shift => Some(b'\t'),
        _ => None,
    };
    if let Some(byte) = byte {
        return Some(if alt { vec![ESC, byte] } else { vec![byte] });
    }
    if key == NamedKey::Tab {
        return Some(b"\x1b[Z".to_vec());
    }

    if platform::ALT_ARROWS_MOVE_BY_WORD && alt && !shift && !ctrl {
        match key {
            NamedKey::ArrowLeft => return Some(b"\x1bb".to_vec()),
            NamedKey::ArrowRight => return Some(b"\x1bf".to_vec()),
            _ => (),
        }
    }

    // xterm modifier parameter: 1 + Shift(1) + Alt(2) + Ctrl(4).
    let modifier = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);

    // Keys of the form `CSI 1 ; modifier letter` (`SS3 letter` in some unmodified cases).
    let letter = match key {
        NamedKey::ArrowUp => Some('A'),
        NamedKey::ArrowDown => Some('B'),
        NamedKey::ArrowRight => Some('C'),
        NamedKey::ArrowLeft => Some('D'),
        NamedKey::Home => Some('H'),
        NamedKey::End => Some('F'),
        NamedKey::F1 => Some('P'),
        NamedKey::F2 => Some('Q'),
        NamedKey::F3 => Some('R'),
        NamedKey::F4 => Some('S'),
        _ => None,
    };
    if let Some(letter) = letter {
        let function_key = matches!(
            key,
            NamedKey::F1 | NamedKey::F2 | NamedKey::F3 | NamedKey::F4
        );
        let sequence = if modifier != 1 {
            format!("\x1b[1;{modifier}{letter}")
        } else if function_key || mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[{letter}")
        };
        return Some(sequence.into_bytes());
    }

    // Keys of the form `CSI number ; modifier ~`.
    let number = match key {
        NamedKey::Insert => 2,
        NamedKey::Delete => 3,
        NamedKey::PageUp => 5,
        NamedKey::PageDown => 6,
        NamedKey::F5 => 15,
        NamedKey::F6 => 17,
        NamedKey::F7 => 18,
        NamedKey::F8 => 19,
        NamedKey::F9 => 20,
        NamedKey::F10 => 21,
        NamedKey::F11 => 23,
        NamedKey::F12 => 24,
        _ => return None,
    };
    let sequence = if modifier == 1 {
        format!("\x1b[{number}~")
    } else {
        format!("\x1b[{number};{modifier}~")
    };
    Some(sequence.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(key: NamedKey, mods: ModifiersState, mode: TermMode) -> Option<Vec<u8>> {
        encode_named(key, mods, mode)
    }

    const NONE: ModifiersState = ModifiersState::empty();

    #[test]
    fn paste_encoding() {
        assert_eq!(paste("ls\r\npwd\n", false), b"ls\rpwd\r");
        assert_eq!(paste("ls\npwd", true), b"\x1b[200~ls\npwd\x1b[201~");
        // An embedded end-of-paste marker cannot break out of the bracket.
        assert_eq!(paste("a\x1b[201~b", true), b"\x1b[200~a[201~b\x1b[201~");
    }

    #[test]
    fn ctrl_letters() {
        assert_eq!(ctrl_byte('c'), Some(0x03));
        assert_eq!(ctrl_byte('D'), Some(0x04));
        assert_eq!(ctrl_byte('['), Some(0x1b));
        assert_eq!(ctrl_byte(' '), Some(0x00));
        assert_eq!(ctrl_byte('1'), None);
    }

    #[test]
    fn basic_keys() {
        let mode = TermMode::empty();
        assert_eq!(named(NamedKey::Enter, NONE, mode).unwrap(), b"\r");
        assert_eq!(named(NamedKey::Backspace, NONE, mode).unwrap(), b"\x7f");
        assert_eq!(named(NamedKey::Tab, NONE, mode).unwrap(), b"\t");
        assert_eq!(
            named(NamedKey::Tab, ModifiersState::SHIFT, mode).unwrap(),
            b"\x1b[Z"
        );
        assert_eq!(
            named(NamedKey::Space, ModifiersState::CONTROL, mode).unwrap(),
            b"\x00"
        );
        assert_eq!(
            named(NamedKey::Backspace, ModifiersState::ALT, mode).unwrap(),
            b"\x1b\x7f"
        );
        assert_eq!(named(NamedKey::CapsLock, NONE, mode), None);
    }

    #[test]
    fn arrows_follow_cursor_key_mode() {
        assert_eq!(
            named(NamedKey::ArrowUp, NONE, TermMode::empty()).unwrap(),
            b"\x1b[A"
        );
        assert_eq!(
            named(NamedKey::ArrowUp, NONE, TermMode::APP_CURSOR).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            named(NamedKey::End, NONE, TermMode::empty()).unwrap(),
            b"\x1b[F"
        );
    }

    #[test]
    fn modifiers_use_xterm_parameters() {
        let mode = TermMode::APP_CURSOR;
        assert_eq!(
            named(NamedKey::ArrowLeft, ModifiersState::SHIFT, mode).unwrap(),
            b"\x1b[1;2D"
        );
        assert_eq!(
            named(NamedKey::ArrowLeft, ModifiersState::CONTROL, mode).unwrap(),
            b"\x1b[1;5D"
        );
        assert_eq!(
            named(NamedKey::Delete, ModifiersState::CONTROL, mode).unwrap(),
            b"\x1b[3;5~"
        );
        assert_eq!(
            named(NamedKey::F5, ModifiersState::SHIFT, mode).unwrap(),
            b"\x1b[15;2~"
        );
    }

    #[test]
    fn function_and_editing_keys() {
        let mode = TermMode::empty();
        assert_eq!(named(NamedKey::F1, NONE, mode).unwrap(), b"\x1bOP");
        assert_eq!(named(NamedKey::F12, NONE, mode).unwrap(), b"\x1b[24~");
        assert_eq!(named(NamedKey::PageUp, NONE, mode).unwrap(), b"\x1b[5~");
        assert_eq!(named(NamedKey::Delete, NONE, mode).unwrap(), b"\x1b[3~");
    }
}
