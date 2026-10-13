#[test]
fn saved_game_can_be_retrieved() {
    let mut db = open_test_database();

    let game = Game {
        title: "Xenoblade Chronicles 2".to_string(),
        // Other required fields...
    };

    save_game(&mut db, &game).unwrap();

    let loaded = get_game(&db, game.id).unwrap();

    assert_eq!(loaded.title, game.title);
}

#[test]
fn save_multiple_games(){
    todo!();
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