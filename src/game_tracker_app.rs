use std::collections::HashMap;

use eframe::egui;

use crate::{
    game_listing::{GameId, GameListing},
    game_view::{self, DetailAction, EditAction},
    gt_repository::GTRepository,
    launch,
    library::{self, SortOrder},
};

pub struct GameTrackerApp {
    repo: GTRepository,
    /// Every game, as last saved.
    games: HashMap<GameId, GameListing>,
    /// Ids shown in the list (filtered and sorted). Rebuilt by `refresh_list`.
    game_list: Vec<GameId>,
    filter_expression: String,
    sort: SortOrder,
    selected_game: Option<GameId>,
    /// While editing the selected game: the unsaved copy being edited.
    draft: Option<GameListing>,
    /// Set when leaving the draft would lose changes; holds what to do once the
    /// user has answered the "unsaved changes" prompt.
    pending: Option<PendingAction>,
    confirm_delete: bool,
    add_form: AddForm,
    status: Option<Status>,
}

#[derive(Clone, Copy)]
enum PendingAction {
    Select(Option<GameId>),
    CloseApp,
}

#[derive(Default)]
struct AddForm {
    open: bool,
    text: String,
}

struct Status {
    message: String,
    is_error: bool,
}

impl GameTrackerApp {
    pub fn with_repo(repo: GTRepository) -> Self {
        let (games, status) = match repo.get_all_games() {
            Ok(games) => (games, None),
            Err(e) => (
                HashMap::new(),
                Some(Status {
                    message: format!("Could not load games: {e}"),
                    is_error: true,
                }),
            ),
        };
        let mut app = Self {
            repo,
            games,
            game_list: Vec::new(),
            filter_expression: String::new(),
            sort: SortOrder::default(),
            selected_game: None,
            draft: None,
            pending: None,
            confirm_delete: false,
            add_form: AddForm::default(),
            status,
        };
        app.refresh_list();
        app
    }

    fn refresh_list(&mut self) {
        self.game_list = library::filter_and_sort(&self.games, &self.filter_expression, self.sort);
    }

    fn info(&mut self, message: impl Into<String>) {
        self.status = Some(Status { message: message.into(), is_error: false });
    }

    fn error(&mut self, message: impl Into<String>) {
        self.status = Some(Status { message: message.into(), is_error: true });
    }

    /// True if the draft differs from the saved game.
    fn has_unsaved_changes(&self) -> bool {
        match (&self.draft, self.selected_game) {
            (Some(draft), Some(id)) => self.games.get(&id) != Some(draft),
            _ => false,
        }
    }

    /// Runs `action` now, or first asks what to do with unsaved edits.
    fn request(&mut self, action: PendingAction) {
        if self.has_unsaved_changes() {
            self.pending = Some(action);
        } else {
            self.draft = None;
            self.perform(action);
        }
    }

    fn perform(&mut self, action: PendingAction) {
        match action {
            PendingAction::Select(id) => self.selected_game = id,
            PendingAction::CloseApp => {} // handled in `ui`, which has the context
        }
    }

    /// Saves the draft. Returns false (and keeps editing) if saving failed.
    fn save_draft(&mut self) -> bool {
        let (Some(id), Some(mut draft)) = (self.selected_game, self.draft.take()) else {
            return true;
        };
        draft.tidy();
        if draft.title.is_empty() {
            self.error("A game needs a title.");
            self.draft = Some(draft);
            return false;
        }
        match self.repo.save_game(&mut draft, Some(id)) {
            Ok(_) => {
                self.info(format!("Saved \"{}\".", draft.title));
                self.games.insert(id, draft);
                self.refresh_list();
                true
            }
            Err(e) => {
                self.error(format!("Could not save: {e}"));
                self.draft = Some(draft);
                false
            }
        }
    }

    fn delete_selected(&mut self) {
        let Some(id) = self.selected_game else { return };
        match self.repo.remove_game(id) {
            Ok(_) => {
                let title = self.games.remove(&id).map(|g| g.title).unwrap_or_default();
                self.info(format!("Deleted \"{title}\"."));
                self.selected_game = None;
                self.draft = None;
                self.refresh_list();
            }
            Err(e) => self.error(format!("Could not delete: {e}")),
        }
    }

    fn play(&mut self, id: GameId) {
        let Some(game) = self.games.get(&id) else { return };
        let title = game.title.clone();
        match game.launch_command().map(launch::launch) {
            Some(Ok(())) => self.info(format!("Launched \"{title}\".")),
            Some(Err(e)) => self.error(format!("Could not launch \"{title}\": {e}")),
            None => self.error(format!("\"{title}\" has no launch command.")),
        }
    }

    fn add_games(&mut self) {
        let titles =
            library::parse_bulk_titles(&self.add_form.text, self.games.values().map(|g| g.title.as_str()));
        if titles.new.is_empty() {
            return;
        }
        let mut new_games: Vec<GameListing> =
            titles.new.into_iter().map(GameListing::from_title).collect();
        match self.repo.add_games(&mut new_games) {
            Ok(ids) => {
                let mut message = match ids.len() {
                    1 => format!("Added \"{}\".", new_games[0].title),
                    n => format!("Added {n} games."),
                };
                if !titles.duplicates.is_empty() {
                    message += &format!(" Skipped {} already in the library.", titles.duplicates.len());
                }
                if let [only] = ids[..] {
                    self.request(PendingAction::Select(Some(only)));
                }
                self.games.extend(ids.into_iter().zip(new_games));
                self.refresh_list();
                self.add_form = AddForm::default();
                self.info(message);
            }
            Err(e) => self.error(format!("Could not add games: {e}")),
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("menu bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Add Games").clicked() {
                    self.add_form.open = true;
                }
                ui.weak(format!("{} games", self.games.len()));
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        if self.status.is_none() {
            return;
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(status) = &self.status {
                    if status.is_error {
                        ui.colored_label(ui.visuals().error_fg_color, &status.message);
                    } else {
                        ui.label(&status.message);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✖").on_hover_text("Dismiss").clicked() {
                        self.status = None;
                    }
                });
            });
        });
    }

    fn game_list_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("game_list")
            .resizable(true)
            .default_size(250.0)
            // .min_size(150.0)
            // .max_size(500.0)
            .show(ui, |ui| {
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.label("Search:");
                    changed |= ui
                        .text_edit_singleline(&mut self.filter_expression)
                        .on_hover_text(
                            "Words must all match the title. Use tag:name to match a tag \
                             and | between alternatives, e.g.  tag:rpg | portal",
                        )
                        .changed();
                    if ui.button("Clear").clicked() {
                        self.filter_expression.clear();
                        changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Sort:");
                    egui::ComboBox::from_id_salt("sort")
                        .selected_text(self.sort.label())
                        .show_ui(ui, |ui| {
                            for order in SortOrder::ALL {
                                changed |= ui
                                    .selectable_value(&mut self.sort, order, order.label())
                                    .changed();
                            }
                        });
                });
                if changed {
                    self.refresh_list();
                }
                ui.separator();

                if self.games.is_empty() {
                    ui.label("No games added yet");
                    return;
                }
                if self.game_list.is_empty() {
                    ui.label("No results found");
                    return;
                }
                let mut clicked = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for id in &self.game_list {
                        let selected = Some(*id) == self.selected_game;
                        if ui.selectable_label(selected, &self.games[id].title).clicked() {
                            clicked = Some(if selected { None } else { Some(*id) });
                        }
                    }
                });
                if let Some(target) = clicked {
                    self.request(PendingAction::Select(target));
                }
            });
    }

    fn details_panel(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            let Some(id) = self.selected_game else {
                ui.label("Nothing Selected");
                return;
            };
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(draft) = &mut self.draft {
                    match game_view::edit_form(ui, draft) {
                        Some(EditAction::Save) => {
                            self.save_draft();
                        }
                        Some(EditAction::Cancel) => self.draft = None,
                        Some(EditAction::Delete) => self.confirm_delete = true,
                        None => {}
                    }
                } else if let Some(game) = self.games.get(&id) {
                    match game_view::show_details(ui, game) {
                        Some(DetailAction::Play) => self.play(id),
                        Some(DetailAction::Edit) => self.draft = Some(game.clone()),
                        Some(DetailAction::FilterByTag(tag)) => {
                            self.filter_expression = format!("tag:{tag}");
                            self.refresh_list();
                        }
                        None => {}
                    }
                }
            });
        });
    }

    fn add_window(&mut self, ctx: &egui::Context) {
        if !self.add_form.open {
            return;
        }
        let mut open = true;
        let mut add = false;
        egui::Window::new("Add Games")
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("One title per line. Paste a whole list to add many at once.");
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut self.add_form.text)
                        .desired_rows(8)
                        .hint_text("Hollow Knight\nOuter Wilds\n…"),
                );
                if !edit.has_focus() && self.add_form.text.is_empty() {
                    edit.request_focus();
                }
                let titles = library::parse_bulk_titles(
                    &self.add_form.text,
                    self.games.values().map(|g| g.title.as_str()),
                );
                if !titles.duplicates.is_empty() {
                    ui.weak(format!(
                        "Already in your library (will be skipped): {}",
                        titles.duplicates.join(", ")
                    ));
                }
                ui.horizontal(|ui| {
                    let label = match titles.new.len() {
                        1 => "Add 1 game".to_owned(),
                        n => format!("Add {n} games"),
                    };
                    let ctrl_enter =
                        ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
                    if ui
                        .add_enabled(!titles.new.is_empty(), egui::Button::new(label))
                        .on_hover_text("Ctrl+Enter")
                        .clicked()
                        || (ctrl_enter && !titles.new.is_empty())
                    {
                        add = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.add_form = AddForm::default();
                    }
                });
            });
        if !open {
            self.add_form = AddForm::default();
        }
        if add {
            self.add_games();
        }
    }

    fn delete_window(&mut self, ctx: &egui::Context) {
        if !self.confirm_delete {
            return;
        }
        let title = self
            .selected_game
            .and_then(|id| self.games.get(&id))
            .map(|g| g.title.clone())
            .unwrap_or_default();
        egui::Window::new("Delete game?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("Permanently delete \"{title}\" and all of its details?"));
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        self.confirm_delete = false;
                        self.delete_selected();
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_delete = false;
                    }
                });
            });
    }

    fn unsaved_window(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending else { return };
        let mut resolved = None;
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("You have unsaved changes to this game.");
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        resolved = Some(true);
                    }
                    if ui.button("Discard").clicked() {
                        resolved = Some(false);
                    }
                    if ui.button("Keep editing").clicked() {
                        self.pending = None;
                    }
                });
            });
        if let Some(save) = resolved {
            self.pending = None;
            if save && !self.save_draft() {
                return; // stay in the editor so the error can be fixed
            }
            self.draft = None;
            self.perform(action);
            if let PendingAction::CloseApp = action {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

impl eframe::App for GameTrackerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Ask before closing the window with unsaved edits.
        if ctx.input(|i| i.viewport().close_requested()) && self.has_unsaved_changes() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(PendingAction::CloseApp);
        }

        self.top_bar(ui);
        self.status_bar(ui);
        self.game_list_panel(ui);
        self.details_panel(ui);
        self.add_window(&ctx);
        self.delete_window(&ctx);
        self.unsaved_window(&ctx);
    }
}
