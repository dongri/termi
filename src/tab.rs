//! Tabs: each holds a tree of panes. Also the geometry of the tab bar.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::pane::tree::{Layout, PaneTree};
use crate::pane::{Pane, PaneId, Rect};
use crate::platform::Foreground;

/// Title of a tab when nothing better is known.
pub const DEFAULT_TITLE: &str = "Termi";
/// Between what a tab is about and what runs in it: `api · vim`.
pub const TITLE_SEPARATOR: &str = " · ";
/// Working directories whose repository has been looked up are remembered up
/// to this many; then the lot is forgotten.
const REPO_CACHE_LIMIT: usize = 512;

// Tab bar dimensions in logical pixels.
pub const TAB_BAR_HEIGHT: f32 = 36.0;
/// Where the first tab starts, from the window's left edge.
pub const TAB_BAR_LEADING: f32 = 12.0;
const TAB_HEIGHT: f32 = 28.0;
pub const TAB_PADDING: f32 = 12.0;
const TAB_GAP: f32 = 4.0;
/// Height of the lines between tabs.
const TAB_DIVIDER_HEIGHT: f32 = 16.0;
/// Padding left when the tabs are squeezed to fit the window.
const TAB_MIN_PADDING: f32 = 4.0;
/// The dot that marks output in a background tab, and the space before it.
const DOT_SIZE: f32 = 5.0;
const DOT_GAP: f32 = 6.0;
/// Space between the three dots shown while a tab's shell starts up.
const LOADER_GAP: f32 = 4.0;
pub const LOADER_DOTS: usize = 3;
/// Least width of the corner that holds the tab's shortcut, and the close
/// button while the pointer is over the tab, in cells.
const CORNER_CELLS: f32 = 2.0;
/// Fewest cells of title a tab keeps its corner for; narrower tabs give the
/// whole width to the title.
const CORNER_MIN_TITLE_CELLS: f32 = 4.0;
/// Space between the keys of a tab's shortcut, as between `⌘` and `1`: the
/// symbol fills its cell and would touch the key otherwise.
pub const KEYS_GAP: f32 = 3.0;

/// Width of a shortcut drawn with `gap` between its keys.
pub fn keys_width(keys: &str, cell: f32, gap: f32) -> f32 {
    let mut count: usize = 0;
    let mut cells = 0;
    for key in keys.chars() {
        let width = key.width().unwrap_or(0);
        if width > 0 {
            count += 1;
            cells += width;
        }
    }
    cells as f32 * cell + count.saturating_sub(1) as f32 * gap
}

pub struct Tab {
    pub panes: HashMap<PaneId, Pane>,
    /// How the tab's area is divided among the panes, and which one has the focus.
    pub tree: PaneTree,
    /// Where the visible panes are, as of the last layout.
    pub layout: Layout,
    /// Title shown in the tab bar.
    pub title: String,
    /// The program running in the focused pane, shown after the title when
    /// there is room.
    pub detail: Option<String>,
    /// A name the user gave the tab, shown instead of the automatic title.
    pub custom_title: Option<String>,
    /// Something was printed while the tab was in the background.
    pub activity: bool,
    /// When something was last printed in the tab.
    pub last_output: Option<Instant>,
    /// The program the focused pane's shell is running.
    pub job: Option<Job>,
    /// The program that ended while the tab was out of sight, while that is
    /// worth telling.
    pub finished: Option<Finished>,
}

/// A program a tab's shell is running.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub program: String,
    /// When it was first seen running.
    pub started: Instant,
    /// How far it says it is, from 0 to 1, while the tab is out of sight.
    pub progress: Option<f32>,
    /// It takes the whole screen, like an editor: something to use rather
    /// than work to wait for.
    pub full_screen: bool,
}

/// A program that ended while its tab was out of sight.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub program: String,
    /// How long it ran, as far as was seen.
    pub took: Duration,
    /// When to stop telling.
    pub until: Instant,
}

impl Tab {
    pub fn new(id: PaneId, pane: Pane) -> Self {
        Self::with_panes(PaneTree::new(id), HashMap::from([(id, pane)]))
    }

    /// A tab of panes already arranged in `tree`.
    pub fn with_panes(tree: PaneTree, panes: HashMap<PaneId, Pane>) -> Self {
        Self {
            panes,
            tree,
            layout: Layout::default(),
            title: DEFAULT_TITLE.to_owned(),
            detail: None,
            custom_title: None,
            activity: false,
            last_output: None,
            job: None,
            finished: None,
        }
    }

    /// The pane that receives input.
    pub fn focused(&self) -> Option<&Pane> {
        self.panes.get(&self.tree.focus())
    }

    /// The shell of the focused pane is still starting up: the tab shows the
    /// loader in place of its title.
    pub fn loading(&mut self, now: Instant) -> bool {
        self.panes
            .get_mut(&self.tree.focus())
            .is_some_and(|pane| pane.starting(now))
    }

    /// What the tab should be called: the name the user gave it, else the title
    /// its focused pane's application set, else the repository or directory
    /// its shell is in, with the program running there as the detail.
    pub fn current_title(&self, home: Option<&Path>, repos: &mut RepoCache) -> Title {
        if let Some(title) = &self.custom_title {
            return Title::plain(title);
        }
        let Some(pane) = self.focused() else {
            return Title::plain(DEFAULT_TITLE);
        };
        title_for(
            pane.title.as_deref(),
            pane.foreground().as_ref(),
            home,
            repos,
        )
    }

    /// Title and detail together, for the window.
    pub fn full_title(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{}{TITLE_SEPARATOR}{detail}", self.title),
            None => self.title.clone(),
        }
    }
}

/// What a tab is called, before tabs of the same name are told apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub name: String,
    /// The program running, when it is not the shell.
    pub detail: Option<String>,
    /// The directory `name` is that of.
    pub path: Option<PathBuf>,
}

impl Title {
    fn plain(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            detail: None,
            path: None,
        }
    }
}

/// Repository roots by working directory, so that a title costs no file
/// system calls after the first look at a directory.
#[derive(Default)]
pub struct RepoCache(HashMap<PathBuf, Option<PathBuf>>);

impl RepoCache {
    /// The root of the repository `dir` is in: its nearest ancestor holding
    /// `.git`. The home directory and the root do not count, so that a
    /// repository kept in the home directory does not name every tab.
    pub fn root(&mut self, dir: &Path, home: Option<&Path>) -> Option<PathBuf> {
        if self.0.len() >= REPO_CACHE_LIMIT {
            self.0.clear();
        }
        self.0
            .entry(dir.to_owned())
            .or_insert_with(|| find_repo_root(dir, home))
            .clone()
    }
}

fn find_repo_root(dir: &Path, home: Option<&Path>) -> Option<PathBuf> {
    dir.ancestors()
        .take_while(|dir| Some(*dir) != home && dir.parent().is_some())
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

fn title_for(
    set: Option<&str>,
    foreground: Option<&Foreground>,
    home: Option<&Path>,
    repos: &mut RepoCache,
) -> Title {
    // A shell's own `user@host:path` title (oh-my-zsh, bash's default PS1)
    // says less than the repository name; a program's, or a remote shell's
    // through ssh, is kept.
    let at_prompt = foreground.is_some_and(|foreground| foreground.is_shell);
    if let Some(title) = set
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .filter(|title| !(at_prompt && is_user_at_host(title)))
    {
        return Title::plain(title);
    }
    let Some(foreground) = foreground else {
        return Title::plain(DEFAULT_TITLE);
    };
    let name = foreground
        .name
        .as_deref()
        // A login shell is named `-zsh`.
        .map(|name| name.trim_start_matches('-'))
        .filter(|name| !name.is_empty());
    let Some(cwd) = &foreground.cwd else {
        return Title::plain(name.unwrap_or(DEFAULT_TITLE));
    };
    let path = repos.root(cwd, home).unwrap_or_else(|| cwd.clone());
    Title {
        name: directory_name(&path, home),
        detail: name.filter(|_| !foreground.is_shell).map(str::to_owned),
        path: Some(path),
    }
}

/// Whether `title` is of the form `user@host:…`.
fn is_user_at_host(title: &str) -> bool {
    let Some((user, rest)) = title.split_once('@') else {
        return false;
    };
    let Some((host, _)) = rest.split_once(':') else {
        return false;
    };
    let plain = |part: &str| !part.is_empty() && !part.contains(char::is_whitespace);
    plain(user) && plain(host)
}

/// Give tabs named after different directories of the same name their
/// parent's name too: `shop/web` and `blog/web`.
pub fn tell_apart(titles: &mut [Title], home: Option<&Path>) {
    let clashes: Vec<bool> = titles
        .iter()
        .map(|title| {
            title.path.as_ref().is_some_and(|path| {
                titles.iter().any(|other| {
                    other.name == title.name && other.path.as_ref().is_some_and(|p| p != path)
                })
            })
        })
        .collect();
    for (title, _) in titles.iter_mut().zip(clashes).filter(|(_, clash)| *clash) {
        let Some(parent) = title.path.as_ref().and_then(|path| path.parent()) else {
            continue;
        };
        let parent = directory_name(parent, home);
        title.name = if parent == "/" {
            format!("/{}", title.name)
        } else {
            format!("{parent}/{}", title.name)
        };
    }
}

/// Last component of a directory, with `~` for the home directory.
fn directory_name(path: &Path, home: Option<&Path>) -> String {
    if Some(path) == home {
        return "~".to_owned();
    }
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `title · detail` when both fit in `cells` columns, else `title` alone,
/// shortened if even that does not fit.
fn fit_with_detail(title: &str, detail: Option<&str>, cells: usize) -> String {
    if let Some(detail) = detail {
        let full = format!("{title}{TITLE_SEPARATOR}{detail}");
        if full.width() <= cells {
            return full;
        }
    }
    fit(title, cells)
}

/// Shorten `title` to at most `cells` columns, ending in `…` if anything was cut.
fn fit(title: &str, cells: usize) -> String {
    if title.width() <= cells {
        return title.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    // Leave a column for the ellipsis.
    let room = cells.saturating_sub(1);
    for ch in title.chars() {
        let width = ch.width().unwrap_or(0);
        if used + width > room {
            break;
        }
        out.push(ch);
        used += width;
    }
    if cells > 0 {
        out.push('…');
    }
    out
}

/// What the tab bar's layout depends on, in physical pixels.
#[derive(Clone, Copy, Debug)]
pub struct TabBarMetrics {
    /// Width of the window.
    pub width: f32,
    /// Display scale factor.
    pub scale: f32,
    /// Where the first tab starts.
    pub leading: f32,
    /// Width of one character cell of the tab font.
    pub cell: f32,
}

/// What the bar shows for one tab.
#[derive(Clone, Copy, Debug, Default)]
pub struct TabItem<'a> {
    pub title: &'a str,
    /// Shown after the title when there is room for both.
    pub detail: Option<&'a str>,
    /// Something was printed in the background: show the output marker.
    pub marked: bool,
    /// The keys that select the tab.
    pub keys: Option<&'a str>,
    /// The shell is starting up: show the loader instead of the title.
    pub loading: bool,
}

/// One tab in the bar.
#[derive(Clone, Debug, PartialEq)]
pub struct TabSlot {
    pub rect: Rect,
    /// The title, shortened to fit.
    pub title: String,
    /// Where the title starts.
    pub text_x: f32,
    /// The output marker, if the tab has one.
    pub dot: Option<Rect>,
    /// The three dots shown instead of the title while the shell starts up.
    pub loader: Option<[Rect; LOADER_DOTS]>,
    /// The keys that select the tab, shown in its right corner, and where.
    pub shortcut: Option<(String, f32)>,
    /// The close button, shown while the pointer is over the tab in place of
    /// the shortcut. A title that reaches into it (in a tab squeezed to fit)
    /// is cut short meanwhile.
    pub close: Rect,
}

impl TabSlot {
    /// The slot moved `dx` to the right.
    pub fn shifted(&self, dx: f32) -> Self {
        let moved = |rect: &Rect| Rect::new(rect.x + dx, rect.y, rect.width, rect.height);
        Self {
            rect: moved(&self.rect),
            title: self.title.clone(),
            text_x: self.text_x + dx,
            dot: self.dot.as_ref().map(moved),
            loader: self.loader.map(|dots| dots.map(|dot| moved(&dot))),
            shortcut: self
                .shortcut
                .as_ref()
                .map(|(keys, x)| (keys.clone(), x + dx)),
            close: moved(&self.close),
        }
    }
}

/// What a point in the tab bar is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabHit {
    Tab(usize),
    Close(usize),
    /// The `+` button.
    New,
    /// Empty space.
    Bar,
}

/// Geometry of the tab bar, in physical pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabBar {
    pub rect: Rect,
    pub tabs: Vec<TabSlot>,
    /// The `+` button.
    pub plus: Rect,
}

impl TabBar {
    /// Height of the bar in physical pixels.
    pub fn height(scale: f32) -> f32 {
        (TAB_BAR_HEIGHT * scale).round()
    }

    pub fn layout<'a>(
        tabs: impl IntoIterator<Item = TabItem<'a>>,
        metrics: &TabBarMetrics,
    ) -> Self {
        let px = |logical: f32| (logical * metrics.scale).round();
        let height = Self::height(metrics.scale);
        let (padding, gap) = (px(TAB_PADDING), px(TAB_GAP));
        let (tab_height, dot, dot_gap) = (px(TAB_HEIGHT), px(DOT_SIZE), px(DOT_GAP));
        let cell = metrics.cell.max(1.0);
        let top = ((height - tab_height) / 2.0).round();

        let tabs: Vec<TabItem<'_>> = tabs.into_iter().collect();
        let count = tabs.len().max(1) as f32;
        let plus_width = 2.0 * padding + cell;
        // The tabs share what is left of the bar after the `+` button, the
        // gaps and a margin on the right, equally.
        let room = metrics.width - metrics.leading - padding - plus_width - gap * count;
        let share = (room / count).floor();
        let extra = |marked: bool| if marked { dot_gap + dot } else { 0.0 };

        let mut x = metrics.leading;
        let mut slots = Vec::with_capacity(tabs.len());
        for TabItem {
            title,
            detail,
            marked,
            keys,
            loading,
        } in tabs
        {
            let smallest = cell + 2.0 * px(TAB_MIN_PADDING) + extra(marked);
            let width = share.max(smallest);
            let rect = Rect::new(x, top, width, tab_height);
            // The padding gives way before the title's first character does.
            let side = if width - extra(marked) - 2.0 * padding >= cell {
                padding
            } else {
                px(TAB_MIN_PADDING)
            };
            // The right corner holds the shortcut, unless the tab is too narrow
            // to show a title next to it.
            let keys_width = keys.map_or(0.0, |keys| keys_width(keys, cell, px(KEYS_GAP)));
            let corner = keys_width.max(CORNER_CELLS * cell);
            let roomy = width - 2.0 * padding - corner - dot_gap - extra(marked)
                >= CORNER_MIN_TITLE_CELLS * cell;
            let (close, title_right) = if roomy {
                let close = Rect::new(rect.right() - padding - corner, top, corner, tab_height);
                (close, close.x - dot_gap)
            } else {
                let close_width = (CORNER_CELLS * cell).min(width);
                let close = Rect::new(rect.right() - close_width, top, close_width, tab_height);
                (close, rect.right() - side)
            };
            let shortcut = keys
                .filter(|_| roomy)
                .map(|keys| (keys.to_owned(), rect.right() - padding - keys_width));
            let cells = (((title_right - x - side - extra(marked)) / cell).floor() as usize).max(1);
            // The loader takes the title's place.
            let loader_gap = px(LOADER_GAP);
            let (title, text_width) = if loading {
                let width = LOADER_DOTS as f32 * dot + (LOADER_DOTS - 1) as f32 * loader_gap;
                (String::new(), width)
            } else {
                let title = fit_with_detail(title, detail, cells);
                let width = title.width() as f32 * cell;
                (title, width)
            };
            // Title and marker centered together, moved left of the corner if
            // they would reach into it.
            let centered = x + ((width - extra(marked) - text_width) / 2.0).floor();
            let text_x = centered
                .min(title_right - extra(marked) - text_width)
                .max(x + side);
            let middle = top + tab_height / 2.0;
            let loader = loading.then(|| {
                std::array::from_fn(|n| {
                    let left = text_x + n as f32 * (dot + loader_gap);
                    Rect::new(left, (middle - dot / 2.0).round(), dot, dot)
                })
            });
            let dot = marked.then(|| {
                Rect::new(
                    text_x + text_width + dot_gap,
                    (middle - dot / 2.0).round(),
                    dot,
                    dot,
                )
            });
            slots.push(TabSlot {
                rect,
                title,
                text_x,
                dot,
                loader,
                shortcut,
                close,
            });
            x += width + gap;
        }

        Self {
            rect: Rect::new(0.0, 0.0, metrics.width, height),
            tabs: slots,
            plus: Rect::new(x, top, plus_width, tab_height),
        }
    }

    /// The faint lines between neighboring tabs, `line` pixels wide. None
    /// touches the `active` tab, whose background sets it apart already.
    pub fn dividers(&self, active: usize, line: f32, scale: f32) -> Vec<Rect> {
        let height = (TAB_DIVIDER_HEIGHT * scale).round();
        self.tabs
            .windows(2)
            .enumerate()
            .filter(|&(left, _)| left != active && left + 1 != active)
            .map(|(_, pair)| {
                let (left, right) = (&pair[0].rect, &pair[1].rect);
                let x = left.right() + ((right.x - left.right() - line) / 2.0).round();
                let y = left.y + ((left.height - height) / 2.0).round();
                Rect::new(x, y, line, height)
            })
            .collect()
    }

    /// What is at a point. `None` outside the bar.
    pub fn hit(&self, x: f32, y: f32) -> Option<TabHit> {
        if !self.rect.contains(x, y) {
            return None;
        }
        // Anywhere above or below a tab counts as the tab: easier to hit.
        let within = |rect: &Rect| x >= rect.x && x < rect.right();
        let hit = self
            .tabs
            .iter()
            .enumerate()
            .find(|(_, slot)| within(&slot.rect))
            .map(|(index, slot)| {
                if slot.close.contains(x, y) {
                    TabHit::Close(index)
                } else {
                    TabHit::Tab(index)
                }
            });
        Some(hit.unwrap_or(if within(&self.plus) {
            TabHit::New
        } else {
            TabHit::Bar
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const METRICS: TabBarMetrics = TabBarMetrics {
        width: 900.0,
        scale: 1.0,
        leading: 85.0,
        cell: 8.0,
    };

    fn item<'a>(title: &'a str, marked: bool, keys: Option<&'a str>) -> TabItem<'a> {
        TabItem {
            title,
            detail: None,
            marked,
            keys,
            loading: false,
        }
    }

    fn plain(name: &str) -> Title {
        Title::plain(name)
    }

    fn named(name: &str, detail: Option<&str>, path: &str) -> Title {
        Title {
            name: name.to_owned(),
            detail: detail.map(str::to_owned),
            path: Some(PathBuf::from(path)),
        }
    }

    fn foreground(name: &str, cwd: &str, is_shell: bool) -> Foreground {
        Foreground {
            name: Some(name.to_owned()),
            cwd: Some(PathBuf::from(cwd)),
            is_shell,
        }
    }

    #[test]
    fn title_prefers_the_application_then_the_directory_with_the_program_as_detail() {
        let home = Path::new("/Users/me");
        let repos = &mut RepoCache::default();
        let shell = foreground("-zsh", "/Users/me/src/api", true);
        let vim = foreground("vim", "/Users/me/src/api", false);

        assert_eq!(
            title_for(Some("build log"), Some(&vim), Some(home), repos),
            plain("build log")
        );
        assert_eq!(
            title_for(Some("  "), Some(&vim), Some(home), repos),
            named("api", Some("vim"), "/Users/me/src/api")
        );
        // The shell's own boilerplate title gives way; a program's does not.
        let boilerplate = Some("me@laptop:~/src/api");
        assert_eq!(
            title_for(boilerplate, Some(&shell), Some(home), repos),
            named("api", None, "/Users/me/src/api")
        );
        let ssh = foreground("ssh", "/Users/me/src/api", false);
        assert_eq!(
            title_for(Some("me@prod:~"), Some(&ssh), Some(home), repos),
            plain("me@prod:~")
        );
        assert_eq!(
            title_for(Some("deploy notes"), Some(&shell), Some(home), repos),
            plain("deploy notes")
        );
        assert_eq!(
            title_for(None, Some(&shell), Some(home), repos),
            named("api", None, "/Users/me/src/api")
        );
        assert_eq!(
            title_for(
                None,
                Some(&foreground("-zsh", "/Users/me", true)),
                Some(home),
                repos
            ),
            named("~", None, "/Users/me")
        );
        assert_eq!(
            title_for(None, Some(&foreground("zsh", "/", true)), Some(home), repos),
            named("/", None, "/")
        );
        let lost = Foreground {
            name: Some("-zsh".to_owned()),
            cwd: None,
            is_shell: true,
        };
        assert_eq!(
            title_for(None, Some(&lost), Some(home), repos),
            plain("zsh")
        );
        assert_eq!(
            title_for(None, None, Some(home), repos),
            plain(DEFAULT_TITLE)
        );
    }

    #[test]
    fn a_directory_inside_a_repository_is_named_after_the_repository() {
        let base = std::env::temp_dir().join(format!("termi-title-{}", std::process::id()));
        let deep = base.join("repo/src/deep");
        let plain_dir = base.join("plain");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(base.join("repo/.git")).unwrap();
        std::fs::create_dir_all(&plain_dir).unwrap();
        // A repository in the home directory itself does not count.
        std::fs::create_dir_all(base.join(".git")).unwrap();

        let repos = &mut RepoCache::default();
        let home = Some(base.as_path());
        assert_eq!(repos.root(&deep, home), Some(base.join("repo")));
        assert_eq!(repos.root(&plain_dir, home), None);
        assert_eq!(repos.root(&base, home), None);
        let title = title_for(
            None,
            Some(&foreground("vim", deep.to_str().unwrap(), false)),
            home,
            repos,
        );
        assert_eq!(title.name, "repo");
        assert_eq!(title.detail.as_deref(), Some("vim"));
        assert_eq!(title.path, Some(base.join("repo")));
        // Remembered: the directory can be gone by the next look.
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(repos.root(&deep, home), Some(base.join("repo")));
    }

    #[test]
    fn tabs_of_the_same_name_in_different_places_are_told_apart_by_their_parent() {
        let home = Path::new("/Users/me");
        let mut titles = vec![
            named("web", None, "/Users/me/shop/web"),
            named("web", Some("vim"), "/Users/me/blog/web"),
            named("web", None, "/Users/me/shop/web"),
            named("web", None, "/Users/me/web"),
            named("api", None, "/Users/me/shop/api"),
            plain("web"),
        ];
        tell_apart(&mut titles, Some(home));
        let names: Vec<&str> = titles.iter().map(|title| title.name.as_str()).collect();
        assert_eq!(
            names,
            ["shop/web", "blog/web", "shop/web", "~/web", "api", "web"]
        );
        assert_eq!(titles[1].detail.as_deref(), Some("vim"));

        // The same directory twice is the same place.
        let mut titles = vec![
            named("web", None, "/Users/me/shop/web"),
            named("web", Some("go"), "/Users/me/shop/web"),
        ];
        tell_apart(&mut titles, Some(home));
        assert_eq!(titles[0].name, "web");
        assert_eq!(titles[1].name, "web");
    }

    #[test]
    fn a_user_at_host_title_is_recognized() {
        assert!(is_user_at_host("dongri@mac:~/go/src"));
        assert!(is_user_at_host("me@host: ~"));
        assert!(!is_user_at_host("mail me@example.com: now"));
        assert!(!is_user_at_host("@host:x"));
        assert!(!is_user_at_host("api"));
        assert!(!is_user_at_host("user@host"));
    }

    #[test]
    fn the_detail_is_dropped_before_the_title_is_shortened() {
        assert_eq!(fit_with_detail("api", Some("vim"), 9), "api · vim");
        assert_eq!(fit_with_detail("api", Some("vim"), 8), "api");
        assert_eq!(fit_with_detail("api", None, 2), "a…");
        assert_eq!(fit_with_detail("kubernetes", Some("vim"), 5), "kube…");
    }

    #[test]
    fn long_titles_end_in_an_ellipsis() {
        assert_eq!(fit("api", 5), "api");
        assert_eq!(fit("kubernetes", 5), "kube…");
        // Wide characters take two columns each.
        assert_eq!(fit("日本語のタイトル", 7), "日本語…");
        assert_eq!(fit("日本語", 6), "日本語");
        assert_eq!(fit("abc", 1), "…");
    }

    #[test]
    fn tabs_share_the_bar_equally_with_the_plus_button_last() {
        let bar = TabBar::layout(
            [
                item("api", false, None),
                item("infra", true, None),
                item("~", false, None),
            ],
            &METRICS,
        );
        assert_eq!(bar.rect, Rect::new(0.0, 0.0, 900.0, 36.0));
        // (900 - 85 - 12 - 32 - 3 * 4) / 3 wide, vertically centered.
        assert_eq!(bar.tabs[0].rect, Rect::new(85.0, 4.0, 253.0, 28.0));
        // The title is centered: (253 - 3 * 8) / 2 in.
        assert_eq!(bar.tabs[0].text_x, 199.0);
        assert_eq!(bar.tabs[0].dot, None);
        // 4 px gap; the marker (6 + 5) is centered along with the title.
        assert_eq!(bar.tabs[1].rect, Rect::new(342.0, 4.0, 253.0, 28.0));
        assert_eq!(bar.tabs[1].text_x, 443.0);
        assert_eq!(bar.tabs[1].dot, Some(Rect::new(489.0, 16.0, 5.0, 5.0)));
        assert_eq!(bar.tabs[2].rect.x, 599.0);
        assert_eq!(bar.plus, Rect::new(856.0, 4.0, 32.0, 28.0));
        assert_eq!(bar.plus.right(), 900.0 - 12.0);
        // The close button sits inside the padding, two cells wide.
        assert_eq!(
            bar.tabs[0].close,
            Rect::new(338.0 - 12.0 - 16.0, 4.0, 16.0, 28.0)
        );
        assert_eq!(bar.tabs[0].shortcut, None);
    }

    #[test]
    fn the_shortcut_sits_in_the_right_corner_and_a_long_title_stays_clear_of_it() {
        let bar = TabBar::layout([item("api", false, Some("⌘1"))], &METRICS);
        let slot = &bar.tabs[0];
        // Right-aligned inside the padding; the close button covers it.
        assert_eq!(slot.shortcut, Some(("⌘1".to_owned(), 852.0 - 12.0 - 19.0)));
        assert_eq!(slot.close, Rect::new(852.0 - 12.0 - 19.0, 4.0, 19.0, 28.0));
        assert_eq!(slot.text_x, 199.0 + (767.0 - 253.0) / 2.0);

        let long = "x".repeat(200);
        let bar = TabBar::layout([item(long.as_str(), true, Some("⌘1"))], &METRICS);
        let slot = &bar.tabs[0];
        assert!(slot.title.ends_with('…'));
        assert!(slot.text_x >= 85.0 + 12.0);
        // Title, then the marker, then a gap before the corner.
        assert!(slot.dot.unwrap().right() <= slot.close.x - 6.0);
        assert!(slot.close.x - 6.0 - slot.dot.unwrap().right() < 8.0);
    }

    #[test]
    fn the_keys_of_a_shortcut_are_set_a_little_apart() {
        assert_eq!(keys_width("⌘1", 8.0, 3.0), 19.0);
        assert_eq!(keys_width("⇧⌘1", 8.0, 3.0), 30.0);
        assert_eq!(keys_width("1", 8.0, 3.0), 8.0);
        assert_eq!(keys_width("", 8.0, 3.0), 0.0);
    }

    #[test]
    fn a_narrow_tab_gives_its_corner_to_the_title() {
        let metrics = TabBarMetrics {
            width: 240.0,
            ..METRICS
        };
        let bar = TabBar::layout(
            [
                item("api", false, Some("⌘1")),
                item("infra", false, Some("⌘2")),
            ],
            &metrics,
        );
        assert_eq!(bar.tabs[0].shortcut, None);
        assert_eq!(bar.tabs[0].close.right(), bar.tabs[0].rect.right());
    }

    #[test]
    fn a_loading_tab_shows_three_dots_in_place_of_its_title() {
        let bar = TabBar::layout(
            [TabItem {
                title: "api",
                keys: Some("⌘1"),
                loading: true,
                ..TabItem::default()
            }],
            &METRICS,
        );
        let slot = &bar.tabs[0];
        assert_eq!(slot.title, "");
        // 3 dots of 5 px with 4 px between them, 23 px in all, centered.
        let dots = slot.loader.unwrap();
        assert_eq!(
            dots[0],
            Rect::new(85.0 + (767.0 - 23.0) / 2.0, 16.0, 5.0, 5.0)
        );
        assert_eq!(dots[1].x, dots[0].x + 9.0);
        assert_eq!(dots[2].x, dots[0].x + 18.0);
        assert_eq!(slot.shortcut, Some(("⌘1".to_owned(), 852.0 - 12.0 - 19.0)));
        assert_eq!(
            bar.tabs[0].shifted(10.0).loader.unwrap()[2].x,
            dots[2].x + 10.0
        );
    }

    #[test]
    fn a_shifted_slot_moves_as_a_whole() {
        let bar = TabBar::layout(
            [item("api", false, None), item("infra", true, Some("⌘2"))],
            &METRICS,
        );
        let slot = bar.tabs[1].shifted(-30.0);
        assert_eq!(slot.rect.x, bar.tabs[1].rect.x - 30.0);
        assert_eq!(slot.text_x, bar.tabs[1].text_x - 30.0);
        assert_eq!(slot.close.x, bar.tabs[1].close.x - 30.0);
        assert_eq!(
            slot.shortcut.as_ref().unwrap().1,
            bar.tabs[1].shortcut.as_ref().unwrap().1 - 30.0
        );
        assert_eq!(slot.dot.unwrap().x, bar.tabs[1].dot.unwrap().x - 30.0);
        assert_eq!(slot.title, bar.tabs[1].title);
    }

    #[test]
    fn a_single_tab_takes_the_whole_bar() {
        let bar = TabBar::layout([item("api", false, None)], &METRICS);
        assert_eq!(bar.tabs[0].rect, Rect::new(85.0, 4.0, 767.0, 28.0));
        assert_eq!(bar.plus.right(), 900.0 - 12.0);
    }

    #[test]
    fn hit_testing_finds_tabs_buttons_and_empty_space() {
        let bar = TabBar::layout(
            [item("api", false, None), item("infra", false, None)],
            &METRICS,
        );
        assert_eq!(bar.hit(100.0, 18.0), Some(TabHit::Tab(0)));
        // The margin above a tab still belongs to it.
        assert_eq!(bar.hit(100.0, 1.0), Some(TabHit::Tab(0)));
        let close = bar.tabs[1].close;
        assert_eq!(
            bar.hit(close.x + 2.0, close.y + 2.0),
            Some(TabHit::Close(1))
        );
        assert_eq!(bar.hit(bar.plus.x + 3.0, 18.0), Some(TabHit::New));
        assert_eq!(bar.hit(20.0, 18.0), Some(TabHit::Bar));
        // The margin to the right of the `+` button.
        assert_eq!(bar.hit(895.0, 18.0), Some(TabHit::Bar));
        assert_eq!(bar.hit(100.0, 36.0), None);
    }

    #[test]
    fn many_tabs_are_squeezed_to_fit_the_window() {
        let titles: Vec<String> = (0..20).map(|n| format!("project-{n}")).collect();
        let bar = TabBar::layout(
            titles
                .iter()
                .map(|title| item(title.as_str(), false, Some("⌘1"))),
            &METRICS,
        );
        assert_eq!(bar.tabs.len(), 20);
        assert!(bar.plus.right() <= METRICS.width, "{:?}", bar.plus);
        for (index, slot) in bar.tabs.iter().enumerate() {
            assert!(slot.title.ends_with('…'), "{:?}", slot.title);
            assert!(slot.text_x + slot.title.width() as f32 * METRICS.cell <= slot.rect.right());
            if index > 0 {
                assert!(slot.rect.x >= bar.tabs[index - 1].rect.right());
            }
        }
    }

    #[test]
    fn everything_scales_with_the_display() {
        let metrics = TabBarMetrics {
            width: 1800.0,
            scale: 2.0,
            leading: 170.0,
            cell: 16.0,
        };
        let bar = TabBar::layout([item("api", false, None)], &metrics);
        assert_eq!(bar.rect.height, 72.0);
        assert_eq!(bar.tabs[0].rect, Rect::new(170.0, 8.0, 1534.0, 56.0));
        assert_eq!(bar.tabs[0].text_x, 913.0);
    }

    #[test]
    fn dividers_stand_between_tabs_but_not_beside_the_active_one() {
        let items = ["a", "b", "c", "d"].map(|title| item(title, false, None));
        let bar = TabBar::layout(items, &METRICS);

        // Of a|b, b|c and c|d, the active b leaves only c|d.
        let dividers = bar.dividers(1, 1.0, 1.0);
        let (left, right) = (bar.tabs[2].rect, bar.tabs[3].rect);
        assert_eq!(
            dividers,
            vec![Rect::new(left.right() + 2.0, 10.0, 1.0, 16.0)]
        );
        assert!(dividers[0].right() <= right.x);
        // In the middle of the tabs' height.
        assert_eq!(
            dividers[0].y + dividers[0].height / 2.0,
            left.y + left.height / 2.0
        );

        assert_eq!(bar.dividers(0, 1.0, 1.0).len(), 2);
        assert_eq!(bar.dividers(3, 1.0, 1.0).len(), 2);
        let single = TabBar::layout([item("a", false, None)], &METRICS);
        assert!(single.dividers(0, 1.0, 1.0).is_empty());
    }
}
