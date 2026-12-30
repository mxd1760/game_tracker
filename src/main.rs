use std::path::{Path, PathBuf};

use eframe::egui;

mod achievements;
mod achievements_view;
mod activity;
mod activity_view;
mod game_listing;
mod game_tracker_app;
mod game_view;
mod gt_repository;
mod import;
mod import_view;
mod launch;
mod library;
mod platform_view;
mod platforms;
mod play_status;
mod session_view;
mod sessions;
mod suggest_view;
use crate::{game_tracker_app::GameTrackerApp, gt_repository::GTRepository};

#[cfg(test)]
mod tests;

const APP_NAME: &str = "Game Tracker";
const DB_FILE: &str = "games.db";

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .expect("assets/icon.png is a valid PNG");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(icon),
        ..Default::default()
    };

    let opened = database_path().and_then(|path| {
        GTRepository::open(&path)
            .map_err(|e| format!("Could not open the database at {}:\n\n{e}", path.display()))
    });

    match opened {
        Ok(repo) => eframe::run_native(
            APP_NAME,
            options,
            Box::new(|_cc| Ok(Box::new(GameTrackerApp::with_repo(repo)))),
        ),
        Err(message) => eframe::run_native(
            APP_NAME,
            options,
            Box::new(|_cc| Ok(Box::new(StartupError(message)))),
        ),
    }
}

/// Where the database lives. `GAME_TRACKER_DB` overrides it (handy for trying
/// things out without touching real data). Otherwise it's the platform data
/// folder, e.g. `%APPDATA%\GameTracker\data\games.db` on Windows, so the app
/// finds the same data no matter which folder it's started from.
fn database_path() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("GAME_TRACKER_DB") {
        return Ok(PathBuf::from(p));
    }
    let dirs = directories::ProjectDirs::from("", "", "GameTracker")
        .ok_or("Could not determine an application data folder.")?;
    let path = dirs.data_dir().join(DB_FILE);
    adopt_legacy_database(Path::new(DB_FILE), &path).map_err(|e| {
        format!(
            "Could not copy the existing {DB_FILE} to {}:\n\n{e}",
            path.display()
        )
    })?;
    Ok(path)
}

/// Earlier versions kept `games.db` in the working directory. If there's one
/// there and none at `target` yet, copy it over. The original is left in place.
fn adopt_legacy_database(legacy: &Path, target: &Path) -> std::io::Result<bool> {
    if target.exists() || !legacy.is_file() {
        return Ok(false);
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(legacy, target)?;
    Ok(true)
}

/// Shown instead of the main window when the database can't be opened.
struct StartupError(String);

impl eframe::App for StartupError {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Game Tracker could not start");
            ui.add_space(8.0);
            ui.label(&self.0);
            ui.add_space(8.0);
            ui.label("No data has been changed. Close this window once the problem is resolved.");
        });
    }
}
