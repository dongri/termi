//! State of one window: its tabs, their panes and everything the user does to
//! them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use alacritty_terminal::event::Event as TermEvent;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{self, ClipboardType, TermMode};
use anyhow::{Context, Result, anyhow};
use unicode_width::UnicodeWidthStr;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, Position, Size};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{
    CursorIcon, Fullscreen, Theme as SystemTheme, Window as WinitWindow, WindowId,
};

use crate::action::Action;
use crate::app::UserEvent;
use crate::cli::{self, Command};
use crate::clipboard::Clipboard;
use crate::config::{self, Config, ThemeChoice};
use crate::input::ime::Preedit;
use crate::input::keyboard;
use crate::input::mouse::{self, GridPosition, Mouse};
use crate::input::url::{Link, UrlFinder};
use crate::keybind::Keybinds;
use crate::pane::tree::{Axis, Direction, Divider, LayoutMetrics, PaneTree};
use crate::pane::{Pane, PaneId, Rect};
use crate::platform;
use crate::render::{
    AtlasFull, ConfirmScene, Fonts, MenuRow, MenuScene, PaletteRow, PaletteScene, PaneScene,
    Presented, Renderer, SearchBarScene, TabBarScene, ToastScene,
};
use crate::session::{PaneState, TabState, WindowState};
use crate::status::{self, Hog, Work, WorkState};
use crate::tab::{
    self, DEFAULT_TITLE, Finished, Job, LOADER_DOTS, RepoCache, TAB_BAR_HEIGHT, TAB_BAR_LEADING,
    Tab, TabBar, TabBarMetrics, TabHit, TabItem,
};
use crate::term_bridge::EventProxy;
use crate::theme::{self, Theme};
use crate::ui::confirm::{Closing, Confirm, ConfirmHit, ConfirmLayout};
use crate::ui::menu::{self, ContextMenu, MenuLayout};
use crate::ui::palette::{Palette, PaletteHit, PaletteLayout};
use crate::ui::scrollbar::Scrollbar;
use crate::ui::search::{Search, SearchBar, SearchHit};
use crate::ui::toast::{Toast, ToastLayout};

/// Grid size of a new window.
const INITIAL_COLUMNS: f32 = 80.0;
const INITIAL_ROWS: f32 = 24.0;
/// How far a new window is placed from the one it was opened from (logical pixels).
const NEW_WINDOW_OFFSET: f32 = 24.0;
/// How much of a reopened window's tab bar has to be on a screen for it to
/// keep its place, so that it can be grabbed (logical pixels).
const MIN_VISIBLE_WIDTH: f32 = 100.0;
/// Lines scrolled per notch of a mouse wheel.
const WHEEL_LINES: f64 = 3.0;
/// How far a key press moves a divider, in cells.
const RESIZE_COLUMNS: f32 = 4.0;
const RESIZE_ROWS: f32 = 2.0;
/// A divider can be grabbed this far from the line on either side (logical pixels).
const DIVIDER_GRAB: f32 = 4.0;
/// How far the pointer moves along a pressed tab before it drags the tab
/// instead of clicking it (logical pixels).
const TAB_DRAG_THRESHOLD: f32 = 4.0;
/// Time between steps of the scrolling that a drag selecting text does while
/// the pointer is held beyond the pane's rows.
const DRAG_SCROLL_INTERVAL: Duration = Duration::from_millis(50);
/// Most lines one such step scrolls.
const DRAG_SCROLL_MAX: i32 = 20;
/// The rows this close to the pane's edge scroll too, for a pane at the edge
/// of the screen, where the pointer cannot go beyond it (logical pixels).
const DRAG_SCROLL_EDGE: f32 = 2.0;
/// Time the cursor stays on, and off, while blinking: one blink a second.
const BLINK_INTERVAL: Duration = Duration::from_millis(500);
/// Length of the visual bell flash.
const BELL_DURATION: Duration = Duration::from_millis(120);
/// Time each dot of a tab's loader stays lit.
const LOADER_INTERVAL: Duration = Duration::from_millis(300);
/// How long after output the tab titles are brought up to date. Programs start
/// and exit around their output, so this is when the foreground process is
/// looked up; the delay also bounds how often that happens, and keeps a
/// command that is over in a moment out of the title.
const TITLE_DELAY: Duration = Duration::from_millis(400);
/// How long after output (or a resize) the list of search matches is brought
/// up to date. The matches on screen are always current.
const SEARCH_DELAY: Duration = Duration::from_millis(100);

/// How a new window starts.
pub enum Opening {
    /// With one tab, running what the command line says, at `position` or
    /// where the OS puts it.
    New {
        position: Option<PhysicalPosition<i32>>,
        start: cli::Args,
    },
    /// As a window of the last session was.
    Restore(WindowState),
}

/// The top-left corner of a window's frame and the size of its content, in
/// logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    position: Option<(f64, f64)>,
    size: (f64, f64),
}

/// Something a window asks the app to do, because it concerns more than the
/// window itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Open another window.
    NewWindow,
    /// Open the settings file in an editor.
    OpenConfig,
    /// Open every setting at its default in an editor.
    OpenDefaultConfig,
    /// Quit, once it is known that no program is running anywhere, or the
    /// user said to anyway.
    Quit,
    /// Quit now: the user said yes.
    QuitNow,
}

/// A tab whose name is being typed in the tab bar.
struct Rename {
    index: usize,
    text: String,
    /// The whole text is selected, so the first thing typed replaces it.
    selected: bool,
}

impl Rename {
    /// Make room for typing: a selected text goes away first.
    fn take_selected(&mut self) {
        if self.selected {
            self.text.clear();
            self.selected = false;
        }
    }
}

/// A scrollbar's thumb being dragged.
struct ScrollDrag {
    pane: PaneId,
    /// How far below the thumb's top the pointer holds it.
    grab: f32,
}

/// The active tab being dragged along the bar to another place.
struct TabDrag {
    /// Where the pointer pressed, to tell a drag from a click.
    start_x: f32,
    /// How far from the tab's left edge the pointer holds it.
    grab: f32,
    /// How far the tab is drawn from its slot. `None` until the pointer has
    /// moved enough to be dragging.
    offset: Option<f32>,
}

/// The window appearance to ask the OS for: the theme's, or the system's own
/// for `auto`.
/// Blurring only matters while something shows through the window.
fn blur_behind(config: &Config) -> bool {
    config.blur && config.opacity < 1.0
}

fn system_theme(choice: ThemeChoice) -> Option<SystemTheme> {
    match choice {
        ThemeChoice::Auto => None,
        ThemeChoice::Dark => Some(SystemTheme::Dark),
        ThemeChoice::Light => Some(SystemTheme::Light),
    }
}

pub struct Window {
    winit: Arc<WinitWindow>,
    renderer: Renderer,
    proxy: EventLoopProxy<UserEvent>,
    config: Config,
    /// Never empty once the window is built.
    tabs: Vec<Tab>,
    /// Index of the tab being shown.
    active: usize,
    /// Where the tabs are in the tab bar, as of the last frame.
    bar: TabBar,
    /// What the pointer is over in the tab bar.
    bar_hover: Option<TabHit>,
    /// What in the tab bar was last clicked, and when, to tell double clicks.
    bar_click: Option<(Instant, TabHit)>,
    /// When to look up the tab titles again. `None` while nothing has changed.
    titles_due: Option<Instant>,
    home: Option<PathBuf>,
    repos: RepoCache,
    theme: Theme,
    keybinds: Keybinds,
    clipboard: Clipboard,
    modifiers: ModifiersState,
    /// The window has keyboard focus.
    focused: bool,
    /// When the window last got the keyboard focus.
    last_focused: Option<Instant>,
    /// Where the window is when it does not fill the screen.
    frame: Option<Frame>,
    /// The last tab was closed; the app should close the window.
    closing: bool,
    /// What the user asked for that the app has to do.
    request: Option<Request>,
    /// The notice under the tab bar, while it is shown.
    toast: Option<Toast>,
    /// The focused pane's cursor was shown in the last frame, so it should blink.
    cursor_blinks: bool,
    /// The blinking cursor is in its "on" phase.
    blink_on: bool,
    /// When the blink phase flips next. `None` while not blinking.
    blink_deadline: Option<Instant>,
    /// Which dot of the tab loader is lit, and when the next one takes over.
    /// `None` while no tab's shell is starting up.
    loader_phase: usize,
    loader_deadline: Option<Instant>,
    /// The command palette, while it is open. It has the keyboard, before the
    /// search bar.
    palette: Option<Palette>,
    /// Where the palette is, as of the last frame.
    palette_layout: Option<PaletteLayout>,
    /// The question asked before closing what a program runs in. It has the
    /// keyboard and the pointer to itself.
    confirm: Option<Confirm>,
    /// Where the question is, as of the last frame.
    confirm_layout: Option<ConfirmLayout>,
    /// The context menu, while it is open.
    menu: Option<ContextMenu>,
    /// Where the context menu is, as of the last frame.
    menu_layout: Option<MenuLayout>,
    /// The search in the focused pane, while its bar is open. Keys go to it.
    search: Option<Search>,
    /// Where the search bar is, as of the last frame.
    search_bar: Option<SearchBar>,
    /// When to list the search matches again. `None` while they are current.
    search_due: Option<Instant>,
    /// Text being composed by the input method, not yet sent to the shell.
    preedit: Option<Preedit>,
    /// Cursor rectangle last given to the input method.
    ime_area: Option<[f32; 4]>,
    mouse: Mouse,
    urls: UrlFinder,
    /// The URL under the pointer while the modifier that opens it is held,
    /// and the pane it is in.
    link: Option<(PaneId, Link)>,
    /// The pane a held mouse button was pressed in; it keeps receiving the drag.
    mouse_pane: Option<PaneId>,
    /// The divider being dragged.
    drag: Option<Divider>,
    tab_drag: Option<TabDrag>,
    /// The tab whose close button is held down; it closes on release only if
    /// the pointer is still on the button.
    close_pressed: Option<usize>,
    /// The tab being renamed. It has the keyboard, after the palette.
    rename: Option<Rename>,
    /// The scrollbars of the panes shown, as of the last frame.
    scrollbars: Vec<(PaneId, Scrollbar)>,
    /// The pane whose scrollbar the pointer is on.
    scroll_hover: Option<PaneId>,
    scroll_drag: Option<ScrollDrag>,
    /// When a drag selecting text scrolls its pane next. `None` while the
    /// pointer is within the pane's rows.
    drag_scroll_deadline: Option<Instant>,
    /// Title last given to the OS for the window.
    window_title: String,
    /// The name of the tab shown, as that title gives it.
    window_name: String,
    /// The window is out of sight: covered, minimized or on another desktop.
    occluded: bool,
    /// The process that keeps the CPU busy, as the app last heard.
    hog: Option<Hog>,
    /// Where the animations in the title are.
    title_frames: status::Frames,
    /// When the title moves on next. `None` while nothing in it moves.
    title_deadline: Option<Instant>,
    /// Pointer shape last set, to avoid redundant calls on every mouse move.
    cursor_icon: CursorIcon,
    /// Fraction of a line left over from smooth (trackpad) scrolling.
    scroll_remainder: f64,
}

impl Window {
    pub fn new(
        event_loop: &ActiveEventLoop,
        proxy: EventLoopProxy<UserEvent>,
        config: &Config,
        mut fonts: Fonts,
        opening: Opening,
    ) -> Result<Self> {
        // Size the window for the initial grid. The scale factor is only known for
        // sure once the window exists, so start from the primary monitor's.
        let scale = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next())
            .map_or(1.0, |monitor| monitor.scale_factor()) as f32;
        fonts.set_scale(scale);
        let metrics = fonts.metrics();
        let padding = 2.0 * (config.padding * scale).round();
        let size = PhysicalSize::new(
            (INITIAL_COLUMNS * metrics.width + padding) as u32,
            (INITIAL_ROWS * metrics.height + padding + TabBar::height(scale)) as u32,
        );

        // Hidden until the first frame is drawn, so the window never flashes white.
        // The OS's own title bar sits above the tab bar on every OS, so the
        // window looks and moves the same everywhere.
        let mut attributes = WinitWindow::default_attributes()
            .with_title(DEFAULT_TITLE)
            .with_inner_size(size)
            .with_theme(system_theme(config.theme))
            .with_transparent(config.opacity < 1.0)
            .with_blur(blur_behind(config))
            .with_visible(false);
        match &opening {
            Opening::New {
                position: Some(position),
                ..
            } => attributes = attributes.with_position(*position),
            Opening::New { position: None, .. } => (),
            Opening::Restore(state) => {
                let (size, position) = place(state, &screens(event_loop));
                if let Some(size) = size {
                    attributes = attributes.with_inner_size(size);
                }
                if let Some(position) = position {
                    attributes = attributes.with_position(position);
                }
            }
        }
        let winit = Arc::new(
            event_loop
                .create_window(attributes)
                .context("failed to create a window")?,
        );
        platform::set_option_as_meta(&winit, config.option_as_meta);
        platform::fill_title_bar(&winit, config.opacity < 1.0);

        let renderer = Renderer::new(
            winit.clone(),
            event_loop.owned_display_handle(),
            fonts,
            config.padding,
            config.opacity,
        )?;
        let dark = winit.theme() != Some(SystemTheme::Light);
        let mut window = Self {
            winit,
            renderer,
            proxy,
            config: config.clone(),
            tabs: Vec::new(),
            active: 0,
            bar: TabBar::default(),
            bar_hover: None,
            bar_click: None,
            titles_due: None,
            home: std::env::home_dir(),
            repos: RepoCache::default(),
            theme: theme::choose(config, dark),
            keybinds: Keybinds::new(&config.keybinds),
            clipboard: Clipboard::default(),
            modifiers: ModifiersState::empty(),
            // The window is still hidden; `Focused` arrives once it is shown.
            focused: false,
            last_focused: None,
            frame: None,
            closing: false,
            request: None,
            toast: None,
            cursor_blinks: false,
            blink_on: true,
            blink_deadline: None,
            loader_phase: 0,
            loader_deadline: None,
            palette: None,
            palette_layout: None,
            confirm: None,
            confirm_layout: None,
            menu: None,
            menu_layout: None,
            search: None,
            search_bar: None,
            search_due: None,
            preedit: None,
            ime_area: None,
            mouse: Mouse::default(),
            urls: UrlFinder::default(),
            link: None,
            mouse_pane: None,
            drag: None,
            tab_drag: None,
            close_pressed: None,
            rename: None,
            scrollbars: Vec::new(),
            scroll_hover: None,
            scroll_drag: None,
            drag_scroll_deadline: None,
            window_title: DEFAULT_TITLE.to_owned(),
            window_name: DEFAULT_TITLE.to_owned(),
            occluded: false,
            hog: None,
            title_frames: status::Frames::default(),
            title_deadline: None,
            cursor_icon: CursorIcon::Default,
            scroll_remainder: 0.0,
        };
        let fullscreen = match opening {
            Opening::New { start, .. } => {
                window.open_tab(start.working_directory, start.command.as_ref())?;
                false
            }
            Opening::Restore(state) => {
                let fullscreen = state.fullscreen;
                window.restore_tabs(state);
                fullscreen
            }
        };
        if window.tabs.is_empty() {
            window.open_tab(None, None)?;
        }
        window.note_frame();
        window.refresh_titles();
        window.relayout();
        window.winit.set_ime_allowed(true);
        window.redraw();
        window.winit.set_visible(true);
        if fullscreen {
            window
                .winit
                .set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        Ok(window)
    }

    /// Open the tabs of a saved window, showing the one that was shown. A tab
    /// whose shells do not start is left out.
    fn restore_tabs(&mut self, state: WindowState) {
        let mut active = 0;
        for (index, saved) in state.tabs.into_iter().enumerate() {
            match self.restore_tab(saved) {
                Ok(tab) => {
                    // The tab that was shown, or the closest one before it.
                    if index <= state.active {
                        active = self.tabs.len();
                    }
                    self.tabs.push(tab);
                }
                Err(err) => log::error!("failed to reopen a tab: {err:#}"),
            }
        }
        self.active = active;
    }

    /// Start a shell in each pane of a saved tab, in the directory it was in
    /// (the home directory if that is gone). A pane whose shell does not
    /// start is left out.
    fn restore_tab(&self, saved: TabState) -> Result<Tab> {
        let mut saved_panes = Vec::new();
        let shape = saved.panes.map(&mut |pane: PaneState| {
            let id = PaneId::next();
            saved_panes.push((id, pane));
            id
        });
        let mut tree = PaneTree::from_shape(shape);
        let focus = tree.panes().get(saved.focus).copied();
        let bounds = self.content_rect();
        let layout = tree.layout(bounds, &self.layout_metrics());
        let mut panes = HashMap::new();
        for (id, pane) in saved_panes {
            let rect = layout.rect(id).unwrap_or(bounds);
            let cwd = pane.cwd.filter(|cwd| cwd.is_dir());
            match self.spawn_pane(id, rect, cwd, None) {
                Ok(pane) => {
                    panes.insert(id, pane);
                }
                Err(err) => {
                    // The last pane left takes the tab along.
                    if !tree.remove(id) {
                        return Err(err);
                    }
                    log::error!("failed to reopen a pane: {err:#}");
                }
            }
        }
        if let Some(focus) = focus {
            tree.set_focus(focus);
        }
        if saved.zoomed {
            tree.toggle_zoom();
        }
        let mut tab = Tab::with_panes(tree, panes);
        tab.custom_title = saved.name;
        Ok(tab)
    }

    /// What the window is saved as, to be opened again next time.
    pub fn state(&self) -> WindowState {
        let fullscreen = self.winit.fullscreen().is_some();
        let frame = if fullscreen {
            self.frame
        } else {
            Some(self.current_frame())
        };
        let tabs = self
            .tabs
            .iter()
            .map(|tab| {
                let focus = tab.tree.focus();
                TabState {
                    name: tab.custom_title.clone(),
                    panes: tab.tree.shape().map(&mut |id| PaneState {
                        cwd: tab.panes.get(&id).and_then(Pane::cwd),
                    }),
                    focus: tab
                        .tree
                        .panes()
                        .iter()
                        .position(|&id| id == focus)
                        .unwrap_or(0),
                    zoomed: tab.tree.is_zoomed(),
                }
            })
            .collect();
        WindowState {
            position: frame.and_then(|frame| frame.position),
            size: frame.map(|frame| frame.size),
            fullscreen,
            tabs,
            active: self.active,
        }
    }

    fn current_frame(&self) -> Frame {
        let scale = self.winit.scale_factor();
        let position = self.winit.outer_position().ok().map(|position| {
            let position = position.to_logical::<f64>(scale);
            (position.x, position.y)
        });
        let size = self.winit.inner_size().to_logical::<f64>(scale);
        Frame {
            position,
            size: (size.width, size.height),
        }
    }

    /// Remember where the window is, unless it fills the screen: that is
    /// where it goes back to.
    fn note_frame(&mut self) {
        if self.winit.fullscreen().is_none() {
            self.frame = Some(self.current_frame());
        }
    }

    /// When the window last got the keyboard focus. `None` if never.
    pub fn last_focused(&self) -> Option<Instant> {
        self.last_focused
    }

    pub fn id(&self) -> WindowId {
        self.winit.id()
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Whether the last tab is gone and the window should be closed.
    pub fn should_close(&self) -> bool {
        self.closing
    }

    /// What the user asked the app for since the last call.
    pub fn take_request(&mut self) -> Option<Request> {
        self.request.take()
    }

    /// Show a one-line notice under the tab bar for a few seconds.
    pub fn notify(&mut self, text: String) {
        self.toast = Some(Toast::new(text, Instant::now()));
        self.winit.request_redraw();
    }

    /// What is wrong with the font the settings ask for, if anything.
    pub fn font_problem(&self) -> Option<String> {
        let font = &self.config.font;
        (!font.is_empty() && !self.renderer.fonts().has_family(font))
            .then(|| format!("font: \"{font}\" is not installed"))
    }

    /// Take over changed settings. Everything follows at once, except the
    /// shell, which only new panes start.
    pub fn apply_config(&mut self, config: &Config) {
        let old = std::mem::replace(&mut self.config, config.clone());
        self.keybinds = Keybinds::new(&config.keybinds);
        if config.option_as_meta != old.option_as_meta {
            platform::set_option_as_meta(&self.winit, config.option_as_meta);
        }
        if config.theme != old.theme {
            self.winit.set_theme(system_theme(config.theme));
        }
        // The theme carries the background colors of the settings too.
        self.update_theme();
        if config.opacity != old.opacity {
            self.winit.set_transparent(config.opacity < 1.0);
            platform::fill_title_bar(&self.winit, config.opacity < 1.0);
            self.renderer.set_opacity(config.opacity);
        }
        if blur_behind(config) != blur_behind(&old) {
            self.winit.set_blur(blur_behind(config));
        }
        if config.title_status != old.title_status {
            // What was seen while it was off is not known.
            for tab in &mut self.tabs {
                tab.job = None;
                tab.finished = None;
            }
            self.refresh_titles();
        }
        if config.scrollback != old.scrollback {
            self.tabs
                .iter()
                .flat_map(|tab| tab.panes.values())
                .for_each(|pane| pane.apply_config(config));
        }
        if config.font != old.font || config.line_height != old.line_height {
            self.renderer.set_font(&config.font, config.line_height);
        }
        if config.font_size != old.font_size {
            // Otherwise the size the user zoomed to stays.
            self.renderer.set_font_size(config.font_size);
        }
        self.renderer.set_padding(config.padding);
        self.relayout();
    }

    /// The OS switched between its light and dark appearance.
    pub fn on_system_theme(&mut self) {
        self.update_theme();
    }

    /// Pick the theme the settings ask for; `auto` follows the OS.
    fn update_theme(&mut self) {
        let dark = self.winit.theme() != Some(SystemTheme::Light);
        self.theme = theme::choose(&self.config, dark);
        self.winit.request_redraw();
    }

    /// Fonts for a window opened from this one, at the configured size.
    pub fn fonts_for_new_window(&self) -> Fonts {
        let mut fonts = self.renderer.fonts().duplicate();
        fonts.set_font_size(self.config.font_size);
        fonts
    }

    /// Where a window opened from this one goes: a little down and to the right,
    /// so that it does not hide this one. `None` leaves it to the OS.
    pub fn position_for_new_window(&self) -> Option<PhysicalPosition<i32>> {
        let position = self.winit.outer_position().ok()?;
        let offset = (NEW_WINDOW_OFFSET * self.renderer.scale()).round() as i32;
        Some(PhysicalPosition::new(
            position.x + offset,
            position.y + offset,
        ))
    }

    /// Start a shell, or `command` in its place, in a new pane that will occupy
    /// `rect`, in the directory `cwd` (the home directory if `None`).
    fn spawn_pane(
        &self,
        id: PaneId,
        rect: Rect,
        cwd: Option<PathBuf>,
        command: Option<&Command>,
    ) -> Result<Pane> {
        let events = EventProxy::new(self.proxy.clone(), self.winit.id(), id);
        Pane::spawn(
            &self.config,
            events,
            self.renderer.pane_size(rect),
            self.winit.id().into(),
            cwd,
            command,
        )
    }

    fn layout_metrics(&self) -> LayoutMetrics {
        let metrics = self.renderer.metrics();
        LayoutMetrics {
            cell: [metrics.width, metrics.height],
            padding: self.renderer.padding_px(),
            divider: self.renderer.line_px(),
        }
    }

    /// The tab being shown.
    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    /// The pane that receives input.
    fn focus(&self) -> PaneId {
        self.tab().tree.focus()
    }

    /// Index of the tab a pane is in.
    fn tab_of(&self, pane: PaneId) -> Option<usize> {
        self.tabs
            .iter()
            .position(|tab| tab.panes.contains_key(&pane))
    }

    /// The part of the window below the tab bar, where the panes are.
    fn content_rect(&self) -> Rect {
        let surface = self.renderer.surface_rect();
        let bar = TabBar::height(self.renderer.scale()).min(surface.height);
        Rect::new(
            surface.x,
            surface.y + bar,
            surface.width,
            surface.height - bar,
        )
    }

    /// Recompute where the panes of the tab being shown are and resize their
    /// terminals to match. Call after anything that changes the window size, the
    /// cell size or the tree. Tabs in the background catch up when they are shown.
    fn relayout(&mut self) {
        let bounds = self.content_rect();
        let metrics = self.layout_metrics();
        let tab = &mut self.tabs[self.active];
        tab.layout = tab.tree.layout(bounds, &metrics);
        for (id, rect) in &tab.layout.panes {
            if let Some(pane) = tab.panes.get_mut(id) {
                pane.resize(self.renderer.pane_size(*rect));
            }
        }
        // Lines may have been rewrapped under the matches.
        self.schedule_search_refresh();
        self.winit.request_redraw();
    }

    /// Lay the tab bar out for the frame about to be drawn.
    fn update_bar(&mut self) {
        let now = Instant::now();
        let scale = self.renderer.scale();
        let metrics = TabBarMetrics {
            width: self.renderer.surface_rect().width,
            scale,
            leading: (TAB_BAR_LEADING * scale).round(),
            cell: self.renderer.ui_metrics().width,
        };
        // The last tab has keys of its own, shown where its number has none.
        let last = self.tabs.len().saturating_sub(1);
        let shortcuts: Vec<Option<String>> = (0..self.tabs.len())
            .map(|index| {
                self.keybinds
                    .shortcut(Action::SelectTab(index))
                    .or_else(|| {
                        (index == last)
                            .then(|| self.keybinds.shortcut(Action::LastTab))
                            .flatten()
                    })
            })
            .collect();
        let loading: Vec<bool> = self.tabs.iter_mut().map(|tab| tab.loading(now)).collect();
        self.bar = TabBar::layout(
            self.tabs
                .iter()
                .zip(&shortcuts)
                .zip(&loading)
                .map(|((tab, keys), &loading)| TabItem {
                    title: tab.title.as_str(),
                    detail: tab.detail.as_deref(),
                    marked: tab.activity,
                    keys: keys.as_deref(),
                    loading,
                }),
            &metrics,
        );
        // The tabs may have moved under a pointer that stayed where it was.
        if self.bar_hover.is_some() {
            let (x, y) = self.mouse.position;
            self.bar_hover = self.bar.hit(x as f32, y as f32);
        }
    }

    pub fn redraw(&mut self) {
        self.update_bar();
        if self.link.is_some() {
            // The text may have changed under the pointer.
            self.update_link();
        }
        let mut cursor_area = None;
        // If the glyph atlas fills up mid-frame, glyphs placed so far are invalid:
        // empty it and build the frame once more.
        for attempt in 0..2 {
            self.renderer.begin_frame();
            match self.draw_frame() {
                Ok(area) => {
                    cursor_area = area;
                    break;
                }
                Err(AtlasFull) if attempt == 0 => self.renderer.reset_atlas(),
                Err(AtlasFull) => log::warn!("glyph atlas is too small for this frame"),
            }
        }

        // Tell the input method where the cursor is, so its candidate window
        // opens next to the text being composed.
        if let Some([x, y, width, height]) = cursor_area
            && cursor_area != self.ime_area
        {
            self.ime_area = cursor_area;
            self.winit.set_ime_cursor_area(
                PhysicalPosition::new(x, y),
                PhysicalSize::new(width, height),
            );
        }
        log::trace!("redraw");
        self.winit.pre_present_notify();
        if let Presented::Retry = self.renderer.present(&self.theme) {
            self.winit.request_redraw();
        }
    }

    /// Add the tab bar, every visible pane and the overlays to the frame. Returns
    /// where text is being entered.
    fn draw_frame(&mut self) -> Result<Option<[f32; 4]>, AtlasFull> {
        let mut cursor_area = self.renderer.draw_tab_bar(&TabBarScene {
            theme: &self.theme,
            bar: &self.bar,
            active: self.active,
            hover: self.bar_hover,
            drag: self.tab_drag.as_ref().and_then(|drag| drag.offset),
            rename: self
                .rename
                .as_ref()
                .map(|rename| (rename.index, rename.text.as_str(), rename.selected)),
            preedit: self.preedit.as_ref().filter(|_| self.palette.is_none()),
            loader_phase: self.loader_phase,
        })?;

        let tab = &self.tabs[self.active];
        let focus = tab.tree.focus();
        let zoomed = tab.tree.is_zoomed();
        // While an overlay is open, text is composed there.
        let overlay = self.search.is_some() || self.palette.is_some() || self.rename.is_some();
        let scale = self.renderer.scale();
        let held = self
            .scroll_drag
            .as_ref()
            .map(|drag| drag.pane)
            .or(self.scroll_hover);
        let mut scrollbars = Vec::with_capacity(tab.layout.panes.len());
        for &(id, rect) in &tab.layout.panes {
            let Some(pane) = tab.panes.get(&id) else {
                continue;
            };
            let active = id == focus;
            // Clear the wakeup flag before reading the terminal, so output that
            // arrives while this frame is being built schedules another one.
            pane.events.begin_frame();
            let term = pane.term.lock();
            if active {
                // Blinking follows the configuration alone. Applications turn it off
                // without meaning to (terminfo's `cnorm` includes `CSI ? 12 l`), which
                // would leave the prompt's cursor steady after the first `vim` or `less`.
                self.cursor_blinks =
                    self.config.cursor_blink && term.mode().contains(TermMode::SHOW_CURSOR);
            }
            let mut search = self.search.as_mut().filter(|search| search.pane == id);
            let matches = search
                .as_mut()
                .map_or_else(Vec::new, |search| search.visible(&term));
            let marks = search
                .as_ref()
                .map_or_else(Vec::new, |search| search.match_lines());
            // Full-screen applications have no scrollback to show.
            let scrollbar = (!term.mode().contains(TermMode::ALT_SCREEN))
                .then(|| {
                    Scrollbar::layout(
                        rect,
                        scale,
                        term.history_size(),
                        term.screen_lines(),
                        term.grid().display_offset(),
                    )
                })
                .flatten();
            let scene = PaneScene {
                theme: &self.theme,
                rect,
                focused: active && self.focused,
                dimmed: !active,
                cursor_visible: !active || self.blink_on,
                cursor_style: self.config.cursor_style,
                preedit: self.preedit.as_ref().filter(|_| active && !overlay),
                bell: pane.bell_until.is_some(),
                label: (active && zoomed).then_some("zoom"),
                matches: &matches,
                current_match: search.and_then(|search| search.current()),
                link: self
                    .link
                    .as_ref()
                    .filter(|(pane, _)| *pane == id)
                    .map(|(_, link)| &link.range),
                scrollbar: scrollbar.as_ref(),
                scrollbar_held: held == Some(id),
                marks: &marks,
            };
            let area = self.renderer.draw_pane(&term, &scene)?;
            if active {
                cursor_area = area;
            }
            if let Some(bar) = scrollbar {
                scrollbars.push((id, bar));
            }
        }
        self.scrollbars = scrollbars;
        for divider in &tab.layout.dividers {
            self.renderer.fill(divider.rect, self.theme.divider);
        }

        if let Some(toast) = &self.toast {
            let layout = ToastLayout::new(
                self.renderer.surface_rect().width,
                self.bar.rect.bottom(),
                self.renderer.scale(),
            );
            self.renderer.draw_toast(&ToastScene {
                theme: &self.theme,
                layout: &layout,
                text: &toast.text,
            })?;
        }

        self.search_bar = None;
        if let Some(search) = &self.search
            && let Some(pane) = tab.layout.rect(search.pane)
        {
            let bar = SearchBar::layout(
                pane,
                self.renderer.scale(),
                self.renderer.ui_metrics().width,
                search.count(),
            );
            // A tab being renamed has the keyboard before the search bar.
            let typing = self.palette.is_none() && self.rename.is_none();
            let caret = self.renderer.draw_search_bar(&SearchBarScene {
                theme: &self.theme,
                bar: &bar,
                pane,
                query: search.query(),
                preedit: self.preedit.as_ref().filter(|_| typing),
            })?;
            if typing {
                cursor_area = Some(caret);
            }
            self.search_bar = Some(bar);
        }

        self.palette_layout = None;
        if let Some(palette) = &self.palette {
            let rows: Vec<PaletteRow> = palette
                .rows()
                .map(|(name, action, selected)| PaletteRow {
                    name,
                    shortcut: self.keybinds.shortcut(action),
                    selected,
                })
                .collect();
            let layout = PaletteLayout::new(
                self.renderer.surface_rect().width,
                self.bar.rect.bottom(),
                self.renderer.scale(),
                self.renderer.ui_metrics().height,
                rows.len(),
            );
            let caret = self.renderer.draw_palette(&PaletteScene {
                theme: &self.theme,
                layout: &layout,
                query: palette.query(),
                preedit: self.preedit.as_ref(),
                rows: &rows,
            })?;
            cursor_area = Some(caret);
            self.palette_layout = Some(layout);
        }

        self.menu_layout = None;
        if let Some(menu) = &self.menu {
            let rows: Vec<MenuRow> = menu::ENTRIES
                .iter()
                .enumerate()
                .map(|(index, entry)| match *entry {
                    menu::Entry::Item(name, action) => MenuRow {
                        name: Some(name),
                        shortcut: self.keybinds.shortcut(action),
                        enabled: menu.enabled(index),
                        highlighted: menu.highlighted == Some(index),
                    },
                    menu::Entry::Separator => MenuRow {
                        name: None,
                        shortcut: None,
                        enabled: false,
                        highlighted: false,
                    },
                })
                .collect();
            let shortcut_cells = rows
                .iter()
                .filter_map(|row| row.shortcut.as_deref())
                .map(UnicodeWidthStr::width)
                .max()
                .unwrap_or(0);
            let ui = self.renderer.ui_metrics();
            let layout = MenuLayout::new(
                menu.anchor,
                self.renderer.surface_rect(),
                self.renderer.scale(),
                [ui.width, ui.height],
                shortcut_cells,
            );
            self.renderer.draw_menu(&MenuScene {
                theme: &self.theme,
                layout: &layout,
                rows: &rows,
            })?;
            self.menu_layout = Some(layout);
        }

        self.confirm_layout = None;
        if let Some(confirm) = &self.confirm {
            let ui = self.renderer.ui_metrics();
            let layout = ConfirmLayout::new(
                confirm,
                self.renderer.surface_rect().width,
                self.bar.rect.bottom(),
                self.renderer.scale(),
                [ui.width, ui.height],
            );
            self.renderer.draw_confirm(&ConfirmScene {
                theme: &self.theme,
                layout: &layout,
                question: &confirm.question,
                detail: &confirm.detail,
                accept: confirm.accept,
            })?;
            self.confirm_layout = Some(layout);
        }
        Ok(cursor_area)
    }

    pub fn on_resize(&mut self, size: PhysicalSize<u32>) {
        self.renderer.resize(size.width, size.height);
        self.note_frame();
        self.relayout();
    }

    pub fn on_moved(&mut self) {
        self.note_frame();
    }

    pub fn on_scale_factor(&mut self, scale: f64) {
        self.renderer.set_scale_factor(scale as f32);
        self.relayout();
    }

    pub fn on_modifiers(&mut self, modifiers: ModifiersState) {
        self.modifiers = modifiers;
        // Pressing or releasing the modifier shows or hides the URL underline.
        let linked = self.link.is_some();
        self.update_link();
        if self.link.is_some() {
            self.set_cursor_icon(CursorIcon::Pointer);
        } else if linked {
            self.set_cursor_icon(CursorIcon::Text);
        }
    }

    /// Find the URL under the pointer, if the modifier that opens URLs is held.
    fn update_link(&mut self) {
        let link = self.link_under_pointer();
        if link != self.link {
            self.link = link;
            self.winit.request_redraw();
        }
    }

    fn link_under_pointer(&mut self) -> Option<(PaneId, Link)> {
        let (x, y) = self.mouse.position;
        let free = self.mouse.inside
            && platform::link_modifier(self.modifiers)
            && self.mouse_pane.is_none()
            && self.drag.is_none()
            && self.palette.is_none()
            && self.confirm.is_none()
            && self.menu.is_none()
            && self.bar.hit(x as f32, y as f32).is_none()
            && self.search_hit(x, y).is_none();
        if !free {
            return None;
        }
        let tab = &self.tabs[self.active];
        let (id, rect) = tab.layout.pane_at(x as f32, y as f32)?;
        let cell = self.renderer.grid_position(rect, x, y);
        let term = tab.panes.get(&id)?.term.lock();
        let point = selection_point(&term, cell);
        self.urls.at(&term, point).map(|link| (id, link))
    }

    pub fn on_focus(&mut self, focused: bool) {
        log::trace!("focused: {focused}");
        self.focused = focused;
        if focused {
            self.last_focused = Some(Instant::now());
        } else {
            // As a menu of the OS would.
            self.close_menu();
        }
        self.restart_blink();
        self.winit.request_redraw();
    }

    /// Show the cursor and start its blink cycle over, as on any input.
    fn restart_blink(&mut self) {
        if !self.blink_on {
            self.blink_on = true;
            self.winit.request_redraw();
        }
        self.blink_deadline = None;
    }

    /// Advance the timers (cursor blink, visual bell, tab titles). Returns when to
    /// call this again, or `None` if nothing is pending and the app can sleep.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;

        for pane in self.tabs.iter_mut().flat_map(|tab| tab.panes.values_mut()) {
            let Some(until) = pane.bell_until else {
                continue;
            };
            if now >= until {
                pane.bell_until = None;
                self.winit.request_redraw();
            } else {
                next = Some(next.map_or(until, |next: Instant| next.min(until)));
            }
        }

        if let Some(until) = self.toast.as_ref().map(|toast| toast.until) {
            if now >= until {
                self.toast = None;
                self.winit.request_redraw();
            } else {
                next = Some(next.map_or(until, |next| next.min(until)));
            }
        }

        if let Some(due) = self.search_due {
            if now >= due {
                self.search_due = None;
                if let Some(search) = &mut self.search
                    && let Some(pane) = self.tabs[self.active].panes.get(&search.pane)
                {
                    search.refresh(&pane.term.lock());
                    self.winit.request_redraw();
                }
            } else {
                next = Some(next.map_or(due, |next| next.min(due)));
            }
        }

        if let Some(due) = self.titles_due {
            if now >= due {
                self.titles_due = None;
                self.refresh_titles();
                // Panes in background tabs are never drawn, which is what makes
                // them report output again; do it here so their titles keep up.
                for (index, tab) in self.tabs.iter().enumerate() {
                    if index != self.active {
                        tab.panes
                            .values()
                            .for_each(|pane| pane.events.begin_frame());
                    }
                }
            } else {
                next = Some(next.map_or(due, |next| next.min(due)));
            }
        }

        if self.tabs.iter_mut().any(|tab| tab.loading(now)) {
            let mut deadline = *self.loader_deadline.get_or_insert(now + LOADER_INTERVAL);
            if now >= deadline {
                self.loader_phase = (self.loader_phase + 1) % LOADER_DOTS;
                self.winit.request_redraw();
                deadline = now + LOADER_INTERVAL;
                self.loader_deadline = Some(deadline);
            }
            next = Some(next.map_or(deadline, |next| next.min(deadline)));
        } else if self.loader_deadline.take().is_some() {
            // A loader timed out between frames: draw the title in its place.
            self.loader_phase = 0;
            self.winit.request_redraw();
        }

        if self.title_moves(now) {
            let step = status::tick(self.hog.as_ref());
            let mut deadline = *self.title_deadline.get_or_insert(now + step);
            if now >= deadline {
                self.title_frames.advance(step, self.hog.as_ref());
                self.update_window_title(now);
                deadline = now + step;
                self.title_deadline = Some(deadline);
            }
            next = Some(next.map_or(deadline, |next| next.min(deadline)));
        } else if self.title_deadline.take().is_some() {
            // What the title told is over.
            self.update_window_title(now);
        }

        if let Some((id, rect, lines)) = self.drag_scroll() {
            let mut deadline = *self
                .drag_scroll_deadline
                .get_or_insert(now + DRAG_SCROLL_INTERVAL);
            if now >= deadline {
                if let Some(pane) = self.pane(id) {
                    pane.term.lock().scroll_display(Scroll::Delta(lines));
                }
                self.drag_selection(id, rect);
                deadline = now + DRAG_SCROLL_INTERVAL;
                self.drag_scroll_deadline = Some(deadline);
            }
            next = Some(next.map_or(deadline, |next| next.min(deadline)));
        } else {
            self.drag_scroll_deadline = None;
        }

        if self.focused && self.cursor_blinks && self.preedit.is_none() {
            let mut deadline = *self.blink_deadline.get_or_insert(now + BLINK_INTERVAL);
            if now >= deadline {
                self.blink_on = !self.blink_on;
                self.winit.request_redraw();
                deadline = next_blink(deadline, now);
                self.blink_deadline = Some(deadline);
            }
            next = Some(next.map_or(deadline, |next| next.min(deadline)));
        } else {
            // Not blinking: keep the cursor shown.
            self.restart_blink();
        }
        next
    }

    pub fn on_ime(&mut self, event: Ime) {
        match event {
            Ime::Preedit(text, cursor) => {
                if !text.is_empty()
                    && let Some(rename) = &mut self.rename
                {
                    rename.take_selected();
                }
                self.preedit = (!text.is_empty()).then_some(Preedit { text, cursor });
            }
            Ime::Commit(text) => {
                self.preedit = None;
                if self.confirm.is_some() {
                    // Nothing is typed while the question is open.
                } else if self.typing_in_overlay() {
                    self.insert_text(&text);
                } else {
                    self.send_input(text.into_bytes());
                }
            }
            Ime::Enabled | Ime::Disabled => self.preedit = None,
        }
        self.winit.request_redraw();
    }

    pub fn on_key(&mut self, event: &KeyEvent) {
        // While text is being composed, keys belong to the input method.
        if self.preedit.is_some() {
            return;
        }
        let pressed = event.state == ElementState::Pressed;
        if self.confirm.is_some() {
            if pressed {
                self.on_confirm_key(event);
            }
            return;
        }
        if pressed && self.menu.is_some() && self.on_menu_key(event) {
            return;
        }
        if pressed
            && let Some(action) = self.keybinds.action(event, self.modifiers)
            && self.applies_now(action)
            && self.perform(action)
        {
            return;
        }
        if self.palette.is_some() {
            if pressed {
                self.on_palette_key(event);
            }
            return;
        }
        if self.rename.is_some() {
            if pressed {
                self.on_rename_key(event);
            }
            return;
        }
        if self.search.is_some() {
            if pressed {
                self.on_search_key(event);
            }
            return;
        }
        let Some(mode) = self.mode_of(self.focus()) else {
            return;
        };
        let alt_is_meta = platform::alt_is_meta(self.config.option_as_meta);
        if let Some(bytes) = keyboard::encode(event, self.modifiers, mode, alt_is_meta) {
            self.send_input(bytes);
        }
    }

    /// An action chosen in the menu bar, or typed as a shortcut the menu shows.
    pub fn on_menu(&mut self, action: Action) {
        if let Some(confirm) = &self.confirm {
            // Asking again for what is being asked about says yes.
            if confirm.repeat == Some(action) {
                self.accept_confirm();
            }
            return;
        }
        self.close_menu();
        if self.applies_now(action) {
            self.perform(action);
        }
    }

    /// A key press while the question before closing is open.
    fn on_confirm_key(&mut self, event: &KeyEvent) {
        let action = self.keybinds.action(event, self.modifiers);
        if action.is_some() && self.confirm.as_ref().map(|confirm| confirm.repeat) == Some(action) {
            self.accept_confirm();
            return;
        }
        match event.logical_key {
            Key::Named(NamedKey::Enter) => self.accept_confirm(),
            Key::Named(NamedKey::Escape) => self.cancel_confirm(),
            _ => (),
        }
    }

    /// A key press while the context menu is open. Returns `false` if the key
    /// is not the menu's: the menu closes and the key goes where it would have.
    fn on_menu_key(&mut self, event: &KeyEvent) -> bool {
        let Some(menu) = &mut self.menu else {
            return false;
        };
        match event.logical_key {
            Key::Named(NamedKey::Escape) => self.close_menu(),
            Key::Named(key @ (NamedKey::ArrowUp | NamedKey::ArrowDown)) => {
                menu.step(key == NamedKey::ArrowDown);
                self.winit.request_redraw();
            }
            Key::Named(NamedKey::Enter) => {
                let action = menu.highlighted.and_then(|index| menu.action_at(index));
                self.close_menu();
                if let Some(action) = action {
                    self.perform(action);
                }
            }
            _ => {
                self.close_menu();
                return false;
            }
        }
        true
    }

    /// The open palette has the keyboard to itself, but for these two; a tab
    /// being renamed likewise, but for pasting.
    fn applies_now(&self, action: Action) -> bool {
        if self.palette.is_some() {
            matches!(action, Action::Paste | Action::CommandPalette)
        } else if self.rename.is_some() {
            action == Action::Paste
        } else {
            true
        }
    }

    /// Typed and pasted text goes to an overlay instead of the shell.
    fn typing_in_overlay(&self) -> bool {
        self.palette.is_some() || self.search.is_some() || self.rename.is_some()
    }

    /// A pane of the tab being shown.
    fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.tab().panes.get(&id)
    }

    fn mode_of(&self, id: PaneId) -> Option<TermMode> {
        self.pane(id).map(|pane| *pane.term.lock().mode())
    }

    fn write_to(&self, id: PaneId, bytes: Vec<u8>) {
        if let Some(pane) = self.pane(id) {
            pane.write(bytes);
        }
    }

    /// Send typed (or pasted) input to the focused pane's shell: jump back to the
    /// prompt and drop the selection, which no longer describes what is on screen.
    fn send_input(&mut self, bytes: Vec<u8>) {
        self.restart_blink();
        let Some(pane) = self.tabs[self.active].focused() else {
            return;
        };
        {
            let mut term = pane.term.lock();
            if term.grid().display_offset() != 0 || term.selection.is_some() {
                term.scroll_display(Scroll::Bottom);
                term.selection = None;
                self.winit.request_redraw();
            }
        }
        pane.write(bytes);
    }

    fn copy_selection(&mut self) {
        let text = self
            .tab()
            .focused()
            .and_then(|pane| pane.term.lock().selection_to_string());
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            self.clipboard.set(text);
        }
    }

    fn paste(&mut self) {
        if let Some(text) = self.clipboard.get() {
            self.paste_text(&text);
        }
    }

    /// Paste the primary selection, on an OS that has one.
    fn paste_primary(&mut self) {
        if let Some(text) = self.clipboard.get_primary() {
            self.paste_text(&text);
        }
    }

    /// Put text where typing goes, as one paste.
    fn paste_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.typing_in_overlay() {
            self.insert_text(text);
            return;
        }
        let Some(mode) = self.mode_of(self.focus()) else {
            return;
        };
        let bracketed = mode.contains(TermMode::BRACKETED_PASTE);
        self.send_input(keyboard::paste(text, bracketed));
    }

    /// The selection is complete: it goes to the primary selection, and to the
    /// clipboard if the settings say so.
    fn selection_done(&mut self) {
        if self.config.copy_on_select {
            self.copy_selection();
        }
        if platform::HAS_PRIMARY_SELECTION {
            let text = self
                .tab()
                .focused()
                .and_then(|pane| pane.term.lock().selection_to_string());
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                self.clipboard.set_primary(text);
            }
        }
    }

    /// Select everything in the focused pane, from the oldest line of the
    /// scrollback to the last line with text or the cursor, whichever is lower.
    fn select_all(&mut self) {
        let tab = self.tab();
        let focus = tab.tree.focus();
        // One selection per tab.
        for (id, pane) in &tab.panes {
            let mut term = pane.term.lock();
            term.selection = if *id == focus {
                let top = term.grid().topmost_line();
                let cursor = term.grid().cursor.point.line;
                let mut bottom = term.grid().bottommost_line();
                while bottom > cursor && term.grid()[bottom].is_clear() {
                    bottom -= 1;
                }
                let mut selection =
                    Selection::new(SelectionType::Lines, Point::new(top, Column(0)), Side::Left);
                selection.update(Point::new(bottom, term.last_column()), Side::Right);
                Some(selection)
            } else {
                None
            };
        }
        self.selection_done();
        self.winit.request_redraw();
    }

    /// Run an action. Returns `false` if it does not apply right now and the key
    /// that triggered it should go to the shell instead.
    fn perform(&mut self, action: Action) -> bool {
        match action {
            Action::Copy => self.copy_selection(),
            Action::Paste => self.paste(),
            Action::SelectAll => self.select_all(),
            Action::FontSizeUp => self.set_font_size(self.renderer.font_size() + 1.0),
            Action::FontSizeDown => self.set_font_size(self.renderer.font_size() - 1.0),
            Action::FontSizeReset => self.set_font_size(self.config.font_size),
            Action::ScrollPageUp | Action::ScrollPageDown => {
                let Some(pane) = self.tabs[self.active].focused() else {
                    return false;
                };
                let mut term = pane.term.lock();
                // Full-screen applications have no scrollback; let them have the key.
                if term.mode().contains(TermMode::ALT_SCREEN) {
                    return false;
                }
                term.scroll_display(if action == Action::ScrollPageUp {
                    Scroll::PageUp
                } else {
                    Scroll::PageDown
                });
                self.winit.request_redraw();
            }
            Action::SplitRight => self.split(Axis::Horizontal),
            Action::SplitDown => self.split(Axis::Vertical),
            Action::FocusPane(direction) => {
                let tab = self.tab();
                if let Some(id) = tab.layout.neighbor(tab.tree.focus(), direction) {
                    self.focus_pane(id);
                }
            }
            Action::FocusNextPane | Action::FocusPreviousPane => {
                let next = self.tab().tree.cycle(action == Action::FocusNextPane);
                self.focus_pane(next);
            }
            Action::ResizePane(direction) => {
                let metrics = self.renderer.metrics();
                let amount = match direction {
                    Direction::Left | Direction::Right => RESIZE_COLUMNS * metrics.width,
                    Direction::Up | Direction::Down => RESIZE_ROWS * metrics.height,
                };
                let tab = self.tab_mut();
                if tab.tree.resize_focused(direction, amount, &tab.layout) {
                    self.relayout();
                }
            }
            Action::ToggleZoom => {
                if self.tab_mut().tree.toggle_zoom() {
                    self.relayout();
                }
            }
            Action::ClosePane => self.ask_close_pane(self.focus()),
            Action::NewTab => self.new_tab(),
            Action::NextTab => self.select_tab((self.active + 1) % self.tabs.len()),
            Action::PreviousTab => {
                self.select_tab((self.active + self.tabs.len() - 1) % self.tabs.len());
            }
            Action::SelectTab(index) => self.select_tab(index),
            Action::LastTab => self.select_tab(self.tabs.len() - 1),
            Action::NewWindow => self.request = Some(Request::NewWindow),
            Action::OpenConfig => self.request = Some(Request::OpenConfig),
            Action::OpenDefaultConfig => self.request = Some(Request::OpenDefaultConfig),
            Action::Quit => self.request = Some(Request::Quit),
            Action::ClearScrollback => {
                if let Some(pane) = self.tab().focused() {
                    pane.clear_scrollback();
                }
                // The matches in the lines that are gone go with them.
                self.schedule_search_refresh();
                self.winit.request_redraw();
            }
            Action::Search => self.open_search(),
            Action::CommandPalette => {
                if self.palette.is_some() {
                    self.close_palette();
                } else {
                    self.palette = Some(Palette::default());
                    self.preedit = None;
                    self.ime_area = None;
                    self.winit.request_redraw();
                }
            }
        }
        true
    }

    fn set_font_size(&mut self, font_size: f32) {
        let (min, max) = config::FONT_SIZE_RANGE;
        self.renderer.set_font_size(font_size.clamp(min, max));
        self.relayout();
    }

    /// Split the focused pane and start a shell in the new half.
    fn split(&mut self, axis: Axis) {
        // The new pane opens where the focused one is.
        let cwd = self.tab().focused().and_then(Pane::cwd);
        let id = PaneId::next();
        let bounds = self.content_rect();
        let metrics = self.layout_metrics();
        let tab = self.tab_mut();
        tab.tree.split(axis, id);
        // The new pane's size comes from the layout it is now part of.
        let rect = tab.tree.layout(bounds, &metrics).rect(id);
        let spawned = rect
            .ok_or_else(|| anyhow!("the new pane has no place in the layout"))
            .and_then(|rect| self.spawn_pane(id, rect, cwd, None));
        let tab = self.tab_mut();
        match spawned {
            Ok(pane) => {
                tab.panes.insert(id, pane);
            }
            Err(err) => {
                log::error!("failed to open a pane: {err:#}");
                // Hands the focus back to the pane that was split.
                tab.tree.remove(id);
            }
        }
        self.on_focus_changed();
        self.relayout();
    }

    /// Close a pane. The last pane of a tab takes the tab along.
    fn close_pane(&mut self, id: PaneId) {
        let Some(index) = self.tab_of(id) else {
            return;
        };
        let tab = &mut self.tabs[index];
        if !tab.tree.remove(id) {
            self.close_tab(index);
            return;
        }
        // Dropping the pane hangs up its shell.
        tab.panes.remove(&id);
        if index != self.active {
            // The tab is laid out again when it is shown.
            self.refresh_titles();
            return;
        }
        if self.mouse_pane == Some(id) {
            self.mouse_pane = None;
            self.mouse.selecting = false;
        }
        if self.menu.as_ref().is_some_and(|menu| menu.pane == id) {
            self.close_menu();
        }
        self.on_focus_changed();
        self.relayout();
    }

    /// The programs that would be lost with these panes.
    fn programs<'a>(panes: impl IntoIterator<Item = &'a Pane>) -> Vec<String> {
        panes
            .into_iter()
            .filter_map(Pane::running_program)
            .collect()
    }

    /// The programs running in any pane of the window.
    pub fn running_programs(&self) -> Vec<String> {
        Self::programs(self.tabs.iter().flat_map(|tab| tab.panes.values()))
    }

    /// Close something, first asking if programs are running in it. `repeat`
    /// is the action that asked, which says yes when done again.
    fn close_asking(&mut self, closing: Closing, programs: &[String], repeat: Option<Action>) {
        if programs.is_empty() {
            self.close(closing);
            return;
        }
        self.confirm = Some(Confirm::new(closing, programs, repeat));
        self.close_menu();
        self.reset_pointer();
        self.link = None;
        self.preedit = None;
        self.ime_area = None;
        self.set_cursor_icon(CursorIcon::Default);
        self.winit.request_redraw();
    }

    /// Close a pane, asking first if a program is running in it. Saying what
    /// goes with it: the last pane takes its tab, the last tab the window.
    fn ask_close_pane(&mut self, id: PaneId) {
        let Some(index) = self.tab_of(id) else {
            return;
        };
        let tab = &self.tabs[index];
        let closing = if tab.panes.len() > 1 {
            Closing::Pane(id)
        } else if self.tabs.len() > 1 {
            Closing::Tab(id)
        } else {
            Closing::Window
        };
        let programs = Self::programs(tab.panes.get(&id));
        self.close_asking(closing, &programs, Some(Action::ClosePane));
    }

    /// Close a tab, asking first if programs are running in it.
    fn ask_close_tab(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let closing = if self.tabs.len() > 1 {
            Closing::Tab(tab.tree.focus())
        } else {
            Closing::Window
        };
        let programs = Self::programs(tab.panes.values());
        self.close_asking(closing, &programs, None);
    }

    /// The OS asked to close the window (its close button, Close Window).
    pub fn on_close_requested(&mut self) {
        if self
            .confirm
            .as_ref()
            .is_some_and(|confirm| confirm.closing == Closing::Window)
        {
            // Asked twice.
            self.accept_confirm();
            return;
        }
        let programs = self.running_programs();
        self.close_asking(Closing::Window, &programs, None);
    }

    /// Ask whether to quit while `programs` run, in any window.
    pub fn ask_quit(&mut self, programs: &[String]) {
        self.close_asking(Closing::App, programs, Some(Action::Quit));
    }

    fn close(&mut self, closing: Closing) {
        match closing {
            Closing::Pane(id) => self.close_pane(id),
            Closing::Tab(id) => {
                if let Some(index) = self.tab_of(id) {
                    self.close_tab(index);
                }
            }
            Closing::Window => self.closing = true,
            Closing::App => self.request = Some(Request::QuitNow),
        }
    }

    fn accept_confirm(&mut self) {
        if let Some(confirm) = self.confirm.take() {
            self.confirm_layout = None;
            self.close(confirm.closing);
            self.winit.request_redraw();
        }
    }

    fn cancel_confirm(&mut self) {
        self.confirm = None;
        self.confirm_layout = None;
        self.winit.request_redraw();
    }

    /// Open the context menu on a pane, at the pointer.
    fn open_menu(&mut self, id: PaneId, x: f64, y: f64) {
        let can_copy = self.pane(id).is_some_and(|pane| {
            pane.term
                .lock()
                .selection
                .as_ref()
                .is_some_and(|selection| !selection.is_empty())
        });
        self.menu = Some(ContextMenu::new(id, (x as f32, y as f32), can_copy));
        self.reset_pointer();
        self.link = None;
        self.set_cursor_icon(CursorIcon::Default);
        self.winit.request_redraw();
    }

    fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.menu_layout = None;
            self.winit.request_redraw();
        }
    }

    /// Forget what the pointer was doing: a menu or a question took over.
    fn reset_pointer(&mut self) {
        self.mouse_pane = None;
        self.mouse.selecting = false;
        self.mouse.pressed = None;
        self.drag = None;
        self.tab_drag = None;
        self.close_pressed = None;
        self.scroll_drag = None;
    }

    fn focus_pane(&mut self, id: PaneId) {
        if id != self.focus() && self.tab_mut().tree.set_focus(id) {
            self.on_focus_changed();
        }
    }

    /// Another pane has the focus now.
    fn on_focus_changed(&mut self) {
        // Text being composed stays behind with the old pane, and so does the
        // search.
        self.preedit = None;
        self.ime_area = None;
        if self
            .search
            .as_ref()
            .is_some_and(|search| search.pane != self.focus())
        {
            self.close_search();
        }
        self.restart_blink();
        self.refresh_titles();
        self.winit.request_redraw();
    }

    /// Start a shell, or `command` in its place, in a new tab at the end of the
    /// bar, in the directory `cwd` (the home directory if `None`). The tab is
    /// not shown yet.
    fn open_tab(&mut self, cwd: Option<PathBuf>, command: Option<&Command>) -> Result<()> {
        let id = PaneId::next();
        // A lone pane fills the tab.
        let pane = self.spawn_pane(id, self.content_rect(), cwd, command)?;
        self.tabs.push(Tab::new(id, pane));
        self.refresh_titles();
        Ok(())
    }

    /// Open a tab in the home directory, and show it. A new tab is for going
    /// somewhere else, so it does not start where the focused pane is; a split
    /// does.
    fn new_tab(&mut self) {
        match self.open_tab(None, None) {
            Ok(()) => self.select_tab(self.tabs.len() - 1),
            Err(err) => log::error!("failed to open a tab: {err:#}"),
        }
    }

    fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() && index != self.active {
            self.active = index;
            self.on_tab_shown();
        }
    }

    /// Close a tab and the shells in it. Closing the last one closes the window.
    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            self.closing = true;
            return;
        }
        // The name typed so far was for a tab that may no longer be at its index.
        self.rename = None;
        self.tabs.remove(index);
        if index < self.active {
            self.active -= 1;
        } else if index == self.active {
            // The tab that slid into its place, or the new last one.
            self.active = index.min(self.tabs.len() - 1);
            self.on_tab_shown();
        }
        self.winit.request_redraw();
    }

    /// `active` now names another tab.
    fn on_tab_shown(&mut self) {
        // Whatever the pointer was doing belonged to the tab that was showing.
        self.link = None;
        self.mouse_pane = None;
        self.mouse.selecting = false;
        self.mouse.pressed = None;
        self.drag = None;
        self.tab_drag = None;
        self.close_pressed = None;
        self.rename = None;
        self.scroll_drag = None;
        self.scroll_hover = None;
        self.close_menu();
        let tab = self.tab_mut();
        tab.activity = false;
        // Whatever ended there is in sight now.
        tab.finished = None;
        self.on_focus_changed();
        // The window may have been resized since the tab was last shown.
        self.relayout();
    }

    /// Bring the tab titles, and with them the window's, up to date.
    fn refresh_titles(&mut self) {
        let home = self.home.as_deref();
        let mut titles: Vec<tab::Title> = self
            .tabs
            .iter()
            .map(|tab| tab.current_title(home, &mut self.repos))
            .collect();
        tab::tell_apart(&mut titles, home);
        let mut changed = false;
        for (tab, title) in self.tabs.iter_mut().zip(titles) {
            if title.name != tab.title || title.detail != tab.detail {
                tab.title = title.name;
                tab.detail = title.detail;
                changed = true;
            }
        }
        if changed {
            self.winit.request_redraw();
        }
        let now = Instant::now();
        self.track_jobs(now);
        self.title_news(now);
    }

    /// Notice the programs the tabs' shells start and end, and how far those
    /// out of sight say they are.
    fn track_jobs(&mut self, now: Instant) {
        if !self.config.title_status {
            return;
        }
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let shown = index == self.active;
            let (program, progress, full_screen) = match tab.focused() {
                Some(pane) => {
                    let program = pane
                        .foreground()
                        .filter(|foreground| !foreground.is_shell)
                        .and_then(|foreground| foreground.name);
                    let progress = (!shown && program.is_some())
                        .then(|| status::progress(&pane.cursor_line()))
                        .flatten();
                    (program, progress, pane.full_screen())
                }
                None => (None, None, false),
            };
            if tab.job.as_ref().map(|job| &job.program) != program.as_ref() {
                if let Some(job) = tab.job.take()
                    && !shown
                {
                    tab.finished = Some(Finished {
                        program: job.program,
                        took: now.duration_since(job.started),
                        until: now + status::FINISHED_FOR,
                    });
                }
                if program.is_some() {
                    tab.finished = None;
                }
                tab.job = program.map(|program| Job {
                    program,
                    started: now,
                    progress: None,
                    full_screen: false,
                });
            }
            if let Some(job) = &mut tab.job {
                job.progress = progress;
                job.full_screen = full_screen;
            }
        }
    }

    /// What goes on in the tabs out of sight that is worth telling: programs
    /// that ended a moment ago, and programs at work.
    fn background_work(&self, now: Instant) -> Vec<Work<'_>> {
        if !self.config.title_status {
            return Vec::new();
        }
        self.tabs
            .iter()
            .enumerate()
            .filter(|&(index, _)| index != self.active)
            .filter_map(|(_, tab)| {
                if let Some(finished) = tab
                    .finished
                    .as_ref()
                    .filter(|finished| now < finished.until)
                {
                    return Some(Work {
                        tab: &tab.title,
                        program: &finished.program,
                        state: WorkState::Finished {
                            took: finished.took,
                        },
                    });
                }
                let job = tab.job.as_ref().filter(|job| !job.full_screen)?;
                // A program printing nothing for long waits for the user.
                let at_work = job.progress.is_some()
                    || tab
                        .last_output
                        .is_some_and(|at| now.duration_since(at) < status::QUIET_FOR);
                at_work.then(|| Work {
                    tab: &tab.title,
                    program: &job.program,
                    state: WorkState::Running {
                        elapsed: now.duration_since(job.started),
                        progress: job.progress,
                    },
                })
            })
            .collect()
    }

    /// The title tells something that changes by itself: a turning fan, a
    /// clock, a notice that runs out.
    fn title_moves(&self, now: Instant) -> bool {
        self.config.title_status
            && !self.occluded
            && (self.hog.is_some() || !self.background_work(now).is_empty())
    }

    /// Something the title tells may have changed. While the title moves, its
    /// next step, a second away at most, tells it along with the rest, so that
    /// a program printing its progress many times a second does not make the
    /// OS redraw the title bar as often; a new name for the tab shown is told
    /// at once.
    fn title_news(&mut self, now: Instant) {
        if self.title_deadline.is_none() || self.tabs[self.active].full_title() != self.window_name
        {
            self.update_window_title(now);
        }
    }

    /// Give the OS the window's title (it shows in the title bar, the window
    /// list and the task switcher): the tab shown, then what the status tells.
    fn update_window_title(&mut self, now: Instant) {
        let name = self.tabs[self.active].full_title();
        // Out of sight the title gives the name alone: what moves in it would
        // only make the OS redraw it, and would stand still where the OS lists
        // the window (the Dock's menu, the Window menu).
        let title = if self.config.title_status && !self.occluded {
            let work = self.background_work(now);
            status::title(&name, self.hog.as_ref(), &work, self.title_frames, now)
        } else {
            name.clone()
        };
        if title != self.window_title {
            self.winit.set_title(&title);
            self.window_title = title;
        }
        self.window_name = name;
    }

    /// The window went out of sight (covered, minimized, on another desktop),
    /// or came back.
    pub fn on_occluded(&mut self, occluded: bool) {
        self.occluded = occluded;
        if !occluded {
            self.winit.request_redraw();
        }
        self.update_window_title(Instant::now());
    }

    /// The app heard which process keeps the CPU busy, if any.
    pub fn set_hog(&mut self, hog: Option<Hog>) {
        if hog != self.hog {
            self.hog = hog;
            self.title_news(Instant::now());
        }
    }

    /// A pane has printed something.
    pub fn on_wakeup(&mut self, pane: PaneId) {
        // The pane may have been closed in the meantime.
        let Some(index) = self.tab_of(pane) else {
            return;
        };
        let now = Instant::now();
        self.tabs[index].last_output = Some(now);
        if let Some(pane) = self.tabs[index].panes.get_mut(&pane) {
            pane.note_output(now);
        }
        if index == self.active {
            self.winit.request_redraw();
        } else if !self.tabs[index].activity {
            self.tabs[index].activity = true;
            self.winit.request_redraw();
        }
        // Output is how a program starting or ending shows.
        self.titles_due
            .get_or_insert_with(|| Instant::now() + TITLE_DELAY);
        if self
            .search
            .as_ref()
            .is_some_and(|search| search.pane == pane)
        {
            self.schedule_search_refresh();
        }
    }

    /// Open the search bar for the focused pane. Keys go to it until it closes.
    fn open_search(&mut self) {
        if self.search.is_none() {
            self.search = Some(Search::new(self.focus()));
            self.ime_area = None;
            self.winit.request_redraw();
        }
    }

    fn close_search(&mut self) {
        self.search = None;
        self.search_bar = None;
        self.search_due = None;
        self.preedit = None;
        self.ime_area = None;
        self.winit.request_redraw();
    }

    fn schedule_search_refresh(&mut self) {
        if self.search.is_some() {
            self.search_due
                .get_or_insert_with(|| Instant::now() + SEARCH_DELAY);
        }
    }

    /// Search for something else. The view moves to the nearest match.
    fn set_search_query(&mut self, query: String) {
        if let Some(search) = &mut self.search
            && let Some(pane) = self.tabs[self.active].panes.get(&search.pane)
        {
            search.set_query(&mut pane.term.lock(), query);
            self.winit.request_redraw();
        }
    }

    /// Go to the next match down (`forward`) or up.
    fn step_search(&mut self, forward: bool) {
        if let Some(search) = &mut self.search
            && let Some(pane) = self.tabs[self.active].panes.get(&search.pane)
        {
            search.step(&mut pane.term.lock(), forward);
            self.winit.request_redraw();
        }
    }

    /// Typed, pasted or composed text for the overlay that has the keyboard.
    fn insert_text(&mut self, text: &str) {
        // One line of plain text.
        let text = text.lines().next().unwrap_or("");
        let text = text.chars().filter(|ch| !ch.is_control());
        if let Some(palette) = &mut self.palette {
            let mut query = palette.query().to_owned();
            query.extend(text);
            palette.set_query(query);
            self.winit.request_redraw();
        } else if let Some(rename) = &mut self.rename {
            rename.take_selected();
            rename.text.extend(text);
            self.winit.request_redraw();
        } else if let Some(search) = &self.search {
            let mut query = search.query().to_owned();
            query.extend(text);
            self.set_search_query(query);
        }
    }

    fn close_palette(&mut self) {
        self.palette = None;
        self.palette_layout = None;
        self.preedit = None;
        self.ime_area = None;
        self.winit.request_redraw();
    }

    /// Close the palette and do what its highlighted row, or the row given,
    /// says.
    fn run_palette(&mut self, row: Option<usize>) {
        let Some(palette) = &self.palette else {
            return;
        };
        let action = match row {
            Some(row) => palette.action_at(row),
            None => palette.selected(),
        };
        self.close_palette();
        if let Some(action) = action {
            self.perform(action);
        }
    }

    /// A key press while the command palette is open.
    fn on_palette_key(&mut self, event: &KeyEvent) {
        match event.logical_key {
            Key::Named(NamedKey::Escape) => self.close_palette(),
            Key::Named(NamedKey::Enter) => self.run_palette(None),
            Key::Named(key @ (NamedKey::ArrowUp | NamedKey::ArrowDown)) => {
                if let Some(palette) = &mut self.palette {
                    palette.step(key == NamedKey::ArrowDown);
                    self.winit.request_redraw();
                }
            }
            Key::Named(NamedKey::Backspace) => {
                if let Some(palette) = &mut self.palette {
                    let mut query = palette.query().to_owned();
                    query.pop();
                    palette.set_query(query);
                    self.winit.request_redraw();
                }
            }
            _ => self.insert_typed(event),
        }
    }

    /// Text from a key press, for the overlay that has the keyboard.
    fn insert_typed(&mut self, event: &KeyEvent) {
        // Combinations with Ctrl or Cmd are not text.
        if !self.modifiers.control_key()
            && !self.modifiers.super_key()
            && let Some(text) = &event.text
        {
            self.insert_text(text);
        }
    }

    /// Let the name of a tab be typed in its place, starting from its title
    /// with all of it selected.
    fn open_rename(&mut self, index: usize) {
        self.rename = Some(Rename {
            index,
            text: self.tabs[index].title.clone(),
            selected: true,
        });
        self.tab_drag = None;
        self.preedit = None;
        self.ime_area = None;
        self.winit.request_redraw();
    }

    /// Stop renaming; with `keep`, the name typed becomes the tab's. An empty
    /// name gives the tab its automatic title back.
    fn finish_rename(&mut self, keep: bool) {
        let Some(rename) = self.rename.take() else {
            return;
        };
        if keep && let Some(tab) = self.tabs.get_mut(rename.index) {
            let name = rename.text.trim();
            tab.custom_title = (!name.is_empty()).then(|| name.to_owned());
        }
        self.preedit = None;
        self.ime_area = None;
        self.refresh_titles();
        self.winit.request_redraw();
    }

    /// A key press while a tab is being renamed.
    fn on_rename_key(&mut self, event: &KeyEvent) {
        match event.logical_key {
            Key::Named(NamedKey::Enter) => self.finish_rename(true),
            Key::Named(NamedKey::Escape) => self.finish_rename(false),
            Key::Named(NamedKey::Backspace) => {
                if let Some(rename) = &mut self.rename {
                    if rename.selected {
                        rename.take_selected();
                    } else {
                        rename.text.pop();
                    }
                    self.winit.request_redraw();
                }
            }
            _ => self.insert_typed(event),
        }
    }

    /// A key press while the search bar is open.
    fn on_search_key(&mut self, event: &KeyEvent) {
        match event.logical_key {
            Key::Named(NamedKey::Escape) => self.close_search(),
            // Like the arrows in the bar: up to older matches first, since what
            // one looks for is usually near the prompt.
            Key::Named(NamedKey::Enter) => self.step_search(self.modifiers.shift_key()),
            Key::Named(NamedKey::ArrowUp) => self.step_search(false),
            Key::Named(NamedKey::ArrowDown) => self.step_search(true),
            Key::Named(NamedKey::Backspace) => {
                if let Some(search) = &self.search {
                    let mut query = search.query().to_owned();
                    query.pop();
                    self.set_search_query(query);
                }
            }
            _ => self.insert_typed(event),
        }
    }

    /// What the search bar has at a point of the window.
    fn search_hit(&self, x: f64, y: f64) -> Option<SearchHit> {
        self.search_bar.as_ref()?.hit(x as f32, y as f32)
    }

    fn set_bar_hover(&mut self, hover: Option<TabHit>) {
        if hover != self.bar_hover {
            self.bar_hover = hover;
            self.winit.request_redraw();
        }
    }

    pub fn on_cursor_left(&mut self) {
        self.mouse.inside = false;
        self.set_bar_hover(None);
        self.set_scroll_hover(None);
        self.update_link();
    }

    /// The scrollbar under a point, with its pane.
    fn scrollbar_at(&self, x: f64, y: f64) -> Option<(PaneId, &Scrollbar)> {
        let scale = self.renderer.scale();
        self.scrollbars
            .iter()
            .find(|(_, bar)| bar.hit(x as f32, y as f32, scale))
            .map(|(id, bar)| (*id, bar))
    }

    fn set_scroll_hover(&mut self, hover: Option<PaneId>) {
        if hover != self.scroll_hover {
            self.scroll_hover = hover;
            self.winit.request_redraw();
        }
    }

    /// Scroll the pane whose thumb is being dragged so the thumb follows the pointer.
    fn drag_scrollbar(&mut self, y: f64) {
        let Some(drag) = &self.scroll_drag else {
            return;
        };
        let Some((_, bar)) = self.scrollbars.iter().find(|(id, _)| *id == drag.pane) else {
            return;
        };
        let offset = bar.offset_at(y as f32 - drag.grab);
        let Some(pane) = self.pane(drag.pane) else {
            return;
        };
        let mut term = pane.term.lock();
        let current = term.grid().display_offset();
        if offset != current {
            term.scroll_display(Scroll::Delta(offset as i32 - current as i32));
            drop(term);
            self.winit.request_redraw();
        }
    }

    fn on_bar_click(&mut self, hit: TabHit) {
        let now = Instant::now();
        let repeated = self.bar_click.is_some_and(|(at, last)| {
            last == hit && now.duration_since(at) < mouse::MULTI_CLICK_INTERVAL
        });
        self.bar_click = if repeated { None } else { Some((now, hit)) };
        match hit {
            TabHit::Tab(index) => {
                self.select_tab(index);
                if repeated {
                    self.open_rename(index);
                } else if let Some(slot) = self.bar.tabs.get(index) {
                    let x = self.mouse.position.0 as f32;
                    self.tab_drag = Some(TabDrag {
                        start_x: x,
                        grab: x - slot.rect.x,
                        offset: None,
                    });
                }
            }
            TabHit::Close(index) => self.close_pressed = Some(index),
            TabHit::New => self.new_tab(),
            // The window is moved and zoomed from the OS's title bar above.
            TabHit::Bar => (),
        }
    }

    pub fn on_mouse_wheel(&mut self, delta: MouseScrollDelta) {
        // The text under the menu would move away from it.
        self.close_menu();
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y) * WHEEL_LINES,
            MouseScrollDelta::PixelDelta(delta) => {
                delta.y / f64::from(self.renderer.metrics().height)
            }
        };
        // Trackpads report fractions of a line; act once a whole line accumulates.
        self.scroll_remainder += lines;
        let lines = self.scroll_remainder.trunc();
        self.scroll_remainder -= lines;
        let lines = lines as i32;
        if lines == 0 {
            return;
        }

        // The wheel scrolls the pane under the pointer, focused or not.
        let (x, y) = self.mouse.position;
        let tab = self.tab();
        let focus = tab.tree.focus();
        let target = tab
            .layout
            .pane_at(x as f32, y as f32)
            .or_else(|| tab.layout.rect(focus).map(|rect| (focus, rect)));
        let Some((id, rect)) = target else {
            return;
        };
        let Some(pane) = tab.panes.get(&id) else {
            return;
        };

        let mut term = pane.term.lock();
        let mode = *term.mode();
        if self.reports_mouse(mode) {
            drop(term);
            let code = if lines > 0 {
                mouse::WHEEL_UP
            } else {
                mouse::WHEEL_DOWN
            };
            let cell = self.renderer.grid_position(rect, x, y);
            let report = mouse::report(code, true, cell, self.modifiers, mode);
            pane.write(report.repeat(lines.unsigned_abs() as usize));
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // No scrollback to show: scroll the application (less, man, ...) with
            // arrow keys instead.
            drop(term);
            let key = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, false) => "\x1b[A",
                (true, true) => "\x1bOA",
                (false, false) => "\x1b[B",
                (false, true) => "\x1bOB",
            };
            pane.write(key.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else {
            term.scroll_display(Scroll::Delta(lines));
            // The text moved under a pointer that is selecting it.
            if self.mouse.selecting && self.mouse_pane == Some(id) {
                let cell = self.renderer.grid_position(rect, x, y);
                let point = selection_point(&term, cell);
                if let Some(selection) = term.selection.as_mut() {
                    selection.update(point, cell.side);
                }
            }
            drop(term);
            self.winit.request_redraw();
        }
    }

    /// Whether mouse events go to the application instead of selecting text.
    /// Holding Shift always selects.
    fn reports_mouse(&self, mode: TermMode) -> bool {
        mode.intersects(TermMode::MOUSE_MODE) && !self.modifiers.shift_key()
    }

    /// The pane the pointer acts on: the one a held button was pressed in, else
    /// the one under the pointer.
    fn pointer_pane(&self) -> Option<(PaneId, Rect)> {
        let layout = &self.tab().layout;
        if let Some(id) = self.mouse_pane {
            return layout.rect(id).map(|rect| (id, rect));
        }
        let (x, y) = self.mouse.position;
        layout.pane_at(x as f32, y as f32)
    }

    /// Bring the selection being dragged in a pane up to the pointer.
    fn drag_selection(&mut self, id: PaneId, rect: Rect) {
        let (x, y) = self.mouse.position;
        let cell = self.renderer.grid_position(rect, x, y);
        let Some(pane) = self.pane(id) else {
            return;
        };
        let mut term = pane.term.lock();
        let point = selection_point(&term, cell);
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, cell.side);
        }
        drop(term);
        self.winit.request_redraw();
    }

    /// The pane to scroll, and by how many lines a step, while a drag selecting
    /// text holds the pointer above or below the pane's rows: the selection
    /// goes on into what is not shown. `None` once there is no more to show.
    fn drag_scroll(&self) -> Option<(PaneId, Rect, i32)> {
        if !self.mouse.selecting {
            return None;
        }
        let id = self.mouse_pane?;
        let rect = self.tab().layout.rect(id)?;
        let cell_height = self.renderer.metrics().height;
        let rows = f32::from(self.renderer.pane_size(rect).rows);
        let edge = DRAG_SCROLL_EDGE * self.renderer.scale();
        let first = rect.y + self.renderer.padding_px();
        let top = first.max(rect.y + edge);
        let bottom = (first + rows * cell_height).min(rect.bottom() - edge);
        let lines = drag_scroll_lines(
            self.mouse.position.1,
            f64::from(top),
            f64::from(bottom),
            f64::from(cell_height),
        );
        let term = self.pane(id)?.term.lock();
        let offset = term.grid().display_offset();
        let more = match lines {
            0 => false,
            1.. => offset < term.grid().history_size(),
            _ => offset > 0,
        };
        more.then_some((id, rect, lines))
    }

    /// The divider within reach of the pointer.
    fn divider_at(&self, x: f64, y: f64) -> Option<Divider> {
        let reach = DIVIDER_GRAB * self.renderer.scale();
        self.tab()
            .layout
            .dividers
            .iter()
            .find(|divider| divider.rect.inflate(reach).contains(x as f32, y as f32))
            .copied()
    }

    /// Follow the pointer with the divider being dragged.
    fn drag_divider(&mut self, divider: &Divider, x: f64, y: f64) {
        let pointer = match divider.axis {
            Axis::Horizontal => x,
            Axis::Vertical => y,
        };
        let position = pointer as f32 - self.renderer.line_px() / 2.0;
        let bounds = self.content_rect();
        let metrics = self.layout_metrics();
        let tab = self.tab_mut();
        if !tab.tree.move_divider(divider, position) {
            return;
        }
        // The divider moves a cell at a time; most pointer moves change nothing.
        if tab.tree.layout(bounds, &metrics) != tab.layout {
            self.relayout();
        }
    }

    fn set_cursor_icon(&mut self, icon: CursorIcon) {
        if icon != self.cursor_icon {
            self.cursor_icon = icon;
            self.winit.set_cursor(icon);
        }
    }

    /// Follow the pointer with the active tab, swapping places with the tabs
    /// it is dragged past.
    fn drag_tab(&mut self, x: f32) {
        let Some(drag) = &mut self.tab_drag else {
            return;
        };
        let scale = self.renderer.scale();
        if drag.offset.is_none() && (x - drag.start_x).abs() < TAB_DRAG_THRESHOLD * scale {
            return;
        }
        let (Some(first), Some(last)) = (self.bar.tabs.first(), self.bar.tabs.last()) else {
            return;
        };
        // All tabs are the same width, so the tab fits any slot's place.
        let wanted = (x - drag.grab).clamp(first.rect.x, last.rect.x);
        let center = wanted + first.rect.width / 2.0;
        let target = self
            .bar
            .tabs
            .iter()
            .position(|slot| center < slot.rect.right())
            .unwrap_or(self.tabs.len() - 1);
        if target != self.active {
            let tab = self.tabs.remove(self.active);
            self.tabs.insert(target, tab);
            self.active = target;
            self.update_bar();
        }
        let slot_x = self.bar.tabs[self.active].rect.x;
        if let Some(drag) = &mut self.tab_drag {
            drag.offset = Some(wanted - slot_x);
        }
        self.set_bar_hover(None);
        self.winit.request_redraw();
    }

    pub fn on_cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        self.mouse.position = (position.x, position.y);
        self.mouse.inside = true;
        if self.confirm.is_some() {
            return;
        }
        if let Some(menu) = &mut self.menu {
            let hit = self
                .menu_layout
                .as_ref()
                .and_then(|layout| layout.hit(position.x as f32, position.y as f32))
                .flatten()
                .filter(|&index| menu.enabled(index));
            // Off the items, the highlight stays where the keys put it.
            if hit.is_some() && hit != menu.highlighted {
                menu.highlighted = hit;
                self.winit.request_redraw();
            }
            self.set_bar_hover(None);
            self.set_scroll_hover(None);
            return;
        }
        if let Some(divider) = self.drag {
            self.drag_divider(&divider, position.x, position.y);
            return;
        }
        if self.tab_drag.is_some() {
            self.drag_tab(position.x as f32);
            return;
        }
        if self.scroll_drag.is_some() {
            self.drag_scrollbar(position.y);
            return;
        }
        // Under the open palette nothing reacts to the pointer.
        if self.palette.is_some() && self.mouse_pane.is_none() {
            self.set_bar_hover(None);
            self.update_link();
            self.set_cursor_icon(CursorIcon::Default);
            return;
        }
        // The tab bar and the dividers react to the pointer, unless a drag that
        // started in a pane is under way.
        let hover = if self.mouse_pane.is_none() {
            self.bar.hit(position.x as f32, position.y as f32)
        } else {
            None
        };
        self.set_bar_hover(hover);
        let on_search =
            self.mouse_pane.is_none() && self.search_hit(position.x, position.y).is_some();
        self.update_link();
        if hover.is_some() || on_search {
            self.set_cursor_icon(CursorIcon::Default);
            return;
        }
        if self.link.is_some() {
            self.set_cursor_icon(CursorIcon::Pointer);
            return;
        }
        let on_scrollbar = if self.mouse_pane.is_none() {
            self.scrollbar_at(position.x, position.y).map(|(id, _)| id)
        } else {
            None
        };
        self.set_scroll_hover(on_scrollbar);
        if on_scrollbar.is_some() {
            self.set_cursor_icon(CursorIcon::Default);
            return;
        }
        if self.mouse_pane.is_none()
            && let Some(divider) = self.divider_at(position.x, position.y)
        {
            self.set_cursor_icon(match divider.axis {
                Axis::Horizontal => CursorIcon::ColResize,
                Axis::Vertical => CursorIcon::RowResize,
            });
            return;
        }
        let Some((id, rect)) = self.pointer_pane() else {
            self.set_cursor_icon(CursorIcon::Default);
            return;
        };
        let Some(mode) = self.mode_of(id) else {
            return;
        };
        let cell = self.renderer.grid_position(rect, position.x, position.y);

        if self.reports_mouse(mode) && !self.mouse.selecting {
            self.set_cursor_icon(CursorIcon::Default);
            let held = self.mouse.pressed.and_then(mouse::button_code);
            let wanted = mode.contains(TermMode::MOUSE_MOTION)
                || (mode.contains(TermMode::MOUSE_DRAG) && held.is_some());
            if wanted && self.mouse.reported != Some((cell.column, cell.line)) {
                self.mouse.reported = Some((cell.column, cell.line));
                let code = held.unwrap_or(mouse::NO_BUTTON) + mouse::MOTION;
                self.write_to(id, mouse::report(code, true, cell, self.modifiers, mode));
            }
            return;
        }

        self.set_cursor_icon(CursorIcon::Text);
        if self.mouse.selecting {
            self.drag_selection(id, rect);
        }
    }

    pub fn on_mouse_button(&mut self, state: ElementState, button: MouseButton) {
        let pressed = state == ElementState::Pressed;
        let (x, y) = self.mouse.position;
        // A right click, or what stands for one.
        let context_click = button == MouseButton::Right
            || (platform::CTRL_CLICK_IS_RIGHT_CLICK
                && button == MouseButton::Left
                && self.modifiers.control_key());
        if self.confirm.is_some() {
            // A click on a button answers; one outside the question cancels it.
            if pressed {
                let hit = self
                    .confirm_layout
                    .as_ref()
                    .and_then(|layout| layout.hit(x as f32, y as f32));
                match hit {
                    Some(ConfirmHit::Accept) if button == MouseButton::Left => {
                        self.accept_confirm();
                    }
                    Some(ConfirmHit::Cancel) if button == MouseButton::Left => {
                        self.cancel_confirm();
                    }
                    Some(_) => (),
                    None => self.cancel_confirm(),
                }
            }
            return;
        }
        if let Some(menu) = &self.menu {
            if !pressed {
                return;
            }
            let hit = self
                .menu_layout
                .as_ref()
                .and_then(|layout| layout.hit(x as f32, y as f32));
            match hit {
                Some(Some(index)) => {
                    let chosen = matches!(button, MouseButton::Left | MouseButton::Right)
                        .then(|| menu.action_at(index))
                        .flatten();
                    if let Some(action) = chosen {
                        self.close_menu();
                        self.perform(action);
                    }
                    return;
                }
                Some(None) => return,
                None => {
                    self.close_menu();
                    // A right click elsewhere opens the menu there; any other
                    // click only closes it.
                    if !context_click {
                        return;
                    }
                }
            }
        }
        if pressed && let Some(rename) = &self.rename {
            // A click in the field goes on typing; one anywhere else keeps the name.
            let in_field = matches!(
                self.bar.hit(x as f32, y as f32),
                Some(TabHit::Tab(index) | TabHit::Close(index)) if index == rename.index
            );
            if in_field {
                return;
            }
            self.finish_rename(true);
        }
        if self.palette.is_some() && self.mouse_pane.is_none() {
            // A click on a candidate runs it; a click outside closes the palette.
            if pressed {
                let hit = self
                    .palette_layout
                    .as_ref()
                    .and_then(|layout| layout.hit(x as f32, y as f32));
                match hit {
                    Some(PaletteHit::Row(row)) if button == MouseButton::Left => {
                        self.run_palette(Some(row));
                    }
                    Some(_) => (),
                    None => self.close_palette(),
                }
            }
            return;
        }
        if !pressed && button == MouseButton::Left && self.tab_drag.take().is_some() {
            // The dragged tab settles into its slot.
            self.winit.request_redraw();
            return;
        }
        if !pressed
            && button == MouseButton::Left
            && let Some(index) = self.close_pressed.take()
        {
            // Moving off the button before releasing cancels the close.
            if self.bar.hit(x as f32, y as f32) == Some(TabHit::Close(index)) {
                self.ask_close_tab(index);
            }
            return;
        }
        if pressed
            && self.mouse_pane.is_none()
            && let Some(hit) = self.search_hit(x, y)
        {
            if button == MouseButton::Left {
                match hit {
                    SearchHit::Up => self.step_search(false),
                    SearchHit::Down => self.step_search(true),
                    SearchHit::Bar => (),
                }
            }
            return;
        }
        if pressed
            && self.mouse_pane.is_none()
            && let Some(hit) = self.bar.hit(x as f32, y as f32)
        {
            if button == MouseButton::Left {
                self.on_bar_click(hit);
            }
            return;
        }
        if pressed
            && button == MouseButton::Left
            && let Some((_, link)) = &self.link
        {
            open_url(link.url.clone());
            return;
        }
        if button == MouseButton::Left {
            if !pressed && self.drag.take().is_some() {
                return;
            }
            if !pressed && self.scroll_drag.take().is_some() {
                self.winit.request_redraw();
                return;
            }
            if pressed && let Some(divider) = self.divider_at(x, y) {
                self.drag = Some(divider);
                return;
            }
            if pressed
                && self.mouse_pane.is_none()
                && let Some((pane, bar)) = self.scrollbar_at(x, y)
            {
                // Pressed on the thumb, it is held where it is; pressed on the
                // track, it jumps under the pointer.
                let grab = if bar.thumb.contains(x as f32, y as f32) {
                    y as f32 - bar.thumb.y
                } else {
                    bar.thumb.height / 2.0
                };
                self.scroll_drag = Some(ScrollDrag { pane, grab });
                self.drag_scrollbar(y);
                self.winit.request_redraw();
                return;
            }
        }
        let id = if pressed {
            // A click gives the pane under the pointer the focus, then acts on it.
            let Some((id, _)) = self.tab().layout.pane_at(x as f32, y as f32) else {
                return;
            };
            self.focus_pane(id);
            self.mouse_pane = Some(id);
            id
        } else {
            // The release belongs to the pane the press went to.
            let Some(id) = self.mouse_pane.take() else {
                return;
            };
            id
        };
        self.mouse.pressed = pressed.then_some(button);
        let (Some(rect), Some(mode)) = (self.tab().layout.rect(id), self.mode_of(id)) else {
            return;
        };
        let cell = self.renderer.grid_position(rect, x, y);

        if self.reports_mouse(mode) && !self.mouse.selecting {
            if let Some(code) = mouse::button_code(button) {
                self.mouse.reported = Some((cell.column, cell.line));
                self.write_to(id, mouse::report(code, pressed, cell, self.modifiers, mode));
            }
            return;
        }
        if context_click {
            if pressed {
                self.open_menu(id, x, y);
            }
            return;
        }
        if button == MouseButton::Middle {
            if pressed {
                self.paste_primary();
            }
            return;
        }
        if button != MouseButton::Left {
            return;
        }

        if pressed {
            // A Shift-click stretches the pane's selection, or what the last
            // click started, to the pointer; dragging goes on from there.
            let extended = self.modifiers.shift_key()
                && self.pane(id).is_some_and(|pane| {
                    let mut term = pane.term.lock();
                    let point = selection_point(&term, cell);
                    extend_selection(&mut term, point, cell.side)
                });
            if !extended {
                // Single click starts a character selection, double click selects
                // words, triple click selects lines; dragging extends any of them.
                // With the block modifier held, dragging selects a rectangle.
                let kind = match self.mouse.click(Instant::now(), cell) {
                    1 if platform::block_selection_modifier(self.modifiers) => SelectionType::Block,
                    1 => SelectionType::Simple,
                    2 => SelectionType::Semantic,
                    _ => SelectionType::Lines,
                };
                // One selection per tab: starting one drops those in other panes.
                for (other, pane) in &self.tab().panes {
                    let mut term = pane.term.lock();
                    term.selection = if *other == id {
                        let point = selection_point(&term, cell);
                        Some(Selection::new(kind, point, cell.side))
                    } else {
                        None
                    };
                }
            }
            self.mouse.selecting = true;
        } else if self.mouse.selecting {
            self.mouse.selecting = false;
            self.selection_done();
        }
        self.winit.request_redraw();
    }

    /// Handle an event from a pane's terminal.
    pub fn on_term_event(&mut self, id: PaneId, event: TermEvent) {
        // Events can still arrive for a pane that was just closed.
        let Some(index) = self.tab_of(id) else {
            return;
        };
        let Some(pane) = self.tabs[index].panes.get_mut(&id) else {
            return;
        };
        match event {
            TermEvent::Title(title) => {
                pane.title = Some(title);
                self.refresh_titles();
            }
            TermEvent::ResetTitle => {
                pane.title = None;
                self.refresh_titles();
            }
            // Replies to queries from the application (cursor position, colors, size).
            TermEvent::PtyWrite(text) => pane.write(text.into_bytes()),
            TermEvent::ColorRequest(index, format) => {
                let color =
                    pane.term.lock().colors()[index].unwrap_or_else(|| self.theme.color(index));
                pane.write(format(color).into_bytes());
            }
            TermEvent::TextAreaSizeRequest(format) => {
                pane.write(format(pane.size().into()).into_bytes());
            }
            // OSC 52: the application puts text on the clipboard.
            TermEvent::ClipboardStore(ClipboardType::Clipboard, text) => self.clipboard.set(text),
            TermEvent::Bell => {
                pane.bell_until = Some(Instant::now() + BELL_DURATION);
                self.winit.request_redraw();
            }
            TermEvent::ChildExit(status) => log::debug!("shell exited: {status:?}"),
            // The shell is gone, and the pane with it.
            TermEvent::Exit => self.close_pane(id),
            _ => (),
        }
    }
}

/// The screens, in logical pixels.
fn screens(event_loop: &ActiveEventLoop) -> Vec<Rect> {
    event_loop
        .available_monitors()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let position = monitor.position().to_logical::<f64>(scale);
            let size = monitor.size().to_logical::<f64>(scale);
            Rect::new(
                position.x as f32,
                position.y as f32,
                size.width as f32,
                size.height as f32,
            )
        })
        .collect()
}

/// The size and place to reopen a saved window at, on the `screens` there
/// are now: no larger than the largest one, and where it was only if its tab
/// bar would be on one of them. `None` leaves it to the default or the OS.
fn place(state: &WindowState, screens: &[Rect]) -> (Option<Size>, Option<Position>) {
    let largest = screens
        .iter()
        .fold((0.0_f32, 0.0_f32), |(width, height), screen| {
            (width.max(screen.width), height.max(screen.height))
        });
    let size = state.size.map(|(width, height)| {
        let (mut width, mut height) = (width as f32, height as f32);
        if !screens.is_empty() {
            width = width.min(largest.0);
            height = height.min(largest.1);
        }
        (width, height)
    });
    let position = state.position.zip(size).and_then(|((x, y), (width, _))| {
        let (x, y) = (x as f32, y as f32);
        let reachable = screens.iter().any(|screen| {
            let shown = (x + width).min(screen.right()) - x.max(screen.x);
            shown >= width.min(MIN_VISIBLE_WIDTH)
                && y >= screen.y
                && y + TAB_BAR_HEIGHT <= screen.bottom()
        });
        reachable.then(|| LogicalPosition::new(f64::from(x), f64::from(y)).into())
    });
    let size =
        size.map(|(width, height)| LogicalSize::new(f64::from(width), f64::from(height)).into());
    (size, position)
}

/// Hand a URL to the OS to open in the browser, without waiting for it.
fn open_url(url: String) {
    let opener = thread::Builder::new()
        .name("url opener".to_owned())
        .spawn(move || {
            if let Err(err) = open::that(&url) {
                log::warn!("cannot open {url}: {err}");
            }
        });
    if let Err(err) = opener {
        log::warn!("cannot start a thread to open a URL: {err}");
    }
}

/// Grid point (which may lie in the scrollback) for a cell of the visible grid.
fn selection_point<T>(term: &term::Term<T>, cell: GridPosition) -> Point {
    let display_offset = term.grid().display_offset();
    term::viewport_to_point(display_offset, Point::new(cell.line, Column(cell.column)))
}

/// Stretch the selection to a point, as a Shift-click does. A point outside
/// the selection moves the end nearer to it and keeps the other, whichever way
/// the selection was dragged; a point inside moves the end last dragged.
/// `false` if there is no selection to stretch.
fn extend_selection<T>(term: &mut term::Term<T>, point: Point, side: Side) -> bool {
    let Some(mut selection) = term.selection.take() else {
        return false;
    };
    // A rectangle keeps the corner it was started from.
    if let Some(range) = selection.to_range(term).filter(|range| !range.is_block) {
        if point < range.start {
            selection = Selection::new(selection.ty, range.end, Side::Right);
        } else if point > range.end {
            selection = Selection::new(selection.ty, range.start, Side::Left);
        }
    }
    selection.update(point, side);
    term.selection = Some(selection);
    true
}

/// Lines to scroll a step while a drag selecting text holds the pointer at `y`,
/// outside the rows between `top` and `bottom`: more the farther out, positive
/// above them (towards the scrollback), negative below. Zero within them.
fn drag_scroll_lines(y: f64, top: f64, bottom: f64, cell_height: f64) -> i32 {
    let (beyond, sign) = if y < top {
        (top - y, 1)
    } else if y >= bottom {
        (y - bottom, -1)
    } else {
        return 0;
    };
    let lines = (beyond / cell_height.max(1.0)).floor() + 1.0;
    sign * lines.min(f64::from(DRAG_SCROLL_MAX)) as i32
}

/// When the blink phase flips next, after the flip due at `deadline` was made
/// at `now`. Counted from when it was due, not from when it was made, so a late
/// wake-up does not slow the beat; a wake-up a whole phase late (after the Mac
/// slept) starts the beat over.
fn next_blink(deadline: Instant, now: Instant) -> Instant {
    let next = deadline + BLINK_INTERVAL;
    if next <= now {
        now + BLINK_INTERVAL
    } else {
        next
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::index::Line;
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;
    use crate::pane::PaneSize;

    /// A terminal 10 columns wide showing `text`.
    fn term(text: &str) -> Term<VoidListener> {
        let size = PaneSize {
            cols: 10,
            rows: 4,
            cell_width: 8,
            cell_height: 16,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        parser.advance(&mut term, text.as_bytes());
        term
    }

    fn at(line: i32, column: usize) -> Point {
        Point::new(Line(line), Column(column))
    }

    /// Select from one cell to another, as a drag does.
    fn select(term: &mut Term<VoidListener>, kind: SelectionType, from: Point, to: Point) {
        let mut selection = Selection::new(kind, from, Side::Left);
        selection.update(to, Side::Right);
        term.selection = Some(selection);
    }

    const TEXT: &str = "abcdefghij\r\nklmnopqrst\r\nuvwxyz";

    #[test]
    fn a_shift_click_stretches_the_selection_to_the_pointer() {
        let mut term = term(TEXT);
        // Nothing to stretch.
        assert!(!extend_selection(&mut term, at(1, 3), Side::Right));
        assert!(term.selection.is_none());

        // Past the end: the start stays.
        select(&mut term, SelectionType::Simple, at(0, 2), at(0, 4));
        assert!(extend_selection(&mut term, at(1, 2), Side::Right));
        assert_eq!(term.selection_to_string().as_deref(), Some("cdefghij\nklm"));

        // Before the start: the end stays, though the drag began at the start.
        select(&mut term, SelectionType::Simple, at(1, 2), at(1, 4));
        assert!(extend_selection(&mut term, at(0, 8), Side::Left));
        assert_eq!(term.selection_to_string().as_deref(), Some("ij\nklmno"));

        // Inside: the end last dragged moves.
        select(&mut term, SelectionType::Simple, at(0, 2), at(1, 4));
        assert!(extend_selection(&mut term, at(0, 5), Side::Right));
        assert_eq!(term.selection_to_string().as_deref(), Some("cdef"));
    }

    #[test]
    fn a_shift_click_after_a_click_selects_what_is_between_them() {
        let mut term = term(TEXT);
        // A click leaves a selection with nothing in it.
        term.selection = Some(Selection::new(SelectionType::Simple, at(0, 8), Side::Left));
        assert!(extend_selection(&mut term, at(2, 1), Side::Right));
        assert_eq!(
            term.selection_to_string().as_deref(),
            Some("ij\nklmnopqrst\nuv")
        );
    }

    #[test]
    fn a_shift_click_stretches_selected_lines_by_whole_lines() {
        let mut term = term(TEXT);
        select(&mut term, SelectionType::Lines, at(1, 3), at(1, 3));
        assert!(extend_selection(&mut term, at(0, 5), Side::Left));
        assert_eq!(
            term.selection_to_string().as_deref(),
            Some("abcdefghij\nklmnopqrst\n")
        );
    }

    #[test]
    fn a_drag_scrolls_faster_the_farther_the_pointer_is_from_the_rows() {
        let lines = |y| drag_scroll_lines(y, 100.0, 500.0, 20.0);
        // Within the rows nothing scrolls.
        assert_eq!(lines(100.0), 0);
        assert_eq!(lines(499.0), 0);
        // Above them it scrolls back, below them forward.
        assert_eq!(lines(99.0), 1);
        assert_eq!(lines(500.0), -1);
        assert_eq!(lines(55.0), 3);
        assert_eq!(lines(545.0), -3);
        // Far away it does not run off.
        assert_eq!(lines(-9000.0), DRAG_SCROLL_MAX);
        assert_eq!(lines(9000.0), -DRAG_SCROLL_MAX);
    }

    #[test]
    fn the_cursor_blinks_once_a_second_however_late_the_timer_wakes() {
        let start = Instant::now();
        let mut deadline = start + BLINK_INTERVAL;
        // Each flip is made 7 ms after it was due.
        for _ in 0..119 {
            deadline = next_blink(deadline, deadline + Duration::from_millis(7));
        }
        // 120 flips, on and off 60 times, take a minute.
        assert_eq!(deadline - start, Duration::from_secs(60));
    }

    #[test]
    fn a_flip_a_whole_phase_late_starts_the_beat_over() {
        let start = Instant::now();
        let now = start + Duration::from_secs(5);
        assert_eq!(next_blink(start, now), now + BLINK_INTERVAL);
    }

    fn saved(position: Option<(f64, f64)>, size: Option<(f64, f64)>) -> WindowState {
        WindowState {
            position,
            size,
            fullscreen: false,
            tabs: Vec::new(),
            active: 0,
        }
    }

    /// A size or a place, in logical pixels.
    type Pair = Option<(f64, f64)>;

    fn logical(place: (Option<Size>, Option<Position>)) -> (Pair, Pair) {
        let size = place.0.map(|size| {
            let size = size.to_logical::<f64>(1.0);
            (size.width, size.height)
        });
        let position = place.1.map(|position| {
            let position = position.to_logical::<f64>(1.0);
            (position.x, position.y)
        });
        (size, position)
    }

    #[test]
    fn a_reopened_window_keeps_its_place_while_its_tab_bar_is_on_a_screen() {
        // A laptop screen with a larger one to its left.
        let screens = [
            Rect::new(0.0, 0.0, 1512.0, 982.0),
            Rect::new(-2560.0, -300.0, 2560.0, 1440.0),
        ];
        let place_of = |position, size| logical(place(&saved(position, size), &screens));

        assert_eq!(
            place_of(Some((100.0, 50.0)), Some((900.0, 600.0))),
            (Some((900.0, 600.0)), Some((100.0, 50.0)))
        );
        assert_eq!(
            place_of(Some((-2000.0, -200.0)), Some((900.0, 600.0))),
            (Some((900.0, 600.0)), Some((-2000.0, -200.0)))
        );
        // Mostly off the right edge, but 100 px of the bar still show.
        assert_eq!(
            place_of(Some((1412.0, 50.0)), Some((900.0, 600.0))).1,
            Some((1412.0, 50.0))
        );
        // On a screen that is gone, or with the bar above the top.
        assert_eq!(place_of(Some((1500.0, 50.0)), Some((900.0, 600.0))).1, None);
        assert_eq!(place_of(Some((4000.0, 50.0)), Some((900.0, 600.0))).1, None);
        assert_eq!(
            place_of(Some((100.0, -100.0)), Some((900.0, 600.0))).1,
            None
        );
        // Larger than any screen there is now.
        assert_eq!(
            place_of(Some((0.0, 0.0)), Some((5000.0, 3000.0))),
            (Some((2560.0, 1440.0)), Some((0.0, 0.0)))
        );
        assert_eq!(place_of(None, None), (None, None));
        assert_eq!(place_of(Some((100.0, 50.0)), None), (None, None));

        // Nothing is known about the screens: the window is left as it was.
        assert_eq!(
            logical(place(
                &saved(Some((4000.0, 50.0)), Some((900.0, 600.0))),
                &[]
            )),
            (Some((900.0, 600.0)), None)
        );
    }
}
