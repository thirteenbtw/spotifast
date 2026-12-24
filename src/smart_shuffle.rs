//! Spotify's Smart Shuffle: a playlist's own songs mixed with Spotify's
//! suggestions, in the order Spotify chose for both.
//!
//! Spotify resolves a playlist with its `enhance` lens to the playlist's
//! songs plus the suggested ones. Each song says whether it is a suggestion
//! and at which place of the shuffled order it plays.

use std::collections::HashSet;

use rand::seq::SliceRandom;

use crate::api::models::Track;

/// The lens that adds suggestions, as a query on the context's URI.
pub const LENS: &str = "spotify-apply-lenses=enhance";

/// Spotify answers the lens for playlists only. This playlist stands for the
/// account's Liked Songs, whichever account asks.
const LIKED_SONGS: &str = "spotify:playlist:37i9dQZF1F5p3rmiWPIYgZ";

/// How many of the listener's own songs play between two suggestions when
/// Spotify names no order.
const OWN_PER_PICK: usize = 2;

/// The most of the listener's own songs in a row before the next suggestion
/// for Spotify's order to stand.
const OWN_IN_A_ROW: usize = 6;

/// A song as Spotify's lens lists it, in the playlist's own order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LensSong {
    pub uri: String,
    /// Suggested by Spotify, not in the playlist.
    pub pick: bool,
    /// Its place in the shuffled order.
    pub place: Option<u32>,
}

impl LensSong {
    /// Reads the metadata Spotify attaches to a song of a resolved context.
    pub fn read<'a>(uri: String, metadata: impl Fn(&str) -> Option<&'a str>) -> Self {
        Self {
            uri,
            pick: metadata("provider") == Some("enhanced_recommendation"),
            place: metadata("shuffle.distribution").and_then(place),
        }
    }
}

/// The place in `d(12)`.
fn place(distribution: &str) -> Option<u32> {
    distribution
        .strip_prefix("d(")?
        .strip_suffix(')')?
        .parse()
        .ok()
}

/// A playlist, or Liked Songs, shuffled together with Spotify's suggestions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmartMix {
    /// Every song in playing order.
    pub songs: Vec<String>,
    /// The listener's own songs, in the playlist's order.
    pub own: Vec<String>,
    /// The suggested songs.
    pub picks: HashSet<String>,
    /// Details of the suggested songs Spotify named.
    pub details: Vec<Track>,
}

impl SmartMix {
    pub fn new(listed: Vec<LensSong>) -> Self {
        let mut seen = HashSet::new();
        let (picks, own): (Vec<_>, Vec<_>) = listed
            .into_iter()
            .filter(|song| seen.insert(song.uri.clone()))
            .partition(|song| song.pick);
        let ordered = own.iter().chain(&picks).any(|song| song.place.is_some());
        let songs = if ordered {
            let (mut placed, mut unplaced): (Vec<_>, Vec<_>) = own
                .iter()
                // Spotify leaves out suggestions it gives no place.
                .chain(picks.iter().filter(|song| song.place.is_some()))
                .partition(|song| song.place.is_some());
            placed.sort_by_key(|song| song.place);
            unplaced.shuffle(&mut rand::rng());
            placed
                .into_iter()
                .chain(unplaced)
                .map(|song| song.uri.clone())
                .collect()
        } else {
            interleaved(&own, &picks)
        };
        Self {
            songs,
            own: own.into_iter().map(|song| song.uri).collect(),
            picks: picks.into_iter().map(|song| song.uri).collect(),
            details: Vec::new(),
        }
    }

    /// Leaves out songs that cannot be played here.
    pub fn without(&mut self, unplayable: &HashSet<String>) {
        self.songs.retain(|uri| !unplayable.contains(uri));
        self.picks.retain(|uri| !unplayable.contains(uri));
    }

    /// Turns the order round so that it starts at `start`, or at any of the
    /// listener's own songs, and keeps at most `most` songs. A `start` the
    /// mix does not hold plays first. In a long list with few suggestions,
    /// they move up to come from the start, a few songs apart.
    pub fn start_at(&mut self, start: Option<&str>, most: usize) {
        match start {
            Some(start) => match self.songs.iter().position(|uri| uri == start) {
                Some(index) => self.songs.rotate_left(index),
                None => self.songs.insert(0, start.to_owned()),
            },
            None => {
                let own: Vec<usize> = (0..self.songs.len())
                    .filter(|index| !self.picks.contains(&self.songs[*index]))
                    .collect();
                if !own.is_empty() {
                    self.songs
                        .rotate_left(own[rand::random_range(0..own.len())]);
                }
            }
        }
        self.bring_picks_forward();
        self.songs.truncate(most);
    }

    /// Spotify spreads its suggestions over the whole of a long list, such
    /// as Liked Songs, where hours could pass before one plays. Where more
    /// than `OWN_IN_A_ROW` songs come before the next one, plays one after
    /// every `OWN_PER_PICK` songs for as long as they last, both in their
    /// order.
    fn bring_picks_forward(&mut self) {
        let mut runs = self.songs.split(|uri| self.picks.contains(uri));
        // Nothing comes after the last suggestion, however long its run.
        runs.next_back();
        if runs.all(|run| run.len() <= OWN_IN_A_ROW) {
            return;
        }
        let mut songs = std::mem::take(&mut self.songs).into_iter();
        // The song to start with stays first, whichever kind it is.
        self.songs.extend(songs.next());
        let (picks, own): (Vec<_>, Vec<_>) = songs.partition(|uri| self.picks.contains(uri));
        let mut picks = picks.into_iter();
        for few in own.chunks(OWN_PER_PICK) {
            self.songs.extend_from_slice(few);
            self.songs.extend(picks.next());
        }
        self.songs.extend(picks);
    }

    /// What plays when Smart Shuffle is turned off during `current`, a song
    /// the playlist does not hold: that song, then the playlist from after
    /// the last of its songs that played.
    pub fn own_after(&self, current: &str) -> Vec<String> {
        let last_own = self
            .songs
            .iter()
            .position(|uri| uri == current)
            .and_then(|index| {
                self.songs[..index]
                    .iter()
                    .rev()
                    .find(|uri| !self.picks.contains(*uri))
            })
            .and_then(|uri| self.own.iter().position(|own| own == uri));
        let rest = match last_own {
            Some(index) if index + 1 < self.own.len() => &self.own[index + 1..],
            _ => &self.own[..],
        };
        std::iter::once(current.to_owned())
            .chain(rest.iter().filter(|uri| *uri != current).cloned())
            .collect()
    }
}

/// The listener's songs shuffled, with a suggestion after every few.
fn interleaved(own: &[LensSong], picks: &[LensSong]) -> Vec<String> {
    let mut own: Vec<&LensSong> = own.iter().collect();
    own.shuffle(&mut rand::rng());
    let mut picks = picks.iter();
    let mut songs = Vec::with_capacity(own.len() + picks.len());
    for few in own.chunks(OWN_PER_PICK) {
        songs.extend(few.iter().map(|song| song.uri.clone()));
        if few.len() == OWN_PER_PICK {
            songs.extend(picks.next().map(|song| song.uri.clone()));
        }
    }
    songs
}

/// Whether Spotify can mix suggestions into `context`.
pub fn mixes(context: &str) -> bool {
    context.starts_with("spotify:playlist:") || context.ends_with(":collection")
}

/// The context to resolve for the songs and suggestions of `context`.
pub fn lens_uri(context: &str) -> Option<String> {
    if !mixes(context) {
        return None;
    }
    let playlist = if context.ends_with(":collection") {
        LIKED_SONGS
    } else {
        context
    };
    Some(format!("{playlist}?{LENS}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(uri: &str, pick: bool, place: Option<u32>) -> LensSong {
        LensSong {
            uri: uri.into(),
            pick,
            place,
        }
    }

    fn mix() -> SmartMix {
        SmartMix::new(vec![
            song("a", false, Some(4)),
            song("b", false, Some(1)),
            song("p", true, Some(3)),
            song("c", false, Some(2)),
            song("q", true, Some(6)),
            song("d", false, Some(5)),
        ])
    }

    #[test]
    fn metadata_names_the_suggestions_and_their_places() {
        let read = |provider: Option<&'static str>, distribution: Option<&'static str>| {
            LensSong::read("a".into(), |key| match key {
                "provider" => provider,
                "shuffle.distribution" => distribution,
                _ => None,
            })
        };
        assert_eq!(
            read(Some("enhanced_recommendation"), Some("d(12)")),
            song("a", true, Some(12))
        );
        assert_eq!(read(None, None), song("a", false, None));
        assert_eq!(read(Some("context"), Some("12")), song("a", false, None));
    }

    #[test]
    fn songs_play_in_spotifys_order() {
        let mix = mix();
        assert_eq!(mix.songs, ["b", "c", "p", "a", "d", "q"]);
        assert_eq!(mix.own, ["a", "b", "c", "d"]);
        assert_eq!(mix.picks, HashSet::from(["p".into(), "q".into()]));
    }

    #[test]
    fn own_songs_without_a_place_play_last_and_such_suggestions_never() {
        let mix = SmartMix::new(vec![
            song("late", false, None),
            song("gone", true, None),
            song("a", false, Some(1)),
            song("p", true, Some(2)),
            song("a", false, Some(3)),
        ]);
        assert_eq!(mix.songs, ["a", "p", "late"]);
    }

    #[test]
    fn suggestions_still_mix_in_when_spotify_names_no_order() {
        let mix = SmartMix::new(vec![
            song("a", false, None),
            song("b", false, None),
            song("c", false, None),
            song("p", true, None),
            song("q", true, None),
        ]);
        assert_eq!(mix.songs.len(), 4);
        assert_eq!(mix.songs[2], "p");
    }

    #[test]
    fn the_chosen_song_plays_first_and_the_order_goes_round() {
        let mut started = mix();
        started.start_at(Some("a"), 500);
        assert_eq!(started.songs, ["a", "d", "q", "b", "c", "p"]);

        let mut added = mix();
        added.start_at(Some("new"), 3);
        assert_eq!(added.songs, ["new", "b", "c"]);

        for _ in 0..20 {
            let mut any = mix();
            any.start_at(None, 500);
            assert!(!any.picks.contains(&any.songs[0]));
            assert_eq!(any.songs.len(), 6);
        }
    }

    #[test]
    fn few_suggestions_in_a_long_list_come_early() {
        let mut listed: Vec<LensSong> = (0..12)
            .map(|index| song(&format!("own{index}"), false, Some(index)))
            .collect();
        listed.push(song("p", true, Some(12)));
        listed.push(song("q", true, Some(13)));
        let mut mix = SmartMix::new(listed);
        mix.start_at(Some("own1"), 500);
        assert_eq!(
            mix.songs[..8],
            ["own1", "own2", "own3", "p", "own4", "own5", "q", "own6"]
        );
        assert_eq!(mix.songs.len(), 14);
        assert_eq!(mix.songs[13], "own0");
    }

    #[test]
    fn turning_it_off_on_a_suggestion_returns_to_the_playlist() {
        let mix = mix();
        assert_eq!(mix.own_after("p"), ["p", "d"]);
        // The playlist's last song came before it: the playlist starts over.
        assert_eq!(mix.own_after("q"), ["q", "a", "b", "c", "d"]);
        assert_eq!(mix.own_after("queued"), ["queued", "a", "b", "c", "d"]);
    }

    #[test]
    fn unplayable_suggestions_are_left_out() {
        let mut mix = mix();
        mix.without(&HashSet::from(["p".into()]));
        assert_eq!(mix.songs, ["b", "c", "a", "d", "q"]);
        assert_eq!(mix.picks, HashSet::from(["q".into()]));
    }

    #[test]
    fn only_playlists_and_liked_songs_take_suggestions() {
        assert_eq!(
            lens_uri("spotify:playlist:x").as_deref(),
            Some("spotify:playlist:x?spotify-apply-lenses=enhance")
        );
        assert_eq!(
            lens_uri("spotify:user:me:collection"),
            Some(format!("{LIKED_SONGS}?{LENS}"))
        );
        assert_eq!(lens_uri("spotify:album:x"), None);
    }
}
