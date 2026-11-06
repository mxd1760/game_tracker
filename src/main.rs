use eframe::egui;
use rusqlite::Connection;

mod game_listing;
mod game_tracker_app;
mod gt_repository;
use crate::{game_tracker_app::GameTrackerApp, gt_repository::GTRepository};

// #[cfg(test)]
// mod tests;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions::default();

    let db = Connection::open("games.db").unwrap();
    let repo = GTRepository::init_repo(db);

    eframe::run_native(
        "Game Tracker",
        options,
        Box::new(|_cc| Ok(Box::new(GameTrackerApp::with_repo(repo)))),
    )
}

#[derive(Default)]
struct UIInfo {
    title_text: String,
    platform_text: String,
    show_new_game_form: bool,
}

fn input_field_string(ui: &mut egui::Ui, label: &str, edit_text: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.text_edit_singleline(edit_text);
    });
}

fn _input_field_select(ui: &mut egui::Ui, label: &str, options: &[&str], edit_text: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(label)
            .selected_text(format!("{}", edit_text))
            .show_ui(ui, |ui| {
                for i in options {
                    ui.selectable_value(edit_text, i.to_string(), *i);
                }
            })
    });
}
