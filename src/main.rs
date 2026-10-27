use std::collections::HashMap;

use eframe::egui;
use rusqlite::Connection;

mod gt_repository; 
use crate::gt_repository::GTRepository;

// #[cfg(test)]
// mod tests;


fn main() -> eframe::Result {
    let options = eframe::NativeOptions::default();

    let db = Connection::open("games.db").unwrap();
    let repo = GTRepository::init_repo(db);

    eframe::run_native(
        "Game Tracker", 
        options, 
        Box::new(|_cc| Ok(Box::new(GameTrackerApp::with_repo(repo)))))
}


// #[derive(Default)]
struct GameTrackerApp{
    // all games loaded
    games: HashMap<GameId,GameListing>,
    // sorted/filtered game list
    game_list:Vec<GameId>,
    filter_expression:String,
    // filter expression
    ui_info:UIInfo,
    repo:GTRepository,
    // currently selected game state
    selected_game: Option<GameId>,
    is_editing_selected_game:bool,
}

impl GameTrackerApp{
    fn with_repo(repo:GTRepository)->Self{
        let games:HashMap<GameId,GameListing> = repo.get_all_games().unwrap();
        let filter_expression = "".to_owned();
        let game_list:Vec<GameId> = Self::get_filtered_games(&games,filter_expression.as_str());

        Self { 
            games, 
            game_list, 
            filter_expression,
            ui_info: UIInfo::default(), 
            repo,
            selected_game:None,
            is_editing_selected_game:false
        }
    }

    // fn load_games_from_db(db:&Connection)->rusqlite::Result<HashMap<GameId,GameListing>>{
    //     let mut statement = db.prepare(
    //         "SELECT title, platform, id FROM games"
    //     )?;

    //     let games = statement.query_map([], |row| {
    //         let game = GameListing {
    //             title: row.get(0)?,
    //             ..Default::default() // TODO extract more fields
    //         };
    //         let id:GameId = row.get(2)?;
    //         Ok((id,game))
    //     })?;
    //     games.collect::<Result<HashMap<GameId,GameListing>,_>>()
    // }

    fn get_filtered_games(games:&HashMap<GameId,GameListing>,filter_expression:&str)->Vec<GameId>{
        if filter_expression == ""{
            return games.keys().copied().collect();
        }else{
            todo!();
        }
    }
    fn update_game_list(&mut self){
        self.game_list = Self::get_filtered_games(&self.games, self.filter_expression.as_str());
    }

    fn _save_all_games(&self) -> rusqlite::Result<()>{
        for (id,game) in &self.games{
            self.repo.save_game(game, Some(*id))?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct UIInfo{
    title_text:String,
    platform_text:String,
    show_new_game_form:bool,
}

type GameId = i64;
type MetaId = i64;

#[derive(PartialEq, Eq, Debug)]
enum GameMetadata{
    Tag(Option<MetaId>,String),
    LaunchCommand(Option<MetaId>,String),
    PersonalRating(Option<MetaId>,u8),
    TimePlayed(Option<MetaId>,u64),
    WebsiteLink(Option<MetaId>,String),
}
const WEBSITE: &str = "WEBSITE";
const TIME_PLAYED: &str = "TIME_PLAYED";
const PERSONAL_RATING: &str = "PERSONAL_RATING";
const LAUNCH_COMMAND: &str = "LAUNCH_COMMAND";
const TAG: &str = "TAG";

impl GameMetadata{
    fn decode(t:&str,v:&str,id:MetaId)->Self{
        match t{
            WEBSITE =>{GameMetadata::WebsiteLink(Some(id),v.to_owned())},
            TIME_PLAYED =>{GameMetadata::TimePlayed(Some(id),v.parse::<u64>().unwrap())},
            PERSONAL_RATING =>{GameMetadata::PersonalRating(Some(id),v.parse::<u8>().unwrap())},
            LAUNCH_COMMAND =>{GameMetadata::LaunchCommand(Some(id),v.to_owned())}
            _=>{GameMetadata::Tag(Some(id),v.to_owned())}
        }
    }
}


#[derive(Default, PartialEq, Eq, Debug)]
pub struct GameListing{
    title:String,
    metadata:Vec<GameMetadata>
    // platform:String,
    // launch_command:Option<String>,
    // personal_rating:u8,
    // time_played: u128,
    // tags:Vec<String>
}




impl GameListing{
    fn from_title_and_platform(title:String)->Self{
        Self{title,..Default::default()}
    }

    // fn load_from_db_by_title(db:&Connection,title:&str)->rusqlite::Result<Option<Self>>{
    //     let mut statement = db.prepare(
    //         "SELECT title, platform, id FROM games WHERE title = ?1"
    //     )?;
    //     statement.query_row([title],|row| {
    //         let game = GameListing {
    //             title: row.get(0)?,
    //             platform: row.get(1)?,
    //             ..Default::default() // TODO extract more fields
    //         };
    //         // let id:GameId = row.get(2)?;
    //         Ok(game)
    //     }).optional()
    // }

    // fn load_from_db_by_id(db:&Connection,id:i64)->rusqlite::Result<Option<Self>>{
    //     let mut statement = db.prepare(
    //         "SELECT title, platform, id FROM games WHERE id = ?1"
    //     )?;
    //     statement.query_row([id],|row| {
    //         let game = GameListing {
    //             title: row.get(0)?,
    //             platform: row.get(1)?,
    //             ..Default::default() // TODO extract more fields
    //         };
    //         // let id:GameId = row.get(2)?;
    //         Ok(game)
    //     }).optional()
    // }

    // fn draw_as_list_item(&self,ui:&mut egui::Ui){
    //     // ui.label(format!("{:20} | {:10} | {:3} | {:5}",self.title,self.platform,self.personal_rating,self.time_played));
    //     ui.label(self.title.clone());
    //     // ui.label(self.platform.clone());
    //     // ui.label(format!("{}",self.personal_rating));
    //     // ui.label(format!("{}",self.time_played));
    //     ui.end_row();
    // }

    // fn add_to_db(&self,db:&Connection,id:Option<i64>) -> rusqlite::Result<GameId>{
    //     if let Some(id) = id{
    //         db.execute("INSERT INTO games (title, platform, id) VALUES (?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET 
    //         title = excluded.title,
    //         platform = excluded.platform"
    //         , (self.title.clone(), self.platform.clone(),id))?;
    //         Ok(id)
    //     } else {
    //         db.execute("INSERT INTO games (title, platform) VALUES (?1, ?2)", (self.title.clone(), self.platform.clone()))?;
    //         Ok(db.last_insert_rowid())
    //     }
    // }
}

// const PLATFORM_OPTIONS:[&'static str; 5]  = [
//     "Steam",
//     "PC exe",
//     "Switch 2",
//     "Dolphin",
//     "Other"
// ];

impl eframe::App for GameTrackerApp{
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame){
        egui::Panel::top("menu bar").show(ui,|ui|{
            if ui.button("Add Game").clicked(){
                self.ui_info.show_new_game_form = true;
            }
        });
        egui::Panel::left("game_list")
            .resizable(true)
            .default_size(250.0)
            .min_size(150.0)
            .max_size(500.0)
            .show(ui, |ui|{
            // egui::Grid::new("games").show(ui,|ui|{
                // ui.label("Game Title");
                // // ui.label("Platform");
                // // ui.label("Rating");
                // // ui.label("Playtime");
                // ui.end_row();
                // ui.label(format!("{:=<20}",""));
                // // ui.label(format!("{:=<10}",""));
                // // ui.label(format!("{:=<8}",""));
                // // ui.label(format!("{:=<8}",""));
                // ui.end_row();
                for id in &self.game_list{
                    let game_text = self.games.get(id).unwrap().title.clone();
                    // game.draw_as_list_item(ui);
                    let selected = Some(*id) == self.selected_game;
                    if ui.selectable_label(selected, game_text).clicked(){
                        if selected{
                            self.selected_game = None
                        }else{
                            self.selected_game = Some(*id)
                        }
                    }
                }

            // });
        });
        egui::CentralPanel::default().show(ui,|ui|{
            if let Some(id) = &self.selected_game{
                let game = &self.games.get(id).unwrap();
                if ui.button(
                    if !self.is_editing_selected_game{
                        "Begin Editing"
                    }else{
                        "Stop Editing"
                    }
                ).clicked(){
                    self.is_editing_selected_game = !self.is_editing_selected_game;
                }
                ui.label("Game Selected");
                ui.label(&game.title);
                // ui.label(&game.platform);
                // ui.label(format!("{:?}",&game.personal_rating));
                // ui.label(format!("{:?}",&game.time_played));
                // ui.label(format!("{:?}",&game.tags));
                if self.is_editing_selected_game{
                    let remaining_height = ui.available_height();
                    ui.allocate_ui_with_layout(
                        egui::vec2(50.0, remaining_height),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui.button("Delete").clicked(){
                                // TODO: add "are you sure" popup
                                self.is_editing_selected_game = false;
                                let id = self.selected_game.unwrap();
                                self.selected_game = None;
                                let _ = self.repo.remove_game(id);
                                self.games.remove(&id);
                                self.update_game_list();
                            };
                        }
                    );
                };
            }else{
                ui.label("Nothing Selected");
            }
        });
        if self.ui_info.show_new_game_form {
            egui::Window::new("Add Game")
            .collapsible(false)
            // .open(&mut self.ui_info.show_new_game_form)
            .show(ui, |ui|{
                input_field_string(ui,"Title",&mut self.ui_info.title_text);
                // input_field_select(ui,"Platform",&PLATFORM_OPTIONS,&mut self.ui_info.platform_text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min),|ui|{
                    if ui.button("Confirm").clicked() && self.ui_info.title_text.len()>0 {
                        let game = GameListing::from_title_and_platform(self.ui_info.title_text.clone());
                        let id = self.repo.save_game(&game, None).unwrap();
                        self.games.insert(id, game);
                        self.game_list = Self::get_filtered_games(&self.games, self.filter_expression.as_str());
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

fn input_field_string(ui:&mut egui::Ui,label:&str,edit_text:&mut String){
    ui.horizontal(|ui|{
        ui.label(label);
        ui.text_edit_singleline(edit_text);
    });
}

fn _input_field_select(ui:&mut egui::Ui, label:&str, options:&[&str],edit_text:&mut String){
    ui.horizontal(|ui|{
        ui.label(label);
        egui::ComboBox::from_id_salt(label)
        .selected_text(format!("{}",edit_text))
        .show_ui(ui, |ui| {
            for i in options{
                ui.selectable_value(edit_text, i.to_string() , *i );
            }
        })
    });
}
