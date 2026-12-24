//! What shows behind the big window: nothing, Windows 11's Mica, or the
//! desktop itself, blurred where Windows 11 can blur it.

use crate::settings::{Settings, TRANSPARENCY_RANGE};

/// Whether this system has Mica to offer.
pub const MICA: bool = cfg!(windows);

/// How solid the panels are over Mica: enough for text, while the
/// wallpaper's tint still shows.
const MICA_OPACITY: f32 = 0.55;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    /// The window is solid.
    None,
    Mica,
    /// The desktop and the windows on it.
    Desktop,
}

impl Backdrop {
    /// What `settings` ask for on this system: Mica where there is one,
    /// unless the desktop itself is to show.
    pub fn wanted(settings: &Settings) -> Self {
        if settings.see_through {
            Self::Desktop
        } else if MICA {
            Self::Mica
        } else {
            Self::None
        }
    }

    /// Whether the window needs to be created see-through for this.
    pub fn see_through(self) -> bool {
        self != Self::None
    }

    /// How solid the window's own ground is over this, or `None` when it is
    /// left as the theme has it.
    pub fn opacity(self, settings: &Settings) -> Option<f32> {
        match self {
            Self::None => None,
            Self::Mica => Some(MICA_OPACITY),
            Self::Desktop => {
                let through = settings
                    .transparency
                    .clamp(*TRANSPARENCY_RANGE.start(), *TRANSPARENCY_RANGE.end());
                Some(1.0 - f32::from(through) / 100.0)
            }
        }
    }
}

/// Asks Windows to paint `backdrop` behind the window `hwnd`. Returns whether
/// it does. Before Windows 11 22H2 it refuses: then the desktop shows without
/// a blur, and what would lie over Mica has to be solid.
#[cfg(windows)]
pub fn apply(hwnd: isize, backdrop: Backdrop, dark: bool) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    };
    let set = |attribute: i32, value: i32| {
        // SAFETY: the attribute reads one i32, which outlives the call; a
        // window that is gone or a Windows without the attribute gets an
        // error back.
        let result = unsafe {
            DwmSetWindowAttribute(
                hwnd as HWND,
                attribute as u32,
                (&raw const value).cast(),
                size_of::<i32>() as u32,
            )
        };
        if result < 0 {
            log::info!("Windows refused window attribute {attribute}: 0x{result:x}");
        }
        result >= 0
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
    set(
        DWMWA_SYSTEMBACKDROP_TYPE,
        match backdrop {
            Backdrop::None => DWMSBT_NONE,
            Backdrop::Mica => DWMSBT_MAINWINDOW,
            Backdrop::Desktop => DWMSBT_TRANSIENTWINDOW,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mica_is_the_ground_on_windows_only() {
        let settings = Settings::default();
        let backdrop = Backdrop::wanted(&settings);
        if cfg!(windows) {
            assert_eq!(backdrop, Backdrop::Mica);
            assert_eq!(backdrop.opacity(&settings), Some(MICA_OPACITY));
        } else {
            assert_eq!(backdrop, Backdrop::None);
            assert_eq!(backdrop.opacity(&settings), None);
        }
    }

    #[test]
    fn a_see_through_window_shows_the_desktop() {
        let settings = Settings {
            see_through: true,
            transparency: 25,
            ..Settings::default()
        };
        let backdrop = Backdrop::wanted(&settings);
        assert_eq!(backdrop, Backdrop::Desktop);
        assert_eq!(backdrop.opacity(&settings), Some(0.75));
    }

    /// A hand-edited file cannot make the window vanish.
    #[test]
    fn the_window_never_disappears() {
        let settings = Settings {
            see_through: true,
            transparency: 100,
            ..Settings::default()
        };
        let opacity = Backdrop::Desktop.opacity(&settings).unwrap();
        assert!((opacity - 0.2).abs() < 1e-6);
    }
}
