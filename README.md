<h1 align="center">
  <img src="assets/icon.png" width="112" alt=""><br>
  Termi
</h1>

<p align="center">
  A fast, minimal, GPU-rendered terminal emulator written in Rust.<br>
  Tabs, splits, search and a command palette — complete without any setup.
</p>

<p align="center">
  <a href="https://github.com/dongri/termi/actions/workflows/ci.yml"><img src="https://github.com/dongri/termi/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/dongri/termi/releases"><img src="https://img.shields.io/github/v/release/dongri/termi?include_prereleases&label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-macOS-lightgrey" alt="Platform: macOS">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshot-dark.png">
    <img src="assets/screenshot-light.png" width="900" alt="Termi with three tabs and three split panes: Vim, a color test, and cargo test output">
  </picture>
</p>

## Why Termi

Most terminals grow until their settings need a manual. Termi goes the other
way:

- **Light.** Starts quickly, draws only when something changes, and keeps its
  dependencies few.
- **Simple.** No settings window and no profiles. One TOML file with a dozen
  options, all of them optional.
- **Good-looking.** Almost no chrome: the system's title bar, a tab bar under
  it, a 1 px divider between panes, and nothing else. The same on macOS, Linux
  and Windows.
- **Focused.** The features engineers use every day, and a
  [short list of things it will not do](#non-goals).

## Features

- **Tabs** in a bar under the title bar, shown even with a single tab, titled
  after the git repository or directory and the program running in it
  (`api · vim`). Reorder by dragging, rename with a double click.
- **Split panes**, nested as deep as you like. Panes on an axis share it
  equally; resize with the mouse or the keyboard, zoom one temporarily, and
  inactive panes dim.
- **Search** through the scrollback, incremental, with match marks along the
  scrollbar.
- **Command palette** listing every action with its shortcut.
- **Familiar shortcuts.** Tabs and panes answer to the keys shared by iTerm2,
  Ghostty, WezTerm, kitty and others, so there is nothing to relearn.
- **Correct text.** True color, bold / italic / underline styles, wide CJK
  characters and emoji with font fallback, and Japanese IME with inline
  composition.
- **Clickable URLs** (`Cmd`-click), mouse reporting, bracketed paste and the
  alternate screen for Vim, tmux and friends.
- **Mouse conveniences.** A right-click menu, rectangular selection with
  `Option`-drag (`Alt`-drag on Linux and Windows), and middle-click paste of
  the primary selection on Linux. Dragging a selection past the top or bottom
  of a pane scrolls it, and `Shift`-click extends the selection to the pointer.
- **Asks before closing** a pane, tab or window, or quitting, while a program
  is still running in it.
- **Picks up where you left off.** Windows reopen at the same size and place
  with their tabs, the names you gave them, their splits and each shell's
  directory, also after a restart for a macOS update. Programs that were
  running and the text on screen are not restored; `restore_session = false`
  turns it off.
- **A title bar that tells what is going on.** When a process keeps a core
  busy for a while (the fans spin up), the title names it with a fan that
  turns faster the busier it is: `◐ node 340%`, and `🚨 WANTED` after five
  minutes. Programs in other tabs show how long they have run and how far
  they are, `⠹ build · cargo 1:23 ▰▰▰▱▱ 60%`, then `✓ … done in 2:14`.
  See [Title bar](#title-bar).
- **Light and dark themes** that follow the system, optional translucency
  and blur.
- **Live configuration.** Save the file and the change is applied.
- **Native macOS menu bar** showing the same shortcuts as your key bindings.

## Install

> [!NOTE]
> Termi is young. macOS is the only platform that is built and tested today;
> see the [roadmap](#roadmap) for Linux and Windows.

### macOS

With [Homebrew](https://brew.sh):

```sh
brew install --cask dongri/tap/termi
```

Or download `Termi-v<version>.dmg` from the
[releases page](https://github.com/dongri/termi/releases), open it and drag
Termi to Applications. The build is universal (Apple Silicon and Intel).

Releases are signed with a Developer ID certificate and notarized by Apple, so
Termi opens like any other app.

### From source

You need a recent stable [Rust toolchain](https://rustup.rs).

```sh
git clone https://github.com/dongri/termi.git
cd termi
cargo run --release
```

To build the app bundle and the disk image on macOS:

```sh
./scripts/bundle.sh    # target/Termi.app
./scripts/dmg.sh       # target/Termi-<version>.dmg
```

The bundle gets an ad-hoc signature, which is fine for the Mac it was built
on. To sign it for distribution, set `CODESIGN_IDENTITY` to your
`Developer ID Application: ...` certificate before running `bundle.sh`.

## Key bindings

| Action | macOS | Linux / Windows |
|---|---|---|
| New tab / new window | `Cmd+T` / `Cmd+N` | `Ctrl+Shift+T` / `Ctrl+Shift+N` |
| Close pane or tab | `Cmd+W` | `Ctrl+Shift+W` |
| Next / previous tab | `Cmd+Shift+]` / `[` or `Ctrl+Tab` / `Ctrl+Shift+Tab` | `Ctrl+Tab` / `Ctrl+Shift+Tab` or `Ctrl+PageDown` / `PageUp` |
| Go to tab 1–8 / last tab | `Cmd+1`–`8` / `Cmd+9` | `Alt+1`–`8` / `Alt+9` |
| Split right / down | `Cmd+D` / `Cmd+Shift+D` | `Ctrl+Shift+D` / `Ctrl+Shift+E` |
| Focus pane in a direction | `Cmd+Option+Arrow` | `Ctrl+Alt+Arrow` |
| Next / previous pane | `Cmd+]` / `Cmd+[` | `Ctrl+Shift+]` / `[` |
| Resize pane | `Cmd+Ctrl+Arrow` | `Ctrl+Shift+Alt+Arrow` |
| Zoom pane | `Cmd+Shift+Enter` | `Ctrl+Shift+Enter` |
| Copy / paste | `Cmd+C` / `Cmd+V` | `Ctrl+Shift+C` / `Ctrl+Shift+V` |
| Select all | `Cmd+A` | `Ctrl+Shift+A` |
| Find | `Cmd+F` | `Ctrl+Shift+F` |
| Command palette | `Cmd+Shift+P` | `Ctrl+Shift+P` |
| Font size up / down / reset | `Cmd+=` / `Cmd+-` / `Cmd+0` | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` |
| Open the config file | `Cmd+,` | `Ctrl+,` |
| Quit | `Cmd+Q` | `Ctrl+Shift+Q` |

Every binding can be changed, added or removed in the config file.

## Command line

```sh
termi -d ~/src/api              # start in a directory
termi -e htop                   # run a program instead of the shell
termi -d ~/src/api -e vim .     # both; everything after -e goes to the program
```

`termi` stands for the executable, `Termi.app/Contents/MacOS/Termi` on macOS;
`open -na Termi --args -e htop` passes the options to the installed app. They
apply to the first pane; new tabs and splits start the shell as usual. With
either of them, the windows of the last session are not reopened.
`termi --help` lists every option.

## Configuration

Termi works without a config file. To change something, create
`~/.config/termi/config.toml` (or press `Cmd+,`, which creates it for you) and
set only what you want to differ:

```toml
font = "JetBrains Mono"
font_size = 14
theme = "auto"            # "auto" / "termi-dark" / "termi-light"
background_dark = "#16181D"   # background of the dark theme
opacity = 1.0
padding = 12
cursor_style = "block"    # "block" / "bar" / "underline"
scrollback = 10000
option_as_meta = false

[keybinds]
"cmd+shift+k" = "clear_scrollback"
"cmd+d" = "none"          # remove a default binding
```

The file that `Cmd+,` creates lists every setting, commented out at its
default ([`config/termi.example.toml`](config/termi.example.toml)): remove the
`#` in front of one to change it. Termi never writes to the file after that,
so settings that later versions add do not appear in it. To see every setting
of the version you run, choose **Open default config** in the command palette
(on macOS also **Termi → Default Settings**) or run `termi --default-config`.
Action names are the names shown in the command palette, in lowercase with
underscores (`split_right`, `go_to_tab_1`).

## Title bar

The window title is the name of the tab shown. While something is going on
that you may want to know about, Termi adds it after a dash; the rest of the
time the title is just the tab's name. The OS draws the title, so this costs
no frames. It also shows in the window list and the task switcher.

Each change of the title still makes the OS redraw the title bar, a few
milliseconds of CPU, so the title changes at most once a second: spinners and
clocks step together, and progress that a program prints many times a second
waits for the next step. Only the fan of a process that uses more than one
core turns faster. While the window is out of sight (covered by other windows,
minimized, on another desktop), the title is just the tab's name and nothing
in it moves.

| Title | When |
|---|---|
| `api` | Nothing is going on. |
| `api — ◐ node 340%` | `node` keeps the CPU busy. The fan turns faster the more it uses. |
| `api — 🚨 WANTED node 340% · 5m` | `node` has kept the CPU busy for 5 minutes. |
| `api — ⠹ build · cargo 1:23` | `cargo` has been running for 1 min 23 s in the tab `build`, which is out of sight. |
| `api — ⠹ build · cargo 1:23 ▰▰▰▱▱ 60%` | The same, and its progress bar says 60 %. |
| `api — ✓ build · cargo done in 2:14` | It ended a moment ago, after 2 min 14 s. |
| `api — ◐ yes 100%  │  ⠹ build · cargo 0:07  +1` | Both, and work in one more tab. |

**The process that keeps the CPU busy**

- It is named once it has used 80 % of a core or more for 5 seconds, so a
  moment's work never shows. CPU is counted as `top` counts it: 100 % is one
  core. The name goes once the process has used less than 50 % for
  10 seconds.
- The fan (`◐ ◓ ◑ ◒`) turns a quarter turn a second for each core the
  process uses: from one quarter turn a second to four.
- After 5 minutes it is `🚨 WANTED`, with how long it has kept the CPU busy
  (`5m`, `1h05m`).
- Every process on the machine counts, not only those started in Termi. On
  macOS Termi asks `ps`, so that processes of the system (the window server,
  the Spotlight indexer, antivirus) can be named too. Windows keeps its
  protected system processes to itself.
- Cost: Termi checks how busy the machine is every 2 seconds, which is
  cheap. It looks at the processes only while the machine uses at least
  0.8 of a core. On macOS, looking means running `ps` (about 25 ms of CPU), at
  most every 10 seconds; once a process stands out, every 2 seconds until it
  goes. A process can therefore take up to 15 seconds to be named on macOS.

**Programs in other tabs**

- A program running in a tab that is out of sight shows with the tab's
  name, the program and how long it has run (`m:ss`, then `h:mm:ss`). A tab
  named after its program shows the name once (`⠹ cargo 1:23`).
- Progress is read from the line the cursor is on, where programs draw their
  progress bars: the last percentage (`42%`), else the last count
  (`45/180`, as in Cargo's `Building [=====>   ] 45/180`). Dates and paths
  such as `2026/12/16` are not read as counts.
- When the program ends, `✓ … done in 2:14` shows for 10 seconds, or until
  you switch to its tab. Nothing shows for a program that ends in the tab
  you are looking at. Termi cannot yet tell success from failure.
- Full-screen programs (Vim, `less`, `top`) do not show, nor do programs that
  have printed nothing for 60 seconds, such as an idle `ssh` or a REPL: they
  are waiting for you.
- With work in several tabs, the first is shown (one that has ended comes
  first), followed by how many more there are (`+1`).

The CPU comes first and other tabs after it, so that when the title is too
long, the OS cuts off the part that matters least.

| | macOS | Linux | Windows |
|---|---|---|---|
| Process that keeps the CPU busy | ✓ | ✓ | ✓ |
| Programs in other tabs | ✓ | ✓ | Not yet: Termi cannot tell yet which program runs in a pane on Windows |
| Stands still out of sight | ✓ | X11 only: on Wayland `winit` does not say when the window is out of sight | Not yet: `winit` does not say when the window is out of sight |

As for the rest of Termi, the Linux and Windows code has not been tested yet
(see [Roadmap](#roadmap)).

To keep the title to the tab's name:

```toml
title_status = false
```

## Performance

Measured on 2026-12-14 with a release build (`rustc` 1.100.0) on a MacBook with
an Apple M3 and 24 GB of memory, running macOS 27.2. One window, one pane,
80×24, `zsh -l` with a minimal `.zshrc`.

| | Measured | Goal |
|---|---|---|
| Launch to window on screen | 215 ms (median of 10 warm launches, 194–226 ms) | — |
| Launch to first shell output | 293 ms (median of 10 warm launches, 252–320 ms) | 150 ms |
| Idle CPU | 0.0 % | ~0 % |
| Idle CPU, cursor blinking | 0.2–0.4 % | — |
| Idle memory (physical footprint) | 41 MB | 80 MB |
| Memory while the cursor blinks | 135 MB | — |
| Binary size (arm64, stripped) | 7.0 MB | — |

Notes:

- Times are taken from the app's own clock, starting in `main`, so they leave
  out the few milliseconds the OS needs to start the process. The first launch
  after a build took 542 ms to the window.
- Startup does not meet its goal yet; scanning the system fonts is the largest
  part (about 140 ms).
- Each presented frame keeps about 90 MB of GPU-side memory alive for a few
  seconds on macOS. A focused window with a blinking cursor presents a frame
  every 500 ms, so it stays at the higher number. Resident set size is about
  110 MB in both states.
- Throughput (`vtebench`) and a comparison with other terminals have not been
  measured yet.

## Roadmap

Planned, roughly in order.

**Everyday conveniences**

- [x] Ask before closing a pane, tab or window with a running program
- [x] Right-click menu (copy, paste), middle-click paste on Linux
- [x] Rectangular selection and Select All
- [x] Command-line arguments (`termi -e <command>`, working directory)
- [x] Reopen the last session's windows, tabs, splits and directories
- [x] Title bar status: the process that keeps the CPU busy, and work in other
  tabs

**Platforms**

- [ ] Linux (X11 and Wayland)
- [ ] Windows 10 1809 and later (ConPTY)

The platform-specific code paths are written, but neither platform has been
built or tested yet.

**Distribution**

- [x] macOS `.dmg` built by GitHub Actions
- [x] Signed and notarized macOS builds
- [ ] Linux packages (tarball, then `.deb` / AppImage)
- [ ] Windows packages (`.zip`, then `.msi`)

**Benchmarks**

- [ ] `vtebench` throughput
- [ ] Comparison with Alacritty, Ghostty, WezTerm and iTerm2

## Non-goals

Termi stays small on purpose. These are not planned:

- A settings window or profiles
- Triggers, scripting or plugins
- tmux integration mode
- An SSH manager or saved connections
- AI features
- Inline image protocols (kitty, sixel, iTerm2)
- Broadcasting input to several panes

Ligatures may be reconsidered later.

## Development

```sh
cargo run                               # debug build
RUST_LOG=termi=debug cargo run          # with logs
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs the last three on every push and pull request. Pushing a tag such as
`v0.1.0` (matching the version in `Cargo.toml`) builds the `.dmg` and publishes
a release with it.

Termi is built on [`winit`](https://github.com/rust-windowing/winit),
[`wgpu`](https://github.com/gfx-rs/wgpu),
[`alacritty_terminal`](https://github.com/alacritty/alacritty) and
[`cosmic-text`](https://github.com/pop-os/cosmic-text).

## Contributing

Issues and pull requests are welcome. Before proposing a feature, please read
the [non-goals](#non-goals): the answer to most feature requests is to keep
Termi small. Bug reports about rendering, input methods and terminal
compatibility are especially useful.

## License

[MIT](LICENSE)
