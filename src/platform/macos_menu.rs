//! The menu bar of macOS: the usual menus of a Mac app, with Termi's actions
//! and the shortcuts bound to them.
//!
//! A shortcut shown in a menu is handled by AppKit before the key press reaches
//! the window, so those actions arrive as `UserEvent::Menu` instead of keys.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem};
use objc2_foundation::{NSData, NSString};
use winit::event_loop::EventLoopProxy;
use winit::keyboard::{ModifiersState, NamedKey};

use crate::action::Action;
use crate::app::UserEvent;
use crate::keybind::{BindKey, Chord, Keybinds};
use crate::pane::tree::Direction;

pub const APP_NAME: &str = "Termi";
const REPOSITORY: &str = "https://github.com/dongri/termi";
/// The Dock icon, set at launch so that it also shows outside an app bundle.
const ICON: &[u8] = include_bytes!("../../assets/icon.png");

struct Ivars {
    proxy: EventLoopProxy<UserEvent>,
    /// The action of each menu item, by the item's tag.
    actions: RefCell<Vec<Action>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Target` has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "TermiMenuTarget"]
    #[ivars = Ivars]
    struct Target;

    impl Target {
        #[unsafe(method(perform:))]
        fn perform(&self, sender: Option<&NSMenuItem>) {
            let Some(tag) = sender.and_then(|item| usize::try_from(item.tag()).ok()) else {
                return;
            };
            if let Some(&action) = self.ivars().actions.borrow().get(tag) {
                // Fails only once the app is shutting down.
                let _ = self.ivars().proxy.send_event(UserEvent::Menu(action));
            }
        }

        #[unsafe(method(openRepository:))]
        fn open_repository(&self, _sender: Option<&NSMenuItem>) {
            if let Err(err) = open::that_detached(REPOSITORY) {
                log::warn!("cannot open {REPOSITORY}: {err}");
            }
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, proxy: EventLoopProxy<UserEvent>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            proxy,
            actions: RefCell::new(Vec::new()),
        });
        // SAFETY: `init` of NSObject takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }
}

/// The installed menu bar. Menu items only hold a weak reference to their
/// target, so this keeps it alive.
pub struct Menu {
    _target: Retained<Target>,
}

impl Menu {
    /// Build the menu bar and make it the app's.
    pub fn install(proxy: EventLoopProxy<UserEvent>, keybinds: &Keybinds) -> Option<Self> {
        let Some(mtm) = MainThreadMarker::new() else {
            log::warn!("the menu bar can only be built on the main thread");
            return None;
        };
        let target = Target::new(mtm, proxy);
        let app = NSApplication::sharedApplication(mtm);
        match NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(ICON)) {
            // SAFETY: a decoded image, kept alive by the application.
            Some(icon) => unsafe { app.setApplicationIconImage(Some(&icon)) },
            None => log::warn!("the Dock icon cannot be decoded"),
        }
        let bar = Builder {
            mtm,
            menu: NSMenu::new(mtm),
            target: &target,
            keybinds,
        };

        // Named once the bar is in place, see below.
        let app_menu = bar.submenu("", |menu| {
            menu.standard(
                &format!("About {APP_NAME}"),
                sel!(orderFrontStandardAboutPanel:),
                "",
                NSEventModifierFlags::empty(),
            );
            menu.separator();
            menu.action("Settings…", Action::OpenConfig);
            menu.action("Default Settings", Action::OpenDefaultConfig);
            menu.separator();
            let services = menu.submenu("Services", |_| {});
            app.setServicesMenu(Some(&services));
            menu.separator();
            menu.standard(
                &format!("Hide {APP_NAME}"),
                sel!(hide:),
                "h",
                NSEventModifierFlags::Command,
            );
            menu.standard(
                "Hide Others",
                sel!(hideOtherApplications:),
                "h",
                NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            );
            menu.standard(
                "Show All",
                sel!(unhideAllApplications:),
                "",
                NSEventModifierFlags::empty(),
            );
            menu.separator();
            // Termi's own, so that it can ask first while programs run.
            menu.action(&format!("Quit {APP_NAME}"), Action::Quit);
        });

        bar.submenu("File", |menu| {
            menu.action("New Window", Action::NewWindow);
            menu.action("New Tab", Action::NewTab);
            menu.separator();
            menu.action("Split Right", Action::SplitRight);
            menu.action("Split Down", Action::SplitDown);
            menu.separator();
            menu.action("Close", Action::ClosePane);
            menu.standard(
                "Close Window",
                sel!(performClose:),
                "w",
                NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            );
        });

        bar.submenu("Edit", |menu| {
            menu.action("Copy", Action::Copy);
            menu.action("Paste", Action::Paste);
            menu.action("Select All", Action::SelectAll);
            menu.separator();
            menu.action("Find", Action::Search);
            menu.separator();
            menu.action("Clear Scrollback", Action::ClearScrollback);
        });

        bar.submenu("View", |menu| {
            menu.action("Command Palette", Action::CommandPalette);
            menu.separator();
            menu.action("Increase Font Size", Action::FontSizeUp);
            menu.action("Decrease Font Size", Action::FontSizeDown);
            menu.action("Reset Font Size", Action::FontSizeReset);
            menu.separator();
            menu.standard(
                "Toggle Full Screen",
                sel!(toggleFullScreen:),
                "f",
                NSEventModifierFlags::Command | NSEventModifierFlags::Control,
            );
        });

        let windows = bar.submenu("Window", |menu| {
            menu.standard(
                "Minimize",
                sel!(performMiniaturize:),
                "m",
                NSEventModifierFlags::Command,
            );
            menu.standard(
                "Zoom",
                sel!(performZoom:),
                "",
                NSEventModifierFlags::empty(),
            );
            menu.separator();
            menu.action("Previous Tab", Action::PreviousTab);
            menu.action("Next Tab", Action::NextTab);
            menu.submenu("Go to Tab", |menu| {
                for index in 0..NUMBERED_TABS {
                    menu.action(&format!("Tab {}", index + 1), Action::SelectTab(index));
                }
                menu.separator();
                menu.action("Last Tab", Action::LastTab);
            });
            menu.separator();
            menu.submenu("Focus Pane", |menu| {
                menu.action("Previous", Action::FocusPreviousPane);
                menu.action("Next", Action::FocusNextPane);
                menu.separator();
                for (title, direction) in DIRECTIONS {
                    menu.action(title, Action::FocusPane(direction));
                }
            });
            menu.submenu("Resize Pane", |menu| {
                for (title, direction) in DIRECTIONS {
                    menu.action(title, Action::ResizePane(direction));
                }
            });
            menu.action("Toggle Pane Zoom", Action::ToggleZoom);
            menu.separator();
            menu.standard(
                "Bring All to Front",
                sel!(arrangeInFront:),
                "",
                NSEventModifierFlags::empty(),
            );
        });
        // AppKit lists the open windows after these.
        app.setWindowsMenu(Some(&windows));

        let help = bar.submenu("Help", |menu| {
            menu.to_target(
                &format!("{APP_NAME} on GitHub"),
                sel!(openRepository:),
                "",
                NSEventModifierFlags::empty(),
            );
        });
        app.setHelpMenu(Some(&help));

        app.setMainMenu(Some(&bar.menu));
        // AppKit shows the process name for the application menu until its
        // title changes after the bar is in place; the same title again would
        // not count as a change.
        app_menu.setTitle(&NSString::from_str(APP_NAME));
        Some(Self { _target: target })
    }
}

/// The tabs the menu lists by number: those that have keys of their own by
/// default. The key after them goes to the last tab.
const NUMBERED_TABS: usize = 8;

const DIRECTIONS: [(&str, Direction); 4] = [
    ("Left", Direction::Left),
    ("Right", Direction::Right),
    ("Up", Direction::Up),
    ("Down", Direction::Down),
];

/// Adds items to one menu.
struct Builder<'a> {
    mtm: MainThreadMarker,
    menu: Retained<NSMenu>,
    target: &'a Target,
    keybinds: &'a Keybinds,
}

impl Builder<'_> {
    /// An item that runs one of Termi's actions, showing the keys bound to it.
    fn action(&self, title: &str, action: Action) {
        let (key, flags) = self.keybinds.chord(action).map_or(
            (String::new(), NSEventModifierFlags::empty()),
            key_equivalent,
        );
        let item = self.to_target(title, sel!(perform:), &key, flags);
        let mut actions = self.target.ivars().actions.borrow_mut();
        item.setTag(actions.len() as isize);
        actions.push(action);
    }

    /// An item the target handles itself.
    fn to_target(
        &self,
        title: &str,
        selector: Sel,
        key: &str,
        flags: NSEventModifierFlags,
    ) -> Retained<NSMenuItem> {
        let item = self.item(title, Some(selector), key, flags);
        // SAFETY: the target outlives the menu (see `Menu`) and has the method.
        unsafe { item.setTarget(Some(self.target)) };
        self.menu.addItem(&item);
        item
    }

    /// An item for an action AppKit provides, sent to whatever responds to it.
    fn standard(&self, title: &str, selector: Sel, key: &str, flags: NSEventModifierFlags) {
        self.menu
            .addItem(&self.item(title, Some(selector), key, flags));
    }

    fn separator(&self) {
        self.menu.addItem(&NSMenuItem::separatorItem(self.mtm));
    }

    fn submenu(&self, title: &str, fill: impl FnOnce(&Builder<'_>)) -> Retained<NSMenu> {
        let submenu = Builder {
            mtm: self.mtm,
            menu: NSMenu::new(self.mtm),
            target: self.target,
            keybinds: self.keybinds,
        };
        submenu.menu.setTitle(&NSString::from_str(title));
        fill(&submenu);
        let item = self.item(title, None, "", NSEventModifierFlags::empty());
        item.setSubmenu(Some(&submenu.menu));
        self.menu.addItem(&item);
        submenu.menu
    }

    fn item(
        &self,
        title: &str,
        selector: Option<Sel>,
        key: &str,
        flags: NSEventModifierFlags,
    ) -> Retained<NSMenuItem> {
        // SAFETY: every selector passed in names an existing method.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                self.mtm.alloc(),
                &NSString::from_str(title),
                selector,
                &NSString::from_str(key),
            )
        };
        item.setKeyEquivalentModifierMask(flags);
        item
    }
}

/// A chord as a menu item's key equivalent: the key's character (AppKit's
/// private-use characters for function keys) and the modifier flags.
fn key_equivalent(chord: Chord) -> (String, NSEventModifierFlags) {
    let key = match chord.key {
        BindKey::Char(ch) => ch,
        BindKey::Named(NamedKey::Enter) => '\r',
        BindKey::Named(NamedKey::Tab) => '\t',
        BindKey::Named(NamedKey::Space) => ' ',
        BindKey::Named(NamedKey::Backspace) => '\u{8}',
        BindKey::Named(NamedKey::Escape) => '\u{1b}',
        BindKey::Named(NamedKey::ArrowUp) => '\u{F700}',
        BindKey::Named(NamedKey::ArrowDown) => '\u{F701}',
        BindKey::Named(NamedKey::ArrowLeft) => '\u{F702}',
        BindKey::Named(NamedKey::ArrowRight) => '\u{F703}',
        BindKey::Named(NamedKey::Delete) => '\u{F728}',
        BindKey::Named(NamedKey::Home) => '\u{F729}',
        BindKey::Named(NamedKey::End) => '\u{F72B}',
        BindKey::Named(NamedKey::PageUp) => '\u{F72C}',
        BindKey::Named(NamedKey::PageDown) => '\u{F72D}',
        // `Chord::parse` produces no other keys; such an item has no shortcut.
        BindKey::Named(_) => return (String::new(), NSEventModifierFlags::empty()),
    };
    let flags = [
        (ModifiersState::SUPER, NSEventModifierFlags::Command),
        (ModifiersState::CONTROL, NSEventModifierFlags::Control),
        (ModifiersState::ALT, NSEventModifierFlags::Option),
        (ModifiersState::SHIFT, NSEventModifierFlags::Shift),
    ]
    .into_iter()
    .filter(|(modifier, _)| chord.mods.contains(*modifier))
    .fold(NSEventModifierFlags::empty(), |flags, (_, flag)| {
        flags | flag
    });
    (key.to_string(), flags)
}
