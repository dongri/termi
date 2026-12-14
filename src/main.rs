mod action;
mod app;
mod clipboard;
mod config;
mod input;
mod keybind;
mod pane;
mod platform;
mod render;
mod tab;
mod term_bridge;
mod theme;
mod ui;
mod window;

use std::time::Instant;

use anyhow::Result;
use winit::event_loop::EventLoop;

fn main() -> Result<()> {
    let started = Instant::now();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let mut builder = EventLoop::<app::UserEvent>::with_user_event();
    platform::configure_event_loop(&mut builder);
    let event_loop = builder.build()?;
    let mut app = app::App::new(&event_loop, started);
    event_loop.run_app(&mut app)?;
    Ok(())
}
