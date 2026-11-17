use std::collections::HashMap;

use rusqlite::Connection;

use crate::game_listing::{
    GameId, GameListing, GameMetadata, LAUNCH_COMMAND, MetaId, PERSONAL_RATING, TAG, TIME_PLAYED,
    WEBSITE,
};

pub struct GTRepository {
    pub(crate) conn: rusqlite::Connection,
}

impl GTRepository {
    pub fn init_repo(conn: Connection) -> Self {
        // games table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS games (
                id INTEGER PRIMARY KEY,
                title TEXT NOT NULL
            )",
            [],
        )
        .unwrap();

        // metadata table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS metadata (
                id INTEGER PRIMARY KEY,
                game_id INTEGER NOT NULL,
                type TEXT NOT NULL,
                value TEXT NOT NULL,

                FOREIGN KEY (game_id)
                    REFERENCES games(id)
                    ON DELETE CASCADE
            )",
            [],
        )
        .unwrap();

        Self { conn }
    }

    pub fn get_all_games(&self) -> rusqlite::Result<HashMap<GameId, GameListing>> {
        let mut statement = self.conn.prepare("SELECT title, id FROM games")?;

        let mut games: HashMap<GameId, GameListing> = statement
            .query_map([], |row| {
                let game = GameListing {
                    title: row.get(0)?,
                    ..Default::default()
                };
                let id: GameId = row.get(1)?;
                Ok((id, game))
            })?
            .collect::<Result<HashMap<GameId, GameListing>, _>>()?;

        let mut statement2 = self
            .conn
            .prepare("SELECT type, value, id FROM metadata WHERE game_id == ?1")?;

        for (&id, game) in &mut games {
            let metadata: Vec<GameMetadata> = statement2
                .query_map([id], |row| {
                    let t: String = row.get(0)?;
                    let v: String = row.get(1)?;
                    let id: MetaId = row.get(2)?;
                    Ok(GameMetadata::decode(t.as_str(), v.as_str(), id))
                })?
                .collect::<Result<Vec<GameMetadata>, _>>()?;

            game.metadata = metadata;
        }

        Ok(games)
    }

    pub fn save_game(
        &self,
        game: &GameListing,
        id: Option<GameId>,
    ) -> Result<GameId, Box<dyn std::error::Error>> {
        // Execute INSERT or UPDATE.
        let game_id: GameId = if let Some(id) = id {
            self.conn.execute(
                "
            INSERT INTO games (title, id) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET 
                title = excluded.title",
                (game.title.clone(), id),
            )?;
            id
        } else {
            self.conn.execute(
                "INSERT INTO games (title) VALUES (?1)",
                ((game.title.clone()),),
            )?;
            self.conn.last_insert_rowid()
        };

        for item in &game.metadata {
            match item {
                GameMetadata::Tag(mid, value) => self.save_metadata(game_id, *mid, TAG, value)?,
                GameMetadata::LaunchCommand(mid, value) => {
                    self.save_metadata(game_id, *mid, LAUNCH_COMMAND, value)?
                }
                GameMetadata::PersonalRating(mid, value) => self.save_metadata(
                    game_id,
                    *mid,
                    PERSONAL_RATING,
                    format!("{:?}", value).as_str(),
                )?,
                GameMetadata::TimePlayed(mid, value) => {
                    self.save_metadata(game_id, *mid, TIME_PLAYED, format!("{:?}", value).as_str())?
                }
                GameMetadata::WebsiteLink(mid, value) => self.save_metadata(
                    game_id,
                    *mid,
                    WEBSITE,
                    serde_json::to_string(value)?.as_str(),
                )?,
            }
        }

        Ok(game_id)
    }

    pub fn save_metadata(
        &self,
        game_id: GameId,
        meta_id: Option<MetaId>,
        meta_type: &str,
        value: &str,
    ) -> rusqlite::Result<()> {
        if let Some(id) = meta_id {
            self.conn.execute("
            INSERT INTO metadata (id,game_id,type,value) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET 
                game_id = excluded.game_id,
                type = excluded.type,
                value = excluded.value"
            , (id,game_id,meta_type,value))?;
        } else {
            self.conn.execute(
                "INSERT INTO metadata (game_id,type,value) VALUES (?1,?2,?3)",
                (game_id, meta_type, value),
            )?;
        };
        Ok(())
    }

    pub fn remove_game(&self, id: GameId) -> rusqlite::Result<GameId> {
        self.conn.execute("DELETE FROM games WHERE id=?1", (id,))?;
        Ok(id)
    }

    pub fn remove_metadata(&self, id: GameId, meta_id:MetaId) -> rusqlite::Result<()>{
        self.conn.execute("DELETE FROM metadata WHERE game_id=?1 AND id=?2",(id,meta_id))?;
        Ok(())
    }
}
