//! The Sessions page (#52): an activity heatmap and a log of every game's sessions.

use std::collections::BTreeMap;

use eframe::egui::{self, Color32, Sense, Stroke, StrokeKind, Vec2};
use jiff::{ToSpan, civil::Date};

use crate::activity::{
    self, DateRange, DayTotal, LEVEL_LIMITS, MAX_LEVEL, RangeSummary, Streaks, week_start,
};
use crate::game_listing::{GameId, format_playtime};
use crate::session_view::enjoyment_dots;
use crate::sessions::{
    MAX_ENJOYMENT, Session, SessionId, SessionSource, format_date, format_time, relative_day,
};

/// How many log rows are shown before "Show more".
const LOG_PAGE: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RangeChoice {
    #[default]
    PastYear,
    Year(i16),
}

impl RangeChoice {
    fn label(self) -> String {
        match self {
            RangeChoice::PastYear => "Past year".to_owned(),
            RangeChoice::Year(y) => y.to_string(),
        }
    }

    fn range(self, today: Date) -> DateRange {
        match self {
            RangeChoice::PastYear => DateRange::past_year(today),
            RangeChoice::Year(y) => DateRange::year(y, today),
        }
    }
}

/// The page's state, kept between frames.
pub struct SessionsPage {
    pub range: RangeChoice,
    /// Show only this day's sessions in the log (set by clicking the heatmap).
    pub day: Option<Date>,
    /// Show only sessions of games whose title contains this.
    pub game_filter: String,
    /// Log rows shown.
    pub shown: usize,
}

impl Default for SessionsPage {
    fn default() -> Self {
        Self {
            range: RangeChoice::default(),
            day: None,
            game_filter: String::new(),
            shown: LOG_PAGE,
        }
    }
}

pub enum PageAction {
    /// Show this game in the library.
    OpenGame(GameId),
    Edit(GameId, SessionId),
    Delete(GameId, SessionId),
}

/// One row of the log: a session and its game's title.
pub struct LogEntry<'a> {
    pub session: &'a Session,
    pub title: &'a str,
}

/// Shows the page. `entries` must be newest first.
pub fn sessions_page(
    ui: &mut egui::Ui,
    page: &mut SessionsPage,
    entries: &[LogEntry],
    today: Date,
    confirm_delete: &mut Option<SessionId>,
) -> Option<PageAction> {
    let days = activity::daily_totals(entries.iter().map(|e| e.session));
    let range = page.range.range(today);

    ui.horizontal(|ui| {
        ui.heading("Sessions");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            egui::ComboBox::from_id_salt("activity_range")
                .selected_text(page.range.label())
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut page.range,
                        RangeChoice::PastYear,
                        RangeChoice::PastYear.label(),
                    );
                    for year in activity::years_with_sessions(&days) {
                        let choice = RangeChoice::Year(year);
                        ui.selectable_value(&mut page.range, choice, choice.label());
                    }
                });
        });
    });

    if entries.is_empty() {
        ui.add_space(8.0);
        ui.weak(
            "No sessions yet. Use 📝 Log session at the top to record some play. \
             Each day you play fills in a square here.",
        );
        return None;
    }

    summary_row(
        ui,
        activity::summarize_range(&days, range),
        activity::weekly_streaks(&days, today),
    );
    ui.add_space(6.0);
    // Squares shrink to fit; if they still don't, the newest weeks show first.
    let step = ((ui.available_width() - LABEL_W) / range.weeks() as f32).clamp(MIN_STEP, MAX_STEP);
    egui::ScrollArea::horizontal()
        .id_salt("heatmap_scroll")
        .stick_to_right(true)
        .show(ui, |ui| {
            if let Some(clicked) = heatmap(ui, &days, range, page.day, step) {
                page.day = (page.day != Some(clicked)).then_some(clicked);
                page.shown = LOG_PAGE;
            }
        });
    legend(ui);

    ui.add_space(10.0);
    ui.separator();
    session_log(ui, page, entries, today, confirm_delete)
}

fn summary_row(ui: &mut egui::Ui, summary: RangeSummary, streaks: Streaks) {
    ui.horizontal_wrapped(|ui| {
        let sessions = match summary.sessions {
            1 => "1 session".to_owned(),
            n => format!("{n} sessions"),
        };
        let days = match summary.active_days {
            1 => "1 day".to_owned(),
            n => format!("{n} days"),
        };
        ui.label(format!(
            "{sessions} · {} · played on {days}",
            format_playtime(summary.minutes)
        ));
        ui.separator();
        let weeks = |n: u32| {
            if n == 1 {
                "1 week".to_owned()
            } else {
                format!("{n} weeks")
            }
        };
        if streaks.current > 0 {
            ui.label(
                egui::RichText::new(format!("🔥 {} in a row", weeks(streaks.current))).strong(),
            )
            .on_hover_text("Weeks in a row with at least one session logged");
        } else {
            ui.weak("No weekly streak yet");
        }
        if streaks.longest > streaks.current {
            ui.weak(format!("(best: {})", weeks(streaks.longest)));
        }
        if streaks.current > 0 && !streaks.this_week_done {
            ui.weak("· log a session this week to keep it going");
        }
    });
}

/// Distance between squares: as large as fits, within these limits.
const MIN_STEP: f32 = 9.0;
const MAX_STEP: f32 = 15.0;
const LABEL_W: f32 = 30.0;
const LABEL_H: f32 = 16.0;

/// Shade for a heatmap level, in GitHub's greens.
fn level_color(level: u8, dark: bool) -> Color32 {
    let (light, dark_mode) = match level {
        0 => ((235, 237, 240), (45, 51, 59)),
        1 => ((155, 233, 168), (14, 68, 41)),
        2 => ((64, 196, 99), (0, 109, 50)),
        3 => ((48, 161, 78), (38, 166, 65)),
        _ => ((33, 110, 57), (57, 211, 83)),
    };
    let (r, g, b) = if dark { dark_mode } else { light };
    Color32::from_rgb(r, g, b)
}

/// One square per day, a column per week (Sunday at the top). Returns a day
/// that was clicked.
fn heatmap(
    ui: &mut egui::Ui,
    days: &BTreeMap<Date, DayTotal>,
    range: DateRange,
    selected: Option<Date>,
    step: f32,
) -> Option<Date> {
    let cell_size = (step * 0.8).round();
    let weeks = range.weeks();
    let size = Vec2::new(LABEL_W + weeks as f32 * step, LABEL_H + 7.0 * step);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(rect);
    let dark = ui.visuals().dark_mode;
    let text_color = ui.visuals().weak_text_color();
    let font = egui::FontId::proportional(10.0);
    let origin = rect.min + Vec2::new(LABEL_W, LABEL_H);

    for (row, name) in [(1, "Mon"), (3, "Wed"), (5, "Fri")] {
        let y = origin.y + row as f32 * step + cell_size / 2.0;
        painter.text(
            egui::pos2(rect.min.x, y),
            egui::Align2::LEFT_CENTER,
            name,
            font.clone(),
            text_color,
        );
    }

    let first_week = week_start(range.first);
    let mut clicked = None;
    let mut last_month_label: Option<(i8, usize)> = None;
    for col in 0..weeks {
        let week = first_week.saturating_add((col as i64).weeks());
        let x = origin.x + col as f32 * step;

        // Month name above the first column of each month (skipped when it
        // would crowd the previous label).
        let first_shown = (0..7)
            .map(|r| week.saturating_add((r as i64).days()))
            .find(|d| range.contains(*d));
        if let Some(day) = first_shown
            && last_month_label.is_none_or(|(m, c)| m != day.month() && col >= c + 3)
        {
            let name = day.strftime("%b").to_string();
            painter.text(
                egui::pos2(x, rect.min.y),
                egui::Align2::LEFT_TOP,
                name,
                font.clone(),
                text_color,
            );
            last_month_label = Some((day.month(), col));
        }

        for row in 0..7 {
            let day = week.saturating_add((row as i64).days());
            if !range.contains(day) {
                continue;
            }
            let cell = egui::Rect::from_min_size(
                egui::pos2(x, origin.y + row as f32 * step),
                Vec2::splat(cell_size),
            );
            let total = days.get(&day).copied().unwrap_or_default();
            painter.rect_filled(cell, 2.0, level_color(activity::level(total.minutes), dark));
            if selected == Some(day) {
                painter.rect_stroke(
                    cell.expand(1.0),
                    2.0,
                    Stroke::new(1.5, ui.visuals().strong_text_color()),
                    StrokeKind::Outside,
                );
            }
            let response = ui.interact(cell, ui.id().with(("heatmap_day", day)), Sense::click());
            let response = response.on_hover_text(day_tooltip(day, total));
            if response.hovered() {
                painter.rect_stroke(
                    cell,
                    2.0,
                    Stroke::new(1.0, ui.visuals().text_color()),
                    StrokeKind::Inside,
                );
            }
            if response.clicked() {
                clicked = Some(day);
            }
        }
    }
    clicked
}

fn day_tooltip(day: Date, total: DayTotal) -> String {
    let date = format_date(day);
    match total.sessions {
        0 => format!("{date}\nNothing logged"),
        1 => format!("{date}\n{} in 1 session", format_playtime(total.minutes)),
        n => format!("{date}\n{} in {n} sessions", format_playtime(total.minutes)),
    }
}

fn legend(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.add_space(LABEL_W - 3.0);
        const CELL: f32 = 11.0;
        ui.weak("Less");
        let dark = ui.visuals().dark_mode;
        let limits = |i: usize| format_playtime(LEVEL_LIMITS[i]);
        for level in 0..=MAX_LEVEL {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(CELL), Sense::hover());
            ui.painter()
                .rect_filled(rect, 2.0, level_color(level, dark));
            let meaning = match level {
                0 => "Nothing logged".to_owned(),
                1 => format!("Under {}", limits(0)),
                2 => format!("{} to {}", limits(0), limits(1)),
                3 => format!("{} to {}", limits(1), limits(2)),
                _ => format!("{} or more", limits(2)),
            };
            response.on_hover_text(meaning);
        }
        ui.weak("More");
        ui.add_space(8.0);
        ui.weak("Click a day to see its sessions.");
    });
}

fn session_log(
    ui: &mut egui::Ui,
    page: &mut SessionsPage,
    entries: &[LogEntry],
    today: Date,
    confirm_delete: &mut Option<SessionId>,
) -> Option<PageAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.strong("Log");
        let filter = ui.add(
            egui::TextEdit::singleline(&mut page.game_filter)
                .hint_text("Filter by game")
                .desired_width(180.0),
        );
        if filter.changed() {
            page.shown = LOG_PAGE;
        }
        if let Some(day) = page.day {
            ui.group(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(format_date(day));
                if ui
                    .small_button("✖")
                    .on_hover_text("Show all days")
                    .clicked()
                {
                    page.day = None;
                }
            });
        }
    });

    let needle = page.game_filter.trim().to_lowercase();
    let matching: Vec<&LogEntry> = entries
        .iter()
        .filter(|e| page.day.is_none_or(|d| e.session.played_on == d))
        .filter(|e| needle.is_empty() || e.title.to_lowercase().contains(&needle))
        .collect();
    if matching.is_empty() {
        ui.weak("No sessions match.");
        return None;
    }
    let total: u64 = matching.iter().map(|e| u64::from(e.session.minutes)).sum();
    ui.weak(format!(
        "{} shown · {}",
        matching.len(),
        format_playtime(total)
    ));

    egui::Grid::new("all_sessions")
        .num_columns(7)
        .striped(true)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            let mut previous_day = None;
            for entry in matching.iter().take(page.shown) {
                let s = entry.session;
                let Some(id) = s.id else { continue };
                // The date only on the first session of each day, like a diary.
                if previous_day == Some(s.played_on) {
                    ui.label("");
                } else {
                    ui.label(format_date(s.played_on))
                        .on_hover_text(relative_day(s.played_on, today));
                }
                previous_day = Some(s.played_on);
                match s.start_time {
                    Some(t) => ui.label(format_time(t)).on_hover_text("Started at"),
                    None => ui.weak("—").on_hover_text("Start time not recorded"),
                };
                if ui
                    .link(entry.title)
                    .on_hover_text("Show this game in the library")
                    .clicked()
                {
                    action = Some(PageAction::OpenGame(s.game_id));
                }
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
                            action = Some(PageAction::Delete(s.game_id, id));
                        }
                        if ui.small_button("Keep").clicked() {
                            *confirm_delete = None;
                        }
                    } else {
                        if ui.small_button("✏").on_hover_text("Edit").clicked() {
                            action = Some(PageAction::Edit(s.game_id, id));
                        }
                        if ui.small_button("✖").on_hover_text("Delete").clicked() {
                            *confirm_delete = Some(id);
                        }
                    }
                });
                ui.end_row();
            }
        });
    if matching.len() > page.shown
        && ui
            .button(format!("Show more ({} left)", matching.len() - page.shown))
            .clicked()
    {
        page.shown += LOG_PAGE;
    }
    action
}
