//! The game data model. Kept free of UI code so it can be unit tested.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::play_status::{PlayStatus, StatusEntry};

pub type GameId = i64;
pub type MetaId = i64;

/// Highest value accepted for [`GameMetadata::PersonalRating`].
pub const MAX_RATING: u8 = 10;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GameMetadata {
    Tag(Option<MetaId>, String),
    LaunchCommand(Option<MetaId>, String),
    PersonalRating(Option<MetaId>, u8),
    /// Whole minutes played.
    TimePlayed(Option<MetaId>, u64),
    WebsiteLink(Option<MetaId>, WebLink),
    /// Play status (#41). At most one per game.
    Status(Option<MetaId>, StatusEntry),
    /// Steam app id (#34), set by the Steam import. Other fields (launch
    /// command, store link, achievements) can be derived from it.
    SteamAppId(Option<MetaId>, u32),
    /// Hidden from the library list unless "Show hidden" is on. At most one per game.
    Hidden(Option<MetaId>),
    /// A row this version can't interpret (unknown type, or a value that fails to
    /// parse). Kept as-is so that saving the game never destroys data.
    Unknown(Option<MetaId>, String, String),
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct WebLink {
    pub(crate) name: String,
    pub(crate) url: String,
}

pub const WEBSITE: &str = "WEBSITE";
pub const TIME_PLAYED: &str = "TIME_PLAYED";
pub const PERSONAL_RATING: &str = "PERSONAL_RATING";
pub const LAUNCH_COMMAND: &str = "LAUNCH_COMMAND";
pub const TAG: &str = "TAG";
pub const STATUS: &str = "STATUS";
pub const STEAM_APP_ID: &str = "STEAM_APP_ID";
pub const HIDDEN: &str = "HIDDEN";

impl GameMetadata {
    /// Builds metadata from a database row. Never panics: anything unreadable
    /// becomes [`GameMetadata::Unknown`].
    pub fn decode(t: &str, v: &str, id: MetaId) -> Self {
        let id = Some(id);
        let decoded = match t {
            WEBSITE => serde_json::from_str(v)
                .ok()
                .map(|l| GameMetadata::WebsiteLink(id, l)),
            TIME_PLAYED => v.parse().ok().map(|m| GameMetadata::TimePlayed(id, m)),
            PERSONAL_RATING => v.parse().ok().map(|r| GameMetadata::PersonalRating(id, r)),
            LAUNCH_COMMAND => Some(GameMetadata::LaunchCommand(id, v.to_owned())),
            TAG => Some(GameMetadata::Tag(id, v.to_owned())),
            STATUS => StatusEntry::decode(v).map(|s| GameMetadata::Status(id, s)),
            STEAM_APP_ID => v.parse().ok().map(|a| GameMetadata::SteamAppId(id, a)),
            HIDDEN if v == "true" => Some(GameMetadata::Hidden(id)),
            _ => None,
        };
        decoded.unwrap_or_else(|| GameMetadata::Unknown(id, t.to_owned(), v.to_owned()))
    }

    /// The `(type, value)` pair stored in the database.
    pub fn encode(&self) -> serde_json::Result<(&str, String)> {
        Ok(match self {
            GameMetadata::Tag(_, v) => (TAG, v.clone()),
            GameMetadata::LaunchCommand(_, v) => (LAUNCH_COMMAND, v.clone()),
            GameMetadata::PersonalRating(_, v) => (PERSONAL_RATING, v.to_string()),
            GameMetadata::TimePlayed(_, v) => (TIME_PLAYED, v.to_string()),
            GameMetadata::WebsiteLink(_, v) => (WEBSITE, serde_json::to_string(v)?),
            GameMetadata::Status(_, v) => (STATUS, v.encode()?),
            GameMetadata::SteamAppId(_, v) => (STEAM_APP_ID, v.to_string()),
            GameMetadata::Hidden(_) => (HIDDEN, "true".to_owned()),
            GameMetadata::Unknown(_, t, v) => (t.as_str(), v.clone()),
        })
    }

    pub fn id(&self) -> Option<MetaId> {
        match self {
            GameMetadata::Tag(id, _)
            | GameMetadata::LaunchCommand(id, _)
            | GameMetadata::PersonalRating(id, _)
            | GameMetadata::TimePlayed(id, _)
            | GameMetadata::WebsiteLink(id, _)
            | GameMetadata::Status(id, _)
            | GameMetadata::SteamAppId(id, _)
            | GameMetadata::Hidden(id)
            | GameMetadata::Unknown(id, _, _) => *id,
        }
    }

    pub fn id_mut(&mut self) -> &mut Option<MetaId> {
        match self {
            GameMetadata::Tag(id, _)
            | GameMetadata::LaunchCommand(id, _)
            | GameMetadata::PersonalRating(id, _)
            | GameMetadata::TimePlayed(id, _)
            | GameMetadata::WebsiteLink(id, _)
            | GameMetadata::Status(id, _)
            | GameMetadata::SteamAppId(id, _)
            | GameMetadata::Hidden(id)
            | GameMetadata::Unknown(id, _, _) => id,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct GameListing {
    pub title: String,
    pub metadata: Vec<GameMetadata>,
    /// Names of the platforms the game is on (#47), in the order they were added.
    /// Stored in their own table; see `crate::platforms`.
    pub platforms: Vec<String>,
}

impl GameListing {
    pub fn from_title(title: String) -> Self {
        Self {
            title,
            ..Default::default()
        }
    }

    pub fn rating(&self) -> Option<u8> {
        self.metadata.iter().find_map(|m| match m {
            GameMetadata::PersonalRating(_, r) => Some(*r),
            _ => None,
        })
    }

    pub fn playtime_minutes(&self) -> Option<u64> {
        self.metadata.iter().find_map(|m| match m {
            GameMetadata::TimePlayed(_, t) => Some(*t),
            _ => None,
        })
    }

    pub fn launch_command(&self) -> Option<&str> {
        self.metadata.iter().find_map(|m| match m {
            GameMetadata::LaunchCommand(_, c) if !c.trim().is_empty() => Some(c.as_str()),
            _ => None,
        })
    }

    /// The play status the user set, if any. See `crate::play_status::shown_status`
    /// for what to show when there's none.
    pub fn status(&self) -> Option<StatusEntry> {
        self.metadata.iter().find_map(|m| match m {
            GameMetadata::Status(_, s) => Some(*s),
            _ => None,
        })
    }

    /// Sets (or with `None`, clears) the play status. A new status is dated
    /// `today`; setting the status the game already has keeps its date.
    pub fn set_status(&mut self, status: Option<PlayStatus>, today: Date) {
        let existing = self
            .metadata
            .iter()
            .position(|m| matches!(m, GameMetadata::Status(..)));
        match (status, existing) {
            (None, Some(i)) => {
                self.metadata.remove(i);
            }
            (None, None) => {}
            (Some(status), Some(i)) => {
                if let GameMetadata::Status(_, entry) = &mut self.metadata[i]
                    && entry.status != status
                {
                    *entry = StatusEntry {
                        status,
                        since: Some(today),
                    };
                }
            }
            (Some(status), None) => {
                self.metadata.push(GameMetadata::Status(
                    None,
                    StatusEntry {
                        status,
                        since: Some(today),
                    },
                ));
            }
        }
    }

    /// True if the game is hidden from the library list.
    pub fn is_hidden(&self) -> bool {
        self.metadata
            .iter()
            .any(|m| matches!(m, GameMetadata::Hidden(_)))
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        if hidden == self.is_hidden() {
            return;
        }
        if hidden {
            self.metadata.push(GameMetadata::Hidden(None));
        } else {
            self.metadata
                .retain(|m| !matches!(m, GameMetadata::Hidden(_)));
        }
    }

    /// The Steam app id, if the game came from Steam (or the user entered one).
    pub fn steam_app_id(&self) -> Option<u32> {
        self.metadata.iter().find_map(|m| match m {
            GameMetadata::SteamAppId(_, a) => Some(*a),
            _ => None,
        })
    }

    pub fn tags(&self) -> impl Iterator<Item = &str> {
        self.metadata.iter().filter_map(|m| match m {
            GameMetadata::Tag(_, t) => Some(t.as_str()),
            _ => None,
        })
    }

    /// True if the game is on this platform (ignoring case and surrounding spaces).
    pub fn has_platform(&self, name: &str) -> bool {
        let name = name.trim().to_lowercase();
        self.platforms
            .iter()
            .any(|p| p.trim().to_lowercase() == name)
    }

    /// Cleans up user input before saving: trims text, drops empty tags,
    /// platforms, links and launch commands, removes duplicate tags and platforms
    /// (ignoring case), names unnamed links after their URL, clamps the rating,
    /// and keeps only the first play status and hidden flag.
    pub fn tidy(&mut self) {
        self.title = self.title.trim().to_owned();
        let mut seen_platforms: Vec<String> = Vec::new();
        self.platforms.retain_mut(|p| {
            *p = p.trim().to_owned();
            let key = p.to_lowercase();
            if p.is_empty() || seen_platforms.contains(&key) {
                return false;
            }
            seen_platforms.push(key);
            true
        });
        let mut seen_tags: Vec<String> = Vec::new();
        let mut seen_status = false;
        let mut seen_hidden = false;
        self.metadata.retain_mut(|m| match m {
            GameMetadata::Tag(_, t) => {
                *t = t.trim().to_owned();
                let key = t.to_lowercase();
                if t.is_empty() || seen_tags.contains(&key) {
                    return false;
                }
                seen_tags.push(key);
                true
            }
            GameMetadata::LaunchCommand(_, c) => {
                *c = c.trim().to_owned();
                !c.is_empty()
            }
            GameMetadata::WebsiteLink(_, link) => {
                link.name = link.name.trim().to_owned();
                link.url = link.url.trim().to_owned();
                if link.name.is_empty() {
                    link.name = link.url.clone();
                }
                !link.url.is_empty()
            }
            GameMetadata::PersonalRating(_, r) => {
                *r = (*r).min(MAX_RATING);
                true
            }
            GameMetadata::Status(..) => !std::mem::replace(&mut seen_status, true),
            GameMetadata::Hidden(_) => !std::mem::replace(&mut seen_hidden, true),
            GameMetadata::TimePlayed(..)
            | GameMetadata::SteamAppId(..)
            | GameMetadata::Unknown(..) => true,
        });
    }
}

/// Formats minutes as `"12h 05m"`, or `"45m"` under an hour.
pub fn format_playtime(minutes: u64) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    if h == 0 {
        format!("{m}m")
    } else {
        format!("{h}h {m:02}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_never_panics_on_bad_values() {
        assert_eq!(
            GameMetadata::decode(TIME_PLAYED, "lots", 1),
            GameMetadata::Unknown(Some(1), TIME_PLAYED.into(), "lots".into())
        );
        assert_eq!(
            GameMetadata::decode(PERSONAL_RATING, "300", 2),
            GameMetadata::Unknown(Some(2), PERSONAL_RATING.into(), "300".into())
        );
        assert_eq!(
            GameMetadata::decode(WEBSITE, "{not json", 3),
            GameMetadata::Unknown(Some(3), WEBSITE.into(), "{not json".into())
        );
        assert_eq!(
            GameMetadata::decode("FUTURE_TYPE", "x", 4),
            GameMetadata::Unknown(Some(4), "FUTURE_TYPE".into(), "x".into())
        );
        assert_eq!(
            GameMetadata::decode(STATUS, r#"{"status":"wishlist"}"#, 5),
            GameMetadata::Unknown(Some(5), STATUS.into(), r#"{"status":"wishlist"}"#.into()),
            "a status this version doesn't know is kept"
        );
    }

    #[test]
    fn hidden_flag_is_set_once_and_cleared() {
        let mut game = GameListing::from_title("G".into());
        game.set_hidden(true);
        game.set_hidden(true);
        assert!(game.is_hidden());
        assert_eq!(game.metadata.len(), 1, "setting it twice adds one row");
        game.metadata.push(GameMetadata::Hidden(None));
        game.tidy();
        assert_eq!(game.metadata.len(), 1, "tidy keeps one");
        game.set_hidden(false);
        assert!(!game.is_hidden());
        assert!(game.metadata.is_empty());
        assert!(matches!(
            GameMetadata::decode(HIDDEN, "false", 1),
            GameMetadata::Unknown(..)
        ));
    }

    #[test]
    fn encode_decode_round_trip() {
        let items = [
            GameMetadata::Tag(Some(1), "rpg".into()),
            GameMetadata::LaunchCommand(Some(2), "steam://rungameid/620".into()),
            GameMetadata::PersonalRating(Some(3), 8),
            GameMetadata::TimePlayed(Some(4), 125),
            GameMetadata::WebsiteLink(
                Some(5),
                WebLink {
                    name: "Wiki".into(),
                    url: "https://x".into(),
                },
            ),
            GameMetadata::Unknown(Some(6), "OTHER".into(), "kept".into()),
            GameMetadata::Status(
                Some(7),
                StatusEntry {
                    status: PlayStatus::Paused,
                    since: Some(jiff::civil::date(2026, 12, 12)),
                },
            ),
            GameMetadata::SteamAppId(Some(8), 620),
            GameMetadata::Hidden(Some(9)),
        ];
        for item in items {
            let (t, v) = item.encode().unwrap();
            assert_eq!(GameMetadata::decode(t, &v, item.id().unwrap()), item);
        }
    }

    #[test]
    fn tidy_cleans_user_input() {
        let mut game = GameListing::from_title("  Portal  ".into());
        game.metadata = vec![
            GameMetadata::Tag(None, " Puzzle ".into()),
            GameMetadata::Tag(None, "puzzle".into()),
            GameMetadata::Tag(None, "   ".into()),
            GameMetadata::LaunchCommand(None, "  ".into()),
            GameMetadata::PersonalRating(None, 99),
            GameMetadata::WebsiteLink(
                None,
                WebLink {
                    name: "".into(),
                    url: " https://a ".into(),
                },
            ),
            GameMetadata::WebsiteLink(
                None,
                WebLink {
                    name: "Empty".into(),
                    url: "".into(),
                },
            ),
        ];
        game.platforms = vec![" Steam ".into(), "".into(), "steam".into(), "Switch".into()];
        game.tidy();
        assert_eq!(game.title, "Portal");
        assert_eq!(game.platforms, vec!["Steam", "Switch"]);
        assert_eq!(
            game.metadata,
            vec![
                GameMetadata::Tag(None, "Puzzle".into()),
                GameMetadata::PersonalRating(None, MAX_RATING),
                GameMetadata::WebsiteLink(
                    None,
                    WebLink {
                        name: "https://a".into(),
                        url: "https://a".into()
                    }
                ),
            ]
        );
    }

    #[test]
    fn setting_a_status_dates_it_and_keeps_one() {
        use jiff::civil::date;
        let mut game = GameListing::from_title("G".into());
        game.set_status(Some(PlayStatus::Playing), date(2026, 12, 1));
        game.set_status(Some(PlayStatus::Playing), date(2026, 12, 5));
        assert_eq!(
            game.status(),
            Some(StatusEntry {
                status: PlayStatus::Playing,
                since: Some(date(2026, 12, 1))
            }),
            "setting the same status keeps its date"
        );

        // A saved row keeps its id when the status changes, so it's updated in place.
        game.metadata = vec![GameMetadata::Status(Some(9), game.status().unwrap())];
        game.set_status(Some(PlayStatus::Completed), date(2026, 12, 12));
        assert_eq!(
            game.metadata,
            vec![GameMetadata::Status(
                Some(9),
                StatusEntry {
                    status: PlayStatus::Completed,
                    since: Some(date(2026, 12, 12))
                }
            )]
        );

        game.metadata.push(GameMetadata::Status(
            None,
            StatusEntry {
                status: PlayStatus::Paused,
                since: None,
            },
        ));
        game.tidy();
        assert_eq!(game.status().map(|s| s.status), Some(PlayStatus::Completed));
        assert_eq!(game.metadata.len(), 1, "tidy keeps only the first status");

        game.set_status(None, date(2026, 12, 12));
        assert_eq!(game.status(), None);
        assert!(game.metadata.is_empty());
    }

    #[test]
    fn playtime_formatting() {
        assert_eq!(format_playtime(0), "0m");
        assert_eq!(format_playtime(45), "45m");
        assert_eq!(format_playtime(60), "1h 00m");
        assert_eq!(format_playtime(725), "12h 05m");
    }
}
