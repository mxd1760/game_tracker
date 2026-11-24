//! Widgets for showing and editing one game.

use eframe::egui;

use crate::game_listing::{GameListing, GameMetadata, MAX_RATING, WebLink, format_playtime};

/// Something the user asked for from the details view.
pub enum DetailAction {
    Play,
    Edit,
    /// Show only games with this tag.
    FilterByTag(String),
}

pub fn show_details(ui: &mut egui::Ui, game: &GameListing) -> Option<DetailAction> {
    let mut action = None;

    ui.horizontal(|ui| {
        ui.heading(&game.title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Edit").clicked() {
                action = Some(DetailAction::Edit);
            }
            let play = ui.add_enabled(
                game.launch_command().is_some(),
                egui::Button::new(egui::RichText::new("▶ Play").strong()),
            );
            if play
                .on_disabled_hover_text("Add a launch command in Edit to play from here")
                .clicked()
            {
                action = Some(DetailAction::Play);
            }
        });
    });
    ui.separator();

    egui::Grid::new("game_details").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
        ui.label("Rating");
        match game.rating() {
            Some(r) => ui.label(format!("{r} / {MAX_RATING}")),
            None => ui.weak("—"),
        };
        ui.end_row();

        ui.label("Playtime");
        match game.playtime_minutes() {
            Some(m) => ui.label(format_playtime(m)),
            None => ui.weak("—"),
        };
        ui.end_row();

        if let Some(cmd) = game.launch_command() {
            ui.label("Launch");
            ui.monospace(cmd);
            ui.end_row();
        }

        let tags: Vec<&str> = game.tags().collect();
        if !tags.is_empty() {
            ui.label("Tags");
            ui.horizontal_wrapped(|ui| {
                for tag in tags {
                    if ui.small_button(tag).on_hover_text("Show games with this tag").clicked() {
                        action = Some(DetailAction::FilterByTag(tag.to_owned()));
                    }
                }
            });
            ui.end_row();
        }
    });

    let links: Vec<&WebLink> = game
        .metadata
        .iter()
        .filter_map(|m| match m {
            GameMetadata::WebsiteLink(_, l) => Some(l),
            _ => None,
        })
        .collect();
    if !links.is_empty() {
        ui.add_space(8.0);
        ui.label("Links");
        for link in links {
            ui.hyperlink_to(&link.name, &link.url).on_hover_text(&link.url);
        }
    }

    show_unreadable(ui, game);
    action
}

fn show_unreadable(ui: &mut egui::Ui, game: &GameListing) {
    let unknown: Vec<_> = game
        .metadata
        .iter()
        .filter_map(|m| match m {
            GameMetadata::Unknown(_, t, v) => Some((t, v)),
            _ => None,
        })
        .collect();
    if !unknown.is_empty() {
        ui.add_space(8.0);
        ui.collapsing(format!("Unreadable data ({})", unknown.len()), |ui| {
            ui.weak("Kept unchanged so nothing is lost. You can remove it in Edit.");
            for (t, v) in unknown {
                ui.monospace(format!("{t}: {v}"));
            }
        });
    }
}

/// What the user chose in the edit form.
pub enum EditAction {
    Save,
    Cancel,
    Delete,
}

pub fn edit_form(ui: &mut egui::Ui, draft: &mut GameListing) -> Option<EditAction> {
    let mut action = None;
    let mut remove: Option<usize> = None;

    ui.horizontal(|ui| {
        ui.label("Title");
        ui.add(egui::TextEdit::singleline(&mut draft.title).desired_width(f32::INFINITY));
    });
    ui.separator();

    egui::Grid::new("game_edit").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
        // Single-valued fields: one row each, or an "add" button when absent.
        let mut has = (false, false, false);
        for (i, item) in draft.metadata.iter_mut().enumerate() {
            match item {
                GameMetadata::PersonalRating(_, r) if !has.0 => {
                    has.0 = true;
                    ui.label("Rating");
                    ui.add(egui::DragValue::new(r).range(0..=MAX_RATING).suffix(format!(" / {MAX_RATING}")));
                }
                GameMetadata::TimePlayed(_, minutes) if !has.1 => {
                    has.1 = true;
                    ui.label("Playtime");
                    ui.horizontal(|ui| {
                        let (mut h, mut m) = (*minutes / 60, *minutes % 60);
                        ui.add(egui::DragValue::new(&mut h).suffix(" h"));
                        ui.add(egui::DragValue::new(&mut m).range(0..=59).suffix(" m"));
                        *minutes = h.saturating_mul(60).saturating_add(m);
                    });
                }
                GameMetadata::LaunchCommand(_, cmd) if !has.2 => {
                    has.2 = true;
                    ui.label("Launch");
                    ui.add(
                        egui::TextEdit::singleline(cmd)
                            .hint_text("steam://rungameid/…, a path to the game, or a command")
                            .desired_width(320.0),
                    )
                    .on_hover_text(
                        "A URL is opened by its handler (e.g. Steam).\n\
                         A path to an .exe starts it from its own folder.\n\
                         Anything else runs as a shell command.",
                    );
                }
                _ => continue,
            }
            if ui.small_button("✖").on_hover_text("Remove").clicked() {
                remove = Some(i);
            }
            ui.end_row();
        }
        let (has_rating, has_playtime, has_launch) = has;
        if !(has_rating && has_playtime && has_launch) {
            ui.label("");
            ui.horizontal(|ui| {
                if !has_rating && ui.button("+ Rating").clicked() {
                    draft.metadata.push(GameMetadata::PersonalRating(None, 0));
                }
                if !has_playtime && ui.button("+ Playtime").clicked() {
                    draft.metadata.push(GameMetadata::TimePlayed(None, 0));
                }
                if !has_launch && ui.button("+ Launch command").clicked() {
                    draft.metadata.push(GameMetadata::LaunchCommand(None, String::new()));
                }
            });
            ui.end_row();
        }
    });

    ui.add_space(8.0);
    ui.label("Tags");
    for (i, item) in draft.metadata.iter_mut().enumerate() {
        if let GameMetadata::Tag(_, tag) = item {
            ui.horizontal(|ui| {
                ui.text_edit_singleline(tag);
                if ui.small_button("✖").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
    }
    if ui.button("+ Tag").clicked() {
        draft.metadata.push(GameMetadata::Tag(None, String::new()));
    }

    ui.add_space(8.0);
    ui.label("Links");
    for (i, item) in draft.metadata.iter_mut().enumerate() {
        if let GameMetadata::WebsiteLink(_, link) = item {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut link.name).hint_text("Name").desired_width(120.0));
                ui.add(egui::TextEdit::singleline(&mut link.url).hint_text("https://…"));
                if ui.small_button("✖").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
    }
    if ui.button("+ Link").clicked() {
        draft.metadata.push(GameMetadata::WebsiteLink(
            None,
            WebLink { name: String::new(), url: String::new() },
        ));
    }

    for (i, item) in draft.metadata.iter().enumerate() {
        if let GameMetadata::Unknown(_, t, v) = item {
            ui.horizontal(|ui| {
                ui.weak(format!("Unreadable {t}: {v}"));
                if ui.small_button("✖").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
    }

    if let Some(i) = remove {
        draft.metadata.remove(i);
    }

    ui.add_space(12.0);
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            action = Some(EditAction::Save);
        }
        if ui.button("Cancel").clicked() {
            action = Some(EditAction::Cancel);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Delete game…").clicked() {
                action = Some(EditAction::Delete);
            }
        });
    });
    action
}
