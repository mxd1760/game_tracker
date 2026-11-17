//! Integration tests for the game tracker application

use std::collections::HashMap;

use crate::{
    game_listing::{GameId, GameListing, GameMetadata, MetaId, WebLink},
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
    let id = repo.save_game(&game, None).unwrap();
    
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
    let id1 = repo.save_game(&game1, None).unwrap();
    let id2 = repo.save_game(&game2, None).unwrap();
    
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
    let id = repo.save_game(&game, None).unwrap();
    
    // Modify the game
    let mut updated_game = game;
    updated_game.title = "Updated Game".to_string();
    updated_game.metadata.push(GameMetadata::TimePlayed(None, 200));
    
    // Update the game with same ID
    let updated_id = repo.save_game(&updated_game, Some(id)).unwrap();
    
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
    let id = repo.save_game(&game, None).unwrap();
    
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