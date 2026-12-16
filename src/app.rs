//! The application: owns the windows and routes winit events to them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use alacritty_terminal::event::Event as TermEvent;
use anyhow::{Context, Result, anyhow};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::action::Action;
use crate::cli;
use crate::config::watch::ConfigWatcher;
use crate::config::{self, Config};
use crate::keybind::Keybinds;
use crate::pane::PaneId;
use crate::platform::{self, Menu};
use crate::render::Fonts;
use crate::session::{self, Session, WindowState};
use crate::status::{CpuWatch, Hog};
use crate::ui::toast;
use crate::window::{Opening, Request, Window};

/// How long after the settings file was touched it is read again. Editors
/// save in several steps; this waits for the last one.
const RELOAD_DELAY: Duration = Duration::from_millis(100);

/// Events sent to the UI thread from the other threads.
pub enum UserEvent {
    /// The settings file may have changed.
    ConfigChanged,
    /// A pane in this window has new content to draw.
    Wakeup(WindowId, PaneId),
    /// A terminal event the UI has to act on (title, replies to queries, exit).
    Term(WindowId, PaneId, TermEvent),
    /// An action chosen in the menu bar, for the focused window.
    Menu(Action),
    /// The process that keeps the CPU busy changed, or what it uses did.
    Cpu(Option<Hog>),
}

pub struct App {
    proxy: EventLoopProxy<UserEvent>,
    config: Config,
    /// Where the settings file is, if the OS has a place for it.
    config_path: Option<PathBuf>,
    /// What was wrong with the settings file at startup, until a window can
    /// say so.
    config_problems: Vec<String>,
    config_watcher: Option<ConfigWatcher>,
    /// When to read the settings file again. `None` while it is unchanged.
    reload_due: Option<Instant>,
    /// When the process started, to report how long startup took.
    started: Instant,
    /// System fonts being loaded in the background for the first window.
    fonts: Option<JoinHandle<Fonts>>,
    /// The menu bar, on an OS that has one.
    menu: Option<Menu>,
    /// Watches the CPU while the window titles tell about it.
    cpu_watch: Option<CpuWatch>,
    /// The process that keeps the CPU busy, for the windows to tell.
    hog: Option<Hog>,
    /// What the command line asked of the first window, until it opens.
    start: Option<cli::Args>,
    /// Where the windows are kept between runs, if the OS has a place for it.
    session_path: Option<PathBuf>,
    /// Why the first window could not open.
    failure: Option<anyhow::Error>,
    windows: HashMap<WindowId, Window>,
}

impl App {
    pub fn new(event_loop: &EventLoop<UserEvent>, start: cli::Args, started: Instant) -> Self {
        let config_path = config::path();
        let loaded = match &config_path {
            Some(path) => config::load(path, &Config::default()),
            None => config::Loaded {
                config: Config::default(),
                problems: Vec::new(),
            },
        };
        let config = loaded.config;
        // Scanning the system fonts is the slowest part of startup; do it while
        // winit and the window come up.
        let fonts = spawn_font_loader(&config);
        Self {
            proxy: event_loop.create_proxy(),
            config,
            config_path,
            config_problems: loaded.problems,
            config_watcher: None,
            reload_due: None,
            started,
            fonts,
            menu: None,
            cpu_watch: None,
            hog: None,
            start: Some(start),
            session_path: session::path(),
            failure: None,
            windows: HashMap::new(),
        }
    }

    /// Why the app could not start, once the event loop is over.
    pub fn take_failure(&mut self) -> Option<anyhow::Error> {
        self.failure.take()
    }

    /// Build the menu bar, showing the shortcuts of the current key bindings.
    fn install_menu(&mut self) {
        let keybinds = Keybinds::new(&self.config.keybinds);
        self.menu = Menu::install(self.proxy.clone(), &keybinds);
    }

    /// The window the user is working in: the focused one, else any.
    fn active_window(&self) -> Option<WindowId> {
        self.windows
            .values()
            .find(|window| window.is_focused())
            .or_else(|| self.windows.values().next())
            .map(Window::id)
    }

    /// Open a window: the first one, another next to the window `from`, or
    /// one of the last session as it was.
    fn open_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        from: Option<WindowId>,
        saved: Option<WindowState>,
    ) -> Result<()> {
        let from = from.and_then(|id| self.windows.get(&id));
        let fonts = match (self.fonts.take(), from.or(self.windows.values().next())) {
            (Some(loader), _) => loader
                .join()
                .map_err(|_| anyhow!("the font loader panicked"))?,
            // The fonts are already known; scanning them again would take long.
            (None, Some(window)) => window.fonts_for_new_window(),
            (None, None) => load_fonts(&self.config),
        };
        let opening = match saved {
            Some(state) => Opening::Restore(state),
            None => Opening::New {
                position: from.and_then(Window::position_for_new_window),
                // Only the first window starts the way the command line says.
                start: self.start.take().unwrap_or_default(),
            },
        };
        let fonts_ready = self.started.elapsed();
        let started = Instant::now();
        let mut window = Window::new(event_loop, self.proxy.clone(), &self.config, fonts, opening)?;
        window.set_hog(self.hog.clone());
        if self.windows.is_empty() {
            log::debug!(
                "window ready {:?} after launch (fonts at {fonts_ready:?})",
                self.started.elapsed()
            );
        } else {
            log::debug!("window opened in {:?}", started.elapsed());
        }
        self.windows.insert(window.id(), window);
        Ok(())
    }

    /// Open the windows of the first run, or those of the last session again
    /// if the settings say so and the command line asks for nothing else.
    fn open_first_windows(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let asked = self
            .start
            .as_ref()
            .is_some_and(|start| *start != cli::Args::default());
        let saved = match &self.session_path {
            Some(path) if self.config.restore_session && !asked => session::load(path).windows,
            _ => Vec::new(),
        };
        for state in saved {
            if let Err(err) = self.open_window(event_loop, None, Some(state)) {
                log::error!("failed to reopen a window: {err:#}");
            }
        }
        if self.windows.is_empty() {
            self.open_window(event_loop, None, None)?;
        }
        self.start = None;
        Ok(())
    }

    /// Keep `windows` to open them again next time; or, if the settings say
    /// not to, forget the last session.
    fn save_session<'a>(&self, windows: impl IntoIterator<Item = &'a Window>) {
        let Some(path) = &self.session_path else {
            return;
        };
        let saved = if self.config.restore_session {
            let mut windows: Vec<&Window> = windows.into_iter().collect();
            // Opened in the order they were last used in, the window in front
            // comes back in front.
            windows.sort_by_key(|window| window.last_focused());
            let session = Session {
                windows: windows.into_iter().map(Window::state).collect(),
            };
            session::save(path, &session)
        } else {
            session::forget(path)
        };
        if let Err(err) = saved {
            log::warn!("cannot keep the session in {}: {err}", path.display());
        }
    }

    /// Start noticing when the settings file is saved.
    fn watch_config(&mut self) {
        let Some(path) = self.config_path.clone() else {
            return;
        };
        let proxy = self.proxy.clone();
        let changed = move || {
            // Fails only once the app is shutting down.
            let _ = proxy.send_event(UserEvent::ConfigChanged);
        };
        match ConfigWatcher::new(path, changed) {
            Ok(watcher) => self.config_watcher = Some(watcher),
            Err(err) => log::warn!("the settings file is not watched: {err}"),
        }
    }

    /// Watch the CPU while the window titles are to tell about it, and only
    /// then.
    fn watch_cpu(&mut self) {
        match (self.config.title_status, &self.cpu_watch) {
            (true, None) => self.cpu_watch = CpuWatch::start(self.proxy.clone()),
            (false, Some(_)) => {
                self.cpu_watch = None;
                self.set_hog(None);
            }
            _ => (),
        }
    }

    fn set_hog(&mut self, hog: Option<Hog>) {
        for window in self.windows.values_mut() {
            window.set_hog(hog.clone());
        }
        self.hog = hog;
    }

    /// Tell the user what is wrong with the settings, in every window.
    fn report_config_problems(&mut self, mut problems: Vec<String>) {
        for problem in &problems {
            log::warn!("config.toml: {problem}");
        }
        // Known only to a window: its fonts are loaded.
        problems.extend(self.windows.values().find_map(Window::font_problem));
        if let Some(text) = toast::summary(&problems) {
            for window in self.windows.values_mut() {
                window.notify(text.clone());
            }
        }
    }

    /// Read the settings file again and bring every window up to date.
    fn reload_config(&mut self) {
        let Some(path) = &self.config_path else {
            return;
        };
        if let Some(watcher) = &mut self.config_watcher {
            // The directory of the file may be new.
            watcher.rearm();
        }
        let loaded = config::load(path, &self.config);
        if loaded.config != self.config {
            log::debug!("settings changed");
            let keybinds_changed = loaded.config.keybinds != self.config.keybinds;
            self.config = loaded.config;
            for window in self.windows.values_mut() {
                window.apply_config(&self.config);
            }
            if keybinds_changed {
                self.install_menu();
            }
            self.watch_cpu();
        }
        self.report_config_problems(loaded.problems);
    }

    /// Open the settings file in an editor; without a file, start one from
    /// the example. `id` is the window the user asked in.
    fn open_config(&mut self, id: WindowId) {
        let created = self
            .config_path
            .clone()
            .context("this system has no place for a settings file")
            .and_then(|path| {
                config::create(&path)
                    .with_context(|| format!("cannot create {}", path.display()))?;
                Ok(path)
            });
        if created.is_ok()
            && let Some(watcher) = &mut self.config_watcher
        {
            watcher.rearm();
        }
        self.open_in_editor(id, created);
    }

    /// Open every setting of this version at its default in an editor,
    /// written anew so that settings added since the user's file was made
    /// show too. `id` is the window the user asked in.
    fn open_default_config(&mut self, id: WindowId) {
        let written = config::defaults_path()
            .context("this system has no place for the default settings")
            .and_then(|path| {
                config::write_defaults(&path, self.config_path.as_deref())
                    .with_context(|| format!("cannot write {}", path.display()))?;
                Ok(path)
            });
        self.open_in_editor(id, written);
    }

    /// Open `file` in the editor the OS uses for text, or tell in window `id`
    /// why there is no file.
    fn open_in_editor(&mut self, id: WindowId, file: Result<PathBuf>) {
        match file {
            Ok(path) => {
                // Starting the editor can take a moment.
                let opener = thread::Builder::new().name("open in editor".to_owned());
                let opened = opener.spawn(move || {
                    if let Err(err) = platform::open_text_file(&path) {
                        log::warn!("cannot open {}: {err}", path.display());
                    }
                });
                if let Err(err) = opened {
                    log::warn!("cannot open the editor: {err}");
                }
            }
            Err(err) => {
                log::warn!("{err:#}");
                if let Some(window) = self.windows.get_mut(&id) {
                    window.notify(format!("{err:#}"));
                }
            }
        }
    }

    /// Do what a window asked for while handling an event, and close it if
    /// its last tab went.
    fn serve_window(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        match self.windows.get_mut(&id).and_then(Window::take_request) {
            Some(Request::NewWindow) => {
                if let Err(err) = self.open_window(event_loop, Some(id), None) {
                    log::error!("failed to open a window: {err:#}");
                }
            }
            Some(Request::OpenConfig) => self.open_config(id),
            Some(Request::OpenDefaultConfig) => self.open_default_config(id),
            Some(Request::Quit) => {
                let programs: Vec<String> = self
                    .windows
                    .values()
                    .flat_map(Window::running_programs)
                    .collect();
                if programs.is_empty() {
                    self.quit(event_loop);
                    return;
                }
                if let Some(window) = self.windows.get_mut(&id) {
                    window.ask_quit(&programs);
                }
            }
            Some(Request::QuitNow) => {
                self.quit(event_loop);
                return;
            }
            None => (),
        }
        // Closing the last tab (from a key binding) closes the window.
        if self.windows.get(&id).is_some_and(Window::should_close) {
            self.close_window(event_loop, id);
        }
    }

    /// Close every window, which hangs up every shell, and end the app.
    fn quit(&mut self, event_loop: &ActiveEventLoop) {
        self.save_session(self.windows.values());
        self.windows.clear();
        event_loop.exit();
    }

    fn close_window(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        // Closing the last window quits: it is the one to open next time.
        if self.windows.len() == 1 {
            self.save_session(self.windows.get(&id));
        }
        self.windows.remove(&id);
        if self.windows.is_empty() {
            event_loop.exit();
        }
    }
}

fn load_fonts(config: &Config) -> Fonts {
    Fonts::load(&config.font, config.font_size, config.line_height)
}

fn spawn_font_loader(config: &Config) -> Option<JoinHandle<Fonts>> {
    let config = config.clone();
    thread::Builder::new()
        .name("font loader".to_owned())
        .spawn(move || load_fonts(&config))
        .context("failed to start the font loader thread")
        .inspect_err(|err| log::warn!("{err:#}"))
        .ok()
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if !self.windows.is_empty() {
            return;
        }
        if let Err(err) = self.open_first_windows(event_loop) {
            self.failure = Some(err);
            event_loop.exit();
            return;
        }
        self.install_menu();
        let problems = std::mem::take(&mut self.config_problems);
        self.report_config_problems(problems);
        self.watch_config();
        self.watch_cpu();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::ConfigChanged => self.reload_due = Some(Instant::now() + RELOAD_DELAY),
            UserEvent::Wakeup(id, pane) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.on_wakeup(pane);
                }
            }
            UserEvent::Term(id, pane, event) => {
                // The window closes when the shell in its last pane exits.
                let close = self.windows.get_mut(&id).is_some_and(|window| {
                    window.on_term_event(pane, event);
                    window.should_close()
                });
                if close {
                    self.close_window(event_loop, id);
                }
            }
            UserEvent::Menu(action) => {
                let Some(id) = self.active_window() else {
                    return;
                };
                if let Some(window) = self.windows.get_mut(&id) {
                    window.on_menu(action);
                }
                self.serve_window(event_loop, id);
            }
            // A watch stopped a moment ago may still have had something to say.
            UserEvent::Cpu(hog) if self.cpu_watch.is_some() => self.set_hog(hog),
            UserEvent::Cpu(_) => (),
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // The OS ends the app without asking it to close its windows first
        // (logging out, restarting, Quit in the Dock): they are still here.
        if !self.windows.is_empty() {
            self.save_session(self.windows.values());
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Sleep until the next timer (cursor blink, visual bell), or indefinitely.
        let now = Instant::now();
        if self.reload_due.is_some_and(|due| now >= due) {
            self.reload_due = None;
            self.reload_config();
        }
        let next = self
            .windows
            .values_mut()
            .filter_map(|window| window.tick(now))
            .chain(self.reload_due)
            .min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => window.on_close_requested(),
            WindowEvent::RedrawRequested => window.redraw(),
            WindowEvent::Resized(size) => window.on_resize(size),
            WindowEvent::Moved(_) => window.on_moved(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                window.on_scale_factor(scale_factor);
            }
            WindowEvent::ModifiersChanged(modifiers) => window.on_modifiers(modifiers.state()),
            WindowEvent::KeyboardInput { event, .. } => window.on_key(&event),
            WindowEvent::Ime(event) => window.on_ime(event),
            WindowEvent::MouseWheel { delta, .. } => window.on_mouse_wheel(delta),
            WindowEvent::CursorMoved { position, .. } => window.on_cursor_moved(position),
            WindowEvent::CursorLeft { .. } => window.on_cursor_left(),
            WindowEvent::MouseInput { state, button, .. } => window.on_mouse_button(state, button),
            WindowEvent::Focused(focused) => window.on_focus(focused),
            WindowEvent::ThemeChanged(_) => window.on_system_theme(),
            WindowEvent::Occluded(occluded) => window.on_occluded(occluded),
            _ => (),
        }
        self.serve_window(event_loop, id);
    }
}
