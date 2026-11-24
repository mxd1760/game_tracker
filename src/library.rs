//! Searching, sorting and bulk-adding games. Pure functions, no UI or database.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::game_listing::{GameId, GameListing};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SortOrder {
    #[default]
    Title,
    Rating,
    Playtime,
    RecentlyAdded,
}

impl SortOrder {
    pub const ALL: [SortOrder; 4] = [
        SortOrder::Title,
        SortOrder::Rating,
        SortOrder::Playtime,
        SortOrder::RecentlyAdded,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortOrder::Title => "Title",
            SortOrder::Rating => "Rating",
            SortOrder::Playtime => "Playtime",
            SortOrder::RecentlyAdded => "Recently added",
        }
    }
}

/// Returns the ids of the games matching `filter_expression`, sorted by `sort`.
///
/// Syntax: space-separated terms must all match (AND); `|` separates
/// alternatives (OR). A term matches the title, or with a `tag:` prefix, a tag.
/// Matching is case-insensitive and by substring.
pub fn filter_and_sort(
    games: &HashMap<GameId, GameListing>,
    filter_expression: &str,
    sort: SortOrder,
) -> Vec<GameId> {
    let alternatives: Vec<Vec<String>> = filter_expression
        .split('|')
        .map(|part| part.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>())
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
    sort_games(&mut ids, games, sort);
    ids
}

fn matches_term(game: &GameListing, term: &str) -> bool {
    match term.strip_prefix("tag:") {
        Some(tag) => game.tags().any(|t| t.to_lowercase().contains(tag)),
        None => game.title.to_lowercase().contains(term),
    }
}

/// Sorts ids in place. Games without a rating/playtime go last; ties fall back
/// to title, then id, so the order is always stable.
pub fn sort_games(ids: &mut [GameId], games: &HashMap<GameId, GameListing>, sort: SortOrder) {
    let title = |id: &GameId| games[id].title.to_lowercase();
    match sort {
        SortOrder::Title => ids.sort_by_cached_key(|id| (title(id), *id)),
        SortOrder::Rating => {
            ids.sort_by_cached_key(|id| (Reverse(games[id].rating()), title(id), *id))
        }
        SortOrder::Playtime => {
            ids.sort_by_cached_key(|id| (Reverse(games[id].playtime_minutes()), title(id), *id))
        }
        // Ids are assigned in increasing order, so the highest id is the newest.
        SortOrder::RecentlyAdded => ids.sort_by_key(|id| Reverse(*id)),
    }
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
        assert_eq!(filter_and_sort(&library(), "  ", SortOrder::Title), vec![4, 2, 3, 1]);
    }

    #[test]
    fn terms_are_anded_and_alternatives_ored() {
        let lib = library();
        assert_eq!(filter_and_sort(&lib, "PORTAL", SortOrder::Title), vec![3, 1]);
        assert_eq!(filter_and_sort(&lib, "portal tag:coop", SortOrder::Title), vec![1]);
        assert_eq!(filter_and_sort(&lib, "tag:rogue | celeste", SortOrder::Title), vec![4, 2]);
        assert_eq!(filter_and_sort(&lib, "tag:nothing", SortOrder::Title), Vec::<GameId>::new());
    }

    #[test]
    fn a_game_matching_several_alternatives_appears_once() {
        let lib = library();
        assert_eq!(filter_and_sort(&lib, "portal | tag:puzzle | 2", SortOrder::Title), vec![3, 1]);
    }

    #[test]
    fn games_sharing_a_title_are_not_dropped() {
        let mut lib = library();
        lib.insert(5, game("Hades", &[], None, None));
        assert_eq!(filter_and_sort(&lib, "hades | tag:action", SortOrder::Title), vec![2, 5]);
    }

    #[test]
    fn sort_orders() {
        let lib = library();
        // Highest first, missing values last, ties broken by title.
        assert_eq!(filter_and_sort(&lib, "", SortOrder::Rating), vec![2, 4, 1, 3]);
        assert_eq!(filter_and_sort(&lib, "", SortOrder::Playtime), vec![4, 1, 3, 2]);
        assert_eq!(filter_and_sort(&lib, "", SortOrder::RecentlyAdded), vec![4, 3, 2, 1]);
    }

    #[test]
    fn bulk_titles_skip_blanks_and_duplicates() {
        let text = "  Hollow Knight \n\nhades\nOuter Wilds\r\nhollow knight\n   \n";
        let result = parse_bulk_titles(text, ["Hades", "Celeste"]);
        assert_eq!(result.new, vec!["Hollow Knight", "Outer Wilds"]);
        assert_eq!(result.duplicates, vec!["hades", "hollow knight"]);
    }
}
