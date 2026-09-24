use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions::default();

    eframe::run_native(
        "Game Tracker", 
        options, 
        Box::new(|_cc| Ok(Box::new(GameTrackerApp::default()))))
}


#[derive(Default)]
struct GameTrackerApp{
    // game list
    game_list:Vec<String>,
    // filter expression
    ui_info:UIInfo
}

#[derive(Default)]
struct UIInfo{
    new_game_text:String
}

impl eframe::App for GameTrackerApp{
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame){
        egui::CentralPanel::default().show( ui, |ui|{
            ui.text_edit_singleline(&mut self.ui_info.new_game_text);
            if ui.button("Add Game").clicked() && self.ui_info.new_game_text.len()>0 {
                self.game_list.push(self.ui_info.new_game_text.clone());
                self.ui_info.new_game_text = "".into();
            }
            for game in &self.game_list{
                ui.label(game);
            }
        });
    }
}

