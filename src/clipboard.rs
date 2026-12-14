//! System clipboard access.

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
}
