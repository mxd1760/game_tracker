use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use jiff::{Timestamp, civil::Date};

use crate::game_listing::{GameId, GameListing, GameMetadata, MetaId};
use crate::sessions::{Session, SessionId, SessionSource, sort_newest_first};

/// Schema version this build writes. Stored in SQLite's `PRAGMA user_version`.
pub const SCHEMA_VERSION: i64 = 2;

/// `MIGRATIONS[i]` upgrades the schema from version `i` to `i + 1`.
///
/// Version 1 is the original schema. Databases created before versioning existed
/// report version 0 but already have these tables, hence `IF NOT EXISTS`.
const MIGRATIONS: &[&str] = &["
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
", "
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
"];

#[derive(Debug)]
pub enum RepoError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    /// The database was written by a newer version of the app.
    NewerSchema { found: i64, supported: i64 },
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
        Ok(games)
    }

    /// Inserts (`id == None`) or replaces (`id == Some`) a game. Its metadata rows
    /// are made to match `game.metadata` exactly: rows no longer in the list are
    /// deleted. Ids of newly inserted metadata are written back into `game`.
    /// All-or-nothing: on error the database is unchanged.
    pub fn save_game(&self, game: &mut GameListing, id: Option<GameId>) -> RepoResult<GameId> {
        let tx = self.conn.unchecked_transaction()?;
        let (game_id, new_ids) = self.save_game_rows(game, id)?;
        tx.commit()?;
        apply_new_ids(game, new_ids);
        Ok(game_id)
    }

    /// Inserts several new games in one transaction and returns their ids.
    pub fn add_games(&self, games: &mut [GameListing]) -> RepoResult<Vec<GameId>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut results = Vec::with_capacity(games.len());
        for game in games.iter() {
            results.push(self.save_game_rows(game, None)?);
        }
        tx.commit()?;
        let mut ids = Vec::with_capacity(games.len());
        for (game, (id, new_ids)) in games.iter_mut().zip(results) {
            apply_new_ids(game, new_ids);
            ids.push(id);
        }
        Ok(ids)
    }

    /// Writes one game's rows. Must run inside a transaction. Returns the game id
    /// and, for each metadata item that had no id, the id it was given.
    fn save_game_rows(
        &self,
        game: &GameListing,
        id: Option<GameId>,
    ) -> RepoResult<(GameId, Vec<(usize, MetaId)>)> {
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
        Ok((game_id, new_ids))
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
            "SELECT id, game_id, played_on, minutes, enjoyment, note, source FROM sessions",
        )?;
        let mut rows = statement.query([])?;
        let mut sessions: HashMap<GameId, Vec<Session>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let played_on: String = row.get(2)?;
            let played_on: Date = played_on.parse().map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
            })?;
            let session = Session {
                id: Some(row.get(0)?),
                game_id: row.get(1)?,
                played_on,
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
        let new_meta_ids = match &game {
            Some(game) => self.save_game_rows(game, Some(session.game_id))?.1,
            None => Vec::new(),
        };
        if stop_timer {
            self.stop_timer(session.game_id)?;
        }
        tx.commit()?;
        session.id = Some(id);
        if let Some(game) = game {
            apply_new_ids(game, new_meta_ids);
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
        let (game_id, new_meta_ids) = self.save_game_rows(game, None)?;
        let session_id = self.write_session_row(&Session { game_id, ..session.clone() })?;
        tx.commit()?;
        apply_new_ids(game, new_meta_ids);
        session.game_id = game_id;
        session.id = Some(session_id);
        Ok(game_id)
    }

    /// Inserts or updates one session row. Must run inside a transaction.
    fn write_session_row(&self, session: &Session) -> RepoResult<SessionId> {
        let played_on = session.played_on.to_string();
        Ok(match session.id {
            Some(id) => {
                let changed = self.conn.execute(
                    "UPDATE sessions SET game_id = ?2, played_on = ?3, minutes = ?4,
                        enjoyment = ?5, note = ?6, source = ?7
                     WHERE id = ?1",
                    (
                        id,
                        session.game_id,
                        &played_on,
                        session.minutes,
                        session.enjoyment,
                        &session.note,
                        session.source.as_str(),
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
                        (game_id, played_on, minutes, enjoyment, note, source, logged_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    (
                        session.game_id,
                        &played_on,
                        session.minutes,
                        session.enjoyment,
                        &session.note,
                        session.source.as_str(),
                        Timestamp::now().as_second(),
                    ),
                )?;
                self.conn.last_insert_rowid()
            }
        })
    }

    pub fn remove_session(&self, id: SessionId) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM sessions WHERE id = ?1", (id,))?;
        Ok(())
    }

    /// Running timers: game id -> when it was started.
    pub fn get_timers(&self) -> RepoResult<HashMap<GameId, Timestamp>> {
        let mut statement = self.conn.prepare("SELECT game_id, started_at FROM timers")?;
        let mut rows = statement.query([])?;
        let mut timers = HashMap::new();
        while let Some(row) = rows.next()? {
            let started = Timestamp::from_second(row.get(1)?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Integer, Box::new(e))
            })?;
            timers.insert(row.get(0)?, started);
        }
        Ok(timers)
    }

    /// Starts (or restarts) the timer for a game.
    pub fn start_timer(&self, game_id: GameId, started_at: Timestamp) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO timers (game_id, started_at) VALUES (?1, ?2)
             ON CONFLICT(game_id) DO UPDATE SET started_at = excluded.started_at",
            (game_id, started_at.as_second()),
        )?;
        Ok(())
    }

    pub fn stop_timer(&self, game_id: GameId) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM timers WHERE game_id = ?1", (game_id,))?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> rusqlite::Result<Option<String>> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", (key,), |r| r.get(0))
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
        self.conn.execute("DELETE FROM games WHERE id = ?1", (id,))?;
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

fn apply_new_ids(game: &mut GameListing, new_ids: Vec<(usize, MetaId)>) {
    for (i, meta_id) in new_ids {
        *game.metadata[i].id_mut() = Some(meta_id);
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
