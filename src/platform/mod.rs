//! OS-specific defaults. Keep every `cfg(target_os)` branch in this module.

#[cfg(target_os = "macos")]
mod macos_menu;

use std::path::{Path, PathBuf};

use alacritty_terminal::tty::Pty;
use winit::event_loop::EventLoopBuilder;
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowAttributes};

use crate::action::Action;
use crate::app::UserEvent;
use crate::pane::tree::Direction;

#[cfg(target_os = "macos")]
pub use macos_menu::Menu;

/// The menu bar. Only macOS has one that belongs to the app rather than to a
/// window; elsewhere there is none.
#[cfg(not(target_os = "macos"))]
pub struct Menu;

#[cfg(not(target_os = "macos"))]
impl Menu {
    pub fn install(
        _proxy: winit::event_loop::EventLoopProxy<UserEvent>,
        _keybinds: &crate::keybind::Keybinds,
    ) -> Option<Self> {
        None
    }
}

/// Settings of the event loop for this OS.
pub fn configure_event_loop(builder: &mut EventLoopBuilder<UserEvent>) {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        // Outside an app bundle, AppKit names the application menu after the
        // process, which is the executable `termi`; it reads the name when
        // the application object is created, below.
        objc2_foundation::NSProcessInfo::processInfo()
            .setProcessName(&objc2_foundation::NSString::from_str(macos_menu::APP_NAME));
        // The menu bar is Termi's own (`Menu`), not winit's default one.
        builder.with_default_menu(false);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = builder;
}

/// Font families to try in order when the config does not name one.
/// An empty list leaves the choice to the system's generic monospace family.
#[cfg(target_os = "macos")]
pub const DEFAULT_FONTS: &[&str] = &["SF Mono", "Menlo"];
#[cfg(target_os = "windows")]
pub const DEFAULT_FONTS: &[&str] = &["Cascadia Mono", "Consolas"];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const DEFAULT_FONTS: &[&str] = &[];

/// Built-in key bindings: Cmd on macOS, Ctrl+Shift elsewhere, so that the shell's
/// own Ctrl keys are never taken. Tabs and panes also answer to the other keys
/// that most terminals share, so that nobody has to relearn them. The first
/// binding of an action is the one menus and the palette show.
#[cfg(target_os = "macos")]
pub const DEFAULT_KEYBINDS: &[(&str, Action)] = &[
    ("cmd+c", Action::Copy),
    ("cmd+v", Action::Paste),
    ("cmd+a", Action::SelectAll),
    ("cmd+=", Action::FontSizeUp),
    ("cmd++", Action::FontSizeUp),
    ("cmd+-", Action::FontSizeDown),
    ("cmd+0", Action::FontSizeReset),
    ("shift+pageup", Action::ScrollPageUp),
    ("shift+pagedown", Action::ScrollPageDown),
    ("cmd+d", Action::SplitRight),
    ("cmd+shift+d", Action::SplitDown),
    ("cmd+alt+left", Action::FocusPane(Direction::Left)),
    ("cmd+alt+right", Action::FocusPane(Direction::Right)),
    ("cmd+alt+up", Action::FocusPane(Direction::Up)),
    ("cmd+alt+down", Action::FocusPane(Direction::Down)),
    ("cmd+]", Action::FocusNextPane),
    ("cmd+[", Action::FocusPreviousPane),
    ("cmd+ctrl+left", Action::ResizePane(Direction::Left)),
    ("cmd+ctrl+right", Action::ResizePane(Direction::Right)),
    ("cmd+ctrl+up", Action::ResizePane(Direction::Up)),
    ("cmd+ctrl+down", Action::ResizePane(Direction::Down)),
    ("cmd+shift+enter", Action::ToggleZoom),
    ("cmd+w", Action::ClosePane),
    ("cmd+t", Action::NewTab),
    ("cmd+shift+]", Action::NextTab),
    ("cmd+shift+[", Action::PreviousTab),
    ("ctrl+tab", Action::NextTab),
    ("ctrl+shift+tab", Action::PreviousTab),
    ("cmd+1", Action::SelectTab(0)),
    ("cmd+2", Action::SelectTab(1)),
    ("cmd+3", Action::SelectTab(2)),
    ("cmd+4", Action::SelectTab(3)),
    ("cmd+5", Action::SelectTab(4)),
    ("cmd+6", Action::SelectTab(5)),
    ("cmd+7", Action::SelectTab(6)),
    ("cmd+8", Action::SelectTab(7)),
    ("cmd+9", Action::LastTab),
    ("cmd+n", Action::NewWindow),
    ("cmd+f", Action::Search),
    ("cmd+shift+p", Action::CommandPalette),
    ("cmd+,", Action::OpenConfig),
    ("cmd+q", Action::Quit),
];
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_KEYBINDS: &[(&str, Action)] = &[
    ("ctrl+shift+c", Action::Copy),
    ("ctrl+shift+v", Action::Paste),
    ("ctrl+shift+a", Action::SelectAll),
    ("ctrl+=", Action::FontSizeUp),
    ("ctrl++", Action::FontSizeUp),
    ("ctrl+-", Action::FontSizeDown),
    ("ctrl+0", Action::FontSizeReset),
    ("shift+pageup", Action::ScrollPageUp),
    ("shift+pagedown", Action::ScrollPageDown),
    ("ctrl+shift+d", Action::SplitRight),
    ("ctrl+shift+e", Action::SplitDown),
    ("ctrl+alt+left", Action::FocusPane(Direction::Left)),
    ("ctrl+alt+right", Action::FocusPane(Direction::Right)),
    ("ctrl+alt+up", Action::FocusPane(Direction::Up)),
    ("ctrl+alt+down", Action::FocusPane(Direction::Down)),
    ("ctrl+shift+]", Action::FocusNextPane),
    ("ctrl+shift+[", Action::FocusPreviousPane),
    ("ctrl+shift+alt+left", Action::ResizePane(Direction::Left)),
    ("ctrl+shift+alt+right", Action::ResizePane(Direction::Right)),
    ("ctrl+shift+alt+up", Action::ResizePane(Direction::Up)),
    ("ctrl+shift+alt+down", Action::ResizePane(Direction::Down)),
    ("ctrl+shift+enter", Action::ToggleZoom),
    ("ctrl+shift+w", Action::ClosePane),
    ("ctrl+shift+t", Action::NewTab),
    ("ctrl+tab", Action::NextTab),
    ("ctrl+shift+tab", Action::PreviousTab),
    ("ctrl+pagedown", Action::NextTab),
    ("ctrl+pageup", Action::PreviousTab),
    ("alt+1", Action::SelectTab(0)),
    ("alt+2", Action::SelectTab(1)),
    ("alt+3", Action::SelectTab(2)),
    ("alt+4", Action::SelectTab(3)),
    ("alt+5", Action::SelectTab(4)),
    ("alt+6", Action::SelectTab(5)),
    ("alt+7", Action::SelectTab(6)),
    ("alt+8", Action::SelectTab(7)),
    ("alt+9", Action::LastTab),
    ("ctrl+shift+n", Action::NewWindow),
    ("ctrl+shift+f", Action::Search),
    ("ctrl+shift+p", Action::CommandPalette),
    ("ctrl+,", Action::OpenConfig),
    ("ctrl+shift+q", Action::Quit),
];

/// Whether shortcuts are written with the symbols of the Mac keyboard (`⌘⇧D`)
/// instead of key names (`Ctrl+Shift+D`).
pub const SHORTCUT_SYMBOLS: bool = cfg!(target_os = "macos");

/// Whether the modifier that turns a click on a URL into "open it" is held:
/// Cmd on macOS, Ctrl elsewhere.
pub fn link_modifier(modifiers: ModifiersState) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.super_key()
    } else {
        modifiers.control_key()
    }
}

/// Whether the modifier that makes dragging select a rectangle is held: Alt,
/// which is Option on macOS.
pub fn block_selection_modifier(modifiers: ModifiersState) -> bool {
    modifiers.alt_key()
}

/// Whether a click with the left button and Ctrl held stands for a right click,
/// as it does on macOS.
pub const CTRL_CLICK_IS_RIGHT_CLICK: bool = cfg!(target_os = "macos");

/// Whether the OS has a primary selection: selected text that a middle click
/// pastes, apart from the clipboard. X11 and Wayland have one.
pub const HAS_PRIMARY_SELECTION: bool = cfg!(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "android",
        target_os = "emscripten"
    ))
));

/// The text in the primary selection.
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
))]
pub fn primary_selection(clipboard: &mut arboard::Clipboard) -> Result<String, arboard::Error> {
    use arboard::{GetExtLinux, LinuxClipboardKind};
    clipboard
        .get()
        .clipboard(LinuxClipboardKind::Primary)
        .text()
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
)))]
pub fn primary_selection(_clipboard: &mut arboard::Clipboard) -> Result<String, arboard::Error> {
    Err(arboard::Error::ClipboardNotSupported)
}

/// Put text in the primary selection.
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
))]
pub fn set_primary_selection(
    clipboard: &mut arboard::Clipboard,
    text: String,
) -> Result<(), arboard::Error> {
    use arboard::{LinuxClipboardKind, SetExtLinux};
    clipboard
        .set()
        .clipboard(LinuxClipboardKind::Primary)
        .text(text)
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
)))]
pub fn set_primary_selection(
    _clipboard: &mut arboard::Clipboard,
    _text: String,
) -> Result<(), arboard::Error> {
    Err(arboard::Error::ClipboardNotSupported)
}

/// Whether the tab bar takes the place of the window's title bar.
pub const TAB_BAR_IS_TITLE_BAR: bool = cfg!(target_os = "macos");

/// Where the first tab starts, in logical pixels from the window's left edge.
pub fn tab_bar_leading(fullscreen: bool) -> f32 {
    // The window buttons of macOS end 69 px from the edge, and the tabs start
    // 16 px after them. A full-screen window has no buttons.
    if TAB_BAR_IS_TITLE_BAR && !fullscreen {
        85.0
    } else {
        12.0
    }
}

/// Adjust the attributes of a new window for this OS.
#[cfg(target_os = "macos")]
pub fn window_attributes(attributes: WindowAttributes) -> WindowAttributes {
    use winit::platform::macos::WindowAttributesExtMacOS;

    // The content covers the title bar, so the tabs can be drawn next to the
    // window buttons.
    attributes
        .with_titlebar_transparent(true)
        .with_fullsize_content_view(true)
        .with_title_hidden(true)
}

#[cfg(not(target_os = "macos"))]
pub fn window_attributes(attributes: WindowAttributes) -> WindowAttributes {
    attributes
}

/// Make clicks in the title bar area reach the window like any other click.
///
/// AppKit moves the window itself when the mouse goes down over a view in the
/// title bar area that answers `mouseDownCanMoveWindow` with YES, which is what
/// winit's view inherits. Answering NO lets the tabs up there be clicked; empty
/// parts of the tab bar then move the window through `Window::drag_window`.
#[cfg(target_os = "macos")]
pub fn take_title_bar_clicks(window: &Window) {
    use objc2::ffi::{class_addMethod, object_getClass};
    use objc2::runtime::{AnyObject, Bool, Imp, Sel};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    extern "C-unwind" fn can_move_window(_view: *mut AnyObject, _selector: Sel) -> Bool {
        Bool::NO
    }

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view: *const AnyObject = handle.ns_view.as_ptr().cast();
    // `BOOL` is a C `bool` on Apple Silicon and a `signed char` on Intel.
    let types = if cfg!(target_arch = "aarch64") {
        c"B@:"
    } else {
        c"c@:"
    };
    // SAFETY: `view` is the live NSView of `window`, so it has a class. The
    // function has the signature Objective-C calls a `BOOL` getter with (the
    // receiver and the selector), which is all the transmute to the untyped
    // `Imp` erases, and `types` describes that signature in a NUL-terminated
    // string. Adding a method that the class already has (a second window)
    // changes nothing.
    unsafe {
        let class = object_getClass(view).cast_mut();
        let imp: Imp = std::mem::transmute(
            can_move_window as extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool,
        );
        class_addMethod(
            class,
            objc2::sel!(mouseDownCanMoveWindow),
            imp,
            types.as_ptr(),
        );
    }
}

#[cfg(not(target_os = "macos"))]
pub fn take_title_bar_clicks(_window: &Window) {}

/// Whether Alt + a character sends an ESC prefix (Meta). On macOS, Option
/// composes characters (å, ∂, ...) instead, unless the user asks for Meta
/// (`option_as_meta`).
pub fn alt_is_meta(option_as_meta: bool) -> bool {
    option_as_meta || !cfg!(target_os = "macos")
}

/// Stop Option from composing characters while it stands for Meta, so that the
/// key reports the character it would type without Option.
#[cfg(target_os = "macos")]
pub fn set_option_as_meta(window: &Window, enabled: bool) {
    use winit::platform::macos::{OptionAsAlt, WindowExtMacOS};
    window.set_option_as_alt(if enabled {
        OptionAsAlt::Both
    } else {
        OptionAsAlt::None
    });
}

#[cfg(not(target_os = "macos"))]
pub fn set_option_as_meta(_window: &Window, _enabled: bool) {}

/// The directory that holds the settings directories of applications:
/// `$XDG_CONFIG_HOME` or `~/.config`, on Windows `%APPDATA%`.
#[cfg(not(target_os = "windows"))]
pub fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        // The specification says to ignore relative paths.
        .filter(|path| path.is_absolute())
        .or_else(|| Some(std::env::home_dir()?.join(".config")))
}

#[cfg(target_os = "windows")]
pub fn config_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The directory that holds what applications keep between runs:
/// `$XDG_STATE_HOME` or `~/.local/state`, on Windows `%LOCALAPPDATA%`.
#[cfg(not(target_os = "windows"))]
pub fn state_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(std::env::home_dir()?.join(".local").join("state")))
}

#[cfg(target_os = "windows")]
pub fn state_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Open a text file in the editor the OS uses for text.
pub fn open_text_file(path: &Path) -> std::io::Result<()> {
    // `open -t`: the default text editor, whatever opens `.toml` files otherwise
    // (often nothing).
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open")
        .arg("-t")
        .arg(path)
        .status()
        .and_then(|status| match status.success() {
            true => Ok(()),
            false => Err(std::io::Error::other(format!("open: {status}"))),
        });
    #[cfg(target_os = "windows")]
    let opened = open::that(path).or_else(|_| open::with(path, "notepad"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let opened = open::that(path);
    opened
}

/// Whether Alt + Left/Right moves by word (ESC b / ESC f), as macOS users expect,
/// instead of sending the xterm modifier sequence.
pub const ALT_ARROWS_MOVE_BY_WORD: bool = cfg!(target_os = "macos");

/// Arguments that make `shell` behave as a login shell when the user names one explicitly.
/// The default shell is started as a login shell by `alacritty_terminal` itself.
pub fn login_shell_args() -> Vec<String> {
    if cfg!(unix) {
        vec!["-l".to_owned()]
    } else {
        Vec::new()
    }
}

/// The process in the foreground of a pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foreground {
    /// Name of the program.
    pub name: Option<String>,
    /// Its working directory.
    pub cwd: Option<PathBuf>,
    /// It is the pane's shell itself, not a program started from it.
    pub is_shell: bool,
}

/// Handle for asking the OS about the processes running in a pane's PTY.
pub struct PtyProcess {
    /// Our own descriptor for the PTY's controlling side.
    #[cfg(unix)]
    master: std::fs::File,
    #[cfg(unix)]
    shell: u32,
}

#[cfg(unix)]
impl PtyProcess {
    pub fn new(pty: &Pty) -> Option<Self> {
        let master = pty
            .file()
            .try_clone()
            .inspect_err(|err| log::warn!("cannot duplicate the PTY descriptor: {err}"))
            .ok()?;
        Some(Self {
            master,
            shell: pty.child().id(),
        })
    }

    /// What runs in the foreground of the PTY: the shell at a prompt, or the
    /// program it started.
    pub fn foreground(&self) -> Option<Foreground> {
        use std::os::fd::AsRawFd;

        // SAFETY: `tcgetpgrp` only reads terminal state through a descriptor that
        // stays open for as long as `self.master` lives.
        let group = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        let shell = self.shell as libc::pid_t;
        let pid = if group > 0 { group } else { shell };
        // macOS starts the shell through `login`, which stays as its parent.
        let is_shell = pid == shell
            || (process_parent(pid) == Some(shell)
                && process_name(shell).as_deref() == Some("login"));
        Some(Foreground {
            name: process_name(pid),
            // A program whose directory cannot be read is still in the shell's.
            cwd: process_cwd(pid)
                .or_else(|| process_cwd(shell))
                .filter(|path| path.is_dir()),
            is_shell,
        })
    }
}

#[cfg(not(unix))]
impl PtyProcess {
    pub fn new(_pty: &Pty) -> Option<Self> {
        None
    }

    pub fn foreground(&self) -> Option<Foreground> {
        None
    }
}

#[cfg(target_os = "linux")]
fn process_name(pid: libc::pid_t) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end().to_owned())
}

#[cfg(target_os = "macos")]
fn process_name(pid: libc::pid_t) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    // The path of the executable can be read for any process, unlike its name:
    // `login` belongs to root.
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `path` is a writable buffer of the size passed along; the call
    // writes at most that many bytes and returns how many.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    let path = path.get(..usize::try_from(length).ok()?)?;
    let name = Path::new(OsStr::from_bytes(path)).file_name()?;
    Some(name.to_string_lossy().into_owned())
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn process_name(_pid: libc::pid_t) -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn process_parent(pid: libc::pid_t) -> Option<libc::pid_t> {
    use std::mem::MaybeUninit;

    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a writable buffer of exactly `size` bytes; the call fills
    // it completely or reports a shorter length.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written != size {
        return None;
    }
    // SAFETY: the struct is plain data, zeroed above and then filled by the kernel.
    let info = unsafe { info.assume_init() };
    libc::pid_t::try_from(info.pbi_ppid).ok()
}

/// Only macOS puts a process between the PTY and the shell.
#[cfg(all(unix, not(target_os = "macos")))]
fn process_parent(_pid: libc::pid_t) -> Option<libc::pid_t> {
    None
}

#[cfg(target_os = "linux")]
fn process_cwd(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(target_os = "macos")]
fn process_cwd(pid: libc::pid_t) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::mem::MaybeUninit;
    use std::os::unix::ffi::OsStringExt;

    let mut info = MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    let size = size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: `info` is a writable buffer of exactly `size` bytes; the call fills
    // it completely or reports a shorter length.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written != size {
        return None;
    }
    // SAFETY: the struct is plain data, zeroed above and then filled by the kernel.
    let info = unsafe { info.assume_init() };
    // A NUL-terminated path in a fixed-size buffer.
    let path: Vec<u8> = info
        .pvi_cdir
        .vip_path
        .as_flattened()
        .iter()
        .take_while(|&&byte| byte != 0)
        .map(|&byte| byte as u8)
        .collect();
    (!path.is_empty()).then(|| PathBuf::from(OsString::from_vec(path)))
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn process_cwd(_pid: libc::pid_t) -> Option<PathBuf> {
    None
}
