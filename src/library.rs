//! Searching, sorting and bulk-adding games. Pure functions, no UI or database.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::game_listing::{GameId, GameListing};
use crate::sessions::{SessionStats, total_playtime};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SortOrder {
    #[default]
    Title,
    Rating,
    Playtime,
    RecentlyPlayed,
    RecentlyAdded,
}

impl SortOrder {
    pub const ALL: [SortOrder; 5] = [
        SortOrder::Title,
        SortOrder::Rating,
        SortOrder::Playtime,
        SortOrder::RecentlyPlayed,
        SortOrder::RecentlyAdded,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortOrder::Title => "Title",
            SortOrder::Rating => "Rating",
            SortOrder::Playtime => "Playtime",
            SortOrder::RecentlyPlayed => "Recently played",
            SortOrder::RecentlyAdded => "Recently added",
        }
    }
}

/// Returns the ids of the games matching `filter_expression`, sorted by `sort`.
///
/// Syntax: space-separated terms must all match (AND); `|` separates
/// alternatives (OR). A term matches the title, or with a `tag:` prefix a tag,
/// or with a `platform:` prefix a platform.
/// Matching is case-insensitive and by substring. `stats` holds each game's
/// logged sessions (games without any may be missing).
pub fn filter_and_sort(
    games: &HashMap<GameId, GameListing>,
    stats: &HashMap<GameId, SessionStats>,
    filter_expression: &str,
    sort: SortOrder,
) -> Vec<GameId> {
    let alternatives: Vec<Vec<String>> = filter_expression
        .split('|')
        .map(split_terms)
        .filter(|terms| !terms.is_empty())
        .collect();

    let mut ids: Vec<GameId> = games
        .iter()
        .filter(|(_, game)| {
            alternatives.is_empty()
                || alternatives
                    .iter()
                    .any(|terms| terms.iter().all(|term| matches_term(game, term)))
        })
        .map(|(&id, _)| id)
        .collect();
    sort_games(&mut ids, games, stats, sort);
    ids
}

fn matches_term(game: &GameListing, term: &str) -> bool {
    if let Some(tag) = term.strip_prefix("tag:") {
        game.tags().any(|t| t.to_lowercase().contains(tag))
    } else if let Some(platform) = term.strip_prefix("platform:") {
        // Exact, so "Switch" doesn't also list "Switch 2" games.
        game.platforms.iter().any(|p| p.to_lowercase() == platform)
    } else {
        game.title.to_lowercase().contains(term)
    }
}

/// Splits one alternative into lowercase terms at whitespace, except inside
/// double quotes: `platform:"switch 2" zelda` is two terms. Quotes are removed.
fn split_terms(text: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    terms.push(std::mem::take(&mut current));
                }
            }
            c => current.extend(c.to_lowercase()),
        }
    }
    if !current.is_empty() {
        terms.push(current);
    }
    terms
}

/// The search term for games on this platform, quoted if the name has spaces.
pub fn platform_term(name: &str) -> String {
    if name.contains(char::is_whitespace) {
        format!("platform:\"{name}\"")
    } else {
        format!("platform:{name}")
    }
}

/// Sorts ids in place. Games without a rating/playtime/session go last; ties
/// fall back to title, then id, so the order is always stable. Playtime is the
/// total: manually entered playtime plus logged sessions.
pub fn sort_games(
    ids: &mut [GameId],
    games: &HashMap<GameId, GameListing>,
    stats: &HashMap<GameId, SessionStats>,
    sort: SortOrder,
) {
    let title = |id: &GameId| games[id].title.to_lowercase();
    let stats_of = |id: &GameId| stats.get(id).copied().unwrap_or_default();
    match sort {
        SortOrder::Title => ids.sort_by_cached_key(|id| (title(id), *id)),
        SortOrder::Rating => {
            ids.sort_by_cached_key(|id| (Reverse(games[id].rating()), title(id), *id))
        }
        SortOrder::Playtime => ids.sort_by_cached_key(|id| {
            (Reverse(total_playtime(&games[id], &stats_of(id))), title(id), *id)
        }),
        SortOrder::RecentlyPlayed => {
            ids.sort_by_cached_key(|id| (Reverse(stats_of(id).last_played), title(id), *id))
        }
        // Ids are assigned in increasing order, so the highest id is the newest.
        SortOrder::RecentlyAdded => ids.sort_by_key(|id| Reverse(*id)),
    }
}

/// The games most worth suggesting right now, best first, at most `limit`.
/// Used where the user picks a game, such as the general "Log session" dialog.
///
/// PLACEHOLDER RANKING: recently played games first, then recently added
/// ones. This is the hook for smarter prioritization later: play statuses
/// (#41, e.g. put "active" games first and leave out "abandoned"), user-defined
/// priority expressions (#8) and dashboards (#42).
pub fn recently_relevant_games(
    games: &HashMap<GameId, GameListing>,
    stats: &HashMap<GameId, SessionStats>,
    limit: usize,
) -> Vec<GameId> {
    let mut ids: Vec<GameId> = games.keys().copied().collect();
    let last_played = |id: &GameId| stats.get(id).and_then(|s| s.last_played);
    // Played games by most recent day; never-played ones after, newest first.
    ids.sort_by_key(|id| (Reverse(last_played(id)), Reverse(*id)));
    ids.truncate(limit);
    ids
}

/// Games whose title matches `query` (same syntax as the search box), most
/// recently played first, at most `limit`.
pub fn search_games(
    games: &HashMap<GameId, GameListing>,
    stats: &HashMap<GameId, SessionStats>,
    query: &str,
    limit: usize,
) -> Vec<GameId> {
    let mut ids = filter_and_sort(games, stats, query, SortOrder::RecentlyPlayed);
    ids.truncate(limit);
    ids
}

/// True if the library already has a game with this title (ignoring case and
/// surrounding spaces).
pub fn has_title(games: &HashMap<GameId, GameListing>, title: &str) -> bool {
    let title = title.trim().to_lowercase();
    games.values().any(|g| g.title.trim().to_lowercase() == title)
}

/// The result of reading a pasted list of titles.
#[derive(Debug, PartialEq, Eq, Default)]
pub struct BulkTitles {
    /// Titles to add, in the order given.
    pub new: Vec<String>,
    /// Titles skipped because the library (or an earlier line) already has them.
    pub duplicates: Vec<String>,
}

/// Splits `text` into one title per non-blank line, trimmed. A title already in
/// `existing` (ignoring case) or repeated in `text` is reported as a duplicate.
pub fn parse_bulk_titles<'a>(text: &str, existing: impl IntoIterator<Item = &'a str>) -> BulkTitles {
    let mut seen: HashSet<String> = existing.into_iter().map(|t| t.trim().to_lowercase()).collect();
    let mut result = BulkTitles::default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if seen.insert(line.to_lowercase()) {
            result.new.push(line.to_owned());
        } else {
            result.duplicates.push(line.to_owned());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_listing::GameMetadata;

    fn game(title: &str, tags: &[&str], rating: Option<u8>, minutes: Option<u64>) -> GameListing {
        let mut g = GameListing::from_title(title.into());
        for t in tags {
            g.metadata.push(GameMetadata::Tag(None, (*t).into()));
        }
        if let Some(r) = rating {
            g.metadata.push(GameMetadata::PersonalRating(None, r));
        }
        if let Some(m) = minutes {
            g.metadata.push(GameMetadata::TimePlayed(None, m));
        }
        g
    }

    fn library() -> HashMap<GameId, GameListing> {
        HashMap::from([
            (1, game("Portal 2", &["puzzle", "coop"], Some(9), Some(600))),
            (2, game("Hades", &["roguelike", "action"], Some(10), None)),
            (3, game("portal", &["puzzle"], None, Some(200))),
            (4, game("Celeste", &["platformer"], Some(9), Some(900))),
        ])
    }

    #[test]
    fn empty_filter_lists_everything_by_title() {
        assert_eq!(filter_and_sort(&library(), &HashMap::new(), "  ", SortOrder::Title), vec![4, 2, 3, 1]);
    }

    #[test]
    fn terms_are_anded_and_alternatives_ored() {
        let lib = library();
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "PORTAL", SortOrder::Title), vec![3, 1]);
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "portal tag:coop", SortOrder::Title), vec![1]);
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "tag:rogue | celeste", SortOrder::Title), vec![4, 2]);
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "tag:nothing", SortOrder::Title), Vec::<GameId>::new());
    }

    #[test]
    fn platform_terms() {
        let mut lib = library();
        lib.get_mut(&1).unwrap().platforms = vec!["Steam".into()];
        lib.get_mut(&4).unwrap().platforms = vec!["Switch 2".into(), "Steam".into()];
        let search = |q: &str| filter_and_sort(&lib, &HashMap::new(), q, SortOrder::Title);
        assert_eq!(search("platform:steam"), vec![4, 1]);
        assert_eq!(search("platform:switch"), Vec::<GameId>::new(), "exact, not substring");
        assert_eq!(search("platform:\"SWITCH 2\" | hades"), vec![4, 2]);
        assert_eq!(search(&platform_term("Switch 2")), vec![4]);
        assert_eq!(platform_term("Steam"), "platform:Steam");
        assert_eq!(search("\"portal 2\""), vec![1], "quotes work for titles too");
    }

    #[test]
    fn a_game_matching_several_alternatives_appears_once() {
        let lib = library();
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "portal | tag:puzzle | 2", SortOrder::Title), vec![3, 1]);
    }

    #[test]
    fn games_sharing_a_title_are_not_dropped() {
        let mut lib = library();
        lib.insert(5, game("Hades", &[], None, None));
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "hades | tag:action", SortOrder::Title), vec![2, 5]);
    }

    #[test]
    fn sort_orders() {
        let lib = library();
        // Highest first, missing values last, ties broken by title.
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "", SortOrder::Rating), vec![2, 4, 1, 3]);
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "", SortOrder::Playtime), vec![4, 1, 3, 2]);
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "", SortOrder::RecentlyAdded), vec![4, 3, 2, 1]);
        assert_eq!(filter_and_sort(&lib, &HashMap::new(), "", SortOrder::RecentlyPlayed), vec![4, 2, 3, 1]);
    }

    #[test]
    fn suggestions_put_recently_played_then_recently_added_first() {
        use crate::sessions::SessionStats;
        use jiff::civil::date;
        let lib = library();
        let played = |d| SessionStats { count: 1, minutes: 10, last_played: Some(date(2026, 11, d)) };
        let stats = HashMap::from([(1, played(5)), (3, played(20))]);
        assert_eq!(recently_relevant_games(&lib, &stats, 10), vec![3, 1, 4, 2]);
        assert_eq!(recently_relevant_games(&lib, &stats, 2), vec![3, 1]);
        assert_eq!(recently_relevant_games(&lib, &HashMap::new(), 10), vec![4, 3, 2, 1]);
    }

    #[test]
    fn title_lookup_ignores_case_and_spaces() {
        let lib = library();
        assert!(has_title(&lib, "  CELESTE "));
        assert!(!has_title(&lib, "Celeste 2"));
        assert_eq!(search_games(&lib, &HashMap::new(), "portal", 1).len(), 1);
    }

    #[test]
    fn session_aware_sort_orders() {
        use crate::sessions::SessionStats;
        use jiff::civil::date;
        let lib = library();
        let stats = HashMap::from([
            // Hades: no manual playtime, 700 logged minutes, played most recently.
            (2, SessionStats { count: 3, minutes: 700, last_played: Some(date(2026, 12, 1)) }),
            // portal: 200 manual + 450 logged = 650.
            (3, SessionStats { count: 1, minutes: 450, last_played: Some(date(2026, 11, 2)) }),
        ]);
        assert_eq!(filter_and_sort(&lib, &stats, "", SortOrder::Playtime), vec![4, 2, 3, 1]);
        // Never-played games go last, by title.
        assert_eq!(filter_and_sort(&lib, &stats, "", SortOrder::RecentlyPlayed), vec![2, 3, 4, 1]);
    }

    #[test]
    fn bulk_titles_skip_blanks_and_duplicates() {
        let text = "  Hollow Knight \n\nhades\nOuter Wilds\r\nhollow knight\n   \n";
        let result = parse_bulk_titles(text, ["Hades", "Celeste"]);
        assert_eq!(result.new, vec!["Hollow Knight", "Outer Wilds"]);
        assert_eq!(result.duplicates, vec!["hades", "hollow knight"]);
    }
}
