//! Widgets for showing and editing one game.

use eframe::egui;

use jiff::{Timestamp, civil::Date};

use crate::game_listing::{GameListing, GameMetadata, MAX_RATING, WebLink, format_playtime};
use crate::platform_view::platform_picker;
use crate::platforms::Platforms;
use crate::play_status::{PlayStatus, ShownStatus, guessed_status, shown_status};
use crate::suggest_view::name_input;

/// True if the game has this tag, ignoring case and surrounding spaces.
fn has_tag(game: &GameListing, tag: &str) -> bool {
    let tag = tag.trim().to_lowercase();
    game.tags().any(|t| t.trim().to_lowercase() == tag)
}
use crate::sessions::{
    SessionStats, Timer, format_date, format_elapsed, relative_day, total_playtime,
};

/// Something the user asked for from the details view.
pub enum DetailAction {
    Play,
    Edit,
    /// Show only games with this tag.
    FilterByTag(String),
    /// Show only games on this platform.
    FilterByPlatform(String),
    LogSession,
    /// Set the play status right away (`None` clears it).
    SetStatus(Option<PlayStatus>),
    /// Hide the game from the library list, or show it again.
    SetHidden(bool),
    /// Start the timer, with a reminder after this many minutes.
    StartTimer(Option<u32>),
    /// Stop the timer and open the log dialog with the measured time.
    StopTimer,
}

/// Session information shown alongside a game.
pub struct SessionInfo {
    pub stats: SessionStats,
    /// This game's timer, if it's running.
    pub timer: Option<Timer>,
    /// Whether the (opt-in) session timer is enabled in settings.
    pub timer_enabled: bool,
    pub today: Date,
    pub now: Timestamp,
}

pub fn show_details(
    ui: &mut egui::Ui,
    game: &GameListing,
    info: &SessionInfo,
    platforms: &Platforms,
) -> Option<DetailAction> {
    let mut action = None;
    // Console games get no Play button, unless one was set up anyway.
    let show_play = game.launch_command().is_some() || platforms.is_launchable(game);

    ui.horizontal(|ui| {
        ui.heading(&game.title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Edit").clicked() {
                action = Some(DetailAction::Edit);
            }
            if show_play {
                let play = ui.add_enabled(
                    game.launch_command().is_some(),
                    egui::Button::new(egui::RichText::new("▶ Play").strong()),
                );
                if play
                    .on_disabled_hover_text("Add a launch command in Edit to play from here")
                    .clicked()
                {
                    action = Some(DetailAction::Play);
                }
            }
            if ui
                .button(egui::RichText::new("📝 Log session").strong())
                .on_hover_text("Record some time you spent playing this game")
                .clicked()
            {
                action = Some(DetailAction::LogSession);
            }
        });
    });

    // The timer is opt-in, but a running one is always shown so it can be stopped.
    if let Some(timer) = info.timer {
        ui.horizontal(|ui| {
            ui.label(format!("⏱ {}", format_elapsed(timer.started, info.now)))
                .on_hover_text("Session timer running");
            if let Some(alarm) = timer.alarm_minutes {
                if timer.alarm_due(info.now) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("⏰ {} is up", format_playtime(u64::from(alarm))),
                    );
                } else {
                    ui.weak(format!("⏰ at {}", format_playtime(u64::from(alarm))))
                        .on_hover_text("You'll get a reminder when this much time has passed");
                }
            }
            if ui.button("Stop & log").clicked() {
                action = Some(DetailAction::StopTimer);
            }
        });
    } else if info.timer_enabled {
        ui.menu_button("⏱ Start timer", |ui| {
            ui.weak("Remind me after…");
            for (label, alarm) in [
                ("30 min", Some(30)),
                ("1 hour", Some(60)),
                ("2 hours", Some(120)),
                ("No reminder", None),
            ] {
                if ui.button(label).clicked() {
                    action = Some(DetailAction::StartTimer(alarm));
                    ui.close();
                }
            }
            ui.separator();
            let id = ui.id().with("custom_alarm");
            let mut minutes: u32 = ui.data(|d| d.get_temp(id)).unwrap_or(45);
            ui.horizontal(|ui| {
                let (mut h, mut m) = (minutes / 60, minutes % 60);
                ui.add(egui::DragValue::new(&mut h).range(0..=12).suffix(" h"));
                ui.add(egui::DragValue::new(&mut m).range(0..=59).suffix(" m"));
                minutes = h * 60 + m;
                if ui
                    .add_enabled(minutes > 0, egui::Button::new("Start"))
                    .clicked()
                {
                    action = Some(DetailAction::StartTimer(Some(minutes)));
                    ui.close();
                }
            });
            ui.data_mut(|d| d.insert_temp(id, minutes));
        })
        .response
        .on_hover_text("Times this session so the log is filled in for you when you stop");
    }
    ui.separator();

    egui::Grid::new("game_details").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
        ui.label("Status");
        ui.horizontal(|ui| {
            let shown = shown_status(game, &info.stats);
            let text = egui::RichText::new(shown.label());
            let menu = ui.menu_button(if shown.is_guess() { text.weak().italics() } else { text }, |ui| {
                let current = game.status().map(|s| s.status);
                for status in PlayStatus::ALL {
                    if ui.selectable_label(current == Some(status), status.icon_label()).clicked() {
                        action = Some(DetailAction::SetStatus(Some(status)));
                        ui.close();
                    }
                }
                if current.is_some() {
                    ui.separator();
                    if ui.button("Clear status").clicked() {
                        action = Some(DetailAction::SetStatus(None));
                        ui.close();
                    }
                }
                if !game.is_hidden() {
                    ui.separator();
                    if ui
                        .button("🚫 Hide from library")
                        .on_hover_text("Leave it out of the list unless \"Show hidden\" is ticked. Nothing is deleted.")
                        .clicked()
                    {
                        action = Some(DetailAction::SetHidden(true));
                        ui.close();
                    }
                }
            });
            menu.response.on_hover_text(if shown.is_guess() {
                "No status set: this is a guess from the playtime. Click to set one."
            } else {
                "Click to change"
            });
            if let ShownStatus::Set(entry) = shown
                && let Some(since) = entry.since
            {
                ui.weak(format!("since {}", short_date(since)))
                    .on_hover_text(relative_day(since, info.today));
            }
        });
        ui.end_row();

        if game.is_hidden() {
            ui.label("Library");
            ui.horizontal(|ui| {
                ui.weak("Hidden from the list");
                if ui.small_button("👁 Show").on_hover_text("List this game normally again").clicked() {
                    action = Some(DetailAction::SetHidden(false));
                }
            });
            ui.end_row();
        }

        ui.label("Platforms");
        if game.platforms.is_empty() {
            ui.weak("—");
        } else {
            ui.horizontal_wrapped(|ui| {
                for name in &game.platforms {
                    if ui.small_button(name).on_hover_text("Show games on this platform").clicked() {
                        action = Some(DetailAction::FilterByPlatform(name.clone()));
                    }
                }
            });
        }
        ui.end_row();

        ui.label("Rating");
        match game.rating() {
            Some(r) => ui.label(format!("{r} / {MAX_RATING}")),
            None => ui.weak("—"),
        };
        ui.end_row();

        ui.label("Playtime");
        match total_playtime(game, &info.stats) {
            Some(total) => {
                let baseline = game.playtime_minutes().unwrap_or(0);
                let logged = info.stats.minutes;
                let label = ui.label(format_playtime(total));
                if baseline > 0 && logged > 0 {
                    label.on_hover_text(format!(
                        "{} entered earlier + {} logged",
                        format_playtime(baseline),
                        format_playtime(logged)
                    ));
                }
            }
            None => {
                ui.weak("—");
            }
        };
        ui.end_row();

        ui.label("Last played");
        match info.stats.last_played {
            Some(day) => ui
                .label(relative_day(day, info.today))
                .on_hover_text(format_date(day)),
            None => ui.weak("—"),
        };
        ui.end_row();

        if let Some(cmd) = game.launch_command() {
            ui.label("Launch");
            ui.monospace(cmd);
            ui.end_row();
        }

        if let Some(app_id) = game.steam_app_id() {
            ui.label("Steam");
            ui.hyperlink_to(format!("App {app_id}"), crate::import::steam_store_url(app_id))
                .on_hover_text("Steam app id, set by the Steam import. Opens the store page.");
            ui.end_row();
        }

        let tags: Vec<&str> = game.tags().collect();
        if !tags.is_empty() {
            ui.label("Tags");
            ui.horizontal_wrapped(|ui| {
                for tag in tags {
                    if ui.small_button(tag).on_hover_text("Show games with this tag").clicked() {
                        action = Some(DetailAction::FilterByTag(tag.to_owned()));
                    }
                }
            });
            ui.end_row();
        }
    });

    let links: Vec<&WebLink> = game
        .metadata
        .iter()
        .filter_map(|m| match m {
            GameMetadata::WebsiteLink(_, l) => Some(l),
            _ => None,
        })
        .collect();
    if !links.is_empty() {
        ui.add_space(8.0);
        ui.label("Links");
        for link in links {
            ui.hyperlink_to(&link.name, &link.url)
                .on_hover_text(&link.url);
        }
    }

    show_unreadable(ui, game);
    action
}

/// The status picker and its date. Picking a different status dates it today;
/// the date can then be changed, e.g. to when a game was really completed.
fn status_editor(ui: &mut egui::Ui, draft: &mut GameListing, info: &EditInfo) {
    let current = draft.status().map(|s| s.status);
    let unset = match guessed_status(draft, &info.stats) {
        ShownStatus::GuessedStarted => "Not set (guess: Started)",
        _ => "Not set (guess: Unplayed)",
    };
    let mut chosen = current;
    egui::ComboBox::from_id_salt("status")
        .selected_text(chosen.map_or(unset.to_owned(), PlayStatus::icon_label))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut chosen, None, unset);
            for status in PlayStatus::ALL {
                ui.selectable_value(&mut chosen, Some(status), status.icon_label());
            }
        });
    if chosen != current {
        draft.set_status(chosen, info.today);
    }

    let entry = draft.metadata.iter_mut().find_map(|m| match m {
        GameMetadata::Status(_, entry) => Some(entry),
        _ => None,
    });
    if let Some(entry) = entry {
        match &mut entry.since {
            Some(since) => {
                ui.label("since");
                ui.add(
                    egui_extras::DatePickerButton::new(since)
                        .id_salt("status_since")
                        .calendar_week(false)
                        .start_end_years(2000..=info.today.year()),
                );
                *since = (*since).min(info.today);
            }
            None => {
                if ui
                    .small_button("+ Date")
                    .on_hover_text("When the status was set")
                    .clicked()
                {
                    entry.since = Some(info.today);
                }
            }
        }
    }
}

/// e.g. "Dec 1, 2026".
fn short_date(date: Date) -> String {
    date.strftime("%b %-d, %Y").to_string()
}

fn show_unreadable(ui: &mut egui::Ui, game: &GameListing) {
    let unknown: Vec<_> = game
        .metadata
        .iter()
        .filter_map(|m| match m {
            GameMetadata::Unknown(_, t, v) => Some((t, v)),
            _ => None,
        })
        .collect();
    if !unknown.is_empty() {
        ui.add_space(8.0);
        ui.collapsing(format!("Unreadable data ({})", unknown.len()), |ui| {
            ui.weak("Kept unchanged so nothing is lost. You can remove it in Edit.");
            for (t, v) in unknown {
                ui.monospace(format!("{t}: {v}"));
            }
        });
    }
}

/// What the user chose in the edit form.
pub enum EditAction {
    Save,
    Cancel,
    Delete,
}

/// Text being typed in the edit form's "add" boxes, kept between frames.
#[derive(Default)]
pub struct EditInputs {
    pub platform: String,
    pub tag: String,
}

/// What the edit form needs to know besides the game being edited.
pub struct EditInfo<'a> {
    pub platforms: &'a Platforms,
    /// Every tag in the library, most used first, for suggestions.
    pub tags: &'a [String],
    /// The game's logged sessions, for the guessed status.
    pub stats: SessionStats,
    pub today: Date,
}

pub fn edit_form(
    ui: &mut egui::Ui,
    draft: &mut GameListing,
    info: &EditInfo,
    inputs: &mut EditInputs,
) -> Option<EditAction> {
    let (platforms, tags) = (info.platforms, info.tags);
    let mut action = None;
    let mut remove: Option<usize> = None;

    ui.horizontal(|ui| {
        ui.label("Title");
        ui.add(egui::TextEdit::singleline(&mut draft.title).desired_width(f32::INFINITY));
    });
    ui.separator();

    ui.label("Platforms").on_hover_text(
        "Where you play it: a store, a console, or \"Installed locally\". \
         A game can be on several.",
    );
    platform_picker(ui, draft, platforms, &mut inputs.platform);
    ui.add_space(8.0);
    let launchable = platforms.is_launchable(draft);

    egui::Grid::new("game_edit")
        .num_columns(3)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Status").on_hover_text(
                "Where you are with this game. Without a status, one is guessed from the playtime.",
            );
            ui.horizontal(|ui| status_editor(ui, draft, info));
            ui.end_row();

            // Single-valued fields: one row each, or an "add" button when absent.
            let mut has = (false, false, false);
            for (i, item) in draft.metadata.iter_mut().enumerate() {
                match item {
                    GameMetadata::PersonalRating(_, r) if !has.0 => {
                        has.0 = true;
                        ui.label("Rating");
                        ui.add(
                            egui::DragValue::new(r)
                                .range(0..=MAX_RATING)
                                .suffix(format!(" / {MAX_RATING}")),
                        );
                    }
                    GameMetadata::TimePlayed(_, minutes) if !has.1 => {
                        has.1 = true;
                        ui.label("Earlier playtime").on_hover_text(
                            "Time played before you started logging sessions. \
                         Logged sessions are added on top of this.",
                        );
                        ui.horizontal(|ui| {
                            let (mut h, mut m) = (*minutes / 60, *minutes % 60);
                            ui.add(egui::DragValue::new(&mut h).suffix(" h"));
                            ui.add(egui::DragValue::new(&mut m).range(0..=59).suffix(" m"));
                            *minutes = h.saturating_mul(60).saturating_add(m);
                        });
                    }
                    GameMetadata::LaunchCommand(_, cmd) if !has.2 => {
                        has.2 = true;
                        ui.label("Launch");
                        ui.add(
                            egui::TextEdit::singleline(cmd)
                                .hint_text("steam://rungameid/…, a path to the game, or a command")
                                .desired_width(320.0),
                        )
                        .on_hover_text(
                            "A URL is opened by its handler (e.g. Steam).\n\
                         A path to an .exe starts it from its own folder.\n\
                         Anything else runs as a shell command.",
                        );
                    }
                    _ => continue,
                }
                if ui.small_button("✖").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
            let (has_rating, has_playtime, has_launch) = has;
            if !(has_rating && has_playtime && (has_launch || !launchable)) {
                ui.label("");
                ui.horizontal(|ui| {
                    if !has_rating && ui.button("+ Rating").clicked() {
                        draft.metadata.push(GameMetadata::PersonalRating(None, 0));
                    }
                    if !has_playtime && ui.button("+ Earlier playtime").clicked() {
                        draft.metadata.push(GameMetadata::TimePlayed(None, 0));
                    }
                    // Hidden for console games (an existing command is still shown).
                    if !has_launch && launchable && ui.button("+ Launch command").clicked() {
                        draft
                            .metadata
                            .push(GameMetadata::LaunchCommand(None, String::new()));
                    }
                });
                ui.end_row();
            }
        });

    ui.add_space(8.0);
    ui.label("Tags");
    ui.horizontal_wrapped(|ui| {
        let mut any = false;
        for (i, item) in draft.metadata.iter().enumerate() {
            if let GameMetadata::Tag(_, tag) = item {
                any = true;
                ui.group(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(tag);
                    if ui.small_button("✖").on_hover_text("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
        }
        if !any {
            ui.weak("None yet");
        }
    });
    let available: Vec<&str> = tags
        .iter()
        .map(String::as_str)
        .filter(|t| !has_tag(draft, t))
        .collect();
    if let Some(tag) = name_input(
        ui,
        "tag_input",
        &mut inputs.tag,
        "Type a tag, e.g. platformer",
        &available,
    ) && !has_tag(draft, &tag)
    {
        draft.metadata.push(GameMetadata::Tag(None, tag));
    }

    ui.add_space(8.0);
    ui.label("Links");
    for (i, item) in draft.metadata.iter_mut().enumerate() {
        if let GameMetadata::WebsiteLink(_, link) = item {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut link.name)
                        .hint_text("Name")
                        .desired_width(120.0),
                );
                ui.add(egui::TextEdit::singleline(&mut link.url).hint_text("https://…"));
                if ui.small_button("✖").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
    }
    if ui.button("+ Link").clicked() {
        draft.metadata.push(GameMetadata::WebsiteLink(
            None,
            WebLink {
                name: String::new(),
                url: String::new(),
            },
        ));
    }

    for (i, item) in draft.metadata.iter().enumerate() {
        if let GameMetadata::Unknown(_, t, v) = item {
            ui.horizontal(|ui| {
                ui.weak(format!("Unreadable {t}: {v}"));
                if ui.small_button("✖").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
    }

    if let Some(i) = remove {
        draft.metadata.remove(i);
    }

    ui.add_space(12.0);
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            action = Some(EditAction::Save);
        }
        if ui.button("Cancel").clicked() {
            action = Some(EditAction::Cancel);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Delete game…").clicked() {
                action = Some(EditAction::Delete);
            }
        });
    });
    action
}
