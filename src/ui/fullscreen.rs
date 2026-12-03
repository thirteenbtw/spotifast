//! The full screen "now playing" look: a large cover that shows its controls
//! while the pointer is over it, the song's progress and volume beneath it,
//! the title and artists, and a small pill in the corner for the lyrics and
//! the queue.
//!
//! Everything here paints at fixed rects inside the column it is given, so
//! controls that come and go never move anything else.

use egui::{Align, Color32, CornerRadius, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::Action;
use crate::player::RepeatMode;
use crate::theme::{self, Icon};

use super::widgets;

/// What the column holds below the cover: the progress row, the volume row,
/// the title and the artists, with the gaps between them.
pub(super) const CAPTION_HEIGHT: f32 = 190.0;
/// How long the cover's controls take to fade in or out.
const FADE_SECONDS: f32 = 0.18;
/// How long the pointer may rest before the corner controls and the cursor
/// hide.
const IDLE_SECONDS: f64 = 2.5;

/// Whether the pointer and the keyboard have been still long enough for the
/// full screen view to hide its controls and the cursor.
pub(super) fn idle(ctx: &egui::Context) -> bool {
    let id = egui::Id::new("fullscreen-last-activity");
    let now = ctx.input(|input| input.time);
    let active = ctx.input(|input| {
        input.pointer.delta() != Vec2::ZERO
            || input.pointer.any_down()
            || !input.keys_down.is_empty()
            || input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::MouseWheel { .. }))
    });
    let last = match ctx.data(|data| data.get_temp::<f64>(id)) {
        Some(last) if !active => last,
        _ => {
            ctx.data_mut(|data| data.insert_temp(id, now));
            now
        }
    };
    let left = IDLE_SECONDS - (now - last);
    if left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        false
    } else {
        !egui::Popup::is_any_open(ctx)
    }
}

/// Whether the person has hidden the lyrics in full screen, leaving the
/// cover alone in the middle. Kept for the session only.
pub(super) fn lyrics_hidden(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(lyrics_hidden_id()))
        .unwrap_or(false)
}

fn lyrics_hidden_id() -> egui::Id {
    egui::Id::new("fullscreen-lyrics-hidden")
}

fn toggle_lyrics(ctx: &egui::Context) {
    let hidden = lyrics_hidden(ctx);
    ctx.data_mut(|data| data.insert_temp(lyrics_hidden_id(), !hidden));
}

/// The cover filling the top of `column` with the progress, the volume, the
/// title and the artists beneath, all centred on it.
pub(super) fn cover(app: &mut App, ui: &mut egui::Ui, column: Rect) {
    let Some(now) = app.now_playing() else {
        return;
    };
    let side = column.width();
    let cover = Rect::from_min_size(column.min, vec2(side, side));
    let radius = 10.0;
    ui.painter().add(
        egui::epaint::Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(120),
        }
        .as_shape(cover, radius),
    );
    widgets::playing_cover(
        ui,
        &theme::Palette::dark(),
        app.backend.art(),
        "fullscreen-lyrics",
        now.art_url.as_deref().or(now.art_small.as_deref()),
        cover,
        radius,
    );
    cover_controls(app, ui, cover, &now);
    let progress_y = cover.bottom() + 38.0;
    progress(app, ui, cover, progress_y, &now);
    let volume_y = progress_y + 30.0;
    volume(app, ui, cover, volume_y, &now);
    let words = Rect::from_min_max(pos2(column.left(), volume_y + 26.0), column.max);
    let mut text = ui.new_child(
        UiBuilder::new()
            .max_rect(words)
            .layout(Layout::top_down(Align::Center)),
    );
    text.spacing_mut().item_spacing.y = 6.0;
    text.add(
        egui::Label::new(
            egui::RichText::new(&now.title)
                .font(theme::bold(34.0))
                .color(Color32::WHITE),
        )
        .truncate(),
    );
    text.add(
        egui::Label::new(
            egui::RichText::new(&now.subtitle)
                .font(theme::regular(21.0))
                .color(Color32::from_white_alpha(210)),
        )
        .truncate(),
    );
}

/// A white icon the size of `size`, centred at `centre`, that answers clicks.
/// It is always there for the keyboard and screen readers; `fade` is only
/// how much of it shows.
#[allow(clippy::too_many_arguments)]
fn glyph_button(
    ui: &egui::Ui,
    id: egui::Id,
    icon: Icon,
    centre: egui::Pos2,
    size: f32,
    color: Color32,
    fade: f32,
    tooltip: &str,
) -> egui::Response {
    let hit = Rect::from_center_size(centre, Vec2::splat(size + 14.0));
    let mut response = ui.interact(hit, id, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    if fade <= 0.0 {
        return response;
    }
    response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let grow = if response.hovered() { 1.08 } else { 1.0 };
    let shown = size * grow;
    icon.image(color.gamma_multiply(fade), shown)
        .paint_at(ui, Rect::from_center_size(centre, Vec2::splat(shown)));
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// The cover's controls, faded in while the pointer is over it: a pill with
/// the lyrics switch and Close at the top, the like heart in the middle and
/// the transport along the bottom.
fn cover_controls(app: &mut App, ui: &mut egui::Ui, cover: Rect, now: &crate::app::NowPlaying) {
    let ctx = ui.ctx().clone();
    let id = egui::Id::new("fullscreen-cover-controls");
    // By position: a button's tooltip over the cover must not hide them.
    let hovered = ctx
        .pointer_hover_pos()
        .is_some_and(|pointer| cover.contains(pointer));
    let fade = ctx.animate_bool_with_time(id, hovered, crate::motion::seconds(&ctx, FADE_SECONDS));
    let side = cover.width();
    let painter = ui.painter().with_clip_rect(cover);
    if fade > 0.0 {
        painter.rect_filled(
            cover,
            CornerRadius::same(10),
            Color32::from_black_alpha((95.0 * fade) as u8),
        );
    }
    let white = Color32::WHITE;
    let quiet = Color32::from_white_alpha(150);
    let locale = app.locale;

    // The lyrics switch and Close near the top, each on its own frosted
    // disc; the lyrics disc is brighter while the words show.
    let pill_y = cover.top() + side * 0.12;
    let icon = (side * 0.045).clamp(16.0, 22.0);
    let step = icon * 3.0;
    let hidden = lyrics_hidden(&ctx);
    let lyrics_at = pos2(cover.center().x - step / 2.0, pill_y);
    let close_at = pos2(cover.center().x + step / 2.0, pill_y);
    if fade > 0.0 {
        let disc = |alpha: f32| Color32::from_white_alpha((alpha * fade) as u8);
        painter.circle_filled(lyrics_at, icon * 1.15, disc(if hidden { 34.0 } else { 80.0 }));
        painter.circle_filled(close_at, icon * 1.15, disc(34.0));
    }
    if glyph_button(
        ui,
        id.with("lyrics"),
        Icon::MessageSquareText,
        lyrics_at,
        icon,
        white,
        fade,
        &gettext(locale, if hidden { "Show lyrics" } else { "Hide lyrics" }),
    )
    .clicked()
    {
        toggle_lyrics(&ctx);
    }
    if glyph_button(
        ui,
        id.with("close"),
        Icon::X,
        close_at,
        icon,
        white,
        fade,
        &gettext(locale, "Leave full screen (Esc)"),
    )
    .clicked()
    {
        app.actions.push(Action::SetLyricsFullscreen(false));
    }

    // The like heart, large in the middle.
    if !now.is_episode {
        let saved = app.is_saved(&now.uri).unwrap_or(false);
        let heart = (side * 0.32).clamp(64.0, 200.0);
        if glyph_button(
            ui,
            id.with("heart"),
            if saved { Icon::HeartFilled } else { Icon::Heart },
            pos2(cover.center().x, cover.center().y - side * 0.03),
            heart,
            Color32::from_white_alpha(235),
            fade,
            &gettext(
                locale,
                if saved {
                    "Remove from Liked Songs"
                } else {
                    "Save to Liked Songs"
                },
            ),
        )
        .clicked()
        {
            app.actions.push(Action::ToggleSaved(now.uri.clone()));
        }
    }

    // The transport, along the bottom.
    let row_y = cover.bottom() - side * 0.11;
    let gap = (side * 0.14).clamp(44.0, 90.0);
    let small = (side * 0.045).clamp(18.0, 26.0);
    let large = small * 1.6;
    let x = cover.center().x;
    let shuffle_color = if now.shuffle { white } else { quiet };
    if glyph_button(
        ui,
        id.with("shuffle"),
        Icon::Shuffle,
        pos2(x - gap * 2.0, row_y),
        small,
        shuffle_color,
        fade,
        &gettext(locale, "Shuffle"),
    )
    .clicked()
    {
        app.actions.push(Action::ToggleShuffle);
    }
    if glyph_button(
        ui,
        id.with("previous"),
        Icon::SkipBackFilled,
        pos2(x - gap, row_y),
        small * 1.25,
        white,
        fade,
        &gettext(locale, "Previous"),
    )
    .clicked()
    {
        app.actions.push(Action::Previous);
    }
    if glyph_button(
        ui,
        id.with("play"),
        if now.playing {
            Icon::PauseFilled
        } else {
            Icon::PlayFilled
        },
        pos2(x, row_y),
        large,
        white,
        fade,
        &gettext(locale, if now.playing { "Pause" } else { "Play" }),
    )
    .clicked()
    {
        app.actions.push(Action::TogglePlay);
    }
    if glyph_button(
        ui,
        id.with("next"),
        Icon::SkipForwardFilled,
        pos2(x + gap, row_y),
        small * 1.25,
        white,
        fade,
        &gettext(locale, "Next"),
    )
    .clicked()
    {
        app.actions.push(Action::Next);
    }
    let (repeat_icon, repeat_color) = match now.repeat {
        RepeatMode::Off => (Icon::Repeat, quiet),
        RepeatMode::Context => (Icon::Repeat, white),
        RepeatMode::Track => (Icon::Repeat1, white),
    };
    if glyph_button(
        ui,
        id.with("repeat"),
        repeat_icon,
        pos2(x + gap * 2.0, row_y),
        small,
        repeat_color,
        fade,
        &gettext(locale, "Repeat"),
    )
    .clicked()
    {
        app.actions.push(Action::CycleRepeat);
    }
}

/// A thin rounded bar to drag along: its track, its fill to `fraction`, and
/// the value the pointer chose while it is pressed or released on it.
fn thin_bar(
    ui: &egui::Ui,
    id: egui::Id,
    bar: Rect,
    fraction: f32,
) -> (Option<f32>, Option<f32>) {
    let hit = bar.expand2(vec2(0.0, 9.0));
    let response = ui
        .interact(hit, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let pointer = response
        .interact_pointer_pos()
        .map(|pos| ((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0));
    let dragging = (response.dragged() || response.is_pointer_button_down_on())
        .then_some(pointer)
        .flatten();
    let released = (response.drag_stopped() || response.clicked())
        .then_some(pointer)
        .flatten();
    let painter = ui.painter();
    let rounding = CornerRadius::same((bar.height() / 2.0).ceil() as u8);
    painter.rect_filled(bar, rounding, Color32::from_white_alpha(70));
    let shown = dragging.unwrap_or(fraction);
    painter.rect_filled(
        Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * shown, bar.bottom())),
        rounding,
        Color32::WHITE,
    );
    if response.hovered() || dragging.is_some() {
        painter.circle_filled(
            pos2(bar.left() + bar.width() * shown, bar.center().y),
            6.0,
            Color32::WHITE,
        );
    }
    (dragging, released)
}

/// The elapsed time, a thin bar to seek with, and the length, in a row as
/// wide as the cover centred at `y`.
fn progress(app: &mut App, ui: &mut egui::Ui, cover: Rect, y: f32, now: &crate::app::NowPlaying) {
    let duration = now.duration_ms;
    let times = 64.0;
    let bar = Rect::from_min_max(
        pos2(cover.left() + times, y - 5.0),
        pos2(cover.right() - times, y + 5.0),
    );
    let fraction = match app.seek_preview {
        Some(value) => value,
        None if duration > 0 => (now.position_ms as f32 / duration as f32).clamp(0.0, 1.0),
        None => 0.0,
    };
    let (dragging, released) = thin_bar(ui, egui::Id::new("fullscreen-seek"), bar, fraction);
    if let Some(value) = dragging {
        app.seek_preview = Some(value);
    }
    if let Some(value) = released {
        app.seek_preview = None;
        if duration > 0 {
            app.actions.push(Action::Seek((value * duration as f32) as u32));
        }
    }
    let shown = app.seek_preview.unwrap_or(fraction);
    let painter = ui.painter();
    let time_color = Color32::from_white_alpha(200);
    painter.text(
        pos2(bar.left() - 14.0, y),
        egui::Align2::RIGHT_CENTER,
        crate::util::format_duration_ms((shown * duration as f32) as u32),
        theme::semibold(16.0),
        time_color,
    );
    painter.text(
        pos2(bar.right() + 14.0, y),
        egui::Align2::LEFT_CENTER,
        crate::util::format_duration_ms(duration),
        theme::semibold(16.0),
        time_color,
    );
    if now.playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
}

/// The volume beneath the progress: a speaker icon and a thin bar, narrower
/// than the progress and centred under it.
fn volume(app: &mut App, ui: &mut egui::Ui, cover: Rect, y: f32, now: &crate::app::NowPlaying) {
    if !now.can_set_volume || app.soloist_waiting() {
        return;
    }
    let width = (cover.width() * 0.42).clamp(120.0, 260.0);
    let bar = Rect::from_center_size(pos2(cover.center().x + 12.0, y), vec2(width, 4.0));
    let shown = match app.volume_preview {
        Some(fraction) => fraction,
        None => f32::from(now.volume_percent) / 100.0,
    };
    let (dragging, released) = thin_bar(ui, egui::Id::new("fullscreen-volume"), bar, shown);
    if let Some(value) = dragging {
        app.volume_preview = Some(value);
        app.actions
            .push(Action::PreviewVolume((value * 100.0).round() as u8));
    }
    if let Some(value) = released {
        app.volume_preview = None;
        app.actions.push(Action::SetVolume((value * 100.0).round() as u8));
    }
    let level = dragging.unwrap_or(shown);
    let icon = match (level * 100.0).round() as u8 {
        0 => Icon::VolumeX,
        1..=33 => Icon::Volume,
        34..=66 => Icon::Volume1,
        _ => Icon::Volume2,
    };
    let muted = level <= 0.0;
    if glyph_button(
        ui,
        egui::Id::new("fullscreen-mute"),
        icon,
        pos2(bar.left() - 20.0, y),
        16.0,
        Color32::from_white_alpha(200),
        1.0,
        &gettext(app.locale, if muted { "Unmute" } else { "Mute" }),
    )
    .clicked()
    {
        app.actions.push(Action::ToggleMute);
    }
}

/// The pill in the bottom-right corner: the lyrics, romanisation and
/// translation (when the song's lyrics carry them) and the queue. A button
/// that is on sits on a white disc.
pub(super) fn corner(app: &mut App, ui: &mut egui::Ui, rect: Rect, idle: bool) {
    let ctx = ui.ctx().clone();
    let fade = ctx.animate_bool_with_time(
        egui::Id::new("fullscreen-corner"),
        !idle,
        crate::motion::seconds(&ctx, FADE_SECONDS),
    );
    let locale = app.locale;
    let hidden = lyrics_hidden(&ctx);
    let mut extras = super::lyrics::Extras::of(&ctx);
    let (has_romanized, has_translation) = match &app.lyrics {
        crate::model::Loadable::Loaded(Some(lyrics)) => (
            lyrics.lines.iter().any(|line| line.romanized.is_some()),
            lyrics.lines.iter().any(|line| line.translation.is_some()),
        ),
        _ => (false, false),
    };
    #[derive(Clone, Copy)]
    enum Button {
        Lyrics,
        Romanized,
        Translated,
        Queue,
    }
    let mut buttons = vec![(Button::Lyrics, Icon::MessageSquareText, !hidden)];
    if has_romanized && !hidden {
        buttons.push((Button::Romanized, Icon::Languages, extras.romanized));
    }
    if has_translation && !hidden {
        buttons.push((Button::Translated, Icon::Globe, extras.translated));
    }
    buttons.push((Button::Queue, Icon::ListMusic, app.show_queue_panel));
    let size = 18.0;
    let step = 46.0;
    let count = buttons.len() as f32;
    let pill = Rect::from_min_size(
        pos2(rect.right() - 32.0 - step * count, rect.bottom() - 32.0 - 46.0),
        vec2(step * count, 46.0),
    );
    if fade > 0.0 {
        ui.painter().rect_filled(
            pill,
            CornerRadius::same(23),
            Color32::from_black_alpha((70.0 * fade) as u8),
        );
    }
    for (index, (button, icon, on)) in buttons.into_iter().enumerate() {
        let at = pos2(pill.left() + step * (index as f32 + 0.5), pill.center().y);
        if on && fade > 0.0 {
            ui.painter()
                .circle_filled(at, 18.0, Color32::from_white_alpha((200.0 * fade) as u8));
        }
        let tooltip = match button {
            Button::Lyrics => gettext(locale, if hidden { "Show lyrics" } else { "Hide lyrics" }),
            Button::Romanized => gettext(locale, "Romanization"),
            Button::Translated => gettext(locale, "Translation"),
            Button::Queue => gettext(locale, "Queue"),
        };
        let color = if on {
            Color32::from_gray(30)
        } else {
            Color32::WHITE
        };
        let id = egui::Id::new("fullscreen-corner").with(button as u8);
        if glyph_button(ui, id, icon, at, size, color, fade, &tooltip).clicked() {
            match button {
                Button::Lyrics => toggle_lyrics(&ctx),
                Button::Romanized => {
                    extras.romanized = !extras.romanized;
                    extras.store(&ctx);
                }
                Button::Translated => {
                    extras.translated = !extras.translated;
                    extras.store(&ctx);
                }
                Button::Queue => app.actions.push(Action::ToggleQueuePanel),
            }
        }
    }
}
