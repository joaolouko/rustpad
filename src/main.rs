// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! RustPad — a lightweight, open-source soundpad.

mod app;
mod audio;
mod config;
mod decode;
mod hotkeys;
mod library;
mod model;
mod persistence;
mod ui;

use std::path::PathBuf;

use persistence::{LoadOutcome, Store};

fn main() -> eframe::Result {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("rustpad=info,warn"),
    )
    .init();

    // `RUSTPAD_CONFIG` overrides the state file location (portable mode / tests).
    let path = std::env::var_os("RUSTPAD_CONFIG")
        .map(PathBuf::from)
        .or_else(Store::default_location)
        .unwrap_or_else(|| PathBuf::from("rustpad-state.json"));
    let store = Store::new(path);
    log::info!("state file: {}", store.path().display());

    let (state, warning) = match store.load() {
        LoadOutcome::Fresh(s) | LoadOutcome::Loaded(s) => (s, None),
        LoadOutcome::Recovered {
            state,
            backup,
            error,
        } => {
            let where_ = backup
                .map(|b| format!(" Uma cópia foi guardada em {}.", b.display()))
                .unwrap_or_default();
            (
                state,
                Some(format!("{error}. Configuração reiniciada.{where_}")),
            )
        }
    };

    let size = state.settings.ui.window_size.unwrap_or([1180.0, 760.0]);
    let viewport = egui::ViewportBuilder::default()
        .with_title("RustPad")
        .with_app_id("rustpad")
        .with_inner_size(size)
        .with_min_inner_size([760.0, 480.0])
        .with_drag_and_drop(true)
        .with_icon(app_icon());

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "RustPad",
        options,
        Box::new(move |cc| Ok(Box::new(app::RustPadApp::new(cc, state, store, warning)))),
    )
}

/// Procedurally drawn window icon (violet rounded square with a play
/// triangle), so the binary needs no image assets or image decoders.
fn app_icon() -> egui::IconData {
    const N: usize = 64;
    let mut rgba = vec![0u8; N * N * 4];
    let r = 14.0f32;
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Rounded-rectangle coverage.
            let dx = (r - fx).max(fx - (N as f32 - r)).max(0.0);
            let dy = (r - fy).max(fy - (N as f32 - r)).max(0.0);
            let inside = (dx * dx + dy * dy).sqrt() <= r;
            if !inside {
                continue;
            }
            // Play triangle: x in [24, 46], |y - 32| <= (46 - x) * 0.6
            let tri = (22.0..=46.0).contains(&fx) && (fy - 32.0).abs() <= (46.0 - fx) * 0.62;
            let px = &mut rgba[(y * N + x) * 4..][..4];
            px.copy_from_slice(&if tri {
                [255, 255, 255, 255]
            } else {
                [0x8b, 0x5c, 0xf6, 255]
            });
        }
    }
    egui::IconData {
        rgba,
        width: N as u32,
        height: N as u32,
    }
}
