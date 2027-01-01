//! The search page of Apple Music: top results, then one section per type in
//! the order Apple chose, typing suggestions and the category tiles.

use am_core::{Artwork, Track};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::client::AppleClient;
use crate::error::Result;
use crate::model::{ArtworkUrl, SongResource};

const TYPES: &str = "artists,albums,songs,playlists,stations,music-videos";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Artist,
    Song,
    Album,
    Playlist,
    Station,
    Video,
    /// A tile of the landing page: an Apple curator.
    Category,
}

/// One entry of a result list, whatever its type.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub artwork: Option<Artwork>,
    /// Page on music.apple.com.
    pub url: Option<String>,
    pub explicit: bool,
    /// Present for songs, ready to be played.
    pub track: Option<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    Top,
    Artists,
    Songs,
    Albums,
    Playlists,
    Stations,
    Videos,
}

impl SectionKind {
    fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "topResults" => Self::Top,
            "artists" => Self::Artists,
            "songs" => Self::Songs,
            "albums" => Self::Albums,
            "playlists" => Self::Playlists,
            "stations" => Self::Stations,
            "music-videos" => Self::Videos,
            _ => return None,
        })
    }

    /// Heading used by Apple Music in Italian.
    pub fn title(self) -> &'static str {
        match self {
            Self::Top => "Top Results",
            Self::Artists => "Artists",
            Self::Songs => "Songs",
            Self::Albums => "Albums",
            Self::Playlists => "Playlist",
            Self::Stations => "Stations",
            Self::Videos => "Music videos",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub kind: SectionKind,
    pub items: Vec<Item>,
}

/// What Apple proposes while a term is being typed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Suggestions {
    /// Shown text and the term to search for.
    pub terms: Vec<(String, String)>,
    pub items: Vec<Item>,
}

impl AppleClient {
    pub async fn search_page(&self, term: &str) -> Result<Vec<Section>> {
        let (sf, language) = self.locale();
        let body = self
            .get_value(
                &format!("/v1/catalog/{sf}/search"),
                &[
                    ("term", term.to_string()),
                    ("types", TYPES.to_string()),
                    ("with", "topResults".to_string()),
                    ("limit", "25".to_string()),
                    ("l", language),
                ],
            )
            .await?;
        Ok(parse_page(&body))
    }

    /// Only the playlists. Among the other types Apple leaves most of them
    /// out, or all of them for the name of a song.
    pub async fn search_playlists(&self, term: &str) -> Result<Vec<Item>> {
        let (sf, language) = self.locale();
        let body = self
            .get_value(
                &format!("/v1/catalog/{sf}/search"),
                &[
                    ("term", term.to_string()),
                    ("types", "playlists".to_string()),
                    ("limit", "25".to_string()),
                    ("l", language),
                ],
            )
            .await?;
        Ok(items(&body["results"]["playlists"]["data"]))
    }

    pub async fn search_suggestions(&self, term: &str) -> Result<Suggestions> {
        let (sf, language) = self.locale();
        let body = self
            .get_value(
                &format!("/v1/catalog/{sf}/search/suggestions"),
                &[
                    ("term", term.to_string()),
                    ("kinds", "terms,topResults".to_string()),
                    ("types", TYPES.to_string()),
                    ("limit[results:terms]", "5".to_string()),
                    ("limit[results:topResults]", "5".to_string()),
                    ("l", language),
                ],
            )
            .await?;
        Ok(parse_suggestions(&body))
    }

    /// The "browse categories" tiles of the empty search page.
    pub async fn search_categories(&self) -> Result<Vec<Item>> {
        let (sf, language) = self.locale();
        let body = self
            .get_value(
                &format!("/v1/recommendations/{sf}"),
                &[
                    ("name", "search-landing".to_string()),
                    ("platform", "web".to_string()),
                    ("l", language),
                ],
            )
            .await?;
        Ok(parse_categories(&body))
    }

    /// The playlists behind one category tile.
    pub async fn category_playlists(&self, id: &str) -> Result<Vec<Item>> {
        let (sf, language) = self.locale();
        let body = self
            .get_value(
                &format!("/v1/catalog/{sf}/apple-curators/{id}"),
                &[("include", "playlists".to_string()), ("l", language)],
            )
            .await?;
        Ok(items(
            &body["data"][0]["relationships"]["playlists"]["data"],
        ))
    }

    async fn get_value(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        self.request(Method::GET, path, query, false, None).await
    }
}

/// Adds `found` after the playlists the page already has. Without any, they
/// come last: Apple did not think of them for this term.
pub fn add_playlists(page: &mut Vec<Section>, mut found: Vec<Item>) {
    let kind = SectionKind::Playlists;
    match page.iter_mut().find(|section| section.kind == kind) {
        Some(section) => {
            found.retain(|item| section.items.iter().all(|shown| shown.id != item.id));
            section.items.extend(found);
        }
        None if found.is_empty() => {}
        None => page.push(Section { kind, items: found }),
    }
}

fn parse_page(body: &Value) -> Vec<Section> {
    let order = &body["meta"]["results"]["order"];
    let mut page: Vec<Section> = order
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|key| {
            let kind = SectionKind::from_key(key)?;
            let items = items(&body["results"][key]["data"]);
            (!items.is_empty()).then_some(Section { kind, items })
        })
        .collect();
    // For a broad term Apple puts them after the other sections.
    page.sort_by_key(|section| section.kind != SectionKind::Top);
    page
}

fn parse_suggestions(body: &Value) -> Suggestions {
    let mut out = Suggestions::default();
    for entry in body["results"]["suggestions"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if entry["kind"] == "terms" {
            if let Some(shown) = entry["displayTerm"].as_str() {
                let term = entry["searchTerm"].as_str().unwrap_or(shown);
                out.terms.push((shown.to_string(), term.to_string()));
            }
        } else if let Some(item) = item(&entry["content"]) {
            out.items.push(item);
        }
    }
    out
}

/// The landing page splits the tiles over several shelves; the web shows them
/// as one grid, without the "Apple Music" in front of each name.
fn parse_categories(body: &Value) -> Vec<Item> {
    body["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|shelf| items(&shelf["relationships"]["contents"]["data"]))
        .filter(|item| item.kind == Kind::Category)
        .map(|mut item| {
            if let Some(short) = item.title.strip_prefix("Apple Music ") {
                item.title = short.to_string();
            }
            item
        })
        .collect()
}

fn items(list: &Value) -> Vec<Item> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(item)
        .collect()
}

fn typed<T: DeserializeOwned>(value: &Value) -> Option<T> {
    T::deserialize(value).ok()
}

pub(crate) fn item(resource: &Value) -> Option<Item> {
    let kind = match resource["type"].as_str()? {
        "artists" => Kind::Artist,
        "songs" => Kind::Song,
        "albums" => Kind::Album,
        "playlists" => Kind::Playlist,
        "stations" => Kind::Station,
        "music-videos" => Kind::Video,
        "apple-curators" => Kind::Category,
        _ => return None,
    };
    let attributes = &resource["attributes"];
    let text = |key: &str| attributes[key].as_str().unwrap_or_default().to_string();
    let subtitle = match kind {
        Kind::Playlist => text("curatorName"),
        Kind::Artist => attributes["genreNames"][0]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        Kind::Station => "Station".to_string(),
        _ => text("artistName"),
    };
    let artwork = typed::<ArtworkUrl>(&attributes["artwork"])
        .filter(|art| !art.url.is_empty())
        .map(|art| art.to_artwork());
    Some(Item {
        kind,
        id: resource["id"].as_str()?.to_string(),
        title: text("name"),
        subtitle,
        artwork,
        url: attributes["url"].as_str().map(str::to_string),
        explicit: attributes["contentRating"] == "explicit",
        track: (kind == Kind::Song)
            .then(|| typed::<SongResource>(resource).map(|song| song.to_track()))
            .flatten(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_keeps_apple_order_and_mixes_types_in_top_results() {
        let body = serde_json::json!({
            "meta": {"results": {"order": ["topResults", "songs", "albums"]}},
            "results": {
                "albums": {"data": []},
                "songs": {"data": [{"id": "1", "type": "songs", "attributes":
                    {"name": "A", "artistName": "B", "contentRating": "explicit"}}]},
                "topResults": {"data": [
                    {"id": "2", "type": "artists", "attributes":
                        {"name": "C", "genreNames": ["Pop"]}},
                    {"id": "3", "type": "curators", "attributes": {"name": "skipped"}}
                ]}
            }
        });
        let page = parse_page(&body);
        let kinds: Vec<_> = page.iter().map(|section| section.kind).collect();
        assert_eq!(kinds, [SectionKind::Top, SectionKind::Songs]);
        assert_eq!(page[0].items.len(), 1);
        assert_eq!(page[0].items[0].subtitle, "Pop");
        assert!(page[1].items[0].explicit && page[1].items[0].track.is_some());
    }

    #[test]
    fn top_results_come_first_wherever_apple_puts_them() {
        let list = |id: &str| {
            serde_json::json!({"data": [
                {"id": id, "type": "playlists", "attributes": {"name": "A"}}
            ]})
        };
        let body = serde_json::json!({
            "meta": {"results": {"order": ["playlists", "albums", "topResults"]}},
            "results": {"playlists": list("1"), "albums": list("2"), "topResults": list("3")}
        });
        let page = parse_page(&body);
        let kinds: Vec<_> = page.iter().map(|section| section.kind).collect();
        assert_eq!(
            kinds,
            [
                SectionKind::Top,
                SectionKind::Playlists,
                SectionKind::Albums
            ]
        );
    }

    #[test]
    fn playlists_left_out_of_the_page_are_added_once() {
        let list = |id: &str| {
            let list = serde_json::json!({"id": id, "type": "playlists", "attributes": {}});
            item(&list).expect("playlist")
        };
        let ids = |section: &Section| -> Vec<String> {
            section.items.iter().map(|item| item.id.clone()).collect()
        };
        let section = |kind, id: &str| Section {
            kind,
            items: vec![list(id)],
        };
        let mut page = vec![
            section(SectionKind::Playlists, "pl.1"),
            section(SectionKind::Songs, "9"),
        ];
        add_playlists(&mut page, vec![list("pl.2"), list("pl.1")]);
        assert_eq!(page.len(), 2);
        assert_eq!(ids(&page[0]), ["pl.1", "pl.2"]);

        let mut page = vec![section(SectionKind::Songs, "9")];
        add_playlists(&mut page, Vec::new());
        assert_eq!(page.len(), 1);
        add_playlists(&mut page, vec![list("pl.1")]);
        assert_eq!(page[1].kind, SectionKind::Playlists);
    }

    #[test]
    fn suggestions_split_terms_from_results() {
        let body = serde_json::json!({"results": {"suggestions": [
            {"kind": "terms", "displayTerm": "abc", "searchTerm": "abcd"},
            {"kind": "topResults", "content":
                {"id": "9", "type": "albums", "attributes": {"name": "Z"}}}
        ]}});
        let suggestions = parse_suggestions(&body);
        assert_eq!(suggestions.terms, [("abc".into(), "abcd".into())]);
        assert_eq!(suggestions.items[0].kind, Kind::Album);
    }

    /// Every search call against the real service.
    #[tokio::test]
    #[ignore = "needs AM_SESSION and the network"]
    async fn live_search_page() {
        let path = std::env::var("AM_SESSION").expect("AM_SESSION");
        let session = crate::SessionStore::new(path).load().expect("session");
        let client = AppleClient::new(Default::default()).expect("client");
        client.set_credentials(session.credentials());
        client.sign_in().await.expect("sign in");
        for section in client.search_page("taylor").await.expect("page") {
            let art = section.items.iter().filter(|i| i.artwork.is_some()).count();
            println!(
                "{:?}: {} items, {art} with art",
                section.kind,
                section.items.len()
            );
        }
        let suggestions = client
            .search_suggestions("tayl")
            .await
            .expect("suggestions");
        println!(
            "terms {} items {}",
            suggestions.terms.len(),
            suggestions.items.len()
        );
        let categories = client.search_categories().await.expect("categories");
        let art = categories.iter().filter(|i| i.artwork.is_some()).count();
        println!("categories {} with art {art}", categories.len());
        for category in categories.iter().take(4) {
            let found = client
                .category_playlists(&category.id)
                .await
                .expect("category");
            println!("{}: {} playlists", category.title, found.len());
        }
    }
}
