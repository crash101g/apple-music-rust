//! Which songs and albums of the catalog are in the account's library, and
//! under which id: the web player deletes them by that one.

use reqwest::Method;
use serde_json::Value;

use crate::{AppleClient, AppleError, Result};

/// The prefix and the type of the library ids of `songs` or `albums`.
fn library_form(kind: &str) -> (&'static str, &'static str) {
    if kind == "albums" {
        ("l.", "library-albums")
    } else {
        ("i.", "library-songs")
    }
}

/// The library id in the catalog's answer about `id`. `None` when it says that
/// there is none, an error when it leaves any doubt.
fn library_id(body: &Value, kind: &str, id: &str) -> Result<Option<String>> {
    let (prefix, library_kind) = library_form(kind);
    let unclear = || AppleError::LibraryItemUnclear(id.to_string());
    let [resource] = body["data"].as_array().map_or(&[][..], Vec::as_slice) else {
        return Err(unclear());
    };
    if resource["id"].as_str() != Some(id) {
        return Err(unclear());
    }
    match resource["relationships"]["library"]["data"].as_array() {
        Some(items) => match items.as_slice() {
            [] => Ok(None),
            [item] if item["type"].as_str() == Some(library_kind) => item["id"]
                .as_str()
                .filter(|found| found.starts_with(prefix))
                .map(|found| Some(found.to_string()))
                .ok_or_else(unclear),
            _ => Err(unclear()),
        },
        None => Err(unclear()),
    }
}

impl AppleClient {
    /// The id that a song (`kind` is `songs`) or an album (`albums`) has in the
    /// account's library, `None` if it is not there. Always asked to Apple: the
    /// ids seen in playlists may belong to songs outside the library.
    pub async fn library_item(&self, kind: &str, id: &str) -> Result<Option<String>> {
        if id.starts_with(library_form(kind).0) {
            return Ok(Some(id.to_string()));
        }
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(AppleError::LibraryItemUnclear(id.to_string()));
        }
        let storefront = &self.config().storefront.0;
        let body: Value = self
            .request(
                Method::GET,
                &format!("/v1/catalog/{storefront}/{kind}/{id}"),
                &[("include", "library".to_string())],
                true,
                None,
            )
            .await?;
        library_id(&body, kind, id)
    }

    /// Removes an album, with the songs of it that are there, from the account's
    /// library. `id` is the one it has in the library, `l.…`.
    pub async fn delete_library_album(&self, id: &str) -> Result<()> {
        let _: Value = self
            .request(
                Method::DELETE,
                &format!("/v1/me/library/albums/{id}"),
                &[],
                true,
                None,
            )
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer(id: &str, library: Value) -> Value {
        json!({"data": [{"id": id, "relationships": {"library": {"data": library}}}]})
    }

    #[test]
    fn the_library_id_is_taken_only_when_it_is_certain() {
        let song = json!({"id": "i.own", "type": "library-songs"});
        let read = |body: &Value| library_id(body, "songs", "42");
        assert_eq!(
            read(&answer("42", json!([song]))).unwrap().as_deref(),
            Some("i.own")
        );
        assert_eq!(read(&answer("42", json!([]))).unwrap(), None);
        for doubtful in [
            Value::Null,
            json!({"data": []}),
            json!({"data": [{"id": "42"}]}),
            answer("43", json!([song])),
            answer(
                "42",
                json!([song, {"id": "i.two", "type": "library-songs"}]),
            ),
            answer("42", json!([{"id": "l.own", "type": "library-albums"}])),
            answer("42", json!([{"id": "42", "type": "library-songs"}])),
        ] {
            assert!(read(&doubtful).is_err(), "{doubtful}");
        }
        let album = json!([{"id": "l.own", "type": "library-albums"}]);
        let found = library_id(&answer("7", album), "albums", "7").unwrap();
        assert_eq!(found.as_deref(), Some("l.own"));
    }
}
