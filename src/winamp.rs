//! What the mini player and the sound settings share: the mini player's
//! place, the sound on its way out, the equalizer, and MilkDrop's presets.
//! Drawing lives in `ui::mini`.
//!
//! The name is upstream's, from when the mini player was a Winamp skin.

use std::sync::Arc;

use crate::vis::AudioTap;

pub struct WinampState {
    /// Keep the tap fed, so that MilkDrop has the demo's sound to answer.
    #[cfg(feature = "demo")]
    pub demo_sounding: bool,
    /// What the demo types in the Settings filter.
    #[cfg(feature = "demo")]
    pub demo_settings_filter: Option<String>,
    /// Where the mini player is, or was last: from the session, then followed
    /// while it is open. Only the position is given to the next window.
    pub geometry: fastframe_shell::window::Geometry,
    /// The sound on its way out, for the visualizers.
    pub tap: Arc<AudioTap>,
    /// The equalizer as the player's thread reads it.
    pub eq: crate::eq::SharedEq,
    /// MilkDrop presets listed and downloaded from Settings.
    pub presets: crate::milkdrop::Presets,
}

impl WinampState {
    pub fn new(restore_pos: Option<[f32; 2]>, tap: Arc<AudioTap>, eq: crate::eq::SharedEq) -> Self {
        Self {
            #[cfg(feature = "demo")]
            demo_sounding: false,
            #[cfg(feature = "demo")]
            demo_settings_filter: None,
            geometry: fastframe_shell::window::Geometry {
                position: restore_pos,
                ..Default::default()
            },
            tap,
            eq,
            presets: crate::milkdrop::Presets::new(),
        }
    }
}
