//! What the window title tells besides the name of the tab shown: the process
//! that keeps the CPU busy, and the work going on in the tabs out of sight.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use winit::event_loop::EventLoopProxy;

use crate::app::UserEvent;
use crate::platform::{CpuMeter, ProcessLoad};

/// How often the CPU is looked at.
const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
/// A process is shown once it uses this much CPU (100 is a core)...
const SHOW_PERCENT: f32 = 80.0;
/// ...for this long, so that a moment's work does not show.
const SHOW_AFTER: Duration = Duration::from_secs(5);
/// It goes once it uses less than this...
const HIDE_PERCENT: f32 = 50.0;
/// ...for this long.
const HIDE_AFTER: Duration = Duration::from_secs(10);
/// A process that keeps the CPU busy this long is wanted.
const WANTED_AFTER: Duration = Duration::from_secs(5 * 60);

/// How long a tab's work that ended out of sight is reported.
pub const FINISHED_FOR: Duration = Duration::from_secs(10);
/// Work in a tab out of sight is reported while it prints something at
/// least this often; a program waiting for the user (an idle `ssh`, a REPL)
/// is not work.
pub const QUIET_FOR: Duration = Duration::from_secs(60);

/// Between the tab's name and the rest of the title.
const TITLE_SEPARATOR: &str = " — ";
/// Between the things the title tells.
const ITEM_SEPARATOR: &str = "  │  ";
/// The fan, turning clockwise.
const FAN: [char; 4] = ['◐', '◓', '◑', '◒'];
const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
/// Steps of the spinner a second: with the clock beside it, the title of
/// work going on changes once a second. Each change costs the OS a redraw of
/// the title bar, a few milliseconds of CPU.
const SPINNER_SPEED: f32 = 1.0;
/// Segments of a progress bar.
const PROGRESS_SEGMENTS: usize = 5;

/// The process that keeps the CPU busy.
#[derive(Clone, Debug, PartialEq)]
pub struct Hog {
    pub name: String,
    /// CPU it uses, 100 being a core.
    pub percent: f32,
    /// Since when it has been busy.
    pub since: Instant,
}

/// Decides which process to show from what is measured: one that stays busy,
/// for as long as it stays somewhat busy.
#[derive(Default)]
pub struct HogTracker {
    /// The busiest process while it uses enough to be shown, and since when.
    candidate: Option<(String, Instant)>,
    shown: Option<Hog>,
    /// Since when the process shown has used too little to stay.
    calm_since: Option<Instant>,
}

impl HogTracker {
    /// Take in the busiest process at `now` (`None` if the machine is idle)
    /// and say which one to show.
    pub fn update(&mut self, busiest: Option<&ProcessLoad>, now: Instant) -> Option<&Hog> {
        let busy = busiest.filter(|load| load.percent >= SHOW_PERCENT);
        match busy {
            Some(load) => {
                if self
                    .candidate
                    .as_ref()
                    .is_none_or(|(name, _)| *name != load.name)
                {
                    self.candidate = Some((load.name.clone(), now));
                }
            }
            None => self.candidate = None,
        }

        let shown_load = busiest.filter(|load| {
            self.shown
                .as_ref()
                .is_some_and(|shown| shown.name == load.name)
        });
        if let Some(load) = shown_load.filter(|load| load.percent >= HIDE_PERCENT) {
            self.calm_since = None;
            if let Some(shown) = &mut self.shown {
                shown.percent = load.percent;
            }
        } else if let Some(load) = busy.filter(|_| {
            self.candidate
                .as_ref()
                .is_some_and(|(_, since)| now.duration_since(*since) >= SHOW_AFTER)
        }) {
            // Another process took over: it is shown in its place.
            let since = self.candidate.as_ref().map_or(now, |(_, since)| *since);
            self.calm_since = None;
            self.shown = Some(Hog {
                name: load.name.clone(),
                percent: load.percent,
                since,
            });
        } else if self.shown.is_some() {
            let calm_since = *self.calm_since.get_or_insert(now);
            if now.duration_since(calm_since) >= HIDE_AFTER {
                self.shown = None;
                self.calm_since = None;
            } else if let (Some(shown), Some(load)) = (&mut self.shown, shown_load) {
                shown.percent = load.percent;
            }
        }
        self.shown.as_ref()
    }

    /// A process is busy enough to show, or shown.
    fn watching(&self) -> bool {
        self.candidate.is_some() || self.shown.is_some()
    }

    /// The least CPU the machine has to use, in cores, for a process worth
    /// looking up: none uses more than the machine.
    fn worth_looking(&self) -> f32 {
        if self.shown.is_some() {
            HIDE_PERCENT / 100.0
        } else {
            SHOW_PERCENT / 100.0
        }
    }
}

/// Watches the CPU on a thread of its own and tells the UI thread which
/// process keeps it busy. Stops when dropped.
pub struct CpuWatch {
    stop: Arc<AtomicBool>,
}

impl CpuWatch {
    pub fn start(proxy: EventLoopProxy<UserEvent>) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        thread::Builder::new()
            .name("cpu watch".to_owned())
            .spawn(move || watch_cpu(&proxy, &stopped))
            .inspect_err(|err| log::warn!("cannot start a thread to watch the CPU: {err}"))
            .ok()?;
        Some(Self { stop })
    }
}

impl Drop for CpuWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn watch_cpu(proxy: &EventLoopProxy<UserEvent>, stop: &AtomicBool) {
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let mut meter = CpuMeter::new();
    let mut tracker = HogTracker::default();
    let mut machine = meter.machine();
    let mut sent = None;
    let mut next_look = Instant::now();
    loop {
        thread::sleep(SAMPLE_INTERVAL);
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        let current = meter.machine();
        // The processes are looked at only while the machine is busy enough:
        // that costs more than asking how busy it is.
        let busy_cores = match (machine, current) {
            (Some(before), Some(after)) => after.busy_since(&before) * cores as f32,
            _ => 0.0,
        };
        machine = current;
        // While no process stands out, they are looked at less often where
        // that costs something.
        let look =
            busy_cores >= tracker.worth_looking() && (tracker.watching() || now >= next_look);
        let busiest = if look {
            next_look = now + CpuMeter::CALM_LOOK_EVERY;
            meter.busiest()
        } else {
            None
        };
        let shown = tracker.update(busiest.as_ref(), now).cloned();
        if shown != sent {
            sent = shown.clone();
            // Fails only once the app is shutting down.
            if proxy.send_event(UserEvent::Cpu(shown)).is_err() {
                return;
            }
        }
    }
}

/// How far a program is, from what it prints on the line the cursor is on,
/// where progress bars are drawn: the last percentage (`42%`), else the last
/// count (`45/180`). From 0 to 1.
pub fn progress(line: &str) -> Option<f32> {
    let chars: Vec<char> = line.chars().collect();
    let number_before = |end: usize| {
        let start = chars[..end]
            .iter()
            .rposition(|c| !(c.is_ascii_digit() || *c == '.'))
            .map_or(0, |position| position + 1);
        let text: String = chars[start..end].iter().collect();
        Some((start, text.parse::<f32>().ok()?))
    };

    let percent = (0..chars.len())
        .rev()
        .filter(|&index| chars[index] == '%')
        .find_map(|index| number_before(index).map(|(_, value)| value))
        .filter(|value| (0.0..=100.0).contains(value));
    if let Some(percent) = percent {
        return Some(percent / 100.0);
    }

    // A count, not part of a date or a path (`2026/12/16`, `a/1/2`).
    (0..chars.len()).rev().find_map(|slash| {
        if chars[slash] != '/' {
            return None;
        }
        let digits = chars[slash + 1..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        let after = chars.get(slash + 1 + digits);
        if digits == 0 || after.is_some_and(|c| *c == '/' || *c == '.') {
            return None;
        }
        let total: u32 = chars[slash + 1..slash + 1 + digits]
            .iter()
            .collect::<String>()
            .parse()
            .ok()?;
        let (start, done) = number_before(slash)?;
        let before = start.checked_sub(1).and_then(|index| chars.get(index));
        if before.is_some_and(|c| *c == '/' || c.is_alphanumeric())
            || done.fract() != 0.0
            || total == 0
            || done > total as f32
        {
            return None;
        }
        Some(done / total as f32)
    })
}

/// Work going on, or just ended, in a tab out of sight.
#[derive(Clone, Debug, PartialEq)]
pub struct Work<'a> {
    /// The tab's name.
    pub tab: &'a str,
    pub program: &'a str,
    pub state: WorkState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorkState {
    /// It has been running this long, and is this far if it says.
    Running {
        elapsed: Duration,
        progress: Option<f32>,
    },
    /// It ended after running this long.
    Finished { took: Duration },
}

/// Where the animations of the title are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frames {
    /// How far the fan has turned, in quarter turns.
    pub fan: f32,
    /// How far the spinner of running work has gone, in steps.
    pub spinner: f32,
}

impl Frames {
    /// Move the animations on by `elapsed`; the fan turns faster the more CPU
    /// the hog uses, a quarter turn a second per core.
    pub fn advance(&mut self, elapsed: Duration, hog: Option<&Hog>) {
        if let Some(hog) = hog {
            self.fan = (self.fan + elapsed.as_secs_f32() * fan_speed(hog)) % FAN.len() as f32;
        }
        self.spinner =
            (self.spinner + elapsed.as_secs_f32() * SPINNER_SPEED) % SPINNER.len() as f32;
    }
}

/// How long the title stays as it is while something in it moves: a quarter
/// turn of the fan, or a second, in which the clocks and spinners of work
/// step once together.
pub fn tick(hog: Option<&Hog>) -> Duration {
    Duration::from_secs_f32(1.0 / hog.map_or(SPINNER_SPEED, fan_speed))
}

/// Quarter turns of the fan a second.
fn fan_speed(hog: &Hog) -> f32 {
    (hog.percent / 100.0).clamp(1.0, 4.0)
}

/// The window title: the name of the tab shown, then the CPU hog, then the
/// work in other tabs, the most important first so that what the OS cuts off
/// matters least. Work that ended comes before work going on; past the first,
/// only how much more there is.
pub fn title(
    name: &str,
    hog: Option<&Hog>,
    work: &[Work<'_>],
    frames: Frames,
    now: Instant,
) -> String {
    let mut items = Vec::new();
    if let Some(hog) = hog {
        items.push(hog_item(hog, frames, now));
    }
    let first = work
        .iter()
        .find(|work| matches!(work.state, WorkState::Finished { .. }))
        .or_else(|| work.first());
    if let Some(first) = first {
        let mut item = work_item(first, frames);
        if work.len() > 1 {
            item.push_str(&format!("  +{}", work.len() - 1));
        }
        items.push(item);
    }
    if items.is_empty() {
        return name.to_owned();
    }
    format!("{name}{TITLE_SEPARATOR}{}", items.join(ITEM_SEPARATOR))
}

fn hog_item(hog: &Hog, frames: Frames, now: Instant) -> String {
    let busy_for = now.duration_since(hog.since);
    if busy_for >= WANTED_AFTER {
        return format!(
            "🚨 WANTED {} {:.0}% · {}",
            hog.name,
            hog.percent,
            short_duration(busy_for)
        );
    }
    let fan = FAN[frames.fan as usize % FAN.len()];
    format!("{fan} {} {:.0}%", hog.name, hog.percent)
}

fn work_item(work: &Work<'_>, frames: Frames) -> String {
    // A tab named after its program says it once.
    let who = if work.tab == work.program {
        work.program.to_owned()
    } else {
        format!("{} · {}", work.tab, work.program)
    };
    match work.state {
        WorkState::Running { elapsed, progress } => {
            let spinner = SPINNER[frames.spinner as usize % SPINNER.len()];
            let mut item = format!("{spinner} {who} {}", clock(elapsed));
            if let Some(progress) = progress {
                item.push_str(&format!(
                    " {} {:.0}%",
                    progress_bar(progress),
                    progress * 100.0
                ));
            }
            item
        }
        WorkState::Finished { took } => format!("✓ {who} done in {}", clock(took)),
    }
}

fn progress_bar(progress: f32) -> String {
    let filled = ((progress.clamp(0.0, 1.0) * PROGRESS_SEGMENTS as f32).round() as usize)
        .min(PROGRESS_SEGMENTS);
    "▰".repeat(filled) + &"▱".repeat(PROGRESS_SEGMENTS - filled)
}

/// `0:07`, `12:34`, `1:02:03`.
fn clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// `5m`, `1h05m`.
fn short_duration(duration: Duration) -> String {
    let minutes = duration.as_secs() / 60;
    if minutes >= 60 {
        format!("{}h{:02}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str, percent: f32) -> ProcessLoad {
        ProcessLoad {
            name: name.to_owned(),
            percent,
        }
    }

    fn shown(
        tracker: &mut HogTracker,
        busiest: Option<ProcessLoad>,
        at: Instant,
    ) -> Option<(String, f32)> {
        tracker
            .update(busiest.as_ref(), at)
            .map(|hog| (hog.name.clone(), hog.percent))
    }

    #[test]
    fn a_hog_shows_once_it_stays_busy_and_goes_once_it_calms_down() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut tracker = HogTracker::default();

        assert_eq!(shown(&mut tracker, Some(load("node", 340.0)), at(0)), None);
        assert_eq!(shown(&mut tracker, Some(load("node", 320.0)), at(2)), None);
        assert_eq!(
            shown(&mut tracker, Some(load("node", 300.0)), at(6)),
            Some(("node".to_owned(), 300.0))
        );
        // Somewhat busy still: it stays, with what it uses now.
        assert_eq!(
            shown(&mut tracker, Some(load("node", 60.0)), at(8)),
            Some(("node".to_owned(), 60.0))
        );
        // Calm, but not for long enough yet.
        assert_eq!(
            shown(&mut tracker, None, at(10)),
            Some(("node".to_owned(), 60.0))
        );
        assert_eq!(
            shown(&mut tracker, Some(load("node", 20.0)), at(16)),
            Some(("node".to_owned(), 20.0))
        );
        assert_eq!(shown(&mut tracker, None, at(20)), None);
    }

    #[test]
    fn a_short_burst_never_shows_and_a_new_hog_takes_over() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut tracker = HogTracker::default();

        assert_eq!(shown(&mut tracker, Some(load("cc", 100.0)), at(0)), None);
        assert_eq!(shown(&mut tracker, Some(load("cc", 10.0)), at(2)), None);
        assert_eq!(shown(&mut tracker, Some(load("cc", 100.0)), at(4)), None);

        for seconds in [10, 12] {
            shown(&mut tracker, Some(load("node", 200.0)), at(seconds));
        }
        assert_eq!(
            shown(&mut tracker, Some(load("node", 200.0)), at(16)).map(|(name, _)| name),
            Some("node".to_owned())
        );
        // node is done; ffmpeg has been busy for long enough to take its place.
        shown(&mut tracker, Some(load("ffmpeg", 400.0)), at(18));
        assert_eq!(
            shown(&mut tracker, Some(load("ffmpeg", 400.0)), at(24)),
            Some(("ffmpeg".to_owned(), 400.0))
        );
        let hog = tracker
            .update(Some(&load("ffmpeg", 400.0)), at(26))
            .unwrap();
        assert_eq!((hog.percent, hog.since), (400.0, at(18)));
    }

    #[test]
    fn progress_is_read_from_percentages_and_counts() {
        assert_eq!(progress("Downloading [####----] 42%"), Some(0.42));
        assert_eq!(progress("  12.5% done, 30% left"), Some(0.3));
        assert_eq!(
            progress("    Building [=======>   ] 45/180: serde, tokio"),
            Some(0.25)
        );
        assert_eq!(progress("Step 3/4 : RUN make"), Some(0.75));
        assert_eq!(progress("120% sure"), None);
        assert_eq!(progress("2026/12/16 12:00 started"), None);
        assert_eq!(progress("see src/1/2"), None);
        assert_eq!(progress("x86/64"), None);
        assert_eq!(progress("$ "), None);
        assert_eq!(progress(""), None);
    }

    #[test]
    fn the_title_tells_the_hog_and_the_work_after_the_tab() {
        let now = Instant::now();
        let hog = Hog {
            name: "node".to_owned(),
            percent: 340.0,
            since: now - Duration::from_secs(30),
        };
        let running = Work {
            tab: "test2",
            program: "cargo",
            state: WorkState::Running {
                elapsed: Duration::from_secs(83),
                progress: Some(0.6),
            },
        };
        let frames = Frames::default();

        assert_eq!(title("test1", None, &[], frames, now), "test1");
        assert_eq!(
            title(
                "test1",
                Some(&hog),
                std::slice::from_ref(&running),
                frames,
                now
            ),
            "test1 — ◐ node 340%  │  ⠋ test2 · cargo 1:23 ▰▰▰▱▱ 60%"
        );

        let finished = Work {
            tab: "cargo",
            program: "cargo",
            state: WorkState::Finished {
                took: Duration::from_secs(3723),
            },
        };
        assert_eq!(
            title("test1", None, &[running, finished], frames, now),
            "test1 — ✓ cargo done in 1:02:03  +1"
        );

        let wanted = Hog {
            since: now - Duration::from_secs(65 * 60),
            ..hog
        };
        assert_eq!(
            title("test1", Some(&wanted), &[], frames, now),
            "test1 — 🚨 WANTED node 340% · 1h05m"
        );
    }

    #[test]
    fn the_fan_turns_faster_the_busier_the_hog() {
        let hog = |percent| Hog {
            name: "x".to_owned(),
            percent,
            since: Instant::now(),
        };
        let mut slow = Frames::default();
        let mut fast = Frames::default();
        slow.advance(Duration::from_millis(500), Some(&hog(80.0)));
        fast.advance(Duration::from_millis(500), Some(&hog(400.0)));
        assert_eq!((slow.fan, fast.fan), (0.5, 2.0));
        assert_eq!(progress_bar(1.0), "▰▰▰▰▰");
    }

    #[test]
    fn the_title_moves_once_a_second_unless_the_fan_turns_faster() {
        let hog = |percent| Hog {
            name: "x".to_owned(),
            percent,
            since: Instant::now(),
        };
        assert_eq!(tick(None), Duration::from_secs(1));
        assert_eq!(tick(Some(&hog(80.0))), Duration::from_secs(1));
        assert_eq!(tick(Some(&hog(400.0))), Duration::from_millis(250));

        // However fast the fan turns, the spinner steps once a second.
        let mut frames = Frames::default();
        let busy = hog(400.0);
        let spinners: Vec<usize> = (0..8)
            .map(|_| {
                frames.advance(tick(Some(&busy)), Some(&busy));
                frames.spinner as usize
            })
            .collect();
        assert_eq!(spinners, [0, 0, 0, 1, 1, 1, 1, 2]);
    }
}
