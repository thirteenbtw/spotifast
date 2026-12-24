//! The mini player: a small window of its own with the cover, the song, the
//! line being sung and the controls. The blurred cover fills it.
//!
//! The window has no frame. Its empty space drags it, a double click goes
//! back to the big window, and the wheel changes the volume anywhere.

use std::time::Duration;

use egui::{
    Align, Color32, CornerRadius, Layout, Rect, Sense, Ui, UiBuilder, Vec2, ViewportCommand, pos2,
    vec2,
};

use super::widgets::{self, SliderEvent, thin_slider_at};
use crate::app::{App, NowPlaying};
use crate::i18n::gettext;
use crate::model::{Action, Loadable};
use crate::theme::{self, Icon, Palette};

/// The window's size in points. It cannot be resized.
pub const SIZE: Vec2 = vec2(380.0, 132.0);
const MARGIN: f32 = 14.0;
const COVER: f32 = SIZE.y - 2.0 * MARGIN;
const CORNER: u8 = 12;
/// How often the position and the sung line are drawn while playing.
const PLAYING_STEP: Duration = Duration::from_millis(250);
/// How much of the blurred cover's light stays, so white text reads on it.
const ART_LIGHT: u8 = 105;
/// The volume's step for one notch of the wheel, in percent.
const VOLUME_STEP: i32 = 5;

/// Asks the window to take the mini player's size, for a zoom changed since
/// it opened or a window manager that chose another.
fn fit_window(ctx: &egui::Context) {
    // Not `inner_rect`: Wayland reports no window positions, so that is
    // `None` there; the screen rect is the window's size on every desktop.
    if (ctx.viewport_rect().size() - SIZE).abs().max_elem() < 1.0 {
        return;
    }
    // A size the desktop rejects is asked for at most once a second.
    let asked = egui::Id::unique("mini-player-fit");
    let now = ctx.input(|input| input.time);
    if ctx
        .data(|data| data.get_temp::<f64>(asked))
        .is_some_and(|last| now - last < 1.0)
    {
        return;
    }
    ctx.data_mut(|data| data.insert_temp(asked, now));
    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(SIZE));
    ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(SIZE));
    ctx.send_viewport_cmd(ViewportCommand::InnerSize(SIZE));
}

/// The whole window, drawn into the root.
pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    fit_window(&ctx);
    super::keys::handle(app, &ctx);
    let window = Rect::from_min_size(ui.max_rect().min, SIZE);
    let now = app.now_playing();
    let palette = background(app, ui, window, now.as_ref());

    // Under everything else, so the controls take their own clicks.
    let empty = ui.interact(
        window,
        egui::Id::unique("mini-player-window"),
        Sense::click_and_drag(),
    );
    if empty.drag_started_by(egui::PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if empty.double_clicked() {
        app.actions.push(Action::ToggleWinampWindow);
    }
    volume_wheel(app, ui, &empty, now.as_ref());

    let cover = Rect::from_min_size(window.min + Vec2::splat(MARGIN), Vec2::splat(COVER));
    match &now {
        Some(now) => widgets::playing_cover(
            ui,
            &palette,
            app.backend.art(),
            "mini-player",
            app.small_art(now, COVER),
            cover,
            8.0,
        ),
        None => widgets::paint_cover(ui, &palette, None, cover, 8.0, Icon::Music, None),
    }

    let content = Rect::from_min_max(
        pos2(cover.right() + MARGIN, window.top() + 10.0),
        window.max - vec2(MARGIN, 10.0),
    );
    window_buttons(app, ui, &palette, content);
    words(app, ui, &palette, content, now.as_ref());
    controls(app, ui, &palette, content, now.as_ref());
    seek_bar(app, ui, &palette, content, now.as_ref());

    if now.is_some_and(|now| now.playing) {
        ctx.request_repaint_after(PLAYING_STEP);
    }
}

/// Paints the window's rounded ground and gives the colours to draw on it:
/// the dark ones over a cover, the theme's own without one.
fn background(app: &mut App, ui: &mut Ui, window: Rect, now: Option<&NowPlaying>) -> Palette {
    let art = now.and_then(|now| {
        super::lyrics::preferred_backdrop_art(now.art_small.clone(), now.art_url.clone())
    });
    let texture = app
        .lyrics_backdrop
        .texture(ui.ctx(), app.backend.art(), art.as_deref())
        .map(|texture| (texture.id(), texture.resolution_vec2()));
    let corner = CornerRadius::same(CORNER);
    let mut palette = app.palette;
    // A see-through window with see-through colours would show the desktop.
    let ground = palette.panel.to_opaque();
    if let Some((texture, size)) = texture {
        palette = Palette::dark();
        // The playing art's accent, softened, keeps the theme's own hue out.
        palette.accent = Color32::WHITE;
        palette.accent_hover = Color32::WHITE;
        palette.secondary = Color32::from_white_alpha(190);
        palette.dim = Color32::from_white_alpha(120);
        ui.painter().rect_filled(window, corner, Color32::BLACK);
        ui.painter().add(
            egui::epaint::RectShape::filled(window, corner, Color32::from_gray(ART_LIGHT))
                .with_texture(texture, super::lyrics::cover_uv(window.size(), size)),
        );
    } else {
        ui.painter().rect_filled(window, corner, ground);
    }
    theme::apply_local(ui, &palette);
    ui.painter().rect_stroke(
        window,
        corner,
        egui::Stroke::new(1.0, palette.text.gamma_multiply(0.12)),
        egui::StrokeKind::Inside,
    );
    palette
}

/// Turns the volume with the wheel anywhere over the window.
fn volume_wheel(app: &mut App, ui: &Ui, window: &egui::Response, now: Option<&NowPlaying>) {
    if app.soloist_waiting() || now.is_some_and(|now| !now.can_set_volume) {
        return;
    }
    let notches = widgets::wheel_notches(ui, window);
    if notches != 0 {
        let volume = i32::from(volume(app, now)) + notches * VOLUME_STEP;
        app.actions
            .push(Action::SetVolume(volume.clamp(0, 100) as u8));
    }
}

fn volume(app: &App, now: Option<&NowPlaying>) -> u8 {
    now.map_or_else(
        || crate::app::volume_to_percent(app.local.volume),
        |now| now.volume_percent,
    )
}

/// Always on top, back to the big window, and close, at the top right.
fn window_buttons(app: &mut App, ui: &mut Ui, palette: &Palette, content: Rect) {
    let locale = app.locale;
    let buttons = Rect::from_min_size(
        pos2(content.right() - 78.0, content.top() - 4.0),
        vec2(82.0, 24.0),
    );
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(buttons)
            .layout(Layout::right_to_left(Align::Center)),
    );
    ui.spacing_mut().item_spacing.x = 0.0;
    let mut button = |icon, color, tip: &str| {
        theme::icon_button(&mut ui, icon, 13.0, color, palette.text, tip).clicked()
    };
    if button(Icon::X, palette.dim, &gettext(locale, "Close")) {
        app.actions.push(Action::CloseWindow);
    }
    if button(
        Icon::Expand,
        palette.dim,
        super::keys::platform_shortcut(
            &gettext(locale, "Back to the big window (Ctrl+M)"),
            &gettext(locale, "Back to the big window (Cmd+Shift+M)"),
        ),
    ) {
        app.actions.push(Action::ToggleWinampWindow);
    }
    if app.window_level_supported {
        let on_top = app.settings.winamp_on_top;
        let color = if on_top { palette.text } else { palette.dim };
        if button(Icon::Pin, color, &gettext(locale, "Always on top")) {
            app.actions.push(Action::ToggleWinampOnTop);
        }
    }
}

/// The title, the artists, and the line being sung.
fn words(app: &App, ui: &mut Ui, palette: &Palette, content: Rect, now: Option<&NowPlaying>) {
    let locale = app.locale;
    let (title, subtitle) = match now {
        Some(now) => (now.title.as_str().into(), now.subtitle.as_str().into()),
        None => (
            gettext(locale, "Nothing playing"),
            gettext(locale, "Pick a song, album, or playlist"),
        ),
    };
    let row = |top: f32, right: f32, height: f32| {
        Rect::from_min_max(
            pos2(content.left(), content.top() + top),
            pos2(content.right() - right, content.top() + top + height),
        )
    };
    line(
        ui,
        row(0.0, 82.0, 19.0),
        &title,
        theme::semibold(14.5),
        palette.text,
    );
    line(
        ui,
        row(19.0, 0.0, 17.0),
        &subtitle,
        theme::regular(12.5),
        palette.secondary,
    );
    // A notice, such as a song that would not play, takes the lyrics' place.
    let notice = app.toasts.last().map(|toast| toast.message.as_str());
    if let Some(text) = notice.or_else(|| now.and_then(|now| sung_line(app, now))) {
        line(
            ui,
            row(38.0, 0.0, 18.0),
            text,
            theme::medium(12.5),
            palette.text,
        );
    }
}

/// One line of text, cut short with an ellipsis where it does not fit.
fn line(ui: &mut Ui, rect: Rect, text: &str, font: egui::FontId, color: Color32) {
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    ui.add(
        egui::Label::new(egui::RichText::new(text).font(font).color(color))
            .truncate()
            .selectable(false),
    );
}

/// The words being sung now, for a song with timed lyrics.
fn sung_line<'a>(app: &'a App, now: &NowPlaying) -> Option<&'a str> {
    if app.lyrics_uri.as_deref() != Some(now.uri.as_str()) {
        return None;
    }
    let Loadable::Loaded(Some(lyrics)) = &app.lyrics else {
        return None;
    };
    let line = lyrics.lines.get(lyrics.active_line(now.position_ms)?)?;
    Some(line.text.trim()).filter(|text| !text.is_empty())
}

/// Shuffle, previous, play, next and the heart, with the volume at the end.
fn controls(
    app: &mut App,
    ui: &mut Ui,
    palette: &Palette,
    content: Rect,
    now: Option<&NowPlaying>,
) {
    let locale = app.locale;
    let row = Rect::from_min_size(
        pos2(content.left() - 6.0, content.top() + 59.0),
        vec2(content.width() + 12.0, 34.0),
    );
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut ui;
    ui.spacing_mut().item_spacing.x = 8.0;
    let shuffle = now.map_or_else(|| app.playing_context_shuffle(), |now| now.shuffle);
    let smart = app.shuffle_mode() == crate::app::ShuffleMode::Smart;
    let (icon, label) = if smart {
        (Icon::ShuffleSmart, gettext(locale, "Smart Shuffle"))
    } else {
        (Icon::Shuffle, gettext(locale, "Shuffle"))
    };
    let color = if shuffle { palette.accent } else { palette.dim };
    if theme::icon_button(ui, icon, 15.0, color, palette.text, &label).clicked() {
        app.actions.push(Action::CycleShuffle);
    }
    let previous = gettext(locale, "Previous");
    if theme::icon_button(
        ui,
        Icon::SkipBackFilled,
        17.0,
        palette.secondary,
        palette.text,
        &previous,
    )
    .clicked()
    {
        app.actions.push(Action::Previous);
    }
    let playing = now.is_some_and(|now| now.playing);
    if now.is_some_and(|now| now.loading) || app.any_play_pending() {
        theme::circle_spinner(
            ui,
            32.0,
            palette.text,
            palette.window,
            &gettext(locale, "Loading…"),
        );
    } else {
        let (icon, label) = if playing {
            (Icon::PauseFilled, gettext(locale, "Pause"))
        } else {
            (Icon::PlayFilled, gettext(locale, "Play"))
        };
        if theme::circle_button(
            ui,
            icon,
            32.0,
            palette.text,
            palette.text_hover(),
            palette.window,
            &label,
        )
        .clicked()
        {
            app.actions.push(Action::TogglePlay);
        }
    }
    let next = gettext(locale, "Next");
    if theme::icon_button(
        ui,
        Icon::SkipForwardFilled,
        17.0,
        palette.secondary,
        palette.text,
        &next,
    )
    .clicked()
    {
        app.actions.push(Action::Next);
    }
    if let Some(now) = now.filter(|now| !now.is_episode) {
        let saved = app.is_saved(&now.uri).unwrap_or(false);
        let (icon, color, label) = if saved {
            (
                Icon::HeartFilled,
                palette.accent,
                gettext(locale, "Remove from Liked Songs"),
            )
        } else {
            (
                Icon::Heart,
                palette.secondary,
                gettext(locale, "Save to Liked Songs"),
            )
        };
        if theme::icon_button(ui, icon, 15.0, color, palette.text, &label).clicked() {
            app.actions.push(Action::ToggleSaved(now.uri.clone()));
        }
    }
    let volume = volume(app, now);
    let can_mute = !app.soloist_waiting() && now.is_none_or(|now| now.can_set_volume);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_enabled_ui(can_mute, |ui| {
            let icon = match volume {
                0 => Icon::VolumeX,
                1..=33 => Icon::Volume,
                34..=66 => Icon::Volume1,
                _ => Icon::Volume2,
            };
            // Translators: {volume} is a number from 0 to 100.
            let label = gettext(
                locale,
                "Volume {volume}%. Scroll to change it, click to mute",
            )
            .replace("{volume}", &volume.to_string());
            if theme::icon_button(ui, icon, 15.0, palette.secondary, palette.text, &label).clicked()
            {
                app.actions.push(Action::ToggleMute);
            }
        });
    });
}

/// The song's position along the foot of the words.
fn seek_bar(app: &mut App, ui: &Ui, palette: &Palette, content: Rect, now: Option<&NowPlaying>) {
    let (position, duration) = now.map_or((0, 0), |now| (now.position_ms, now.duration_ms));
    let fraction = if duration > 0 {
        position as f32 / duration as f32
    } else {
        0.0
    };
    let rect = Rect::from_min_max(pos2(content.left(), content.bottom() - 15.0), content.max);
    match thin_slider_at(
        ui,
        palette,
        egui::Id::unique("mini-seek-slider"),
        &gettext(app.locale, "Playback position (%)"),
        fraction,
        rect,
        None,
    ) {
        SliderEvent::Dragging(value) => app.seek_preview = Some(value),
        SliderEvent::Committed(value) => {
            app.seek_preview = None;
            if duration > 0 {
                app.actions
                    .push(Action::Seek((value * duration as f32) as u32));
            }
        }
        SliderEvent::None => {}
    }
}
