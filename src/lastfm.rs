//! Scrobbling to [Last.fm](https://www.last.fm/api).
//!
//! The person registers an API account at last.fm/api/account/create and
//! pastes its key and shared secret in Settings. Connecting asks Last.fm for
//! a token, opens its page in the browser to approve it, then trades the
//! approved token for a session key that never expires. With that key,
//! Spotifast tells Last.fm what is playing and scrobbles each song played
//! for half its length or four minutes, whichever comes first, as Last.fm
//! asks; songs of 30 seconds or less are never scrobbled.
//!
//! Every call is signed: the parameters sorted by name, joined as name and
//! value with nothing between, the shared secret appended, MD5 in hex.

use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use md5::{Digest, Md5};
use serde_json::Value;

const API: &str = "https://ws.audioscrobbler.com/2.0/";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Songs this short are never scrobbled.
pub const MIN_TRACK: Duration = Duration::from_secs(30);
/// A song is scrobbled once this much of it has played, or half of it.
pub const MAX_WAIT: Duration = Duration::from_secs(240);

/// The application's API key and secret, from Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub key: String,
    pub secret: String,
}

/// The song to report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration_ms: u32,
}

/// What the app asks the backend to do with Last.fm.
#[derive(Clone, Debug)]
pub enum Request {
    /// Ask for a token and open the page that approves it.
    Connect(App),
    /// Trade the approved token for a session.
    Finish { app: App, token: String },
    NowPlaying {
        app: App,
        session: String,
        track: Track,
    },
    Scrobble {
        app: App,
        session: String,
        track: Track,
        /// When the song started, in Unix seconds.
        started: i64,
    },
}

/// What the backend tells the app.
#[derive(Clone, Debug)]
pub enum Answer {
    /// Approve `token` at `url`, then finish connecting.
    Approve {
        token: String,
        url: String,
    },
    /// Connected as `user` with `session`.
    Connected {
        user: String,
        session: String,
    },
    Failed(String),
}

/// Whether a song `duration` long, played for `listened`, scrobbles.
pub fn scrobbles(duration: Duration, listened: Duration) -> bool {
    duration > MIN_TRACK && listened >= (duration / 2).min(MAX_WAIT)
}

/// The signature for `params`.
pub fn sign(params: &BTreeMap<&str, String>, secret: &str) -> String {
    let mut hasher = Md5::new();
    for (name, value) in params {
        hasher.update(name.as_bytes());
        hasher.update(value.as_bytes());
    }
    hasher.update(secret.as_bytes());
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Calls `method` with `params`, signed, and returns Last.fm's JSON answer.
async fn call(
    http: &reqwest::Client,
    app: &App,
    method: &str,
    mut params: BTreeMap<&str, String>,
    post: bool,
) -> Result<Value> {
    params.insert("method", method.to_string());
    params.insert("api_key", app.key.clone());
    let signature = sign(&params, &app.secret);
    params.insert("api_sig", signature);
    params.insert("format", "json".to_string());
    let request = if post {
        http.post(API).form(&params)
    } else {
        http.get(API).query(&params)
    };
    let response = request
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .with_context(|| format!("Last.fm did not answer {method}"))?;
    let json: Value = response
        .json()
        .await
        .with_context(|| format!("Last.fm sent something unreadable for {method}"))?;
    if let Some(code) = json.get("error") {
        let message = json
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        bail!("Last.fm refused {method} ({code}): {message}");
    }
    Ok(json)
}

fn track_params(track: &Track) -> BTreeMap<&'static str, String> {
    let mut params = BTreeMap::new();
    params.insert("artist", track.artist.clone());
    params.insert("track", track.title.clone());
    if !track.album.is_empty() {
        params.insert("album", track.album.clone());
    }
    if track.duration_ms > 0 {
        params.insert("duration", (track.duration_ms / 1000).to_string());
    }
    params
}

/// Carries out `request`, answering only what the app needs to hear.
pub async fn run(http: &reqwest::Client, request: Request) -> Option<Answer> {
    let result = match request {
        Request::Connect(app) => call(http, &app, "auth.getToken", BTreeMap::new(), false)
            .await
            .and_then(|json| {
                let token = json
                    .get("token")
                    .and_then(Value::as_str)
                    .context("Last.fm sent no token")?
                    .to_string();
                let url = format!(
                    "https://www.last.fm/api/auth/?api_key={}&token={token}",
                    app.key
                );
                Ok(Some(Answer::Approve { token, url }))
            }),
        Request::Finish { app, token } => {
            let mut params = BTreeMap::new();
            params.insert("token", token);
            call(http, &app, "auth.getSession", params, false)
                .await
                .and_then(|json| {
                    let session = json.get("session").context("Last.fm sent no session")?;
                    let user = session
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let key = session
                        .get("key")
                        .and_then(Value::as_str)
                        .context("Last.fm sent no session key")?
                        .to_string();
                    Ok(Some(Answer::Connected { user, session: key }))
                })
        }
        Request::NowPlaying {
            app,
            session,
            track,
        } => {
            let mut params = track_params(&track);
            params.insert("sk", session);
            call(http, &app, "track.updateNowPlaying", params, true)
                .await
                .map(|_| None)
        }
        Request::Scrobble {
            app,
            session,
            track,
            started,
        } => {
            let mut params = track_params(&track);
            params.insert("timestamp", started.to_string());
            params.insert("sk", session);
            call(http, &app, "track.scrobble", params, true)
                .await
                .map(|_| None)
        }
    };
    match result {
        Ok(answer) => answer,
        // Never log the parameters: they hold the session key.
        Err(error) => {
            log::warn!("{error:#}");
            Some(Answer::Failed(format!("{error:#}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_follows_last_fms_recipe() {
        let mut params = BTreeMap::new();
        params.insert("method", "auth.getSession".to_string());
        params.insert("api_key", "xxxxxxxxxx".to_string());
        params.insert("token", "yyyyyy".to_string());
        // md5("api_keyxxxxxxxxxxmethodauth.getSessiontokenyyyyyyilovecher")
        assert_eq!(sign(&params, "ilovecher"), {
            let mut hasher = Md5::new();
            hasher.update(b"api_keyxxxxxxxxxxmethodauth.getSessiontokenyyyyyyilovecher");
            hex(&hasher.finalize())
        });
        assert_eq!(sign(&params, "ilovecher").len(), 32);
    }

    #[test]
    fn songs_scrobble_after_half_or_four_minutes() {
        let secs = Duration::from_secs;
        assert!(!scrobbles(secs(30), secs(30)), "30 seconds is too short");
        assert!(!scrobbles(secs(200), secs(99)));
        assert!(scrobbles(secs(200), secs(100)));
        assert!(!scrobbles(secs(600), secs(239)));
        assert!(scrobbles(secs(600), secs(240)), "four minutes is enough");
    }
}
