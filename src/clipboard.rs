//! System clipboard access.

use crate::platform;

/// Lazily opened clipboard. Kept for the lifetime of the window: on X11 the owner
/// of the clipboard has to stay alive to serve its contents.
#[derive(Default)]
pub struct Clipboard {
    inner: Option<arboard::Clipboard>,
}

impl Clipboard {
    fn with<R>(
        &mut self,
        operation: impl FnOnce(&mut arboard::Clipboard) -> Result<R, arboard::Error>,
    ) -> Option<R> {
        if self.inner.is_none() {
            self.inner = arboard::Clipboard::new()
                .inspect_err(|err| log::warn!("cannot open the clipboard: {err}"))
                .ok();
        }
        // An empty or non-text clipboard is reported as an error; it is not one.
        operation(self.inner.as_mut()?)
            .inspect_err(|err| log::debug!("clipboard: {err}"))
            .ok()
    }

    pub fn get(&mut self) -> Option<String> {
        self.with(|clipboard| clipboard.get_text())
    }

    pub fn set(&mut self, text: String) {
        self.with(|clipboard| clipboard.set_text(text));
    }

    /// The text in the primary selection, on an OS that has one.
    pub fn get_primary(&mut self) -> Option<String> {
        if !platform::HAS_PRIMARY_SELECTION {
            return None;
        }
        self.with(platform::primary_selection)
    }

    /// Put text in the primary selection, on an OS that has one.
    pub fn set_primary(&mut self, text: String) {
        if platform::HAS_PRIMARY_SELECTION {
            self.with(|clipboard| platform::set_primary_selection(clipboard, text));
        }
    }
}
