//! The full screen "now playing" look: a large cover that shows its controls
//! while the pointer is over it, the song's progress beneath it, the title
//! and artists, and a small pill in the corner for the lyrics and the queue.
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

/// What the column holds below the cover: the progress row, the title and
/// the artists, with the gaps between them.
pub(super) const CAPTION_HEIGHT: f32 = 150.0;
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

/// The cover filling the top of `column` with the progress, title and
/// artists beneath, all centred on it.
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
            color: Color32::from_black_alpha(140),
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
    let progress_y = cover.bottom() + 40.0;
    progress(app, ui, cover, progress_y, &now);
    let words = Rect::from_min_max(pos2(column.left(), progress_y + 28.0), column.max);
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
    let response = ui
        .interact(hit, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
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

/// The cover's controls, faded in while the pointer is over it: a pill of
/// view buttons at the top, the like heart in the middle, the volume up the
/// right edge and the transport along the bottom.
fn cover_controls(app: &mut App, ui: &mut egui::Ui, cover: Rect, now: &crate::app::NowPlaying) {
    let ctx = ui.ctx().clone();
    let id = egui::Id::new("fullscreen-cover-controls");
    // By position: a button's tooltip over the cover must not hide them.
    let hovered = ctx.pointer_hover_pos().is_some_and(|pointer| cover.contains(pointer))
        || ctx.dragged_id().is_some_and(|dragged| dragged == id.with("volume"));
    let fade = ctx.animate_bool_with_time(id, hovered, crate::motion::seconds(&ctx, FADE_SECONDS));
    if fade <= 0.0 {
        return;
    }
    let side = cover.width();
    let painter = ui.painter().with_clip_rect(cover);
    painter.rect_filled(
        cover,
        CornerRadius::same(10),
        Color32::from_black_alpha((120.0 * fade) as u8),
    );
    let white = Color32::WHITE;
    let quiet = Color32::from_white_alpha(150);
    let locale = app.locale;

    // The view buttons, in a frosted pill near the top.
    let pill_y = cover.top() + side * 0.12;
    let icon = (side * 0.045).clamp(16.0, 22.0);
    let step = icon * 2.6;
    let buttons = 3.0;
    let pill = Rect::from_center_size(
        pos2(cover.center().x, pill_y),
        vec2(step * buttons + icon, icon * 2.4),
    );
    painter.rect_filled(
        pill,
        CornerRadius::same((pill.height() / 2.0) as u8),
        Color32::from_white_alpha((34.0 * fade) as u8),
    );
    let first = pill.center().x - step * (buttons - 1.0) / 2.0;
    let hidden = lyrics_hidden(&ctx);
    if glyph_button(
        ui,
        id.with("lyrics"),
        Icon::Mic,
        pos2(first, pill_y),
        icon,
        if hidden { quiet } else { white },
        fade,
        &gettext(locale, if hidden { "Show lyrics" } else { "Hide lyrics" }),
    )
    .clicked()
    {
        ctx.data_mut(|data| data.insert_temp(lyrics_hidden_id(), !hidden));
    }
    if glyph_button(
        ui,
        id.with("settings"),
        Icon::Settings,
        pos2(first + step, pill_y),
        icon,
        white,
        fade,
        &gettext(locale, "Settings"),
    )
    .clicked()
    {
        app.actions.push(Action::SetLyricsFullscreen(false));
        app.actions.push(Action::Open(crate::model::Page::Settings));
    }
    if glyph_button(
        ui,
        id.with("close"),
        Icon::X,
        pos2(first + step * 2.0, pill_y),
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
        let heart = (side * 0.3).clamp(64.0, 180.0);
        if glyph_button(
            ui,
            id.with("heart"),
            if saved { Icon::HeartFilled } else { Icon::Heart },
            pos2(cover.center().x, cover.center().y - side * 0.03),
            heart,
            white,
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

    // The volume, a rounded bar up the right edge filled from the bottom.
    if now.can_set_volume && !app.soloist_waiting() {
        let bar = Rect::from_min_max(
            pos2(cover.right() - side * 0.07 - 12.0, cover.top() + side * 0.33),
            pos2(cover.right() - side * 0.07 + 12.0, cover.top() + side * 0.66),
        );
        let response = ui.interact(bar, id.with("volume"), Sense::click_and_drag());
        let shown = match app.volume_preview {
            Some(fraction) => fraction,
            None => f32::from(now.volume_percent) / 100.0,
        };
        let pointer = response
            .interact_pointer_pos()
            .map(|pos| ((bar.bottom() - pos.y) / bar.height()).clamp(0.0, 1.0));
        if (response.dragged() || response.is_pointer_button_down_on())
            && let Some(value) = pointer
        {
            app.volume_preview = Some(value);
            app.actions
                .push(Action::PreviewVolume((value * 100.0).round() as u8));
        }
        if (response.drag_stopped() || response.clicked())
            && let Some(value) = pointer.or(app.volume_preview)
        {
            app.volume_preview = None;
            app.actions.push(Action::SetVolume((value * 100.0).round() as u8));
        }
        let rounding = CornerRadius::same(12);
        painter.rect_filled(bar, rounding, Color32::from_white_alpha((50.0 * fade) as u8));
        let filled = Rect::from_min_max(
            pos2(bar.left(), bar.bottom() - bar.height() * shown),
            bar.max,
        );
        painter.rect_filled(filled, rounding, white.gamma_multiply(fade));
        let volume_icon = match (shown * 100.0).round() as u8 {
            0 => Icon::VolumeX,
            1..=33 => Icon::Volume,
            34..=66 => Icon::Volume1,
            _ => Icon::Volume2,
        };
        let small = 14.0;
        volume_icon
            .image(Color32::from_gray(40).gamma_multiply(fade), small)
            .paint_at(
                ui,
                Rect::from_center_size(
                    pos2(bar.center().x, bar.bottom() - small),
                    Vec2::splat(small),
                ),
            );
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

/// The elapsed time, a thick rounded bar to seek with, and the length, in a
/// row as wide as the cover centred at `y`.
fn progress(app: &mut App, ui: &mut egui::Ui, cover: Rect, y: f32, now: &crate::app::NowPlaying) {
    let duration = now.duration_ms;
    let times = 64.0;
    let bar = Rect::from_min_max(
        pos2(cover.left() + times, y - 4.0),
        pos2(cover.right() - times, y + 4.0),
    );
    let hit = bar.expand2(vec2(0.0, 8.0));
    let response = ui
        .interact(hit, egui::Id::new("fullscreen-seek"), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let pointer = response
        .interact_pointer_pos()
        .map(|pos| ((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0));
    if (response.dragged() || response.is_pointer_button_down_on())
        && let Some(value) = pointer
    {
        app.seek_preview = Some(value);
    }
    if (response.drag_stopped() || response.clicked())
        && let Some(value) = pointer.or(app.seek_preview)
    {
        app.seek_preview = None;
        if duration > 0 {
            app.actions.push(Action::Seek((value * duration as f32) as u32));
        }
    }
    let fraction = match app.seek_preview {
        Some(value) => value,
        None if duration > 0 => (now.position_ms as f32 / duration as f32).clamp(0.0, 1.0),
        None => 0.0,
    };
    let painter = ui.painter();
    let rounding = CornerRadius::same(4);
    painter.rect_filled(bar, rounding, Color32::from_white_alpha(70));
    painter.rect_filled(
        Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * fraction, bar.bottom())),
        rounding,
        Color32::WHITE,
    );
    let time_color = Color32::from_white_alpha(200);
    painter.text(
        pos2(bar.left() - 14.0, y),
        egui::Align2::RIGHT_CENTER,
        crate::util::format_duration_ms((fraction * duration as f32) as u32),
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
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
}

/// The pill in the bottom-right corner: lyrics and the queue.
pub(super) fn corner(app: &mut App, ui: &mut egui::Ui, rect: Rect, idle: bool) {
    let ctx = ui.ctx().clone();
    let fade = ctx.animate_bool_with_time(
        egui::Id::new("fullscreen-corner"),
        !idle,
        crate::motion::seconds(&ctx, FADE_SECONDS),
    );
    if fade <= 0.0 {
        return;
    }
    let size = 18.0;
    let step = 46.0;
    let pill = Rect::from_min_size(
        pos2(rect.right() - 32.0 - step * 3.0, rect.bottom() - 32.0 - 46.0),
        vec2(step * 3.0, 46.0),
    );
    ui.painter().rect_filled(
        pill,
        CornerRadius::same(23),
        Color32::from_black_alpha((70.0 * fade) as u8),
    );
    let hidden = lyrics_hidden(&ctx);
    let lyrics_at = pos2(pill.left() + step / 2.0, pill.center().y);
    if !hidden {
        ui.painter()
            .circle_filled(lyrics_at, 18.0, Color32::from_white_alpha((60.0 * fade) as u8));
    }
    if glyph_button(
        ui,
        egui::Id::new("fullscreen-corner-lyrics"),
        Icon::Mic,
        lyrics_at,
        size,
        Color32::WHITE,
        fade,
        &gettext(app.locale, if hidden { "Show lyrics" } else { "Hide lyrics" }),
    )
    .clicked()
    {
        ctx.data_mut(|data| data.insert_temp(lyrics_hidden_id(), !hidden));
    }
    let queue_at = pos2(pill.left() + step * 1.5, pill.center().y);
    if app.show_queue_panel {
        ui.painter()
            .circle_filled(queue_at, 18.0, Color32::from_white_alpha((60.0 * fade) as u8));
    }
    if glyph_button(
        ui,
        egui::Id::new("fullscreen-corner-queue"),
        Icon::ListMusic,
        queue_at,
        size,
        Color32::WHITE,
        fade,
        &gettext(app.locale, "Queue"),
    )
    .clicked()
    {
        app.actions.push(Action::ToggleQueuePanel);
    }
    if glyph_button(
        ui,
        egui::Id::new("fullscreen-corner-leave"),
        Icon::Shrink,
        pos2(pill.left() + step * 2.5, pill.center().y),
        size,
        Color32::WHITE,
        fade,
        &gettext(app.locale, "Leave full screen (Esc)"),
    )
    .clicked()
    {
        app.actions.push(Action::SetLyricsFullscreen(false));
    }
}
