//! The full screen "now playing" look: a large cover that shows its controls
//! and the volume while the pointer is over it, the song's progress beneath
//! it, the title and artists, and a small pill in the corner that turns the
//! other side between the lyrics and the queue.
//!
//! Everything here paints at fixed rects inside the column it is given, so
//! controls that come and go never move anything else.

use egui::{Color32, CornerRadius, Rect, Sense, Vec2, pos2, vec2};

use crate::app::{App, ShuffleMode};
use crate::i18n::gettext;
use crate::model::{Action, Page};
use crate::player::RepeatMode;
use crate::theme::{self, Icon};

use super::widgets;

/// What the column holds below the cover: the progress row, the title and
/// the artists, with the gaps between them.
pub(super) const CAPTION_HEIGHT: f32 = 134.0;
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
    let radius = 6.0 + 4.0 * arrived;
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
        // The controls are always there for the keyboard and screen
        // readers; they show only once the pointer is over the cover.
        cover_controls(app, ui, place, &now);
        let progress_y = place.bottom() + 26.0 + rise;
        progress(app, ui, place, progress_y, &now);
        // As wide as the progress with its times, over which long names run.
        let words = Rect::from_min_max(
            pos2(place.left() + 12.0, progress_y + 20.0),
            pos2(place.right() - 12.0, column.bottom()),
        );
        let title = marquee(
            ui,
            "fullscreen-title",
            &now.title,
            theme::bold(32.0),
            Color32::WHITE,
            words,
        );
        marquee(
            ui,
            "fullscreen-artists",
            &now.subtitle,
            theme::semibold(20.0),
            Color32::from_white_alpha(205),
            words.with_min_y(title + 4.0),
        );
    });
}

/// How fast a name too long for its row runs past, in points a second.
const MARQUEE_SPEED: f64 = 36.0;
/// How long it rests at its start each time around.
const MARQUEE_REST: f64 = 2.5;
/// The room between its end and its start coming round again.
const MARQUEE_GAP: f32 = 64.0;
/// How far in from the row's ends its letters fade.
const MARQUEE_FADE: f32 = 28.0;

/// How far along a name `loop_width` long has run after `seconds`.
fn marquee_offset(seconds: f64, loop_width: f32) -> f32 {
    let run = f64::from(loop_width) / MARQUEE_SPEED;
    let at = seconds.max(0.0) % (MARQUEE_REST + run);
    ((at - MARQUEE_REST).max(0.0) * MARQUEE_SPEED) as f32
}

/// One line of text centred at the top of `row`, or running past slowly with
/// its ends faded when it is too long. Returns the line's bottom.
fn marquee(
    ui: &mut egui::Ui,
    id: &'static str,
    text: &str,
    font: egui::FontId,
    color: Color32,
    row: Rect,
) -> f32 {
    let still = crate::motion::reduced(ui.ctx());
    let measure =
        |width: f32| crate::bidi::layout(ui.painter(), text, font.clone(), color, width, 1, None);
    let mut galley = measure(f32::INFINITY);
    let long = galley.size().x > row.width();
    if long && still {
        galley = measure(row.width());
    }
    let line = Rect::from_min_size(row.min, vec2(row.width(), galley.size().y));
    let id = egui::Id::unique(id);
    ui.interact(line, id, Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    if !long || still {
        let left = line.center().x - galley.size().x / 2.0;
        ui.painter().galley(pos2(left, line.top()), galley, color);
        return line.bottom();
    }
    // Every song starts from the beginning of its name.
    let clock = ui.input(|input| input.time);
    let started = ui.data_mut(|data| {
        let held = data.get_temp_mut_or_insert_with(id, || (text.to_owned(), clock));
        if held.0 != text {
            *held = (text.to_owned(), clock);
        }
        held.1
    });
    let loop_width = galley.size().x + MARQUEE_GAP;
    let offset = marquee_offset(clock - started, loop_width);
    let painter = ui.painter().with_clip_rect(line.intersect(ui.clip_rect()));
    // At rest the first letters are whole: nothing is hidden before them.
    let left_fade = (offset / MARQUEE_FADE).min(1.0);
    for left in [line.left() - offset, line.left() - offset + loop_width] {
        if left < line.right() {
            let faded = fade_ends(galley.clone(), left, line, left_fade);
            painter.galley(pos2(left, line.top()), faded, color);
        }
    }
    let wait = if offset > 0.0 {
        1.0 / 60.0
    } else {
        // Resting: come back when it sets off.
        let around = MARQUEE_REST + f64::from(loop_width) / MARQUEE_SPEED;
        (MARQUEE_REST - (clock - started).max(0.0) % around).max(1.0 / 60.0)
    };
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(wait));
    line.bottom()
}

/// `galley`, to be drawn from `left`, with its letters fading towards the
/// ends of `line`; `left_fade` is how much of the fade the left end has.
fn fade_ends(
    mut galley: std::sync::Arc<egui::Galley>,
    left: f32,
    line: Rect,
    left_fade: f32,
) -> std::sync::Arc<egui::Galley> {
    for placed in &mut std::sync::Arc::make_mut(&mut galley).rows {
        let from = left + placed.pos.x;
        let row = std::sync::Arc::make_mut(&mut placed.row);
        for vertex in &mut row.visuals.mesh.vertices {
            let x = from + vertex.pos.x;
            let start = ((x - line.left()) / MARQUEE_FADE).clamp(0.0, 1.0);
            let end = ((line.right() - x) / MARQUEE_FADE).clamp(0.0, 1.0);
            let shown = egui::lerp(1.0..=start, left_fade).min(end);
            vertex.color = vertex.color.gamma_multiply(shown);
        }
    }
    galley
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
/// the view's buttons at the top, the like heart in the middle, the volume
/// up the right side and the transport along the bottom.
fn cover_controls(app: &mut App, ui: &mut egui::Ui, cover: Rect, now: &crate::app::NowPlaying) {
    let ctx = ui.ctx().clone();
    let id = egui::Id::unique("fullscreen-cover-controls");
    // By position: a button's tooltip over the cover must not hide them.
    let hovered = ctx
        .pointer_hover_pos()
        .is_some_and(|pointer| cover.contains(pointer));
    // A volume being dragged stays in sight wherever the pointer goes.
    let shown = hovered || ctx.is_being_dragged(volume_id());
    let fade = ctx.animate_bool_with_time(id, shown, crate::motion::seconds(&ctx, FADE_SECONDS));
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

    top_pill(app, ui, cover, fade);

    // The like heart, large in the middle.
    if !now.is_episode {
        let saved = app.is_saved(&now.uri).unwrap_or(false);
        let heart = (side * 0.46).clamp(72.0, 300.0);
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
        Icon::RewindFilled,
        pos2(x - gap, row_y),
        small * 1.45,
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
        Icon::FastForwardFilled,
        pos2(x + gap, row_y),
        small * 1.45,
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
    volume(app, ui, cover, fade, now);
}

/// The outlined pill at the top of the cover: the lyrics switch, full screen
/// (lit, as it is on), the mini player, the settings and Close.
fn top_pill(app: &mut App, ui: &egui::Ui, cover: Rect, fade: f32) {
    let ctx = ui.ctx().clone();
    let locale = app.locale;
    let hidden = lyrics_hidden(&ctx);
    let side = cover.width();
    let height = (side * 0.09).clamp(34.0, 52.0);
    let icon = height * 0.44;
    let leave = gettext(locale, "Leave full screen (Esc)");
    #[derive(Clone, Copy)]
    enum Button {
        Lyrics,
        FullScreen,
        Mini,
        Settings,
        Close,
    }
    let buttons = [
        (
            Button::Lyrics,
            Icon::MessageSquareText,
            gettext(locale, if hidden { "Show lyrics" } else { "Hide lyrics" }),
        ),
        (Button::FullScreen, Icon::Expand, leave.clone()),
        (Button::Mini, Icon::Shrink, gettext(locale, "Mini player")),
        (
            Button::Settings,
            Icon::Settings,
            gettext(locale, "Settings"),
        ),
        (Button::Close, Icon::X, leave),
    ];
    let step = height * 1.12;
    let pill = Rect::from_center_size(
        pos2(cover.center().x, cover.top() + side * 0.11),
        vec2(step * buttons.len() as f32 + height * 0.2, height),
    );
    let painter = ui.painter();
    if fade > 0.0 {
        painter.rect(
            pill,
            CornerRadius::same((height / 2.0) as u8),
            Color32::from_white_alpha((22.0 * fade) as u8),
            outline(fade),
            egui::StrokeKind::Inside,
        );
    }
    for (index, (button, glyph, tooltip)) in buttons.into_iter().enumerate() {
        let at = pos2(
            pill.left() + height * 0.1 + step * (index as f32 + 0.5),
            pill.center().y,
        );
        let lit = matches!(button, Button::FullScreen);
        if lit && fade > 0.0 {
            painter.circle_filled(at, height * 0.5, Color32::WHITE.gamma_multiply(fade));
        }
        let color = if lit {
            Color32::from_gray(40)
        } else {
            Color32::WHITE
        };
        let id = egui::Id::unique("fullscreen-top").with(button as u8);
        if !glyph_button(ui, id, glyph, at, icon, color, fade, &tooltip).clicked() {
            continue;
        }
        match button {
            Button::Lyrics => toggle_lyrics(&ctx),
            Button::FullScreen | Button::Close => {
                app.actions.push(Action::SetLyricsFullscreen(false));
            }
            Button::Mini => app.actions.push(Action::ToggleWinampWindow),
            Button::Settings => {
                app.actions.push(Action::SetLyricsFullscreen(false));
                app.actions.push(Action::Open(Page::Settings));
            }
        }
    }
}

/// The thin white line around the view's bars and pills.
fn outline(fade: f32) -> egui::Stroke {
    egui::Stroke::new(1.5, Color32::from_white_alpha((150.0 * fade) as u8))
}

/// Which way a bar fills.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    Right,
    Up,
}

/// A thick rounded bar to drag along, outlined, and white up to `fraction`.
/// Returns the value the pointer chose while it is pressed on it and when it
/// is released.
fn thick_bar(
    ui: &egui::Ui,
    id: egui::Id,
    bar: Rect,
    fill: Fill,
    fraction: f32,
    fade: f32,
) -> (Option<f32>, Option<f32>) {
    let around = match fill {
        Fill::Right => vec2(0.0, 7.0),
        Fill::Up => vec2(7.0, 0.0),
    };
    let mut response = ui.interact(bar.expand2(around), id, Sense::click_and_drag());
    if fade > 0.0 {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let pointer = response.interact_pointer_pos().map(|pos| {
        match fill {
            Fill::Right => (pos.x - bar.left()) / bar.width(),
            Fill::Up => (bar.bottom() - pos.y) / bar.height(),
        }
        .clamp(0.0, 1.0)
    });
    let dragging = (response.dragged() || response.is_pointer_button_down_on())
        .then_some(pointer)
        .flatten();
    let released = (response.drag_stopped() || response.clicked())
        .then_some(pointer)
        .flatten();
    if fade <= 0.0 {
        return (dragging, released);
    }
    let painter = ui.painter();
    let rounding = CornerRadius::same((bar.size().min_elem() / 2.0).ceil() as u8);
    painter.rect_filled(
        bar,
        rounding,
        Color32::from_white_alpha((38.0 * fade) as u8),
    );
    let shown = dragging.unwrap_or(fraction);
    // The whole bar in white, cut where the value is: its near end keeps the
    // round shape however little of it there is.
    let filled = match fill {
        Fill::Right => bar.with_max_x(bar.left() + bar.width() * shown),
        Fill::Up => bar.with_min_y(bar.bottom() - bar.height() * shown),
    };
    painter
        .with_clip_rect(filled.intersect(ui.clip_rect()))
        .rect_filled(bar, rounding, Color32::WHITE.gamma_multiply(fade));
    painter.rect_stroke(bar, rounding, outline(fade), egui::StrokeKind::Inside);
    (dragging, released)
}

/// The elapsed time, a bar to seek with, and the length, in a row as
/// wide as the cover centred at `y`.
fn progress(app: &mut App, ui: &mut egui::Ui, cover: Rect, y: f32, now: &crate::app::NowPlaying) {
    let duration = now.duration_ms;
    let times = 64.0;
    let bar = Rect::from_min_max(
        pos2(cover.left() + times, y - 7.0),
        pos2(cover.right() - times, y + 7.0),
    );
    let fraction = match app.seek_preview {
        Some(value) => value,
        None if duration > 0 => (now.position_ms as f32 / duration as f32).clamp(0.0, 1.0),
        None => 0.0,
    };
    let (dragging, released) = thick_bar(
        ui,
        egui::Id::unique("fullscreen-seek"),
        bar,
        Fill::Right,
        fraction,
        1.0,
    );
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

fn volume_id() -> egui::Id {
    egui::Id::unique("fullscreen-volume")
}

/// The volume up the right side of the cover, a bar that fills from below
/// with a speaker at its foot to mute with.
fn volume(app: &mut App, ui: &egui::Ui, cover: Rect, fade: f32, now: &crate::app::NowPlaying) {
    if !now.can_set_volume || app.soloist_waiting() {
        return;
    }
    let side = cover.width();
    let width = (side * 0.042).clamp(16.0, 24.0);
    let bar = Rect::from_center_size(
        pos2(cover.right() - side * 0.07, cover.center().y),
        vec2(width, side * 0.33),
    );
    let shown = match app.volume_preview {
        Some(fraction) => fraction,
        None => f32::from(now.volume_percent) / 100.0,
    };
    let (dragging, released) = thick_bar(ui, volume_id(), bar, Fill::Up, shown, fade);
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
    let size = width * 0.6;
    let foot = pos2(bar.center().x, bar.bottom() - width * 0.6);
    if glyph_button(
        ui,
        egui::Id::unique("fullscreen-mute"),
        icon,
        foot,
        size,
        // Dark once the white of the bar is behind it.
        if level * bar.height() > width {
            Color32::from_gray(60)
        } else {
            Color32::WHITE
        },
        fade,
        &gettext(app.locale, if muted { "Unmute" } else { "Mute" }),
    )
    .clicked()
    {
        app.actions.push(Action::ToggleMute);
    }
}

/// The pill in the bottom-right corner: the lyrics, romanisation and
/// translation (when the song's lyrics carry them) and the queue. The lyrics
/// and the queue take turns, and the white disc slides to the one that shows.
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
    let queue = app.show_queue_panel;
    let words = !hidden && !queue;
    let mut buttons = vec![(Button::Lyrics, Icon::MessageSquareText, words)];
    if has_romanized && words {
        buttons.push((Button::Romanized, Icon::Languages, extras.romanized));
    }
    if has_translation && words {
        buttons.push((Button::Translated, Icon::Globe, extras.translated));
    }
    buttons.push((Button::Queue, Icon::ListMusic, queue));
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
            Color32::from_black_alpha((60.0 * fade) as u8),
        );
        ui.painter().rect_stroke(
            pill,
            CornerRadius::same(23),
            outline(fade * 0.6),
            egui::StrokeKind::Inside,
        );
    }
    // The disc under the side that shows. Measured from the right, where the
    // pill stays put when buttons come and go.
    let turned = ctx.animate_bool_with_time(
        egui::Id::unique("fullscreen-corner-disc"),
        queue,
        crate::motion::seconds(&ctx, 0.25),
    );
    let on_side = ctx.animate_bool_with_time(
        egui::Id::unique("fullscreen-corner-disc-on"),
        words || queue,
        crate::motion::seconds(&ctx, FADE_SECONDS),
    );
    if fade > 0.0 {
        let place = egui::lerp(
            pill.left() + step * 0.5..=pill.right() - step * 0.5,
            stage(turned, 0.0, 1.0),
        );
        ui.painter().circle_filled(
            pos2(place, pill.center().y),
            19.0,
            Color32::from_white_alpha((235.0 * fade * on_side) as u8),
        );
    }
    for (index, (button, icon, on)) in buttons.into_iter().enumerate() {
        let at = pos2(pill.left() + step * (index as f32 + 0.5), pill.center().y);
        if on && fade > 0.0 && matches!(button, Button::Romanized | Button::Translated) {
            ui.painter()
                .circle_filled(at, 18.0, Color32::from_white_alpha((200.0 * fade) as u8));
        }
        let tooltip = match button {
            Button::Lyrics => gettext(locale, if words { "Hide lyrics" } else { "Show lyrics" }),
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
                Button::Lyrics if queue => {
                    if hidden {
                        toggle_lyrics(&ctx);
                    }
                    app.actions.push(Action::ToggleQueuePanel);
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A long name rests at its start, runs its whole length once, and rests
    /// again.
    #[test]
    fn a_long_name_rests_then_runs_around() {
        let run = 360.0 / MARQUEE_SPEED;
        assert_eq!(marquee_offset(0.0, 360.0), 0.0);
        assert_eq!(marquee_offset(MARQUEE_REST, 360.0), 0.0);
        assert!((marquee_offset(MARQUEE_REST + run / 2.0, 360.0) - 180.0).abs() < 0.1);
        assert_eq!(marquee_offset(MARQUEE_REST + run, 360.0), 0.0);
        assert_eq!(marquee_offset(-1.0, 360.0), 0.0);
    }
}
