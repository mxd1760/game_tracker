//! The "Import games" wizard (#13, #17, #45): pick a source, scan, review the
//! list, import. Scanning and the data model live in `crate::import`.
//!
//! Step 1 chooses the source (Steam or a folder) and its options. Step 2 shows
//! every game found, with titles and platforms editable and likely duplicates
//! unticked. Nothing is saved until "Import" is clicked, and then all games are
//! added in one transaction (`GTRepository::add_games`).

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui;

use crate::game_listing::{GameId, GameListing, format_playtime};
use crate::import::{self, Candidate, FolderMode};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Source {
    #[default]
    Steam,
    Folder,
}

/// The wizard's state, kept between frames.
pub struct ImportWizard {
    pub open: bool,
    source: Source,
    steam_path: String,
    folder_path: String,
    folder_mode: FolderMode,
    extensions: String,
    folder_platform: String,
    /// `Some` once a scan ran: step 2 (review).
    candidates: Option<Vec<Candidate>>,
    /// Copy Steam's playtime into "earlier playtime". Off by default: it's data
    /// the user didn't enter, so they opt in.
    with_playtime: bool,
    /// Narrows the review list by title.
    filter: String,
    error: Option<String>,
}

impl Default for ImportWizard {
    fn default() -> Self {
        Self {
            open: false,
            source: Source::default(),
            steam_path: import::find_steam()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            folder_path: String::new(),
            folder_mode: FolderMode::default(),
            extensions: import::DEFAULT_ROM_EXTENSIONS.to_owned(),
            folder_platform: import::LOCAL_PLATFORM.to_owned(),
            candidates: None,
            with_playtime: false,
            filter: String::new(),
            error: None,
        }
    }
}

impl ImportWizard {
    /// Call after the games were saved: closes and resets the wizard, keeping
    /// the paths typed so a later import starts from them.
    pub fn done(&mut self) {
        *self = Self {
            steam_path: std::mem::take(&mut self.steam_path),
            folder_path: std::mem::take(&mut self.folder_path),
            folder_mode: self.folder_mode,
            extensions: std::mem::take(&mut self.extensions),
            folder_platform: std::mem::take(&mut self.folder_platform),
            ..Self::default()
        };
    }

    fn scan(&mut self, games: &HashMap<GameId, GameListing>) {
        let result = match self.source {
            Source::Steam => import::scan_steam(&PathBuf::from(self.steam_path.trim())),
            Source::Folder => import::scan_folder(
                &PathBuf::from(self.folder_path.trim()),
                self.folder_mode,
                &self.extensions,
                self.folder_platform.trim(),
            ),
        };
        match result {
            Ok(mut found) if !found.is_empty() => {
                import::mark_duplicates(&mut found, games);
                self.candidates = Some(found);
                self.error = None;
                self.filter.clear();
            }
            Ok(_) => self.error = Some("No games found there.".into()),
            Err(e) => self.error = Some(e),
        }
    }
}

/// Shows the wizard. Returns the games to add when the user clicks Import.
pub fn import_window(
    ctx: &egui::Context,
    wizard: &mut ImportWizard,
    games: &HashMap<GameId, GameListing>,
) -> Option<Vec<GameListing>> {
    if !wizard.open {
        return None;
    }
    let mut open = true;
    let mut result = None;
    egui::Window::new("Import games")
        .collapsible(false)
        .default_width(640.0)
        .open(&mut open)
        .show(ctx, |ui| {
            if wizard.candidates.is_some() {
                result = review_step(ui, wizard);
            } else {
                source_step(ui, wizard, games);
            }
            if let Some(error) = &wizard.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
    if !open {
        wizard.open = false;
        wizard.candidates = None;
        wizard.error = None;
    }
    result
}

/// Step 1: where to import from.
fn source_step(ui: &mut egui::Ui, wizard: &mut ImportWizard, games: &HashMap<GameId, GameListing>) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut wizard.source, Source::Steam, "Steam");
        ui.selectable_value(&mut wizard.source, Source::Folder, "Folder on this PC");
    });
    ui.separator();
    match wizard.source {
        Source::Steam => {
            ui.label("Reads the games installed through Steam on this PC, from Steam's own library files.");
            ui.weak(
                "Only installed games are found. Each one gets its Steam app id, a launch command \
                 and a store link. Nothing is sent anywhere.",
            );
            ui.horizontal(|ui| {
                ui.label("Steam folder:");
                ui.add(
                    egui::TextEdit::singleline(&mut wizard.steam_path)
                        .desired_width(380.0)
                        .hint_text(r"C:\Program Files (x86)\Steam"),
                );
            });
        }
        Source::Folder => {
            ui.label("Adds the games in a folder you choose.");
            ui.horizontal(|ui| {
                ui.label("Folder:");
                ui.add(
                    egui::TextEdit::singleline(&mut wizard.folder_path)
                        .desired_width(420.0)
                        .hint_text(r"D:\Games"),
                );
            });
            ui.horizontal(|ui| {
                ui.radio_value(&mut wizard.folder_mode, FolderMode::Subfolders, "Each subfolder is a game")
                    .on_hover_text("The main .exe inside is guessed and used as the launch command");
                ui.radio_value(&mut wizard.folder_mode, FolderMode::Files, "Each file is a game")
                    .on_hover_text("For ROMs or disc images: the file opens with its default program (e.g. an emulator)");
            });
            if wizard.folder_mode == FolderMode::Files {
                ui.horizontal(|ui| {
                    ui.label("File types:");
                    ui.add(egui::TextEdit::singleline(&mut wizard.extensions).desired_width(300.0));
                });
            }
            ui.horizontal(|ui| {
                ui.label("Platform:");
                ui.add(
                    egui::TextEdit::singleline(&mut wizard.folder_platform).desired_width(200.0),
                )
                .on_hover_text(
                    "Given to every game found; you can change it per game in the next step",
                );
            });
        }
    }
    ui.add_space(6.0);
    let ready = match wizard.source {
        Source::Steam => !wizard.steam_path.trim().is_empty(),
        Source::Folder => !wizard.folder_path.trim().is_empty(),
    };
    if ui
        .add_enabled(
            ready,
            egui::Button::new(egui::RichText::new("Find games").strong()),
        )
        .clicked()
    {
        wizard.scan(games);
    }
}

/// Step 2: review what was found. Returns the games to add on Import.
fn review_step(ui: &mut egui::Ui, wizard: &mut ImportWizard) -> Option<Vec<GameListing>> {
    let mut back = false;
    let mut result = None;
    let with_playtime = &mut wizard.with_playtime;
    let filter = &mut wizard.filter;
    let candidates = wizard.candidates.as_mut()?;

    let selected = candidates.iter().filter(|c| c.selected).count();
    let duplicates = candidates
        .iter()
        .filter(|c| c.duplicate_of.is_some())
        .count();
    ui.label(format!(
        "Found {} games. Untick any you don't want, and fix titles if needed.",
        candidates.len()
    ));
    if duplicates > 0 {
        ui.weak(format!(
            "{duplicates} look like games already in your library and are unticked."
        ));
    }
    ui.horizontal(|ui| {
        ui.label("Filter:");
        ui.add(egui::TextEdit::singleline(filter).desired_width(160.0));
        let needle = filter.trim().to_lowercase();
        let shown = |c: &Candidate| needle.is_empty() || c.title.to_lowercase().contains(&needle);
        if ui
            .small_button("Tick all")
            .on_hover_text("Ticks every shown game")
            .clicked()
        {
            candidates
                .iter_mut()
                .filter(|c| shown(c))
                .for_each(|c| c.selected = true);
        }
        if ui.small_button("Untick all").clicked() {
            candidates
                .iter_mut()
                .filter(|c| shown(c))
                .for_each(|c| c.selected = false);
        }
    });
    if candidates
        .iter()
        .any(|c| c.playtime_minutes.is_some_and(|m| m > 0))
    {
        ui.checkbox(
            with_playtime,
            "Use Steam's playtime as each game's earlier playtime",
        )
        .on_hover_text("Read from Steam's local files. Your own logged sessions are added on top.");
    }

    let needle = filter.trim().to_lowercase();
    egui::ScrollArea::vertical()
        .max_height(380.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("import_review")
                .num_columns(4)
                .striped(true)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("");
                    ui.strong("Title");
                    ui.strong("Platform");
                    ui.strong("Launch / notes");
                    ui.end_row();
                    for c in candidates
                        .iter_mut()
                        .filter(|c| needle.is_empty() || c.title.to_lowercase().contains(&needle))
                    {
                        ui.checkbox(&mut c.selected, "");
                        ui.add(egui::TextEdit::singleline(&mut c.title).desired_width(220.0));
                        ui.add(egui::TextEdit::singleline(&mut c.platform).desired_width(110.0));
                        ui.horizontal(|ui| {
                            if let Some(existing) = &c.duplicate_of {
                                ui.colored_label(ui.visuals().warn_fg_color, "In library")
                                    .on_hover_text(format!(
                                        "Looks like \"{existing}\", which you already have"
                                    ));
                            }
                            if let Some(m) = c.playtime_minutes.filter(|m| *m > 0) {
                                ui.weak(format_playtime(m))
                                    .on_hover_text("Playtime according to Steam");
                            }
                            let launch = if c.launch_command.is_empty() {
                                "no launch command found"
                            } else {
                                &c.launch_command
                            };
                            ui.add(
                                egui::Label::new(egui::RichText::new(launch).weak().monospace())
                                    .truncate(),
                            )
                            .on_hover_text(format!(
                                "{}\nFound at {}",
                                launch,
                                c.source_path.display()
                            ));
                        });
                        ui.end_row();
                    }
                });
        });

    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("⬅ Back").clicked() {
            back = true;
        }
        let label = match selected {
            1 => "Import 1 game".to_owned(),
            n => format!("Import {n} games"),
        };
        let blank = candidates
            .iter()
            .any(|c| c.selected && c.title.trim().is_empty());
        let import = ui
            .add_enabled(
                selected > 0 && !blank,
                egui::Button::new(egui::RichText::new(label).strong()),
            )
            .on_disabled_hover_text("Every ticked game needs a title");
        if import.clicked() {
            result = Some(
                candidates
                    .iter()
                    .filter(|c| c.selected)
                    .map(|c| c.to_listing(*with_playtime))
                    .collect(),
            );
        }
    });
    if back {
        wizard.candidates = None;
    }
    result
}
