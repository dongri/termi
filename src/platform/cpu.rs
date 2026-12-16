//! How busy the machine is, and which process keeps it busy.

#[cfg(any(target_os = "linux", windows))]
use std::collections::HashMap;
#[cfg(any(target_os = "linux", windows))]
use std::time::{Duration, Instant};

/// CPU time the machine has spent since it started, summed over its cores:
/// working, and in all. The unit is the OS's own; only differences mean
/// anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MachineTimes {
    pub busy: u64,
    pub total: u64,
}

impl MachineTimes {
    /// The share of the time since `earlier` that the CPU was working, from 0
    /// to 1.
    pub fn busy_since(&self, earlier: &Self) -> f32 {
        let total = self.total.saturating_sub(earlier.total);
        if total == 0 {
            return 0.0;
        }
        (self.busy.saturating_sub(earlier.busy) as f32 / total as f32).min(1.0)
    }
}

/// A process and how much CPU it used lately, counted as `top` does: 100 is
/// one core's worth.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessLoad {
    pub name: String,
    pub percent: f32,
}

/// CPU time used by each process, by process id: its name and the time.
#[cfg(any(target_os = "linux", windows))]
type ProcessTimes = HashMap<u32, (String, u64)>;

/// A look at the processes longer ago than this says little about what they
/// do now.
#[cfg(any(target_os = "linux", windows))]
const MAX_GAP: Duration = Duration::from_secs(5);

/// Reads how busy the machine and its processes are.
pub struct CpuMeter {
    /// The host port, asked for once: every request adds a reference to it.
    #[cfg(target_os = "macos")]
    host: libc::mach_port_t,
    /// The CPU time of the processes at the last look, and when that was.
    /// What a process uses now is what it used since.
    #[cfg(any(target_os = "linux", windows))]
    last: Option<(Instant, ProcessTimes)>,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    // In libSystem. `libc` deprecates its own declaration, for the `mach2`
    // crate's.
    fn mach_host_self() -> libc::mach_port_t;
}

#[cfg(target_os = "macos")]
impl CpuMeter {
    /// How often to look for the busiest process while none is busy enough
    /// to show: looking runs `ps`, which takes some 25 ms of CPU.
    pub const CALM_LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

    pub fn new() -> Self {
        // SAFETY: no arguments; it returns a send right to the host port.
        let host = unsafe { mach_host_self() };
        Self { host }
    }

    pub fn machine(&mut self) -> Option<MachineTimes> {
        let mut info = libc::host_cpu_load_info {
            cpu_ticks: [0; libc::CPU_STATE_MAX as usize],
        };
        let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
        // SAFETY: `info` is the structure this flavor fills, and `count` its
        // size in integers.
        let result = unsafe {
            libc::host_statistics(
                self.host,
                libc::HOST_CPU_LOAD_INFO,
                (&raw mut info).cast(),
                &mut count,
            )
        };
        if result != libc::KERN_SUCCESS {
            return None;
        }
        let ticks = |state: libc::c_int| u64::from(info.cpu_ticks[state as usize]);
        let busy = ticks(libc::CPU_STATE_USER)
            + ticks(libc::CPU_STATE_SYSTEM)
            + ticks(libc::CPU_STATE_NICE);
        Some(MachineTimes {
            busy,
            total: busy + ticks(libc::CPU_STATE_IDLE),
        })
    }

    pub fn busiest(&mut self) -> Option<ProcessLoad> {
        // Only `ps`, which runs as root, may read the processes of other users
        // (the window server, Spotlight's indexer, antivirus), which are often
        // the ones to blame. It takes a few milliseconds.
        let output = std::process::Command::new("/bin/ps")
            .args(["-Aco", "pcpu=,comm="])
            .env("LC_ALL", "C")
            .output()
            .inspect_err(|err| log::debug!("cannot run ps: {err}"))
            .ok()?;
        busiest_in_ps(&String::from_utf8_lossy(&output.stdout))
    }
}

/// The busiest process in what `ps -o pcpu=,comm=` printed.
#[cfg(any(target_os = "macos", test))]
fn busiest_in_ps(output: &str) -> Option<ProcessLoad> {
    output
        .lines()
        .filter_map(|line| {
            let (percent, name) = line.trim().split_once(char::is_whitespace)?;
            Some(ProcessLoad {
                name: name.trim().to_owned(),
                percent: percent.parse().ok()?,
            })
        })
        .max_by(|a, b| a.percent.total_cmp(&b.percent))
}

#[cfg(target_os = "linux")]
impl CpuMeter {
    /// Looking is cheap, and takes two looks in a row: every time.
    pub const CALM_LOOK_EVERY: Duration = Duration::ZERO;

    pub fn new() -> Self {
        Self { last: None }
    }

    pub fn machine(&mut self) -> Option<MachineTimes> {
        machine_in_proc_stat(&std::fs::read_to_string("/proc/stat").ok()?)
    }

    pub fn busiest(&mut self) -> Option<ProcessLoad> {
        let now = Instant::now();
        let mut times = ProcessTimes::new();
        for entry in std::fs::read_dir("/proc").ok()?.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok())
            else {
                continue;
            };
            // The process may be gone already.
            if let Some(process) = std::fs::read_to_string(entry.path().join("stat"))
                .ok()
                .and_then(|stat| process_in_stat(&stat))
            {
                times.insert(pid, process);
            }
        }
        // SAFETY: `sysconf` only reads a system setting.
        let per_second = match unsafe { libc::sysconf(libc::_SC_CLK_TCK) } {
            ticks if ticks > 0 => ticks as f32,
            _ => 100.0,
        };
        let busiest = busiest_since(self.last.as_ref(), now, &times, per_second);
        self.last = Some((now, times));
        busiest
    }
}

/// The machine's times in `/proc/stat`, in clock ticks.
#[cfg(any(target_os = "linux", test))]
fn machine_in_proc_stat(text: &str) -> Option<MachineTimes> {
    let line = text.lines().find(|line| line.starts_with("cpu "))?;
    let fields: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .map(|field| field.parse().ok())
        .collect::<Option<_>>()?;
    let field = |index: usize| fields.get(index).copied().unwrap_or(0);
    // user nice system idle iowait irq softirq steal; guests count as user.
    let busy = field(0) + field(1) + field(2) + field(5) + field(6) + field(7);
    Some(MachineTimes {
        busy,
        total: busy + field(3) + field(4),
    })
}

/// A process's name and CPU time in clock ticks, from its `/proc/<pid>/stat`.
#[cfg(any(target_os = "linux", test))]
fn process_in_stat(text: &str) -> Option<(String, u64)> {
    // `pid (name) state ...`: the name may hold spaces and parentheses.
    let name = text.get(text.find('(')? + 1..text.rfind(')')?)?;
    let fields: Vec<&str> = text
        .get(text.rfind(')')? + 1..)?
        .split_whitespace()
        .collect();
    // From the state, the third field: user time is the 14th, system time the
    // 15th.
    let user: u64 = fields.get(11)?.parse().ok()?;
    let system: u64 = fields.get(12)?.parse().ok()?;
    Some((name.to_owned(), user + system))
}

#[cfg(windows)]
impl CpuMeter {
    /// Looking is cheap, and takes two looks in a row: every time.
    pub const CALM_LOOK_EVERY: Duration = Duration::ZERO;

    pub fn new() -> Self {
        Self { last: None }
    }

    pub fn machine(&mut self) -> Option<MachineTimes> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::GetSystemTimes;

        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: three writable FILETIMEs, which the call fills.
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        // The kernel's time includes the idle time.
        let total = filetime(kernel) + filetime(user);
        Some(MachineTimes {
            busy: total.saturating_sub(filetime(idle)),
            total,
        })
    }

    pub fn busiest(&mut self) -> Option<ProcessLoad> {
        let now = Instant::now();
        let times = windows_processes();
        // FILETIMEs count 100 ns.
        let busiest = busiest_since(self.last.as_ref(), now, &times, 10_000_000.0);
        self.last = Some((now, times));
        busiest
    }
}

#[cfg(windows)]
fn filetime(time: windows_sys::Win32::Foundation::FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// The processes that can be asked for their CPU time: not those of the
/// system that are protected.
#[cfg(windows)]
fn windows_processes() -> ProcessTimes {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let mut times = ProcessTimes::new();
    // SAFETY: no pointers; the snapshot is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return times;
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` is writable and its `dwSize` says how large it is.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while more {
        let pid = entry.th32ProcessID;
        // SAFETY: no pointers; the handle is closed below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if !process.is_null() {
            let (mut created, mut exited, mut kernel, mut user) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            // SAFETY: four writable FILETIMEs, which the call fills; then the
            // handle opened above is closed once.
            let read = unsafe {
                let read =
                    GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
                CloseHandle(process);
                read
            };
            if read != 0 {
                let name = exe_name(&entry.szExeFile);
                times.insert(pid, (name, filetime(kernel) + filetime(user)));
            }
        }
        // SAFETY: as for `Process32FirstW`.
        more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    // SAFETY: the snapshot opened above, closed once.
    unsafe { CloseHandle(snapshot) };
    times
}

/// The name of an executable, from the NUL-terminated file name Windows
/// gives, without `.exe`.
#[cfg(any(windows, test))]
fn exe_name(file: &[u16]) -> String {
    let length = file
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(file.len());
    let name = String::from_utf16_lossy(&file[..length]);
    match name.len().checked_sub(4) {
        Some(stem) if name.is_char_boundary(stem) && name[stem..].eq_ignore_ascii_case(".exe") => {
            name[..stem].to_owned()
        }
        _ => name,
    }
}

/// The process that used the most CPU between the last look and this one, of
/// those seen both times. `per_second` is how many units of CPU time one core
/// gives in a second.
#[cfg(any(target_os = "linux", windows))]
fn busiest_since(
    last: Option<&(Instant, ProcessTimes)>,
    now: Instant,
    times: &ProcessTimes,
    per_second: f32,
) -> Option<ProcessLoad> {
    let (then, before) = last?;
    let elapsed = now.duration_since(*then);
    if elapsed.is_zero() || elapsed > MAX_GAP {
        return None;
    }
    times
        .iter()
        .filter_map(|(pid, (name, time))| {
            let used = time.checked_sub(before.get(pid)?.1)?;
            Some(ProcessLoad {
                name: name.clone(),
                percent: used as f32 / per_second / elapsed.as_secs_f32() * 100.0,
            })
        })
        .max_by(|a, b| a.percent.total_cmp(&b.percent))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
impl CpuMeter {
    pub const CALM_LOOK_EVERY: std::time::Duration = std::time::Duration::ZERO;

    pub fn new() -> Self {
        Self {}
    }

    pub fn machine(&mut self) -> Option<MachineTimes> {
        None
    }

    pub fn busiest(&mut self) -> Option<ProcessLoad> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busy_share_is_taken_between_two_readings() {
        let earlier = MachineTimes {
            busy: 100,
            total: 400,
        };
        let later = MachineTimes {
            busy: 175,
            total: 500,
        };
        assert_eq!(later.busy_since(&earlier), 0.75);
        // A counter that went back, or no time at all, says nothing.
        assert_eq!(earlier.busy_since(&later), 0.0);
        assert_eq!(earlier.busy_since(&earlier), 0.0);
    }

    #[test]
    fn ps_output_gives_the_busiest_process_whatever_its_name_holds() {
        let output =
            "  0.0 launchd\n 35.1 WindowServer\n287.4 Claude Helper (Renderer)\n  bad line\n";
        assert_eq!(
            busiest_in_ps(output),
            Some(ProcessLoad {
                name: "Claude Helper (Renderer)".to_owned(),
                percent: 287.4,
            })
        );
        assert_eq!(busiest_in_ps(""), None);
    }

    #[test]
    fn proc_stat_gives_the_machine_and_the_process_times() {
        let stat = "cpu  100 5 50 800 20 3 2 1 0 0\ncpu0 50 2 25 400 10 1 1 0 0 0\n";
        assert_eq!(
            machine_in_proc_stat(stat),
            Some(MachineTimes {
                busy: 161,
                total: 981,
            })
        );

        let process = "4242 (Web Content (x)) R 1 4242 4242 0 -1 4194560 100 0 0 0 1500 250 0 0 20 0 30 0 123 0 0";
        assert_eq!(
            process_in_stat(process),
            Some(("Web Content (x)".to_owned(), 1750))
        );
        assert_eq!(process_in_stat("4242 (cut short) R 1"), None);
    }

    #[test]
    fn windows_file_names_lose_the_exe() {
        let wide = |name: &str| {
            let mut units: Vec<u16> = name.encode_utf16().collect();
            units.resize(260, 0);
            units
        };
        assert_eq!(exe_name(&wide("MsMpEng.exe")), "MsMpEng");
        assert_eq!(exe_name(&wide("node.EXE")), "node");
        assert_eq!(exe_name(&wide("System")), "System");
    }
}
