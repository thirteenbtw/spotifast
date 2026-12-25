//! The words of the playing track, in a side panel that follows the song.

use egui::{Align, Color32, Frame, Layout, Margin, Rect, Sense, UiBuilder, pos2, vec2};

use crate::app::{App, NowPlaying};
use crate::i18n::{gettext, pgettext};
use crate::model::{Action, Loadable, LyricsPosition, Page};
use crate::theme::{self, Icon};

use super::widgets;

const LINE_SIZE: f32 = 19.0;
const LINE_GAP: f32 = 10.0;
/// Where the line being sung sits, as a fraction of the visible lyrics from
/// the top: high up, so the lines to come fill most of the view.
const SUNG_LINE_AT: f32 = 0.2;

/// How much bigger the line being sung is in full screen.
// Kept for the side panel's tests; full screen no longer grows lines.
#[allow(dead_code)]
const SUNG_LINE_GROWTH: f32 = 1.15;

/// How far the top of a `line_height` row sits from the top of the view when
/// it is scrolled to where a sung line sits. A row too tall to rise that far
/// sits at the top instead.
fn above_sung_line(viewport: f32, line_height: f32) -> f32 {
    (viewport * SUNG_LINE_AT - line_height / 2.0).max(0.0)
}

/// Scrolls so the middle of `line` sits `SUNG_LINE_AT` of the way down the
/// visible lyrics.
fn show_sung_line(ui: &egui::Ui, line: Rect, animation: Option<egui::style::ScrollAnimation>) {
    let above = above_sung_line(ui.clip_rect().height(), line.height());
    let target = Rect::from_min_max(pos2(line.left(), line.top() - above), line.max);
    match animation {
        Some(animation) => ui.scroll_to_rect_animation(target, Some(Align::Min), animation),
        None => ui.scroll_to_rect(target, Some(Align::Min)),
    }
}

fn lyrics_position(
    synced: bool,
    active: Option<usize>,
    position_ms: u32,
    duration_ms: u32,
) -> LyricsPosition {
    if synced {
        LyricsPosition::Line(active)
    } else {
        LyricsPosition::Clock {
            position_ms,
            duration_ms,
        }
    }
}

/// Target vertical coordinate to centre for untimed lyrics at `position_ms`
/// within `duration_ms`, clamped to the reachable scroll range. Returns `None`
/// when the lyrics already fit inside the viewport or duration is zero.
fn unsynced_scroll_center(
    content_top: f32,
    content_height: f32,
    viewport_height: f32,
    position_ms: u32,
    duration_ms: u32,
) -> Option<f32> {
    if duration_ms == 0 {
        return None;
    }
    let total_height = content_height + UNSYNCED_END_ROOM;
    if total_height <= viewport_height {
        return None;
    }
    let fraction = (f64::from(position_ms) / f64::from(duration_ms)).clamp(0.0, 1.0) as f32;
    let max_offset = total_height - viewport_height;
    let target_offset = (content_height * fraction - viewport_height * 0.5).clamp(0.0, max_offset);
    Some(content_top + target_offset + viewport_height * 0.5)
}

/// Scrolls so the estimated reading position for untimed lyrics sits in view,
/// without asking egui to animate past the ends of the scroll range.
fn show_unsynced_position(
    ui: &egui::Ui,
    viewport_height: f32,
    position_ms: u32,
    duration_ms: u32,
    animation: Option<egui::style::ScrollAnimation>,
) {
    let content = ui.min_rect();
    let Some(y) = unsynced_scroll_center(
        content.top(),
        content.height(),
        viewport_height,
        position_ms,
        duration_ms,
    ) else {
        return;
    };
    let target = Rect::from_min_max(
        pos2(content.left(), y - 0.5),
        pos2(content.right(), y + 0.5),
    );
    match animation {
        Some(animation) => ui.scroll_to_rect_animation(target, Some(Align::Center), animation),
        None => ui.scroll_to_rect(target, Some(Align::Center)),
    }
}

/// The empty room to leave past the last line so the line being sung can
/// rise to where a sung line sits. `content_below` runs from that line's
/// centre to the last line's bottom plus the gap after it: once it already
/// reaches that far, no room is needed, and none is needed when no line is
/// being sung. A row too tall to rise to that position uses the same clamped
/// target as `show_sung_line`.
fn room_after_sung_line(viewport: f32, line_height: f32, content_below: Option<f32>) -> f32 {
    content_below.map_or(0.0, |below| {
        (viewport - above_sung_line(viewport, line_height) - line_height / 2.0 - below).max(0.0)
    })
}

/// The room from the sung line's centre to the last line's bottom, plus the
/// gap the drawing loop leaves after the last line.
fn content_below_sung_line(
    sung_center: Option<f32>,
    last_bottom: f32,
    trailing_gap: f32,
) -> Option<f32> {
    sung_center.map(|center| (last_bottom - center).max(0.0) + trailing_gap)
}

/// The room to leave past the last lyric line. Timed words leave only what
/// the sung line still needs to rise; words without timing have no line to
/// raise, so they keep just this small floor.
const UNSYNCED_END_ROOM: f32 = 60.0;

fn end_room(viewport: f32, synced: bool, line_height: f32, content_below: Option<f32>) -> f32 {
    if synced {
        room_after_sung_line(viewport, line_height, content_below)
    } else {
        UNSYNCED_END_ROOM
    }
}

/// How long a line takes to light up or fade.
const LIGHT_UP_SECONDS: f32 = 0.22;

fn blend(from: egui::Color32, to: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    egui::Color32::from(egui::Rgba::from(from) * (1.0 - t) + egui::Rgba::from(to) * t)
}

/// What a line `grown` times its quiet size is drawn from: the size its
/// letters are laid out at, as a multiple of the quiet size, and how far
/// that picture is then scaled. Letters are only ever drawn at the quiet
/// and the sung size. The font atlas keeps every letter at every size it
/// was asked for until it is full, so a line growing through a size of its
/// own each frame fills it with letters used once, up to a gigabyte (#954).
// Kept for the side panel's tests; full screen no longer grows lines.
#[allow(dead_code)]
fn drawn_from(grown: f32) -> (f32, f32) {
    if grown < (1.0 + SUNG_LINE_GROWTH) / 2.0 {
        (1.0, grown)
    } else {
        (SUNG_LINE_GROWTH, grown / SUNG_LINE_GROWTH)
    }
}

/// `galley` drawn `scale` times as large, from the letters it already has
/// in the font atlas.
// Kept for the side panel's tests; full screen no longer grows lines.
#[allow(dead_code)]
fn scaled(galley: std::sync::Arc<egui::Galley>, scale: f32) -> std::sync::Arc<egui::Galley> {
    if scale == 1.0 {
        return galley;
    }
    let mut shape = egui::epaint::TextShape::new(pos2(0.0, 0.0), galley, Color32::TRANSPARENT);
    shape.transform(egui::emath::TSTransform::from_scaling(scale));
    // That scales the rows and their letters, and leaves each glyph where
    // and as large as it was laid out. The emoji plugin paints its pictures
    // from the glyphs, so they go along.
    for placed in &mut std::sync::Arc::make_mut(&mut shape.galley).rows {
        for glyph in &mut std::sync::Arc::make_mut(&mut placed.row).glyphs {
            glyph.pos *= scale;
            glyph.advance_width *= scale;
            glyph.line_height *= scale;
            glyph.font_ascent *= scale;
            glyph.font_height *= scale;
            glyph.font_face_ascent *= scale;
            glyph.font_face_height *= scale;
            glyph.uv_rect.offset *= scale;
            glyph.uv_rect.size *= scale;
        }
    }
    shape.galley
}

pub fn side_panel(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let fit = super::yielding_panel(
        ui,
        "lyrics-panel",
        theme::SIDE_PANEL_MIN_WIDTH..=640.0,
        app.settings.lyrics_width,
        ui.available_width() - super::topbar::least_width(ui.ctx()),
    );
    let panel = egui::Panel::right("lyrics-panel")
        .resizable(true)
        .default_size(app.settings.lyrics_width)
        .size_range(fit.range.clone())
        .show_separator_line(false)
        .frame(super::side_frame(app, Margin::symmetric(12, 12)));
    let response = panel.show(ui, |ui| {
        let window_controls = super::window_controls_reservation(
            ui.ctx(),
            app.show_queue_panel,
            app.show_lyrics_panel,
            ui.available_width(),
        );
        ui.add_space(window_controls.lyrics_top);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            theme::text(
                ui,
                gettext(app.locale, "Lyrics"),
                theme::bold(18.0),
                palette.text,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(
                    ui,
                    Icon::X,
                    18.0,
                    palette.secondary,
                    palette.text,
                    &gettext(app.locale, "Close"),
                )
                .clicked()
                {
                    app.actions.push(Action::ToggleLyricsPanel);
                }
                if theme::icon_button(
                    ui,
                    Icon::Expand,
                    18.0,
                    palette.secondary,
                    palette.text,
                    &gettext(app.locale, "Full screen lyrics"),
                )
                .clicked()
                {
                    app.actions.push(Action::SetLyricsFullscreen(true));
                }
                let loaded = matches!(&app.lyrics, Loadable::Loaded(Some(_)));
                if loaded
                    && !app.lyrics_following
                    && theme::pill_button(
                        ui,
                        &palette,
                        &pgettext(app.locale, "lyrics", "Follow"),
                        false,
                    )
                    .clicked()
                {
                    app.lyrics_following = true;
                    app.lyrics_line_shown = None;
                }
            });
        });
        ui.add_space(8.0);
        contents(app, ui);
    });
    let current_width = response.response.rect.width();
    if (app.settings.lyrics_width - current_width).abs() > 1.0
        && super::panel_width_chosen(ui, "lyrics-panel", &fit)
    {
        app.settings.lyrics_width = current_width;
        app.actions.push(Action::SettingsChanged);
    }
}

fn contents(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let Some(now) = app.now_playing() else {
        widgets::empty_state(
            ui,
            &palette,
            Icon::Mic,
            &gettext(app.locale, "Nothing playing"),
            &gettext(app.locale, "Play a song to see its lyrics."),
        );
        return;
    };
    let lyrics = match &app.lyrics {
        Loadable::NotLoaded | Loadable::Loading => {
            if !app.network_reachable {
                widgets::empty_state(
                    ui,
                    &palette,
                    Icon::WifiOff,
                    &gettext(app.locale, "You're offline"),
                    &gettext(
                        app.locale,
                        "Spotifast will reconnect automatically when your connection returns.",
                    ),
                );
            } else {
                widgets::loading_row(ui, &palette, app.locale);
            }
            return;
        }
        Loadable::Failed(error) => {
            if !app.network_reachable {
                widgets::empty_state(
                    ui,
                    &palette,
                    Icon::WifiOff,
                    &gettext(app.locale, "You're offline"),
                    &gettext(
                        app.locale,
                        "Spotifast will reconnect automatically when your connection returns.",
                    ),
                );
                return;
            }
            let message = gettext(
                app.locale,
                // Translators: Keep {error} unchanged. It is the original failure detail.
                "Couldn't fetch the lyrics: {error}",
            )
            .replace("{error}", error);
            ui.add_space(8.0);
            theme::text(ui, message, theme::regular(13.0), palette.secondary);
            ui.add_space(8.0);
            if theme::pill_button(ui, &palette, &gettext(app.locale, "Try again"), false).clicked()
            {
                app.request_lyrics();
            }
            return;
        }
        Loadable::Loaded(None) => {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Mic,
                &gettext(app.locale, "No lyrics"),
                &gettext(app.locale, "No lyrics found for this track."),
            );
            return;
        }
        Loadable::Loaded(Some(lyrics)) if lyrics.instrumental => {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Music,
                &gettext(app.locale, "Instrumental"),
                &gettext(app.locale, "No timed lyrics for this track."),
            );
            return;
        }
        Loadable::Loaded(Some(lyrics)) => lyrics.clone(),
    };

    let active = lyrics.active_line(now.position_ms);
    let position = lyrics_position(lyrics.synced, active, now.position_ms, now.duration_ms);
    let follow = app.lyrics_following && app.lyrics_line_shown != Some(position);
    // The line being sung is bold and in the accent colour; every other
    // line is quiet, regular text, the same before and after it has been
    // sung. A line takes 220 ms to light up or fade, as in omarchy-lyrics.
    let quiet = palette.text.gamma_multiply(0.45);
    let scroll = crate::autoscroll::show(
        ui,
        "lyrics-scroll",
        egui::ScrollArea::vertical().auto_shrink([false, false]),
        egui::Vec2b::new(false, true),
        |ui| {
            // Before the first line there is nothing to highlight, so the
            // panel sits at the top rather than wherever it was left.
            if follow && lyrics.synced && active.is_none() {
                let top = ui.cursor().min;
                ui.scroll_to_rect(
                    egui::Rect::from_min_size(top, egui::vec2(1.0, 1.0)),
                    Some(Align::Min),
                );
            }
            ui.add_space(12.0);
            // Where the line being sung and the last line end, for the room
            // the last line needs below it.
            let mut sung_center = None;
            let mut sung_height = 0.0;
            let mut last_bottom = 0.0;
            for (index, line) in lyrics.lines.iter().enumerate() {
                let is_active = active == Some(index);
                let lit = ui.ctx().animate_bool_with_time(
                    egui::Id::unique("lyric-line").with(index),
                    is_active,
                    crate::motion::seconds(ui.ctx(), LIGHT_UP_SECONDS),
                );
                let color = blend(quiet, palette.accent, lit);
                let font = if lit > 0.5 {
                    theme::bold(LINE_SIZE)
                } else {
                    theme::regular(LINE_SIZE)
                };
                // A timed line with no words is the band playing on.
                let text = if line.text.is_empty() && lyrics.synced {
                    "\u{266a}"
                } else {
                    line.text.as_str()
                };
                let sense = if lyrics.synced {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let response = if lyrics.synced && !line.words.is_empty() && lit > 0.0 {
                    // Word by word: the sung part takes the accent, the word
                    // being sung fills towards it letter by letter.
                    if is_active {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(16));
                    }
                    let galley = sweep_galley(
                        ui,
                        &line.words,
                        font,
                        ui.available_width(),
                        now.position_ms,
                        lit,
                        palette.accent,
                        blend(quiet, palette.text, 0.35 * lit),
                    );
                    ui.add(egui::Label::new(galley).sense(sense))
                } else if crate::bidi::is_rtl(text) {
                    let galley = crate::bidi::layout(
                        ui.painter(),
                        text,
                        font,
                        color,
                        ui.available_width(),
                        usize::MAX,
                        None,
                    );
                    ui.add(egui::Label::new(galley).sense(sense))
                } else {
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).font(font).color(color))
                            .sense(sense),
                    )
                };
                crate::autoscroll::row(ui, &response);
                let rect = response.rect;
                if is_active {
                    sung_center = Some(rect.center().y);
                    sung_height = rect.height();
                }
                last_bottom = rect.bottom();
                if lyrics.synced
                    && response.clicked()
                    && let Some(at_ms) = line.at_ms
                {
                    app.actions.push(Action::Seek(at_ms));
                    app.lyrics_following = true;
                }
                if is_active && follow {
                    show_sung_line(ui, rect, None);
                }
                ui.add_space(LINE_GAP);
            }
            // Words without timing can only be followed by the clock: sit
            // at the part of the text the song is probably at.
            if follow && !lyrics.synced {
                show_unsynced_position(
                    ui,
                    ui.clip_rect().height(),
                    now.position_ms,
                    now.duration_ms,
                    None,
                );
            }
            if let Some(credit) = &lyrics.credit {
                credit_line(ui, credit, palette.secondary);
            }
            // Room for the last line to rise to where a sung line sits, only
            // as far as the line being sung still has to rise.
            ui.add_space(end_room(
                ui.clip_rect().height(),
                lyrics.synced,
                sung_height,
                content_below_sung_line(sung_center, last_bottom, LINE_GAP),
            ));
        },
    );
    crate::autoscroll::lyrics(ui, scroll.id);
    // Scrolling by hand means the reader wants to look elsewhere; the
    // Follow button in the header picks the song back up.
    if ui.rect_contains_pointer(scroll.inner_rect)
        && ui.input(|input| input.smooth_scroll_delta.y != 0.0)
    {
        app.lyrics_following = false;
    }
    app.lyrics_line_shown = Some(position);
}

pub fn fullscreen(app: &mut App, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::Palette::dark().window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            background(app, ui, rect);
            // While the view arrives its backdrop comes up out of the dark.
            let arrived = super::fullscreen::arrived(ui.ctx());
            if arrived < 1.0 {
                let dark = 1.0 - super::fullscreen::stage(arrived, 0.0, 0.6);
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    theme::Palette::dark().window.gamma_multiply(dark),
                );
            }
            // The empty space is the backdrop's switch, as the player bar's
            // is its visualizer's. Everything drawn after this takes its own
            // clicks, and a drag is no click.
            #[cfg(feature = "milkdrop")]
            if ui
                .interact(rect, ui.scope_id().with("lyrics-backdrop"), Sense::click())
                .clicked()
            {
                app.actions.push(Action::ToggleLyricsMilkdrop);
            }
            let top = theme::titlebar_inset(ui.ctx()) + 24.0;
            if app.now_playing().is_some() && rect.width() >= COVER_BESIDE_MIN_WIDTH {
                let idle = super::fullscreen::idle(ui.ctx());
                with_cover(app, ui, rect, top);
                ui.scope(|ui| {
                    ui.multiply_opacity(super::fullscreen::stage(arrived, 0.7, 1.0));
                    super::fullscreen::corner(app, ui, rect, idle);
                });
                if idle {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                }
                return;
            }
            let width = fullscreen_content_width(rect.width());
            let region = Rect::from_min_max(
                pos2(rect.center().x - width / 2.0, rect.top() + top),
                pos2(rect.center().x + width / 2.0, rect.bottom()),
            );
            let mut content = ui.new_child(UiBuilder::new().max_rect(region));
            fullscreen_header(app, &mut content);
            content.add_space(20.0);
            track_heading(app, &mut content);
            content.add_space(16.0);
            fullscreen_contents(app, &mut content);
        });
}

/// The narrowest window that shows the cover beside the lyrics; narrower
/// ones keep a single column with a small cover in the heading.
const COVER_BESIDE_MIN_WIDTH: f32 = 900.0;

/// Full screen with the cover large: beside the lyrics when there are
/// words to follow, and alone in the middle when there are none, a calm
/// view of what is playing.
fn with_cover(app: &mut App, ui: &mut egui::Ui, rect: Rect, top: f32) {
    // No header: the cover carries the view's buttons, and the corner pill
    // the lyrics and the queue.
    let below = Rect::from_min_max(
        pos2(rect.left() + 48.0, rect.top() + top),
        pos2(rect.right() - 48.0, rect.bottom() - 96.0),
    );
    // The cover moves aside only for words to read or the queue. While the
    // words load it stays in the middle, so a song that turns out to have
    // none never moves at all. The person can also send the words away.
    let queue = app.show_queue_panel;
    let words = matches!(&app.lyrics, Loadable::Loaded(Some(lyrics)) if !lyrics.instrumental)
        && !super::fullscreen::lyrics_hidden(ui.ctx());
    let caption = super::fullscreen::CAPTION_HEIGHT;
    let beside = queue || words;
    // How far the cover is on its way from the middle to the left.
    let moved = ui.ctx().animate_bool_with_time(
        egui::Id::unique("fullscreen-cover-beside"),
        beside,
        crate::motion::seconds(ui.ctx(), 0.35),
    );
    let moved = super::fullscreen::stage(moved, 0.0, 1.0);
    // In the middle, alone.
    let alone = {
        let side = (below.height() - caption - 50.0)
            .min(below.width() * 0.5)
            .clamp(200.0, 560.0);
        Rect::from_center_size(below.center(), vec2(side, side + caption))
    };
    // A tenth of the way in on the left, with the words or the queue from the
    // middle of the window.
    let aside = {
        let side = (rect.height() * 0.6)
            .min(rect.width() * 0.34)
            .min(rect.height() - caption - 40.0)
            .max(200.0);
        Rect::from_min_size(
            pos2(
                rect.left() + rect.width() * 0.08,
                rect.center().y - (side + caption) / 2.0,
            ),
            vec2(side, side + caption),
        )
    };
    let side = egui::lerp(alone.width()..=aside.width(), moved);
    let column = Rect::from_center_size(
        alone.center().lerp(aside.center(), moved),
        vec2(side, side + caption),
    );
    super::fullscreen::cover(app, ui, column);
    if beside {
        let left = (rect.left() + rect.width() * 0.476).max(aside.right() + 48.0);
        let width = (rect.width() * 0.42).min(rect.right() - 64.0 - left);
        // The queue takes the words' place and gives it back, each fading in.
        let turned = ui.ctx().animate_bool_with_time(
            egui::Id::unique("fullscreen-queue-in"),
            queue,
            crate::motion::seconds(ui.ctx(), 0.3),
        );
        let shown = if queue { turned } else { 1.0 - turned };
        // The words run the window's full height; the queue starts level
        // with the cover.
        let top = if queue { aside.top() } else { rect.top() };
        let place = Rect::from_min_max(pos2(left, top), pos2(left + width, rect.bottom()));
        let mut content = arriving(ui, place);
        content.multiply_opacity(shown);
        if queue {
            super::queue::fullscreen_column(app, &mut content);
        } else {
            fullscreen_contents(app, &mut content);
        }
    } else {
        // Why there are no words, quietly, under the song, or that they
        // are still being fetched.
        let (heading, detail) = match &app.lyrics {
            Loadable::Loaded(Some(_)) => (
                gettext(app.locale, "Instrumental"),
                gettext(app.locale, "No timed lyrics for this track."),
            ),
            Loadable::Loaded(None) => (
                gettext(app.locale, "No lyrics"),
                gettext(app.locale, "No lyrics found for this track."),
            ),
            Loadable::Failed(error) => (
                gettext(
                    app.locale,
                    // Translators: Keep {error} unchanged. It is the original failure detail.
                    "Couldn't fetch the lyrics: {error}",
                )
                .replace("{error}", error)
                .into(),
                Default::default(),
            ),
            Loadable::NotLoaded | Loadable::Loading => {
                (gettext(app.locale, "Loading…"), Default::default())
            }
        };
        let heading = ui.painter().text(
            pos2(column.center().x, column.bottom() + 8.0),
            egui::Align2::CENTER_TOP,
            heading,
            theme::semibold(13.0),
            Color32::from_gray(200),
        );
        if matches!(app.lyrics, Loadable::Failed(_)) {
            let retry = Rect::from_center_size(
                pos2(column.center().x, heading.bottom() + 24.0),
                vec2(column.width(), 32.0),
            );
            let mut retry_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(retry)
                    .layout(Layout::top_down(Align::Center)),
            );
            let label = gettext(app.locale, "Try again");
            if theme::pill_button(&mut retry_ui, &theme::Palette::dark(), &label, false).clicked() {
                app.actions.push(Action::RetryLyrics);
            }
            return;
        }
        ui.painter().text(
            pos2(column.center().x, heading.bottom() + 4.0),
            egui::Align2::CENTER_TOP,
            detail,
            theme::regular(13.0),
            Color32::from_gray(170),
        );
    }
}

fn fullscreen_content_width(viewport_width: f32) -> f32 {
    let available = (viewport_width - 48.0).max(0.0);
    (viewport_width * 0.72).clamp(400.0, 960.0).min(available)
}

pub(super) fn preferred_backdrop_art(
    small: Option<String>,
    large: Option<String>,
) -> Option<String> {
    small.or(large)
}

/// How bright the brightest of the picture may stay behind the words, so a
/// white preset reads like the dimmed art does.
#[cfg(any(test, feature = "milkdrop"))]
const BACKDROP_GLOW: f32 = 0.2;
/// The dimming's limits: even a dark preset's sparks stay this far under the
/// white of the words, and a bright one is never lost altogether.
#[cfg(any(test, feature = "milkdrop"))]
const BACKDROP_DIM: std::ops::RangeInclusive<f32> = 0.2..=0.32;

/// How much of the picture's brightness to keep, for one this bright.
#[cfg(any(test, feature = "milkdrop"))]
fn backdrop_dim(glow: f32) -> f32 {
    (BACKDROP_GLOW / glow.max(0.01)).clamp(*BACKDROP_DIM.start(), *BACKDROP_DIM.end())
}

/// MilkDrop filling `rect`, dimmed so the words stay clear whatever it draws.
/// `false` leaves the art: there is no picture yet, or none to be had.
#[cfg(feature = "milkdrop")]
fn milkdrop_backdrop(app: &mut App, ui: &mut egui::Ui, rect: Rect) -> bool {
    use crate::milkdrop::pane::{Picture, UV};
    if !app.milkdrop_behind_lyrics() {
        return false;
    }
    let ctx = ui.ctx().clone();
    let pixels = rect.size() * ctx.pixels_per_point();
    let picture = app.milkdrop_picture(&ctx, [pixels.x, pixels.y]);
    let Picture::Frame(texture) = picture else {
        if picture == Picture::Waiting {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else {
            // No MilkDrop to be had: as if the art was never clicked.
            app.actions.push(Action::LeaveImmersive);
        }
        return false;
    };
    app.immersive_arrived();
    let dim = ctx.animate_value_with_time(
        egui::Id::unique("lyrics-backdrop-dim"),
        backdrop_dim(app.milkdrop_glow()),
        crate::motion::seconds(&ctx, 0.5),
    );
    let tint = Color32::from_gray((dim * 255.0).round() as u8);
    ui.painter()
        .with_clip_rect(rect)
        .image(texture, rect, UV, tint);
    if app.now_playing().is_some_and(|now| now.playing) {
        theme::visualiser_frame(&ctx, Some(app.milkdrop_pane_fps()));
    }
    true
}

/// MilkDrop alone, edge to edge and at full brightness, under the root of the
/// window so that the player bar comes and goes over it without resizing it.
/// Returns whether the controls show.
#[cfg(feature = "milkdrop")]
pub fn immersive(app: &mut App, ui: &mut egui::Ui) -> bool {
    use crate::milkdrop::pane::{Picture, UV};
    let ctx = ui.ctx().clone();
    let rect = ctx.viewport_rect();
    ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
    let pixels = rect.size() * ctx.pixels_per_point();
    match app.milkdrop_picture(&ctx, [pixels.x, pixels.y]) {
        Picture::Frame(texture) => {
            ui.painter().image(texture, rect, UV, Color32::WHITE);
        }
        Picture::Waiting => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
        Picture::None => app.actions.push(Action::LeaveImmersive),
    }
    if app.now_playing().is_some_and(|now| now.playing) {
        theme::visualiser_frame(&ctx, Some(app.milkdrop_pane_fps()));
    }
    let moved = ctx.input(|input| input.pointer.delta() != egui::Vec2::ZERO);
    let now = ctx.input(|input| input.time);
    let left = app.immersive_controls(moved, now);
    match left {
        Some(left) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(left)),
        None => ctx.set_cursor_icon(egui::CursorIcon::None),
    }
    left.is_some()
}

/// Everything in immersive mode that is not a control: any click there brings
/// the view back.
#[cfg(feature = "milkdrop")]
pub fn immersive_click(app: &mut App, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(Frame::new())
        .show(ui, |ui| {
            let rect = ui.max_rect();
            if ui
                .interact(rect, ui.scope_id().with("immersive"), Sense::click())
                .clicked()
            {
                app.actions.push(Action::LeaveImmersive);
            }
        });
}

/// The cover is the way into immersive mode, if there is MilkDrop to go to.
fn cover_opens_immersive(app: &mut App, ui: &egui::Ui, cover: Rect, art: bool) {
    #[cfg(feature = "milkdrop")]
    if art
        && ui
            .interact(cover, ui.scope_id().with("lyrics-cover"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    {
        app.actions.push(Action::EnterImmersive);
    }
    #[cfg(not(feature = "milkdrop"))]
    let _ = (app, ui, cover, art);
}

/// The lyrics column at `rect`, which rises into place and fades in while
/// the full screen view arrives.
fn arriving(ui: &mut egui::Ui, rect: Rect) -> egui::Ui {
    let come = super::fullscreen::stage(super::fullscreen::arrived(ui.ctx()), 0.35, 1.0);
    let rect = rect.translate(vec2(0.0, (1.0 - come) * 48.0));
    let mut content = ui.new_child(UiBuilder::new().max_rect(rect));
    content.multiply_opacity(come);
    content
}

/// The full screen backdrop over `rect`, for the way out of the view too.
pub(super) fn paint_backdrop(app: &mut App, ui: &mut egui::Ui, rect: Rect) {
    background(app, ui, rect);
}

fn background(app: &mut App, ui: &mut egui::Ui, rect: Rect) {
    theme::apply_local(ui, &theme::Palette::dark());
    #[cfg(feature = "milkdrop")]
    if milkdrop_backdrop(app, ui, rect) {
        return;
    }
    let art = app
        .now_playing()
        .and_then(|now| preferred_backdrop_art(now.art_small, now.art_url));
    let painter = ui.painter().with_clip_rect(rect);
    let image = app
        .lyrics_backdrop
        .texture(ui.ctx(), app.backend.art(), art.as_deref())
        .map(|texture| (texture.id(), texture.resolution_vec2()));
    // Art that fills its picture is one layer the size of the window, already
    // as dark as it ends up. The art, a veil and a gradient were three, and
    // every frame draws them all again, whatever small thing moved.
    let (tint, veil) = backdrop_layers(image.map(|_| {
        (
            app.lyrics_backdrop.is_opaque(),
            backdrop_art(app.lyrics_backdrop.lightness()),
        )
    }));
    if let (Some((texture, size)), Some(tint)) = (image, tint) {
        let uv = cover_uv(rect.size(), size);
        let tint = tint.map(Color32::from_gray);
        if crate::motion::reduced(ui.ctx()) {
            painter.add(shaded_image(texture, rect, uv, tint));
        } else {
            // The blurred cover drifts and turns in two layers, slowly, so
            // its colours flow into each other behind the view.
            let time = ui.ctx().input(|input| input.time) as f32;
            painter.add(flowing_image(texture, rect, uv, tint, time, 0.0, 255));
            painter.add(flowing_image(texture, rect, uv, tint, time, 2.4, 130));
            painter.add(flowing_image(texture, rect, uv, tint, time, 5.1, 90));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
    }
    if let Some(veil) = veil {
        let [top, bottom] = veil.map(Color32::from_black_alpha);
        painter.add(widgets::vertical_gradient(rect, top, bottom));
    }
}

/// How much of its light the backdrop keeps at the top of the view and at
/// the bottom. It darkens a little downwards.
const BACKDROP_LIGHT: [f32; 2] = [0.96, 0.9];

/// The most the blurred art is tinted down before that, for a white cover,
/// and the least, for one no lighter than `BACKDROP_VIVID`. A colourful
/// cover stays nearly as bright as it is, and white words still read over a
/// pale one.
const BACKDROP_ART: std::ops::RangeInclusive<u8> = 140..=245;
const BACKDROP_VIVID: f32 = 0.45;

/// The tint of blurred art this light, 0 to 1.
fn backdrop_art(lightness: f32) -> u8 {
    let (pale, vivid) = (*BACKDROP_ART.start(), *BACKDROP_ART.end());
    let t = ((lightness - BACKDROP_VIVID) / (1.0 - BACKDROP_VIVID)).clamp(0.0, 1.0);
    egui::lerp(f32::from(vivid)..=f32::from(pale), t).round() as u8
}

/// What the backdrop paints, each as its shade at the top and at the bottom
/// of the view: the tint of the blurred art, and black over the whole view.
///
/// `art` is whether the art fills its whole picture and its tint, `None`
/// while there is no art. Art that does is tinted as dark as the black would
/// make it and needs no black: one layer the size of the window instead of
/// two. A cover with see-through parts shows the window through them, which
/// only the black darkens, so it keeps its own tint and the black over it.
/// Without art the black lies over the bare window.
fn backdrop_layers(art: Option<(bool, u8)>) -> (Option<[u8; 2]>, Option<[u8; 2]>) {
    let black = BACKDROP_LIGHT.map(|light| (255.0 * (1.0 - light)).round() as u8);
    match art {
        Some((true, art)) => {
            let tint = |light: f32| (f32::from(art) * light).round() as u8;
            (Some(BACKDROP_LIGHT.map(tint)), None)
        }
        Some((false, art)) => (Some([art; 2]), Some(black)),
        None => (None, Some(black)),
    }
}

/// `texture` over `rect`, cut to `uv` and tinted from `top` down to `bottom`.
fn shaded_image(
    texture: egui::TextureId,
    rect: Rect,
    uv: Rect,
    [top, bottom]: [Color32; 2],
) -> egui::Shape {
    let mut mesh = egui::Mesh::with_texture(texture);
    for (pos, uv, color) in [
        (rect.left_top(), uv.left_top(), top),
        (rect.right_top(), uv.right_top(), top),
        (rect.right_bottom(), uv.right_bottom(), bottom),
        (rect.left_bottom(), uv.left_bottom(), bottom),
    ] {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    egui::Shape::mesh(mesh)
}

/// `texture` over `rect` like [`shaded_image`], but zoomed in on a part of
/// `uv` that wanders and turns with `time`. `phase` sets a layer apart from
/// the others; `alpha` is how much of it shows.
fn flowing_image(
    texture: egui::TextureId,
    rect: Rect,
    uv: Rect,
    [top, bottom]: [Color32; 2],
    time: f32,
    phase: f32,
    alpha: u8,
) -> egui::Shape {
    const ZOOM: f32 = 0.8;
    const DRIFT: f32 = 0.1;
    let t = time + phase * 10.0;
    let direction = if (phase as i32) % 2 == 0 { 1.0 } else { -1.0 };
    let angle = direction * t * 0.035;
    let centre = uv.center()
        + vec2(
            DRIFT * uv.width() * (t * 0.071).sin(),
            DRIFT * uv.height() * (t * 0.053).cos(),
        );
    let half = uv.size() * ZOOM / 2.0;
    let (sin, cos) = angle.sin_cos();
    let turn = |x: f32, y: f32| {
        let (x, y) = (x * half.x, y * half.y);
        centre + vec2(x * cos - y * sin, x * sin + y * cos)
    };
    let faded = |color: Color32| {
        let a = f32::from(alpha) / 255.0;
        Color32::from_rgba_premultiplied(
            (f32::from(color.r()) * a) as u8,
            (f32::from(color.g()) * a) as u8,
            (f32::from(color.b()) * a) as u8,
            alpha,
        )
    };
    let mut mesh = egui::Mesh::with_texture(texture);
    for (pos, uv, color) in [
        (rect.left_top(), turn(-1.0, -1.0), top),
        (rect.right_top(), turn(1.0, -1.0), top),
        (rect.right_bottom(), turn(1.0, 1.0), bottom),
        (rect.left_bottom(), turn(-1.0, 1.0), bottom),
    ] {
        mesh.vertices.push(egui::epaint::Vertex {
            pos,
            uv,
            color: faded(color),
        });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    egui::Shape::mesh(mesh)
}

pub(super) fn cover_uv(view: egui::Vec2, image: egui::Vec2) -> Rect {
    let ratio = (view.x / view.y.max(1.0)) / (image.x / image.y.max(1.0));
    let size = if ratio > 1.0 {
        vec2(1.0, 1.0 / ratio)
    } else {
        vec2(ratio, 1.0)
    };
    Rect::from_center_size(pos2(0.5, 0.5), size)
}

fn fullscreen_header(app: &mut App, ui: &mut egui::Ui) {
    let palette = theme::Palette::dark();
    ui.horizontal(|ui| {
        theme::text(
            ui,
            gettext(app.locale, "Lyrics"),
            theme::bold(18.0),
            palette.text,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(
                ui,
                Icon::Shrink,
                18.0,
                palette.text,
                palette.text,
                &gettext(app.locale, "Leave full screen (Esc)"),
            )
            .clicked()
            {
                app.actions.push(Action::SetLyricsFullscreen(false));
            }
            let loaded = matches!(&app.lyrics, Loadable::Loaded(Some(_)));
            if loaded
                && !app.lyrics_following
                && theme::pill_button(
                    ui,
                    &palette,
                    &pgettext(app.locale, "lyrics", "Follow"),
                    false,
                )
                .clicked()
            {
                app.actions.push(Action::FollowLyrics);
            }
        });
    });
}

/// The narrow full-screen heading: the cover at 52 points with its title and
/// artists beside it, clickable like the wide view's, above the words.
fn track_heading(app: &mut App, ui: &mut egui::Ui) {
    if let Some(now) = app.now_playing() {
        ui.horizontal(|ui| {
            let size = 52.0;
            let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
            widgets::playing_cover(
                ui,
                &theme::Palette::dark(),
                app.backend.art(),
                "lyrics-heading",
                app.small_art(&now, size),
                rect,
                4.0,
            );
            let art = now.art_url.is_some() || now.art_small.is_some();
            cover_opens_immersive(app, ui, rect, art);
            ui.vertical(|ui| {
                clickable_track_text(
                    app,
                    ui,
                    &now,
                    theme::regular(13.0),
                    Color32::from_gray(235),
                    Align::Min,
                );
            });
        });
    }
}

/// The playing song's title and artists under the cover, clickable as on
/// the player bar: the title opens the album (or the show, for a podcast),
/// an artist opens their page. The labels keep the sizes and colours the
/// view already had; the hover underline is the only sign they are links.
fn clickable_track_text(
    app: &mut App,
    ui: &mut egui::Ui,
    now: &NowPlaying,
    subtitle_font: egui::FontId,
    subtitle_color: Color32,
    align: Align,
) {
    // A title with nowhere to go reads as plain text: only a real
    // destination earns the link's underline, as with the artists below.
    let title = if now.album_id.is_some() || now.show_id.is_some() {
        theme::link(ui, &now.title, theme::semibold(22.0), Color32::WHITE)
    } else {
        theme::text(ui, &now.title, theme::semibold(22.0), Color32::WHITE)
    };
    if title.clicked() {
        if let Some(id) = &now.album_id {
            app.actions.push(Action::Open(Page::Album(id.clone())));
        } else if let Some(id) = &now.show_id {
            app.actions.push(Action::Open(Page::Show(id.clone())));
        }
    }
    if now.artists.is_empty() {
        // An episode: the line under the title is the show's name.
        let response = if now.show_id.is_some() {
            theme::link(ui, &now.subtitle, subtitle_font, subtitle_color)
        } else {
            theme::text(ui, &now.subtitle, subtitle_font, subtitle_color)
        };
        if response.clicked()
            && let Some(id) = &now.show_id
        {
            app.actions.push(Action::Open(Page::Show(id.clone())));
        }
    } else {
        // egui lays a row out from its left edge whatever the row's main
        // alignment says, so centring the names where the column centres
        // its words takes a row measured first, handed a rect of its own
        // width. The height is measured too: an unbounded rect would show
        // up unbounded in the screen-reader tree.
        let measure = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), subtitle_font.clone(), subtitle_color)
                .size()
        };
        let mut size = egui::Vec2::ZERO;
        for (index, artist) in now.artists.iter().enumerate() {
            if index > 0 {
                size.x += measure(", ").x;
            }
            let measured = measure(&artist.name);
            size.x += measured.x;
            size.y = size.y.max(measured.y);
        }
        let width = size.x.min(ui.available_width());
        let left = match align {
            Align::Center => ui.cursor().min.x + (ui.available_width() - width) / 2.0,
            _ => ui.cursor().min.x,
        };
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    pos2(left, ui.cursor().min.y),
                    vec2(width, size.y),
                ))
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 0.0;
        for (index, artist) in now.artists.iter().enumerate() {
            if index > 0 {
                theme::text(&mut row, ", ", subtitle_font.clone(), subtitle_color);
            }
            let response = if artist.id.is_some() {
                theme::link(
                    &mut row,
                    &artist.name,
                    subtitle_font.clone(),
                    subtitle_color,
                )
            } else {
                theme::text(
                    &mut row,
                    &artist.name,
                    subtitle_font.clone(),
                    subtitle_color,
                )
            };
            if response.clicked()
                && let Some(id) = &artist.id
            {
                app.actions.push(Action::Open(Page::Artist(id.clone())));
            }
        }
    }
}

/// Where the line being sung sits in full screen, as a fraction of the view
/// from the top.
const FULL_SUNG_LINE_AT: f32 = 0.38;
/// How bright the words are in full screen: sung ones in a line gone by,
/// those still to be sung in the line playing, and the lines to come.
const FULL_PAST: f32 = 0.66;
const FULL_WAITING: f32 = 0.68;
const FULL_COMING: f32 = 0.42;
/// How long the lines take to rise to the next one.
const FULL_RISE_SECONDS: f32 = 0.45;
/// The shortest instrumental stretch that shows the interlude dots.
const INTERLUDE_MS: u32 = 3000;

/// The rows the person has switched on under each line in full screen. Kept
/// for the session only.
#[derive(Clone, Copy, Default)]
pub(super) struct Extras {
    pub romanized: bool,
    pub translated: bool,
}

impl Extras {
    fn id() -> egui::Id {
        egui::Id::unique("fullscreen-lyrics-extras")
    }

    pub(super) fn of(ctx: &egui::Context) -> Self {
        ctx.data(|data| data.get_temp::<(bool, bool)>(Self::id()))
            .map(|(romanized, translated)| Self {
                romanized,
                translated,
            })
            .unwrap_or_default()
    }

    pub(super) fn store(self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.insert_temp(Self::id(), (self.romanized, self.translated)));
    }
}

/// Three dots for an instrumental stretch from `gap.0` to `gap.1`. While the
/// song is in it they fill one by one as it goes and bounce in turn, and
/// their place is returned; out of it they fold away.
#[allow(clippy::too_many_arguments)]
fn interlude_dots(
    ui: &mut egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    size: f32,
    (from, to): (u32, u32),
    resting: bool,
    position: u32,
) -> Option<Rect> {
    let ctx = ui.ctx().clone();
    let open = crate::motion::glide(
        &ctx,
        egui::Id::unique("interlude-dots").with(key),
        if resting { 1.0 } else { 0.0 },
        0.3,
    );
    if open <= 0.0 {
        return None;
    }
    let height = size * 1.1 * open;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let radius = size * 0.2 * open;
    let step = size * 0.62;
    let progress = if to > from {
        (position.saturating_sub(from) as f32 / (to - from) as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let time = ctx.input(|input| input.time) as f32;
    let reduced = crate::motion::reduced(&ctx);
    let painter = ui.painter();
    for dot in 0..3 {
        let filled = (progress * 3.0 - dot as f32).clamp(0.0, 1.0);
        // Each dot hops in turn, a little after the one before it.
        let hop = if reduced || !resting {
            0.0
        } else {
            ((time * 5.0 - dot as f32 * 0.9).sin()).max(0.0) * size * 0.16
        };
        let centre = pos2(
            rect.left() + radius + step * dot as f32,
            rect.center().y - hop,
        );
        let color =
            blend(Color32::from_white_alpha(70), Color32::WHITE, filled).gamma_multiply(open);
        painter.circle_filled(centre, radius, color);
    }
    if resting {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
    ui.add_space(size * 0.6 * open);
    resting.then_some(rect)
}
/// How long after a scroll by hand the full screen words follow the song
/// again.
const FOLLOW_AGAIN_SECONDS: f64 = 3.5;

/// Timed pieces laid out letter by letter: what has been sung is `sung`,
/// the rest `unsung`, and the piece being sung fills from left to right as
/// it goes. `lit` is how far the line has lit up; an unlit line is all
/// `unsung`.
#[allow(clippy::too_many_arguments)]
fn sweep_galley(
    ui: &egui::Ui,
    words: &[crate::lyrics::Word],
    font: egui::FontId,
    wrap: f32,
    position_ms: u32,
    lit: f32,
    sung: Color32,
    unsung: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap;
    // How far each letter of the job hops up: a letter rises while it is
    // being sung and settles back once it has been.
    let hop = font.size * LETTER_HOP;
    let mut lifts = Vec::new();
    let last = words.len().saturating_sub(1);
    for (index, word) in words.iter().enumerate() {
        let filled = word.sung(position_ms) * lit;
        let letters = word.text.chars().count().max(1) as f32;
        for (at, letter) in word.text.chars().enumerate() {
            let t = (filled * letters - at as f32).clamp(0.0, 1.0);
            let mut buffer = [0u8; 4];
            job.append(
                letter.encode_utf8(&mut buffer),
                0.0,
                egui::TextFormat::simple(font.clone(), blend(unsung, sung, t)),
            );
            lifts.push((t * std::f32::consts::PI).sin() * hop * lit);
        }
        if !word.joined && index < last {
            let color = if filled >= 1.0 { sung } else { unsung };
            job.append(" ", 0.0, egui::TextFormat::simple(font.clone(), color));
            lifts.push(0.0);
        }
    }
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    if lifts.iter().any(|lift| *lift > 0.05) {
        hop_letters(galley, &lifts)
    } else {
        galley
    }
}

/// How high a letter hops as it is sung, as a share of the font size.
const LETTER_HOP: f32 = 0.07;

/// `galley` with each letter raised by its entry in `lifts`, one per
/// character of the galley's text. The letters' drawn quads move with
/// them; nothing is laid out again.
fn hop_letters(
    mut galley: std::sync::Arc<egui::Galley>,
    lifts: &[f32],
) -> std::sync::Arc<egui::Galley> {
    let chars: Vec<char> = galley.job.text.chars().collect();
    let mut cursor = 0;
    let galley_mut = std::sync::Arc::make_mut(&mut galley);
    for placed in &mut galley_mut.rows {
        let row = std::sync::Arc::make_mut(&mut placed.row);
        for glyph in &mut row.glyphs {
            // Glyphs follow the text in order; a wrap may drop a space.
            while cursor < chars.len() && chars[cursor] != glyph.chr {
                cursor += 1;
            }
            let Some(lift) = lifts.get(cursor).copied() else {
                continue;
            };
            cursor += 1;
            if lift <= 0.0 || glyph.uv_rect.is_nothing() {
                continue;
            }
            glyph.pos.y -= lift;
            let first = glyph.first_vertex as usize;
            if let Some(quad) = row.visuals.mesh.vertices.get_mut(first..first + 4) {
                for vertex in quad {
                    vertex.pos.y -= lift;
                }
            }
        }
    }
    galley
}

/// How one word stands as it is sung: how large it is, how far it is
/// lowered as a share of the font size, and how much it glows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    scale: f32,
    drop: f32,
    glow: f32,
}

impl Pose {
    /// A word waiting: a little small, which leaves wider gaps around it.
    const WAITING: Self = Self {
        scale: 0.95,
        drop: 0.01,
        glow: 0.0,
    };
    const SUNG: Self = Self {
        scale: 1.0,
        drop: 0.0,
        glow: 0.0,
    };

    /// `t` of the way through being sung: it swells past its full size,
    /// rises and glows, and settles.
    fn at(t: f32) -> Self {
        let through = |points: &[(f32, f32)]| {
            let next = points.partition_point(|(at, _)| *at <= t);
            match (
                next.checked_sub(1).map(|last| points[last]),
                points.get(next),
            ) {
                (Some((from, start)), Some((to, end))) => {
                    let along = (t - from) / (to - from);
                    egui::lerp(start..=*end, along * along * (3.0 - 2.0 * along))
                }
                (Some((_, last)), None) => last,
                (None, _) => points[0].1,
            }
        };
        Self {
            scale: through(&[(0.0, Self::WAITING.scale), (0.7, 1.025), (1.0, 1.0)]),
            drop: through(&[(0.0, Self::WAITING.drop), (0.9, -1.0 / 60.0), (1.0, 0.0)]),
            glow: through(&[(0.0, 0.0), (0.2, 1.0), (0.6, 1.0), (1.0, 0.0)]),
        }
    }
}

/// The shortest a word takes to swell and settle, however fast it is sung.
const SHORTEST_SWELL_MS: f32 = 260.0;
/// A word held at least this long has its letters swell one after another.
const HELD_MS: u32 = 1000;

/// A line of timed words in full screen: what is drawn of it now, and the
/// words that glow on their own.
struct Sung {
    galley: std::sync::Arc<egui::Galley>,
    glow: Option<std::sync::Arc<egui::Galley>>,
}

/// The line laid out in one colour, each word at its full size.
fn words_galley(
    ui: &egui::Ui,
    words: &[crate::lyrics::Word],
    font: egui::FontId,
    wrap: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut text = String::new();
    for (index, word) in words.iter().enumerate() {
        text.push_str(&word.text);
        if !word.joined && index + 1 < words.len() {
            text.push(' ');
        }
    }
    let mut job = egui::text::LayoutJob::simple(text, font, Color32::WHITE, wrap);
    job.wrap.max_width = wrap;
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

/// `galley`, from [`words_galley`], as it stands at `position_ms`: each word
/// posed for how far it has been sung, and filled with white from the left
/// over a soft edge. `waiting` and `sung` are how bright its words are
/// before and after. Nothing is laid out again, so nothing moves to another
/// row.
fn sing(
    mut galley: std::sync::Arc<egui::Galley>,
    words: &[crate::lyrics::Word],
    size: f32,
    position_ms: u32,
    gone: bool,
    waiting: f32,
    sung: f32,
) -> Sung {
    // Pieces of one word move together, so no gap opens inside it.
    let mut whole = Vec::with_capacity(words.len());
    let mut wholes: Vec<(u32, u32)> = Vec::new();
    for (index, word) in words.iter().enumerate() {
        if index > 0 && words[index - 1].joined {
            if let Some(last) = wholes.last_mut() {
                last.1 = word.end_ms.max(last.1);
            }
        } else {
            wholes.push((word.start_ms, word.end_ms));
        }
        whole.push(wholes.len() - 1);
    }
    let progress: Vec<f32> = wholes
        .iter()
        .map(|(start, end)| {
            let long = (end.saturating_sub(*start) as f32).max(SHORTEST_SWELL_MS);
            if gone {
                1.0
            } else {
                (position_ms.saturating_sub(*start) as f32 / long).min(1.0)
            }
        })
        .collect();
    // Which piece each character of the text belongs to, and which of the
    // piece's letters it is.
    let mut owner = Vec::with_capacity(galley.job.text.len());
    for (index, word) in words.iter().enumerate() {
        owner.extend((0..word.text.chars().count()).map(|letter| Some((index, letter))));
        if !word.joined && index + 1 < words.len() {
            owner.push(None);
        }
    }
    let chars: Vec<char> = galley.job.text.chars().collect();
    let edge = size * 0.9;
    let mut cursor = 0;
    let mut glows = Vec::new();
    for (row_index, placed) in std::sync::Arc::make_mut(&mut galley)
        .rows
        .iter_mut()
        .enumerate()
    {
        let row = std::sync::Arc::make_mut(&mut placed.row);
        // The glyphs follow the text in order; a wrap may drop a space.
        let owners: Vec<_> = row
            .glyphs
            .iter()
            .map(|glyph| {
                while cursor < chars.len() && chars[cursor] != glyph.chr {
                    cursor += 1;
                }
                let found = owner.get(cursor).copied().flatten();
                cursor += 1;
                found
            })
            .collect();
        let mut pieces: std::collections::HashMap<usize, (f32, f32)> = Default::default();
        let mut spans: std::collections::HashMap<usize, (f32, f32)> = Default::default();
        for (glyph, owner) in row.glyphs.iter().zip(&owners) {
            let Some((index, _)) = *owner else { continue };
            let (left, right) = (glyph.pos.x, glyph.max_x());
            for span in [
                pieces.entry(index).or_insert((left, right)),
                spans.entry(whole[index]).or_insert((left, right)),
            ] {
                *span = (span.0.min(left), span.1.max(right));
            }
        }
        for (glyph, owner) in row.glyphs.iter_mut().zip(&owners) {
            let Some((index, letter)) = *owner else {
                continue;
            };
            let word = &words[index];
            let through = progress[whole[index]];
            let pose = if gone { Pose::SUNG } else { Pose::at(through) };
            let filled = if gone { 1.0 } else { word.sung(position_ms) };
            // A long note swells letter by letter as it is held.
            let bump = if !gone && word.end_ms.saturating_sub(word.start_ms) >= HELD_MS {
                let at = filled * word.text.chars().count() as f32 - letter as f32 - 0.5;
                (-at * at / 3.0).exp() * (filled * std::f32::consts::PI).sin().max(0.0)
            } else {
                0.0
            };
            let (left, right) = spans[&whole[index]];
            let word_middle = (left + right) / 2.0;
            let letter_middle = (glyph.pos.x + glyph.max_x()) / 2.0;
            let baseline = glyph.pos.y;
            let swell = 1.0 + 0.07 * bump;
            let lower = (pose.drop - 0.035 * bump) * size;
            let place = |x: f32, y: f32| {
                let x = letter_middle + (x - letter_middle) * swell;
                pos2(
                    word_middle + (x - word_middle) * pose.scale,
                    baseline + (y - baseline) * pose.scale * swell + lower,
                )
            };
            let (from, to) = pieces[&index];
            let front = from + filled * (to - from + edge);
            let first = glyph.first_vertex as usize;
            if !glyph.uv_rect.is_nothing()
                && let Some(quad) = row.visuals.mesh.vertices.get_mut(first..first + 4)
            {
                for vertex in quad {
                    let lit = ((front - vertex.pos.x) / edge).clamp(0.0, 1.0);
                    vertex.color = white(egui::lerp(waiting..=sung, lit));
                    vertex.pos = place(vertex.pos.x, vertex.pos.y);
                }
                // Longer words glow more; a passing one hardly does.
                let held = (word.end_ms.saturating_sub(word.start_ms) as f32 / 700.0).min(1.0);
                let glow = pose.glow * held * filled.sqrt();
                if glow > 0.02 {
                    glows.push((row_index, first, glow));
                }
            }
            // An emoji's picture is painted from its glyph.
            glyph.pos = place(glyph.pos.x, glyph.pos.y);
            glyph.uv_rect.offset *= pose.scale * swell;
            glyph.uv_rect.size *= pose.scale * swell;
        }
    }
    let glow = (!glows.is_empty()).then(|| {
        let mut glow = galley.clone();
        let rows = &mut std::sync::Arc::make_mut(&mut glow).rows;
        for placed in rows.iter_mut() {
            for vertex in &mut std::sync::Arc::make_mut(&mut placed.row)
                .visuals
                .mesh
                .vertices
            {
                vertex.color = Color32::TRANSPARENT;
            }
        }
        for (row, first, strength) in glows {
            let drawn = &galley.rows[row].row.visuals.mesh.vertices[first..first + 4];
            let row = std::sync::Arc::make_mut(&mut rows[row].row);
            for (vertex, drawn) in row.visuals.mesh.vertices[first..first + 4]
                .iter_mut()
                .zip(drawn)
            {
                vertex.color = drawn.color.gamma_multiply(strength);
            }
        }
        glow
    });
    Sung { galley, glow }
}

/// White at `strength`.
fn white(strength: f32) -> Color32 {
    Color32::from_white_alpha((strength.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The light around the word being sung: faint copies in two rings.
fn glow_text(
    ui: &egui::Ui,
    at: egui::Pos2,
    galley: &std::sync::Arc<egui::Galley>,
    size: f32,
    opacity: f32,
) {
    let mut painter = ui.painter().clone();
    for (reach, strength) in [(0.05, 0.07), (0.12, 0.035)] {
        painter.set_opacity(ui.opacity() * opacity * strength);
        for step in 0..8 {
            let angle = step as f32 * std::f32::consts::TAU / 8.0;
            let offset = vec2(angle.cos(), angle.sin()) * size * reach;
            painter.galley(at + offset, galley.clone(), Color32::WHITE);
        }
    }
}

/// `galley` drawn at `at` with `opacity`, and softened by `soft` points: a
/// few faint copies around it stand in for a blur, which egui has none of.
fn soft_text(
    ui: &egui::Ui,
    at: egui::Pos2,
    galley: std::sync::Arc<egui::Galley>,
    soft: f32,
    opacity: f32,
) {
    let mut painter = ui.painter().clone();
    if soft < 0.3 {
        painter.set_opacity(opacity);
        painter.galley(at, galley, Color32::WHITE);
        return;
    }
    painter.set_opacity(opacity * 0.3);
    painter.galley(at, galley.clone(), Color32::WHITE);
    // Together about as bright as the words drawn once.
    painter.set_opacity(opacity * 0.12);
    for step in 0..6 {
        let angle = step as f32 * std::f32::consts::TAU / 6.0;
        let offset = vec2(angle.cos(), angle.sin()) * soft;
        painter.galley(at + offset, galley.clone(), Color32::WHITE);
    }
}

/// Where the lyrics come from, small and quiet at their end, as the source
/// asks: the provider always, and for a community sync who uploaded it and
/// who made it, each linking to their page.
fn credit_line(ui: &mut egui::Ui, credit: &crate::lyrics::Credit, color: Color32) {
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let font = theme::regular(13.0);
        let quiet = |ui: &mut egui::Ui, words: &str| {
            ui.label(egui::RichText::new(words).font(font.clone()).color(color));
        };
        quiet(ui, &format!("Lyrics from {}", credit.provider));
        let person = |ui: &mut egui::Ui, lead: &str, who: &crate::lyrics::Person| {
            quiet(ui, lead);
            let name = egui::RichText::new(&who.name)
                .font(theme::semibold(13.0))
                .color(color);
            if who.url.is_empty() {
                ui.label(name);
            } else {
                ui.hyperlink_to(name, &who.url);
            }
        };
        if let Some(uploader) = &credit.uploader {
            person(ui, "· uploaded by", uploader);
        }
        if let Some(maker) = &credit.maker {
            person(ui, ", made by", maker);
        }
    });
}

fn fullscreen_contents(app: &mut App, ui: &mut egui::Ui) {
    let palette = theme::Palette::dark();
    let Some(now) = app.now_playing() else {
        widgets::empty_state(
            ui,
            &palette,
            Icon::Mic,
            &gettext(app.locale, "Nothing playing"),
            &gettext(app.locale, "Play a song to see its lyrics."),
        );
        return;
    };
    let lyrics = match &app.lyrics {
        Loadable::NotLoaded | Loadable::Loading => {
            widgets::loading_row(ui, &palette, app.locale);
            return;
        }
        Loadable::Failed(error) => {
            let message = gettext(
                app.locale,
                // Translators: Keep {error} unchanged. It is the original failure detail.
                "Couldn't fetch the lyrics: {error}",
            )
            .replace("{error}", error);
            ui.add_space(8.0);
            theme::text(ui, message, theme::regular(13.0), palette.text);
            ui.add_space(8.0);
            if theme::pill_button(ui, &palette, &gettext(app.locale, "Try again"), false).clicked()
            {
                app.actions.push(Action::RetryLyrics);
            }
            return;
        }
        Loadable::Loaded(None) => {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Mic,
                &gettext(app.locale, "No lyrics"),
                &gettext(app.locale, "No lyrics found for this track."),
            );
            return;
        }
        Loadable::Loaded(Some(lyrics)) if lyrics.instrumental => {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Music,
                &gettext(app.locale, "Instrumental"),
                &gettext(app.locale, "No timed lyrics for this track."),
            );
            return;
        }
        Loadable::Loaded(Some(lyrics)) => lyrics.clone(),
    };

    let active = lyrics.active_line(now.position_ms);
    let position = lyrics_position(lyrics.synced, active, now.position_ms, now.duration_ms);
    // A Follow click resets the remembered position after drawing. Other frames
    // record the shown position before any line-click action restores following.
    if !app
        .actions
        .iter()
        .any(|action| matches!(action, Action::FollowLyrics))
    {
        app.actions.push(Action::LyricsLineShown(position));
    }
    let viewport = ui.available_rect_before_wrap();
    let manual_scroll = ui.rect_contains_pointer(viewport)
        && ui.input(|input| {
            input.smooth_scroll_delta.y != 0.0
                || (input.pointer.primary_down() && input.pointer.delta().y != 0.0)
        });
    let following = app.lyrics_following && !manual_scroll;
    let follow = following && app.lyrics_line_shown != Some(position);
    let animation = crate::motion::scroll(ui.ctx(), FULL_RISE_SECONDS);
    let size = (ui.available_width() * 0.062).clamp(28.0, 56.0);
    ui.spacing_mut().scroll.fade.strength = 0.0;
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("fullscreen-lyrics-scroll", &now.uri))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    let idle = super::fullscreen::idle(ui.ctx());
    // While the lines follow the song they are held where the line being
    // sung is at its place, rising to the next one in one quick sweep.
    let rise_id = egui::Id::unique("fullscreen-lyrics-rise").with(&now.uri);
    let target_id = rise_id.with("target");
    let holding = following && lyrics.synced;
    if holding && let Some(target) = ui.data(|data| data.get_temp::<f32>(target_id)) {
        area = area.vertical_scroll_offset(crate::motion::glide(
            ui.ctx(),
            rise_id,
            target,
            FULL_RISE_SECONDS,
        ));
    }
    // The top and the height of what is being sung, from the first line's
    // top; before the first line the view sits at the start.
    let mut singing = active.is_none().then_some((0.0, f32::INFINITY));
    let shown = area.show(ui, |ui| {
        let content_top = ui.cursor().top();
        let place = |rect: Rect| Some((rect.top() - content_top, rect.height()));
        // Room for the first line to sit where a sung line sits, and for
        // the last to rise to it.
        let (padding, below) = if lyrics.synced {
            (
                (viewport.height() * FULL_SUNG_LINE_AT - size).max(12.0),
                viewport.height() * (1.0 - FULL_SUNG_LINE_AT),
            )
        } else {
            (12.0, 60.0)
        };
        ui.add_space(padding);
        let wrap = ui.available_width();
        let position = now.position_ms;
        let extras = Extras::of(ui.ctx());
        // Long instrumental stretches show three dots instead of a line:
        // before the first words, after a line that ends long before the
        // next, and in place of a line with no words.
        let interlude_after = |index: usize| -> Option<(u32, u32)> {
            if !lyrics.synced {
                return None;
            }
            let line = &lyrics.lines[index];
            let next = lyrics.lines.get(index + 1)?.at_ms?;
            let start = if line.text.trim().is_empty() {
                line.at_ms?
            } else {
                line.end_ms?
            };
            (next.saturating_sub(start) >= INTERLUDE_MS).then_some((start, next))
        };
        let intro = lyrics
            .lines
            .first()
            .and_then(|line| line.at_ms)
            .filter(|first| lyrics.synced && *first >= INTERLUDE_MS)
            .map(|first| (0, first));
        let inside =
            |gap: Option<(u32, u32)>| gap.filter(|(from, to)| (*from..*to).contains(&position));
        if let Some(gap) = intro
            && let Some(dots) = interlude_dots(
                ui,
                ("intro", &now.uri),
                size,
                gap,
                inside(Some(gap)).is_some(),
                position,
            )
        {
            singing = place(dots);
        }
        for (index, line) in lyrics.lines.iter().enumerate() {
            let gap = interlude_after(index);
            let resting = inside(gap).is_some();
            // A line with no words is drawn as its interlude's dots.
            if lyrics.synced && line.text.trim().is_empty() && gap.is_some() {
                if let Some(gap) = gap
                    && let Some(dots) =
                        interlude_dots(ui, ("line", &now.uri, index), size, gap, resting, position)
                {
                    singing = place(dots);
                }
                continue;
            }
            // The line stays lit until its interlude begins.
            let is_active = active == Some(index) && !resting;
            let line_id = egui::Id::unique("lyric-line").with(("fullscreen", &now.uri, index));
            let ctx = ui.ctx().clone();
            let glide = |part: &str, target: f32, seconds: f32| {
                crate::motion::glide(&ctx, line_id.with(part), target, seconds)
            };
            // A line lights up as it starts and falls back once sung. A
            // line gone by stays brighter than those to come.
            let gone = lyrics.synced && !is_active && active.is_some_and(|active| index <= active);
            let lit = if is_active || !lyrics.synced {
                1.0
            } else {
                0.0
            };
            let lit = glide("lit", lit, 0.25);
            let rest = if gone { FULL_PAST } else { FULL_COMING };
            let rest = glide("rest", rest, 0.25);
            // The line under the pointer is one to jump to: a light band
            // across the column, and its words in full.
            let pointed_id = line_id.with("under the pointer");
            let pointed = !idle
                && lyrics.synced
                && line.at_ms.is_some()
                && ctx.data(|data| data.get_temp::<bool>(pointed_id)) == Some(true);
            let pointed = glide("pointed", if pointed { 1.0 } else { 0.0 }, 0.2);
            let waiting = egui::lerp(rest..=FULL_WAITING, lit);
            let waiting = egui::lerp(waiting..=1.0, pointed * (1.0 - lit));
            let sung = egui::lerp(rest..=1.0, lit.max(pointed));
            // Lines further off blur a little while the view follows the
            // song, and are sharp once the reader looks around.
            let distance = match active {
                Some(active) if following && lyrics.synced => index.abs_diff(active) as f32,
                _ => 0.0,
            };
            let soft = glide("soft", ((distance - 1.0) * 0.5).clamp(0.0, 1.6), 0.35);
            // A timed line with no words is the band playing on.
            let text = if line.text.is_empty() && lyrics.synced {
                "\u{266a}"
            } else {
                line.text.as_str()
            };
            let font = theme::bold(size);
            let timed = lyrics.synced && !line.words.is_empty();
            if timed && is_active {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(8));
            }
            // Words read from the right are filled letter by letter as
            // in the side panel: the poses run from the left.
            let row = |ui: &egui::Ui, words: &[crate::lyrics::Word], font: egui::FontId| {
                if crate::bidi::is_rtl(text) {
                    let (from, to) = (white(waiting), white(sung));
                    let galley = sweep_galley(ui, words, font, wrap, position, lit, to, from);
                    return Sung { galley, glow: None };
                }
                let size = font.size;
                let galley = words_galley(ui, words, font, wrap);
                sing(galley, words, size, position, gone, waiting, sung)
            };
            let line_text = if timed {
                row(ui, &line.words, font)
            } else {
                let color = white(sung);
                let galley =
                    crate::bidi::layout(ui.painter(), text, font, color, wrap, usize::MAX, None);
                Sung { galley, glow: None }
            };
            // Rows beneath the line: background vocals, then the
            // romanisation and the translation when they are switched on.
            let mut rows = Vec::new();
            if !line.background.is_empty() {
                rows.push((
                    row(ui, &line.background, theme::medium(size * 0.66)),
                    egui::lerp(0.7..=1.0, lit),
                ));
            }
            let quiet_row = |ui: &egui::Ui, words: &str, font: egui::FontId, strength: f32| {
                let color = white(sung);
                let galley =
                    crate::bidi::layout(ui.painter(), words, font, color, wrap, usize::MAX, None);
                (Sung { galley, glow: None }, strength)
            };
            if extras.romanized
                && let Some(romanized) = &line.romanized
            {
                rows.push(quiet_row(ui, romanized, theme::semibold(size * 0.52), 0.9));
            }
            if extras.translated
                && let Some(translation) = &line.translation
            {
                rows.push(quiet_row(
                    ui,
                    translation,
                    theme::regular(size * 0.46),
                    0.75,
                ));
            }
            let height = line_text.galley.size().y
                + rows
                    .iter()
                    .map(|(row, _)| row.galley.size().y + 2.0)
                    .sum::<f32>();
            let (rect, response) = ui.allocate_exact_size(vec2(wrap, height), Sense::click());
            let edge = ((rect.center().y - viewport.top())
                .min(viewport.bottom() - rect.center().y)
                / (size * 2.0))
                .clamp(0.0, 1.0);
            let opacity = edge * edge * (3.0 - 2.0 * edge);
            // A second singer's lines sit against the right edge.
            let x_for = |width: f32| {
                if line.opposite {
                    rect.right() - width
                } else {
                    rect.left()
                }
            };
            ctx.data_mut(|data| data.insert_temp(pointed_id, response.hovered()));
            if ui.is_rect_visible(rect) && opacity > 0.0 {
                if pointed > 0.0 {
                    let clip = ui.clip_rect().expand2(vec2(14.0, 0.0));
                    ui.painter().with_clip_rect(clip).rect_filled(
                        rect.expand2(vec2(14.0, size * 0.2)),
                        egui::CornerRadius::same(10),
                        white(0.11 * pointed * opacity),
                    );
                }
                let mut y = rect.top();
                for (words, strength) in std::iter::once((line_text, 1.0)).chain(rows) {
                    let at = pos2(x_for(words.galley.size().x), y);
                    y += words.galley.size().y + 2.0;
                    let opacity = opacity * strength;
                    if let Some(glow) = &words.glow {
                        glow_text(ui, at, glow, size, opacity);
                    }
                    soft_text(ui, at, words.galley, soft * (1.0 - pointed), opacity);
                }
            }
            if lyrics.synced
                && response.clicked()
                && let Some(at_ms) = line.at_ms
            {
                app.actions.push(Action::Seek(at_ms));
                app.actions.push(Action::FollowLyrics);
            }
            if is_active {
                singing = place(rect);
            }
            ui.add_space(size * 0.6);
            if let Some(gap) = gap
                && let Some(dots) =
                    interlude_dots(ui, ("after", &now.uri, index), size, gap, resting, position)
            {
                singing = place(dots);
            }
        }
        // Words without timing can only be followed by the clock: sit
        // at the part of the text the song is probably at.
        if follow && !lyrics.synced {
            show_unsynced_position(
                ui,
                viewport.height(),
                now.position_ms,
                now.duration_ms,
                Some(animation),
            );
        }
        if let Some(credit) = &lyrics.credit {
            credit_line(ui, credit, palette.text.gamma_multiply(0.7));
        }
        ui.add_space(below.max(60.0));
    });
    if holding && let Some((top, height)) = singing {
        let above = (viewport.height() * FULL_SUNG_LINE_AT - height / 2.0).max(0.0);
        let most = (shown.content_size.y - shown.inner_rect.height()).max(0.0);
        let target = (top - above).clamp(0.0, most).round();
        let last = ui.data_mut(|data| {
            let last = data.get_temp::<f32>(target_id);
            data.insert_temp(target_id, target);
            last
        });
        if last != Some(target) {
            ui.ctx().request_repaint();
        }
    } else if !holding {
        // Going back to the song sets off from wherever the reader left.
        crate::motion::place(ui.ctx(), rise_id, shown.state.clamped_offset().y);
    }
    // Scrolling by hand means the reader wants to look elsewhere; a few
    // seconds after the last scroll the words go back to the song.
    if manual_scroll && app.lyrics_following {
        app.actions.push(Action::PauseLyricsFollow);
    }
    let scrolled_id = egui::Id::unique("fullscreen-lyrics-scrolled");
    let clock = ui.input(|input| input.time);
    if manual_scroll {
        ui.data_mut(|data| data.insert_temp(scrolled_id, clock));
    } else if !app.lyrics_following && lyrics.synced {
        let last = ui
            .data(|data| data.get_temp::<f64>(scrolled_id))
            .unwrap_or(clock);
        let left = FOLLOW_AGAIN_SECONDS - (clock - last);
        if left <= 0.0 {
            app.actions.push(Action::FollowLyrics);
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }
    if now.playing
        && lyrics.synced
        && let Some(next) = lyrics
            .lines
            .iter()
            .filter_map(|line| line.at_ms)
            .find(|at| *at > now.position_ms)
    {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(u64::from(
                next - now.position_ms,
            )));
    }
}

#[cfg(test)]
mod tests {
    use super::{fullscreen_content_width, preferred_backdrop_art};

    /// A word waits a little small, swells past its full size as it is sung
    /// and settles at it, without a glow left behind.
    #[test]
    fn a_word_swells_as_it_is_sung_and_settles() {
        use super::Pose;
        assert_eq!(Pose::at(0.0), Pose::WAITING);
        assert!(Pose::at(0.7).scale > 1.0 && Pose::at(0.5).glow > 0.9);
        assert_eq!(Pose::at(1.0), Pose::SUNG);
    }

    /// The word being sung fills from its left, those before it are full,
    /// those after it wait, and no word moves to another row.
    #[test]
    fn full_screen_words_fill_in_turn_without_moving_rows() {
        let ctx = egui::Context::default();
        let word = |start_ms: u32, text: &str| crate::lyrics::Word {
            start_ms,
            end_ms: start_ms + 500,
            text: text.into(),
            joined: false,
        };
        let words = [word(0, "one"), word(500, "wide"), word(1000, "three")];
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let font = egui::FontId::proportional(20.0);
            let plain = super::words_galley(ui, &words, font, 70.0);
            let alphas = |at: u32, gone: bool| -> Vec<u8> {
                let sung = super::sing(plain.clone(), &words, 20.0, at, gone, 0.5, 1.0).galley;
                assert_eq!(sung.rows.len(), plain.rows.len());
                sung.rows
                    .iter()
                    .flat_map(|row| {
                        row.row.glyphs.iter().filter_map(|glyph| {
                            let first = glyph.first_vertex as usize;
                            (!glyph.uv_rect.is_nothing())
                                .then(|| row.row.visuals.mesh.vertices[first].color.a())
                        })
                    })
                    .collect()
            };
            let middle = alphas(750, false);
            assert!(middle[..3].iter().all(|alpha| *alpha == 255), "sung");
            assert!(middle[3] > middle[6], "fills from the left");
            assert!(middle[7..].iter().all(|alpha| *alpha == 128), "waiting");
            assert!(alphas(0, true).iter().all(|alpha| *alpha == 255), "gone by");
        });
        output.textures_delta.clear();
    }

    /// The letter being sung rises, with its drawn quad; the others stay.
    #[test]
    fn a_sung_letter_hops_and_the_rest_stay() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let mut job = egui::text::LayoutJob::default();
            job.append(
                "ab",
                0.0,
                egui::TextFormat::simple(egui::FontId::proportional(20.0), egui::Color32::WHITE),
            );
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            let glyphs = |galley: &egui::Galley| {
                galley.rows[0]
                    .row
                    .glyphs
                    .iter()
                    .map(|glyph| (glyph.pos.y, glyph.first_vertex as usize))
                    .collect::<Vec<_>>()
            };
            let before = glyphs(&galley);
            let first_quad_y = galley.rows[0].row.visuals.mesh.vertices[before[0].1].pos.y;
            let hopped = super::hop_letters(galley, &[3.0, 0.0]);
            let after = glyphs(&hopped);
            assert_eq!(after[0].0, before[0].0 - 3.0, "the sung letter rises");
            assert_eq!(after[1].0, before[1].0, "the next one waits");
            assert_eq!(
                hopped.rows[0].row.visuals.mesh.vertices[after[0].1].pos.y,
                first_quad_y - 3.0,
                "and is drawn where it rose to"
            );
        });
        output.textures_delta.clear();
    }

    /// The room past the last line is only what the centre of the line being
    /// sung still needs to reach its place: none when the lines below already
    /// fill the view, and more as they run out.
    #[test]
    fn room_after_the_sung_line_is_only_what_it_still_needs() {
        let h = 1000.0;
        assert_eq!(super::room_after_sung_line(h, 100.0, None), 0.0);
        assert_eq!(super::room_after_sung_line(h, 100.0, Some(5000.0)), 0.0);
        // From a centre 400 to a last bottom 900, plus the 27 gap, the
        // room left under a 100-tall row is 273.
        let below = super::content_below_sung_line(Some(400.0), 900.0, 27.0);
        assert_eq!(below, Some(527.0));
        assert_eq!(super::room_after_sung_line(h, 100.0, below), 273.0);
    }

    /// A row too tall for the follow position to let it rise is clamped to
    /// the top, so its room is measured from there rather than 20% down.
    #[test]
    fn a_tall_sung_row_does_not_need_room_above_its_clamped_follow() {
        let h = 1000.0;
        // A 600-tall final row: above clamps to zero, so only the 300 below
        // its centre and the 27 gap need room.
        let below = super::content_below_sung_line(Some(300.0), 600.0, 27.0);
        assert_eq!(super::above_sung_line(h, 600.0), 0.0);
        assert_eq!(below, Some(327.0));
        assert_eq!(super::room_after_sung_line(h, 600.0, below), 373.0);
        // A short row still rises to SUNG_LINE_AT.
        assert_eq!(super::above_sung_line(h, 100.0), 150.0);
    }

    /// Words without timing have no sung line to raise, so both views keep a
    /// small floor at the end instead of 80% of the view.
    #[test]
    fn untimed_lyrics_leave_only_the_small_end_floor() {
        let h = 1000.0;
        assert_eq!(super::end_room(h, false, 0.0, None), 60.0);
        assert_eq!(super::end_room(h, false, 0.0, Some(900.0)), 60.0);
        assert_ne!(
            super::end_room(h, false, 0.0, None),
            h * (1.0 - super::SUNG_LINE_AT)
        );
        // The timed path still returns what the sung line needs.
        assert_eq!(super::end_room(h, true, 100.0, Some(527.0)), 273.0);
    }

    /// A line growing into the sung line is laid out at one of two sizes all
    /// the way, and scaled to the rest, so the font atlas is asked for two
    /// sizes however long the songs go on.
    #[test]
    fn a_growing_line_is_drawn_from_the_quiet_or_the_sung_letters() {
        let sung = super::SUNG_LINE_GROWTH;
        for step in 0..=300 {
            let grown = 1.0 + (sung - 1.0) * step as f32 / 300.0;
            let (drawn, scale) = super::drawn_from(grown);
            assert!(drawn == 1.0 || drawn == sung, "step {step}");
            assert!((drawn * scale - grown).abs() < 1e-6, "step {step}");
        }
        // At rest a line is its letters as they were drawn.
        assert_eq!(super::drawn_from(1.0), (1.0, 1.0));
        assert_eq!(super::drawn_from(sung), (sung, 1.0));
    }

    /// A lyric line laid out at `size` points.
    fn line(ui: &egui::Ui, size: f32) -> std::sync::Arc<egui::Galley> {
        line_of(ui, "Words of a song", size)
    }

    /// `text` as a lyric line laid out at `size` points.
    fn line_of(ui: &egui::Ui, text: &str, size: f32) -> std::sync::Arc<egui::Galley> {
        crate::bidi::layout(
            ui.painter(),
            text,
            crate::theme::bold(size),
            egui::Color32::WHITE,
            f32::INFINITY,
            usize::MAX,
            None,
        )
    }

    /// What the font atlas holds after a pass that draws `pass`.
    fn atlas_after(ctx: &egui::Context, pass: impl Fn(&egui::Ui)) -> egui::ColorImage {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| pass(ui));
        output.textures_delta.clear();
        ctx.fonts(|fonts| fonts.image())
    }

    /// A scaled line takes the room of its size and is made of the letters
    /// already in the font atlas, where a line laid out at a size of its own
    /// adds its letters to it.
    #[test]
    fn a_scaled_line_adds_no_letters_to_the_font_atlas() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        // Fonts set on a context take effect from its next pass.
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let before = atlas_after(&ctx, |ui| {
            let _galley = line(ui, 30.0);
        });
        let after = atlas_after(&ctx, |ui| {
            let size = line(ui, 30.0).size();
            for step in 1..=20 {
                let scale = 1.0 + 0.15 * step as f32 / 20.0;
                let grown = super::scaled(line(ui, 30.0), scale).size();
                assert!((grown.x - size.x * scale).abs() < 0.01, "step {step}");
                assert!((grown.y - size.y * scale).abs() < 0.01, "step {step}");
            }
        });
        assert!(before == after, "a scaled line added letters");
        let resized = atlas_after(&ctx, |ui| {
            let _galley = line(ui, 31.5);
        });
        assert!(after != resized, "a size of its own adds its letters");
    }

    /// Whether every letter `galley` draws has its middle inside the span
    /// its glyph says it takes.
    fn letters_in_place(galley: &egui::Galley) -> bool {
        galley.rows.iter().all(|placed| {
            let row = &placed.row;
            row.glyphs.iter().all(|glyph| {
                if glyph.uv_rect.is_nothing() {
                    return true;
                }
                let first = glyph.first_vertex as usize;
                let quad = &row.visuals.mesh.vertices[first..first + 4];
                let middle = quad.iter().map(|vertex| vertex.pos.x).sum::<f32>() / 4.0;
                (glyph.pos.x..=glyph.max_x()).contains(&middle)
            })
        })
    }

    /// A scaled line's glyphs say where its letters now are. An emoji's
    /// picture is painted from its glyph, so on a growing line it would
    /// otherwise stay where the emoji was laid out, off its place by more
    /// the further along the line it is.
    #[test]
    fn a_scaled_line_keeps_each_glyph_under_its_letter() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        // Fonts set on a context take effect from its next pass.
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let text = "Words of a song that goes on \u{1F600} and on";
            let laid_out = line_of(ui, text, 30.0);
            assert!(letters_in_place(&laid_out), "as laid out");
            for scale in [0.935, 1.05, 1.075] {
                let scaled = super::scaled(laid_out.clone(), scale);
                assert!(letters_in_place(&scaled), "scaled by {scale}");
            }
        });
        output.textures_delta.clear();
    }

    /// Art that fills its picture is one layer, as dark as the art under
    /// black would be. Without art the same black lies over the bare window.
    #[test]
    fn the_backdrop_is_one_layer_as_dark_as_art_under_black() {
        let (tint, veil) = super::backdrop_layers(Some((true, 200)));
        assert_eq!(tint, Some([192, 180]));
        assert_eq!(veil, None, "art that fills its picture needs no black");
        assert_eq!(super::backdrop_layers(None), (None, Some([10, 26])));
    }

    /// A cover with see-through parts shows the window through them, and
    /// only black over the whole view darkens that.
    #[test]
    fn a_see_through_cover_keeps_the_black_over_it() {
        let (tint, veil) = super::backdrop_layers(Some((false, 200)));
        assert_eq!(tint, Some([200, 200]));
        assert_eq!(veil, Some([10, 26]));
        let under = |veil: u8| (200.0 * (1.0 - f32::from(veil) / 255.0)).round() as u8;
        let (whole, _) = super::backdrop_layers(Some((true, 200)));
        assert_eq!(whole, Some([under(10), under(26)]));
    }

    /// A colourful cover keeps its light, a pale one gives way to the words.
    #[test]
    fn a_pale_cover_is_dimmed_more_than_a_colourful_one() {
        assert_eq!(super::backdrop_art(0.0), 245);
        assert_eq!(super::backdrop_art(0.4), 245);
        assert_eq!(super::backdrop_art(1.0), 140);
        assert!(super::backdrop_art(0.7) < 245);
    }

    #[test]
    fn fullscreen_backdrop_prefers_small_art_with_large_art_as_fallback() {
        let small = "small".to_string();
        let large = "large".to_string();
        assert_eq!(
            preferred_backdrop_art(Some(small.clone()), Some(large.clone())),
            Some(small)
        );
        assert_eq!(
            preferred_backdrop_art(None, Some(large.clone())),
            Some(large)
        );
        assert_eq!(preferred_backdrop_art(None, None), None);
    }

    #[test]
    fn fullscreen_content_width_never_inverts_a_narrow_viewport() {
        for viewport_width in [0.0, 24.0, 47.0, 48.0, 64.0, 760.0, 2_000.0] {
            let width = fullscreen_content_width(viewport_width);
            assert!(width >= 0.0);
            assert!(width <= (viewport_width - 48.0).max(0.0));
        }
        assert_eq!(fullscreen_content_width(47.0), 0.0);
        assert_eq!(fullscreen_content_width(2_000.0), 960.0);
    }

    /// A white picture ends up as dark as the dimmed art, and full white
    /// words on it above WCAG's 7:1.
    #[test]
    fn white_is_dimmed_until_the_words_read_on_it() {
        let dim = super::backdrop_dim(1.0);
        let linear = |value: f32| ((value + 0.055) / 1.055).powf(2.4);
        let contrast = 1.05 / (linear(dim) + 0.05);
        assert!(contrast >= 7.0, "{contrast}");
    }

    #[test]
    fn a_dark_picture_is_dimmed_less_but_never_left_alone() {
        assert!(super::backdrop_dim(0.1) > super::backdrop_dim(1.0));
        assert!(super::backdrop_dim(0.0) <= 0.32);
    }

    #[test]
    fn unsynced_scroll_center_clamps_to_the_reachable_scroll_range() {
        let top = 12.0;
        let height = 2000.0;
        let viewport = 600.0;
        let max_offset = height + super::UNSYNCED_END_ROOM - viewport;

        // Start of track clamps to offset 0 (centre of first viewport).
        assert_eq!(
            super::unsynced_scroll_center(top, height, viewport, 0, 200_000),
            Some(top + viewport * 0.5)
        );
        // Middle of track centres the estimated reading point.
        assert_eq!(
            super::unsynced_scroll_center(top, height, viewport, 100_000, 200_000),
            Some(top + height * 0.5)
        );
        // End of track clamps to max_offset instead of overshooting past it.
        assert_eq!(
            super::unsynced_scroll_center(top, height, viewport, 200_000, 200_000),
            Some(top + max_offset + viewport * 0.5)
        );
        // Short lyrics that already fit in the viewport need no scroll.
        assert_eq!(
            super::unsynced_scroll_center(top, 300.0, viewport, 100_000, 200_000),
            None
        );
        // Unknown duration needs no scroll.
        assert_eq!(
            super::unsynced_scroll_center(top, height, viewport, 0, 0),
            None
        );
    }
}
