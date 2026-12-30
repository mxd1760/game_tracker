//! A text box that suggests names that already exist (#49), so reusing a tag or
//! platform takes a letter or two while a new one is typed out as usual.

use eframe::egui;

use crate::library::rank_matches;

/// At most this many suggestions are shown at once.
const SHOWN: usize = 8;

/// A single-line box for adding a name, with matching existing names shown as
/// buttons below it, best first.
///
/// - Tab completes the box to the first suggestion.
/// - Enter adds what's typed. A name that already exists, in any case, is
///   returned with its existing spelling, so tags don't split by case.
/// - Clicking a suggestion adds it.
///
/// `existing` holds the names that could be added, best first (e.g. most used),
/// without those the game already has. Returns the name to add; the box is then
/// cleared and keeps the focus for the next one.
pub fn name_input(
    ui: &mut egui::Ui,
    id_salt: &str,
    input: &mut String,
    hint: &str,
    existing: &[&str],
) -> Option<String> {
    let typed = input.trim().to_owned();
    let matches = rank_matches(existing, &typed);
    let mut add = None;

    ui.horizontal(|ui| {
        let completion = completion(&typed, &matches);
        let edit = egui::TextEdit::singleline(input)
            .id_salt(id_salt)
            .hint_text(hint)
            .desired_width(200.0)
            // Only keep Tab while it has something to complete; otherwise it
            // moves to the next field as usual.
            .lock_focus(completion.is_some())
            .show(ui)
            .response;
        if let Some(full) = completion
            && edit.has_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Tab))
        {
            *input = full.to_owned();
            cursor_to_end(ui.ctx(), edit.id, input);
        }

        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let exact = existing.iter().find(|n| same_name(n, &typed));
        let label = if exact.is_some() || typed.is_empty() {
            "Add"
        } else {
            "Add new"
        };
        let button = ui
            .add_enabled(!typed.is_empty(), egui::Button::new(label))
            .on_hover_text("Enter");
        if button.clicked() || (enter && !typed.is_empty()) {
            add = Some(exact.map_or_else(|| typed.clone(), |n| (*n).to_owned()));
            if enter {
                edit.request_focus();
            }
        }
        if add.is_some() {
            return;
        }
        // Keep typing: let the user know Tab works.
        if completion.is_some() && edit.has_focus() {
            ui.weak("Tab to complete");
        }
    });

    if !matches.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for name in matches.iter().take(SHOWN) {
                if ui.small_button(format!("+ {name}")).clicked() {
                    add = Some((*name).to_owned());
                }
            }
            if matches.len() > SHOWN {
                ui.weak(format!("+{} more, keep typing", matches.len() - SHOWN));
            }
        });
    }

    if add.is_some() {
        input.clear();
    }
    add
}

/// What Tab would complete `typed` to: the best match, unless nothing is typed
/// or it's already complete.
pub fn completion<'a>(typed: &str, matches: &[&'a str]) -> Option<&'a str> {
    let first = *matches.first()?;
    (!typed.trim().is_empty() && !same_name(first, typed)).then_some(first)
}

/// Names are the same if they differ only in case and surrounding spaces.
fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Moves a text box's cursor to the end, e.g. after completing its text.
pub fn cursor_to_end(ctx: &egui::Context, id: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
        let end = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ctx, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_completes_to_the_best_match_only_when_it_adds_something() {
        let matches = ["platformer", "puzzle"];
        assert_eq!(completion("p", &matches), Some("platformer"));
        assert_eq!(
            completion(" PLATFORMER ", &matches),
            None,
            "already complete"
        );
        assert_eq!(completion("", &matches), None);
        assert_eq!(completion("p", &[]), None);
    }
}
