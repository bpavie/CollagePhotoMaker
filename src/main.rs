// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod arrangement;
mod export;
mod geometry;
mod history;
mod imaging;
mod layout;
mod model;
mod render;
mod rng;
mod smart_mosaic;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    // Folders, images or a saved .collage.json given on the command line are opened at start.
    let startup: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Collage")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 560.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("Collage", options, Box::new(move |cc| Ok(Box::new(app::CollageApp::new(cc, startup)))))
}
