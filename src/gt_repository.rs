use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::game_listing::{GameId, GameListing, GameMetadata, MetaId};

/// Schema version this build writes. Stored in SQLite's `PRAGMA user_version`.
pub const SCHEMA_VERSION: i64 = 1;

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
