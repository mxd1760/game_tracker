//! Searching, sorting and bulk-adding games. Pure functions, no UI or database.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::game_listing::{GameId, GameListing, MAX_RATING};
use crate::play_status::{PlayStatus, ShownStatus, shown_status};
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

    /// The name saved in settings.
    pub fn key(self) -> &'static str {
        match self {
            SortOrder::Title => "title",
            SortOrder::Rating => "rating",
            SortOrder::Playtime => "playtime",
            SortOrder::RecentlyPlayed => "recently_played",
            SortOrder::RecentlyAdded => "recently_added",
        }
    }

    /// Reads a saved [`SortOrder::key`]; unknown names give the default.
    pub fn parse(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.key() == key)
            .unwrap_or_default()
    }
}

/// How the library list is split into collapsible groups.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GroupBy {
    /// One flat list.
    #[default]
    None,
    /// By the play status shown (a guessed one too).
    Status,
    /// By personal rating, highest first.
    Rating,
}

impl GroupBy {
    pub const ALL: [GroupBy; 3] = [GroupBy::None, GroupBy::Status, GroupBy::Rating];

    pub fn label(self) -> &'static str {
        match self {
            GroupBy::None => "Nothing",
            GroupBy::Status => "Status",
            GroupBy::Rating => "Rating",
        }
    }

    /// The name saved in settings.
    pub fn key(self) -> &'static str {
        match self {
            GroupBy::None => "none",
            GroupBy::Status => "status",
            GroupBy::Rating => "rating",
        }
    }

    /// Reads a saved [`GroupBy::key`]; unknown names give the default.
    pub fn parse(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|g| g.key() == key)
            .unwrap_or_default()
    }
}

/// One group of games in the library list.
#[derive(Debug, PartialEq, Eq)]
pub struct ListGroup {
    /// Stable name, used to remember which groups are collapsed, e.g.
    /// `status:completed` or `rating:8`. Unique across all [`GroupBy`] modes.
    pub key: String,
    pub label: String,
    pub ids: Vec<GameId>,
}

/// Splits `ids` into groups, keeping their order within each group. Only
/// groups with games are returned. With [`GroupBy::None`], there's one group.
pub fn group_games(
    ids: &[GameId],
    games: &HashMap<GameId, GameListing>,
    stats: &HashMap<GameId, SessionStats>,
    group_by: GroupBy,
) -> Vec<ListGroup> {
    // (rank, key, label) for each game; groups are ordered by rank.
    let group_of = |id: &GameId| -> (u8, String, String) {
        let game = &games[id];
        match group_by {
            GroupBy::None => (0, "all".into(), "All games".into()),
            GroupBy::Status => {
                let shown = shown_status(game, &stats.get(id).copied().unwrap_or_default());
                let (rank, status) = match shown {
                    ShownStatus::Set(entry) => match entry.status {
                        PlayStatus::Playing => (0, Some(PlayStatus::Playing)),
                        PlayStatus::Paused => (1, Some(PlayStatus::Paused)),
                        PlayStatus::Unplayed => (3, Some(PlayStatus::Unplayed)),
                        PlayStatus::Completed => (4, Some(PlayStatus::Completed)),
                        PlayStatus::Abandoned => (5, Some(PlayStatus::Abandoned)),
                    },
                    ShownStatus::GuessedStarted => (2, None),
                    // Set or guessed, unplayed is unplayed.
                    ShownStatus::GuessedUnplayed => (3, Some(PlayStatus::Unplayed)),
                };
                match status {
                    Some(s) => (rank, format!("status:{}", s.key()), s.icon_label()),
                    None => (
                        rank,
                        "status:started".into(),
                        "Started (no status set)".into(),
                    ),
                }
            }
            GroupBy::Rating => match game.rating() {
                Some(r) => (
                    MAX_RATING.saturating_sub(r),
                    format!("rating:{r}"),
                    format!("★ {r} / {MAX_RATING}"),
                ),
                None => (u8::MAX, "rating:none".into(), "Not rated".into()),
            },
        }
    };
    let mut groups: Vec<(u8, ListGroup)> = Vec::new();
    for id in ids {
        let (rank, key, label) = group_of(id);
        match groups.iter_mut().find(|(_, g)| g.key == key) {
            Some((_, group)) => group.ids.push(*id),
            None => groups.push((
                rank,
                ListGroup {
                    key,
                    label,
                    ids: vec![*id],
                },
            )),
        }
    }
    groups.sort_by_key(|(rank, _)| *rank);
    groups.into_iter().map(|(_, g)| g).collect()
}

/// Returns the ids of the games matching `filter_expression`, sorted by `sort`.
///
/// Syntax: space-separated terms must all match (AND); `|` separates
/// alternatives (OR). A term matches the title, or with a `tag:` prefix a tag,
/// with a `platform:` prefix a platform, or with a `status:` prefix the play
/// status shown for the game (a guessed one too: `status:unplayed`, `status:started`).
/// Matching is case-insensitive and by substring, except platforms and
/// statuses, which must match exactly. `stats` holds each game's logged
/// sessions (games without any may be missing).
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
        .filter(|(id, game)| {
            let stats = stats.get(id).copied().unwrap_or_default();
            alternatives.is_empty()
                || alternatives
                    .iter()
                    .any(|terms| terms.iter().all(|term| matches_term(game, &stats, term)))
        })
        .map(|(&id, _)| id)
        .collect();
    sort_games(&mut ids, games, stats, sort);
    ids
}

fn matches_term(game: &GameListing, stats: &SessionStats, term: &str) -> bool {
    if let Some(tag) = term.strip_prefix("tag:") {
        game.tags().any(|t| t.to_lowercase().contains(tag))
    } else if let Some(platform) = term.strip_prefix("platform:") {
        // Exact, so "Switch" doesn't also list "Switch 2" games.
        game.platforms.iter().any(|p| p.to_lowercase() == platform)
    } else if let Some(status) = term.strip_prefix("status:") {
        // Exact, so "status:p" doesn't mix Playing and Paused.
        shown_status(game, stats).search_key() == status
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

/// Every tag in the library, most used first (ties by name). Tags differing
/// only in case count as one, spelled as first seen.
pub fn tags_by_use(games: &HashMap<GameId, GameListing>) -> Vec<String> {
    let mut ids: Vec<&GameId> = games.keys().collect();
    ids.sort(); // oldest game first, so "first seen" is stable
    let mut counts: Vec<(String, usize)> = Vec::new();
    for id in ids {
        for tag in games[id].tags() {
            match counts
                .iter_mut()
                .find(|(t, _)| t.to_lowercase() == tag.to_lowercase())
            {
                Some((_, n)) => *n += 1,
                None => counts.push((tag.to_owned(), 1)),
            }
        }
    }
    counts.sort_by_key(|(t, n)| (Reverse(*n), t.to_lowercase()));
    counts.into_iter().map(|(t, _)| t).collect()
}

/// The names that match what's been typed so far, best first, keeping the
/// given order within each group: names starting with `query`, then names with
/// a word starting with it, then names containing it anywhere. Ignores case.
/// An empty query matches everything.
pub fn rank_matches<'a>(names: &[&'a str], query: &str) -> Vec<&'a str> {
    let mut ranked: Vec<(u8, &str)> = names
        .iter()
        .filter_map(|n| match_rank(n, query).map(|r| (r, *n)))
        .collect();
    ranked.sort_by_key(|(r, _)| *r); // stable: keeps the given order within a rank
    ranked.into_iter().map(|(_, n)| n).collect()
}

/// How well `name` matches `query` for [`rank_matches`]: 0 = starts with it,
/// 1 = a word starts with it, 2 = contains it, `None` = no match. Ignores case.
pub fn match_rank(name: &str, query: &str) -> Option<u8> {
    let query = query.trim().to_lowercase();
    let name = name.to_lowercase();
    if name.starts_with(&query) {
        Some(0)
    } else if name
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with(&query))
    {
        Some(1)
    } else if name.contains(&query) {
        Some(2)
    } else {
        None
    }
}

/// The kind of name a search term is being completed with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TermKind {
    Tag,
    Platform,
    Status,
}

impl TermKind {
    const ALL: [TermKind; 3] = [TermKind::Tag, TermKind::Platform, TermKind::Status];

    fn prefix(self) -> &'static str {
        match self {
            TermKind::Tag => "tag:",
            TermKind::Platform => "platform:",
            TermKind::Status => "status:",
        }
    }
}

/// A `tag:`, `platform:` or `status:` term being typed at the end of a search.
#[derive(Debug, PartialEq, Eq)]
pub struct PartialTerm {
    pub kind: TermKind,
    /// Byte offset where the term starts in the search text.
    pub start: usize,
    /// What's typed after the prefix so far, without quotes.
    pub typed: String,
}

/// Finds the `tag:`/`platform:`/`status:` term at the end of `expression`, if one is
/// being typed. A finished term (followed by a space) doesn't count.
pub fn partial_term(expression: &str) -> Option<PartialTerm> {
    let mut start = 0;
    let mut quoted = false;
    for (i, c) in expression.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && (c.is_whitespace() || c == '|') {
            start = i + c.len_utf8();
        }
    }
    let term = &expression[start..];
    let lower = term.to_lowercase();
    TermKind::ALL.into_iter().find_map(|kind| {
        lower.starts_with(kind.prefix()).then(|| PartialTerm {
            kind,
            start,
            typed: term[kind.prefix().len()..].replace('"', ""),
        })
    })
}

/// Replaces the partial term with the full `name` (quoted if it has spaces),
/// followed by a space ready for the next term.
pub fn complete_term(expression: &str, term: &PartialTerm, name: &str) -> String {
    let name = if name.contains(char::is_whitespace) {
        format!("\"{name}\"")
    } else {
        name.to_owned()
    };
    format!("{}{}{name} ", &expression[..term.start], term.kind.prefix())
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
            (
                Reverse(total_playtime(&games[id], &stats_of(id))),
                title(id),
                *id,
            )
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
/// PLACEHOLDER RANKING: games set to Playing (#41) first, then recently played
/// games, then recently added ones; Completed and Abandoned games last. This
/// is the hook for smarter prioritization later: the Pick page (#54),
/// user-defined priority expressions (#8) and dashboards (#42).
pub fn recently_relevant_games(
    games: &HashMap<GameId, GameListing>,
    stats: &HashMap<GameId, SessionStats>,
    limit: usize,
) -> Vec<GameId> {
    let mut ids: Vec<GameId> = games.keys().copied().collect();
    let last_played = |id: &GameId| stats.get(id).and_then(|s| s.last_played);
    let group = |id: &GameId| match games[id].status().map(|s| s.status) {
        Some(PlayStatus::Playing) => 0,
        Some(PlayStatus::Completed | PlayStatus::Abandoned) => 2,
        _ => 1,
    };
    // Within a group: played games by most recent day; never-played ones after, newest first.
    ids.sort_by_key(|id| (group(id), Reverse(last_played(id)), Reverse(*id)));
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
    games
        .values()
        .any(|g| g.title.trim().to_lowercase() == title)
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
pub fn parse_bulk_titles<'a>(
    text: &str,
    existing: impl IntoIterator<Item = &'a str>,
) -> BulkTitles {
    let mut seen: HashSet<String> = existing
        .into_iter()
        .map(|t| t.trim().to_lowercase())
        .collect();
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
    fn groups_keep_the_sort_order_inside_each_group() {
        use crate::sessions::SessionStats;
        use jiff::civil::date;
        let mut lib = library();
        let today = date(2026, 12, 12);
        lib.get_mut(&1)
            .unwrap()
            .set_status(Some(PlayStatus::Completed), today); // Portal 2
        lib.get_mut(&4)
            .unwrap()
            .set_status(Some(PlayStatus::Playing), today); // Celeste
        lib.insert(5, game("Tunic", &[], None, None));
        // Hades: no status, a logged session. portal: no status, earlier playtime. Tunic: nothing.
        let stats = HashMap::from([(
            2,
            SessionStats {
                count: 1,
                minutes: 30,
                last_played: Some(today),
            },
        )]);
        let sorted = filter_and_sort(&lib, &stats, "", SortOrder::Title); // Celeste, Hades, portal, Portal 2, Tunic
        let summary = |by| {
            group_games(&sorted, &lib, &stats, by)
                .into_iter()
                .map(|g| (g.key, g.ids))
                .collect::<Vec<_>>()
        };
        assert_eq!(summary(GroupBy::None), vec![("all".into(), sorted.clone())]);
        assert_eq!(
            summary(GroupBy::Status),
            vec![
                ("status:playing".into(), vec![4]),
                ("status:started".into(), vec![2, 3]),
                ("status:unplayed".into(), vec![5]),
                ("status:completed".into(), vec![1]),
            ]
        );
        assert_eq!(
            summary(GroupBy::Rating),
            vec![
                ("rating:10".into(), vec![2]),
                ("rating:9".into(), vec![4, 1]),
                ("rating:none".into(), vec![3, 5])
            ]
        );
    }

    #[test]
    fn saved_view_names_round_trip() {
        for order in SortOrder::ALL {
            assert_eq!(SortOrder::parse(order.key()), order);
        }
        for by in GroupBy::ALL {
            assert_eq!(GroupBy::parse(by.key()), by);
        }
        assert_eq!(
            GroupBy::parse("platform"),
            GroupBy::None,
            "unknown names fall back"
        );
    }

    #[test]
    fn empty_filter_lists_everything_by_title() {
        assert_eq!(
            filter_and_sort(&library(), &HashMap::new(), "  ", SortOrder::Title),
            vec![4, 2, 3, 1]
        );
    }

    #[test]
    fn terms_are_anded_and_alternatives_ored() {
        let lib = library();
        assert_eq!(
            filter_and_sort(&lib, &HashMap::new(), "PORTAL", SortOrder::Title),
            vec![3, 1]
        );
        assert_eq!(
            filter_and_sort(&lib, &HashMap::new(), "portal tag:coop", SortOrder::Title),
            vec![1]
        );
        assert_eq!(
            filter_and_sort(
                &lib,
                &HashMap::new(),
                "tag:rogue | celeste",
                SortOrder::Title
            ),
            vec![4, 2]
        );
        assert_eq!(
            filter_and_sort(&lib, &HashMap::new(), "tag:nothing", SortOrder::Title),
            Vec::<GameId>::new()
        );
    }

    #[test]
    fn platform_terms() {
        let mut lib = library();
        lib.get_mut(&1).unwrap().platforms = vec!["Steam".into()];
        lib.get_mut(&4).unwrap().platforms = vec!["Switch 2".into(), "Steam".into()];
        let search = |q: &str| filter_and_sort(&lib, &HashMap::new(), q, SortOrder::Title);
        assert_eq!(search("platform:steam"), vec![4, 1]);
        assert_eq!(
            search("platform:switch"),
            Vec::<GameId>::new(),
            "exact, not substring"
        );
        assert_eq!(search("platform:\"SWITCH 2\" | hades"), vec![4, 2]);
        assert_eq!(search(&platform_term("Switch 2")), vec![4]);
        assert_eq!(platform_term("Steam"), "platform:Steam");
        assert_eq!(
            search("\"portal 2\""),
            vec![1],
            "quotes work for titles too"
        );
    }

    #[test]
    fn tags_are_ranked_by_use() {
        let mut lib = library();
        lib.insert(
            5,
            game("Hollow Knight", &["Platformer", "metroidvania"], None, None),
        );
        // Celeste (4) has "platformer"; Hollow Knight's "Platformer" is the same tag.
        assert_eq!(
            tags_by_use(&lib),
            vec![
                "platformer",
                "puzzle",
                "action",
                "coop",
                "metroidvania",
                "roguelike"
            ]
        );
    }

    #[test]
    fn matches_rank_prefix_then_word_then_substring() {
        let names = [
            "co-op",
            "platformer",
            "puzzle platformer",
            "space",
            "Pixel art",
        ];
        assert_eq!(
            rank_matches(&names, "p"),
            vec![
                "platformer",
                "puzzle platformer",
                "Pixel art",
                "co-op",
                "space"
            ]
        );
        assert_eq!(
            rank_matches(&names, "PLAT"),
            vec!["platformer", "puzzle platformer"]
        );
        assert_eq!(rank_matches(&names, "art"), vec!["Pixel art"]);
        assert_eq!(rank_matches(&names, ""), names.to_vec());
        assert!(rank_matches(&names, "zzz").is_empty());
    }

    #[test]
    fn search_terms_can_be_completed() {
        let t = partial_term("portal tag:pl").unwrap();
        assert_eq!(
            (t.kind, t.start, t.typed.as_str()),
            (TermKind::Tag, 7, "pl")
        );
        assert_eq!(
            complete_term("portal tag:pl", &t, "platformer"),
            "portal tag:platformer "
        );

        let t = partial_term("hades|Platform:\"switch").unwrap();
        assert_eq!((t.kind, t.typed.as_str()), (TermKind::Platform, "switch"));
        assert_eq!(
            complete_term("hades|Platform:\"switch", &t, "Switch 2"),
            "hades|platform:\"Switch 2\" "
        );
        assert_eq!(partial_term("tag:").map(|t| t.typed), Some(String::new()));

        assert_eq!(partial_term("tag:rpg "), None, "finished");
        assert_eq!(partial_term("portal"), None);
        assert_eq!(partial_term(""), None);
    }

    #[test]
    fn a_game_matching_several_alternatives_appears_once() {
        let lib = library();
        assert_eq!(
            filter_and_sort(
                &lib,
                &HashMap::new(),
                "portal | tag:puzzle | 2",
                SortOrder::Title
            ),
            vec![3, 1]
        );
    }

    #[test]
    fn games_sharing_a_title_are_not_dropped() {
        let mut lib = library();
        lib.insert(5, game("Hades", &[], None, None));
        assert_eq!(
            filter_and_sort(
                &lib,
                &HashMap::new(),
                "hades | tag:action",
                SortOrder::Title
            ),
            vec![2, 5]
        );
    }

    #[test]
    fn sort_orders() {
        let lib = library();
        // Highest first, missing values last, ties broken by title.
        assert_eq!(
            filter_and_sort(&lib, &HashMap::new(), "", SortOrder::Rating),
            vec![2, 4, 1, 3]
        );
        assert_eq!(
            filter_and_sort(&lib, &HashMap::new(), "", SortOrder::Playtime),
            vec![4, 1, 3, 2]
        );
        assert_eq!(
            filter_and_sort(&lib, &HashMap::new(), "", SortOrder::RecentlyAdded),
            vec![4, 3, 2, 1]
        );
        assert_eq!(
            filter_and_sort(&lib, &HashMap::new(), "", SortOrder::RecentlyPlayed),
            vec![4, 2, 3, 1]
        );
    }

    #[test]
    fn suggestions_put_recently_played_then_recently_added_first() {
        use crate::sessions::SessionStats;
        use jiff::civil::date;
        let lib = library();
        let played = |d| SessionStats {
            count: 1,
            minutes: 10,
            last_played: Some(date(2026, 11, d)),
        };
        let stats = HashMap::from([(1, played(5)), (3, played(20))]);
        assert_eq!(recently_relevant_games(&lib, &stats, 10), vec![3, 1, 4, 2]);
        assert_eq!(recently_relevant_games(&lib, &stats, 2), vec![3, 1]);
        assert_eq!(
            recently_relevant_games(&lib, &HashMap::new(), 10),
            vec![4, 3, 2, 1]
        );
    }

    #[test]
    fn status_terms_match_set_and_guessed_statuses() {
        use crate::sessions::SessionStats;
        use jiff::civil::date;
        let mut lib = library();
        let today = date(2026, 12, 12);
        lib.get_mut(&1)
            .unwrap()
            .set_status(Some(PlayStatus::Paused), today); // Portal 2
        lib.get_mut(&4)
            .unwrap()
            .set_status(Some(PlayStatus::Playing), today); // Celeste
        // Hades: no status, but a logged session. portal: no status, 200 min earlier playtime.
        let stats = HashMap::from([(
            2,
            SessionStats {
                count: 1,
                minutes: 30,
                last_played: Some(today),
            },
        )]);
        let search = |q: &str| filter_and_sort(&lib, &stats, q, SortOrder::Title);
        assert_eq!(search("status:paused"), vec![1]);
        assert_eq!(search("STATUS:Playing | status:paused"), vec![4, 1]);
        assert_eq!(
            search("status:started"),
            vec![2, 3],
            "guessed from sessions or playtime"
        );
        assert_eq!(
            search("status:p"),
            Vec::<GameId>::new(),
            "exact, not prefix"
        );

        lib.insert(5, game("Outer Wilds", &[], None, None));
        let search = |q: &str| filter_and_sort(&lib, &stats, q, SortOrder::Title);
        assert_eq!(search("status:unplayed"), vec![5]);
        lib.get_mut(&5)
            .unwrap()
            .set_status(Some(PlayStatus::Unplayed), today);
        assert_eq!(
            filter_and_sort(&lib, &stats, "status:unplayed", SortOrder::Title),
            vec![5],
            "set or guessed"
        );

        let t = partial_term("status:pa").unwrap();
        assert_eq!((t.kind, t.typed.as_str()), (TermKind::Status, "pa"));
        assert_eq!(complete_term("status:pa", &t, "paused"), "status:paused ");
    }

    #[test]
    fn suggestions_put_playing_first_and_finished_games_last() {
        use crate::sessions::SessionStats;
        use jiff::civil::date;
        let mut lib = library();
        let today = date(2026, 12, 12);
        lib.get_mut(&2)
            .unwrap()
            .set_status(Some(PlayStatus::Playing), today);
        lib.get_mut(&3)
            .unwrap()
            .set_status(Some(PlayStatus::Completed), today);
        lib.get_mut(&1)
            .unwrap()
            .set_status(Some(PlayStatus::Paused), today);
        let played = |d| SessionStats {
            count: 1,
            minutes: 10,
            last_played: Some(date(2026, 11, d)),
        };
        let stats = HashMap::from([(1, played(5)), (3, played(20))]);
        // Hades (Playing), then Portal 2 (played) and Celeste (newest unplayed), then portal (Completed).
        assert_eq!(recently_relevant_games(&lib, &stats, 10), vec![2, 1, 4, 3]);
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
            (
                2,
                SessionStats {
                    count: 3,
                    minutes: 700,
                    last_played: Some(date(2026, 12, 1)),
                },
            ),
            // portal: 200 manual + 450 logged = 650.
            (
                3,
                SessionStats {
                    count: 1,
                    minutes: 450,
                    last_played: Some(date(2026, 11, 2)),
                },
            ),
        ]);
        assert_eq!(
            filter_and_sort(&lib, &stats, "", SortOrder::Playtime),
            vec![4, 2, 3, 1]
        );
        // Never-played games go last, by title.
        assert_eq!(
            filter_and_sort(&lib, &stats, "", SortOrder::RecentlyPlayed),
            vec![2, 3, 4, 1]
        );
    }

    #[test]
    fn bulk_titles_skip_blanks_and_duplicates() {
        let text = "  Hollow Knight \n\nhades\nOuter Wilds\r\nhollow knight\n   \n";
        let result = parse_bulk_titles(text, ["Hades", "Celeste"]);
        assert_eq!(result.new, vec!["Hollow Knight", "Outer Wilds"]);
        assert_eq!(result.duplicates, vec!["hades", "hollow knight"]);
    }
}
