//! Listening statistics from [stats.fm](https://stats.fm), read from its
//! public API for a profile the person names in Settings.
//!
//! stats.fm imports the account's Spotify listening on its own, so
//! Spotifast only reads: the profile, how long and how often the person
//! listened in a range, and their top tracks, artists and albums. A profile
//! whose owner has hidden these answers with an error, shown as such.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const API: &str = "https://api.stats.fm/api/v1";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
/// How many of each top list to show.
const TOP: u32 = 50;

/// The stretch of time the statistics cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Range {
    #[default]
    Weeks,
    Months,
    Lifetime,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::Weeks, Range::Months, Range::Lifetime];

    fn query(self) -> &'static str {
        match self {
            Range::Weeks => "weeks",
            Range::Months => "months",
            Range::Lifetime => "lifetime",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub image: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    pub played_ms: u64,
    pub streams: u64,
    pub tracks: u64,
    pub artists: u64,
}

/// One entry of a top list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub position: u32,
    pub streams: u64,
    pub played_ms: u64,
    pub name: String,
    /// The artists, for tracks and albums.
    pub subtitle: String,
    pub image: Option<String>,
    /// The Spotify id, to play or open it here.
    pub spotify_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub profile: Profile,
    pub totals: Totals,
    pub tracks: Vec<Entry>,
    pub artists: Vec<Entry>,
    pub albums: Vec<Entry>,
}

impl Stats {
    /// Whether stats.fm ranked the profile's listening without counting it,
    /// as it does until the listener imports their Spotify history.
    pub fn lacks_counts(&self) -> bool {
        let mut entries = self
            .tracks
            .iter()
            .chain(&self.artists)
            .chain(&self.albums)
            .peekable();
        entries.peek().is_some() && entries.all(|entry| entry.streams == 0)
    }
}

// ---- The API's JSON -------------------------------------------------------

#[derive(Deserialize)]
struct Item<T> {
    item: T,
}

#[derive(Deserialize)]
struct Items<T> {
    items: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserJson {
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    custom_id: Option<String>,
    #[serde(default)]
    image: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TotalsJson {
    #[serde(default)]
    duration_ms: u64,
    #[serde(default)]
    count: u64,
    #[serde(default)]
    cardinality: Option<Cardinality>,
}

#[derive(Deserialize, Default)]
struct Cardinality {
    #[serde(default)]
    tracks: u64,
    #[serde(default)]
    artists: u64,
}

#[derive(Deserialize, Default)]
struct ExternalIds {
    #[serde(default)]
    spotify: Vec<String>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
    #[serde(default)]
    image: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackJson {
    name: String,
    #[serde(default)]
    artists: Vec<Named>,
    #[serde(default)]
    albums: Vec<Named>,
    #[serde(default)]
    external_ids: ExternalIds,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArtistJson {
    name: String,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    external_ids: ExternalIds,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlbumJson {
    name: String,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    artists: Vec<Named>,
    #[serde(default)]
    external_ids: ExternalIds,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TopJson<T> {
    #[serde(default)]
    position: u32,
    #[serde(default)]
    streams: Option<u64>,
    #[serde(default)]
    played_ms: Option<u64>,
    #[serde(alias = "track", alias = "artist", alias = "album")]
    what: T,
}

fn names(named: &[Named]) -> String {
    named
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn entry<T>(
    top: TopJson<T>,
    describe: impl FnOnce(T) -> (String, String, Option<String>, ExternalIds),
) -> Entry {
    let (name, subtitle, image, ids) = describe(top.what);
    Entry {
        position: top.position,
        streams: top.streams.unwrap_or_default(),
        played_ms: top.played_ms.unwrap_or_default(),
        name,
        subtitle,
        image,
        spotify_id: ids.spotify.into_iter().next(),
    }
}

// ---- Reading --------------------------------------------------------------

async fn get<T: serde::de::DeserializeOwned>(http: &reqwest::Client, path: &str) -> Result<T> {
    let response = http
        .get(format!("{API}{path}"))
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .context("stats.fm did not answer")?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        bail!("stats.fm has no profile by that name");
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("this stats.fm profile keeps its statistics private");
    }
    if !status.is_success() {
        bail!("stats.fm answered {status}");
    }
    response
        .json()
        .await
        .context("stats.fm sent something unreadable")
}

/// The name as stats.fm reads it in a path: trimmed, with any profile link
/// cut down to its last part.
pub fn user_id(name: &str) -> Option<String> {
    let name = name.trim().trim_end_matches('/');
    let name = name
        .rsplit('/')
        .next()
        .unwrap_or(name)
        .trim_start_matches('@');
    (!name.is_empty()).then(|| name.to_string())
}

/// Everything the statistics page shows for `user` over `range`.
pub async fn fetch(http: &reqwest::Client, user: &str, range: Range) -> Result<Stats> {
    let user = user_id(user).context("no stats.fm profile name")?;
    let range = range.query();
    let profile = format!("/users/{user}");
    let totals = format!("/users/{user}/streams/stats?range={range}");
    let tracks = format!("/users/{user}/top/tracks?range={range}&limit={TOP}");
    let artists = format!("/users/{user}/top/artists?range={range}&limit={TOP}");
    let albums = format!("/users/{user}/top/albums?range={range}&limit={TOP}");
    let (profile, totals, tracks, artists, albums) = tokio::try_join!(
        get::<Item<UserJson>>(http, &profile),
        get::<Items<TotalsJson>>(http, &totals),
        get::<Items<Vec<TopJson<TrackJson>>>>(http, &tracks),
        get::<Items<Vec<TopJson<ArtistJson>>>>(http, &artists),
        get::<Items<Vec<TopJson<AlbumJson>>>>(http, &albums),
    )?;
    let profile = profile.item;
    let totals = totals.items;
    let cardinality = totals.cardinality.unwrap_or_default();
    Ok(Stats {
        profile: Profile {
            name: if profile.display_name.is_empty() {
                profile.custom_id.unwrap_or(user)
            } else {
                profile.display_name
            },
            image: profile.image,
        },
        totals: Totals {
            played_ms: totals.duration_ms,
            streams: totals.count,
            tracks: cardinality.tracks,
            artists: cardinality.artists,
        },
        tracks: tracks
            .items
            .into_iter()
            .map(|top| {
                entry(top, |track| {
                    let image = track.albums.first().and_then(|album| album.image.clone());
                    (track.name, names(&track.artists), image, track.external_ids)
                })
            })
            .collect(),
        artists: artists
            .items
            .into_iter()
            .map(|top| {
                entry(top, |artist| {
                    (
                        artist.name,
                        String::new(),
                        artist.image,
                        artist.external_ids,
                    )
                })
            })
            .collect(),
        albums: albums
            .items
            .into_iter()
            .map(|top| {
                entry(top, |album| {
                    (
                        album.name,
                        names(&album.artists),
                        album.image,
                        album.external_ids,
                    )
                })
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a real public profile; run by hand with `--ignored`.
    #[test]
    #[ignore = "talks to api.stats.fm"]
    fn a_public_profile_reads_whole() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::builder()
            .user_agent("Spotifast")
            .build()
            .unwrap();
        let stats = runtime
            .block_on(fetch(&http, "sjoerd", Range::Weeks))
            .expect("the profile reads");
        assert!(!stats.profile.name.is_empty());
        assert!(stats.totals.streams > 0);
        assert!(!stats.tracks.is_empty());
        assert!(!stats.artists.is_empty());
        assert!(!stats.albums.is_empty());
    }

    #[test]
    fn a_profile_link_or_handle_becomes_its_id() {
        assert_eq!(user_id(" sjoerd "), Some("sjoerd".into()));
        assert_eq!(user_id("https://stats.fm/sjoerd/"), Some("sjoerd".into()));
        assert_eq!(user_id("@sjoerd"), Some("sjoerd".into()));
        assert_eq!(user_id("  "), None);
    }

    #[test]
    fn a_profile_without_imported_history_lacks_counts() {
        let json =
            r#"{"position":1,"streams":null,"playedMs":null,"artist":{"name":"Amon Tobin"}}"#;
        let top: TopJson<ArtistJson> = serde_json::from_str(json).unwrap();
        let uncounted = entry(top, |artist| {
            (
                artist.name,
                String::new(),
                artist.image,
                artist.external_ids,
            )
        });
        let mut stats = Stats::default();
        assert!(!stats.lacks_counts(), "nothing ranked, nothing missing");
        stats.artists.push(uncounted);
        assert!(stats.lacks_counts());
        stats.tracks.push(Entry {
            streams: 3,
            ..Entry::default()
        });
        assert!(!stats.lacks_counts());
    }

    #[test]
    fn top_entries_read_from_the_apis_json() {
        let json = r#"{"items":[{"position":1,"streams":17,"playedMs":4562197,"indicator":null,
            "track":{"albums":[{"id":1,"image":"https://i/a.jpg","name":"hey boyyy"}],
            "artists":[{"id":2,"name":"Slayyyter"}],"durationMs":278694,
            "externalIds":{"spotify":["02q72hZq4Ds2pWiBrK8HZo"]},"id":3,"name":"hey boyyy"}}]}"#;
        let top: Items<Vec<TopJson<TrackJson>>> = serde_json::from_str(json).unwrap();
        let entry = entry(top.items.into_iter().next().unwrap(), |track| {
            let image = track.albums.first().and_then(|album| album.image.clone());
            (track.name, names(&track.artists), image, track.external_ids)
        });
        assert_eq!(entry.position, 1);
        assert_eq!(entry.streams, 17);
        assert_eq!(entry.played_ms, 4_562_197);
        assert_eq!(entry.subtitle, "Slayyyter");
        assert_eq!(entry.image.as_deref(), Some("https://i/a.jpg"));
        assert_eq!(entry.spotify_id.as_deref(), Some("02q72hZq4Ds2pWiBrK8HZo"));
    }
}
