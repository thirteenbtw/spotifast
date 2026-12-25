//! The Stats page: listening statistics from stats.fm for the profile named
//! in Settings, over the last four weeks, six months, or all time.

use egui::{Align, CornerRadius, Frame, Layout, Margin, Sense, Stroke, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Loadable, Page};
use crate::statsfm::{Entry, Range};
use crate::theme::{self, Icon};

use super::widgets;

/// How to bring one's Spotify history into stats.fm.
const IMPORT_HELP: &str = "https://support.spotistats.app/import";

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    ui.add_space(8.0);
    theme::text(
        ui,
        gettext(locale, "Stats"),
        theme::bold(28.0),
        palette.text,
    );
    if app
        .settings
        .statsfm_user
        .as_deref()
        .and_then(crate::statsfm::user_id)
        .is_none()
    {
        widgets::empty_state(
            ui,
            &palette,
            Icon::TrendingUp,
            &gettext(locale, "Connect stats.fm"),
            &gettext(
                locale,
                "Type your stats.fm profile name in Settings to see your top songs, artists and albums here.",
            ),
        );
        ui.vertical_centered(|ui| {
            if theme::pill_button(ui, &palette, &gettext(locale, "Open Settings"), true).clicked() {
                app.actions.push(Action::Open(Page::Settings));
            }
        });
        return;
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for range in Range::ALL {
            let label = match range {
                Range::Weeks => gettext(locale, "Last 4 weeks"),
                Range::Months => gettext(locale, "Last 6 months"),
                Range::Lifetime => gettext(locale, "All time"),
            };
            if theme::soft_button(ui, &palette, None, &label, app.statsfm_range == range).clicked()
            {
                app.actions.push(Action::SetStatsRange(range));
            }
        }
    });
    ui.add_space(12.0);
    let stats = match &app.statsfm {
        Loadable::NotLoaded | Loadable::Loading => {
            widgets::loading_row(ui, &palette, locale);
            return;
        }
        Loadable::Failed(error) => {
            let error = error.clone();
            theme::text(ui, error, theme::regular(13.0), palette.secondary);
            ui.add_space(8.0);
            if theme::pill_button(ui, &palette, &gettext(locale, "Try again"), false).clicked() {
                app.actions.push(Action::ReloadStats);
            }
            return;
        }
        Loadable::Loaded(stats) => stats.clone(),
    };

    theme::subtle(ui, &palette, &stats.profile.name);
    ui.add_space(10.0);
    // The totals, as four tiles in a row that wraps on a narrow window.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        let minutes = stats.totals.played_ms / 60_000;
        for (value, label) in [
            (thousands(minutes), gettext(locale, "minutes listened")),
            (thousands(stats.totals.streams), gettext(locale, "streams")),
            (
                thousands(stats.totals.tracks),
                gettext(locale, "different songs"),
            ),
            (
                thousands(stats.totals.artists),
                gettext(locale, "different artists"),
            ),
        ] {
            Frame::new()
                .fill(
                    palette
                        .surface
                        .gamma_multiply(if palette.dark { 0.7 } else { 1.0 }),
                )
                .stroke(Stroke::new(1.0, palette.outline))
                .corner_radius(CornerRadius::same(theme::RADIUS + 2))
                .inner_margin(Margin::symmetric(18, 14))
                .show(ui, |ui| {
                    ui.set_min_width(150.0);
                    ui.vertical(|ui| {
                        theme::text(ui, value, theme::bold(26.0), palette.text);
                        theme::text(ui, label, theme::regular(13.0), palette.secondary);
                    });
                });
        }
    });
    ui.add_space(16.0);

    if stats.lacks_counts() {
        ui.horizontal_wrapped(|ui| {
            theme::subtle(
                ui,
                &palette,
                &gettext(
                    locale,
                    "stats.fm shows how often you played each song only after you import your Spotify history.",
                ),
            );
            let how = theme::link(
                ui,
                gettext(locale, "How to import it"),
                theme::regular(13.0),
                palette.accent,
            );
            if how.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(IMPORT_HELP));
            }
        });
        ui.add_space(12.0);
    }

    if !stats.artists.is_empty() {
        widgets::shelf(
            ui,
            &palette,
            locale,
            "stats-artists",
            &gettext(locale, "Top artists"),
            |ui| {
                for entry in &stats.artists {
                    let card = widgets::card(
                        ui,
                        app,
                        entry.image.as_deref(),
                        &format!("{}. {}", entry.position, entry.name),
                        &streams_label(app, entry),
                        widgets::CardCover::portrait(false),
                    );
                    if let Some(id) = &entry.spotify_id {
                        if card.play {
                            app.actions.push(Action::PlayContext {
                                uri: format!("spotify:artist:{id}"),
                                offset_uri: None,
                                offset_index: None,
                            });
                        } else if card.clicked {
                            app.actions.push(Action::Open(Page::Artist(id.clone())));
                        }
                    }
                }
            },
        );
    }
    if !stats.albums.is_empty() {
        widgets::shelf(
            ui,
            &palette,
            locale,
            "stats-albums",
            &gettext(locale, "Top albums"),
            |ui| {
                for entry in &stats.albums {
                    let card = widgets::card(
                        ui,
                        app,
                        entry.image.as_deref(),
                        &format!("{}. {}", entry.position, entry.name),
                        &entry.subtitle,
                        widgets::CardCover::square(false),
                    );
                    if let Some(id) = &entry.spotify_id {
                        if card.play {
                            app.actions.push(Action::PlayContext {
                                uri: format!("spotify:album:{id}"),
                                offset_uri: None,
                                offset_index: None,
                            });
                        } else if card.clicked {
                            app.actions.push(Action::Open(Page::Album(id.clone())));
                        }
                    }
                }
            },
        );
    }
    if !stats.tracks.is_empty() {
        ui.add_space(8.0);
        theme::section_title(ui, &palette, &gettext(locale, "Top songs"));
        ui.add_space(6.0);
        // A click plays the song, and the songs after it in the list.
        let uris: Vec<String> = stats
            .tracks
            .iter()
            .filter_map(|entry| entry.spotify_id.as_ref())
            .map(|id| format!("spotify:track:{id}"))
            .collect();
        for entry in &stats.tracks {
            let clicked = track_row(app, ui, entry);
            if clicked
                && let Some(id) = &entry.spotify_id
                && let Some(index) = uris.iter().position(|uri| uri.ends_with(id.as_str()))
            {
                app.actions.push(Action::PlayUris {
                    uris: uris.clone(),
                    index: index as u32,
                });
            }
        }
    }
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        theme::subtle(ui, &palette, &gettext(locale, "Statistics from"));
        if theme::link(ui, "stats.fm", theme::semibold(13.0), palette.secondary).clicked()
            && let Some(user) = app
                .settings
                .statsfm_user
                .as_deref()
                .and_then(crate::statsfm::user_id)
        {
            app.actions
                .push(Action::OpenUrl(format!("https://stats.fm/{user}")));
        }
    });
}

/// One song of the top list: its place, cover, name and artists, and how
/// often and how long it was played. True when it was clicked.
fn track_row(app: &mut App, ui: &mut egui::Ui, entry: &Entry) -> bool {
    let palette = app.palette;
    let height = 56.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), palette.surface_hover);
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(10.0, 4.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 12.0;
    let place = format!("{}", entry.position);
    row.allocate_ui_with_layout(
        vec2(28.0, height),
        Layout::right_to_left(Align::Center),
        |ui| {
            theme::text(ui, place, theme::semibold(14.0), palette.secondary);
        },
    );
    widgets::cover(
        &mut row,
        &palette,
        entry.image.as_deref(),
        44.0,
        4.0,
        Icon::Music,
    );
    let plays = streams_label(app, entry);
    let room = (row.available_width() - 180.0).max(60.0);
    row.allocate_ui_with_layout(vec2(room, height), Layout::top_down(Align::Min), |ui| {
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(&entry.name)
                    .font(theme::semibold(14.0))
                    .color(palette.text),
            )
            .truncate(),
        );
        ui.add(
            egui::Label::new(
                egui::RichText::new(&entry.subtitle)
                    .font(theme::regular(12.5))
                    .color(palette.secondary),
            )
            .truncate(),
        );
    });
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        theme::text(ui, plays, theme::regular(13.0), palette.secondary);
    });
    response.clicked()
}

/// "17 streams · 76 min", as much as stats.fm told. It counts single songs,
/// artists and albums only for profiles that imported their Spotify history,
/// so without a count there is nothing to say, not zero.
fn streams_label(app: &App, entry: &Entry) -> String {
    if entry.streams == 0 {
        return String::new();
    }
    let streams = format!(
        "{} {}",
        thousands(entry.streams),
        gettext(app.locale, "streams")
    );
    if entry.played_ms > 0 {
        format!(
            "{streams} · {} {}",
            thousands(entry.played_ms / 60_000),
            gettext(app.locale, "min")
        )
    } else {
        streams
    }
}

/// `value` with thin spaces between each group of three digits.
fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn large_numbers_are_grouped_by_thousands() {
        assert_eq!(super::thousands(7), "7");
        assert_eq!(super::thousands(1234), "1\u{2009}234");
        assert_eq!(super::thousands(7_224_779), "7\u{2009}224\u{2009}779");
    }
}
