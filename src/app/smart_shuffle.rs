//! Smart Shuffle in the app: asking for a mix, playing it, and leaving it.
//!
//! A mix plays as a plain list in Spotify's order, with the player's own
//! shuffle off, while the app shows its playlist as the context and shuffle
//! as on. `Event::SmartMix` brings the mix; until then the play is held.

use super::*;
use crate::smart_shuffle::{SmartMix, mixes};

/// What the shuffle button shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShuffleMode {
    Off,
    On,
    Smart,
}

#[derive(Default)]
pub(super) struct SmartShuffle {
    /// The listener's choice, for playlists and Liked Songs.
    pub wanted: bool,
    /// The mix playing, with the context it belongs to.
    pub mix: Option<(String, SmartMix)>,
    wait: Option<SmartWait>,
    pub generation: u64,
    /// The context Spotify last had no mix for; not offered again there.
    refused: Option<String>,
    /// Smart Shuffle turned off while paused: what the next Play starts.
    on_play: Option<PlayRequest>,
}

/// A mix asked for.
struct SmartWait {
    generation: u64,
    context: String,
    /// The play it holds back and whether that shuffles first; none when the
    /// mix takes over from what is already playing.
    play: Option<(PlayRequest, bool)>,
    /// The song chosen to play first.
    start: Option<String>,
}

impl SmartShuffle {
    pub fn new(wanted: bool) -> Self {
        Self {
            wanted,
            ..Self::default()
        }
    }

    /// Forgets the signed-out account's mix.
    pub fn reset(&mut self) {
        *self = Self {
            wanted: self.wanted,
            generation: self.generation,
            ..Self::default()
        };
    }

    /// Whether a play waits for its mix.
    pub fn holds_play(&self) -> bool {
        self.wait.as_ref().is_some_and(|wait| wait.play.is_some())
    }

    /// Drops a play waiting for its mix. Returns whether there was one.
    pub fn drop_held_play(&mut self) -> bool {
        let held = self.holds_play();
        if held {
            self.wait = None;
        }
        held
    }
}

impl App {
    /// Shows the demo's queue as a mix, every third song suggested.
    #[cfg(feature = "demo")]
    pub fn show_smart_mix(&mut self) {
        let Some(context) = self.playing_context_uri() else {
            return;
        };
        let songs: Vec<String> = self
            .queue
            .get()
            .map(|queue| {
                let items = queue.queue.iter();
                items.map(|item| item.uri().to_string()).collect()
            })
            .unwrap_or_default();
        let mut mix = SmartMix {
            picks: songs.iter().skip(1).step_by(3).cloned().collect(),
            own: songs.clone(),
            songs,
            details: Vec::new(),
        };
        mix.picks.extend(self.current_track_uri());
        self.shuffle_wanted = true;
        self.smart.wanted = true;
        self.smart.mix = Some((context, mix));
    }

    pub fn shuffle_mode(&self) -> ShuffleMode {
        if !self.shuffle_wanted {
            ShuffleMode::Off
        } else if self.smart.wanted
            && (self.smart_mix_plays()
                || self.smart.wait.is_some()
                || !self.believed_playing() && self.smart_offered(None))
        {
            ShuffleMode::Smart
        } else {
            ShuffleMode::On
        }
    }

    /// What the shuffle button does next: shuffle, then Smart Shuffle where
    /// Spotify offers it, then off. `context` is the page's, or none for the
    /// player's own button.
    pub fn next_shuffle(&self, context: Option<&str>) -> Action {
        match self.shuffle_mode() {
            ShuffleMode::Off => Action::SetShuffle(true),
            ShuffleMode::On if self.smart_offered(context) => Action::SetSmartShuffle,
            _ => Action::SetShuffle(false),
        }
    }

    /// Whether `uri` is a song Spotify suggested in the mix playing.
    pub fn is_smart_pick(&self, uri: &str) -> bool {
        self.smart
            .mix
            .as_ref()
            .is_some_and(|(_, mix)| mix.picks.contains(uri))
            && self.smart_mix_plays()
    }

    /// The playlist or Liked Songs the player is on, playing or paused.
    fn smart_context(&self) -> Option<String> {
        self.playing_context_uri()
            .or_else(|| {
                let (context, _) = self.smart.mix.as_ref()?;
                Some(context.clone())
            })
            .or_else(|| {
                let same = self
                    .now_playing()
                    .is_some_and(|now| self.resume_track.as_deref() == Some(now.uri.as_str()));
                self.resume_context.clone().filter(|_| same)
            })
    }

    /// Only the streaming session can ask for a mix.
    fn smart_offered(&self, context: Option<&str>) -> bool {
        let playing;
        let context = match context {
            Some(context) => context,
            None => {
                playing = self.smart_context();
                match &playing {
                    Some(playing) => playing,
                    None => return false,
                }
            }
        };
        self.local_ready
            && self.network_reachable
            && mixes(context)
            && self.smart.refused.as_deref() != Some(context)
    }

    pub(super) fn smart_mix_plays(&self) -> bool {
        self.smart.mix.as_ref().is_some_and(|(context, _)| {
            self.playing_context_uri()
                .is_none_or(|playing| playing == *context)
        })
    }

    /// Whether playing from `context` now asks for a mix.
    pub(super) fn smart_applies(&self, context: &str) -> bool {
        self.smart.wanted && self.shuffle_wanted && self.smart_offered(Some(context))
    }

    /// Takes the mix `request` plays, when it is one started before and held
    /// until a player was ready; any other play leaves the mix.
    pub(super) fn take_smart_mix(&mut self, request: &PlayRequest) -> Option<(String, SmartMix)> {
        self.smart.wait = None;
        self.smart.on_play = None;
        self.smart
            .mix
            .take()
            .filter(|(_, mix)| request.context_uri.is_none() && mix.songs == request.uris)
    }

    pub(super) fn keep_smart_mix(&mut self, mix: Option<(String, SmartMix)>) {
        self.smart.wait = None;
        self.smart.on_play = None;
        self.smart.mix = mix;
    }

    /// Asks for the mix of a playlist about to play and holds the play until
    /// it arrives. Returns whether it held it.
    pub(super) fn hold_for_smart_mix(
        &mut self,
        request: &PlayRequest,
        shuffle_first: bool,
    ) -> bool {
        let Some(context) = request.context_uri.clone() else {
            return false;
        };
        if shuffle_first {
            self.shuffle_wanted = true;
        }
        if !self.smart_applies(&context) || self.soloist_waiting() {
            return false;
        }
        let start = match (&request.offset_uri, request.offset_position) {
            (Some(uri), _) => Some(uri.clone()),
            (None, Some(position)) => match self.smart_row_at(&context, position) {
                Some(uri) => Some(uri),
                None => return false,
            },
            (None, None) => None,
        };
        let pending = std::iter::once(context.clone())
            .chain(start.clone())
            .collect();
        self.set_play_pending(pending);
        self.request_smart_mix(context, Some((request.clone(), shuffle_first)), start);
        true
    }

    fn smart_row_at(&self, context: &str, position: u32) -> Option<String> {
        if context.ends_with(":collection") {
            let liked = &self.library.liked;
            let index = position.checked_sub(liked.base_offset)?;
            return Some(liked.items.get(index as usize)?.track.uri.clone());
        }
        self.playlist_track_at(context, position)
    }

    fn request_smart_mix(
        &mut self,
        context: String,
        play: Option<(PlayRequest, bool)>,
        start: Option<String>,
    ) {
        self.smart.generation = self.smart.generation.wrapping_add(1);
        let generation = self.smart.generation;
        self.backend.send(Command::SmartMix {
            context: context.clone(),
            generation,
        });
        self.smart.wait = Some(SmartWait {
            generation,
            context,
            play,
            start,
        });
    }

    /// Turns Smart Shuffle on. What plays goes on, and the mix follows it.
    pub(super) fn set_smart_shuffle(&mut self) {
        self.smart.wanted = true;
        self.session_dirty = true;
        if self.smart_mix_plays() || self.smart.wait.is_some() {
            return;
        }
        let context = self
            .playing_context_uri()
            .filter(|context| self.smart_offered(Some(context)));
        match context {
            Some(context) if self.believed_playing() => {
                self.shuffle_wanted = true;
                self.shuffle_set_at = Some(Instant::now());
                self.request_smart_mix(context, None, None);
            }
            // The next Play asks for the mix.
            _ => self.set_shuffle(true),
        }
    }

    pub(super) fn receive_smart_mix(&mut self, generation: u64, result: Result<SmartMix, String>) {
        let Some(wait) = self
            .smart
            .wait
            .take_if(|wait| wait.generation == generation)
        else {
            return;
        };
        let result = result.and_then(|mix| {
            if mix.picks.is_empty() || !self.smart_mix_is_ours(&wait.context, &mix) {
                Err("no suggestions".to_string())
            } else {
                Ok(mix)
            }
        });
        let mut mix = match result {
            Ok(mix) => mix,
            Err(error) => {
                log::warn!("no Smart Shuffle for {}: {error}", wait.context);
                self.smart.refused = Some(wait.context);
                self.smart.wanted = false;
                self.session_dirty = true;
                self.toast(gettext(
                    self.locale,
                    "Smart Shuffle isn't available here right now. Playing with regular Shuffle.",
                ));
                match wait.play {
                    Some((request, shuffle_first)) => {
                        self.start_play_now(request, shuffle_first, None);
                    }
                    None => self.set_shuffle(true),
                }
                return;
            }
        };
        let (start, position_ms) = match &wait.play {
            Some((request, _)) => (wait.start, request.position_ms),
            None => {
                let Some(now) = self.now_playing().filter(|now| now.playing) else {
                    // Paused meanwhile: the next Play asks again.
                    return;
                };
                (Some(now.uri), now.position_ms)
            }
        };
        for track in std::mem::take(&mut mix.details) {
            if let Some(id) = track.id.clone() {
                self.track_cache.entry(id).or_insert(track);
            }
        }
        mix.start_at(start.as_deref(), MAX_PLAYED_URIS);
        log::info!(
            "Smart Shuffle: {} songs, {} suggestions, the first at {:?}",
            mix.own.len(),
            mix.picks.len(),
            mix.songs.iter().position(|uri| mix.picks.contains(uri))
        );
        // The queue asks for the hearts of the rows it shows. The songs of
        // Liked Songs are known to be liked and need no request.
        if wait.context.ends_with(":collection") {
            for uri in &mix.own {
                if !self.saved_writes.contains_key(uri) && self.liked_songs.intent(uri).is_none() {
                    self.saved.insert(uri.clone(), true);
                }
            }
        }
        let mut request = PlayRequest::tracks(mix.songs.clone()).starting_at_index(0);
        request.position_ms = position_ms;
        self.resume_load = None;
        self.start_play_now(request, false, Some((wait.context, mix)));
    }

    /// Liked Songs resolve through a stand-in playlist. Were it ever another
    /// list, its songs must not play as the listener's.
    fn smart_mix_is_ours(&self, context: &str, mix: &SmartMix) -> bool {
        let liked = &self.library.liked;
        if !context.ends_with(":collection") || !liked.is_complete() {
            return true;
        }
        let held: HashSet<&str> = liked
            .items
            .iter()
            .map(|item| item.track.uri.as_str())
            .collect();
        let ours = mix.own.iter().filter(|uri| held.contains(uri.as_str()));
        ours.count() * 2 > mix.own.len()
    }

    /// Follows a shuffle choice that is not Smart Shuffle. Returns whether
    /// it needs nothing more from the player.
    pub(super) fn leave_smart_shuffle(&mut self, shuffle: bool) -> bool {
        if shuffle {
            // A mix is shuffled already.
            return self.smart_mix_plays();
        }
        self.smart.wanted = false;
        if let Some(wait) = self.smart.wait.take()
            && let Some((request, _)) = wait.play
        {
            self.shuffle_wanted = false;
            self.session_dirty = true;
            self.start_play_now(request, false, None);
            return true;
        }
        if !self.smart_mix_plays() {
            self.smart.mix = None;
            return false;
        }
        let Some((context, mix)) = self.smart.mix.take() else {
            return false;
        };
        let Some(now) = self.now_playing() else {
            return false;
        };
        let mut request = if mix.own.contains(&now.uri) {
            PlayRequest::context(context.clone()).starting_at_uri(now.uri)
        } else {
            let (uris, _) = cap_uris(&mix.own_after(&now.uri), 0);
            PlayRequest::tracks(uris).starting_at_index(0)
        };
        request.position_ms = now.position_ms;
        self.shuffle_wanted = false;
        self.shuffle_set_at = Some(Instant::now());
        self.session_dirty = true;
        if now.playing {
            self.start_play_now(request, false, None);
            self.assume_smart_context(context);
        } else {
            self.resume_context = Some(context);
            self.resume_track = request
                .offset_uri
                .clone()
                .or_else(|| request.uris.first().cloned());
            self.smart.on_play = Some(request);
        }
        true
    }

    /// Shows the playlist as playing although its songs play as a list.
    fn assume_smart_context(&mut self, context: String) {
        self.assumed_context = Some(AssumedContext {
            uri: context,
            shuffle: None,
            at: Instant::now(),
        });
    }

    /// Play pressed on a paused song whose order changed while it was
    /// paused. Returns whether it started it.
    pub(super) fn play_with_smart_choice(&mut self) -> bool {
        let Some(now) = self.now_playing().filter(|now| !now.playing) else {
            return false;
        };
        if let Some(mut request) = self.smart.on_play.take() {
            let first = request.offset_uri.as_ref().or(request.uris.first());
            if first != Some(&now.uri) {
                return false;
            }
            let context = self.resume_context.clone();
            request.position_ms = now.position_ms;
            self.start_play_now(request, false, None);
            if let Some(context) = context {
                self.assume_smart_context(context);
            }
            return true;
        }
        if self.smart.mix.is_some() || self.believed_playing() {
            return false;
        }
        let Some(context) = self
            .smart_context()
            .filter(|context| self.smart_applies(context))
        else {
            return false;
        };
        let mut request = PlayRequest::context(context).starting_at_uri(now.uri);
        request.position_ms = now.position_ms;
        self.start_play(request, false);
        true
    }
}
