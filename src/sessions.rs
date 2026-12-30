//! Play sessions (issue #43): the model, per-game summaries, and the optional
//! "fill a gap" question asked while logging. No UI or database code.
//!
//! Logging is meant to be manual and quick. A session timer exists only as an
//! opt-in helper that pre-fills the duration; it never runs unless the user
//! starts it.

use jiff::{
    Timestamp, ToSpan,
    civil::{Date, DateTime, Time},
};

use crate::game_listing::{GameId, GameListing, GameMetadata, MAX_RATING};

pub type SessionId = i64;

/// Highest value for [`Session::enjoyment`].
pub const MAX_ENJOYMENT: u8 = 5;

/// How a session's duration was obtained. Stored so the data can be judged
/// later (typed-in durations are estimates, timed ones are measured).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SessionSource {
    #[default]
    Manual,
    Timer,
}

impl SessionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionSource::Manual => "manual",
            SessionSource::Timer => "timer",
        }
    }

    /// Unrecognised values read as `Manual` rather than failing.
    pub fn parse(s: &str) -> Self {
        match s {
            "timer" => SessionSource::Timer,
            _ => SessionSource::Manual,
        }
    }
}

/// One logged stretch of play.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Session {
    /// `None` until saved.
    pub id: Option<SessionId>,
    pub game_id: GameId,
    /// The (local) day the session was played.
    pub played_on: Date,
    /// The (local) time of day it started, to the minute (#50). `None` for
    /// sessions logged before times were recorded, or when the user cleared it.
    pub start_time: Option<Time>,
    /// Whole minutes. Always at least 1 once saved.
    pub minutes: u32,
    /// 1..=[`MAX_ENJOYMENT`]: how this session felt, if the user said.
    pub enjoyment: Option<u8>,
    pub note: String,
    pub source: SessionSource,
}

impl Session {
    pub fn new(game_id: GameId, played_on: Date) -> Self {
        Self {
            id: None,
            game_id,
            played_on,
            start_time: None,
            minutes: 0,
            enjoyment: None,
            note: String::new(),
            source: SessionSource::Manual,
        }
    }

    /// Trims the note and clamps enjoyment (0 counts as "not given").
    pub fn tidy(&mut self) {
        self.note = self.note.trim().to_owned();
        self.enjoyment = self
            .enjoyment
            .filter(|e| *e > 0)
            .map(|e| e.min(MAX_ENJOYMENT));
    }

    /// Why this session can't be saved, if anything. `now` is the local time.
    pub fn problem(&self, now: DateTime) -> Option<&'static str> {
        if self.minutes == 0 {
            Some("Enter how long you played.")
        } else if self.played_on > now.date() {
            Some("The date can't be in the future.")
        } else if self.started().is_some_and(|start| start > now) {
            Some("The start time can't be in the future.")
        } else {
            None
        }
    }

    /// When the session started, if its time of day is known.
    pub fn started(&self) -> Option<DateTime> {
        self.start_time.map(|t| self.played_on.to_datetime(t))
    }

    /// Sets the day and time the session started. Seconds are dropped.
    pub fn set_start(&mut self, start: DateTime) {
        self.played_on = start.date();
        self.start_time = Some(to_minute(start.time()));
    }

    /// Sets the start so that the session ends at `end`: `end` minus its duration.
    pub fn set_start_from_end(&mut self, end: DateTime) {
        let start = end
            .checked_sub(i64::from(self.minutes).minutes())
            .unwrap_or(end);
        self.set_start(start);
    }

    /// Sets the start from the current time, as `timing` says the session
    /// relates to it.
    pub fn set_start_relative_to(&mut self, now: DateTime, timing: LogTiming) {
        match timing {
            LogTiming::JustFinished => self.set_start_from_end(now),
            LogTiming::StartingNow => self.set_start(now),
        }
    }
}

/// When a new (untimed) session is logged relative to playing it. Some people
/// log right after playing, others when they sit down to play; the start time
/// is worked out differently for each. Remembered between sessions.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LogTiming {
    /// The session just ended: it started "time played" ago.
    JustFinished,
    /// The session starts now and the duration is the plan.
    #[default]
    StartingNow,
}

impl LogTiming {
    pub fn as_str(self) -> &'static str {
        match self {
            LogTiming::JustFinished => "just_finished",
            LogTiming::StartingNow => "starting_now",
        }
    }

    /// Unrecognised values read as the default.
    pub fn parse(s: &str) -> Self {
        match s {
            "just_finished" => LogTiming::JustFinished,
            _ => LogTiming::StartingNow,
        }
    }
}

/// A running session timer (opt-in), started by the user.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Timer {
    pub started: Timestamp,
    /// Remind the user this many minutes after `started`, if set.
    pub alarm_minutes: Option<u32>,
}

impl Timer {
    pub fn new(started: Timestamp, alarm_minutes: Option<u32>) -> Self {
        Self {
            started,
            alarm_minutes: alarm_minutes.filter(|m| *m > 0),
        }
    }

    /// When the alarm goes off, if one is set.
    pub fn alarm_at(&self) -> Option<Timestamp> {
        let minutes = i64::from(self.alarm_minutes?);
        self.started
            .checked_add(jiff::SignedDuration::from_mins(minutes))
            .ok()
    }

    pub fn alarm_due(&self, now: Timestamp) -> bool {
        self.alarm_at().is_some_and(|at| now >= at)
    }

    /// Moves the alarm to `extra` minutes from `now` (a snooze).
    pub fn snooze(&mut self, now: Timestamp, extra: u32) {
        let elapsed =
            u32::try_from(now.duration_since(self.started).as_mins().max(0)).unwrap_or(u32::MAX);
        self.alarm_minutes = Some(elapsed.saturating_add(extra).max(1));
    }
}

/// `time` without its seconds (and smaller units).
pub fn to_minute(time: Time) -> Time {
    Time::constant(time.hour(), time.minute(), 0, 0)
}

/// What a game's logged sessions add up to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SessionStats {
    pub count: usize,
    pub minutes: u64,
    pub last_played: Option<Date>,
}

pub fn summarize(sessions: &[Session]) -> SessionStats {
    SessionStats {
        count: sessions.len(),
        minutes: sessions.iter().map(|s| u64::from(s.minutes)).sum(),
        last_played: sessions.iter().map(|s| s.played_on).max(),
    }
}

/// Total playtime: the manually entered playtime (time played before logging
/// began) plus all logged sessions. `None` if there's neither.
pub fn total_playtime(game: &GameListing, stats: &SessionStats) -> Option<u64> {
    match (game.playtime_minutes(), stats.count) {
        (None, 0) => None,
        (baseline, _) => Some(baseline.unwrap_or(0) + stats.minutes),
    }
}

/// Puts sessions in display order: most recent day first; within a day, the
/// latest start first, then sessions without a start time, most recently
/// logged first.
pub fn sort_newest_first(sessions: &mut [Session]) {
    sessions.sort_by(newest_first);
}

/// The ordering used by [`sort_newest_first`].
pub fn newest_first(a: &Session, b: &Session) -> std::cmp::Ordering {
    b.played_on
        .cmp(&a.played_on)
        .then(b.start_time.cmp(&a.start_time))
        .then(b.id.cmp(&a.id))
}

/// e.g. "14:05" (24-hour clock).
pub fn format_time(time: Time) -> String {
    time.strftime("%H:%M").to_string()
}

/// e.g. "Wed, Dec 2, 2026".
pub fn format_date(date: Date) -> String {
    date.strftime("%a, %b %-d, %Y").to_string()
}

/// "today", "yesterday", "3 days ago", "in 2 days".
pub fn relative_day(date: Date, today: Date) -> String {
    let days = (today - date).get_days();
    match days {
        0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        -1 => "tomorrow".to_owned(),
        d if d < 0 => format!("in {} days", -d),
        d => format!("{d} days ago"),
    }
}

/// Whole minutes from a timer's start until `now`, rounded to nearest and at
/// least 1 (stopping a timer always proposes a loggable duration).
pub fn timer_minutes(started: Timestamp, now: Timestamp) -> u32 {
    let seconds = now.duration_since(started).as_secs().max(0);
    u32::try_from((seconds + 30) / 60)
        .unwrap_or(u32::MAX)
        .max(1)
}

/// Elapsed time as "1:05:09" (or "5:09" under an hour).
pub fn format_elapsed(started: Timestamp, now: Timestamp) -> String {
    let s = now.duration_since(started).as_secs().max(0);
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A detail the game is missing that the log form can offer to fill in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gap {
    Platform,
    Rating,
    Tags,
    LaunchCommand,
}

/// Every gap the game has, in a fixed order. A missing launch command only
/// counts for games that can be launched from this PC (see
/// `Platforms::is_launchable`).
pub fn gaps(game: &GameListing, launchable: bool) -> Vec<Gap> {
    let mut gaps = Vec::new();
    if game.platforms.is_empty() {
        gaps.push(Gap::Platform);
    }
    if game.rating().is_none() {
        gaps.push(Gap::Rating);
    }
    if game.tags().next().is_none() {
        gaps.push(Gap::Tags);
    }
    if launchable && game.launch_command().is_none() {
        gaps.push(Gap::LaunchCommand);
    }
    gaps
}

/// The one gap to ask about this time. It rotates with the number of sessions
/// already logged, so skipping a question doesn't mean seeing it every time.
pub fn pick_gap(game: &GameListing, launchable: bool, sessions_logged: usize) -> Option<Gap> {
    let gaps = gaps(game, launchable);
    (!gaps.is_empty()).then(|| gaps[sessions_logged % gaps.len()])
}

/// The user's answer to a [`Gap`]. Empty answers mean "skip".
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GapAnswer {
    /// Comma-separated platform names.
    Platform(String),
    Rating(Option<u8>),
    /// Comma-separated.
    Tags(String),
    LaunchCommand(String),
}

impl GapAnswer {
    pub fn blank(gap: Gap) -> Self {
        match gap {
            Gap::Platform => GapAnswer::Platform(String::new()),
            Gap::Rating => GapAnswer::Rating(None),
            Gap::Tags => GapAnswer::Tags(String::new()),
            Gap::LaunchCommand => GapAnswer::LaunchCommand(String::new()),
        }
    }

    pub fn gap(&self) -> Gap {
        match self {
            GapAnswer::Platform(_) => Gap::Platform,
            GapAnswer::Rating(_) => Gap::Rating,
            GapAnswer::Tags(_) => Gap::Tags,
            GapAnswer::LaunchCommand(_) => Gap::LaunchCommand,
        }
    }

    /// Adds the answer to `game`. Returns false if there was nothing to add.
    pub fn apply(&self, game: &mut GameListing) -> bool {
        let before = (game.metadata.len(), game.platforms.len());
        match self {
            GapAnswer::Platform(text) => {
                game.platforms.extend(text.split(',').map(str::to_owned));
            }
            GapAnswer::Rating(Some(r)) => game
                .metadata
                .push(GameMetadata::PersonalRating(None, (*r).min(MAX_RATING))),
            GapAnswer::Rating(None) => {}
            GapAnswer::Tags(text) => {
                for tag in text.split(',') {
                    game.metadata.push(GameMetadata::Tag(None, tag.to_owned()));
                }
            }
            GapAnswer::LaunchCommand(cmd) => game
                .metadata
                .push(GameMetadata::LaunchCommand(None, cmd.clone())),
        }
        game.tidy();
        (game.metadata.len(), game.platforms.len()) != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    fn session(day: i8, minutes: u32) -> Session {
        Session {
            minutes,
            ..Session::new(1, date(2026, 12, day))
        }
    }

    #[test]
    fn summary_adds_up_sessions() {
        assert_eq!(summarize(&[]), SessionStats::default());
        let stats = summarize(&[session(3, 30), session(1, 45), session(2, 5)]);
        assert_eq!(
            stats,
            SessionStats {
                count: 3,
                minutes: 80,
                last_played: Some(date(2026, 12, 3))
            }
        );
    }

    #[test]
    fn total_playtime_is_baseline_plus_sessions() {
        let mut game = GameListing::from_title("G".into());
        assert_eq!(total_playtime(&game, &SessionStats::default()), None);
        let stats = summarize(&[session(1, 30)]);
        assert_eq!(total_playtime(&game, &stats), Some(30));
        game.metadata.push(GameMetadata::TimePlayed(None, 100));
        assert_eq!(total_playtime(&game, &SessionStats::default()), Some(100));
        assert_eq!(total_playtime(&game, &stats), Some(130));
    }

    #[test]
    fn sessions_sort_newest_first() {
        let mut a = session(1, 1);
        a.id = Some(1);
        let mut b = session(2, 1);
        b.id = Some(2);
        let mut c = session(2, 1);
        c.id = Some(3);
        let mut list = vec![a.clone(), b.clone(), c.clone()];
        sort_newest_first(&mut list);
        assert_eq!(list, vec![c.clone(), b.clone(), a.clone()]);

        // Within a day, start times beat logging order; untimed sessions go last.
        let mut morning = session(2, 1);
        morning.id = Some(4);
        morning.start_time = Some(time(9, 0, 0, 0));
        let mut evening = session(2, 1);
        evening.id = Some(5);
        evening.start_time = Some(time(20, 15, 0, 0));
        let mut list = vec![
            a.clone(),
            morning.clone(),
            c.clone(),
            evening.clone(),
            b.clone(),
        ];
        sort_newest_first(&mut list);
        assert_eq!(list, vec![evening, morning, c, b, a]);
    }

    #[test]
    fn start_from_end_drops_seconds_and_crosses_midnight() {
        let mut s = session(3, 90);
        s.set_start_from_end(date(2026, 12, 3).at(0, 30, 45, 0));
        assert_eq!(
            (s.played_on, s.start_time),
            (date(2026, 12, 2), Some(time(23, 0, 0, 0)))
        );
        assert_eq!(s.started(), Some(date(2026, 12, 2).at(23, 0, 0, 0)));
        assert_eq!(format_time(time(9, 5, 0, 0)), "09:05");
    }

    #[test]
    fn start_depends_on_log_timing() {
        let now = date(2026, 12, 5).at(15, 21, 40, 0);
        let mut s = session(5, 60);
        s.set_start_relative_to(now, LogTiming::StartingNow);
        assert_eq!(
            s.start_time,
            Some(time(15, 21, 0, 0)),
            "starts now, not an hour ago"
        );
        s.set_start_relative_to(now, LogTiming::JustFinished);
        assert_eq!(s.start_time, Some(time(14, 21, 0, 0)));

        assert_eq!(
            LogTiming::parse(LogTiming::JustFinished.as_str()),
            LogTiming::JustFinished
        );
        assert_eq!(LogTiming::parse("junk"), LogTiming::StartingNow);
    }

    #[test]
    fn timer_alarms() {
        let at = |s: i64| Timestamp::from_second(1_000_000 + s).unwrap();
        let plain = Timer::new(at(0), None);
        assert_eq!(
            (plain.alarm_at(), plain.alarm_due(at(99_999))),
            (None, false)
        );
        assert_eq!(
            Timer::new(at(0), Some(0)).alarm_minutes,
            None,
            "zero means no alarm"
        );

        let mut t = Timer::new(at(0), Some(60));
        assert!(!t.alarm_due(at(3599)));
        assert!(t.alarm_due(at(3600)));
        // Snoozing at 61 minutes for 15 more: the alarm moves to 76 minutes.
        t.snooze(at(61 * 60 + 30), 15);
        assert_eq!(t.alarm_minutes, Some(76));
        assert!(!t.alarm_due(at(75 * 60)));
    }

    #[test]
    fn problems_and_tidying() {
        let now = date(2026, 12, 2).at(15, 30, 20, 0);
        assert!(session(2, 0).problem(now).is_some());
        assert!(session(3, 10).problem(now).is_some());
        assert_eq!(session(2, 10).problem(now), None);
        let mut later_today = session(2, 10);
        later_today.start_time = Some(time(15, 31, 0, 0));
        assert!(
            later_today.problem(now).is_some(),
            "start time in the future"
        );
        later_today.start_time = Some(time(15, 30, 0, 0));
        assert_eq!(later_today.problem(now), None);

        let mut s = session(1, 10);
        s.note = "  boss fight \n".into();
        s.enjoyment = Some(9);
        s.tidy();
        assert_eq!(
            (s.note.as_str(), s.enjoyment),
            ("boss fight", Some(MAX_ENJOYMENT))
        );
        s.enjoyment = Some(0);
        s.tidy();
        assert_eq!(s.enjoyment, None);
    }

    #[test]
    fn gaps_rotate_and_disappear_when_filled() {
        let mut game = GameListing::from_title("G".into());
        assert_eq!(
            gaps(&game, true),
            vec![Gap::Platform, Gap::Rating, Gap::Tags, Gap::LaunchCommand]
        );
        assert_eq!(pick_gap(&game, true, 0), Some(Gap::Platform));
        assert_eq!(pick_gap(&game, true, 2), Some(Gap::Tags));
        assert_eq!(pick_gap(&game, true, 7), Some(Gap::LaunchCommand));
        // A console game is never asked for a launch command.
        assert_eq!(
            gaps(&game, false),
            vec![Gap::Platform, Gap::Rating, Gap::Tags]
        );

        game.platforms.push("Steam".into());
        game.metadata.push(GameMetadata::PersonalRating(None, 7));
        game.metadata.push(GameMetadata::Tag(None, "rpg".into()));
        game.metadata
            .push(GameMetadata::LaunchCommand(None, "x".into()));
        assert_eq!(pick_gap(&game, true, 0), None);
    }

    #[test]
    fn gap_answers_apply_tidily() {
        let mut game = GameListing::from_title("G".into());
        assert!(!GapAnswer::Rating(None).apply(&mut game));
        assert!(!GapAnswer::Tags(" , ".into()).apply(&mut game));
        assert!(!GapAnswer::LaunchCommand("  ".into()).apply(&mut game));
        assert!(game.metadata.is_empty());

        assert!(GapAnswer::Tags("RPG, rpg , co-op".into()).apply(&mut game));
        assert_eq!(game.tags().collect::<Vec<_>>(), vec!["RPG", "co-op"]);
        assert!(GapAnswer::Rating(Some(42)).apply(&mut game));
        assert_eq!(game.rating(), Some(MAX_RATING));

        assert!(!GapAnswer::Platform(" ,".into()).apply(&mut game));
        assert!(GapAnswer::Platform("Switch, switch, Steam".into()).apply(&mut game));
        assert_eq!(game.platforms, vec!["Switch", "Steam"]);
    }

    #[test]
    fn date_and_timer_formatting() {
        let today = date(2026, 12, 2);
        assert_eq!(format_date(today), "Wed, Dec 2, 2026");
        assert_eq!(relative_day(today, today), "today");
        assert_eq!(relative_day(date(2026, 12, 1), today), "yesterday");
        assert_eq!(relative_day(date(2026, 11, 2), today), "30 days ago");
        assert_eq!(relative_day(date(2026, 12, 4), today), "in 2 days");

        let start = Timestamp::from_second(1_000_000).unwrap();
        let at = |s: i64| Timestamp::from_second(1_000_000 + s).unwrap();
        assert_eq!(timer_minutes(start, at(5)), 1, "never zero");
        assert_eq!(timer_minutes(start, at(89)), 1);
        assert_eq!(timer_minutes(start, at(90)), 2);
        assert_eq!(timer_minutes(start, at(-50)), 1, "clock moved backwards");
        assert_eq!(format_elapsed(start, at(309)), "5:09");
        assert_eq!(format_elapsed(start, at(3909)), "1:05:09");
    }

    #[test]
    fn unknown_source_reads_as_manual() {
        assert_eq!(SessionSource::parse("timer"), SessionSource::Timer);
        assert_eq!(SessionSource::parse("whatever"), SessionSource::Manual);
    }
}
