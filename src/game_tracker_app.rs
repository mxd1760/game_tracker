use std::collections::{HashMap, HashSet};
use std::time::Duration;

use eframe::egui;
use jiff::{
    Timestamp, Zoned,
    civil::{Date, DateTime},
};

use crate::{
    achievements::{self, Achievement},
    achievements_view::{self, AchievementAction, AchievementsPage, PageData},
    activity_view::{self, LogEntry, PageAction, SessionsPage},
    game_listing::{GameId, GameListing, GameMetadata},
    game_view::{self, DetailAction, EditAction, EditInputs, SessionInfo},
    gt_repository::GTRepository,
    import_view::{self, ImportWizard},
    launch,
    library::{self, GroupBy, ListGroup, SortOrder, TermKind},
    platform_view::{self, PlatformAction, PlatformManager},
    platforms::Platforms,
    play_status::{self, PlayStatus},
    session_view::{
        self, GamePicker, HistoryAction, LogAction, LogForm, PickedGame, PickerOptions,
    },
    sessions::{self, GapAnswer, LogTiming, Session, SessionId, SessionStats, Timer},
    suggest_view,
};

/// Settings key for the opt-in session timer.
const TIMER_SETTING: &str = "session_timer_enabled";
/// Settings key for the last [`LogTiming`] used.
const LOG_TIMING_SETTING: &str = "log_timing";

/// Settings key for the achievement page's "Working on" games: comma-separated ids.
const ACHIEVEMENT_FOCUS_SETTING: &str = "achievement_focus";

/// Settings key for starting a game's timer when it's launched with Play.
const LAUNCH_TIMER_SETTING: &str = "timer_on_launch";
/// Settings keys for how the library list is shown.
const SORT_SETTING: &str = "library_sort";
const GROUP_SETTING: &str = "library_group_by";
const SHOW_HIDDEN_SETTING: &str = "library_show_hidden";
/// Keys of the collapsed groups ([`library::ListGroup::key`]), as a JSON array.
const COLLAPSED_SETTING: &str = "library_collapsed_groups";

pub struct GameTrackerApp {
    repo: GTRepository,
    /// Every game, as last saved.
    games: HashMap<GameId, GameListing>,
    /// Logged sessions per game, newest first.
    sessions: HashMap<GameId, Vec<Session>>,
    /// Summaries of `sessions`, kept in step by `update_stats`.
    stats: HashMap<GameId, SessionStats>,
    /// Running session timers.
    timers: HashMap<GameId, Timer>,
    /// Timers whose alarm has gone off this run (so it goes off once).
    alarms_shown: HashSet<GameId>,
    /// The game whose "time's up" notice is showing.
    alarm_notice: Option<GameId>,
    /// How the last new session was logged; the next one starts the same way.
    log_timing: LogTiming,
    timer_enabled: bool,
    /// Play starts the game's timer, so the session is logged when it's stopped.
    timer_on_launch: bool,
    log_form: Option<LogForm>,
    /// A session awaiting a second click to delete.
    confirm_delete_session: Option<SessionId>,
    settings_open: bool,
    page: Page,
    sessions_page: SessionsPage,
    /// Achievements and personal goals per game.
    achievements: HashMap<GameId, Vec<Achievement>>,
    /// The achievement page's "Working on" games, in the order they were added.
    achievement_focus: Vec<GameId>,
    achievements_page: AchievementsPage,
    /// Every platform the user has created (#47).
    platforms: Platforms,
    /// Text being typed in the edit form's tag and platform boxes.
    edit_inputs: EditInputs,
    /// Every tag in the library, most used first. Rebuilt by `refresh_list`.
    tags: Vec<String>,
    platform_manager: PlatformManager,
    /// Games shown in the list: filtered, sorted and grouped. Rebuilt by `refresh_list`.
    game_groups: Vec<ListGroup>,
    /// How many games matching the search are hidden (shown or not).
    hidden_matches: usize,
    filter_expression: String,
    sort: SortOrder,
    group_by: GroupBy,
    /// Whether hidden games are listed anyway.
    show_hidden: bool,
    /// Keys of the groups the user collapsed, across all [`GroupBy`] modes.
    collapsed_groups: HashSet<String>,
    selected_game: Option<GameId>,
    /// While editing the selected game: the unsaved copy being edited.
    draft: Option<GameListing>,
    /// Set when leaving the draft would lose changes; holds what to do once the
    /// user has answered the "unsaved changes" prompt.
    pending: Option<PendingAction>,
    confirm_delete: bool,
    add_form: AddForm,
    /// The "Import games" wizard (#13, #17, #45).
    import_wizard: ImportWizard,
    status: Option<Status>,
}

/// The main views, switched from the top bar.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Library,
    /// Activity heatmap and every game's sessions (#52).
    Sessions,
    /// Steam achievements and personal goals.
    Achievements,
}

#[derive(Clone, Copy)]
enum PendingAction {
    Select(Option<GameId>),
    CloseApp,
}

#[derive(Default)]
struct AddForm {
    open: bool,
    text: String,
}

struct Status {
    message: String,
    is_error: bool,
}

/// Something done to a game from its row in the library list.
enum RowAction {
    Click,
    SetStatus(Option<PlayStatus>),
    SetHidden(bool),
}

/// One game in the library list: icons and title, with a right-click menu
/// for the status and hiding (left out when `menu` is false).
fn game_row(
    ui: &mut egui::Ui,
    game: &GameListing,
    selected: bool,
    timer_running: bool,
    menu: bool,
) -> Option<RowAction> {
    let status = game.status().map(|s| s.status);
    let icon = status.and_then(PlayStatus::icon);
    let label = [
        timer_running.then_some("⏱"),
        icon,
        Some(game.title.as_str()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    let hidden = game.is_hidden();
    let text = if hidden {
        egui::RichText::new(label).weak().italics()
    } else {
        egui::RichText::new(label)
    };
    let mut item = ui.selectable_label(selected, text);
    let hover = [
        status.filter(|_| icon.is_some()).map(PlayStatus::label),
        hidden.then_some("Hidden from the library"),
    ];
    let hover: Vec<&str> = hover.into_iter().flatten().collect();
    if !hover.is_empty() {
        item = item.on_hover_text(hover.join("\n"));
    }
    let mut action = item.clicked().then_some(RowAction::Click);
    if menu {
        item.context_menu(|ui| {
            for s in PlayStatus::ALL {
                if ui.selectable_label(status == Some(s), s.icon_label()).clicked() {
                    action = Some(RowAction::SetStatus(Some(s)));
                    ui.close();
                }
            }
            if status.is_some() && ui.button("Clear status").clicked() {
                action = Some(RowAction::SetStatus(None));
                ui.close();
            }
            ui.separator();
            let (label, tip) = if hidden {
                ("👁 Show in library", "List this game normally again")
            } else {
                ("🚫 Hide from library", "Leave it out of the list unless \"Show hidden\" is ticked. Nothing is deleted.")
            };
            if ui.button(label).on_hover_text(tip).clicked() {
                action = Some(RowAction::SetHidden(!hidden));
                ui.close();
            }
        });
    }
    action
}

impl GameTrackerApp {
    pub fn with_repo(repo: GTRepository) -> Self {
        let mut errors = Vec::new();
        let games = repo.get_all_games().unwrap_or_else(|e| {
            errors.push(format!("Could not load games: {e}"));
            HashMap::new()
        });
        let sessions = repo.get_all_sessions().unwrap_or_else(|e| {
            errors.push(format!("Could not load sessions: {e}"));
            HashMap::new()
        });
        let timers = repo.get_timers().unwrap_or_else(|e| {
            errors.push(format!("Could not load timers: {e}"));
            HashMap::new()
        });
        let platforms = repo.get_platforms().unwrap_or_else(|e| {
            errors.push(format!("Could not load platforms: {e}"));
            Platforms::default()
        });
        let timer_enabled = match repo.get_setting(TIMER_SETTING) {
            Ok(value) => value.as_deref() == Some("true"),
            Err(e) => {
                errors.push(format!("Could not load settings: {e}"));
                false
            }
        };
        // A settings error was already reported above.
        let timer_on_launch = repo
            .get_setting(LAUNCH_TIMER_SETTING)
            .ok()
            .flatten()
            .as_deref()
            == Some("true");
        let log_timing = repo
            .get_setting(LOG_TIMING_SETTING)
            .ok()
            .flatten()
            .map_or_else(LogTiming::default, |v| LogTiming::parse(&v));

        let achievements = repo.get_all_achievements().unwrap_or_else(|e| {
            errors.push(format!("Could not load achievements: {e}"));
            HashMap::new()
        });
        let achievement_focus: Vec<GameId> = repo
            .get_setting(ACHIEVEMENT_FOCUS_SETTING)
            .ok()
            .flatten()
            .unwrap_or_default()
            .split(',')
            .filter_map(|id| id.trim().parse().ok())
            .filter(|id| games.contains_key(id))
            .collect();
        // Settings errors were already reported above.
        let setting = |key| repo.get_setting(key).ok().flatten();
        let sort = setting(SORT_SETTING).map_or_else(SortOrder::default, |v| SortOrder::parse(&v));
        let group_by = setting(GROUP_SETTING).map_or_else(GroupBy::default, |v| GroupBy::parse(&v));
        let show_hidden = setting(SHOW_HIDDEN_SETTING).as_deref() == Some("true");
        let collapsed_groups = setting(COLLAPSED_SETTING)
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();

        let status = (!errors.is_empty()).then(|| Status {
            message: errors.join(" "),
            is_error: true,
        });
        let stats = sessions
            .iter()
            .map(|(id, list)| (*id, sessions::summarize(list)))
            .collect();
        let mut app = Self {
            repo,
            games,
            sessions,
            stats,
            timers,
            alarms_shown: HashSet::new(),
            alarm_notice: None,
            log_timing,
            timer_enabled,
            timer_on_launch,
            log_form: None,
            confirm_delete_session: None,
            settings_open: false,
            page: Page::Library,
            sessions_page: SessionsPage::default(),
            achievements,
            achievement_focus,
            achievements_page: AchievementsPage::default(),
            platforms,
            edit_inputs: EditInputs::default(),
            tags: Vec::new(),
            platform_manager: PlatformManager::default(),
            game_groups: Vec::new(),
            hidden_matches: 0,
            filter_expression: String::new(),
            sort,
            group_by,
            show_hidden,
            collapsed_groups,
            selected_game: None,
            draft: None,
            pending: None,
            confirm_delete: false,
            add_form: AddForm::default(),
            import_wizard: ImportWizard::default(),
            status,
        };
        app.refresh_list();
        app
    }

    /// Re-filters and re-sorts the list. Call after games change: it also
    /// rebuilds the tag list used for suggestions.
    fn refresh_list(&mut self) {
        let mut ids =
            library::filter_and_sort(&self.games, &self.stats, &self.filter_expression, self.sort);
        self.hidden_matches = ids.iter().filter(|id| self.games[id].is_hidden()).count();
        if !self.show_hidden {
            ids.retain(|id| !self.games[id].is_hidden());
        }
        self.game_groups = library::group_games(&ids, &self.games, &self.stats, self.group_by);
        self.tags = library::tags_by_use(&self.games);
    }

    /// Saves how the library list is sorted, grouped and filtered, so it's the
    /// same next time.
    fn save_list_view(&mut self) {
        let mut collapsed: Vec<&String> = self.collapsed_groups.iter().collect();
        collapsed.sort();
        let collapsed = serde_json::to_string(&collapsed).unwrap_or_else(|_| "[]".into());
        let result = [
            (SORT_SETTING, self.sort.key()),
            (GROUP_SETTING, self.group_by.key()),
            (
                SHOW_HIDDEN_SETTING,
                if self.show_hidden { "true" } else { "false" },
            ),
            (COLLAPSED_SETTING, collapsed.as_str()),
        ]
        .into_iter()
        .try_for_each(|(key, value)| self.repo.set_setting(key, value));
        if let Err(e) = result {
            self.error(format!("Could not save the list view: {e}"));
        }
    }

    /// Reloads the platform list, e.g. after saving a game may have created one.
    fn reload_platforms(&mut self) {
        match self.repo.get_platforms() {
            Ok(platforms) => self.platforms = platforms,
            Err(e) => self.error(format!("Could not load platforms: {e}")),
        }
    }

    fn today() -> Date {
        Zoned::now().date()
    }

    /// The current local date and time.
    fn now_local() -> DateTime {
        Zoned::now().datetime()
    }

    /// Re-summarizes one game's sessions after they changed, and re-sorts.
    fn update_stats(&mut self, game_id: GameId) {
        match self.sessions.get(&game_id) {
            Some(list) if !list.is_empty() => {
                self.stats.insert(game_id, sessions::summarize(list));
            }
            _ => {
                self.stats.remove(&game_id);
            }
        }
        self.refresh_list();
    }

    /// Opens the log dialog for a new session. With `timer_started`, the start
    /// and duration come from the timer and saving also clears it. Without it,
    /// the session is assumed to have just ended.
    fn open_log_form(&mut self, game_id: GameId, timer_started: Option<Timestamp>) {
        let Some(game) = self.games.get(&game_id) else {
            return;
        };
        let mut session = Session::new(game_id, Self::today());
        let timed_minutes = timer_started.map(|started| {
            session.set_start(started.to_zoned(jiff::tz::TimeZone::system()).datetime());
            sessions::timer_minutes(started, Timestamp::now())
        });
        let mut form = match timed_minutes {
            Some(minutes) => {
                session.minutes = minutes;
                LogForm::new(session, game.title.clone())
            }
            None => LogForm::around_now(session, game.title.clone(), self.log_timing),
        };
        form.gap = self.gap_question_for(game_id);
        form.timed_minutes = timed_minutes;
        self.log_form = Some(form);
    }

    /// Opens the log dialog from the general "Log session" button: the user picks
    /// the game (or types a new one) in the dialog.
    fn open_general_log(&mut self) {
        // The game id is filled in once a game is picked.
        let mut form = LogForm::around_now(
            Session::new(0, Self::today()),
            String::new(),
            self.log_timing,
        );
        form.picker = Some(GamePicker::default());
        self.log_form = Some(form);
    }

    /// What the picker shows for the current search text.
    fn picker_options(&self, query: &str) -> PickerOptions {
        const SHOWN: usize = 8;
        let query = query.trim();
        let titled = |ids: Vec<GameId>| {
            ids.into_iter()
                .map(|id| (id, self.games[&id].title.clone()))
                .collect()
        };
        if query.is_empty() {
            PickerOptions {
                heading: "Suggested",
                games: titled(library::recently_relevant_games(
                    &self.games,
                    &self.stats,
                    SHOWN,
                )),
                offer_new: None,
            }
        } else {
            PickerOptions {
                heading: "Matches",
                games: titled(library::search_games(
                    &self.games,
                    &self.stats,
                    query,
                    SHOWN,
                )),
                offer_new: (!library::has_title(&self.games, query)).then(|| query.to_owned()),
            }
        }
    }

    /// Fills in the log dialog after the user picked a game in it.
    fn pick_game(&mut self, choice: PickedGame) {
        let gap = match &choice {
            PickedGame::Existing(id) => self.gap_question_for(*id),
            PickedGame::New(title) => {
                sessions::pick_gap(&GameListing::from_title(title.clone()), true, 0)
                    .map(GapAnswer::blank)
            }
        };
        let title = match &choice {
            PickedGame::Existing(id) => self.games.get(id).map(|g| g.title.clone()),
            PickedGame::New(title) => Some(title.clone()),
        };
        let Some(form) = &mut self.log_form else {
            return;
        };
        let Some(title) = title else { return };
        if let PickedGame::Existing(id) = choice {
            form.session.game_id = id;
        }
        form.title = title;
        form.gap = gap;
        form.focus_pending = true;
        if let Some(picker) = &mut form.picker {
            picker.choice = Some(choice);
        }
    }

    /// The "while you're here" question for a game, if it has a gap. Skipped
    /// while that game is open in the editor, so the two can't overwrite each other.
    fn gap_question_for(&self, game_id: GameId) -> Option<GapAnswer> {
        if self.draft.is_some() && self.selected_game == Some(game_id) {
            return None;
        }
        let game = self.games.get(&game_id)?;
        let logged = self.stats.get(&game_id).map_or(0, |s| s.count);
        sessions::pick_gap(game, self.platforms.is_launchable(game), logged).map(GapAnswer::blank)
    }

    fn open_session_editor(&mut self, game_id: GameId, session_id: SessionId) {
        let session = self
            .sessions
            .get(&game_id)
            .and_then(|list| list.iter().find(|s| s.id == Some(session_id)));
        if let (Some(session), Some(game)) = (session, self.games.get(&game_id)) {
            self.log_form = Some(LogForm::new(session.clone(), game.title.clone()));
        }
    }

    /// Saves the log dialog. On failure the dialog stays open.
    fn save_log(&mut self) {
        let Some(form) = self.log_form.take() else {
            return;
        };
        if let Some(problem) = form.problem(Self::now_local()) {
            self.error(problem);
            self.log_form = Some(form);
            return;
        }
        if let Some(GamePicker {
            choice: Some(PickedGame::New(title)),
            ..
        }) = &form.picker
        {
            let title = title.clone();
            self.save_log_for_new_game(form, title);
            return;
        }
        let mut session = form.finished_session();
        let game_id = session.game_id;

        // A filled-in gap is saved with the session, in the same transaction.
        let mut updated_game = None;
        if let (Some(answer), Some(game)) = (&form.gap, self.games.get(&game_id)) {
            let mut game = game.clone();
            if answer.apply(&mut game) {
                updated_game = Some(game);
            }
        }
        let stop_timer = form.timed_minutes.is_some();
        match self
            .repo
            .log_session(&mut session, updated_game.as_mut(), stop_timer)
        {
            Ok(_) => {
                let list = self.sessions.entry(game_id).or_default();
                list.retain(|s| s.id != session.id);
                list.push(session.clone());
                sessions::sort_newest_first(list);
                if stop_timer {
                    self.timers.remove(&game_id);
                }
                let mut message = if form.session.id.is_some() {
                    "Session updated.".to_owned()
                } else {
                    format!(
                        "Logged {} of \"{}\".",
                        crate::game_listing::format_playtime(u64::from(session.minutes)),
                        form.title
                    )
                };
                if let Some(game) = updated_game {
                    if let Some(gap) = form.gap.as_ref().map(GapAnswer::gap) {
                        message += &format!(" Added {}.", session_view::gap_label(gap));
                    }
                    self.games.insert(game_id, game);
                    self.reload_platforms();
                }
                self.info(message);
                self.update_stats(game_id);
            }
            Err(e) => {
                self.error(format!("Could not save the session: {e}"));
                self.log_form = Some(form);
            }
        }
    }

    /// Adds a game that isn't in the library yet, together with its first session.
    fn save_log_for_new_game(&mut self, form: LogForm, title: String) {
        if library::has_title(&self.games, &title) {
            self.error(format!(
                "\"{title}\" is already in your library. Pick it from the list."
            ));
            self.log_form = Some(form);
            return;
        }
        let mut game = GameListing::from_title(title);
        game.tidy();
        if let Some(answer) = &form.gap {
            answer.apply(&mut game);
        }
        let mut session = form.finished_session();
        match self.repo.log_session_for_new_game(&mut game, &mut session) {
            Ok(game_id) => {
                self.info(format!(
                    "Added \"{}\" and logged {}.",
                    game.title,
                    crate::game_listing::format_playtime(u64::from(session.minutes))
                ));
                self.games.insert(game_id, game);
                self.reload_platforms();
                self.sessions.insert(game_id, vec![session]);
                self.update_stats(game_id);
                self.request(PendingAction::Select(Some(game_id)));
            }
            Err(e) => {
                self.error(format!("Could not add the game: {e}"));
                self.log_form = Some(form);
            }
        }
    }

    fn delete_session(&mut self, game_id: GameId, session_id: SessionId) {
        self.confirm_delete_session = None;
        match self.repo.remove_session(session_id) {
            Ok(()) => {
                if let Some(list) = self.sessions.get_mut(&game_id) {
                    list.retain(|s| s.id != Some(session_id));
                }
                self.info("Session deleted.");
                self.update_stats(game_id);
            }
            Err(e) => self.error(format!("Could not delete the session: {e}")),
        }
    }

    /// Starts a game's timer, with a reminder after `alarm_minutes` if given.
    fn start_timer(&mut self, game_id: GameId, alarm_minutes: Option<u32>) {
        let timer = Timer::new(Timestamp::now(), alarm_minutes);
        match self.repo.start_timer(game_id, &timer) {
            Ok(()) => {
                self.timers.insert(game_id, timer);
                self.alarms_shown.remove(&game_id);
                let reminder = match timer.alarm_minutes {
                    Some(m) => format!(
                        " You'll get a reminder after {}.",
                        crate::game_listing::format_playtime(u64::from(m))
                    ),
                    None => String::new(),
                };
                self.info(format!(
                    "Timer started.{reminder} Stop it when you're done to log the session."
                ));
            }
            Err(e) => self.error(format!("Could not start the timer: {e}")),
        }
    }

    fn discard_timer(&mut self, game_id: GameId) {
        match self.repo.stop_timer(game_id) {
            Ok(()) => {
                self.timers.remove(&game_id);
                self.info("Timer discarded.");
            }
            Err(e) => self.error(format!("Could not stop the timer: {e}")),
        }
    }

    /// Moves a timer's alarm `extra` minutes into the future.
    fn snooze_alarm(&mut self, game_id: GameId, extra: u32) {
        let Some(timer) = self.timers.get(&game_id) else {
            return;
        };
        let mut snoozed = *timer;
        snoozed.snooze(Timestamp::now(), extra);
        match self.repo.set_timer_alarm(game_id, snoozed.alarm_minutes) {
            Ok(()) => {
                self.timers.insert(game_id, snoozed);
                self.alarms_shown.remove(&game_id);
            }
            Err(e) => self.error(format!("Could not change the reminder: {e}")),
        }
    }

    /// Remembers how a new session was logged, so the next one starts the same way.
    fn remember_log_timing(&mut self, timing: Option<LogTiming>) {
        let Some(timing) = timing.filter(|t| *t != self.log_timing) else {
            return;
        };
        self.log_timing = timing;
        if let Err(e) = self.repo.set_setting(LOG_TIMING_SETTING, timing.as_str()) {
            self.error(format!("Could not save settings: {e}"));
        }
    }

    /// Raises the "time's up" notice for a timer whose alarm just went off, and
    /// keeps the app repainting while timers run so alarms go off on time.
    fn check_alarms(&mut self, ctx: &egui::Context) {
        if self.timers.is_empty() {
            return;
        }
        let now = Timestamp::now();
        self.alarms_shown.retain(|id| self.timers.contains_key(id));
        let due: Vec<GameId> = self
            .timers
            .iter()
            .filter(|(id, t)| t.alarm_due(now) && !self.alarms_shown.contains(id))
            .map(|(id, _)| *id)
            .collect();
        if let Some(&id) = due.first() {
            self.alarms_shown.extend(due);
            self.alarm_notice = Some(id);
            // Flashes the taskbar button and plays the system alert sound, without
            // taking focus from the game.
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Critical,
            ));
            play_alert_sound();
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn alarm_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.alarm_notice else { return };
        let (Some(timer), Some(game)) = (self.timers.get(&id).copied(), self.games.get(&id)) else {
            self.alarm_notice = None;
            return;
        };
        let title = game.title.clone();
        let planned =
            crate::game_listing::format_playtime(u64::from(timer.alarm_minutes.unwrap_or(0)));
        let mut choice = None;
        egui::Window::new("⏰ Time's up")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("You planned {planned} of \"{title}\"."));
                ui.weak(format!(
                    "Timer: {}",
                    sessions::format_elapsed(timer.started, Timestamp::now())
                ));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(egui::RichText::new("Stop & log").strong())
                        .clicked()
                    {
                        choice = Some(0);
                    }
                    if ui.button("15 more minutes").clicked() {
                        choice = Some(1);
                    }
                    if ui
                        .button("Keep playing")
                        .on_hover_text("The timer keeps running, without another reminder")
                        .clicked()
                    {
                        choice = Some(2);
                    }
                });
            });
        match choice {
            Some(0) => {
                self.alarm_notice = None;
                self.open_log_form(id, Some(timer.started));
            }
            Some(1) => {
                self.alarm_notice = None;
                self.snooze_alarm(id, 15);
            }
            Some(2) => self.alarm_notice = None,
            _ => {}
        }
    }

    fn set_timer_on_launch(&mut self, enabled: bool) {
        match self
            .repo
            .set_setting(LAUNCH_TIMER_SETTING, if enabled { "true" } else { "false" })
        {
            Ok(()) => self.timer_on_launch = enabled,
            Err(e) => self.error(format!("Could not save settings: {e}")),
        }
    }

    fn set_timer_enabled(&mut self, enabled: bool) {
        match self
            .repo
            .set_setting(TIMER_SETTING, if enabled { "true" } else { "false" })
        {
            Ok(()) => self.timer_enabled = enabled,
            Err(e) => self.error(format!("Could not save settings: {e}")),
        }
    }

    fn info(&mut self, message: impl Into<String>) {
        self.status = Some(Status {
            message: message.into(),
            is_error: false,
        });
    }

    fn error(&mut self, message: impl Into<String>) {
        self.status = Some(Status {
            message: message.into(),
            is_error: true,
        });
    }

    /// True if the draft differs from the saved game.
    fn has_unsaved_changes(&self) -> bool {
        match (&self.draft, self.selected_game) {
            (Some(draft), Some(id)) => self.games.get(&id) != Some(draft),
            _ => false,
        }
    }

    /// Runs `action` now, or first asks what to do with unsaved edits.
    fn request(&mut self, action: PendingAction) {
        if self.has_unsaved_changes() {
            self.pending = Some(action);
        } else {
            self.draft = None;
            self.perform(action);
        }
    }

    fn perform(&mut self, action: PendingAction) {
        match action {
            PendingAction::Select(id) => self.selected_game = id,
            PendingAction::CloseApp => {} // handled in `ui`, which has the context
        }
    }

    /// Saves the draft. Returns false (and keeps editing) if saving failed.
    fn save_draft(&mut self) -> bool {
        let (Some(id), Some(mut draft)) = (self.selected_game, self.draft.take()) else {
            return true;
        };
        draft.tidy();
        if draft.title.is_empty() {
            self.error("A game needs a title.");
            self.draft = Some(draft);
            return false;
        }
        match self.repo.save_game(&mut draft, Some(id)) {
            Ok(_) => {
                self.info(format!("Saved \"{}\".", draft.title));
                self.games.insert(id, draft);
                self.reload_platforms();
                self.refresh_list();
                true
            }
            Err(e) => {
                self.error(format!("Could not save: {e}"));
                self.draft = Some(draft);
                false
            }
        }
    }

    /// Sets (or clears) a game's play status and saves it right away, without
    /// going through the edit form.
    fn set_status(&mut self, id: GameId, status: Option<PlayStatus>) {
        let Some(mut game) = self.games.get(&id).cloned() else {
            return;
        };
        game.set_status(status, Self::today());
        match self.repo.save_game(&mut game, Some(id)) {
            Ok(_) => {
                self.info(match status {
                    Some(status) => format!("Marked \"{}\" as {}.", game.title, status.label()),
                    None => format!("Cleared the status of \"{}\".", game.title),
                });
                self.games.insert(id, game);
                self.refresh_list();
            }
            Err(e) => self.error(format!("Could not save the status: {e}")),
        }
    }

    /// Hides a game from the library list, or shows it again.
    fn set_hidden(&mut self, id: GameId, hidden: bool) {
        let Some(mut game) = self.games.get(&id).cloned() else {
            return;
        };
        game.set_hidden(hidden);
        match self.repo.save_game(&mut game, Some(id)) {
            Ok(_) => {
                self.info(if hidden {
                    format!(
                        "Hid \"{}\". Tick \"Show hidden\" under the search box to see it again.",
                        game.title
                    )
                } else {
                    format!("\"{}\" is shown in the library again.", game.title)
                });
                self.games.insert(id, game);
                self.refresh_list();
            }
            Err(e) => self.error(format!("Could not save: {e}")),
        }
    }

    fn delete_selected(&mut self) {
        let Some(id) = self.selected_game else { return };
        match self.repo.remove_game(id) {
            Ok(_) => {
                let title = self.games.remove(&id).map(|g| g.title).unwrap_or_default();
                // The database removed these along with the game.
                self.sessions.remove(&id);
                self.stats.remove(&id);
                self.achievements.remove(&id);
                if self.achievement_focus.contains(&id) {
                    self.achievement_focus.retain(|g| *g != id);
                    self.save_achievement_focus();
                }
                self.timers.remove(&id);
                self.info(format!("Deleted \"{title}\"."));
                self.selected_game = None;
                self.draft = None;
                self.refresh_list();
            }
            Err(e) => self.error(format!("Could not delete: {e}")),
        }
    }

    fn play(&mut self, id: GameId) {
        let Some(game) = self.games.get(&id) else {
            return;
        };
        let title = game.title.clone();
        match game.launch_command().map(launch::launch) {
            Some(Ok(())) if self.timer_on_launch && !self.timers.contains_key(&id) => {
                let timer = Timer::new(Timestamp::now(), None);
                match self.repo.start_timer(id, &timer) {
                    Ok(()) => {
                        self.timers.insert(id, timer);
                        self.alarms_shown.remove(&id);
                        self.info(format!(
                            "Launched \"{title}\" and started its timer. Stop the timer when you're done to log the session."
                        ));
                    }
                    Err(e) => self.error(format!(
                        "Launched \"{title}\", but could not start the timer: {e}"
                    )),
                }
            }
            Some(Ok(())) => self.info(format!(
                "Launched \"{title}\". Have fun, and log the session when you're done!"
            )),
            Some(Err(e)) => self.error(format!("Could not launch \"{title}\": {e}")),
            None => self.error(format!("\"{title}\" has no launch command.")),
        }
    }

    fn add_games(&mut self) {
        let titles = library::parse_bulk_titles(
            &self.add_form.text,
            self.games.values().map(|g| g.title.as_str()),
        );
        if titles.new.is_empty() {
            return;
        }
        let mut new_games: Vec<GameListing> = titles
            .new
            .into_iter()
            .map(GameListing::from_title)
            .collect();
        match self.repo.add_games(&mut new_games) {
            Ok(ids) => {
                let mut message = match ids.len() {
                    1 => format!("Added \"{}\".", new_games[0].title),
                    n => format!("Added {n} games."),
                };
                if !titles.duplicates.is_empty() {
                    message += &format!(
                        " Skipped {} already in the library.",
                        titles.duplicates.len()
                    );
                }
                if let [only] = ids[..] {
                    self.request(PendingAction::Select(Some(only)));
                }
                self.games.extend(ids.into_iter().zip(new_games));
                self.refresh_list();
                self.add_form = AddForm::default();
                self.info(message);
            }
            Err(e) => self.error(format!("Could not add games: {e}")),
        }
    }

    /// Shows the import wizard and saves what it returns, all in one transaction.
    fn import_window(&mut self, ctx: &egui::Context) {
        let Some(mut new_games) =
            import_view::import_window(ctx, &mut self.import_wizard, &self.games)
        else {
            return;
        };
        match self.repo.add_games(&mut new_games) {
            Ok(ids) => {
                let count = ids.len();
                self.games.extend(ids.into_iter().zip(new_games));
                self.reload_platforms();
                self.refresh_list();
                self.import_wizard.done();
                self.info(match count {
                    1 => "Imported 1 game.".to_owned(),
                    n => format!("Imported {n} games."),
                });
            }
            // The wizard stays open on its review step so nothing typed is lost.
            Err(e) => self.error(format!("Could not import: {e}")),
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("menu bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.page, Page::Library, "📚 Library");
                ui.selectable_value(&mut self.page, Page::Sessions, "📅 Sessions")
                    .on_hover_text("Your play activity and every session, across all games");
                ui.selectable_value(&mut self.page, Page::Achievements, "🏆 Achievements")
                    .on_hover_text("Steam achievements and your own goals");
                ui.separator();
                if ui
                    .button(egui::RichText::new("📝 Log session").strong())
                    .on_hover_text("Log time you played any game, including one that isn't in your library yet")
                    .clicked()
                {
                    self.open_general_log();
                }
                if ui.button("Add Games").clicked() {
                    self.add_form.open = true;
                }
                if ui
                    .button("📥 Import")
                    .on_hover_text("Add many games at once from Steam or a folder on this PC")
                    .clicked()
                {
                    self.import_wizard.open = true;
                }
                ui.weak(format!("{} games", self.games.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⚙ Settings").clicked() {
                        self.settings_open = true;
                    }
                    if ui
                        .button("Platforms")
                        .on_hover_text("Add, rename or delete platforms, and say which can be launched from this PC")
                        .clicked()
                    {
                        self.platform_manager.open = true;
                    }
                });
            });
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let mut timer_enabled = self.timer_enabled;
        let mut timer_on_launch = self.timer_on_launch;
        egui::Window::new("Settings")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.checkbox(&mut timer_enabled, "Session timer");
                ui.weak(
                    "Adds a \"Start timer\" button to each game. Stopping it opens the log \
                     form with the time filled in. It only runs when you start it, and it \
                     doesn't watch your other programs.",
                );
                ui.add_space(8.0);
                ui.checkbox(&mut timer_on_launch, "Start the timer when I press Play");
                ui.weak(
                    "Launching a game from here starts its timer. Stop it when you're done \
                     and the log form opens with the time filled in. The app can't tell when \
                     the game closes (it doesn't watch other programs), so you stop it yourself.",
                );
            });
        self.settings_open = open;
        if timer_enabled != self.timer_enabled {
            self.set_timer_enabled(timer_enabled);
        }
        if timer_on_launch != self.timer_on_launch {
            self.set_timer_on_launch(timer_on_launch);
        }
    }

    fn platform_window(&mut self, ctx: &egui::Context) {
        let mut tags = self.tags.clone();
        tags.sort_by_key(|t| t.to_lowercase());
        let games = &self.games;
        let Some(action) = platform_view::manager_window(
            ctx,
            &mut self.platform_manager,
            &self.platforms,
            |name| games.values().filter(|g| g.has_platform(name)).count(),
            &tags,
        ) else {
            return;
        };
        self.apply_platform_action(action);
    }

    /// Saves a change made in the platform manager, then reloads games and
    /// platforms. An open edit draft gets the same change, so saving it later
    /// doesn't undo it.
    fn apply_platform_action(&mut self, action: PlatformAction) {
        let name_taken = |name: &str, id| self.platforms.find(name).is_some_and(|p| p.id != id);
        let result = match &action {
            PlatformAction::Add(name) if name_taken(name, -1) => {
                Err(format!("There is already a platform called \"{name}\"."))
            }
            PlatformAction::Update(p) if name_taken(&p.name, p.id) => {
                Err(format!("There is already a platform called \"{}\".", p.name))
            }
            PlatformAction::Add(name) => self
                .repo
                .add_platform(name)
                .map(|_| format!("Added platform \"{name}\"."))
                .map_err(|e| format!("Could not add the platform: {e}")),
            PlatformAction::Update(p) => {
                let old = self.platforms.0.iter().find(|o| o.id == p.id).map(|o| o.name.clone());
                self.repo
                    .update_platform(p)
                    .map(|()| {
                        if let (Some(draft), Some(old)) = (&mut self.draft, old) {
                            for name in &mut draft.platforms {
                                if name.eq_ignore_ascii_case(&old) {
                                    *name = p.name.clone();
                                }
                            }
                        }
                        format!("Saved platform \"{}\".", p.name)
                    })
                    .map_err(|e| format!("Could not save the platform: {e}"))
            }
            PlatformAction::Delete(id) => {
                let old = self.platforms.0.iter().find(|o| o.id == *id).map(|o| o.name.clone());
                self.repo
                    .remove_platform(*id)
                    .map(|()| {
                        let old = old.unwrap_or_default();
                        if let Some(draft) = &mut self.draft {
                            draft.platforms.retain(|n| !n.eq_ignore_ascii_case(&old));
                        }
                        format!("Deleted platform \"{old}\".")
                    })
                    .map_err(|e| format!("Could not delete the platform: {e}"))
            }
            PlatformAction::FromTag(tag) => self
                .repo
                .tag_to_platform(tag, tag)
                .map(|moved| {
                    if let Some(draft) = &mut self.draft {
                        let before = draft.metadata.len();
                        draft.metadata.retain(|m| {
                            !matches!(m, GameMetadata::Tag(_, t) if t.trim().eq_ignore_ascii_case(tag.trim()))
                        });
                        if draft.metadata.len() != before && !draft.has_platform(tag) {
                            draft.platforms.push(tag.clone());
                        }
                    }
                    match moved {
                        1 => format!("Moved 1 game from the tag \"{tag}\" to the platform."),
                        n => format!("Moved {n} games from the tag \"{tag}\" to the platform."),
                    }
                })
                .map_err(|e| format!("Could not convert the tag: {e}")),
        };
        match result {
            Ok(message) => {
                self.platform_manager.done(&action);
                match self.repo.get_all_games() {
                    Ok(games) => self.games = games,
                    Err(e) => self.error(format!("Could not reload games: {e}")),
                }
                self.reload_platforms();
                self.refresh_list();
                self.info(message);
            }
            Err(message) => self.error(message),
        }
    }

    fn log_dialog(&mut self, ctx: &egui::Context) {
        let options = self
            .log_form
            .as_ref()
            .and_then(|f| f.picker.as_ref())
            .filter(|p| p.choice.is_none())
            .map(|p| self.picker_options(&p.query));
        let Some(form) = &mut self.log_form else {
            return;
        };
        let timing = form.timing;
        match session_view::log_dialog(
            ctx,
            form,
            Self::now_local(),
            options.as_ref(),
            &self.platforms,
            self.timer_enabled,
        ) {
            Some(LogAction::Pick(choice)) => self.pick_game(choice),
            Some(LogAction::Save) => {
                self.save_log();
                if self.log_form.is_none() {
                    self.remember_log_timing(timing);
                }
            }
            Some(LogAction::StartTimer) => {
                let (game_id, minutes) = (form.session.game_id, form.session.minutes);
                if self.timers.contains_key(&game_id) {
                    self.error("This game's timer is already running. Stop it first.");
                    return;
                }
                self.log_form = None;
                self.remember_log_timing(timing);
                self.start_timer(game_id, Some(minutes));
            }
            Some(LogAction::Cancel) => self.log_form = None,
            Some(LogAction::DiscardTimer) => {
                let game_id = form.session.game_id;
                self.log_form = None;
                self.discard_timer(game_id);
            }
            None => {}
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        if self.status.is_none() {
            return;
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(status) = &self.status {
                    if status.is_error {
                        ui.colored_label(ui.visuals().error_fg_color, &status.message);
                    } else {
                        ui.label(&status.message);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✖").on_hover_text("Dismiss").clicked() {
                        self.status = None;
                    }
                });
            });
        });
    }

    fn game_list_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("game_list")
            .resizable(true)
            .default_size(250.0)
            // .min_size(150.0)
            // .max_size(500.0)
            .show(ui, |ui| {
                let mut changed = false;
                // Names matching a tag:/platform: term being typed (#49).
                let partial = library::partial_term(&self.filter_expression);
                let matches: Vec<&str> = match &partial {
                    Some(term) => {
                        let names: Vec<&str> = match term.kind {
                            TermKind::Tag => self.tags.iter().map(String::as_str).collect(),
                            TermKind::Platform => {
                                self.platforms.0.iter().map(|p| p.name.as_str()).collect()
                            }
                            TermKind::Status => play_status::SEARCH_KEYS.to_vec(),
                        };
                        library::rank_matches(&names, &term.typed)
                    }
                    None => Vec::new(),
                };
                let completion =
                    partial.as_ref().and_then(|t| suggest_view::completion(&t.typed, &matches));
                let mut complete_with: Option<String> = None;
                let mut search_id = None;
                ui.horizontal(|ui| {
                    ui.label("Search:");
                    let search = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.filter_expression)
                                .id_salt("search")
                                // Keep Tab only while there's something to complete.
                                .lock_focus(completion.is_some()),
                        )
                        .on_hover_text(
                            "Words must all match the title. Use tag:name to match a tag, \
                             platform:name for a platform, status:paused for a play status \
                             (status:started finds played games without a status), quotes \
                             around words with spaces, and | between alternatives, \
                             e.g.  tag:rpg | platform:\"switch 2\"\n\
                             Typing tag:, platform: or status: suggests names; Tab completes.",
                        );
                    changed |= search.changed();
                    search_id = Some(search.id);
                    if search.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Tab)) {
                        complete_with = completion.map(str::to_owned);
                    }
                    if ui.button("Clear").clicked() {
                        self.filter_expression.clear();
                        changed = true;
                    }
                });
                // Hidden once the term is exactly the only match.
                let finished = matches.len() == 1
                    && partial.as_ref().is_some_and(|t| matches[0].eq_ignore_ascii_case(t.typed.trim()));
                if partial.is_some() && !matches.is_empty() && !finished {
                    ui.horizontal_wrapped(|ui| {
                        for name in matches.iter().take(6) {
                            if ui.small_button(*name).clicked() {
                                complete_with = Some((*name).to_owned());
                            }
                        }
                    });
                }
                if let (Some(term), Some(name)) = (&partial, complete_with) {
                    self.filter_expression = library::complete_term(&self.filter_expression, term, &name);
                    if let Some(id) = search_id {
                        suggest_view::cursor_to_end(ui.ctx(), id, &self.filter_expression);
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                    changed = true;
                }
                let mut view_changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("Sort:");
                    egui::ComboBox::from_id_salt("sort")
                        .selected_text(self.sort.label())
                        .show_ui(ui, |ui| {
                            for order in SortOrder::ALL {
                                view_changed |= ui
                                    .selectable_value(&mut self.sort, order, order.label())
                                    .changed();
                            }
                        });
                    ui.label("Group:");
                    egui::ComboBox::from_id_salt("group_by")
                        .selected_text(self.group_by.label())
                        .show_ui(ui, |ui| {
                            for by in GroupBy::ALL {
                                view_changed |= ui.selectable_value(&mut self.group_by, by, by.label()).changed();
                            }
                        })
                        .response
                        .on_hover_text("Split the list into groups you can fold away. Games keep the sort order inside each group.");
                });
                if self.hidden_matches > 0 || self.show_hidden {
                    view_changed |= ui
                        .checkbox(&mut self.show_hidden, format!("Show hidden ({})", self.hidden_matches))
                        .on_hover_text("Right-click a game in the list to hide it or show it again")
                        .changed();
                }
                if changed || view_changed {
                    self.refresh_list();
                }
                if view_changed {
                    self.save_list_view();
                }
                ui.separator();

                if self.games.is_empty() {
                    ui.label("No games added yet");
                    return;
                }
                if self.game_groups.is_empty() {
                    ui.label(if self.hidden_matches > 0 { "No results found (some are hidden)" } else { "No results found" });
                    return;
                }
                let mut row_action = None;
                let mut toggle_group = None;
                // The game being edited can't be changed from the list, or the draft would overwrite it.
                let editing = self.draft.is_some().then_some(self.selected_game).flatten();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for group in &self.game_groups {
                        let mut rows = |ui: &mut egui::Ui| {
                            for id in &group.ids {
                                let row = game_row(
                                    ui,
                                    &self.games[id],
                                    Some(*id) == self.selected_game,
                                    self.timers.contains_key(id),
                                    editing != Some(*id),
                                );
                                if let Some(action) = row {
                                    row_action = Some((*id, action));
                                }
                            }
                        };
                        if self.group_by == GroupBy::None {
                            rows(ui);
                            continue;
                        }
                        let open = !self.collapsed_groups.contains(&group.key);
                        let header = egui::CollapsingHeader::new(
                            egui::RichText::new(format!("{}  ({})", group.label, group.ids.len())).strong(),
                        )
                        .id_salt(&group.key)
                        .open(Some(open))
                        .show(ui, rows);
                        if header.header_response.clicked() {
                            toggle_group = Some(group.key.clone());
                        }
                    }
                });
                if let Some(key) = toggle_group {
                    if !self.collapsed_groups.remove(&key) {
                        self.collapsed_groups.insert(key);
                    }
                    self.save_list_view();
                }
                let clicked = match row_action {
                    Some((id, RowAction::Click)) => {
                        Some(if Some(id) == self.selected_game { None } else { Some(id) })
                    }
                    Some((id, RowAction::SetStatus(status))) => {
                        self.set_status(id, status);
                        None
                    }
                    Some((id, RowAction::SetHidden(hidden))) => {
                        self.set_hidden(id, hidden);
                        None
                    }
                    None => None,
                };
                if let Some(target) = clicked {
                    self.request(PendingAction::Select(target));
                }
            });
    }

    /// The Sessions page (#52): activity heatmap and every game's sessions.
    fn sessions_panel(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        egui::CentralPanel::default().show(ui, |ui| {
            let mut entries: Vec<LogEntry> = self
                .sessions
                .values()
                .flatten()
                .filter_map(|s| {
                    Some(LogEntry {
                        session: s,
                        title: self.games.get(&s.game_id)?.title.as_str(),
                    })
                })
                .collect();
            entries.sort_by(|a, b| sessions::newest_first(a.session, b.session));
            egui::ScrollArea::vertical().show(ui, |ui| {
                action = activity_view::sessions_page(
                    ui,
                    &mut self.sessions_page,
                    &entries,
                    Self::today(),
                    &mut self.confirm_delete_session,
                );
            });
        });
        match action {
            Some(PageAction::OpenGame(id)) => {
                self.page = Page::Library;
                self.request(PendingAction::Select(Some(id)));
            }
            Some(PageAction::Edit(game_id, session_id)) => {
                self.open_session_editor(game_id, session_id)
            }
            Some(PageAction::Delete(game_id, session_id)) => {
                self.delete_session(game_id, session_id)
            }
            None => {}
        }
    }

    /// The Achievements page: Steam achievements and personal goals.
    fn achievements_panel(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        egui::CentralPanel::default().show(ui, |ui| {
            let data = PageData {
                games: &self.games,
                achievements: &self.achievements,
                focus: &self.achievement_focus,
                today: Self::today(),
                steam_available: crate::import::find_steam().is_some(),
            };
            egui::ScrollArea::vertical().show(ui, |ui| {
                action =
                    achievements_view::achievements_page(ui, &mut self.achievements_page, &data);
            });
        });
        let Some(action) = action else { return };
        match action {
            AchievementAction::CheckSteam => self.check_steam_achievements(),
            AchievementAction::SetUnlocked(id, done) => {
                let Some(mut a) = self
                    .achievements
                    .values()
                    .flatten()
                    .find(|a| a.id == Some(id))
                    .cloned()
                else {
                    return;
                };
                a.unlocked_on = done.then(Self::today);
                let title = a.title.clone();
                self.save_achievement(
                    a,
                    if done {
                        format!("Done: \"{title}\". Nice!")
                    } else {
                        format!("Reopened \"{title}\".")
                    },
                );
            }
            AchievementAction::AddGoal(a) => {
                let message = format!("Added the goal \"{}\".", a.title);
                self.save_achievement(a, message);
            }
            AchievementAction::Delete(id) => match self.repo.remove_achievement(id) {
                Ok(()) => {
                    for list in self.achievements.values_mut() {
                        list.retain(|a| a.id != Some(id));
                    }
                    self.achievements.retain(|_, list| !list.is_empty());
                    self.info("Goal deleted.");
                }
                Err(e) => self.error(format!("Could not delete the goal: {e}")),
            },
            AchievementAction::Focus(id) => {
                if !self.achievement_focus.contains(&id)
                    && self.achievement_focus.len() < achievements_view::MAX_FOCUS
                {
                    self.achievement_focus.push(id);
                    self.achievements_page.selected_game = Some(id);
                    self.save_achievement_focus();
                }
            }
            AchievementAction::Unfocus(id) => {
                self.achievement_focus.retain(|g| *g != id);
                self.save_achievement_focus();
            }
            AchievementAction::OpenGame(id) => {
                self.page = Page::Library;
                self.request(PendingAction::Select(Some(id)));
            }
        }
    }

    /// Saves a new or changed achievement and updates the in-memory copy.
    fn save_achievement(&mut self, mut a: Achievement, message: String) {
        match self.repo.save_achievement(&mut a) {
            Ok(_) => {
                let list = self.achievements.entry(a.game_id).or_default();
                match list.iter_mut().find(|old| old.id == a.id) {
                    Some(old) => *old = a,
                    None => list.push(a),
                }
                self.info(message);
            }
            Err(e) => self.error(format!("Could not save: {e}")),
        }
    }

    fn save_achievement_focus(&mut self) {
        let value = self
            .achievement_focus
            .iter()
            .map(GameId::to_string)
            .collect::<Vec<_>>()
            .join(",");
        if let Err(e) = self.repo.set_setting(ACHIEVEMENT_FOCUS_SETTING, &value) {
            self.error(format!("Could not save settings: {e}"));
        }
    }

    /// Reads every Steam game's achievements from Steam's local cache and saves
    /// what changed, in one transaction. Local and read-only (see `achievements`).
    fn check_steam_achievements(&mut self) {
        let Some(steam) = crate::import::find_steam() else {
            self.error("No Steam install found on this PC.");
            return;
        };
        let steam_games: Vec<(GameId, u32)> = self
            .games
            .iter()
            .filter_map(|(id, g)| Some((*id, g.steam_app_id()?)))
            .collect();
        if steam_games.is_empty() {
            self.error(
                "None of your games has a Steam app id. Import them from Steam first (📥 Import).",
            );
            return;
        }
        let mut found = Vec::new();
        let mut problems = Vec::new();
        for (game_id, app_id) in &steam_games {
            match achievements::read_steam_achievements(&steam, *app_id) {
                Ok(Some(list)) if !list.is_empty() => {
                    found.push((*game_id, achievements::steam_rows(*game_id, &list)))
                }
                Ok(_) => {}
                Err(e) => problems.push(e),
            }
        }
        match self.repo.sync_steam_achievements(&found) {
            Ok((added, unlocked)) => {
                match self.repo.get_all_achievements() {
                    Ok(all) => self.achievements = all,
                    Err(e) => self.error(format!("Could not reload achievements: {e}")),
                }
                let mut message = format!(
                    "Checked {} Steam games: {} have achievements. {added} new achievement(s), {unlocked} newly unlocked.",
                    steam_games.len(),
                    found.len()
                );
                if !problems.is_empty() {
                    message += &format!(" {} file(s) couldn't be read.", problems.len());
                }
                self.info(message);
            }
            Err(e) => self.error(format!("Could not save Steam achievements: {e}")),
        }
    }

    fn details_panel(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            let Some(id) = self.selected_game else {
                ui.label("Nothing Selected");
                return;
            };
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(draft) = &mut self.draft {
                    let info = game_view::EditInfo {
                        platforms: &self.platforms,
                        tags: &self.tags,
                        stats: self.stats.get(&id).copied().unwrap_or_default(),
                        today: Self::today(),
                    };
                    match game_view::edit_form(ui, draft, &info, &mut self.edit_inputs) {
                        Some(EditAction::Save) => {
                            self.save_draft();
                        }
                        Some(EditAction::Cancel) => self.draft = None,
                        Some(EditAction::Delete) => self.confirm_delete = true,
                        None => {}
                    }
                } else if let Some(game) = self.games.get(&id) {
                    let today = Self::today();
                    let info = SessionInfo {
                        stats: self.stats.get(&id).copied().unwrap_or_default(),
                        timer: self.timers.get(&id).copied(),
                        timer_enabled: self.timer_enabled,
                        today,
                        now: Timestamp::now(),
                    };
                    match game_view::show_details(ui, game, &info, &self.platforms) {
                        Some(DetailAction::Play) => self.play(id),
                        Some(DetailAction::Edit) => {
                            self.draft = Some(game.clone());
                            self.edit_inputs = EditInputs::default();
                        }
                        Some(DetailAction::FilterByTag(tag)) => {
                            self.filter_expression = format!("tag:{tag}");
                            self.refresh_list();
                        }
                        Some(DetailAction::FilterByPlatform(name)) => {
                            self.filter_expression = library::platform_term(&name);
                            self.refresh_list();
                        }
                        Some(DetailAction::LogSession) => self.open_log_form(id, None),
                        Some(DetailAction::SetStatus(status)) => self.set_status(id, status),
                        Some(DetailAction::SetHidden(hidden)) => self.set_hidden(id, hidden),
                        Some(DetailAction::StartTimer(alarm)) => self.start_timer(id, alarm),
                        Some(DetailAction::StopTimer) => {
                            let started = self.timers.get(&id).map(|t| t.started);
                            self.open_log_form(id, started);
                        }
                        None => {}
                    }

                    ui.add_space(12.0);
                    let list = self
                        .sessions
                        .get(&id)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    match session_view::session_history(
                        ui,
                        list,
                        today,
                        &mut self.confirm_delete_session,
                    ) {
                        Some(HistoryAction::Edit(session_id)) => {
                            self.open_session_editor(id, session_id)
                        }
                        Some(HistoryAction::Delete(session_id)) => {
                            self.delete_session(id, session_id)
                        }
                        None => {}
                    }
                }
            });
        });
    }

    fn add_window(&mut self, ctx: &egui::Context) {
        if !self.add_form.open {
            return;
        }
        let mut open = true;
        let mut add = false;
        egui::Window::new("Add Games")
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("One title per line. Paste a whole list to add many at once.");
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut self.add_form.text)
                        .desired_rows(8)
                        .hint_text("Hollow Knight\nOuter Wilds\n…"),
                );
                if !edit.has_focus() && self.add_form.text.is_empty() {
                    edit.request_focus();
                }
                let titles = library::parse_bulk_titles(
                    &self.add_form.text,
                    self.games.values().map(|g| g.title.as_str()),
                );
                if !titles.duplicates.is_empty() {
                    ui.weak(format!(
                        "Already in your library (will be skipped): {}",
                        titles.duplicates.join(", ")
                    ));
                }
                ui.horizontal(|ui| {
                    let label = match titles.new.len() {
                        1 => "Add 1 game".to_owned(),
                        n => format!("Add {n} games"),
                    };
                    let ctrl_enter =
                        ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
                    if ui
                        .add_enabled(!titles.new.is_empty(), egui::Button::new(label))
                        .on_hover_text("Ctrl+Enter")
                        .clicked()
                        || (ctrl_enter && !titles.new.is_empty())
                    {
                        add = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.add_form = AddForm::default();
                    }
                });
            });
        if !open {
            self.add_form = AddForm::default();
        }
        if add {
            self.add_games();
        }
    }

    fn delete_window(&mut self, ctx: &egui::Context) {
        if !self.confirm_delete {
            return;
        }
        let title = self
            .selected_game
            .and_then(|id| self.games.get(&id))
            .map(|g| g.title.clone())
            .unwrap_or_default();
        egui::Window::new("Delete game?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!(
                    "Permanently delete \"{title}\" and all of its details?"
                ));
                let logged = self
                    .selected_game
                    .and_then(|id| self.stats.get(&id))
                    .map_or(0, |s| s.count);
                if logged > 0 {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Its {logged} logged session(s) will be deleted too."),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        self.confirm_delete = false;
                        self.delete_selected();
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_delete = false;
                    }
                });
            });
    }

    fn unsaved_window(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending else { return };
        let mut resolved = None;
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("You have unsaved changes to this game.");
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        resolved = Some(true);
                    }
                    if ui.button("Discard").clicked() {
                        resolved = Some(false);
                    }
                    if ui.button("Keep editing").clicked() {
                        self.pending = None;
                    }
                });
            });
        if let Some(save) = resolved {
            self.pending = None;
            if save && !self.save_draft() {
                return; // stay in the editor so the error can be fixed
            }
            self.draft = None;
            self.perform(action);
            if let PendingAction::CloseApp = action {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

/// Plays the system's "exclamation" sound (Windows only; silent elsewhere).
fn play_alert_sound() {
    #[cfg(windows)]
    // SAFETY: MessageBeep takes a plain flag, has no pointer arguments and
    // returns immediately (the sound plays asynchronously).
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(
            windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONEXCLAMATION,
        );
    }
}

impl eframe::App for GameTrackerApp {
    /// Runs every frame, including while the window is minimized or covered
    /// (e.g. by a fullscreen game), when `ui` is skipped. Alarms are checked
    /// here so they still go off then.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.check_alarms(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Ask before closing the window with unsaved edits.
        if ctx.input(|i| i.viewport().close_requested()) && self.has_unsaved_changes() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(PendingAction::CloseApp);
        }

        self.top_bar(ui);
        self.status_bar(ui);
        match self.page {
            Page::Library => {
                self.game_list_panel(ui);
                self.details_panel(ui);
            }
            Page::Sessions => self.sessions_panel(ui),
            Page::Achievements => self.achievements_panel(ui),
        }
        self.add_window(&ctx);
        self.import_window(&ctx);
        self.delete_window(&ctx);
        self.unsaved_window(&ctx);
        self.settings_window(&ctx);
        self.platform_window(&ctx);
        self.log_dialog(&ctx);

        // The alarm itself is raised in `logic`.
        if self.log_form.is_none() {
            self.alarm_window(&ctx);
        }
    }
}
