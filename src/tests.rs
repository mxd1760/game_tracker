use rusqlite::Connection;

use crate::{GameListing, GameTrackerApp};



#[test]
fn saved_game_can_be_retrieved() {
    const DB_STR:&str = "test_dbs/sgcbr.db";
    let db = Connection::open(DB_STR).unwrap();
    GameTrackerApp::format_db(&db);

    let game = GameListing::from_title_and_platform("Super Mario 64".into(),"N64".into());

    game.add_to_db(&db,None).unwrap();

    let loaded = GameListing::load_from_db_by_title(&db,"Super Mario 64").unwrap();

    assert_eq!(loaded, game);
}

#[test]
fn save_multiple_games(){
    const DB_STR:&str = "test_dbs/smg.db";
    let db = Connection::open(DB_STR).unwrap();

    let game = GameListing::from_title_and_platform("Super Mario 64".into(),"N64".into());
    let game2 = GameListing::from_title_and_platform("Overwatch".into(),"PC".into());

    let mut game_app = GameTrackerApp::with_db(db);

    game_app.games.insert(1, game);
    game_app.games.insert(2, game2);

    game_app.save_all_games().unwrap();
    
    let db2 = Connection::open(DB_STR).unwrap();

    let loaded_game_app = GameTrackerApp::with_db(db2);
    
    assert_eq!(game_app.games, loaded_game_app.games);
}

#[test]
fn update_a_game(){
    todo!();
}

#[test]
fn delete_a_game(){
    todo!();
}

#[test]
fn verify_db_integrity_after_connection_closed(){
    todo!();
}