//! Integration tests for the game tracker application

use crate::{
    adopt_legacy_database,
    game_listing::{GameId, GameListing, GameMetadata, MetaId, TAG, WebLink},
    gt_repository::{GTRepository, RepoError, SCHEMA_VERSION, backup_path, schema_version},
};

#[test]
fn test_database_operations() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Create a game
    let mut game = GameListing::from_title("Test Game".to_string());
    game.metadata
        .push(GameMetadata::Tag(None, "test".to_string()));
    game.metadata.push(GameMetadata::TimePlayed(None, 100));

    // Save the game
    let id = repo.save_game(&mut game, None).unwrap();

    // Retrieve all games
    let games = repo.get_all_games().unwrap();

    // Verify we have exactly one game
    assert_eq!(games.len(), 1);

    // Verify the game data
    let retrieved_game = &games[&id];
    assert_eq!(retrieved_game.title, "Test Game");
    assert_eq!(retrieved_game.metadata.len(), 2);
}

#[test]
fn test_multiple_games() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Create multiple games
    let mut game1 = GameListing::from_title("Game 1".to_string());
    game1
        .metadata
        .push(GameMetadata::Tag(None, "tag1".to_string()));

    let mut game2 = GameListing::from_title("Game 2".to_string());
    game2
        .metadata
        .push(GameMetadata::Tag(None, "tag2".to_string()));

    // Save both games
    let id1 = repo.save_game(&mut game1, None).unwrap();
    let id2 = repo.save_game(&mut game2, None).unwrap();

    // Retrieve all games
    let games = repo.get_all_games().unwrap();

    // Verify we have exactly two games
    assert_eq!(games.len(), 2);

    // Verify game data
    let retrieved_game1 = &games[&id1];
    let retrieved_game2 = &games[&id2];

    assert_eq!(retrieved_game1.title, "Game 1");
    assert_eq!(retrieved_game2.title, "Game 2");
}

#[test]
fn test_game_update() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Create a game
    let mut game = GameListing::from_title("Original Game".to_string());
    game.metadata
        .push(GameMetadata::Tag(None, "original".to_string()));

    // Save the game
    let id = repo.save_game(&mut game, None).unwrap();

    // Modify the game
    let mut updated_game = game;
    updated_game.title = "Updated Game".to_string();
    updated_game
        .metadata
        .push(GameMetadata::TimePlayed(None, 200));

    // Update the game with same ID
    let updated_id = repo.save_game(&mut updated_game, Some(id)).unwrap();

    // Verify it's the same ID (update)
    assert_eq!(updated_id, id);

    // Retrieve and verify the update
    let games = repo.get_all_games().unwrap();
    let retrieved_game = &games[&id];

    assert_eq!(retrieved_game.title, "Updated Game");
    assert_eq!(retrieved_game.metadata.len(), 2);
}

#[test]
fn test_game_deletion() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Create a game
    let mut game = GameListing::from_title("Test Game".to_string());
    game.metadata
        .push(GameMetadata::Tag(None, "test".to_string()));

    // Save the game
    let id = repo.save_game(&mut game, None).unwrap();

    // Delete the game
    let result = repo.remove_game(id);
    assert!(result.is_ok());

    // Verify the game is gone
    let games = repo.get_all_games().unwrap();
    assert_eq!(games.len(), 0);
}

#[test]
fn test_database_initialization() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Verify that tables are created correctly
    let games_table_exists = repo
        .conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type='table' AND name='games'",
            [],
            |_| Ok(()),
        )
        .is_ok();

    let metadata_table_exists = repo
        .conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type='table' AND name='metadata'",
            [],
            |_| Ok(()),
        )
        .is_ok();

    assert!(games_table_exists);
    assert!(metadata_table_exists);
}

/// Returns true if `err` is an SQLite constraint violation
/// (PRIMARY KEY / UNIQUE, NOT NULL, FOREIGN KEY, ...).
fn is_constraint_violation(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(e, _) if e.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

/// Counts the rows in `games` with the given id, straight from SQL.
/// (`get_all_games` returns a HashMap, which would hide duplicate ids.)
fn count_games_with_id(repo: &GTRepository, id: GameId) -> i64 {
    repo.conn
        .query_row("SELECT COUNT(*) FROM games WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .unwrap()
}

#[test]
fn cannot_duplicate_game_id() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Two new games always receive distinct ids
    let id = repo
        .save_game(&mut GameListing::from_title("Original".to_string()), None)
        .unwrap();
    let other_id = repo
        .save_game(&mut GameListing::from_title("Other".to_string()), None)
        .unwrap();
    assert_ne!(id, other_id);

    // The schema rejects a second row with an existing id
    let result = repo.conn.execute(
        "INSERT INTO games (id, title) VALUES (?1, ?2)",
        (id, "Duplicate"),
    );
    assert!(is_constraint_violation(&result.unwrap_err()));

    // Saving through the repository with an existing id overwrites instead of duplicating
    let mut replacement = GameListing::from_title("Replacement".to_string());
    let saved_id = repo.save_game(&mut replacement, Some(id)).unwrap();
    assert_eq!(saved_id, id);
    assert_eq!(count_games_with_id(&repo, id), 1);

    // Verify the final state: the overwritten game and the untouched one
    let games = repo.get_all_games().unwrap();
    assert_eq!(games.len(), 2);
    assert_eq!(games[&id].title, "Replacement");
    assert_eq!(games[&other_id].title, "Other");
}

#[test]
fn delete_missing_game() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Save one game (with metadata) that must survive the delete
    let mut game = GameListing::from_title("Keep Me".to_string());
    game.metadata
        .push(GameMetadata::Tag(None, "keep".to_string()));
    let id = repo.save_game(&mut game, None).unwrap();

    // Deleting an id that was never saved is a no-op, not an error
    let missing_id = id + 1;
    assert_eq!(count_games_with_id(&repo, missing_id), 0);
    let result = repo.remove_game(missing_id);
    assert_eq!(result.unwrap(), missing_id);

    // Verify the existing game and its metadata are untouched
    let games = repo.get_all_games().unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[&id].title, "Keep Me");
    assert_eq!(games[&id].metadata.len(), 1);
}

#[test]
fn update_missing_game() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Saving with an id that does not exist yet...
    let missing_id: GameId = 42;
    assert_eq!(count_games_with_id(&repo, missing_id), 0);

    let mut game = GameListing::from_title("Brand New".to_string());
    game.metadata
        .push(GameMetadata::Tag(None, "new".to_string()));
    let saved_id = repo.save_game(&mut game, Some(missing_id)).unwrap();

    // ...creates it under that exact id (save_game is an upsert)
    assert_eq!(saved_id, missing_id);

    let games = repo.get_all_games().unwrap();
    assert_eq!(games.len(), 1);
    let saved = &games[&missing_id];
    assert_eq!(saved.title, "Brand New");
    assert!(matches!(
        saved.metadata.as_slice(),
        [GameMetadata::Tag(Some(_), tag)] if tag == "new"
    ));
}

#[test]
fn database_rejects_invalid_data() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // A NULL title violates `title TEXT NOT NULL`
    let result = repo
        .conn
        .execute("INSERT INTO games (title) VALUES (NULL)", []);
    assert!(is_constraint_violation(&result.unwrap_err()));

    // Metadata for a game that does not exist violates the foreign key.
    // (init_repo turns on `PRAGMA foreign_keys` explicitly.)
    let missing_game_id: GameId = 999;
    let result = repo.save_metadata(missing_game_id, None, TAG, "orphan");
    assert!(is_constraint_violation(&result.unwrap_err()));

    // Verify nothing was written by the rejected statements
    let (game_rows, metadata_rows): (i64, i64) = repo
        .conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM games), (SELECT COUNT(*) FROM metadata)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(game_rows, 0);
    assert_eq!(metadata_rows, 0);
}

#[test]
fn delete_cascades_metadata() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Save a game with metadata
    let mut game = GameListing::from_title("Doomed".to_string());
    game.metadata.push(GameMetadata::Tag(None, "a".to_string()));
    game.metadata.push(GameMetadata::TimePlayed(None, 5));
    let id = repo.save_game(&mut game, None).unwrap();

    // Delete the game
    repo.remove_game(id).unwrap();

    // Its metadata rows are removed by ON DELETE CASCADE (checked in SQL,
    // because get_all_games never shows metadata for a missing game)
    let orphans: i64 = repo
        .conn
        .query_row(
            "SELECT COUNT(*) FROM metadata WHERE game_id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0);
}

#[test]
fn metadata_round_trip() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // One item of every metadata variant
    let mut game = GameListing::from_title("Everything".to_string());
    game.metadata
        .push(GameMetadata::Tag(None, "rpg".to_string()));
    game.metadata
        .push(GameMetadata::LaunchCommand(None, "run --fast".to_string()));
    game.metadata.push(GameMetadata::PersonalRating(None, 9));
    game.metadata.push(GameMetadata::TimePlayed(None, u64::MAX));
    game.metadata.push(GameMetadata::WebsiteLink(
        None,
        WebLink {
            name: "Home".to_string(),
            url: "https://example.com/?a=\"b\"".to_string(),
        },
    ));
    let id = repo.save_game(&mut game, None).unwrap();

    // save_game wrote ids back, so the in-memory listing should equal what is loaded.
    // Row order is not guaranteed without ORDER BY, so compare as sets.
    let games = repo.get_all_games().unwrap();
    let loaded = &games[&id];
    assert_eq!(loaded.title, game.title);
    assert_eq!(loaded.metadata.len(), game.metadata.len());
    for item in &game.metadata {
        assert!(
            loaded.metadata.contains(item),
            "missing after reload: {item:?}"
        );
    }
}

#[test]
fn remove_metadata_only_affects_owner() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db).unwrap();

    // Two games with one tag each
    let mut game_a = GameListing::from_title("A".to_string());
    game_a
        .metadata
        .push(GameMetadata::Tag(None, "a".to_string()));
    let id_a = repo.save_game(&mut game_a, None).unwrap();

    let mut game_b = GameListing::from_title("B".to_string());
    game_b
        .metadata
        .push(GameMetadata::Tag(None, "b".to_string()));
    let id_b = repo.save_game(&mut game_b, None).unwrap();

    let tag_a: MetaId = match game_a.metadata[0] {
        GameMetadata::Tag(Some(mid), _) => mid,
        _ => panic!("save_game should have assigned a MetaId"),
    };

    // Removing A's tag while naming game B does nothing
    repo.remove_metadata(id_b, tag_a).unwrap();
    let games = repo.get_all_games().unwrap();
    assert_eq!(games[&id_a].metadata.len(), 1);
    assert_eq!(games[&id_b].metadata.len(), 1);

    // Removing it with the right owner deletes only that row
    repo.remove_metadata(id_a, tag_a).unwrap();
    let games = repo.get_all_games().unwrap();
    assert!(games[&id_a].metadata.is_empty());
    assert_eq!(games[&id_b].metadata.len(), 1);
}
fn new_repo() -> GTRepository {
    GTRepository::init_repo(rusqlite::Connection::open_in_memory().unwrap()).unwrap()
}

#[test]
fn save_game_deletes_metadata_removed_from_the_listing() {
    let repo = new_repo();
    let mut game = GameListing::from_title("Edited".to_string());
    game.metadata
        .push(GameMetadata::Tag(None, "keep".to_string()));
    game.metadata
        .push(GameMetadata::Tag(None, "drop".to_string()));
    let id = repo.save_game(&mut game, None).unwrap();

    game.metadata.remove(1);
    game.metadata.push(GameMetadata::PersonalRating(None, 7));
    repo.save_game(&mut game, Some(id)).unwrap();

    let games = repo.get_all_games().unwrap();
    assert_eq!(games[&id], game);
    assert!(game.metadata.iter().all(|m| m.id().is_some()));
}

#[test]
fn metadata_loads_in_insertion_order() {
    let repo = new_repo();
    let mut game = GameListing::from_title("Ordered".to_string());
    for tag in ["c", "a", "b"] {
        game.metadata.push(GameMetadata::Tag(None, tag.to_string()));
    }
    let id = repo.save_game(&mut game, None).unwrap();
    assert_eq!(repo.get_all_games().unwrap()[&id], game);
}

#[test]
fn unreadable_rows_load_and_survive_a_save() {
    let repo = new_repo();
    let id = repo
        .save_game(&mut GameListing::from_title("Old".to_string()), None)
        .unwrap();
    repo.save_metadata(id, None, "TIME_PLAYED", "not a number")
        .unwrap();
    repo.save_metadata(id, None, "SOMETHING_NEW", "{}").unwrap();

    let mut games = repo.get_all_games().unwrap();
    let game = games.get_mut(&id).unwrap();
    assert!(
        matches!(&game.metadata[0], GameMetadata::Unknown(Some(_), t, v) if t == "TIME_PLAYED" && v == "not a number")
    );
    assert!(
        matches!(&game.metadata[1], GameMetadata::Unknown(Some(_), t, v) if t == "SOMETHING_NEW" && v == "{}")
    );

    // Saving the game again writes them back unchanged.
    repo.save_game(game, Some(id)).unwrap();
    assert_eq!(&repo.get_all_games().unwrap()[&id], game);
}

#[test]
fn failed_save_changes_nothing() {
    let repo = new_repo();
    let mut game = GameListing::from_title("Atomic".to_string());
    game.metadata
        .push(GameMetadata::Tag(None, "original".to_string()));
    let id = repo.save_game(&mut game, None).unwrap();
    let before = repo.get_all_games().unwrap();

    // Make the metadata insert fail partway through the save.
    repo.conn
        .execute_batch(
            "CREATE TRIGGER no_bad BEFORE INSERT ON metadata WHEN NEW.value = 'bad'
             BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
        )
        .unwrap();
    let mut edited = game.clone();
    edited.title = "Changed".to_string();
    edited.metadata.clear();
    edited
        .metadata
        .push(GameMetadata::Tag(None, "bad".to_string()));
    assert!(repo.save_game(&mut edited, Some(id)).is_err());

    assert_eq!(repo.get_all_games().unwrap(), before);
    assert_eq!(
        edited.metadata[0].id(),
        None,
        "ids are only assigned on success"
    );
}

#[test]
fn add_games_inserts_all_in_one_go() {
    let repo = new_repo();
    let mut games = vec![
        GameListing::from_title("One".to_string()),
        GameListing::from_title("Two".to_string()),
    ];
    let ids = repo.add_games(&mut games).unwrap();
    let loaded = repo.get_all_games().unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[&ids[0]].title, "One");
    assert_eq!(loaded[&ids[1]].title, "Two");
}

#[test]
fn new_database_gets_current_schema_version() {
    let repo = new_repo();
    assert_eq!(schema_version(&repo.conn).unwrap(), SCHEMA_VERSION);
}

#[test]
fn unversioned_database_is_backed_up_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games.db");
    {
        // A database as written by the app before schema versioning.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, title TEXT NOT NULL);
             CREATE TABLE metadata (id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL,
                 type TEXT NOT NULL, value TEXT NOT NULL,
                 FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE);
             INSERT INTO games (id, title) VALUES (7, 'Legacy');
             INSERT INTO metadata (game_id, type, value) VALUES (7, 'TAG', 'old');",
        )
        .unwrap();
    }

    let repo = GTRepository::open(&path).unwrap();
    assert_eq!(schema_version(&repo.conn).unwrap(), SCHEMA_VERSION);
    let games = repo.get_all_games().unwrap();
    assert_eq!(games[&7].title, "Legacy");
    assert!(matches!(&games[&7].metadata[..], [GameMetadata::Tag(Some(_), t)] if t == "old"));

    let backup = GTRepository::open(&backup_path(&path, 0)).unwrap();
    assert_eq!(backup.get_all_games().unwrap()[&7].title, "Legacy");
}

#[test]
fn brand_new_file_is_not_backed_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("games.db");
    GTRepository::open(&path).unwrap();
    assert!(path.exists());
    assert!(!backup_path(&path, 0).exists());
}

#[test]
fn newer_schema_is_refused_without_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE future (x); PRAGMA user_version = 999;")
            .unwrap();
    }
    let err = GTRepository::open(&path).err().unwrap();
    assert!(matches!(err, RepoError::NewerSchema { found: 999, .. }));
    let conn = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), 999);
}

#[test]
fn legacy_database_is_copied_once() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("games.db");
    let target = dir.path().join("data").join("games.db");

    // Nothing to copy yet.
    assert!(!adopt_legacy_database(&legacy, &target).unwrap());

    std::fs::write(&legacy, b"old").unwrap();
    assert!(adopt_legacy_database(&legacy, &target).unwrap());
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
    assert!(legacy.exists(), "the original is left in place");

    // An existing target is never overwritten.
    std::fs::write(&legacy, b"newer").unwrap();
    assert!(!adopt_legacy_database(&legacy, &target).unwrap());
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
}

// ---- Play sessions (#43) ----

use crate::sessions::{Session, SessionSource, Timer};
use jiff::{Timestamp, civil::date};

fn session(game_id: GameId, minutes: u32) -> Session {
    Session {
        minutes,
        ..Session::new(game_id, date(2026, 12, 1))
    }
}

#[test]
fn sessions_round_trip() {
    let repo = new_repo();
    let id = repo
        .save_game(&mut GameListing::from_title("Hades".to_string()), None)
        .unwrap();
    let mut first = session(id, 45);
    first.enjoyment = Some(4);
    first.note = "beat Meg".to_string();
    first.source = SessionSource::Timer;
    let mut second = Session {
        played_on: date(2026, 12, 2),
        ..session(id, 30)
    };
    repo.log_session(&mut first, None, false).unwrap();
    repo.log_session(&mut second, None, false).unwrap();
    assert!(first.id.is_some() && second.id.is_some());

    let loaded = repo.get_all_sessions().unwrap();
    assert_eq!(
        loaded[&id],
        vec![second.clone(), first.clone()],
        "newest first"
    );

    // Editing updates in place.
    second.minutes = 90;
    repo.log_session(&mut second, None, false).unwrap();
    assert_eq!(repo.get_all_sessions().unwrap()[&id][0].minutes, 90);

    repo.remove_session(first.id.unwrap()).unwrap();
    assert_eq!(repo.get_all_sessions().unwrap()[&id], vec![second]);
}

#[test]
fn database_rejects_invalid_sessions() {
    let repo = new_repo();
    let id = repo
        .save_game(&mut GameListing::from_title("G".to_string()), None)
        .unwrap();
    assert!(
        repo.log_session(&mut session(id, 0), None, false).is_err(),
        "zero minutes"
    );
    let mut bad = session(id, 10);
    bad.enjoyment = Some(9);
    assert!(
        repo.log_session(&mut bad, None, false).is_err(),
        "enjoyment out of range"
    );
    assert!(
        repo.log_session(&mut session(id + 100, 10), None, false)
            .is_err(),
        "unknown game"
    );
    let mut missing = session(id, 10);
    missing.id = Some(12345);
    assert!(
        repo.log_session(&mut missing, None, false).is_err(),
        "editing a deleted session"
    );
    assert!(repo.get_all_sessions().unwrap().is_empty());
}

#[test]
fn logging_saves_the_gap_answer_and_stops_the_timer_together() {
    let repo = new_repo();
    let mut game = GameListing::from_title("Celeste".to_string());
    let id = repo.save_game(&mut game, None).unwrap();
    repo.start_timer(
        id,
        &Timer::new(Timestamp::from_second(1_000).unwrap(), None),
    )
    .unwrap();

    game.metadata.push(GameMetadata::PersonalRating(None, 9));
    let mut s = session(id, 20);
    repo.log_session(&mut s, Some(&mut game), true).unwrap();
    assert!(
        game.metadata[0].id().is_some(),
        "new metadata ids are written back"
    );

    assert_eq!(repo.get_all_games().unwrap()[&id].rating(), Some(9));
    assert!(repo.get_timers().unwrap().is_empty());
    assert_eq!(repo.get_all_sessions().unwrap()[&id].len(), 1);
}

#[test]
fn failed_log_changes_nothing() {
    let repo = new_repo();
    let mut game = GameListing::from_title("Atomic".to_string());
    let id = repo.save_game(&mut game, None).unwrap();
    let started = Timestamp::from_second(1_000).unwrap();
    repo.start_timer(id, &Timer::new(started, None)).unwrap();

    // The game update fails after the session row was written.
    repo.conn
        .execute_batch(
            "CREATE TRIGGER no_bad BEFORE INSERT ON metadata WHEN NEW.value = 'bad'
             BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
        )
        .unwrap();
    game.metadata
        .push(GameMetadata::Tag(None, "bad".to_string()));
    let mut s = session(id, 20);
    assert!(repo.log_session(&mut s, Some(&mut game), true).is_err());

    assert_eq!(s.id, None);
    assert!(repo.get_all_sessions().unwrap().is_empty());
    assert_eq!(repo.get_timers().unwrap()[&id].started, started);
    assert!(repo.get_all_games().unwrap()[&id].metadata.is_empty());
}

#[test]
fn deleting_a_game_removes_its_sessions_and_timer() {
    let repo = new_repo();
    let keep = repo
        .save_game(&mut GameListing::from_title("Keep".to_string()), None)
        .unwrap();
    let gone = repo
        .save_game(&mut GameListing::from_title("Gone".to_string()), None)
        .unwrap();
    repo.log_session(&mut session(keep, 10), None, false)
        .unwrap();
    repo.log_session(&mut session(gone, 10), None, false)
        .unwrap();
    repo.start_timer(gone, &Timer::new(Timestamp::now(), Some(30)))
        .unwrap();

    repo.remove_game(gone).unwrap();
    let sessions = repo.get_all_sessions().unwrap();
    assert!(sessions.contains_key(&keep) && !sessions.contains_key(&gone));
    assert!(repo.get_timers().unwrap().is_empty());
}

#[test]
fn timers_and_settings_persist() {
    let repo = new_repo();
    let id = repo
        .save_game(&mut GameListing::from_title("G".to_string()), None)
        .unwrap();
    let t1 = Timer::new(Timestamp::from_second(1_000).unwrap(), Some(60));
    let t2 = Timer::new(Timestamp::from_second(2_000).unwrap(), None);
    repo.start_timer(id, &t1).unwrap();
    assert_eq!(repo.get_timers().unwrap()[&id], t1);
    repo.start_timer(id, &t2).unwrap();
    assert_eq!(
        repo.get_timers().unwrap()[&id],
        t2,
        "restarting replaces the start and alarm"
    );

    // A snoozed alarm is saved.
    repo.set_timer_alarm(id, Some(75)).unwrap();
    assert_eq!(repo.get_timers().unwrap()[&id].alarm_minutes, Some(75));
    assert!(
        repo.set_timer_alarm(id, Some(0)).is_err(),
        "an alarm is at least a minute"
    );
    repo.stop_timer(id).unwrap();
    assert!(repo.get_timers().unwrap().is_empty());

    assert_eq!(repo.get_setting("session_timer_enabled").unwrap(), None);
    repo.set_setting("session_timer_enabled", "true").unwrap();
    repo.set_setting("session_timer_enabled", "false").unwrap();
    assert_eq!(
        repo.get_setting("session_timer_enabled")
            .unwrap()
            .as_deref(),
        Some("false")
    );
}

#[test]
fn version_1_database_upgrades_with_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games.db");
    {
        // A database as written by the schema-version-1 build.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, title TEXT NOT NULL);
             CREATE TABLE metadata (id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL,
                 type TEXT NOT NULL, value TEXT NOT NULL,
                 FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE);
             CREATE INDEX metadata_game_id ON metadata(game_id);
             INSERT INTO games (id, title) VALUES (3, 'Outer Wilds');
             INSERT INTO metadata (game_id, type, value) VALUES (3, 'TIME_PLAYED', '600');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }

    let repo = GTRepository::open(&path).unwrap();
    assert_eq!(schema_version(&repo.conn).unwrap(), SCHEMA_VERSION);
    assert_eq!(
        repo.get_all_games().unwrap()[&3].playtime_minutes(),
        Some(600)
    );
    repo.log_session(&mut session(3, 25), None, false).unwrap();

    let backup = rusqlite::Connection::open(backup_path(&path, 1)).unwrap();
    assert_eq!(schema_version(&backup).unwrap(), 1);
}

#[test]
fn first_session_can_add_a_new_game() {
    let repo = new_repo();
    let mut game = GameListing::from_title("Outer Wilds".to_string());
    game.metadata.push(GameMetadata::PersonalRating(None, 10));
    let mut s = session(0, 90);
    let id = repo.log_session_for_new_game(&mut game, &mut s).unwrap();

    assert_eq!(s.game_id, id);
    assert!(s.id.is_some() && game.metadata[0].id().is_some());
    assert_eq!(repo.get_all_games().unwrap()[&id], game);
    assert_eq!(repo.get_all_sessions().unwrap()[&id], vec![s]);
}

#[test]
fn failed_first_session_adds_no_game() {
    let repo = new_repo();
    let mut game = GameListing::from_title("Nope".to_string());
    // Zero minutes violates the sessions CHECK after the game row was written.
    let mut s = session(0, 0);
    assert!(repo.log_session_for_new_game(&mut game, &mut s).is_err());
    assert!(repo.get_all_games().unwrap().is_empty());
    assert_eq!((s.id, s.game_id), (None, 0));
}

// ---- Platforms (#47) ----

use crate::platforms::Platform;

fn on(title: &str, platforms: &[&str]) -> GameListing {
    GameListing {
        platforms: platforms.iter().map(|p| (*p).to_string()).collect(),
        ..GameListing::from_title(title.to_string())
    }
}

#[test]
fn platforms_are_created_on_save_and_reused_ignoring_case() {
    let repo = new_repo();
    let mut a = on("Zelda", &["Switch", "Steam"]);
    let a_id = repo.save_game(&mut a, None).unwrap();
    let mut b = on("Hades", &["steam", "STEAM"]);
    let b_id = repo.save_game(&mut b, None).unwrap();
    assert_eq!(
        b.platforms,
        vec!["Steam"],
        "existing spelling, no duplicates"
    );

    let names: Vec<String> = repo
        .get_platforms()
        .unwrap()
        .0
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, vec!["Steam", "Switch"]);
    let games = repo.get_all_games().unwrap();
    assert_eq!(
        games[&a_id].platforms,
        vec!["Switch", "Steam"],
        "order kept"
    );
    assert_eq!(games[&b_id], b);

    // Removing a platform from a game unlinks it but keeps the platform.
    a.platforms.retain(|p| p != "Switch");
    repo.save_game(&mut a, Some(a_id)).unwrap();
    assert_eq!(
        repo.get_all_games().unwrap()[&a_id].platforms,
        vec!["Steam"]
    );
    assert_eq!(repo.get_platforms().unwrap().0.len(), 2);
}

#[test]
fn renaming_and_deleting_platforms() {
    let repo = new_repo();
    let id = repo.save_game(&mut on("Zelda", &["Switch"]), None).unwrap();
    repo.add_platform("Steam").unwrap();
    assert!(
        repo.add_platform("steam").is_err(),
        "names are unique ignoring case"
    );

    let switch = repo
        .get_platforms()
        .unwrap()
        .find("switch")
        .unwrap()
        .clone();
    assert!(switch.launchable, "new platforms default to launchable");
    let renamed = Platform {
        name: "Switch 2".to_string(),
        launchable: false,
        ..switch.clone()
    };
    repo.update_platform(&renamed).unwrap();
    assert_eq!(
        repo.get_all_games().unwrap()[&id].platforms,
        vec!["Switch 2"]
    );
    assert!(
        !repo
            .get_platforms()
            .unwrap()
            .find("Switch 2")
            .unwrap()
            .launchable
    );
    assert!(
        repo.update_platform(&Platform {
            name: "STEAM".to_string(),
            ..renamed.clone()
        })
        .is_err(),
        "can't rename onto another platform"
    );

    repo.remove_platform(switch.id).unwrap();
    let games = repo.get_all_games().unwrap();
    assert!(games[&id].platforms.is_empty(), "the game stays, unlinked");
}

#[test]
fn deleting_a_game_unlinks_its_platforms() {
    let repo = new_repo();
    let id = repo.save_game(&mut on("Zelda", &["Switch"]), None).unwrap();
    repo.remove_game(id).unwrap();
    let links: i64 = repo
        .conn
        .query_row("SELECT COUNT(*) FROM game_platforms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(links, 0);
}

#[test]
fn a_tag_can_become_a_platform() {
    let repo = new_repo();
    let mut a = GameListing::from_title("Zelda".to_string());
    a.metadata
        .push(GameMetadata::Tag(None, "Switch".to_string()));
    a.metadata
        .push(GameMetadata::Tag(None, "adventure".to_string()));
    let a_id = repo.save_game(&mut a, None).unwrap();
    let mut b = on("Mario", &["Switch"]);
    b.metadata
        .push(GameMetadata::Tag(None, " switch ".to_string()));
    let b_id = repo.save_game(&mut b, None).unwrap();
    let c_id = repo.save_game(&mut on("Hades", &[]), None).unwrap();

    assert_eq!(repo.tag_to_platform("switch", "Switch").unwrap(), 2);
    let games = repo.get_all_games().unwrap();
    assert_eq!(games[&a_id].platforms, vec!["Switch"]);
    assert_eq!(games[&a_id].tags().collect::<Vec<_>>(), vec!["adventure"]);
    assert_eq!(
        games[&b_id].platforms,
        vec!["Switch"],
        "already on it: not duplicated"
    );
    assert_eq!(games[&b_id].tags().count(), 0);
    assert!(games[&c_id].platforms.is_empty());
}

#[test]
fn version_2_database_upgrades_to_platforms() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let repo = GTRepository::init_repo(conn).unwrap();
        repo.save_game(&mut GameListing::from_title("Celeste".to_string()), None)
            .unwrap();
        // Pretend it was written by the version-2 build.
        repo.conn
            .execute_batch(
                "DROP TABLE achievements; DROP TABLE game_platforms; DROP TABLE platforms;
                 ALTER TABLE sessions DROP COLUMN start_time; ALTER TABLE timers DROP COLUMN alarm_minutes;
                 PRAGMA user_version = 2;",
            )
            .unwrap();
    }
    let repo = GTRepository::open(&path).unwrap();
    assert_eq!(schema_version(&repo.conn).unwrap(), SCHEMA_VERSION);
    let id = *repo.get_all_games().unwrap().keys().next().unwrap();
    repo.save_game(&mut on("Celeste", &["Steam"]), Some(id))
        .unwrap();
    assert_eq!(repo.get_all_games().unwrap()[&id].platforms, vec!["Steam"]);
    assert!(backup_path(&path, 2).exists());
}

#[test]
fn version_3_database_upgrades_to_start_times() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games.db");
    let game_id;
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let repo = GTRepository::init_repo(conn).unwrap();
        game_id = repo
            .save_game(&mut GameListing::from_title("Celeste".to_string()), None)
            .unwrap();
        // Pretend it was written by the version-3 build, with one session.
        repo.conn
            .execute_batch(
                "DROP TABLE achievements; ALTER TABLE sessions DROP COLUMN start_time; ALTER TABLE timers DROP COLUMN alarm_minutes;
                 PRAGMA user_version = 3;",
            )
            .unwrap();
        repo.conn
            .execute(
                "INSERT INTO sessions (game_id, played_on, minutes, logged_at)
                 VALUES (?1, '2026-12-01', 30, 0)",
                (game_id,),
            )
            .unwrap();
    }
    let repo = GTRepository::open(&path).unwrap();
    assert_eq!(schema_version(&repo.conn).unwrap(), SCHEMA_VERSION);
    let old = &repo.get_all_sessions().unwrap()[&game_id][0];
    assert_eq!((old.played_on, old.start_time), (date(2026, 12, 1), None));
    assert!(backup_path(&path, 3).exists());
}

#[test]
fn version_4_database_upgrades_to_timer_alarms() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games.db");
    let game_id;
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let repo = GTRepository::init_repo(conn).unwrap();
        game_id = repo
            .save_game(&mut GameListing::from_title("Celeste".to_string()), None)
            .unwrap();
        // Pretend it was written by the version-4 build, with a running timer.
        repo.conn
            .execute_batch("DROP TABLE achievements; ALTER TABLE timers DROP COLUMN alarm_minutes; PRAGMA user_version = 4;")
            .unwrap();
        repo.conn
            .execute(
                "INSERT INTO timers (game_id, started_at) VALUES (?1, 1000)",
                (game_id,),
            )
            .unwrap();
    }
    let repo = GTRepository::open(&path).unwrap();
    assert_eq!(schema_version(&repo.conn).unwrap(), SCHEMA_VERSION);
    let started = Timestamp::from_second(1_000).unwrap();
    assert_eq!(
        repo.get_timers().unwrap()[&game_id],
        Timer::new(started, None)
    );
    assert!(backup_path(&path, 4).exists());
}

#[test]
fn session_start_times_round_trip() {
    let repo = new_repo();
    let id = repo
        .save_game(&mut GameListing::from_title("Hades".to_string()), None)
        .unwrap();
    let mut morning = session(id, 20);
    morning.start_time = Some(jiff::civil::time(9, 5, 0, 0));
    let mut evening = session(id, 20);
    evening.start_time = Some(jiff::civil::time(21, 40, 0, 0));
    let mut untimed = session(id, 20);
    for s in [&mut morning, &mut evening, &mut untimed] {
        repo.log_session(s, None, false).unwrap();
    }
    let stored: Vec<Option<String>> = repo
        .conn
        .prepare("SELECT start_time FROM sessions ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        stored,
        vec![Some("09:05".to_string()), Some("21:40".to_string()), None]
    );
    assert_eq!(
        repo.get_all_sessions().unwrap()[&id],
        vec![evening.clone(), morning.clone(), untimed.clone()],
        "same day: latest start first, untimed last"
    );

    // Editing can clear a start time.
    evening.start_time = None;
    repo.log_session(&mut evening, None, false).unwrap();
    let loaded = repo.get_all_sessions().unwrap();
    let reloaded = loaded[&id].iter().find(|s| s.id == evening.id).unwrap();
    assert_eq!(reloaded.start_time, None);
}

#[test]
fn failed_save_keeps_new_platforms_out() {
    let repo = new_repo();
    repo.conn
        .execute_batch(
            "CREATE TRIGGER no_bad BEFORE INSERT ON metadata WHEN NEW.value = 'bad'
             BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
        )
        .unwrap();
    let mut game = on("G", &["Brand new"]);
    game.metadata
        .push(GameMetadata::Tag(None, "bad".to_string()));
    assert!(repo.save_game(&mut game, None).is_err());
    assert!(repo.get_platforms().unwrap().0.is_empty());
    assert!(repo.get_all_games().unwrap().is_empty());
}

// ---- Play statuses (#41) ----

#[test]
fn play_status_is_saved_changed_and_cleared() {
    use crate::play_status::{PlayStatus, StatusEntry};
    use jiff::civil::date;
    let repo = new_repo();
    let mut game = GameListing::from_title("Hades".to_string());
    game.set_status(Some(PlayStatus::Playing), date(2026, 12, 1));
    let id = repo.save_game(&mut game, None).unwrap();
    let loaded = &repo.get_all_games().unwrap()[&id];
    assert_eq!(
        loaded.status(),
        Some(StatusEntry {
            status: PlayStatus::Playing,
            since: Some(date(2026, 12, 1))
        })
    );

    // Changing it updates the same row rather than adding a second status.
    let mut game = loaded.clone();
    game.set_status(Some(PlayStatus::Completed), date(2026, 12, 12));
    repo.save_game(&mut game, Some(id)).unwrap();
    let loaded = &repo.get_all_games().unwrap()[&id];
    assert_eq!(
        loaded.status().map(|s| (s.status, s.since)),
        Some((PlayStatus::Completed, Some(date(2026, 12, 12))))
    );
    assert_eq!(loaded.metadata.len(), 1);

    let mut game = loaded.clone();
    game.set_status(None, date(2026, 12, 12));
    repo.save_game(&mut game, Some(id)).unwrap();
    assert!(repo.get_all_games().unwrap()[&id].metadata.is_empty());
}

// ---- Achievements ----

#[test]
fn personal_achievements_round_trip_and_cascade() {
    use crate::achievements::Achievement;
    use jiff::civil::date;
    let repo = new_repo();
    let id = repo
        .save_game(&mut GameListing::from_title("Mario Kart".to_string()), None)
        .unwrap();
    let mut goal = Achievement::personal(id, "  Under 1:50 on Rainbow Road ".to_string());
    goal.category = "Time trial".to_string();
    repo.save_achievement(&mut goal).unwrap();
    assert!(goal.id.is_some());

    goal.unlocked_on = Some(date(2026, 12, 16));
    repo.save_achievement(&mut goal).unwrap();
    let loaded = &repo.get_all_achievements().unwrap()[&id];
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        loaded[0].title, "Under 1:50 on Rainbow Road",
        "trimmed when saved"
    );
    assert_eq!(loaded[0].unlocked_on, Some(date(2026, 12, 16)));

    // A blank title is rejected by the database.
    assert!(
        repo.save_achievement(&mut Achievement::personal(id, "  ".to_string()))
            .is_err()
    );

    repo.remove_game(id).unwrap();
    assert!(
        repo.get_all_achievements().unwrap().is_empty(),
        "deleted with the game"
    );
}

#[test]
fn steam_sync_adds_updates_and_keeps_unlock_dates() {
    use crate::achievements::{Achievement, AchievementSource, SteamAchievement, steam_rows};
    let repo = new_repo();
    let id = repo
        .save_game(&mut GameListing::from_title("Portal".to_string()), None)
        .unwrap();
    let mut personal = Achievement::personal(id, "Speedrun".to_string());
    repo.save_achievement(&mut personal).unwrap();

    let steam = |title: &str, unlocked_at: Option<i64>| SteamAchievement {
        api_name: "ACH_A".to_string(),
        title: title.to_string(),
        description: String::new(),
        unlocked_at,
    };
    let first = [steam("First", None)];
    assert_eq!(
        repo.sync_steam_achievements(&[(id, steam_rows(id, &first))])
            .unwrap(),
        (1, 0)
    );
    // Same again: nothing new.
    assert_eq!(
        repo.sync_steam_achievements(&[(id, steam_rows(id, &first))])
            .unwrap(),
        (0, 0)
    );

    let unlocked = [steam("Renamed", Some(1_700_000_000))];
    assert_eq!(
        repo.sync_steam_achievements(&[(id, steam_rows(id, &unlocked))])
            .unwrap(),
        (0, 1)
    );
    let all = &repo.get_all_achievements().unwrap()[&id];
    assert_eq!(
        all.len(),
        2,
        "personal goal untouched, Steam row updated in place"
    );
    let row = all
        .iter()
        .find(|a| a.source == AchievementSource::Steam)
        .unwrap();
    assert_eq!(row.title, "Renamed");
    let day = row.unlocked_on.unwrap();

    // A later check with a different time keeps the stored date.
    let later = [steam("Renamed", Some(1_800_000_000))];
    assert_eq!(
        repo.sync_steam_achievements(&[(id, steam_rows(id, &later))])
            .unwrap(),
        (0, 0)
    );
    let all = &repo.get_all_achievements().unwrap()[&id];
    assert_eq!(
        all.iter()
            .find(|a| a.source == AchievementSource::Steam)
            .unwrap()
            .unlocked_on,
        Some(day)
    );
}

#[test]
fn version_5_database_upgrades_to_achievements() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let repo = GTRepository::init_repo(conn).unwrap();
        repo.save_game(&mut GameListing::from_title("Celeste".to_string()), None)
            .unwrap();
        repo.conn
            .execute_batch("DROP TABLE achievements; PRAGMA user_version = 5;")
            .unwrap();
    }
    let repo = GTRepository::open(&path).unwrap();
    assert_eq!(schema_version(&repo.conn).unwrap(), SCHEMA_VERSION);
    assert!(repo.get_all_achievements().unwrap().is_empty());
    assert!(backup_path(&path, 5).exists());
}
