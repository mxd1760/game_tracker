use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use jiff::{
    Timestamp,
    civil::{Date, Time},
};

use crate::achievements::{Achievement, AchievementId, AchievementSource};
use crate::game_listing::{GameId, GameListing, GameMetadata, MetaId, TAG};
use crate::platforms::{Platform, PlatformId, Platforms};
use crate::sessions::{Session, SessionId, SessionSource, Timer, sort_newest_first};

/// Schema version this build writes. Stored in SQLite's `PRAGMA user_version`.
pub const SCHEMA_VERSION: i64 = 6;

/// `MIGRATIONS[i]` upgrades the schema from version `i` to `i + 1`.
///
/// Version 1 is the original schema. Databases created before versioning existed
/// report version 0 but already have these tables, hence `IF NOT EXISTS`.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE IF NOT EXISTS games (
        id INTEGER PRIMARY KEY,
        title TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS metadata (
        id INTEGER PRIMARY KEY,
        game_id INTEGER NOT NULL,
        type TEXT NOT NULL,
        value TEXT NOT NULL,

        FOREIGN KEY (game_id)
            REFERENCES games(id)
            ON DELETE CASCADE
    );
    CREATE INDEX IF NOT EXISTS metadata_game_id ON metadata(game_id);
",
    "
    -- Version 2: play session logging (#43) and app settings.
    CREATE TABLE sessions (
        id INTEGER PRIMARY KEY,
        game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        played_on TEXT NOT NULL,                -- local date, YYYY-MM-DD
        minutes INTEGER NOT NULL CHECK (minutes > 0),
        enjoyment INTEGER CHECK (enjoyment BETWEEN 1 AND 5),
        note TEXT NOT NULL DEFAULT '',
        source TEXT NOT NULL DEFAULT 'manual',  -- 'manual' or 'timer'
        logged_at INTEGER NOT NULL              -- unix seconds when first saved
    );
    CREATE INDEX sessions_game_id ON sessions(game_id);

    -- Running session timers (opt-in). At most one per game.
    CREATE TABLE timers (
        game_id INTEGER PRIMARY KEY REFERENCES games(id) ON DELETE CASCADE,
        started_at INTEGER NOT NULL             -- unix seconds
    );

    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
",
    "
    -- Version 3: user-defined platforms (#47). Names are unique ignoring case.
    CREATE TABLE platforms (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK (trim(name) <> ''),
        launchable INTEGER NOT NULL DEFAULT 1   -- can be started from this PC
    );
    CREATE TABLE game_platforms (
        game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        platform_id INTEGER NOT NULL REFERENCES platforms(id) ON DELETE CASCADE,
        PRIMARY KEY (game_id, platform_id)
    );
    CREATE INDEX game_platforms_platform_id ON game_platforms(platform_id);
",
    "
    -- Version 4: the time of day a session started (#50): local HH:MM.
    -- NULL for sessions logged before this, or when the user cleared it.
    ALTER TABLE sessions ADD COLUMN start_time TEXT;
",
    "
    -- Version 5: an optional alarm on a running timer, in minutes after it started.
    ALTER TABLE timers ADD COLUMN alarm_minutes INTEGER CHECK (alarm_minutes > 0);
",
    "
    -- Version 6: achievements. Personal goals and ones read from Steam's cache.
    CREATE TABLE achievements (
        id INTEGER PRIMARY KEY,
        game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        source TEXT NOT NULL DEFAULT 'personal',  -- 'personal' or 'steam'
        external_id TEXT,                         -- Steam API name; NULL for personal goals
        title TEXT NOT NULL CHECK (trim(title) <> ''),
        description TEXT NOT NULL DEFAULT '',
        category TEXT NOT NULL DEFAULT '',
        unlocked_on TEXT,                         -- local date YYYY-MM-DD; NULL = not yet
        created_at INTEGER NOT NULL,              -- unix seconds
        UNIQUE (game_id, source, external_id)
    );
    CREATE INDEX achievements_game_id ON achievements(game_id);
",
];

#[derive(Debug)]
pub enum RepoError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    /// The database was written by a newer version of the app.
    NewerSchema {
        found: i64,
        supported: i64,
    },
}

impl fmt::Display for RepoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RepoError::Sqlite(e) => write!(f, "database error: {e}"),
            RepoError::Io(e) => write!(f, "file error: {e}"),
            RepoError::Json(e) => write!(f, "could not encode data: {e}"),
            RepoError::NewerSchema { found, supported } => write!(
                f,
                "the database uses schema version {found}, but this version of Game Tracker \
                 only understands up to version {supported}. Use a newer build."
            ),
        }
    }
}

impl std::error::Error for RepoError {}

impl From<rusqlite::Error> for RepoError {
    fn from(e: rusqlite::Error) -> Self {
        RepoError::Sqlite(e)
    }
}
impl From<std::io::Error> for RepoError {
    fn from(e: std::io::Error) -> Self {
        RepoError::Io(e)
    }
}
impl From<serde_json::Error> for RepoError {
    fn from(e: serde_json::Error) -> Self {
        RepoError::Json(e)
    }
}

pub type RepoResult<T> = Result<T, RepoError>;

pub struct GTRepository {
    pub(crate) conn: rusqlite::Connection,
}

impl GTRepository {
    /// Opens (creating if needed) the database file at `path` and brings its
    /// schema up to date. Before migrating an existing database, a copy is saved
    /// next to it as `<name>.backup-v<old version>`.
    pub fn open(path: &Path) -> RepoResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let version = schema_version(&conn)?;
        if version < SCHEMA_VERSION && has_tables(&conn)? {
            let backup = backup_path(path, version);
            if !backup.exists() {
                conn.execute("VACUUM INTO ?1", [backup.to_string_lossy()])?;
            }
        }
        Self::init_repo(conn)
    }

    /// Prepares an already open connection (e.g. an in-memory one for tests).
    pub fn init_repo(mut conn: Connection) -> RepoResult<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut conn)?;
        Ok(Self { conn })
    }

    /// Loads every game with its metadata (in the order it was added).
    pub fn get_all_games(&self) -> RepoResult<HashMap<GameId, GameListing>> {
        let mut statement = self.conn.prepare(
            "SELECT g.id, g.title, m.id, m.type, m.value
             FROM games g LEFT JOIN metadata m ON m.game_id = g.id
             ORDER BY g.id, m.id",
        )?;
        let mut rows = statement.query([])?;
        let mut games: HashMap<GameId, GameListing> = HashMap::new();
        while let Some(row) = rows.next()? {
            let game = games.entry(row.get(0)?).or_default();
            game.title = row.get(1)?;
            if let Some(meta_id) = row.get::<_, Option<MetaId>>(2)? {
                let t: String = row.get(3)?;
                let v: String = row.get(4)?;
                game.metadata.push(GameMetadata::decode(&t, &v, meta_id));
            }
        }

        let mut statement = self.conn.prepare(
            "SELECT gp.game_id, p.name
             FROM game_platforms gp JOIN platforms p ON p.id = gp.platform_id
             ORDER BY gp.rowid",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            if let Some(game) = games.get_mut(&row.get(0)?) {
                game.platforms.push(row.get(1)?);
            }
        }
        Ok(games)
    }

    /// Inserts (`id == None`) or replaces (`id == Some`) a game. Its metadata rows
    /// are made to match `game.metadata` exactly: rows no longer in the list are
    /// deleted. Ids of newly inserted metadata are written back into `game`.
    /// Platforms are linked by name: an existing platform is reused (ignoring
    /// case, and `game.platforms` is updated to its stored spelling), and a new
    /// name creates a platform.
    /// All-or-nothing: on error the database is unchanged.
    pub fn save_game(&self, game: &mut GameListing, id: Option<GameId>) -> RepoResult<GameId> {
        let tx = self.conn.unchecked_transaction()?;
        let saved = self.save_game_rows(game, id)?;
        tx.commit()?;
        Ok(saved.apply_to(game))
    }

    /// Inserts several new games in one transaction and returns their ids.
    pub fn add_games(&self, games: &mut [GameListing]) -> RepoResult<Vec<GameId>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut results = Vec::with_capacity(games.len());
        for game in games.iter() {
            results.push(self.save_game_rows(game, None)?);
        }
        tx.commit()?;
        Ok(games
            .iter_mut()
            .zip(results)
            .map(|(game, saved)| saved.apply_to(game))
            .collect())
    }

    /// Writes one game's rows. Must run inside a transaction. Returns what the
    /// caller must copy back into `game` once the transaction commits.
    fn save_game_rows(&self, game: &GameListing, id: Option<GameId>) -> RepoResult<SavedRows> {
        let game_id = match id {
            Some(id) => {
                self.conn.execute(
                    "INSERT INTO games (id, title) VALUES (?1, ?2)
                     ON CONFLICT(id) DO UPDATE SET title = excluded.title",
                    (id, &game.title),
                )?;
                id
            }
            None => {
                self.conn
                    .execute("INSERT INTO games (title) VALUES (?1)", (&game.title,))?;
                self.conn.last_insert_rowid()
            }
        };

        // Delete rows the listing no longer contains.
        let kept: Vec<MetaId> = game.metadata.iter().filter_map(GameMetadata::id).collect();
        let existing: Vec<MetaId> = self
            .conn
            .prepare("SELECT id FROM metadata WHERE game_id = ?1")?
            .query_map([game_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for meta_id in existing.into_iter().filter(|m| !kept.contains(m)) {
            self.remove_metadata(game_id, meta_id)?;
        }

        let mut new_ids = Vec::new();
        for (i, item) in game.metadata.iter().enumerate() {
            let (meta_type, value) = item.encode()?;
            self.save_metadata(game_id, item.id(), meta_type, &value)?;
            if item.id().is_none() {
                new_ids.push((i, self.conn.last_insert_rowid()));
            }
        }

        // Re-link platforms, in the listing's order.
        self.conn
            .execute("DELETE FROM game_platforms WHERE game_id = ?1", [game_id])?;
        let mut platforms = Vec::with_capacity(game.platforms.len());
        for name in &game.platforms {
            let (platform_id, stored_name) = self.platform_named(name)?;
            self.conn.execute(
                "INSERT OR IGNORE INTO game_platforms (game_id, platform_id) VALUES (?1, ?2)",
                (game_id, platform_id),
            )?;
            if !platforms.contains(&stored_name) {
                platforms.push(stored_name);
            }
        }
        Ok(SavedRows {
            game_id,
            new_meta_ids: new_ids,
            platforms,
        })
    }

    /// The platform with this name (ignoring case), created if it doesn't exist.
    /// Returns its id and stored name.
    fn platform_named(&self, name: &str) -> RepoResult<(PlatformId, String)> {
        let name = name.trim();
        self.conn.execute(
            "INSERT INTO platforms (name) VALUES (?1) ON CONFLICT(name) DO NOTHING",
            [name],
        )?;
        Ok(self.conn.query_row(
            "SELECT id, name FROM platforms WHERE name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// Every platform, sorted by name.
    pub fn get_platforms(&self) -> RepoResult<Platforms> {
        let mut statement = self
            .conn
            .prepare("SELECT id, name, launchable FROM platforms ORDER BY name")?;
        let platforms = statement
            .query_map([], |r| {
                Ok(Platform {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    launchable: r.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(Platforms(platforms))
    }

    /// Creates a platform no game uses yet. Fails if the name is taken.
    pub fn add_platform(&self, name: &str) -> RepoResult<PlatformId> {
        self.conn
            .execute("INSERT INTO platforms (name) VALUES (?1)", [name.trim()])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Renames a platform and sets its launch flag. Fails if another platform
    /// already has the name.
    pub fn update_platform(&self, platform: &Platform) -> RepoResult<()> {
        let changed = self.conn.execute(
            "UPDATE platforms SET name = ?2, launchable = ?3 WHERE id = ?1",
            (platform.id, platform.name.trim(), platform.launchable),
        )?;
        if changed == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows.into());
        }
        Ok(())
    }

    /// Deletes a platform. Games keep everything else; they're only unlinked.
    pub fn remove_platform(&self, id: PlatformId) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM platforms WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Turns a tag into a platform: every game tagged `tag` (ignoring case) is
    /// put on the platform `platform_name` (created if needed) and loses the tag.
    /// All-or-nothing. Returns how many games were moved.
    pub fn tag_to_platform(&self, tag: &str, platform_name: &str) -> RepoResult<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let (platform_id, _) = self.platform_named(platform_name)?;
        // Tags are compared like `GameListing::tidy` does: trimmed, ignoring case.
        let tagged = "type = ?1 AND lower(trim(value)) = lower(trim(?2))";
        let games: i64 = self.conn.query_row(
            &format!("SELECT COUNT(DISTINCT game_id) FROM metadata WHERE {tagged}"),
            (TAG, tag),
            |r| r.get(0),
        )?;
        self.conn.execute(
            &format!(
                "INSERT OR IGNORE INTO game_platforms (game_id, platform_id)
                 SELECT DISTINCT game_id, ?3 FROM metadata WHERE {tagged}"
            ),
            (TAG, tag, platform_id),
        )?;
        self.conn
            .execute(&format!("DELETE FROM metadata WHERE {tagged}"), (TAG, tag))?;
        tx.commit()?;
        Ok(games as usize)
    }

    pub fn save_metadata(
        &self,
        game_id: GameId,
        meta_id: Option<MetaId>,
        meta_type: &str,
        value: &str,
    ) -> rusqlite::Result<()> {
        if let Some(id) = meta_id {
            self.conn.execute(
                "INSERT INTO metadata (id, game_id, type, value) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                    game_id = excluded.game_id,
                    type = excluded.type,
                    value = excluded.value",
                (id, game_id, meta_type, value),
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO metadata (game_id, type, value) VALUES (?1, ?2, ?3)",
                (game_id, meta_type, value),
            )?;
        };
        Ok(())
    }

    /// Every logged session, grouped by game, newest first.
    pub fn get_all_sessions(&self) -> RepoResult<HashMap<GameId, Vec<Session>>> {
        let mut statement = self.conn.prepare(
            "SELECT id, game_id, played_on, minutes, enjoyment, note, source, start_time FROM sessions",
        )?;
        let mut rows = statement.query([])?;
        let mut sessions: HashMap<GameId, Vec<Session>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let played_on: String = row.get(2)?;
            let played_on: Date = played_on.parse().map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            let start_time: Option<String> = row.get(7)?;
            let start_time: Option<Time> =
                start_time.map(|t| t.parse()).transpose().map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        7,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;
            let session = Session {
                id: Some(row.get(0)?),
                game_id: row.get(1)?,
                played_on,
                start_time,
                minutes: row.get(3)?,
                enjoyment: row.get(4)?,
                note: row.get(5)?,
                source: SessionSource::parse(&row.get::<_, String>(6)?),
            };
            sessions.entry(session.game_id).or_default().push(session);
        }
        for list in sessions.values_mut() {
            sort_newest_first(list);
        }
        Ok(sessions)
    }

    /// Saves a session (inserting it if it has no id). In the same transaction it
    /// can also save its game (`game`, e.g. with a gap the user filled in) and
    /// stop the game's timer. All-or-nothing: on error nothing changes.
    pub fn log_session(
        &self,
        session: &mut Session,
        game: Option<&mut GameListing>,
        stop_timer: bool,
    ) -> RepoResult<SessionId> {
        let tx = self.conn.unchecked_transaction()?;
        let id = self.write_session_row(session)?;
        let saved = match &game {
            Some(game) => Some(self.save_game_rows(game, Some(session.game_id))?),
            None => None,
        };
        if stop_timer {
            self.stop_timer(session.game_id)?;
        }
        tx.commit()?;
        session.id = Some(id);
        if let (Some(game), Some(saved)) = (game, saved) {
            saved.apply_to(game);
        }
        Ok(id)
    }

    /// Adds a new game and its first session together, so a session can be
    /// logged for a game that isn't in the library yet. All-or-nothing. On
    /// success `session.game_id`, `session.id` and the game's metadata ids are set.
    pub fn log_session_for_new_game(
        &self,
        game: &mut GameListing,
        session: &mut Session,
    ) -> RepoResult<GameId> {
        let tx = self.conn.unchecked_transaction()?;
        let saved = self.save_game_rows(game, None)?;
        let game_id = saved.game_id;
        let session_id = self.write_session_row(&Session {
            game_id,
            ..session.clone()
        })?;
        tx.commit()?;
        saved.apply_to(game);
        session.game_id = game_id;
        session.id = Some(session_id);
        Ok(game_id)
    }

    /// Inserts or updates one session row. Must run inside a transaction.
    fn write_session_row(&self, session: &Session) -> RepoResult<SessionId> {
        let played_on = session.played_on.to_string();
        let start_time = session.start_time.map(|t| t.strftime("%H:%M").to_string());
        Ok(match session.id {
            Some(id) => {
                let changed = self.conn.execute(
                    "UPDATE sessions SET game_id = ?2, played_on = ?3, minutes = ?4,
                        enjoyment = ?5, note = ?6, source = ?7, start_time = ?8
                     WHERE id = ?1",
                    (
                        id,
                        session.game_id,
                        &played_on,
                        session.minutes,
                        session.enjoyment,
                        &session.note,
                        session.source.as_str(),
                        &start_time,
                    ),
                )?;
                if changed == 0 {
                    return Err(rusqlite::Error::QueryReturnedNoRows.into());
                }
                id
            }
            None => {
                self.conn.execute(
                    "INSERT INTO sessions
                        (game_id, played_on, minutes, enjoyment, note, source, logged_at, start_time)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    (
                        session.game_id,
                        &played_on,
                        session.minutes,
                        session.enjoyment,
                        &session.note,
                        session.source.as_str(),
                        Timestamp::now().as_second(),
                        &start_time,
                    ),
                )?;
                self.conn.last_insert_rowid()
            }
        })
    }

    pub fn remove_session(&self, id: SessionId) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM sessions WHERE id = ?1", (id,))?;
        Ok(())
    }

    /// Running timers by game id.
    pub fn get_timers(&self) -> RepoResult<HashMap<GameId, Timer>> {
        let mut statement = self
            .conn
            .prepare("SELECT game_id, started_at, alarm_minutes FROM timers")?;
        let mut rows = statement.query([])?;
        let mut timers = HashMap::new();
        while let Some(row) = rows.next()? {
            let started = Timestamp::from_second(row.get(1)?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Integer,
                    Box::new(e),
                )
            })?;
            timers.insert(row.get(0)?, Timer::new(started, row.get(2)?));
        }
        Ok(timers)
    }

    /// Starts (or restarts) the timer for a game.
    pub fn start_timer(&self, game_id: GameId, timer: &Timer) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO timers (game_id, started_at, alarm_minutes) VALUES (?1, ?2, ?3)
             ON CONFLICT(game_id) DO UPDATE
                 SET started_at = excluded.started_at, alarm_minutes = excluded.alarm_minutes",
            (game_id, timer.started.as_second(), timer.alarm_minutes),
        )?;
        Ok(())
    }

    /// Changes (or clears) a running timer's alarm.
    pub fn set_timer_alarm(
        &self,
        game_id: GameId,
        alarm_minutes: Option<u32>,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE timers SET alarm_minutes = ?2 WHERE game_id = ?1",
            (game_id, alarm_minutes),
        )?;
        Ok(())
    }

    pub fn stop_timer(&self, game_id: GameId) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM timers WHERE game_id = ?1", (game_id,))?;
        Ok(())
    }

    /// Every achievement, grouped by game, in the order they were added.
    pub fn get_all_achievements(&self) -> RepoResult<HashMap<GameId, Vec<Achievement>>> {
        let mut statement = self.conn.prepare(
            "SELECT id, game_id, source, external_id, title, description, category, unlocked_on
             FROM achievements ORDER BY id",
        )?;
        let mut rows = statement.query([])?;
        let mut all: HashMap<GameId, Vec<Achievement>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let unlocked_on: Option<String> = row.get(7)?;
            let unlocked_on: Option<Date> =
                unlocked_on.map(|d| d.parse()).transpose().map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        7,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;
            let a = Achievement {
                id: Some(row.get(0)?),
                game_id: row.get(1)?,
                source: AchievementSource::parse(&row.get::<_, String>(2)?),
                external_id: row.get(3)?,
                title: row.get(4)?,
                description: row.get(5)?,
                category: row.get(6)?,
                unlocked_on,
            };
            all.entry(a.game_id).or_default().push(a);
        }
        Ok(all)
    }

    /// Inserts (no id) or updates an achievement. Sets `a.id` on insert.
    pub fn save_achievement(&self, a: &mut Achievement) -> RepoResult<AchievementId> {
        let id = self.write_achievement_row(a)?;
        a.id = Some(id);
        Ok(id)
    }

    fn write_achievement_row(&self, a: &Achievement) -> RepoResult<AchievementId> {
        let unlocked_on = a.unlocked_on.map(|d| d.to_string());
        Ok(match a.id {
            Some(id) => {
                let changed = self.conn.execute(
                    "UPDATE achievements SET title = ?2, description = ?3, category = ?4, unlocked_on = ?5
                     WHERE id = ?1",
                    (id, a.title.trim(), a.description.trim(), a.category.trim(), &unlocked_on),
                )?;
                if changed == 0 {
                    return Err(rusqlite::Error::QueryReturnedNoRows.into());
                }
                id
            }
            None => {
                self.conn.execute(
                    "INSERT INTO achievements
                        (game_id, source, external_id, title, description, category, unlocked_on, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    (
                        a.game_id,
                        a.source.as_str(),
                        &a.external_id,
                        a.title.trim(),
                        a.description.trim(),
                        a.category.trim(),
                        &unlocked_on,
                        Timestamp::now().as_second(),
                    ),
                )?;
                self.conn.last_insert_rowid()
            }
        })
    }

    pub fn remove_achievement(&self, id: AchievementId) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM achievements WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Brings the Steam achievements of several games in line with what Steam's
    /// cache says, in one transaction. `found` holds, per game, rows keyed by
    /// Steam API name (see `achievements::steam_rows`). New ones are added;
    /// existing ones get the new title/description. An unlock date that's
    /// already stored is kept (so re-checking doesn't move it), and Steam
    /// achievements no longer listed are left alone. Personal goals are never
    /// touched. Returns (added, newly unlocked).
    pub fn sync_steam_achievements(
        &self,
        found: &[(GameId, std::collections::BTreeMap<String, Achievement>)],
    ) -> RepoResult<(usize, usize)> {
        let tx = self.conn.unchecked_transaction()?;
        let existing = self.get_all_achievements()?;
        let (mut added, mut unlocked) = (0, 0);
        for (game_id, rows) in found {
            let stored: HashMap<&str, &Achievement> = existing
                .get(game_id)
                .into_iter()
                .flatten()
                .filter(|a| a.source == AchievementSource::Steam)
                .filter_map(|a| Some((a.external_id.as_deref()?, a)))
                .collect();
            for (api_name, row) in rows {
                let mut row = row.clone();
                match stored.get(api_name.as_str()) {
                    Some(old) => {
                        row.id = old.id;
                        row.category = old.category.clone();
                        if old.unlocked_on.is_some() {
                            row.unlocked_on = old.unlocked_on;
                        } else if row.unlocked_on.is_some() {
                            unlocked += 1;
                        }
                        if row != **old {
                            self.write_achievement_row(&row)?;
                        }
                    }
                    None => {
                        added += 1;
                        unlocked += usize::from(row.unlocked_on.is_some());
                        self.write_achievement_row(&row)?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok((added, unlocked))
    }

    pub fn get_setting(&self, key: &str) -> rusqlite::Result<Option<String>> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", (key,), |r| {
                r.get(0)
            })
            .optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            (key, value),
        )?;
        Ok(())
    }

    pub fn remove_game(&self, id: GameId) -> rusqlite::Result<GameId> {
        self.conn
            .execute("DELETE FROM games WHERE id = ?1", (id,))?;
        Ok(id)
    }

    pub fn remove_metadata(&self, id: GameId, meta_id: MetaId) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM metadata WHERE game_id = ?1 AND id = ?2",
            (id, meta_id),
        )?;
        Ok(())
    }
}

/// What saving a game's rows assigned, applied to the in-memory game only once
/// the transaction has committed.
struct SavedRows {
    game_id: GameId,
    /// For each metadata item that had no id: its index and new id.
    new_meta_ids: Vec<(usize, MetaId)>,
    /// The game's platforms as stored (existing platforms keep their spelling).
    platforms: Vec<String>,
}

impl SavedRows {
    fn apply_to(self, game: &mut GameListing) -> GameId {
        for (i, meta_id) in self.new_meta_ids {
            *game.metadata[i].id_mut() = Some(meta_id);
        }
        game.platforms = self.platforms;
        self.game_id
    }
}

fn migrate(conn: &mut Connection) -> RepoResult<()> {
    let version = schema_version(conn)?;
    if version > SCHEMA_VERSION {
        return Err(RepoError::NewerSchema {
            found: version,
            supported: SCHEMA_VERSION,
        });
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        // The migration and its version bump land together or not at all.
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn schema_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
}

fn has_tables(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table')",
        [],
        |r| r.get(0),
    )
}

pub fn backup_path(path: &Path, version: i64) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".backup-v{version}"));
    path.with_file_name(name)
}
