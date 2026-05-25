#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod design_system;
mod model;
mod pipeline;
mod preview;
mod prompt;

use app::{app, set_initial_config};
use config::load_config;
use dioxus::prelude::*;
use dioxus_desktop::{Config as DesktopConfig, LogicalSize, WindowBuilder};

fn main() -> anyhow::Result<()> {
    let config = load_config()?;
    set_initial_config(config)?;

    let desktop_config = DesktopConfig::new()
        .with_background_color((250, 249, 246, 255))
        .with_disable_context_menu(true)
        .with_window(
            WindowBuilder::new()
                .with_title("AI 이미지 업스케일러")
                .with_inner_size(LogicalSize::new(1280.0, 800.0))
                .with_min_inner_size(LogicalSize::new(1280.0, 800.0)),
        );

    LaunchBuilder::desktop()
        .with_cfg(desktop_config)
        .launch(app);

    Ok(())
}
