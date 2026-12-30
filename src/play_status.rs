//! Play statuses (#41): where the user is with a game, such as "Playing" or
//! "Completed". No UI or database code.
//!
//! A status is optional. A game without one gets a guess from its playtime, so
//! features built on statuses (like the Pick page, #54) work before anything
//! has been entered.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::game_listing::GameListing;
use crate::sessions::{SessionStats, total_playtime};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayStatus {
    /// Not played yet.
    Unplayed,
    /// Actively playing: committed to it right now.
    Playing,
    /// Started, but not playing it right now (also "waiting on something").
    Paused,
    /// Finished. It can still be played again.
    Completed,
    /// Stopped for good.
    Abandoned,
}

impl PlayStatus {
    pub const ALL: [PlayStatus; 5] = [
        PlayStatus::Unplayed,
        PlayStatus::Playing,
        PlayStatus::Paused,
        PlayStatus::Completed,
        PlayStatus::Abandoned,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PlayStatus::Unplayed => "Unplayed",
            PlayStatus::Playing => "Playing",
            PlayStatus::Paused => "Paused",
            PlayStatus::Completed => "Completed",
            PlayStatus::Abandoned => "Abandoned",
        }
    }

    /// The name used in storage and in `status:` searches.
    pub fn key(self) -> &'static str {
        match self {
            PlayStatus::Unplayed => "unplayed",
            PlayStatus::Playing => "playing",
            PlayStatus::Paused => "paused",
            PlayStatus::Completed => "completed",
            PlayStatus::Abandoned => "abandoned",
        }
    }

    /// The icon shown next to the title in the game list. Unplayed has none,
    /// so a library of unplayed games isn't cluttered.
    pub fn icon(self) -> Option<&'static str> {
        match self {
            PlayStatus::Unplayed => None,
            PlayStatus::Playing => Some("▶"),
            PlayStatus::Paused => Some("⏸"),
            PlayStatus::Completed => Some("✔"),
            PlayStatus::Abandoned => Some("✖"),
        }
    }

    /// The label with its icon, e.g. "⏸ Paused".
    pub fn icon_label(self) -> String {
        match self.icon() {
            Some(icon) => format!("{icon} {}", self.label()),
            None => self.label().to_owned(),
        }
    }
}

/// A status the user set, and the day it was set (`None` if unknown).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StatusEntry {
    pub status: PlayStatus,
    pub since: Option<Date>,
}

/// How a [`StatusEntry`] is stored: JSON, with the date as `YYYY-MM-DD`.
#[derive(Serialize, Deserialize)]
struct StoredStatus {
    status: PlayStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    since: Option<String>,
}

impl StatusEntry {
    /// The stored value, e.g. `{"status":"paused","since":"2026-12-12"}`.
    pub fn encode(&self) -> serde_json::Result<String> {
        serde_json::to_string(&StoredStatus {
            status: self.status,
            since: self.since.map(|d| d.to_string()),
        })
    }

    /// `None` if the value can't be read (unknown status or a bad date).
    pub fn decode(value: &str) -> Option<Self> {
        let stored: StoredStatus = serde_json::from_str(value).ok()?;
        let since = match stored.since {
            Some(text) => Some(text.parse().ok()?),
            None => None,
        };
        Some(Self {
            status: stored.status,
            since,
        })
    }
}

/// A game's status as shown: the one the user set, or a guess from its playtime.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShownStatus {
    Set(StatusEntry),
    /// No status set, and no playtime or sessions.
    GuessedUnplayed,
    /// No status set, but it has been played.
    GuessedStarted,
}

impl ShownStatus {
    /// What to show, e.g. "⏸ Paused" or "Started".
    pub fn label(self) -> String {
        match self {
            ShownStatus::Set(entry) => entry.status.icon_label(),
            ShownStatus::GuessedUnplayed => PlayStatus::Unplayed.label().to_owned(),
            ShownStatus::GuessedStarted => "Started".to_owned(),
        }
    }

    /// The name a `status:` search matches. A guessed "unplayed" matches like a
    /// set one; a guessed start is `started`.
    pub fn search_key(self) -> &'static str {
        match self {
            ShownStatus::Set(entry) => entry.status.key(),
            ShownStatus::GuessedUnplayed => PlayStatus::Unplayed.key(),
            ShownStatus::GuessedStarted => "started",
        }
    }

    pub fn is_guess(self) -> bool {
        !matches!(self, ShownStatus::Set(_))
    }
}

/// Every name a `status:` search understands, for suggestions.
pub const SEARCH_KEYS: [&str; 6] = [
    "playing",
    "paused",
    "completed",
    "abandoned",
    "unplayed",
    "started",
];

/// The status to show for a game with these session stats.
pub fn shown_status(game: &GameListing, stats: &SessionStats) -> ShownStatus {
    match game.status() {
        Some(entry) => ShownStatus::Set(entry),
        None => guessed_status(game, stats),
    }
}

/// The status guessed from playtime alone, ignoring any status that's set.
pub fn guessed_status(game: &GameListing, stats: &SessionStats) -> ShownStatus {
    if stats.count > 0 || total_playtime(game, stats).is_some_and(|m| m > 0) {
        ShownStatus::GuessedStarted
    } else {
        ShownStatus::GuessedUnplayed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_listing::GameMetadata;
    use jiff::civil::date;

    #[test]
    fn entries_round_trip_and_bad_values_are_rejected() {
        let dated = StatusEntry {
            status: PlayStatus::Paused,
            since: Some(date(2026, 12, 12)),
        };
        assert_eq!(
            dated.encode().unwrap(),
            r#"{"status":"paused","since":"2026-12-12"}"#
        );
        assert_eq!(StatusEntry::decode(&dated.encode().unwrap()), Some(dated));
        let undated = StatusEntry {
            status: PlayStatus::Completed,
            since: None,
        };
        assert_eq!(undated.encode().unwrap(), r#"{"status":"completed"}"#);
        assert_eq!(
            StatusEntry::decode(&undated.encode().unwrap()),
            Some(undated)
        );

        assert_eq!(
            StatusEntry::decode(r#"{"status":"wishlist"}"#),
            None,
            "unknown status"
        );
        assert_eq!(
            StatusEntry::decode(r#"{"status":"paused","since":"yesterday"}"#),
            None,
            "bad date"
        );
        assert_eq!(StatusEntry::decode("paused"), None, "not JSON");
    }

    #[test]
    fn unset_status_is_guessed_from_playtime() {
        let mut game = GameListing::from_title("G".into());
        let none = SessionStats::default();
        let logged = SessionStats {
            count: 1,
            minutes: 30,
            last_played: Some(date(2026, 12, 1)),
        };
        assert_eq!(shown_status(&game, &none), ShownStatus::GuessedUnplayed);
        assert_eq!(shown_status(&game, &logged), ShownStatus::GuessedStarted);

        game.metadata.push(GameMetadata::TimePlayed(None, 0));
        assert_eq!(
            shown_status(&game, &none),
            ShownStatus::GuessedUnplayed,
            "zero playtime isn't playing"
        );
        game.metadata = vec![GameMetadata::TimePlayed(None, 90)];
        assert_eq!(shown_status(&game, &none), ShownStatus::GuessedStarted);

        game.set_status(Some(PlayStatus::Abandoned), date(2026, 12, 12));
        assert_eq!(
            guessed_status(&game, &none),
            ShownStatus::GuessedStarted,
            "a set status is ignored"
        );
        let shown = shown_status(&game, &logged);
        assert_eq!(shown.search_key(), "abandoned");
        assert!(!shown.is_guess());
        assert_eq!(shown.label(), "✖ Abandoned");
    }
}
