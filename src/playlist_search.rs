//! Playlist search over the playback session, as Spotify's own apps search.
//!
//! The Web API leaves Spotify's algorithmic playlists, such as an account's
//! "Downtempo Mix", out of search results. The private Pathfinder query
//! behind Spotify's search page has them. It can change without notice, so
//! the caller falls back to the Web API.

use librespot_core::Session;

use crate::api::models::{Page, Playlist};
use crate::api::{ApiClient, ApiError};

const QUERY_HASH: &str = "fc3a690182167dbad20ac7a03f842b97be4e9737710600874cb903f30112ad58";
pub const PAGE_SIZE: u32 = 20;

/// One page of playlists matching `term`, in Spotify's order.
pub async fn page(
    session: &Session,
    web: &ApiClient,
    term: &str,
    offset: u32,
) -> Result<Page<Playlist>, ApiError> {
    let unauthorized =
        |_| ApiError::Network("Couldn't authorize the playback session for search.".into());
    let login = session.login5().auth_token().await.map_err(unauthorized)?;
    let client_token = session
        .spclient()
        .client_token()
        .await
        .map_err(unauthorized)?;
    let body = web
        .partner_request(&login.access_token, &client_token, &query(term, offset))
        .await?;
    parse(&body, offset)
}

fn query(term: &str, offset: u32) -> serde_json::Value {
    serde_json::json!({
        "operationName": "searchPlaylists",
        "variables": {
            "searchTerm": term,
            "offset": offset,
            "limit": PAGE_SIZE,
            "numberOfTopResults": PAGE_SIZE,
            "includeAudiobooks": false,
            "includeAuthors": false,
            "includePreReleases": false
        },
        "extensions": {"persistedQuery": {"version": 1, "sha256Hash": QUERY_HASH}}
    })
}

/// Reads the playlists out of a search answer. An answer of another shape is
/// an error rather than "nothing found", so that the Web API is asked.
fn parse(body: &serde_json::Value, offset: u32) -> Result<Page<Playlist>, ApiError> {
    let changed = || ApiError::Decode("Spotify's playlist search answered in a new form.".into());
    let found = body
        .pointer("/data/searchV2/playlists")
        .ok_or_else(changed)?;
    let cards = found
        .get("items")
        .and_then(|items| items.as_array())
        .ok_or_else(changed)?;
    let items: Vec<Playlist> = cards
        .iter()
        .filter_map(|card| card.get("data").or_else(|| card.pointer("/item/data")))
        .filter_map(crate::made_for_you::playlist_card)
        .collect();
    if items.is_empty() && !cards.is_empty() {
        return Err(changed());
    }
    let total = found
        .get("totalCount")
        .and_then(|total| total.as_u64())
        .and_then(|total| u32::try_from(total).ok())
        .unwrap_or(0);
    // Counted in cards, not playlists: a skipped card still takes a place.
    let read = offset.saturating_add(cards.len() as u32);
    Ok(Page {
        items,
        total,
        limit: PAGE_SIZE,
        offset,
        next: (!cards.is_empty() && read < total).then(String::new),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn card(id: &str, name: &str) -> serde_json::Value {
        json!({"data": {
            "__typename": "Playlist",
            "uri": format!("spotify:playlist:{id}"),
            "name": name,
            "images": {"items": [{"sources": [{"url": "https://i.scdn.co/image/a"}]}]},
            "ownerV2": {"data": {"name": "Spotify", "uri": "spotify:user:spotify"}}
        }})
    }

    fn answer(items: serde_json::Value, total: u32) -> serde_json::Value {
        json!({"data": {"searchV2": {"playlists": {"items": items, "totalCount": total}}}})
    }

    #[test]
    fn a_personal_mix_is_found_and_paging_counts_skipped_cards() {
        let body = answer(
            json!([card("37i9dQZF1EIetaOvb0yaXt", "Downtempo Mix"), {"data": {"__typename": "NotFound"}}]),
            40,
        );
        let page = parse(&body, 0).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].name, "Downtempo Mix");
        assert_eq!(page.items[0].owner.id.as_deref(), Some("spotify"));
        assert_eq!(page.next_offset(), Some(PAGE_SIZE));
        assert_eq!(parse(&body, 38).unwrap().next_offset(), None);
    }

    #[test]
    fn nothing_found_differs_from_an_unreadable_answer() {
        assert!(parse(&answer(json!([]), 0), 0).unwrap().items.is_empty());
        assert!(
            parse(
                &json!({"errors": [{"message": "PersistedQueryNotFound"}]}),
                0
            )
            .is_err()
        );
        assert!(parse(&answer(json!([{"data": {"__typename": "New"}}]), 1), 0).is_err());
    }
}
