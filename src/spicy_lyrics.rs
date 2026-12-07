//! Lyrics from the [Spicy Lyrics API](https://developers.spicylyrics.org):
//! community word-by-word syncs first, then Apple Music's and Spotify's,
//! whichever is the most precise for the track.
//!
//! The API needs a key (`Authorization: Bearer sl_sk_…`), from the
//! `spicy_lyrics_key` setting or the `SPICY_LYRICS_KEY` environment variable.
//! Its terms ask that the provider always shows with the lyrics, and for a
//! community sync the uploader and the maker too: [`Credit`] carries them.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::lyrics::{Credit, Line, Lyrics, Person, Word};

const API: &str = "https://api.spicylyrics.org/v1/lyrics";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
/// The longest the API's terms let an answer be kept. A day short of it,
/// so a file is never read on the day it runs out.
const MAX_CACHE_AGE: Duration = Duration::from_secs(29 * 24 * 60 * 60);

/// Whether the file at `path` was written over `age` ago. A missing file is
/// not old.
fn older_than(path: &Path, age: Duration) -> bool {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|elapsed| elapsed > age)
}

/// The key to ask with: the setting when it holds one, else the
/// environment's.
pub fn key(setting: Option<&str>) -> Option<String> {
    setting
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var("SPICY_LYRICS_KEY")
                .ok()
                .map(|key| key.trim().to_string())
                .filter(|key| !key.is_empty())
        })
}

/// The sync for the Spotify track at `uri`, cached like the other sources'
/// answers, "none" included. `None` lets the next source try.
pub async fn fetch(
    http: &reqwest::Client,
    cache_dir: &Path,
    key: &str,
    uri: &str,
) -> Option<Lyrics> {
    let id = uri.strip_prefix("spotify:track:")?;
    let path = cache_dir.join(format!("spicy-v3-{id}.json"));
    // The API's terms: nothing it sent may be kept past 30 days, so an
    // older answer is thrown away and asked for again.
    if older_than(&path, MAX_CACHE_AGE) {
        let _ = std::fs::remove_file(&path);
    }
    if let Some(cached) = crate::lyrics::cached(&path) {
        return cached;
    }
    let response = http
        .get(format!("{API}/{id}"))
        .bearer_auth(key)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await;
    let response = match response {
        Ok(response) => response,
        Err(error) => {
            log::debug!("spicy lyrics unavailable: {error}");
            return crate::lyrics::previously_found(&path);
        }
    };
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        crate::lyrics::store(&path, &None);
        return None;
    }
    if !status.is_success() {
        // A bad key, a spent limit or a busy server: say so in the log, and
        // never turn it into "no lyrics".
        let body = response.text().await.unwrap_or_default();
        log::warn!(
            "spicy lyrics answered {status}: {}",
            body.chars().take(300).collect::<String>()
        );
        return crate::lyrics::previously_found(&path);
    }
    match response.json::<Value>().await {
        Ok(json) => {
            let found = parse(&json);
            crate::lyrics::store(&path, &found);
            found
        }
        Err(error) => {
            log::warn!("spicy lyrics sent something unreadable: {error}");
            crate::lyrics::previously_found(&path)
        }
    }
}

fn ms(value: Option<&Value>) -> Option<u32> {
    let seconds = value?.as_f64()?;
    (seconds.is_finite() && seconds >= 0.0).then(|| (seconds * 1000.0).round() as u32)
}

fn text(value: Option<&Value>) -> Option<&str> {
    value?.as_str()
}

/// The pieces of one vocal group, its syllables in order.
fn syllables(group: &Value) -> Vec<Word> {
    group
        .get("Syllables")
        .and_then(Value::as_array)
        .map(|syllables| {
            syllables
                .iter()
                .filter_map(|syllable| {
                    let text = text(syllable.get("Text"))?;
                    let start_ms = ms(syllable.get("StartTime"))?;
                    let end_ms = ms(syllable.get("EndTime")).unwrap_or(start_ms);
                    Some(Word {
                        start_ms,
                        end_ms,
                        text: text.to_string(),
                        joined: syllable
                            .get("IsPartOfWord")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The line's words as one string, with spaces only between words.
fn joined_text(words: &[Word]) -> String {
    let mut out = String::new();
    for (index, word) in words.iter().enumerate() {
        out.push_str(&word.text);
        if !word.joined && index + 1 < words.len() {
            out.push(' ');
        }
    }
    out
}

/// A group's romanisation: its own when the source gives one, otherwise its
/// syllables' joined as their romanised words run.
fn romanized(group: &Value) -> Option<String> {
    if let Some(whole) = text(group.get("TransliteratedText")).filter(|t| !t.trim().is_empty()) {
        return Some(whole.trim().to_string());
    }
    let syllables = group.get("Syllables")?.as_array()?;
    let mut out = String::new();
    let mut any = false;
    for (index, syllable) in syllables.iter().enumerate() {
        let Some(piece) = text(syllable.get("TransliteratedText")) else {
            continue;
        };
        any = true;
        out.push_str(piece);
        let joined = syllable
            .get("TransliteratedIsPartOfWord")
            .or_else(|| syllable.get("IsPartOfWord"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !joined && index + 1 < syllables.len() {
            out.push(' ');
        }
    }
    (any && !out.trim().is_empty()).then(|| out.trim().to_string())
}

/// A translation the element carries, when it has a non-empty one.
fn translated(element: &Value) -> Option<String> {
    text(element.get("TranslatedText"))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// A romanisation the element carries whole, when it has a non-empty one.
fn romanized_whole(element: &Value) -> Option<String> {
    text(element.get("TransliteratedText"))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

fn person(value: Option<&Value>) -> Option<Person> {
    let value = value?;
    Some(Person {
        name: text(value.get("username"))?.to_string(),
        url: text(value.get("url")).unwrap_or_default().to_string(),
    })
}

fn credit(body: &Value) -> Credit {
    let provider = match text(body.get("source")) {
        Some("spicy_lyrics") => "Spicy Lyrics",
        Some("apple_music") => "Apple Music",
        Some("spotify") => "Spotify",
        _ => "Spicy Lyrics",
    };
    let attribution = body.get("UploadAttribution");
    Credit {
        provider: provider.to_string(),
        uploader: person(attribution.and_then(|a| a.get("Uploader"))),
        maker: person(attribution.and_then(|a| a.get("Maker"))),
    }
}

/// Reads a `GET /v1/lyrics/{id}` answer.
pub fn parse(json: &Value) -> Option<Lyrics> {
    let body = json.get("Body")?;
    let kind = text(body.get("Type"))?;
    let mut lines = Vec::new();
    match kind {
        "Syllable" => {
            for line in body.get("Content")?.as_array()? {
                let Some(lead) = line.get("Lead") else {
                    continue;
                };
                let words = syllables(lead);
                if words.is_empty() {
                    continue;
                }
                // Background vocals keep their own row, as the API sends them.
                let mut background: Vec<Word> = Vec::new();
                for group in line
                    .get("Background")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(last) = background.last_mut() {
                        last.joined = false;
                    }
                    background.extend(syllables(group));
                }
                let at_ms = ms(lead.get("StartTime")).or(Some(words[0].start_ms));
                let end_ms = ms(lead.get("EndTime"))
                    .or_else(|| words.iter().map(|word| word.end_ms).max())
                    .max(background.iter().map(|word| word.end_ms).max());
                lines.push(Line {
                    at_ms,
                    text: joined_text(&words),
                    words,
                    background,
                    end_ms,
                    romanized: romanized(lead),
                    translation: translated(lead).or_else(|| translated(line)),
                    opposite: line
                        .get("OppositeAligned")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
        }
        "Line" => {
            for line in body.get("Content")?.as_array()? {
                let Some(words) = text(line.get("Text")) else {
                    continue;
                };
                lines.push(Line {
                    at_ms: ms(line.get("StartTime")),
                    end_ms: ms(line.get("EndTime")),
                    text: words.to_string(),
                    romanized: romanized_whole(line),
                    translation: translated(line),
                    opposite: line
                        .get("OppositeAligned")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    ..Default::default()
                });
            }
        }
        "Static" => {
            for line in body.get("Lines")?.as_array()? {
                if let Some(words) = text(line.get("Text")) {
                    lines.push(Line {
                        text: words.to_string(),
                        romanized: romanized_whole(line),
                        translation: translated(line),
                        ..Default::default()
                    });
                }
            }
        }
        _ => return None,
    }
    if lines.is_empty() {
        return None;
    }
    let synced = kind != "Static" && lines.iter().all(|line| line.at_ms.is_some());
    if synced {
        lines.sort_by_key(|line| line.at_ms);
    }
    Some(Lyrics {
        lines,
        synced,
        instrumental: false,
        credit: Some(credit(body)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllable_syncs_keep_their_words_and_credit() {
        let json = serde_json::json!({
            "Body": {
                "Type": "Syllable",
                "source": "spicy_lyrics",
                "id": "x",
                "UploadAttribution": {
                    "Uploader": {"id": "1", "username": "up", "url": "https://u"},
                    "Maker": {"id": "2", "username": "mk", "url": "https://m"}
                },
                "Content": [{
                    "Type": "Vocal",
                    "OppositeAligned": true,
                    "Lead": {
                        "StartTime": 1.0,
                        "EndTime": 3.0,
                        "Syllables": [
                            {"Text": "Hel", "StartTime": 1.0, "EndTime": 1.4, "IsPartOfWord": true},
                            {"Text": "lo", "StartTime": 1.4, "EndTime": 2.0},
                            {"Text": "there", "StartTime": 2.0, "EndTime": 3.0}
                        ]
                    },
                    "Background": [{
                        "Syllables": [{"Text": "oh", "StartTime": 2.5, "EndTime": 2.9}]
                    }]
                }]
            },
            "Status": 200,
            "Type": "object"
        });
        let lyrics = parse(&json).unwrap();
        assert!(lyrics.synced);
        let line = &lyrics.lines[0];
        assert_eq!(line.at_ms, Some(1000));
        assert_eq!(line.text, "Hello there");
        assert!(line.opposite);
        assert_eq!(line.words.len(), 3);
        assert_eq!(line.background.len(), 1);
        assert_eq!(line.background[0].text, "oh");
        assert_eq!(line.words[1].sung(1700), 0.5);
        let credit = lyrics.credit.unwrap();
        assert_eq!(credit.provider, "Spicy Lyrics");
        assert_eq!(credit.uploader.unwrap().name, "up");
        assert_eq!(credit.maker.unwrap().url, "https://m");
    }

    #[test]
    fn line_and_static_syncs_read_too() {
        let line = serde_json::json!({"Body": {"Type": "Line", "source": "spotify",
            "Content": [{"Type": "Vocal", "Text": "One", "StartTime": 2.5}]}});
        let lyrics = parse(&line).unwrap();
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines[0].at_ms, Some(2500));
        assert!(lyrics.credit.as_ref().unwrap().uploader.is_none());
        let plain = serde_json::json!({"Body": {"Type": "Static", "source": "apple_music",
            "Lines": [{"Text": "A"}, {"Text": "B"}]}});
        let lyrics = parse(&plain).unwrap();
        assert!(!lyrics.synced);
        assert_eq!(lyrics.credit.unwrap().provider, "Apple Music");
    }

    #[test]
    fn romanisation_translation_and_end_times_are_kept() {
        let json = serde_json::json!({"Body": {"Type": "Syllable", "source": "apple_music",
        "Content": [{"Type": "Vocal",
            "Lead": {"StartTime": 1.0, "EndTime": 2.5, "TranslatedText": "Hello",
                "Syllables": [
                    {"Text": "こん", "StartTime": 1.0, "EndTime": 1.5, "IsPartOfWord": true,
                     "TransliteratedText": "kon", "TransliteratedIsPartOfWord": true},
                    {"Text": "にちは", "StartTime": 1.5, "EndTime": 2.5,
                     "TransliteratedText": "nichiwa"}
                ]}}]}});
        let line = &parse(&json).unwrap().lines[0];
        assert_eq!(line.romanized.as_deref(), Some("konnichiwa"));
        assert_eq!(line.translation.as_deref(), Some("Hello"));
        assert_eq!(line.end_ms, Some(2500));
        let lines = serde_json::json!({"Body": {"Type": "Line", "source": "spotify",
            "Content": [{"Type": "Vocal", "Text": "A", "StartTime": 1.0, "EndTime": 4.0,
                "TransliteratedText": "a", "TranslatedText": "Ah"}]}});
        let line = &parse(&lines).unwrap().lines[0];
        assert_eq!(line.end_ms, Some(4000));
        assert_eq!(line.romanized.as_deref(), Some("a"));
        assert_eq!(line.translation.as_deref(), Some("Ah"));
    }

    #[test]
    fn the_setting_beats_the_environment() {
        assert_eq!(key(Some(" sl_sk_a ")), Some("sl_sk_a".into()));
    }
}
