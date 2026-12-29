//! Imports Steam Workshop Collections by URL or numeric ID using Steam's
//! public `ISteamRemoteStorage` web API and converts them into a [`Preset`].

use std::{io::Read, time::Duration};

use serde::Deserialize;

use crate::preset::{Preset, PresetMod};

const COLLECTION_API: &str =
    "https://api.steampowered.com/ISteamRemoteStorage/GetCollectionDetails/v1/";
const PUBLISHED_API: &str =
    "https://api.steampowered.com/ISteamRemoteStorage/GetPublishedFileDetails/v1/";
const ARMA3_APP_ID: u32 = 107_410;
const MAX_ITEMS: usize = 500;
const MAX_API_BYTES: u64 = 4 * 1024 * 1024;

/// Extracts a numeric Steam Workshop Collection ID from either a bare ID
/// (`123456789`) or a Steam Workshop URL (`...?id=123456789`).
pub fn parse_collection_id(input: &str) -> Result<u64, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter a Steam Workshop Collection URL or numeric ID".into());
    }
    if let Ok(id) = trimmed.parse::<u64>()
        && id > 0
    {
        return Ok(id);
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| "Enter a valid Steam Workshop Collection URL or numeric ID".to_owned())?;
    for (key, value) in parsed.query_pairs() {
        if key.eq_ignore_ascii_case("id")
            && let Ok(id) = value.parse::<u64>()
            && id > 0
        {
            return Ok(id);
        }
    }
    Err("Could not find a Workshop ID (`?id=...`) in that URL".into())
}

#[derive(Deserialize)]
struct CollectionEnvelope {
    response: CollectionResponse,
}

#[derive(Deserialize)]
struct CollectionResponse {
    #[serde(default)]
    collectiondetails: Vec<CollectionDetails>,
}

#[derive(Deserialize)]
struct CollectionDetails {
    #[serde(default)]
    children: Vec<CollectionChild>,
}

#[derive(Deserialize)]
struct CollectionChild {
    publishedfileid: String,
    #[serde(default)]
    filetype: u32,
}

#[derive(Deserialize)]
struct PublishedEnvelope {
    response: PublishedResponse,
}

#[derive(Deserialize)]
struct PublishedResponse {
    #[serde(default)]
    publishedfiledetails: Vec<PublishedFile>,
}

#[derive(Deserialize)]
struct PublishedFile {
    publishedfileid: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    consumer_app_id: Option<u32>,
}

/// Fetches a Steam Workshop Collection and resolves its mod titles into a [`Preset`].
pub fn fetch(input: &str) -> Result<Preset, String> {
    let collection_id = parse_collection_id(input)?;
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("Stepoff/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|error| error.to_string())?;

    let col_resp = client
        .post(COLLECTION_API)
        .form(&[
            ("collectioncount", "1".to_owned()),
            ("publishedfileids[0]", collection_id.to_string()),
        ])
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("Could not query Steam Workshop: {}", error.without_url()))?;
    let col_body: CollectionEnvelope = read_json(col_resp, "Steam collection")?;

    let child_ids: Vec<u64> = col_body
        .response
        .collectiondetails
        .into_iter()
        .flat_map(|c| c.children)
        .filter(|child| child.filetype == 0)
        .filter_map(|child| child.publishedfileid.parse::<u64>().ok())
        .take(MAX_ITEMS)
        .collect();

    if child_ids.is_empty() {
        return Err("That Workshop collection is empty, private, or does not exist".into());
    }

    // Fetch collection title + all item titles in one batch call.
    let mut query_ids = Vec::with_capacity(child_ids.len() + 1);
    query_ids.push(collection_id);
    query_ids.extend_from_slice(&child_ids);
    let mut form: Vec<(String, String)> = Vec::with_capacity(query_ids.len() + 1);
    form.push(("itemcount".into(), query_ids.len().to_string()));
    for (idx, id) in query_ids.iter().enumerate() {
        form.push((format!("publishedfileids[{idx}]"), id.to_string()));
    }

    let details_resp = client
        .post(PUBLISHED_API)
        .form(&form)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("Could not resolve mod details: {}", error.without_url()))?;
    let details: PublishedEnvelope = read_json(details_resp, "Steam file details")?;

    let mut titles = std::collections::HashMap::new();
    let mut app_ids = std::collections::HashMap::new();
    for item in details.response.publishedfiledetails {
        if let Ok(id) = item.publishedfileid.parse::<u64>() {
            if !item.title.trim().is_empty() {
                titles.insert(id, item.title.trim().to_owned());
            }
            if let Some(app_id) = item.consumer_app_id {
                app_ids.insert(id, app_id);
            }
        }
    }

    let name = titles
        .get(&collection_id)
        .cloned()
        .unwrap_or_else(|| format!("Workshop Collection {collection_id}"));
    let mods = child_ids
        .into_iter()
        .filter(|id| app_ids.get(id).is_none_or(|app| *app == ARMA3_APP_ID))
        .map(|id| PresetMod {
            name: titles
                .get(&id)
                .cloned()
                .unwrap_or_else(|| format!("Workshop Mod {id}")),
            folder: None,
            workshop_id: Some(id),
        })
        .collect::<Vec<_>>();

    if mods.is_empty() {
        return Err("No Arma 3 mods were found in that Workshop collection".into());
    }
    Ok(Preset {
        name,
        mods,
        dlcs: Vec::new(),
    })
}

fn read_json<T: serde::de::DeserializeOwned>(
    response: reqwest::blocking::Response,
    label: &str,
) -> Result<T, String> {
    let mut bytes = Vec::new();
    response
        .take(MAX_API_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read {label} response: {error}"))?;
    if bytes.len() as u64 > MAX_API_BYTES {
        return Err(format!("{label} response is larger than expected"));
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("Unexpected {label} response: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_collection_ids_from_urls_and_numbers() {
        assert_eq!(parse_collection_id("123456789").unwrap(), 123_456_789);
        assert_eq!(
            parse_collection_id(
                "https://steamcommunity.com/sharedfiles/filedetails/?id=450814997&searchtext=cba"
            )
            .unwrap(),
            450_814_997
        );
        assert!(parse_collection_id("").is_err());
        assert!(parse_collection_id("https://steamcommunity.com/app/107410").is_err());
    }
}
