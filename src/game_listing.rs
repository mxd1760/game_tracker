use eframe::egui;
use serde::{Deserialize, Serialize};

pub type GameId = i64;
pub type MetaId = i64;

#[derive(PartialEq, Eq, Debug)]
pub enum GameMetadata {
    Tag(Option<MetaId>, String),
    LaunchCommand(Option<MetaId>, String),
    PersonalRating(Option<MetaId>, u8),
    TimePlayed(Option<MetaId>, u64),
    WebsiteLink(Option<MetaId>, WebLink),
}
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct WebLink {
    pub(crate) name: String,
    pub(crate) url: String,
}
pub const WEBSITE: &str = "WEBSITE";
pub const TIME_PLAYED: &str = "TIME_PLAYED";
pub const PERSONAL_RATING: &str = "PERSONAL_RATING";
pub const LAUNCH_COMMAND: &str = "LAUNCH_COMMAND";
pub const TAG: &str = "TAG";
pub const DELETE_SENTINAL: &str = "DELETE";


impl GameMetadata {
    pub fn decode(t: &str, v: &str, id: MetaId) -> Self {
        match t {
            WEBSITE => GameMetadata::WebsiteLink(Some(id), serde_json::from_str(&v).unwrap()),
            TIME_PLAYED => GameMetadata::TimePlayed(Some(id), v.parse::<u64>().unwrap()),
            PERSONAL_RATING => GameMetadata::PersonalRating(Some(id), v.parse::<u8>().unwrap()),
            LAUNCH_COMMAND => GameMetadata::LaunchCommand(Some(id), v.to_owned()),
            _ => GameMetadata::Tag(Some(id), v.to_owned()),
        }
    }

    pub fn draw_static(&self, ui: &mut egui::Ui) {
        match self {
            GameMetadata::Tag(_, tag) => ui.label(tag),
            GameMetadata::LaunchCommand(_, cmd) => ui.label(cmd),
            GameMetadata::PersonalRating(_, rating) => ui.label(rating.to_string()),
            GameMetadata::TimePlayed(_, time) => ui.label(time.to_string()),
            GameMetadata::WebsiteLink(_, web_link) => {
                let out = ui.link(&web_link.name);
                if out.clicked() {
                    if let Err(err) = open::that(&web_link.url) {
                        eprintln!("Failed to open link: {}", err);
                    }
                }
                out
            }
        };
    }
    pub fn draw_edit(&mut self, ui: &mut egui::Ui) -> Option<&str> {
        match self {
            GameMetadata::Tag(_, tag) => {
                let mut out = None;
                ui.horizontal(|ui|{
                    ui.text_edit_singleline(tag);
                    if ui.button("x").clicked(){
                        out = Some(DELETE_SENTINAL)
                    }
                });
                out
            }
            GameMetadata::LaunchCommand(_, cmd) => {
                ui.text_edit_singleline(cmd);
                None
            }
            GameMetadata::PersonalRating(_, rating) => {
                ui.add(egui::DragValue::new(rating));
                None
            }
            GameMetadata::TimePlayed(_, time) => {
                ui.add(egui::DragValue::new(time));
                None
            }
            GameMetadata::WebsiteLink(_, web_link) => {
                let mut out = None;
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut web_link.name);
                    ui.text_edit_singleline(&mut web_link.url);
                    if ui.button("x").clicked(){
                        out = Some(DELETE_SENTINAL);
                    }
                });
                out
            }
        }
    }
}

#[derive(Default, PartialEq, Eq, Debug)]
pub struct GameListing {
    pub title: String,
    pub metadata: Vec<GameMetadata>, // platform:String,
                                     // launch_command:Option<String>,
                                     // personal_rating:u8,
                                     // time_played: u128,
                                     // tags:Vec<String>
}

impl GameListing {
    pub fn from_title_and_platform(title: String) -> Self {
        Self {
            title,
            ..Default::default()
        }
    }
}
