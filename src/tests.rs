//! Integration tests for the game tracker application

use std::collections::HashMap;

use crate::{
    game_listing::{GameId, GameListing, GameMetadata, MetaId, TAG, WebLink},
    gt_repository::GTRepository,
};

#[test]
fn test_database_operations() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db);
    
    // Create a game
    let mut game = GameListing::from_title_and_platform("Test Game".to_string());
    game.metadata.push(GameMetadata::Tag(None, "test".to_string()));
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
    let repo = GTRepository::init_repo(db);
    
    // Create multiple games
    let mut game1 = GameListing::from_title_and_platform("Game 1".to_string());
    game1.metadata.push(GameMetadata::Tag(None, "tag1".to_string()));
    
    let mut game2 = GameListing::from_title_and_platform("Game 2".to_string());
    game2.metadata.push(GameMetadata::Tag(None, "tag2".to_string()));
    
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
    let repo = GTRepository::init_repo(db);
    
    // Create a game
    let mut game = GameListing::from_title_and_platform("Original Game".to_string());
    game.metadata.push(GameMetadata::Tag(None, "original".to_string()));
    
    // Save the game
    let id = repo.save_game(&mut game, None).unwrap();
    
    // Modify the game
    let mut updated_game = game;
    updated_game.title = "Updated Game".to_string();
    updated_game.metadata.push(GameMetadata::TimePlayed(None, 200));
    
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
    let repo = GTRepository::init_repo(db);
    
    // Create a game
    let mut game = GameListing::from_title_and_platform("Test Game".to_string());
    game.metadata.push(GameMetadata::Tag(None, "test".to_string()));
    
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
    let repo = GTRepository::init_repo(db);
    
    // Verify that tables are created correctly
    let games_table_exists = repo.conn.query_row(
        "SELECT name FROM sqlite_master WHERE type='table' AND name='games'",
        [],
        |_| Ok(())
    ).is_ok();
    
    let metadata_table_exists = repo.conn.query_row(
        "SELECT name FROM sqlite_master WHERE type='table' AND name='metadata'",
        [],
        |_| Ok(())
    ).is_ok();
    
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
        .query_row("SELECT COUNT(*) FROM games WHERE id = ?1", [id], |row| row.get(0))
        .unwrap()
}

#[test]
fn cannot_duplicate_game_id() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db);

    // Two new games always receive distinct ids
    let id = repo
        .save_game(&mut GameListing::from_title_and_platform("Original".to_string()), None)
        .unwrap();
    let other_id = repo
        .save_game(&mut GameListing::from_title_and_platform("Other".to_string()), None)
        .unwrap();
    assert_ne!(id, other_id);

    // The schema rejects a second row with an existing id
    let result = repo.conn.execute(
        "INSERT INTO games (id, title) VALUES (?1, ?2)",
        (id, "Duplicate"),
    );
    assert!(is_constraint_violation(&result.unwrap_err()));

    // Saving through the repository with an existing id overwrites instead of duplicating
    let mut replacement = GameListing::from_title_and_platform("Replacement".to_string());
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
    let repo = GTRepository::init_repo(db);

    // Save one game (with metadata) that must survive the delete
    let mut game = GameListing::from_title_and_platform("Keep Me".to_string());
    game.metadata.push(GameMetadata::Tag(None, "keep".to_string()));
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
    let repo = GTRepository::init_repo(db);

    // Saving with an id that does not exist yet...
    let missing_id: GameId = 42;
    assert_eq!(count_games_with_id(&repo, missing_id), 0);

    let mut game = GameListing::from_title_and_platform("Brand New".to_string());
    game.metadata.push(GameMetadata::Tag(None, "new".to_string()));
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
    let repo = GTRepository::init_repo(db);

    // A NULL title violates `title TEXT NOT NULL`
    let result = repo
        .conn
        .execute("INSERT INTO games (title) VALUES (NULL)", []);
    assert!(is_constraint_violation(&result.unwrap_err()));

    // Metadata for a game that does not exist violates the foreign key.
    // Note: init_repo never runs `PRAGMA foreign_keys = ON`; enforcement comes from
    // rusqlite's "bundled" SQLite, which is compiled with SQLITE_DEFAULT_FOREIGN_KEYS=1.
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
    let repo = GTRepository::init_repo(db);

    // Save a game with metadata
    let mut game = GameListing::from_title_and_platform("Doomed".to_string());
    game.metadata.push(GameMetadata::Tag(None, "a".to_string()));
    game.metadata.push(GameMetadata::TimePlayed(None, 5));
    let id = repo.save_game(&mut game, None).unwrap();

    // Delete the game
    repo.remove_game(id).unwrap();

    // Its metadata rows are removed by ON DELETE CASCADE (checked in SQL,
    // because get_all_games never shows metadata for a missing game)
    let orphans: i64 = repo
        .conn
        .query_row("SELECT COUNT(*) FROM metadata WHERE game_id = ?1", [id], |row| row.get(0))
        .unwrap();
    assert_eq!(orphans, 0);
}

#[test]
fn metadata_round_trip() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db);

    // One item of every metadata variant
    let mut game = GameListing::from_title_and_platform("Everything".to_string());
    game.metadata.push(GameMetadata::Tag(None, "rpg".to_string()));
    game.metadata.push(GameMetadata::LaunchCommand(None, "run --fast".to_string()));
    game.metadata.push(GameMetadata::PersonalRating(None, 9));
    game.metadata.push(GameMetadata::TimePlayed(None, u64::MAX));
    game.metadata.push(GameMetadata::WebsiteLink(
        None,
        WebLink { name: "Home".to_string(), url: "https://example.com/?a=\"b\"".to_string() },
    ));
    let id = repo.save_game(&mut game, None).unwrap();

    // save_game wrote ids back, so the in-memory listing should equal what is loaded.
    // Row order is not guaranteed without ORDER BY, so compare as sets.
    let games = repo.get_all_games().unwrap();
    let loaded = &games[&id];
    assert_eq!(loaded.title, game.title);
    assert_eq!(loaded.metadata.len(), game.metadata.len());
    for item in &game.metadata {
        assert!(loaded.metadata.contains(item), "missing after reload: {item:?}");
    }
}

#[test]
fn remove_metadata_only_affects_owner() {
    // Create an in-memory database for testing
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let repo = GTRepository::init_repo(db);

    // Two games with one tag each
    let mut game_a = GameListing::from_title_and_platform("A".to_string());
    game_a.metadata.push(GameMetadata::Tag(None, "a".to_string()));
    let id_a = repo.save_game(&mut game_a, None).unwrap();

    let mut game_b = GameListing::from_title_and_platform("B".to_string());
    game_b.metadata.push(GameMetadata::Tag(None, "b".to_string()));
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