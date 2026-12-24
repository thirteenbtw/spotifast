//! The full screen "now playing" look: a large cover that shows its controls
//! while the pointer is over it, the song's progress and volume beneath it,
//! the title and artists, and a small pill in the corner for the lyrics and
//! the queue.
//!
//! Everything here paints at fixed rects inside the column it is given, so
//! controls that come and go never move anything else.

use egui::{Align, Color32, CornerRadius, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::app::{App, ShuffleMode};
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
    let id = egui::Id::unique("fullscreen-last-activity");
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
    egui::Id::unique("fullscreen-lyrics-hidden")
}

fn toggle_lyrics(ctx: &egui::Context) {
    let hidden = lyrics_hidden(ctx);
    ctx.data_mut(|data| data.insert_temp(lyrics_hidden_id(), !hidden));
}

// ---- Coming in and going out ----------------------------------------------

/// How long the view takes to arrive and to leave.
pub(super) const TRANSITION_SECONDS: f32 = 0.5;

fn transition_id() -> egui::Id {
    egui::Id::unique("fullscreen-transition")
}

/// Moves the transition towards `inside` (full screen showing or not) and
/// notes how far along it is, eased: 0 is the ordinary window, 1 the full
/// screen view at rest. Called once a frame from `ui::show`.
pub(super) fn step_transition(ctx: &egui::Context, inside: bool) -> f32 {
    let linear = ctx.animate_bool_with_time(
        transition_id(),
        inside,
        crate::motion::seconds(ctx, TRANSITION_SECONDS),
    );
    // Ease out on the way in, ease in on the way out, so both ends settle.
    let eased = if inside {
        1.0 - (1.0 - linear).powi(3)
    } else {
        linear.powi(3)
    };
    ctx.data_mut(|data| data.insert_temp(transition_id().with("eased"), eased));
    eased
}

/// How far the view has arrived, eased; 1 once it is at rest.
pub(super) fn arrived(ctx: &egui::Context) -> f32 {
    ctx.data(|data| data.get_temp::<f32>(transition_id().with("eased")))
        .unwrap_or(1.0)
}

/// `edge0..edge1` of the transition mapped to 0..1, for parts that come in
/// later than others.
pub(super) fn stage(arrived: f32, edge0: f32, edge1: f32) -> f32 {
    let t = ((arrived - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where the player bar's cover sits, kept from the bottom-left corner of
/// the window so it stays right while the window grows or shrinks.
pub(crate) fn note_player_cover(ctx: &egui::Context, cover: Rect) {
    let screen = ctx.content_rect();
    let offset = [
        cover.left() - screen.left(),
        screen.bottom() - cover.bottom(),
        cover.width(),
    ];
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("player-bar-cover"), offset));
}

/// The player bar's cover in the window as it is now.
fn player_cover(ctx: &egui::Context) -> Rect {
    let screen = ctx.content_rect();
    let [left, bottom, side] = ctx
        .data(|data| data.get_temp::<[f32; 3]>(egui::Id::unique("player-bar-cover")))
        .unwrap_or([20.0, 16.0, 56.0]);
    Rect::from_min_size(
        pos2(screen.left() + left, screen.bottom() - bottom - side),
        Vec2::splat(side),
    )
}

fn lerp_rect(from: Rect, to: Rect, t: f32) -> Rect {
    Rect::from_min_max(from.min.lerp(to.min, t), from.max.lerp(to.max, t))
}

/// The view's last cover place, for the way back.
fn note_cover(ctx: &egui::Context, cover: Rect) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("fullscreen-cover-place"), cover));
}

/// On the way out, over the ordinary window: the view's backdrop fading as
/// the cover shrinks back into the player bar. `arrived` falls to 0.
pub(super) fn leaving(app: &mut App, ctx: &egui::Context, arrived: f32) {
    let screen = ctx.content_rect();
    let Some(now) = app.now_playing() else {
        return;
    };
    let from = ctx
        .data(|data| data.get_temp::<Rect>(egui::Id::unique("fullscreen-cover-place")))
        .unwrap_or_else(|| {
            Rect::from_center_size(screen.center(), Vec2::splat(screen.height() * 0.5))
        });
    egui::Area::new(egui::Id::unique("fullscreen-leaving"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            ui.scope(|ui| {
                ui.multiply_opacity(stage(arrived, 0.0, 0.7));
                super::lyrics::paint_backdrop(app, ui, screen);
            });
            let cover = lerp_rect(player_cover(ctx), from, arrived);
            ui.multiply_opacity(stage(arrived, 0.0, 0.25).max(0.0));
            widgets::playing_cover(
                ui,
                &theme::Palette::dark(),
                app.backend.art(),
                "fullscreen-lyrics",
                now.art_url.as_deref().or(now.art_small.as_deref()),
                cover,
                6.0 + 4.0 * arrived,
            );
        });
    ctx.request_repaint();
}

/// The cover filling the top of `column` with the progress, the volume, the
/// title and the artists beneath, all centred on it. While the view arrives
/// the cover flies in from the player bar and the rest rises in after it.
pub(super) fn cover(app: &mut App, ui: &mut egui::Ui, column: Rect) {
    let Some(now) = app.now_playing() else {
        return;
    };
    let side = column.width();
    let place = Rect::from_min_size(column.min, vec2(side, side));
    note_cover(ui.ctx(), place);
    let arrived = arrived(ui.ctx());
    let cover = if arrived < 1.0 {
        ui.ctx().request_repaint();
        lerp_rect(player_cover(ui.ctx()), place, arrived)
    } else {
        place
    };
    let radius = 6.0 + if app.floating_panels() { 8.0 } else { 4.0 } * arrived;
    ui.painter().add(
        egui::epaint::Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha((120.0 * arrived) as u8),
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
    // The rest comes in once the cover has most of the way, rising a little.
    let rest = stage(arrived, 0.45, 1.0);
    let rise = (1.0 - rest) * 24.0;
    ui.scope(|ui| {
        ui.multiply_opacity(rest);
        if app.floating_panels() {
            now_playing(app, ui, column, place, rise, &now);
            return;
        }
        // The controls are always there for the keyboard and screen
        // readers; they show only once the pointer is over the cover.
        cover_controls(app, ui, place, &now);
        let progress_y = place.bottom() + 38.0 + rise;
        progress(app, ui, place, progress_y, &now);
        let volume_y = progress_y + 30.0;
        volume(app, ui, place, volume_y, &now);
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
    });
}

/// Apple Music's player under the cover: the song and its artists at the left
/// with the heart and Close beside them, the seek bar with its times beneath,
/// the transport in bare white glyphs and the volume between two speakers.
fn now_playing(
    app: &mut App,
    ui: &mut egui::Ui,
    column: Rect,
    cover: Rect,
    rise: f32,
    now: &crate::app::NowPlaying,
) {
    let ctx = ui.ctx().clone();
    let id = egui::Id::unique("fullscreen-now-playing");
    let locale = app.locale;
    let white = Color32::WHITE;
    let quiet = Color32::from_white_alpha(150);
    let top = cover.bottom() + rise;

    // The heart, the lyrics switch and Close, each on its own frosted disc.
    let disc = 15.0;
    let row = top + 38.0;
    let mut x = column.right() - disc;
    let mut on_disc = |ui: &egui::Ui, name: &str, icon: Icon, lit: bool, tooltip: &str| {
        let centre = pos2(x, row);
        x -= disc * 2.0 + 8.0;
        ui.painter().circle_filled(
            centre,
            disc,
            Color32::from_white_alpha(if lit { 80 } else { 34 }),
        );
        glyph_button(ui, id.with(name), icon, centre, 15.0, white, 1.0, tooltip).clicked()
    };
    if on_disc(
        ui,
        "close",
        Icon::X,
        false,
        &gettext(locale, "Leave full screen (Esc)"),
    ) {
        app.actions.push(Action::SetLyricsFullscreen(false));
    }
    let hidden = lyrics_hidden(&ctx);
    if on_disc(
        ui,
        "lyrics",
        Icon::MessageSquareText,
        !hidden,
        &gettext(locale, if hidden { "Show lyrics" } else { "Hide lyrics" }),
    ) {
        toggle_lyrics(&ctx);
    }
    if !now.is_episode {
        let saved = app.is_saved(&now.uri).unwrap_or(false);
        let (icon, tooltip) = if saved {
            (Icon::HeartFilled, "Remove from Liked Songs")
        } else {
            (Icon::Heart, "Save to Liked Songs")
        };
        if on_disc(ui, "heart", icon, saved, &gettext(locale, tooltip)) {
            app.actions.push(Action::ToggleSaved(now.uri.clone()));
        }
    }

    let words = Rect::from_min_max(
        pos2(column.left(), top + 14.0),
        pos2((x + disc).max(column.left() + 40.0), top + 66.0),
    );
    let mut text = ui.new_child(
        UiBuilder::new()
            .max_rect(words)
            .layout(Layout::top_down(Align::Min)),
    );
    text.spacing_mut().item_spacing.y = 2.0;
    for (line, font, color) in [
        (&now.title, theme::bold(20.0), white),
        (
            &now.subtitle,
            theme::regular(17.0),
            Color32::from_white_alpha(170),
        ),
    ] {
        text.add(egui::Label::new(egui::RichText::new(line).font(font).color(color)).truncate());
    }

    // The seek bar, with the time gone and the time left under its ends.
    let duration = now.duration_ms;
    let bar = Rect::from_min_size(pos2(column.left(), top + 80.0), vec2(column.width(), 6.0));
    let position = seek(app, ui, bar, now);
    for (at, align, time) in [
        (
            bar.left(),
            egui::Align2::LEFT_TOP,
            crate::util::format_duration_ms(position),
        ),
        (
            bar.right(),
            egui::Align2::RIGHT_TOP,
            format!(
                "-{}",
                crate::util::format_duration_ms(duration.saturating_sub(position))
            ),
        ),
    ] {
        ui.painter().text(
            pos2(at, bar.bottom() + 6.0),
            align,
            time,
            theme::medium(11.5),
            quiet,
        );
    }

    // The transport.
    let y = top + 132.0;
    let centre = column.center().x;
    let step = (column.width() * 0.2).clamp(36.0, 84.0);
    let smart = app.shuffle_mode() == ShuffleMode::Smart;
    let (repeat_icon, repeat_on) = match now.repeat {
        RepeatMode::Off => (Icon::Repeat, false),
        RepeatMode::Context => (Icon::Repeat, true),
        RepeatMode::Track => (Icon::Repeat1, true),
    };
    let lit = |on: bool| if on { white } else { quiet };
    for (name, place, size, icon, color, tooltip, action) in [
        (
            "shuffle",
            -2.0,
            18.0,
            if smart {
                Icon::ShuffleSmart
            } else {
                Icon::Shuffle
            },
            lit(now.shuffle),
            if smart { "Smart Shuffle" } else { "Shuffle" },
            Action::CycleShuffle,
        ),
        (
            "previous",
            -1.0,
            30.0,
            Icon::RewindFilled,
            white,
            "Previous",
            Action::Previous,
        ),
        (
            "play",
            0.0,
            38.0,
            if now.playing {
                Icon::PauseFilled
            } else {
                Icon::PlayFilled
            },
            white,
            if now.playing { "Pause" } else { "Play" },
            Action::TogglePlay,
        ),
        (
            "next",
            1.0,
            30.0,
            Icon::FastForwardFilled,
            white,
            "Next",
            Action::Next,
        ),
        (
            "repeat",
            2.0,
            18.0,
            repeat_icon,
            lit(repeat_on),
            "Repeat",
            Action::CycleRepeat,
        ),
    ] {
        if glyph_button(
            ui,
            id.with(name),
            icon,
            pos2(centre + place * step, y),
            size,
            color,
            1.0,
            &gettext(locale, tooltip),
        )
        .clicked()
        {
            app.actions.push(action);
        }
    }

    if now.can_set_volume && !app.soloist_waiting() {
        let y = top + 176.0;
        let bar = Rect::from_min_max(
            pos2(column.left() + 28.0, y - 3.0),
            pos2(column.right() - 28.0, y + 3.0),
        );
        volume_bar(app, ui, bar, now);
        Icon::Volume2.image(quiet, 16.0).paint_at(
            ui,
            Rect::from_center_size(pos2(column.right() - 8.0, y), Vec2::splat(16.0)),
        );
    }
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
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip));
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
    let id = egui::Id::unique("fullscreen-cover-controls");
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
        painter.circle_filled(
            lyrics_at,
            icon * 1.15,
            disc(if hidden { 34.0 } else { 80.0 }),
        );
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
            if saved {
                Icon::HeartFilled
            } else {
                Icon::Heart
            },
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
    let smart = app.shuffle_mode() == ShuffleMode::Smart;
    if glyph_button(
        ui,
        id.with("shuffle"),
        if smart {
            Icon::ShuffleSmart
        } else {
            Icon::Shuffle
        },
        pos2(x - gap * 2.0, row_y),
        small,
        shuffle_color,
        fade,
        &if smart {
            gettext(locale, "Smart Shuffle")
        } else {
            gettext(locale, "Shuffle")
        },
    )
    .clicked()
    {
        app.actions.push(Action::CycleShuffle);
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
fn thin_bar(ui: &egui::Ui, id: egui::Id, bar: Rect, fraction: f32) -> (Option<f32>, Option<f32>) {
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
        Rect::from_min_max(
            bar.min,
            pos2(bar.left() + bar.width() * shown, bar.bottom()),
        ),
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
    let position = seek(app, ui, bar, now);
    let painter = ui.painter();
    let time_color = Color32::from_white_alpha(200);
    painter.text(
        pos2(bar.left() - 14.0, y),
        egui::Align2::RIGHT_CENTER,
        crate::util::format_duration_ms(position),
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
}

/// The seek bar itself. Returns the position it shows, which is where the
/// pointer holds it while it is dragged.
fn seek(app: &mut App, ui: &egui::Ui, bar: Rect, now: &crate::app::NowPlaying) -> u32 {
    let duration = now.duration_ms;
    let fraction = match app.seek_preview {
        Some(value) => value,
        None if duration > 0 => (now.position_ms as f32 / duration as f32).clamp(0.0, 1.0),
        None => 0.0,
    };
    let (dragging, released) = thin_bar(ui, egui::Id::unique("fullscreen-seek"), bar, fraction);
    if let Some(value) = dragging {
        app.seek_preview = Some(value);
    }
    if let Some(value) = released {
        app.seek_preview = None;
        if duration > 0 {
            app.actions
                .push(Action::Seek((value * duration as f32) as u32));
        }
    }
    if now.playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    (app.seek_preview.unwrap_or(fraction) * duration as f32) as u32
}

/// The volume beneath the progress: a speaker icon and a thin bar, narrower
/// than the progress and centred under it.
fn volume(app: &mut App, ui: &mut egui::Ui, cover: Rect, y: f32, now: &crate::app::NowPlaying) {
    if !now.can_set_volume || app.soloist_waiting() {
        return;
    }
    let width = (cover.width() * 0.42).clamp(120.0, 260.0);
    let bar = Rect::from_center_size(pos2(cover.center().x + 12.0, y), vec2(width, 4.0));
    volume_bar(app, ui, bar, now);
}

/// The volume's bar with the speaker that mutes it at its left.
fn volume_bar(app: &mut App, ui: &egui::Ui, bar: Rect, now: &crate::app::NowPlaying) {
    let y = bar.center().y;
    let shown = match app.volume_preview {
        Some(fraction) => fraction,
        None => f32::from(now.volume_percent) / 100.0,
    };
    let (dragging, released) = thin_bar(ui, egui::Id::unique("fullscreen-volume"), bar, shown);
    if let Some(value) = dragging {
        app.volume_preview = Some(value);
        app.actions
            .push(Action::PreviewVolume((value * 100.0).round() as u8));
    }
    if let Some(value) = released {
        app.volume_preview = None;
        app.actions
            .push(Action::SetVolume((value * 100.0).round() as u8));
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
        egui::Id::unique("fullscreen-mute"),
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
        egui::Id::unique("fullscreen-corner"),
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
        pos2(
            rect.right() - 32.0 - step * count,
            rect.bottom() - 32.0 - 46.0,
        ),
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
        let id = egui::Id::unique("fullscreen-corner").with(button as u8);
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
