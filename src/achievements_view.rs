//! The Achievements page: Steam achievements (read from Steam's local cache)
//! and personal goals, side by side.
//!
//! Layout, top to bottom:
//! 1. Summary tiles (this year, all time, personal goals, weekly streak) and
//!    the "Check Steam" button.
//! 2. **Working on**: a handful of focused games (at most [`MAX_FOCUS`]) with
//!    progress bars and their next open goals, so a few games stay in view
//!    instead of the whole backlog.
//! 3. Charts, in the spirit of Steam's yearly report: a radar chart of unlocks
//!    per game or per category, and unlocks per month this year.
//! 4. One game's full list, where personal goals are added, ticked off and
//!    deleted. Steam achievements are read-only here.
//!
//! The page only returns [`AchievementAction`]s; the app saves them.

use std::collections::HashMap;
use std::f32::consts::TAU;

use eframe::egui::{self, Color32, Sense, Stroke, Vec2};
use jiff::civil::Date;

use crate::achievements::{
    self, Achievement, AchievementId, AchievementSource, Progress, RadarAxis, unlocks_per_month,
};
use crate::game_listing::{GameId, GameListing};
use crate::library;

/// How many games can be in "Working on". Few on purpose: it's a focus list.
pub const MAX_FOCUS: usize = 5;
/// Most axes the radar chart shows.
const RADAR_AXES: usize = 8;

/// Page state kept between frames.
#[derive(Default)]
pub struct AchievementsPage {
    /// The game whose list is shown at the bottom.
    pub selected_game: Option<GameId>,
    axis: RadarAxis,
    /// Radar over this year only (default) or all time.
    radar_all_time: bool,
    new_goal: NewGoal,
    /// An achievement awaiting a second click to delete.
    confirm_delete: Option<AchievementId>,
    hide_unlocked: bool,
    /// What's typed in the search box of the "+ Add a game" dropdown.
    focus_search: String,
    /// What's typed in the search box of the "Game:" dropdown.
    game_search: String,
}

#[derive(Default)]
struct NewGoal {
    title: String,
    category: String,
    description: String,
}

/// What the page needs from the app.
pub struct PageData<'a> {
    pub games: &'a HashMap<GameId, GameListing>,
    pub achievements: &'a HashMap<GameId, Vec<Achievement>>,
    pub focus: &'a [GameId],
    pub today: Date,
    /// False when no Steam install was found: the check button is disabled.
    pub steam_available: bool,
}

pub enum AchievementAction {
    CheckSteam,
    /// Tick a personal goal off (`true`) or reopen it.
    SetUnlocked(AchievementId, bool),
    AddGoal(Achievement),
    Delete(AchievementId),
    Focus(GameId),
    Unfocus(GameId),
    OpenGame(GameId),
}

pub fn achievements_page(
    ui: &mut egui::Ui,
    page: &mut AchievementsPage,
    data: &PageData,
) -> Option<AchievementAction> {
    let mut action = None;
    let all: Vec<&Achievement> = data.achievements.values().flatten().collect();

    ui.horizontal(|ui| {
        ui.heading("🏆 Achievements");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let check = ui
                .add_enabled(data.steam_available, egui::Button::new("🔄 Check Steam"))
                .on_hover_text(
                    "Reads the achievements of your games that have a Steam app id from Steam's files on this PC. \
                     They're as up to date as Steam's last sync; nothing is sent anywhere.",
                )
                .on_disabled_hover_text("No Steam install found on this PC");
            if check.clicked() {
                action = Some(AchievementAction::CheckSteam);
            }
        });
    });
    summary_tiles(ui, &all, data.today);
    ui.add_space(8.0);

    if let Some(a) = focus_section(ui, page, data) {
        action = Some(a);
    }
    ui.add_space(8.0);

    ui.horizontal_top(|ui| {
        ui.group(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.strong("Where your unlocks come from");
                    ui.selectable_value(&mut page.axis, RadarAxis::Game, "Games");
                    ui.selectable_value(&mut page.axis, RadarAxis::Category, "Categories")
                        .on_hover_text("Personal goals use the category you gave them; Steam achievements count as \"Steam\"");
                    ui.checkbox(&mut page.radar_all_time, "All time");
                });
                let since = (!page.radar_all_time).then(|| jiff::civil::date(data.today.year(), 1, 1));
                let values = achievements::radar_values(
                    all.iter().copied(),
                    page.axis,
                    since,
                    |id| data.games.get(&id).map(|g| g.title.clone()),
                    RADAR_AXES,
                );
                radar_chart(ui, &values);
            });
        });
        ui.group(|ui| {
            ui.vertical(|ui| {
                ui.strong(format!("Unlocked per month, {}", data.today.year()));
                month_bars(ui, &unlocks_per_month(all.iter().copied(), data.today.year()), data.today);
            });
        });
    });
    ui.add_space(8.0);

    if let Some(a) = game_section(ui, page, data) {
        action = Some(a);
    }
    action
}

fn summary_tiles(ui: &mut egui::Ui, all: &[&Achievement], today: Date) {
    let this_year = all
        .iter()
        .filter(|a| a.unlocked_on.is_some_and(|d| d.year() == today.year()))
        .count();
    let total = Progress::of(all.iter().copied());
    let personal = Progress::of(
        all.iter()
            .copied()
            .filter(|a| a.source == AchievementSource::Personal),
    );
    let (streak, current) = achievements::weekly_unlock_streak(all.iter().copied(), today);
    ui.horizontal_wrapped(|ui| {
        tile(
            ui,
            &this_year.to_string(),
            &format!("unlocked in {}", today.year()),
        );
        tile(
            ui,
            &format!("{} / {}", total.unlocked, total.total),
            "all time",
        );
        tile(
            ui,
            &format!("{} / {}", personal.unlocked, personal.total),
            "personal goals done",
        );
        tile(
            ui,
            &format!("{streak} wk"),
            if current {
                "best weekly streak (ongoing)"
            } else {
                "best weekly streak"
            },
        )
        .on_hover_text("Most weeks in a row with at least one unlock");
    });
}

fn tile(ui: &mut egui::Ui, value: &str, label: &str) -> egui::Response {
    ui.group(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(value).size(20.0).strong());
            ui.weak(label);
        });
    })
    .response
}

/// "Working on": the focused games with progress and their next open goals.
fn focus_section(
    ui: &mut egui::Ui,
    page: &mut AchievementsPage,
    data: &PageData,
) -> Option<AchievementAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.strong("Working on");
        ui.weak(format!(
            "(up to {MAX_FOCUS} games you're actively going for)"
        ));
        if data.focus.len() < MAX_FOCUS {
            let mut candidates: Vec<(&GameId, &GameListing)> = data
                .games
                .iter()
                .filter(|(id, _)| !data.focus.contains(id))
                .collect();
            // Games with achievements first, then by title.
            candidates.sort_by_key(|(id, g)| {
                (!data.achievements.contains_key(id), g.title.to_lowercase())
            });
            let items = candidates.into_iter().map(|(id, game)| {
                let progress = Progress::of(data.achievements.get(id).into_iter().flatten());
                let label = if progress.total > 0 {
                    format!("{}  ({}/{})", game.title, progress.unlocked, progress.total)
                } else {
                    game.title.clone()
                };
                (*id, game.title.as_str(), label)
            });
            if let Some(id) = searchable_game_combo(
                ui,
                "focus_add",
                "+ Add a game",
                &mut page.focus_search,
                None,
                items,
            ) {
                action = Some(AchievementAction::Focus(id));
            }
        }
    });
    if data.focus.is_empty() {
        ui.weak(
            "Pick a few games to keep in view here, with their progress and what's left to do.",
        );
        return action;
    }
    ui.horizontal_wrapped(|ui| {
        for id in data.focus {
            let Some(game) = data.games.get(id) else {
                continue;
            };
            let list = data
                .achievements
                .get(id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            ui.group(|ui| {
                ui.set_width(220.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .link(egui::RichText::new(&game.title).strong())
                            .on_hover_text("Show its list below")
                            .clicked()
                        {
                            page.selected_game = Some(*id);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("✖")
                                .on_hover_text("Stop focusing on this game")
                                .clicked()
                            {
                                action = Some(AchievementAction::Unfocus(*id));
                            }
                        });
                    });
                    let progress = Progress::of(list);
                    if progress.total == 0 {
                        ui.weak("No achievements or goals yet.");
                    } else {
                        ui.add(
                            egui::ProgressBar::new(progress.fraction())
                                .text(format!("{} / {}", progress.unlocked, progress.total))
                                .desired_width(210.0),
                        );
                    }
                    // Next up: open personal goals first (they're the ones you set), then Steam.
                    let mut open: Vec<&Achievement> =
                        list.iter().filter(|a| !a.is_unlocked()).collect();
                    open.sort_by_key(|a| a.source != AchievementSource::Personal);
                    for a in open.iter().take(3) {
                        if let Some(act) = achievement_row(ui, a, None) {
                            action = Some(act);
                        }
                    }
                    if open.len() > 3 {
                        ui.weak(format!("…and {} more", open.len() - 3));
                    }
                });
            });
        }
    });
    action
}

/// One achievement: a checkbox for personal goals (Steam ones show their state
/// but can't be changed), title, and optionally its date and delete button.
/// A dropdown of games with a search box at the top. `items` are
/// (id, title, label) in the order to show them when nothing is typed; typing
/// filters by title (best matches first, see [`library::match_rank`]) and Enter
/// picks the top match. Returns the game that was picked this frame.
fn searchable_game_combo<'a>(
    ui: &mut egui::Ui,
    id_salt: &str,
    selected_text: &str,
    query: &mut String,
    current: Option<GameId>,
    items: impl Iterator<Item = (GameId, &'a str, String)>,
) -> Option<GameId> {
    let mut picked = None;
    let shown = egui::ComboBox::from_id_salt(id_salt)
        .selected_text(selected_text)
        .height(300.0)
        // Clicking the search box mustn't close the dropdown; picking a game closes it below.
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(query)
                    .hint_text("🔍 Search games")
                    .desired_width(f32::INFINITY),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !edit.has_focus() {
                edit.request_focus();
            }
            let mut matches: Vec<(u8, GameId, String)> = items
                .filter_map(|(id, title, label)| {
                    library::match_rank(title, query).map(|r| (r, id, label))
                })
                .collect();
            matches.sort_by_key(|(r, ..)| *r); // stable: keeps the given order within a rank
            if enter {
                picked = matches.first().map(|(_, id, _)| *id);
            }
            ui.separator();
            if matches.is_empty() {
                ui.weak("No games match.");
            }
            for (_, id, label) in matches {
                if ui.selectable_label(current == Some(id), label).clicked() {
                    picked = Some(id);
                }
            }
            if picked.is_some() {
                ui.close();
            }
        });
    if shown.inner.is_none() {
        query.clear(); // closed: start fresh next time
    }
    picked
}

fn achievement_row(
    ui: &mut egui::Ui,
    a: &Achievement,
    confirm_delete: Option<&mut Option<AchievementId>>,
) -> Option<AchievementAction> {
    let mut action = None;
    let id = a.id?;
    ui.horizontal(|ui| {
        let mut done = a.is_unlocked();
        let personal = a.source == AchievementSource::Personal;
        let check = ui.add_enabled(personal, egui::Checkbox::without_text(&mut done));
        let check = if personal {
            check.on_hover_text(if a.is_unlocked() {
                "Mark as not done"
            } else {
                "Mark as done"
            })
        } else {
            check.on_disabled_hover_text("From Steam: use \"Check Steam\" to update")
        };
        if check.changed() {
            action = Some(AchievementAction::SetUnlocked(id, done));
        }
        let mut title = egui::RichText::new(&a.title);
        if a.is_unlocked() {
            title = title.weak();
        }
        let label = ui.label(title);
        if !a.description.is_empty() {
            label.on_hover_text(&a.description);
        }
        if !personal {
            ui.weak("Steam");
        } else if !a.category.is_empty() {
            ui.weak(&a.category);
        }
        if let Some(confirm) = confirm_delete {
            if let Some(day) = a.unlocked_on {
                ui.weak(day.strftime("%b %-d, %Y").to_string());
            }
            if personal {
                if *confirm == Some(id) {
                    if ui
                        .small_button("Delete?")
                        .on_hover_text("Click again to delete")
                        .clicked()
                    {
                        action = Some(AchievementAction::Delete(id));
                        *confirm = None;
                    }
                } else if ui
                    .small_button("✖")
                    .on_hover_text("Delete this goal")
                    .clicked()
                {
                    *confirm = Some(id);
                }
            }
        }
    });
    action
}

/// One game's full list and the "new goal" form.
fn game_section(
    ui: &mut egui::Ui,
    page: &mut AchievementsPage,
    data: &PageData,
) -> Option<AchievementAction> {
    let mut action = None;
    ui.separator();
    ui.horizontal(|ui| {
        ui.strong("Game:");
        let mut games: Vec<(&GameId, &GameListing)> = data.games.iter().collect();
        games.sort_by_key(|(id, g)| (!data.achievements.contains_key(id), g.title.to_lowercase()));
        let selected = page
            .selected_game
            .and_then(|id| data.games.get(&id))
            .map_or("Pick a game", |g| g.title.as_str());
        let items = games
            .into_iter()
            .map(|(id, game)| (*id, game.title.as_str(), game.title.clone()));
        if let Some(id) = searchable_game_combo(
            ui,
            "achievement_game",
            selected,
            &mut page.game_search,
            page.selected_game,
            items,
        ) {
            page.selected_game = Some(id);
        }
        if let Some(id) = page.selected_game.filter(|id| data.games.contains_key(id)) {
            if ui.small_button("Show in library").clicked() {
                action = Some(AchievementAction::OpenGame(id));
            }
            if !data.focus.contains(&id)
                && data.focus.len() < MAX_FOCUS
                && ui.small_button("Add to Working on").clicked()
            {
                action = Some(AchievementAction::Focus(id));
            }
        }
        ui.checkbox(&mut page.hide_unlocked, "Hide unlocked");
    });
    let Some(game_id) = page.selected_game.filter(|id| data.games.contains_key(id)) else {
        ui.weak("Pick a game to see its achievements and set your own goals.");
        return action;
    };

    // New personal goal.
    ui.group(|ui| {
        ui.label("New goal, e.g. \"Under 1:50 on Rainbow Road\" or \"Find every collectible in world 3\"");
        ui.horizontal(|ui| {
            let title = ui.add(egui::TextEdit::singleline(&mut page.new_goal.title).hint_text("Goal").desired_width(260.0));
            ui.add(
                egui::TextEdit::singleline(&mut page.new_goal.category)
                    .hint_text("Category (optional)")
                    .desired_width(140.0),
            )
            .on_hover_text("Groups goals in the chart, e.g. Time trial, Collection, Story, Challenge");
            ui.add(
                egui::TextEdit::singleline(&mut page.new_goal.description)
                    .hint_text("Notes (optional)")
                    .desired_width(200.0),
            );
            let enter = title.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = !page.new_goal.title.trim().is_empty();
            if (ui.add_enabled(ready, egui::Button::new("Add goal")).clicked() || enter) && ready {
                let goal = std::mem::take(&mut page.new_goal);
                let mut a = Achievement::personal(game_id, goal.title.trim().to_owned());
                a.category = goal.category.trim().to_owned();
                a.description = goal.description.trim().to_owned();
                // Keep the category for the next goal: they often come in groups.
                page.new_goal.category = a.category.clone();
                action = Some(AchievementAction::AddGoal(a));
            }
        });
    });

    let list = data
        .achievements
        .get(&game_id)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let progress = Progress::of(list);
    if progress.total == 0 {
        ui.weak("No achievements yet. Add a goal above, or use Check Steam if it's a Steam game.");
        return action;
    }
    ui.add(
        egui::ProgressBar::new(progress.fraction())
            .text(format!(
                "{} of {} unlocked",
                progress.unlocked, progress.total
            ))
            .desired_width(400.0),
    );
    // Open ones first, personal before Steam; unlocked ones newest first.
    let mut sorted: Vec<&Achievement> = list
        .iter()
        .filter(|a| !(page.hide_unlocked && a.is_unlocked()))
        .collect();
    sorted.sort_by(|a, b| {
        a.is_unlocked()
            .cmp(&b.is_unlocked())
            .then_with(|| b.unlocked_on.cmp(&a.unlocked_on))
            .then_with(|| {
                (a.source != AchievementSource::Personal)
                    .cmp(&(b.source != AchievementSource::Personal))
            })
    });
    for a in sorted {
        if let Some(act) = achievement_row(ui, a, Some(&mut page.confirm_delete)) {
            action = Some(act);
        }
    }
    action
}

/// A radar ("spider") chart: one axis per entry, scaled to the largest value.
/// Needs at least three axes to be a shape; with fewer it says so.
fn radar_chart(ui: &mut egui::Ui, values: &[(String, usize)]) {
    const SIZE: f32 = 280.0;
    if values.len() < 3 {
        ui.add_space(8.0);
        ui.weak("The chart appears once unlocks come from at least three games (or categories).");
        for (name, count) in values {
            ui.label(format!("{name}: {count}"));
        }
        return;
    }
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(SIZE), Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = SIZE / 2.0 - 46.0; // room for labels
    let max = values.iter().map(|(_, v)| *v).max().unwrap_or(1).max(1) as f32;
    let n = values.len();
    let point = |i: usize, r: f32| {
        let angle = TAU * i as f32 / n as f32 - TAU / 4.0; // first axis points up
        center + Vec2::angled(angle) * r
    };
    let grid = Stroke::new(1.0, ui.visuals().weak_text_color().gamma_multiply(0.5));
    for ring in 1..=4 {
        let r = radius * ring as f32 / 4.0;
        let ring: Vec<_> = (0..n).map(|i| point(i, r)).collect();
        painter.add(egui::Shape::closed_line(ring, grid));
    }
    let font = egui::FontId::proportional(11.0);
    let text_color = ui.visuals().text_color();
    for (i, (name, count)) in values.iter().enumerate() {
        painter.line_segment([center, point(i, radius)], grid);
        let label_pos = point(i, radius + 8.0);
        let align = match label_pos.x - center.x {
            dx if dx > 4.0 => egui::Align2::LEFT_CENTER,
            dx if dx < -4.0 => egui::Align2::RIGHT_CENTER,
            _ if label_pos.y < center.y => egui::Align2::CENTER_BOTTOM,
            _ => egui::Align2::CENTER_TOP,
        };
        let short: String = if name.chars().count() > 16 {
            name.chars().take(15).chain(['…']).collect()
        } else {
            name.clone()
        };
        painter.text(
            label_pos,
            align,
            format!("{short} ({count})"),
            font.clone(),
            text_color,
        );
    }
    let accent = ui.visuals().selection.bg_fill;
    let shape: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(i, (_, v))| point(i, radius * (*v as f32 / max)))
        .collect();
    // Filled as a fan of triangles from the center: the outline needn't be convex.
    let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 90);
    for i in 0..n {
        painter.add(egui::Shape::convex_polygon(
            vec![center, shape[i], shape[(i + 1) % n]],
            fill,
            Stroke::NONE,
        ));
    }
    painter.add(egui::Shape::closed_line(
        shape.clone(),
        Stroke::new(2.0, accent),
    ));
    for p in &shape {
        painter.circle_filled(*p, 3.0, accent);
    }
    response.on_hover_text(
        values
            .iter()
            .map(|(n, v)| format!("{n}: {v}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// Twelve bars, January to December. Months after the current one are faint.
fn month_bars(ui: &mut egui::Ui, months: &[usize; 12], today: Date) {
    const W: f32 = 22.0;
    const H: f32 = 200.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(W * 12.0 + 8.0, H + 36.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let max = months.iter().copied().max().unwrap_or(0).max(1) as f32;
    let accent = ui.visuals().selection.bg_fill;
    let font = egui::FontId::proportional(10.0);
    let text_color = ui.visuals().text_color();
    for (i, count) in months.iter().enumerate() {
        let x = rect.min.x + 4.0 + W * i as f32;
        let bottom = rect.min.y + 14.0 + H;
        let height = H * (*count as f32 / max);
        let bar = egui::Rect::from_min_max(
            egui::pos2(x + 3.0, bottom - height),
            egui::pos2(x + W - 3.0, bottom),
        );
        let future = i as i8 >= today.month();
        painter.rect_filled(
            bar,
            2.0,
            if future {
                accent.gamma_multiply(0.3)
            } else {
                accent
            },
        );
        if *count > 0 {
            painter.text(
                egui::pos2(x + W / 2.0, bar.min.y - 1.0),
                egui::Align2::CENTER_BOTTOM,
                count.to_string(),
                font.clone(),
                text_color,
            );
        }
        let initial = ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"][i];
        painter.text(
            egui::pos2(x + W / 2.0, bottom + 3.0),
            egui::Align2::CENTER_TOP,
            initial,
            font.clone(),
            text_color,
        );
    }
}
