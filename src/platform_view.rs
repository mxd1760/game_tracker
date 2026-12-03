//! Widgets for platforms (#47): choosing a game's platforms, and the
//! "Manage platforms" window.

use eframe::egui;

use crate::game_listing::GameListing;
use crate::platforms::{Platform, PlatformId, Platforms};

/// At most this many existing platforms are offered as buttons at once.
const SHOWN_SUGGESTIONS: usize = 10;

/// The platform part of the edit form: the game's platforms (removable), a box
/// to type a new one, and buttons for existing platforms it isn't on yet.
/// `input` holds the typed text between frames.
pub fn platform_picker(
    ui: &mut egui::Ui,
    game: &mut GameListing,
    catalog: &Platforms,
    input: &mut String,
) {
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        for (i, name) in game.platforms.iter().enumerate() {
            ui.group(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(name);
                if ui.small_button("✖").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if game.platforms.is_empty() {
            ui.weak("None yet");
        }
    });
    if let Some(i) = remove {
        game.platforms.remove(i);
    }

    let mut add: Option<String> = None;
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(input)
                .hint_text("Type a platform, e.g. Steam")
                .desired_width(200.0),
        );
        let typed = input.trim();
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let can_add = !typed.is_empty() && !game.has_platform(typed);
        let label = match catalog.find(typed) {
            Some(_) => "Add",
            None => "Add new",
        };
        if ui.add_enabled(can_add, egui::Button::new(label)).clicked() || (enter && can_add) {
            // Reuse the existing spelling if there is one.
            add = Some(catalog.find(typed).map_or_else(|| typed.to_owned(), |p| p.name.clone()));
            if enter {
                edit.request_focus();
            }
        }
    });

    let suggestions = catalog.suggestions(game, input);
    if !suggestions.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for name in suggestions.into_iter().take(SHOWN_SUGGESTIONS) {
                if ui.small_button(format!("+ {name}")).clicked() {
                    add = Some(name.to_owned());
                }
            }
        });
    } else if catalog.0.is_empty() {
        ui.weak("Platforms you add are offered here for your other games.");
    }

    if let Some(name) = add {
        game.platforms.push(name);
        input.clear();
    }
}

/// Buttons for existing platforms that add a name to a comma-separated list,
/// for the log dialog's "Where do you play it?" question.
pub fn append_suggestions(ui: &mut egui::Ui, text: &mut String, catalog: &Platforms) {
    let typed: Vec<String> =
        text.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    ui.horizontal_wrapped(|ui| {
        for p in catalog.0.iter().take(SHOWN_SUGGESTIONS) {
            if typed.contains(&p.name.to_lowercase()) {
                continue;
            }
            if ui.small_button(format!("+ {}", p.name)).clicked() {
                let trimmed = text.trim_end().trim_end_matches(',');
                *text = if trimmed.trim().is_empty() {
                    p.name.clone()
                } else {
                    format!("{trimmed}, {}", p.name)
                };
            }
        }
    });
}

/// State of the "Manage platforms" window.
#[derive(Default)]
pub struct PlatformManager {
    pub open: bool,
    new_name: String,
    /// The platform being renamed, and the name typed so far.
    renaming: Option<(PlatformId, String)>,
    /// A platform awaiting a second click to delete.
    confirm_delete: Option<PlatformId>,
    /// "Turn a tag into a platform": the chosen tag.
    tag: String,
}

/// What the user asked for in the manager. The caller saves it and reports
/// errors (e.g. a name that's taken).
pub enum PlatformAction {
    Add(String),
    /// The platform with its new name and/or launch flag.
    Update(Platform),
    Delete(PlatformId),
    /// Move every game with this tag to a platform of the same name.
    FromTag(String),
}

/// Shows the manager window. `games_on` gives the number of games on a
/// platform; `tags` is every tag in the library, for the tag converter.
pub fn manager_window(
    ctx: &egui::Context,
    state: &mut PlatformManager,
    catalog: &Platforms,
    games_on: impl Fn(&str) -> usize,
    tags: &[String],
) -> Option<PlatformAction> {
    if !state.open {
        return None;
    }
    let mut action = None;
    let mut open = true;
    egui::Window::new("Platforms")
        .collapsible(false)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.weak(
                "Where your games live: a store, a console, or \"Installed locally\". \
                 Turn off \"Launch from this PC\" for consoles to hide the Play button and \
                 launch command on their games.",
            );
            ui.add_space(6.0);

            if catalog.0.is_empty() {
                ui.label("No platforms yet. Add one below, or on a game in Edit.");
            }
            egui::Grid::new("platforms").num_columns(4).striped(true).spacing([12.0, 4.0]).show(
                ui,
                |ui| {
                    for p in &catalog.0 {
                        match &mut state.renaming {
                            Some((id, name)) if *id == p.id => {
                                let edit = ui.text_edit_singleline(name);
                                let enter =
                                    edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if enter && !name.trim().is_empty() {
                                    action = Some(PlatformAction::Update(Platform {
                                        name: name.trim().to_owned(),
                                        ..p.clone()
                                    }));
                                }
                            }
                            _ => {
                                ui.label(&p.name);
                            }
                        }
                        let count = games_on(&p.name);
                        ui.weak(match count {
                            1 => "1 game".to_owned(),
                            n => format!("{n} games"),
                        });
                        let mut launchable = p.launchable;
                        if ui
                            .checkbox(&mut launchable, "Launch from this PC")
                            .on_hover_text(
                                "Off for consoles and other devices: their games get no Play \
                                 button or launch command. A game on several platforms is \
                                 launchable if any of them is.",
                            )
                            .changed()
                        {
                            action = Some(PlatformAction::Update(Platform { launchable, ..p.clone() }));
                        }
                        ui.horizontal(|ui| {
                            if state.confirm_delete == Some(p.id) {
                                let warning = if count == 0 {
                                    "Delete".to_owned()
                                } else {
                                    format!("Delete (removes it from {count})")
                                };
                                if ui.small_button(warning).clicked() {
                                    action = Some(PlatformAction::Delete(p.id));
                                }
                                if ui.small_button("Keep").clicked() {
                                    state.confirm_delete = None;
                                }
                            } else if state.renaming.as_ref().is_some_and(|(id, _)| *id == p.id) {
                                let name = state.renaming.as_ref().map(|(_, n)| n.trim()).unwrap_or("");
                                if ui.add_enabled(!name.is_empty(), egui::Button::new("Save").small()).clicked() {
                                    action = Some(PlatformAction::Update(Platform {
                                        name: name.to_owned(),
                                        ..p.clone()
                                    }));
                                }
                                if ui.small_button("Cancel").clicked() {
                                    state.renaming = None;
                                }
                            } else {
                                if ui.small_button("✏").on_hover_text("Rename").clicked() {
                                    state.renaming = Some((p.id, p.name.clone()));
                                }
                                if ui.small_button("✖").on_hover_text("Delete").clicked() {
                                    state.confirm_delete = Some(p.id);
                                }
                            }
                        });
                        ui.end_row();
                    }
                },
            );

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut state.new_name)
                        .hint_text("New platform, e.g. PlayStation 5")
                        .desired_width(200.0),
                );
                let name = state.new_name.trim();
                let can_add = !name.is_empty() && catalog.find(name).is_none();
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.add_enabled(can_add, egui::Button::new("Add")).clicked() || (enter && can_add) {
                    action = Some(PlatformAction::Add(name.to_owned()));
                }
            });

            if !tags.is_empty() {
                ui.add_space(6.0);
                ui.separator();
                ui.label("Turn a tag into a platform");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("tag_to_platform")
                        .selected_text(if state.tag.is_empty() { "Choose a tag" } else { &state.tag })
                        .show_ui(ui, |ui| {
                            for tag in tags {
                                ui.selectable_value(&mut state.tag, tag.clone(), tag);
                            }
                        });
                    if ui
                        .add_enabled(!state.tag.is_empty(), egui::Button::new("Convert"))
                        .on_hover_text(
                            "Every game with this tag is put on a platform of the same name, \
                             and the tag is removed from them.",
                        )
                        .clicked()
                    {
                        action = Some(PlatformAction::FromTag(state.tag.clone()));
                    }
                });
            }
        });
    if !open {
        *state = PlatformManager::default();
    }
    action
}

impl PlatformManager {
    /// Clears the input that `action` used, once it was saved.
    pub fn done(&mut self, action: &PlatformAction) {
        match action {
            PlatformAction::Add(_) => self.new_name.clear(),
            PlatformAction::Update(_) => self.renaming = None,
            PlatformAction::Delete(_) => self.confirm_delete = None,
            PlatformAction::FromTag(_) => self.tag.clear(),
        }
    }
}
