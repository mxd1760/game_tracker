use std::collections::HashMap;

use eframe::egui;

use crate::{
    UIInfo, game_listing::{DELETE_SENTINAL, GameId, GameListing, GameMetadata, MetaId, WebLink}, gt_repository::GTRepository, input_field_string,
};

pub struct GameTrackerApp {
    // all games loaded
    games: HashMap<GameId, GameListing>,
    // sorted/filtered game list
    game_list: Vec<GameId>,
    filter_expression: String,
    // filter expression
    ui_info: UIInfo,
    repo: GTRepository,
    // currently selected game state
    selected_game: Option<GameId>,
    is_editing_selected_game: bool,
}

impl GameTrackerApp {
    pub fn with_repo(repo: GTRepository) -> Self {
        let games: HashMap<GameId, GameListing> = repo.get_all_games().unwrap();
        let filter_expression = String::new();
        let game_list: Vec<GameId> = Self::get_filtered_games(&games, &filter_expression);

        Self {
            games,
            game_list,
            filter_expression,
            ui_info: UIInfo::default(),
            repo,
            selected_game: None,
            is_editing_selected_game: false,
        }
    }

    pub fn get_filtered_games(
        games: &HashMap<GameId, GameListing>,
        filter_expression: &str,
    ) -> Vec<GameId> {
        // Handle empty filter
        if filter_expression.trim().is_empty() {
            let mut game_ids: Vec<GameId> = games.keys().copied().collect();
            game_ids.sort_by(|&a, &b| {
                let title_a = games.get(&a).unwrap().title.to_lowercase();
                let title_b = games.get(&b).unwrap().title.to_lowercase();
                title_a.cmp(&title_b)
            });
            return game_ids;
        }

        // Split the filter expression by OR operator '|'
        let or_parts: Vec<&str> = filter_expression.split('|').collect();
        
        let mut matching_games: Vec<GameId> = Vec::new();
        
        for or_part in or_parts {
            let or_part = or_part.trim();
            if or_part.is_empty() {
                continue;
            }
            
            // For each OR part, collect games that match all the terms within it
            let mut matched_games: Vec<GameId> = games.keys().copied().collect();
            
            // Split the OR part into individual terms (space separated)
            let terms: Vec<&str> = or_part.split_whitespace().collect();
            
            for term in terms {
                matched_games = matched_games.into_iter()
                    .filter(|id| {
                        let game = games.get(id).unwrap();
                        let title = game.title.to_lowercase();
                        
                        // Check if this is a tag filter (starts with "tag:")
                        if term.starts_with("tag:") {
                            let tag_filter = &term[4..]; // Remove "tag:" prefix
                            
                            // Check if any of the game's tags match the tag filter
                            game.metadata.iter().any(|metadata| {
                                if let GameMetadata::Tag(_, tag_value) = metadata {
                                    tag_value.to_lowercase().contains(&tag_filter.to_lowercase())
                                } else {
                                    false
                                }
                            })
                        } else {
                            // Regular text search in title
                            title.contains(&term.to_lowercase())
                        }
                    })
                    .collect();
            }
            
            // Add the games matching this OR part to our results
            matching_games.extend(matched_games);
        }
        
        // Remove duplicates and sort alphabetically by title
        matching_games.sort_by(|&a, &b| {
            let title_a = games.get(&a).unwrap().title.to_lowercase();
            let title_b = games.get(&b).unwrap().title.to_lowercase();
            title_a.cmp(&title_b)
        });
        
        // Remove duplicates while preserving order
        matching_games.dedup();
        
        matching_games
    }
    pub fn update_game_list(&mut self) {
        self.game_list = Self::get_filtered_games(&self.games, self.filter_expression.as_str());
    }

    pub fn _save_all_games(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        for (id, game) in &mut self.games {
            self.repo.save_game(game, Some(*id))?;
        }
        Ok(())
    }
}

impl eframe::App for GameTrackerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("menu bar").show(ui, |ui| {
            if ui.button("Add Game").clicked() {
                self.ui_info.show_new_game_form = true;
            }
        });
        egui::Panel::left("game_list")
            .resizable(true)
            .default_size(250.0)
            .min_size(150.0)
            .max_size(500.0)
            .show(ui, |ui| {
                // Add search/filter input at the top of the game list panel
                ui.horizontal(|ui| {
                    ui.label("Search:");
                    ui.text_edit_singleline(&mut self.filter_expression);
                    if ui.button("Clear").clicked() {
                        self.filter_expression.clear();
                    }
                });
                
                // Compute filtered and sorted list fresh each frame for live search functionality
                let filtered_games = Self::get_filtered_games(&self.games, &self.filter_expression);

                // Show the filtered and sorted games
                if !filtered_games.is_empty() {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for id in &filtered_games {
                            let game_text = self.games.get(id).unwrap().title.clone();
                            let selected = Some(*id) == self.selected_game;
                            if ui.selectable_label(selected, game_text).clicked() {
                                if selected {
                                    self.selected_game = None
                                } else {
                                    self.selected_game = Some(*id)
                                }
                            }
                        }
                    });
                } else if self.filter_expression.is_empty() && self.games.is_empty() {
                    ui.label("No games added yet");
                } else if !self.filter_expression.is_empty() && filtered_games.is_empty() {
                    ui.label("No results found");
                }
            });

        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(id) = &self.selected_game {
                let game = self.games.get_mut(id).unwrap();
                if ui
                    .button(if !self.is_editing_selected_game {
                        "Edit Game"
                    } else {
                        "Save Changes"
                    })
                    .clicked()
                {
                    if self.is_editing_selected_game {
                        let _ = self.repo.save_game(game, Some(*id));
                    }
                    self.is_editing_selected_game = !self.is_editing_selected_game;
                }

                if !self.is_editing_selected_game {
                    ui.label(&game.title); // title
                    // metadata
                    for i in &game.metadata {
                        i.draw_static(ui);
                    }
                } else {
                    ui.text_edit_singleline(&mut game.title); // title
                    // metadata
                    let mut to_be_deleted = vec![];
                    for i in 0..game.metadata.len() {
                        let item:&mut GameMetadata = game.metadata.get_mut(i).unwrap();
                        match item.draw_edit(ui){
                            Some(v) => {
                                if v==DELETE_SENTINAL{
                                    to_be_deleted.push(i);
                                }
                            },
                            None => (),
                        }
                    }
                    for x in to_be_deleted{
                        let metadata = game.metadata.get(x).unwrap();
                        let meta_id:&Option<MetaId> = match metadata{
                            GameMetadata::Tag(g, _) => g,
                            GameMetadata::LaunchCommand(g, _) => g,
                            GameMetadata::PersonalRating(g, _) => g,
                            GameMetadata::TimePlayed(g, _) => g,
                            GameMetadata::WebsiteLink(g, _) => g,
                        };
                        match meta_id{
                            Some(mid) => self.repo.remove_metadata(*id, *mid).unwrap(),
                            None => (),
                        };
                        game.metadata.remove(x);
                    }
                    // add metadata buttons
                    if ui.button("add web link").clicked() {
                        game.metadata
                            .push(crate::game_listing::GameMetadata::WebsiteLink(
                                None,
                                WebLink {
                                    name: "".into(),
                                    url: "".into(),
                                },
                            ))
                    }
                    if ui.button("add Tag").clicked(){
                        game.metadata.push(crate::game_listing::GameMetadata::Tag(None, "".into()))
                    }
                    // delete button
                    let remaining_height = ui.available_height();
                    ui.allocate_ui_with_layout(
                        egui::vec2(50.0, remaining_height),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui.button("Delete").clicked() {
                                // TODO: add "are you sure" popup
                                self.is_editing_selected_game = false;
                                let id = self.selected_game.unwrap();
                                self.selected_game = None;
                                let _ = self.repo.remove_game(id);
                                self.games.remove(&id);
                                self.update_game_list();
                            };
                        },
                    );
                };
            } else {
                ui.label("Nothing Selected");
            }
        });
        if self.ui_info.show_new_game_form {
            egui::Window::new("Add Game")
                .collapsible(false)
                // .open(&mut self.ui_info.show_new_game_form)
                .show(ui, |ui| {
                    input_field_string(ui, "Title", &mut self.ui_info.title_text);
                    // input_field_select(ui,"Platform",&PLATFORM_OPTIONS,&mut self.ui_info.platform_text);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if ui.button("Confirm").clicked() && self.ui_info.title_text.len() > 0 {
                            let mut game = GameListing::from_title_and_platform(
                                self.ui_info.title_text.clone(),
                            );
                            let id = self.repo.save_game(&mut game, None).unwrap();
                            self.games.insert(id, game);
                            self.game_list = Self::get_filtered_games(
                                &self.games,
                                self.filter_expression.as_str(),
                            );
                            self.ui_info.title_text = "".into();
                            self.ui_info.platform_text = "".into();
                            self.ui_info.show_new_game_form = false;
                        }
                        if ui.button("Cancel").clicked() {
                            self.ui_info.show_new_game_form = false;
                        }
                    })
                });
        }
    }
}
