//! Widgets for logging play sessions and showing a game's session history.

use eframe::egui;
use jiff::civil::{Date, DateTime, Time};

use crate::game_listing::{GameId, MAX_RATING, format_playtime};
use crate::platform_view::append_suggestions;
use crate::platforms::Platforms;
use crate::sessions::{
    Gap, GapAnswer, LogTiming, MAX_ENJOYMENT, Session, SessionId, SessionSource, format_date,
    format_time, relative_day,
};

/// Timed sessions longer than this get a "did you forget to stop it?" hint.
const LONG_SESSION_MINUTES: u32 = 6 * 60;

/// The state of the "Log session" dialog.
pub struct LogForm {
    pub session: Session,
    /// The game's title, for the dialog heading. Empty until a game is picked.
    pub title: String,
    /// The optional "while you're here" question, and the answer so far.
    pub gap: Option<GapAnswer>,
    /// Set when the dialog was opened by stopping a timer: the measured minutes.
    /// The game's timer is cleared when the session is saved.
    pub timed_minutes: Option<u32>,
    /// Present when the dialog was opened from the general "Log session" button
    /// and the user chooses the game (or names a new one) in the dialog itself.
    pub picker: Option<GamePicker>,
    /// Puts the keyboard focus in the first field once, when the dialog opens.
    pub focus_pending: bool,
    /// While true, the start is worked out from the clock on every frame, as
    /// `timing` says. Turned off as soon as the user changes the date or start
    /// time. Only for new, untimed sessions.
    pub start_follows_now: bool,
    /// Whether a new session is being logged as it starts or after it ended.
    /// Only offered (and only matters) for new, untimed sessions.
    pub timing: Option<LogTiming>,
}

/// The game chooser at the top of the general "Log session" dialog.
#[derive(Default)]
pub struct GamePicker {
    pub query: String,
    pub choice: Option<PickedGame>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PickedGame {
    Existing(GameId),
    /// A title that isn't in the library yet. It's added when the session is saved.
    New(String),
}

/// What the picker offers, worked out by the caller from the library.
pub struct PickerOptions {
    /// e.g. "Suggested" or "Matches".
    pub heading: &'static str,
    pub games: Vec<(GameId, String)>,
    /// The typed title, when no game has it yet.
    pub offer_new: Option<String>,
}

impl LogForm {
    pub fn new(session: Session, title: String) -> Self {
        Self {
            session,
            title,
            gap: None,
            timed_minutes: None,
            picker: None,
            focus_pending: true,
            start_follows_now: false,
            timing: None,
        }
    }

    /// A form for a new session that is starting or has just ended, as
    /// `timing` says: its start follows the clock until the user sets the date
    /// or time.
    pub fn around_now(session: Session, title: String, timing: LogTiming) -> Self {
        Self {
            start_follows_now: true,
            timing: Some(timing),
            ..Self::new(session, title)
        }
    }

    /// Why the dialog can't be saved yet, if anything. `now` is the local time.
    pub fn problem(&self, now: DateTime) -> Option<&'static str> {
        if self.picker.as_ref().is_some_and(|p| p.choice.is_none()) {
            return Some("Choose a game, or type a new title.");
        }
        self.finished_session().problem(now)
    }

    /// The session as it should be saved: tidied, and marked as manual if a
    /// timed duration was changed by hand.
    pub fn finished_session(&self) -> Session {
        let mut session = self.session.clone();
        session.tidy();
        if let Some(timed) = self.timed_minutes {
            session.source = if timed == session.minutes {
                SessionSource::Timer
            } else {
                SessionSource::Manual
            };
        }
        session
    }
}

pub enum LogAction {
    Save,
    Cancel,
    /// Throw away the running timer without logging anything.
    DiscardTimer,
    /// The user chose a game in the picker (the caller fills in the details).
    Pick(PickedGame),
    /// Time the session with the timer instead of logging it now, with an
    /// alarm after the planned minutes (none if 0).
    StartTimer,
}

/// Shows the log dialog as a modal. `now` (local time) bounds the date picker
/// and is the assumed start or end of a new session. `options` is needed while
/// the picker is open (it has no choice yet). `platforms` are offered when the
/// dialog asks where the game is played. `timer_enabled` offers timing a
/// session that is starting now.
pub fn log_dialog(
    ctx: &egui::Context,
    form: &mut LogForm,
    now: DateTime,
    options: Option<&PickerOptions>,
    platforms: &Platforms,
    timer_enabled: bool,
) -> Option<LogAction> {
    let mut action = None;
    let today = now.date();
    let editing = form.session.id.is_some();
    if let (true, Some(timing)) = (form.start_follows_now, form.timing) {
        form.session.set_start_relative_to(now, timing);
    }
    let modal = egui::Modal::new(egui::Id::new("log_session")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.heading(if editing { "Edit session" } else { "Log session" });
        match &mut form.picker {
            Some(picker) => {
                if picker.choice.is_some() {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&form.title).strong());
                        if matches!(picker.choice, Some(PickedGame::New(_))) {
                            ui.weak("(new game)");
                        }
                        if ui.small_button("Change").clicked() {
                            picker.choice = None;
                            form.focus_pending = true;
                        }
                    });
                } else if let Some(options) = options {
                    let focus = std::mem::take(&mut form.focus_pending);
                    if let Some(picked) = game_picker(ui, picker, options, focus) {
                        action = Some(LogAction::Pick(picked));
                    }
                }
            }
            None => {
                ui.label(egui::RichText::new(&form.title).strong());
            }
        }
        ui.add_space(6.0);

        egui::Grid::new("log_form").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            if let Some(timing) = &mut form.timing {
                ui.label("Logging");
                ui.horizontal(|ui| {
                    for (choice, label, hover) in [
                        (
                            LogTiming::StartingNow,
                            "Starting now",
                            "You're about to play: it starts now and the time played is your plan",
                        ),
                        (
                            LogTiming::JustFinished,
                            "Just finished",
                            "You just stopped playing: it started \"time played\" ago",
                        ),
                    ] {
                        if ui.selectable_label(*timing == choice, label).on_hover_text(hover).clicked() {
                            *timing = choice;
                            form.start_follows_now = true;
                            form.session.set_start_relative_to(now, choice);
                        }
                    }
                });
                ui.end_row();
            }

            ui.label("Played on");
            ui.horizontal(|ui| {
                let picked = ui.add(
                    egui_extras::DatePickerButton::new(&mut form.session.played_on)
                        .id_salt("played_on")
                        .calendar_week(false)
                        .start_end_years(2000..=today.year()),
                );
                if picked.changed() {
                    form.start_follows_now = false;
                }
                ui.weak(relative_day(form.session.played_on, today));
            });
            ui.end_row();

            ui.label("Started at");
            ui.horizontal(|ui| {
                if start_time_input(ui, &mut form.session, now) {
                    form.start_follows_now = false;
                }
                match (form.start_follows_now, form.timing) {
                    (true, Some(LogTiming::JustFinished)) => {
                        ui.weak("(ending now)").on_hover_text(
                            "Worked out from the time played, as if you just stopped. \
                             Change it if you finished earlier.",
                        );
                    }
                    (true, Some(LogTiming::StartingNow)) => {
                        ui.weak("(now)").on_hover_text("Change it if you started earlier.");
                    }
                    _ => {}
                }
            });
            ui.end_row();

            ui.label("Time played");
            ui.horizontal(|ui| {
                let minutes = &mut form.session.minutes;
                let (mut h, mut m) = (*minutes / 60, *minutes % 60);
                let h_edit = ui.add(egui::DragValue::new(&mut h).range(0..=48).suffix(" h"));
                ui.add(egui::DragValue::new(&mut m).range(0..=59).suffix(" m"));
                *minutes = h * 60 + m;
                // Focus once (not every frame, which would steal it from the note).
                if std::mem::take(&mut form.focus_pending) && !editing && form.timed_minutes.is_none() {
                    h_edit.request_focus();
                }
                for (label, preset) in [("30m", 30), ("1h", 60), ("2h", 120)] {
                    if ui.small_button(label).clicked() {
                        *minutes = preset;
                    }
                }
            });
            ui.end_row();
            if form.timed_minutes.is_some_and(|t| t >= LONG_SESSION_MINUTES)
                && form.session.minutes >= LONG_SESSION_MINUTES
            {
                ui.label("");
                ui.weak("That's a long one. Adjust it if the timer was left running.");
                ui.end_row();
            }

            ui.label("Enjoyment");
            score_picker(ui, &mut form.session.enjoyment, MAX_ENJOYMENT)
                .on_hover_text("How did this session feel? Optional. Click again to clear.");
            ui.end_row();

            ui.label("Note");
            ui.add(
                egui::TextEdit::multiline(&mut form.session.note)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Optional: what happened, where you left off…"),
            );
            ui.end_row();
        });

        if let Some(answer) = &mut form.gap {
            ui.add_space(6.0);
            ui.separator();
            ui.weak("While you're here (optional):");
            gap_question(ui, answer, platforms);
        }

        ui.add_space(8.0);
        let starting_now = form.timing == Some(LogTiming::StartingNow);
        if starting_now && !timer_enabled {
            ui.weak("Tip: turn on the session timer in ⚙ Settings to get a reminder when your time is up.");
        }
        let problem = form.problem(now);
        if let Some(problem) = problem {
            ui.weak(problem);
        }
        ui.horizontal(|ui| {
            if starting_now && timer_enabled {
                let new_game = form.picker.as_ref().is_some_and(|p| !matches!(p.choice, Some(PickedGame::Existing(_))));
                let alarm = match form.session.minutes {
                    0 => "No reminder: set the time played to get one.".to_owned(),
                    m => format!("Reminds you after {}.", format_playtime(u64::from(m))),
                };
                let timer = ui
                    .add_enabled(!new_game, egui::Button::new(egui::RichText::new("⏱ Start timer").strong()))
                    .on_hover_text(format!(
                        "Time this session instead of logging it now. {alarm} \
                         Stop the timer when you're done to log what you actually played."
                    ))
                    .on_disabled_hover_text("Pick a game from your library first (new games can be logged with Save)");
                if timer.clicked() {
                    action = Some(LogAction::StartTimer);
                }
            }
            let ctrl_enter = ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
            let save = ui
                .add_enabled(problem.is_none(), egui::Button::new("Save"))
                .on_hover_text("Ctrl+Enter");
            if save.clicked() || (ctrl_enter && problem.is_none()) {
                action = Some(LogAction::Save);
            }
            let cancel_label = if form.timed_minutes.is_some() { "Keep timing" } else { "Cancel" };
            if ui.button(cancel_label).clicked() {
                action = Some(LogAction::Cancel);
            }
            if form.timed_minutes.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Discard timer").clicked() {
                        action = Some(LogAction::DiscardTimer);
                    }
                });
            }
        });
    });
    if action.is_none() && modal.should_close() {
        action = Some(LogAction::Cancel);
    }
    action
}

/// Hour and minute fields for a session's start time (24-hour clock), with a
/// button to clear it, or a button to add one when it's unknown. Returns true
/// if the user changed it.
fn start_time_input(ui: &mut egui::Ui, session: &mut Session, now: DateTime) -> bool {
    let Some(time) = session.start_time else {
        let add = ui.small_button("Add start time").on_hover_text(
            "Optional: when you started playing, to tell sessions on the same day apart",
        );
        if add.clicked() {
            if session.played_on == now.date() {
                session.set_start_from_end(now);
            } else {
                session.start_time = Some(crate::sessions::to_minute(now.time()));
            }
        }
        return add.clicked();
    };
    let (mut hour, mut minute) = (time.hour(), time.minute());
    let two_digits = |n: f64, _| format!("{n:02}");
    let mut changed = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let h = ui.add(
                egui::DragValue::new(&mut hour)
                    .range(0..=23)
                    .custom_formatter(two_digits),
            );
            ui.label(":");
            let m = ui.add(
                egui::DragValue::new(&mut minute)
                    .range(0..=59)
                    .custom_formatter(two_digits),
            );
            h.changed() || m.changed()
        })
        .inner;
    if changed {
        session.start_time = Time::new(hour, minute, 0, 0).ok().or(session.start_time);
    }
    if ui
        .small_button("✖")
        .on_hover_text("Clear: start time unknown")
        .clicked()
    {
        session.start_time = None;
        changed = true;
    }
    changed
}

/// Search box plus a short list of games to choose from. Enter picks the first
/// entry. Returns the choice once one is made.
fn game_picker(
    ui: &mut egui::Ui,
    picker: &mut GamePicker,
    options: &PickerOptions,
    focus: bool,
) -> Option<PickedGame> {
    let mut picked = None;
    let search = ui.add(
        egui::TextEdit::singleline(&mut picker.query)
            .hint_text("Search your games, or type a new title")
            .desired_width(f32::INFINITY),
    );
    if focus {
        search.request_focus();
    }
    let enter = search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

    ui.weak(options.heading);
    for (id, title) in &options.games {
        if ui.selectable_label(false, title).clicked() {
            picked = Some(PickedGame::Existing(*id));
        }
    }
    if let Some(title) = &options.offer_new {
        if ui
            .selectable_label(false, format!("➕ Add \"{title}\" as a new game"))
            .on_hover_text("It's added to your library when you save this session")
            .clicked()
        {
            picked = Some(PickedGame::New(title.clone()));
        }
    } else if options.games.is_empty() {
        ui.weak("No games yet. Type a title to add one.");
    }

    if enter && picked.is_none() {
        picked = options
            .games
            .first()
            .map(|(id, _)| PickedGame::Existing(*id))
            .or_else(|| options.offer_new.clone().map(PickedGame::New));
    }
    picked
}

fn gap_question(ui: &mut egui::Ui, answer: &mut GapAnswer, platforms: &Platforms) {
    match answer {
        GapAnswer::Platform(text) => {
            ui.label("Where do you play it?");
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text("e.g. Steam, Switch, Installed locally")
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text("Separate several platforms with commas.");
            append_suggestions(ui, text, platforms);
        }
        GapAnswer::Rating(rating) => {
            ui.label(format!(
                "How would you rate this game overall, out of {MAX_RATING}?"
            ));
            score_picker(ui, rating, MAX_RATING);
        }
        GapAnswer::Tags(text) => {
            ui.label("Add a few tags to describe it?");
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text("e.g. roguelike, co-op, cozy")
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text("Separate tags with commas.");
        }
        GapAnswer::LaunchCommand(cmd) => {
            ui.label("How do you start it? A launch command enables the Play button.");
            ui.add(
                egui::TextEdit::singleline(cmd)
                    .hint_text("steam://rungameid/…, a path to the game, or a command")
                    .desired_width(f32::INFINITY),
            );
        }
    }
}

/// The question a [`Gap`] asks, for tooltips and messages.
pub fn gap_label(gap: Gap) -> &'static str {
    match gap {
        Gap::Platform => "platform",
        Gap::Rating => "rating",
        Gap::Tags => "tags",
        Gap::LaunchCommand => "launch command",
    }
}

/// A row of buttons 1..=max. Clicking the selected one clears it.
pub fn score_picker(ui: &mut egui::Ui, value: &mut Option<u8>, max: u8) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for n in 1..=max {
            let selected = *value == Some(n);
            if ui.selectable_label(selected, n.to_string()).clicked() {
                *value = if selected { None } else { Some(n) };
            }
        }
    })
    .response
}

/// Filled/empty dots for an enjoyment score, e.g. "●●●○○".
pub fn enjoyment_dots(enjoyment: u8) -> String {
    (1..=MAX_ENJOYMENT)
        .map(|n| if n <= enjoyment { '●' } else { '○' })
        .collect()
}

pub enum HistoryAction {
    Edit(SessionId),
    Delete(SessionId),
}

/// The list of a game's sessions (newest first), with edit/delete buttons.
/// `confirm_delete` holds the session awaiting a second click to delete.
pub fn session_history(
    ui: &mut egui::Ui,
    sessions: &[Session],
    today: Date,
    confirm_delete: &mut Option<SessionId>,
) -> Option<HistoryAction> {
    let mut action = None;
    egui::CollapsingHeader::new(format!("Sessions ({})", sessions.len()))
        .id_salt("session_history")
        .default_open(true)
        .show(ui, |ui| {
            if sessions.is_empty() {
                ui.weak(
                    "No sessions logged yet. Rough estimates are fine: over time they show \
                     what you actually play and enjoy.",
                );
                return;
            }
            egui::Grid::new("sessions")
                .num_columns(6)
                .striped(true)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    for s in sessions {
                        let Some(id) = s.id else { continue };
                        ui.label(format_date(s.played_on))
                            .on_hover_text(relative_day(s.played_on, today));
                        match s.start_time {
                            Some(t) => ui.label(format_time(t)).on_hover_text("Started at"),
                            None => ui.weak("—").on_hover_text("Start time not recorded"),
                        };
                        let duration = ui.label(format_playtime(u64::from(s.minutes)));
                        if s.source == SessionSource::Timer {
                            duration.on_hover_text("Measured with the session timer");
                        }
                        match s.enjoyment {
                            Some(e) => ui
                                .label(enjoyment_dots(e))
                                .on_hover_text(format!("Enjoyment {e} / {MAX_ENJOYMENT}")),
                            None => ui.weak("—"),
                        };
                        ui.label(&s.note);
                        ui.horizontal(|ui| {
                            if *confirm_delete == Some(id) {
                                if ui.small_button("Delete").clicked() {
                                    action = Some(HistoryAction::Delete(id));
                                }
                                if ui.small_button("Keep").clicked() {
                                    *confirm_delete = None;
                                }
                            } else {
                                if ui.small_button("✏").on_hover_text("Edit").clicked() {
                                    action = Some(HistoryAction::Edit(id));
                                }
                                if ui.small_button("✖").on_hover_text("Delete").clicked() {
                                    *confirm_delete = Some(id);
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
        });
    action
}
