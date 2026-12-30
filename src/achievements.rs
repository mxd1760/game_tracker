//! Achievements (#63-ish, see the PR): Steam achievements read from Steam's
//! local cache, and personal goals the user sets themselves ("under 1:50 on
//! Rainbow Road"). No egui here; the page is `achievements_view.rs`.
//!
//! ## Steam
//! Steam keeps, per game, two binary KeyValues files in `appcache/stats`:
//! * `UserGameStatsSchema_<appid>.bin`: the achievement list.
//!   `<appid> > stats > <stat id> > bits > <bit> > { name, display > { name > english, desc > english } }`
//! * `UserGameStats_<account>_<appid>.bin`: the player's progress.
//!   `cache > <stat id> > { data: i32 bitfield, AchievementTimes > { <bit>: unix time } }`
//!
//! An achievement is unlocked when its bit is set in its stat's `data`. These
//! files are only as fresh as Steam's last sync on this PC, so the page calls
//! this "check", not "sync". Reading is local and read-only: nothing is sent
//! anywhere and no API key is needed.
//!
//! ## Personal goals
//! Same table, `source = 'personal'`. The user ticks them off by hand. A
//! free-text `category` ("Time trial", "Collection", …) groups them; the radar
//! chart can compare categories or games.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use jiff::civil::Date;

use crate::game_listing::GameId;

pub type AchievementId = i64;

/// Where an achievement came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AchievementSource {
    /// Set and ticked off by the user.
    #[default]
    Personal,
    /// Read from Steam; not editable here (a re-check would undo edits).
    Steam,
}

impl AchievementSource {
    pub fn as_str(self) -> &'static str {
        match self {
            AchievementSource::Personal => "personal",
            AchievementSource::Steam => "steam",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "steam" => AchievementSource::Steam,
            _ => AchievementSource::Personal,
        }
    }
}

/// Category given to Steam achievements, so the radar chart can show them
/// next to personal categories.
pub const STEAM_CATEGORY: &str = "Steam";

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Achievement {
    pub id: Option<AchievementId>,
    pub game_id: GameId,
    pub source: AchievementSource,
    /// Steam's API name (e.g. `ACH_WIN_ONE_GAME`); `None` for personal goals.
    pub external_id: Option<String>,
    pub title: String,
    pub description: String,
    pub category: String,
    /// The local date it was unlocked; `None` while still open.
    pub unlocked_on: Option<Date>,
}

impl Achievement {
    pub fn personal(game_id: GameId, title: String) -> Self {
        Self {
            game_id,
            title,
            ..Default::default()
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.unlocked_on.is_some()
    }
}

/// Unlocked and total counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub unlocked: usize,
    pub total: usize,
}

impl Progress {
    pub fn of<'a>(list: impl IntoIterator<Item = &'a Achievement>) -> Self {
        list.into_iter().fold(Progress::default(), |mut p, a| {
            p.total += 1;
            p.unlocked += usize::from(a.is_unlocked());
            p
        })
    }

    pub fn fraction(self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.unlocked as f32 / self.total as f32
        }
    }
}

// --------------------------------------------------------------------------
// Stats for the page (in the spirit of Steam's yearly report)
// --------------------------------------------------------------------------

/// Unlocks per month (index 0 = January) in `year`.
pub fn unlocks_per_month<'a>(
    all: impl IntoIterator<Item = &'a Achievement>,
    year: i16,
) -> [usize; 12] {
    let mut months = [0; 12];
    for day in all
        .into_iter()
        .filter_map(|a| a.unlocked_on)
        .filter(|d| d.year() == year)
    {
        months[(day.month() - 1) as usize] += 1;
    }
    months
}

/// What the radar chart compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RadarAxis {
    #[default]
    Game,
    Category,
}

/// Unlocks per game or per category since `since` (all time with `None`),
/// largest first, at most `max` axes. Unlocks outside the top axes are left out
/// rather than lumped together, so each axis means one thing.
pub fn radar_values<'a>(
    all: impl IntoIterator<Item = &'a Achievement>,
    axis: RadarAxis,
    since: Option<Date>,
    title_of: impl Fn(GameId) -> Option<String>,
    max: usize,
) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for a in all {
        let Some(day) = a.unlocked_on else { continue };
        if since.is_some_and(|s| day < s) {
            continue;
        }
        let key = match axis {
            RadarAxis::Game => match title_of(a.game_id) {
                Some(t) => t,
                None => continue,
            },
            RadarAxis::Category if a.category.trim().is_empty() => "Uncategorized".to_owned(),
            RadarAxis::Category => a.category.trim().to_owned(),
        };
        *counts.entry(key).or_default() += 1;
    }
    let mut values: Vec<(String, usize)> = counts.into_iter().collect();
    values.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    values.truncate(max);
    values
}

/// The longest run of consecutive weeks (Sunday start, like the heatmap) with
/// at least one unlock, and whether it includes the current week.
pub fn weekly_unlock_streak<'a>(
    all: impl IntoIterator<Item = &'a Achievement>,
    today: Date,
) -> (usize, bool) {
    let week_start = |d: Date| {
        d.checked_sub(jiff::Span::new().days(i64::from(d.weekday().to_sunday_zero_offset())))
            .unwrap_or(d)
    };
    let mut weeks: Vec<Date> = all
        .into_iter()
        .filter_map(|a| a.unlocked_on)
        .map(week_start)
        .collect();
    weeks.sort();
    weeks.dedup();
    let (mut best, mut run) = (0usize, 0usize);
    let mut prev: Option<Date> = None;
    for w in &weeks {
        run = match prev {
            Some(p) if p.checked_add(jiff::Span::new().days(7)).ok() == Some(*w) => run + 1,
            _ => 1,
        };
        best = best.max(run);
        prev = Some(*w);
    }
    let this_week = week_start(today);
    let last_week = this_week.checked_sub(jiff::Span::new().days(7)).ok();
    let current = weeks
        .last()
        .is_some_and(|w| *w == this_week || Some(*w) == last_week);
    (best, current && run > 0)
}

// --------------------------------------------------------------------------
// Steam local cache
// --------------------------------------------------------------------------

/// One achievement as Steam's cache describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamAchievement {
    pub api_name: String,
    pub title: String,
    pub description: String,
    /// Unix seconds; `Some(0)` if unlocked but no time was recorded.
    pub unlocked_at: Option<i64>,
}

/// Reads one game's achievements from Steam's cache. `Ok(None)` if Steam has no
/// achievement list for the game on this PC (no achievements, or never synced).
/// With several Steam accounts, the most recently updated progress file wins.
pub fn read_steam_achievements(
    steam_root: &Path,
    app_id: u32,
) -> Result<Option<Vec<SteamAchievement>>, String> {
    let dir = steam_root.join("appcache").join("stats");
    let schema_path = dir.join(format!("UserGameStatsSchema_{app_id}.bin"));
    let Ok(schema) = fs::read(&schema_path) else {
        return Ok(None);
    };
    let schema = parse_binary_kv(&schema)
        .ok_or_else(|| format!("Could not read {}", schema_path.display()))?;

    let suffix = format!("_{app_id}.bin");
    let progress = fs::read_dir(&dir)
        .map_err(|e| format!("Could not open {}: {e}", dir.display()))?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("UserGameStats_")
                && !n.starts_with("UserGameStatsSchema_")
                && n.ends_with(&suffix)
        })
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .and_then(|e| fs::read(e.path()).ok())
        .and_then(|bytes| parse_binary_kv(&bytes));
    Ok(Some(achievements_from(&schema, progress.as_ref())))
}

/// Joins the schema and the (optional) progress file.
fn achievements_from(schema: &Kv, progress: Option<&Kv>) -> Vec<SteamAchievement> {
    let mut out = Vec::new();
    // The schema's root holds one block named after the app id.
    let Some(Kv::Map(root)) = schema.first_child() else {
        return out;
    };
    let Some(Kv::Map(stats)) = root
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("stats"))
        .map(|(_, v)| v)
    else {
        return out;
    };
    let cache = progress.and_then(|p| p.get("cache"));
    for (stat_id, stat) in stats {
        let Some(Kv::Map(bits)) = stat.get("bits") else {
            continue;
        };
        let stat_progress = cache.and_then(|c| c.get(stat_id));
        let data = stat_progress
            .and_then(|s| s.get("data"))
            .and_then(Kv::as_int)
            .unwrap_or(0) as u32;
        let times = stat_progress.and_then(|s| s.get("AchievementTimes"));
        for (bit, ach) in bits {
            let Ok(bit_index) = bit.parse::<u32>() else {
                continue;
            };
            let Some(api_name) = ach.get("name").and_then(Kv::as_str) else {
                continue;
            };
            let display = ach.get("display");
            let text = |key: &str| {
                display
                    .and_then(|d| d.get(key))
                    .and_then(|n| n.get("english").and_then(Kv::as_str).or_else(|| n.as_str()))
                    .unwrap_or_default()
                    .to_owned()
            };
            let unlocked = bit_index < 32 && data & (1 << bit_index) != 0;
            let time = times.and_then(|t| t.get(bit)).and_then(Kv::as_int);
            let title = text("name");
            out.push(SteamAchievement {
                title: if title.is_empty() {
                    api_name.to_owned()
                } else {
                    title
                },
                description: text("desc"),
                api_name: api_name.to_owned(),
                unlocked_at: unlocked.then(|| time.unwrap_or(0)),
            });
        }
    }
    out
}

/// A binary KeyValues node (Valve's `.bin` format).
#[derive(Debug, PartialEq)]
pub enum Kv {
    Map(Vec<(String, Kv)>),
    Str(String),
    Int(i64),
    Float(f32),
}

impl Kv {
    pub fn get(&self, key: &str) -> Option<&Kv> {
        match self {
            Kv::Map(items) => items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    fn first_child(&self) -> Option<&Kv> {
        match self {
            Kv::Map(items) => items.first().map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Kv::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Kv::Int(i) => Some(*i),
            _ => None,
        }
    }
}

/// Parses binary KeyValues. Returns `None` on malformed input (never panics).
pub fn parse_binary_kv(bytes: &[u8]) -> Option<Kv> {
    let mut pos = 0;
    let items = parse_kv_block(bytes, &mut pos, 0)?;
    Some(Kv::Map(items))
}

fn parse_kv_block(bytes: &[u8], pos: &mut usize, depth: usize) -> Option<Vec<(String, Kv)>> {
    if depth > 64 {
        return None;
    }
    let mut items = Vec::new();
    while *pos < bytes.len() {
        let kind = bytes[*pos];
        *pos += 1;
        if kind == 0x08 || kind == 0x0B {
            return Some(items);
        }
        let key = read_cstr(bytes, pos)?;
        let value = match kind {
            0x00 => Kv::Map(parse_kv_block(bytes, pos, depth + 1)?),
            0x01 => Kv::Str(read_cstr(bytes, pos)?),
            0x02 | 0x04 | 0x06 => Kv::Int(i64::from(i32::from_le_bytes(take::<4>(bytes, pos)?))),
            0x03 => Kv::Float(f32::from_le_bytes(take::<4>(bytes, pos)?)),
            0x07 => Kv::Int(u64::from_le_bytes(take::<8>(bytes, pos)?) as i64),
            0x0A => Kv::Int(i64::from_le_bytes(take::<8>(bytes, pos)?)),
            _ => return None,
        };
        items.push((key, value));
    }
    // End of input without a closing marker: accept what was read.
    Some(items)
}

fn read_cstr(bytes: &[u8], pos: &mut usize) -> Option<String> {
    let end = bytes[*pos..].iter().position(|b| *b == 0)? + *pos;
    let s = String::from_utf8_lossy(&bytes[*pos..end]).into_owned();
    *pos = end + 1;
    Some(s)
}

fn take<const N: usize>(bytes: &[u8], pos: &mut usize) -> Option<[u8; N]> {
    let slice = bytes.get(*pos..*pos + N)?;
    *pos += N;
    slice.try_into().ok()
}

/// Turns Steam's achievements into rows for one game, keyed by API name, so the
/// repository can add new ones and update existing ones.
pub fn steam_rows(game_id: GameId, found: &[SteamAchievement]) -> BTreeMap<String, Achievement> {
    let tz = jiff::tz::TimeZone::system();
    found
        .iter()
        .map(|s| {
            let unlocked_on = s.unlocked_at.map(|t| {
                jiff::Timestamp::from_second(t)
                    .ok()
                    .filter(|_| t > 0)
                    .map(|ts| ts.to_zoned(tz.clone()).date())
                    // Unlocked without a time: count it as unlocked today.
                    .unwrap_or_else(|| jiff::Zoned::now().date())
            });
            let row = Achievement {
                id: None,
                game_id,
                source: AchievementSource::Steam,
                external_id: Some(s.api_name.clone()),
                title: s.title.clone(),
                description: s.description.clone(),
                category: STEAM_CATEGORY.to_owned(),
                unlocked_on,
            };
            (s.api_name.clone(), row)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    /// Builds binary KV bytes: a tiny writer so tests read like the format.
    struct W(Vec<u8>);
    impl W {
        fn map(&mut self, k: &str) -> &mut Self {
            self.0.push(0);
            self.cstr(k)
        }
        fn str(&mut self, k: &str, v: &str) -> &mut Self {
            self.0.push(1);
            self.cstr(k).cstr(v)
        }
        fn int(&mut self, k: &str, v: i32) -> &mut Self {
            self.0.push(2);
            self.cstr(k);
            self.0.extend(v.to_le_bytes());
            self
        }
        fn end(&mut self) -> &mut Self {
            self.0.push(8);
            self
        }
        fn cstr(&mut self, s: &str) -> &mut Self {
            self.0.extend(s.as_bytes());
            self.0.push(0);
            self
        }
    }

    fn schema() -> Vec<u8> {
        let mut w = W(Vec::new());
        w.map("550")
            .int("version", 1)
            .map("stats")
            .map("0")
            .map("bits");
        for (bit, name, title) in [
            ("0", "ACH_A", "First"),
            ("1", "ACH_B", "Second"),
            ("2", "ACH_C", ""),
        ] {
            w.map(bit)
                .str("name", name)
                .map("display")
                .map("name")
                .str("english", title)
                .end();
            w.map("desc").str("english", "Do it").end().end().end();
        }
        w.end().end().end().end().end();
        w.0
    }

    #[test]
    fn reads_steam_achievements() {
        let mut p = W(Vec::new());
        p.map("cache").int("crc", 5).int("PendingChanges", 0);
        p.map("0")
            .int("data", 0b101)
            .map("AchievementTimes")
            .int("0", 1_700_000_000)
            .end()
            .end();
        p.end().end();

        let schema = parse_binary_kv(&schema()).unwrap();
        let progress = parse_binary_kv(&p.0).unwrap();
        let list = achievements_from(&schema, Some(&progress));
        assert_eq!(list.len(), 3);
        assert_eq!(
            list[0],
            SteamAchievement {
                api_name: "ACH_A".into(),
                title: "First".into(),
                description: "Do it".into(),
                unlocked_at: Some(1_700_000_000),
            }
        );
        assert_eq!(list[1].unlocked_at, None);
        assert_eq!(list[2].unlocked_at, Some(0), "unlocked, no time recorded");
        assert_eq!(list[2].title, "ACH_C", "falls back to the API name");

        let none = achievements_from(&schema, None);
        assert!(
            none.iter().all(|a| a.unlocked_at.is_none()),
            "no progress file: all locked"
        );
    }

    #[test]
    fn malformed_binary_kv_is_rejected() {
        assert_eq!(parse_binary_kv(&[0x01, b'a']), None);
        assert_eq!(parse_binary_kv(&[0x02, b'a', 0, 1]), None);
        assert_eq!(parse_binary_kv(&[0x55, b'a', 0]), None);
        assert!(parse_binary_kv(&[]).is_some());
    }

    fn unlocked(game_id: GameId, category: &str, day: Option<Date>) -> Achievement {
        Achievement {
            game_id,
            category: category.into(),
            unlocked_on: day,
            ..Default::default()
        }
    }

    #[test]
    fn stats() {
        let all = vec![
            unlocked(1, "Time trial", Some(date(2026, 1, 5))),
            unlocked(1, "Time trial", Some(date(2026, 3, 1))),
            unlocked(2, "", Some(date(2026, 3, 2))),
            unlocked(2, "Steam", Some(date(2025, 12, 31))),
            unlocked(3, "Steam", None),
        ];
        let months = unlocks_per_month(&all, 2026);
        assert_eq!((months[0], months[2], months[11]), (1, 2, 0));

        let titles = |id: GameId| Some(format!("G{id}"));
        assert_eq!(
            radar_values(&all, RadarAxis::Game, None, titles, 8),
            vec![("G1".into(), 2), ("G2".into(), 2)]
        );
        assert_eq!(
            radar_values(&all, RadarAxis::Category, Some(date(2026, 1, 1)), titles, 8),
            vec![("Time trial".into(), 2), ("Uncategorized".into(), 1)]
        );
        assert_eq!(
            Progress::of(&all),
            Progress {
                unlocked: 4,
                total: 5
            }
        );
    }

    #[test]
    fn weekly_streak() {
        // 2026-12-13 is a Sunday.
        let all = vec![
            unlocked(1, "", Some(date(2026, 11, 30))),
            unlocked(1, "", Some(date(2026, 12, 7))),
            unlocked(1, "", Some(date(2026, 12, 14))),
            unlocked(1, "", Some(date(2026, 10, 1))),
        ];
        assert_eq!(weekly_unlock_streak(&all, date(2026, 12, 16)), (3, true));
        assert_eq!(weekly_unlock_streak(&all, date(2027, 1, 20)), (3, false));
    }

    /// Reads this PC's Steam cache for one app (read-only). Run by hand:
    /// `cargo test reads_this_pcs_steam_cache -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn reads_this_pcs_steam_cache() {
        let root = crate::import::find_steam().expect("no Steam install");
        let list = read_steam_achievements(&root, 550)
            .unwrap()
            .expect("no schema for app 550");
        let done = list.iter().filter(|a| a.unlocked_at.is_some()).count();
        println!("{done} / {} unlocked", list.len());
        for a in list.iter().take(5) {
            println!("{a:?}");
        }
    }
}
