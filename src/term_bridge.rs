//! Boundary with `alacritty_terminal`: forwards terminal events to the UI thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use alacritty_terminal::event::{Event as TermEvent, EventListener};
use winit::event_loop::EventLoopProxy;
use winit::window::WindowId;

use crate::app::UserEvent;
use crate::pane::PaneId;

/// Handed to `Term` and the PTY thread; turns their events into winit user events.
#[derive(Clone)]
pub struct EventProxy {
    proxy: EventLoopProxy<UserEvent>,
    window: WindowId,
    pane: PaneId,
    /// Set while a wakeup is queued and not yet drawn, so a flood of PTY output
    /// results in one redraw request instead of one per read.
    dirty: Arc<AtomicBool>,
}

impl EventProxy {
    pub fn new(proxy: EventLoopProxy<UserEvent>, window: WindowId, pane: PaneId) -> Self {
        Self {
            proxy,
            window,
            pane,
            dirty: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Call right before reading the terminal state for a frame. Output arriving
    /// after this point queues a new wakeup.
    pub fn begin_frame(&self) {
        self.dirty.store(false, Ordering::Release);
    }
}

impl EventListener for EventProxy {
    fn send_event(&self, event: TermEvent) {
        let event = match event {
            TermEvent::Wakeup => {
                if self.dirty.swap(true, Ordering::AcqRel) {
                    return;
                }
                UserEvent::Wakeup(self.window, self.pane)
            }
            // Not used yet; dropping them here keeps the UI thread asleep.
            TermEvent::MouseCursorDirty | TermEvent::CursorBlinkingChange => return,
            other => UserEvent::Term(self.window, self.pane, other),
        };
        // Fails only when the event loop is gone, i.e. while quitting.
        let _ = self.proxy.send_event(event);
    }
}
