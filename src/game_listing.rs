use serde::{Deserialize, Serialize};


pub type GameId = i64;
pub type MetaId = i64;

#[derive(PartialEq, Eq, Debug)]
pub enum GameMetadata{
    Tag(Option<MetaId>,String),
    LaunchCommand(Option<MetaId>,String),
    PersonalRating(Option<MetaId>,u8),
    TimePlayed(Option<MetaId>,u64),
    WebsiteLink(Option<MetaId>,WebLink),
}
#[derive(Serialize,Deserialize, PartialEq, Eq, Debug)]
pub struct WebLink{
    name:String,
    url:String
}
pub const WEBSITE: &str = "WEBSITE";
pub const TIME_PLAYED: &str = "TIME_PLAYED";
pub const PERSONAL_RATING: &str = "PERSONAL_RATING";
pub const LAUNCH_COMMAND: &str = "LAUNCH_COMMAND";
pub const TAG: &str = "TAG";


impl GameMetadata{
    pub fn decode(t:&str,v:&str,id:MetaId)->Self{
        match t{
            WEBSITE =>{GameMetadata::WebsiteLink(Some(id),serde_json::from_str(&v).unwrap())},
            TIME_PLAYED =>{GameMetadata::TimePlayed(Some(id),v.parse::<u64>().unwrap())},
            PERSONAL_RATING =>{GameMetadata::PersonalRating(Some(id),v.parse::<u8>().unwrap())},
            LAUNCH_COMMAND =>{GameMetadata::LaunchCommand(Some(id),v.to_owned())}
            _=>{GameMetadata::Tag(Some(id),v.to_owned())}
        }
    }
}

#[derive(Default, PartialEq, Eq, Debug)]
pub struct GameListing{
    pub title:String,
    pub metadata:Vec<GameMetadata>
    // platform:String,
    // launch_command:Option<String>,
    // personal_rating:u8,
    // time_played: u128,
    // tags:Vec<String>
}




impl GameListing{
    pub fn from_title_and_platform(title:String)->Self{
        Self{title,..Default::default()}
    }
}