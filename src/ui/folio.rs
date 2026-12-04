//! The Folio themes' moving pictures, after seg6's dotfiles: everything is
//! printed in square dots, each either ink (the theme's text colour), paper
//! (nothing, so the window shows) or signal (Folio's one red), decided by
//! an ordered dither threshold against a tone.
//!
//! A picture is drawn into a small image, one pixel a dot, a few times a
//! second, and stretched over its place with nearest sampling, so the dots
//! stay crisp at two or three points each without one shape per dot.

use egui::{Color32, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};

use crate::app::App;

/// Whether a Folio theme is the one in use, as `ui::show` last noted.
pub fn active(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(active_id()))
        .unwrap_or(false)
}

fn active_id() -> egui::Id {
    egui::Id::new("folio-active")
}

/// Notes, once a frame, whether the theme in use is one of the Folio ones.
pub fn note(app: &App, ctx: &egui::Context) {
    let folio = app
        .settings
        .custom_theme
        .as_deref()
        .is_some_and(|name| name.starts_with("Folio"));
    ctx.data_mut(|data| data.insert_temp(active_id(), folio));
}

/// What one dot prints.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    Paper,
    Ink,
    Signal,
}

/// The ordered threshold at dot (`x`, `y`): a fixed additive pattern, as in
/// Folio's shaders, so neighbouring tones print as even halftones.
pub fn threshold(x: f32, y: f32) -> f32 {
    (x * 0.754_877_7 + y * 0.569_840_3).fract()
}

/// Prints `tone` (0 is paper, 1 is ink) at dot (`x`, `y`).
pub fn print(tone: f32, x: f32, y: f32) -> Dot {
    if tone > threshold(x, y) * 0.94 + 0.03 {
        Dot::Ink
    } else {
        Dot::Paper
    }
}

fn hash(x: f32, y: f32) -> f32 {
    ((x * 127.1 + y * 311.7).sin() * 43_758.547).fract().abs()
}

fn noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (smooth(fx), smooth(fy));
    let a = hash(ix, iy);
    let b = hash(ix + 1.0, iy);
    let c = hash(ix, iy + 1.0);
    let d = hash(ix + 1.0, iy + 1.0);
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}

/// Four octaves of value noise, normalised to 0..1.
fn fbm(mut x: f32, mut y: f32) -> f32 {
    let mut sum = 0.0;
    let mut amplitude = 0.5;
    for _ in 0..4 {
        sum += amplitude * noise(x, y);
        x *= 2.03;
        y *= 2.03;
        amplitude *= 0.5;
    }
    sum / 0.9375
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Folio's playing mark: a small signal-red dot whose light rises and
/// falls, 0.9 seconds each way.
pub fn pulse_dot(ui: &egui::Ui, centre: Pos2, color: Color32) {
    let ctx = ui.ctx();
    let strength = if crate::motion::reduced(ctx) {
        1.0
    } else {
        let time = ctx.input(|input| input.time) as f32;
        let wave = 0.5 + 0.5 * (time * std::f32::consts::PI / 0.9).cos();
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        0.25 + 0.75 * wave
    };
    ui.painter()
        .circle_filled(centre, 4.0, color.gamma_multiply(strength));
}

/// A picture's last print, kept between frames.
#[derive(Clone)]
struct Canvas {
    texture: TextureHandle,
    size: [usize; 2],
    drawn_at: f64,
}

/// Prints a picture of square dots `dot` points wide over `rect`, by
/// `dot_at` for each dot's column and row, at most `fps` times a second.
pub fn paint(
    ui: &egui::Ui,
    key: &str,
    rect: Rect,
    dot: f32,
    fps: f64,
    ink: Color32,
    signal: Color32,
    dot_at: impl Fn(f32, f32, [usize; 2]) -> Dot,
) {
    let ctx = ui.ctx().clone();
    let columns = (rect.width() / dot).ceil().max(1.0) as usize;
    let rows = (rect.height() / dot).ceil().max(1.0) as usize;
    let size = [columns, rows];
    let id = egui::Id::new(("folio-canvas", key));
    let now = ctx.input(|input| input.time);
    let held = ctx.data(|data| data.get_temp::<Canvas>(id));
    let fresh = held
        .as_ref()
        .is_some_and(|canvas| canvas.size == size && now - canvas.drawn_at < 1.0 / fps);
    let canvas = if fresh {
        held.unwrap()
    } else {
        let mut pixels = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            for column in 0..columns {
                pixels.push(match dot_at(column as f32, row as f32, size) {
                    Dot::Paper => Color32::TRANSPARENT,
                    Dot::Ink => ink,
                    Dot::Signal => signal,
                });
            }
        }
        let image = egui::ColorImage {
            size,
            source_size: vec2(columns as f32, rows as f32),
            pixels,
        };
        let texture = match held {
            Some(mut canvas) if canvas.size == size => {
                canvas.texture.set(image, TextureOptions::NEAREST);
                canvas.texture
            }
            _ => ctx.load_texture(format!("folio-{key}"), image, TextureOptions::NEAREST),
        };
        let canvas = Canvas {
            texture,
            size,
            drawn_at: now,
        };
        ctx.data_mut(|data| data.insert_temp(id, canvas.clone()));
        canvas
    };
    let shown = Rect::from_min_size(rect.min, vec2(columns as f32 * dot, rows as f32 * dot));
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).image(
        canvas.texture.id(),
        shown,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    if !crate::motion::reduced(&ctx) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.0 / fps));
    }
}

/// Folio's sky over `rect`: a wind-blown band of dots rising from the
/// bottom, stars that blink above it, a shooting star every 37 seconds, and
/// dots that gather where the pointer rests.
pub fn sky(ui: &egui::Ui, rect: Rect, ink: Color32, signal: Color32) {
    let dot = 2.5;
    let time = if crate::motion::reduced(ui.ctx()) {
        0.0
    } else {
        ui.input(|input| input.time) as f32
    };
    let pointer = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|pointer| rect.contains(*pointer))
        .map(|pointer| ((pointer - rect.min) / dot).to_pos2());
    // The shooting star: one every 37 seconds, crossing in 0.9 of one.
    let cycle = (time / 37.0).floor();
    let since = time - cycle * 37.0;
    let streak = (since < 0.9).then(|| {
        let start = pos2(
            hash(cycle, 1.0) * rect.width() / dot * 0.6,
            hash(cycle, 2.0) * rect.height() / dot * 0.3,
        );
        let head = start + vec2(110.0, 38.0) / dot * (since / 0.9) * 2.0;
        (start, head)
    });
    paint(ui, "sky", rect, dot, 24.0, ink, signal, |x, y, [columns, rows]| {
        let across = x / columns as f32;
        let down = y / rows as f32;
        let gust = 1.0 + 0.22 * (time * 0.21).sin();
        let wind = fbm(x * 0.022 + time * 0.03, y * 0.05 - time * 0.01);
        let strands = fbm(x * 0.06 - time * 0.055, y * 0.09 + time * 0.01);
        // A band through the middle that thins out to nothing at the top
        // and the bottom, so the sky has no hard edge on either side.
        let band = smoothstep(0.0, 0.5, down).powf(1.5) * smoothstep(1.0, 0.55, down);
        let mut tone = band * (0.3 + 0.8 * wind) * (0.55 + 0.6 * strands) * gust;
        // The sky thins towards the left, where the greeting reads.
        tone *= 0.35 + 0.65 * smoothstep(0.1, 0.7, across);
        if let Some(pointer) = pointer {
            let far = (pos2(x, y) - pointer).length_sq();
            tone += 0.85 * (-far / 260.0).exp();
        }
        // Stars, sparse in the upper sky, each blinking at its own pace.
        if down < 0.6 {
            let h = hash(x, y);
            if h > 0.9965 && (time * (1.0 + h * 2.0) + h * 40.0).sin() > -0.2 {
                return Dot::Ink;
            }
        }
        if let Some((start, head)) = streak {
            let along = head - start;
            let t = ((pos2(x, y) - start).dot(along) / along.length_sq().max(1.0)).clamp(0.0, 1.0);
            let nearest = start + along * t;
            let tail = 26.0 / dot;
            if (pos2(x, y) - nearest).length() < 0.8 && (head - nearest).length() < tail {
                return Dot::Ink;
            }
        }
        print(tone.clamp(0.0, 1.0), x, y)
    });
}

/// The cover in Folio's dots over `rect`, laid over slow interfering waves
/// (Folio's plate): the picture's light parts print in ink, its strongly
/// red parts in signal, and the waves move through what is left.
pub fn picture(
    ui: &egui::Ui,
    rect: Rect,
    cover: Option<&egui::ColorImage>,
    ink: Color32,
    signal: Color32,
    words_from: Option<f32>,
) {
    let dot = 3.0;
    let time = if crate::motion::reduced(ui.ctx()) {
        0.0
    } else {
        ui.input(|input| input.time) as f32
    };
    // Three sources drifting slowly about the view.
    let sources: [Pos2; 3] = [
        pos2(0.30 + 0.10 * (time * 0.05).sin(), 0.35 + 0.08 * (time * 0.07).cos()),
        pos2(0.72 + 0.08 * (time * 0.04).cos(), 0.30 + 0.10 * (time * 0.06).sin()),
        pos2(0.55 + 0.12 * (time * 0.03).sin(), 0.78 + 0.06 * (time * 0.05).cos()),
    ];
    let aspect = rect.width() / rect.height().max(1.0);
    paint(ui, "picture", rect, dot, 15.0, ink, signal, |x, y, [columns, rows]| {
        let u = x / columns as f32;
        let v = y / rows as f32;
        let distance = |source: Pos2| ((u - source.x) * aspect).hypot(v - source.y) * 600.0;
        let wave = ((distance(sources[0]) * 0.045 - time * 0.55).sin()
            + (distance(sources[1]) * 0.037 - time * 0.45).sin()
            + (distance(sources[2]) * 0.052 + time * 0.2).sin())
            / 3.0;
        let plate = (0.5 + 0.5 * wave).powf(1.6);
        let mut tone = 0.22 * plate;
        if let Some(cover) = cover {
            // The cover fills the view, cropped like a background.
            let [width, height] = cover.size;
            let image_aspect = width as f32 / height.max(1) as f32;
            let (su, sv) = if aspect > image_aspect {
                (u, 0.5 + (v - 0.5) * image_aspect / aspect)
            } else {
                (0.5 + (u - 0.5) * aspect / image_aspect, v)
            };
            let px = ((su * width as f32) as usize).min(width - 1);
            let py = ((sv * height as f32) as usize).min(height - 1);
            let pixel = cover.pixels[py * width + px];
            let [r, g, b, _] = pixel.to_array().map(f32::from);
            if r - g.max(b) > 0.3 * 255.0 && plate > threshold(x, y) {
                return Dot::Signal;
            }
            let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
            // Kept light enough that the words over it stay easy to read.
            tone = 0.36 * luma * (0.5 + 0.5 * plate) + 0.07 * plate;
        }
        // Behind the words, from `words_from` across, the dots thin out a
        // long way so every line reads clearly over them.
        if let Some(from) = words_from {
            tone *= 1.0 - 0.75 * smoothstep(from - 0.08, from, u);
        }
        print(tone.clamp(0.0, 1.0), x, y)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_print_as_their_share_of_ink() {
        let share = |tone: f32| {
            let mut inked = 0;
            for y in 0..100 {
                for x in 0..100 {
                    if print(tone, x as f32, y as f32) == Dot::Ink {
                        inked += 1;
                    }
                }
            }
            inked as f32 / 10_000.0
        };
        assert_eq!(share(0.0), 0.0, "paper stays paper");
        assert_eq!(share(1.0), 1.0, "ink is solid");
        let half = share(0.5);
        assert!((0.4..0.6).contains(&half), "half tone prints about half: {half}");
    }

    #[test]
    fn noise_stays_in_range() {
        for i in 0..500 {
            let value = fbm(i as f32 * 0.37, i as f32 * 0.11);
            assert!((0.0..=1.0).contains(&value), "{value}");
        }
    }
}
