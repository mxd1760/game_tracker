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
    game_list:Vec<GameListing>,
    // filter expression
    ui_info:UIInfo
}

#[derive(Default)]
struct UIInfo{
    title_text:String,
    platform_text:String,
}

#[derive(Default)]
struct GameListing{
    title:String,
    platform:String,
    launch_command:Option<String>,
    personal_rating:u8,
    time_played: u128,
    tags:Vec<String>
}

impl GameListing{
    fn from_title_and_platform(title:String,platform:String)->Self{
        Self{title,platform,..Default::default()}
    }

    fn draw_as_list_item(&self,ui:&mut egui::Ui){
        // ui.label(format!("{:20} | {:10} | {:3} | {:5}",self.title,self.platform,self.personal_rating,self.time_played));
        ui.label(self.title.clone());
        ui.label(self.platform.clone());
        ui.label(format!("{}",self.personal_rating));
        ui.label(format!("{}",self.time_played));
        ui.end_row();
    }
}

const PLATFORM_OPTIONS:[&'static str; 5]  = [
    "Steam",
    "PC exe",
    "Switch 2",
    "Dolphin",
    "Other"
];

impl eframe::App for GameTrackerApp{
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame){
        egui::CentralPanel::default().show( ui, |ui|{
            input_field_string(ui,"Title",&mut self.ui_info.title_text);
            input_field_select(ui,"Platform",&PLATFORM_OPTIONS,&mut self.ui_info.platform_text);
            if ui.button("Add Game").clicked() && self.ui_info.title_text.len()>0 && self.ui_info.platform_text.len()>0 {
                let game = GameListing::from_title_and_platform(self.ui_info.title_text.clone(), self.ui_info.platform_text.clone());
                self.game_list.push(game);
                self.ui_info.title_text = "".into();
                self.ui_info.platform_text = "".into();
            }
            egui::Grid::new("games").show(ui,|ui|{
                ui.label("Game Title");
                ui.label("Platform");
                ui.label("Rating");
                ui.label("Playtime");
                ui.end_row();
                ui.label(format!("{:=<20}",""));
                ui.label(format!("{:=<10}",""));
                ui.label(format!("{:=<8}",""));
                ui.label(format!("{:=<8}",""));
                ui.end_row();
                for game in &self.game_list{
                    game.draw_as_list_item(ui);
                }

            });
            // ui.label(format!("{:20} | {:10} | {:3} | {:5}","Game Title","Platform","Rating","Playtime"));
            // ui.label(format!("{:=<13} | {:=<8} | {:=<5} | {:=<7}","","","",""));
            // for game in &self.game_list{
            //     game.draw_as_list_item(ui);
            // }
        });
    }
}

fn input_field_string(ui:&mut egui::Ui,label:&str,edit_text:&mut String){
    ui.horizontal(|ui|{
        ui.label(label);
        ui.text_edit_singleline(edit_text);
    });
}

fn input_field_select(ui:&mut egui::Ui, label:&str, options:&[&str],edit_text:&mut String){
    ui.horizontal(|ui|{
        ui.label(label);
        egui::ComboBox::from_id_salt(label)
        .selected_text(format!("{}",edit_text))
        .show_ui(ui, |ui| {
            for i in options{
                ui.selectable_value(edit_text, i.to_string() , *i );
            }
        })
    });
}
