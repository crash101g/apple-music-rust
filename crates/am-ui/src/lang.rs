//! The language of the interface. Texts are written in English in the code, and
//! `translations.txt` holds them in the other languages of the sign-in screen.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// One text per paragraph: the English one, then a line for each language as
/// `tag text`. A text without a language is shown in English.
const FILE: &str = include_str!("translations.txt");

/// Tags other than the source language, in the order of a row.
const TAGS: [&str; 13] = [
    "it",
    "zh-Hans-CN",
    "zh-Hant-TW",
    "ja",
    "es-ES",
    "fr-FR",
    "de-DE",
    "ru",
    "pt-BR",
    "ko",
    "en-US",
    "tr-TR",
    "ar",
];
/// The language of the texts in the code.
pub(crate) const DEFAULT: &str = "en-GB";
const ENGLISH: usize = usize::MAX;

type Table = HashMap<&'static str, [Option<&'static str>; TAGS.len()]>;

static CURRENT: AtomicUsize = AtomicUsize::new(ENGLISH);

/// Keep the existing British English fallback unless the system explicitly
/// requests US English. This never depends on the Apple Music storefront.
fn english_for(locale: &str) -> &'static str {
    let mut parts = locale.split(['-', '_', '.']);
    match (parts.next(), parts.next()) {
        (Some(lang), Some(region))
            if lang.eq_ignore_ascii_case("en") && region.eq_ignore_ascii_case("US") =>
        {
            "en-US"
        }
        _ => DEFAULT,
    }
}

pub(crate) fn selected(saved: Option<&str>) -> &str {
    static SYSTEM: OnceLock<&str> = OnceLock::new();
    saved.unwrap_or_else(|| {
        *SYSTEM.get_or_init(|| english_for(&sys_locale::get_locale().unwrap_or_default()))
    })
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Table::new();
        let mut row: Option<&mut [Option<&'static str>; TAGS.len()]> = None;
        for line in FILE.lines() {
            if line.is_empty() {
                row = None;
            } else if let Some(row) = row.as_deref_mut() {
                let Some((tag, text)) = line.split_once(' ') else {
                    continue;
                };
                if let Some(at) = TAGS.iter().position(|known| known.starts_with(tag)) {
                    row[at] = Some(text);
                }
            } else {
                row = Some(table.entry(line).or_default());
            }
        }
        table
    })
}

/// Shows the interface in the language with this `tag`, English if unknown.
pub(crate) fn set(tag: &str) {
    let language = TAGS.iter().position(|known| *known == tag);
    CURRENT.store(language.unwrap_or(ENGLISH), Ordering::Relaxed);
}

/// The English `text` in the language chosen by the user. What follows a `|`
/// is never shown: it tells apart words that are the same only in English.
pub(crate) fn tr(text: &'static str) -> &'static str {
    translated(text, current())
}

/// Identifies the language of cached, already translated text.
pub(crate) fn current() -> usize {
    #[cfg(test)]
    if let Some(language) = tests::LANGUAGE.get() {
        return language;
    }
    CURRENT.load(Ordering::Relaxed)
}

fn arabic() -> bool {
    TAGS.get(current()) == Some(&"ar")
}

/// Settings searches accept both keyboard variants of Turkish i, including
/// English help-page terms. Other languages retain their existing case folding.
pub(crate) fn search_fold(text: &str) -> String {
    if TAGS.get(current()) == Some(&"tr-TR") {
        text.chars()
            .flat_map(|c| match c {
                'I' | 'İ' | 'ı' => 'i'.to_lowercase(),
                _ => c.to_lowercase(),
            })
            .collect()
    } else {
        text.to_lowercase()
    }
}

/// [`tr`] for a text that comes from elsewhere, unchanged if it is not known.
pub(crate) fn known(text: String) -> String {
    let found = table().get_key_value(text.as_str());
    found.map_or(text, |(english, _)| tr(english).to_string())
}

fn translated(text: &'static str, language: usize) -> &'static str {
    let english = text.split('|').next().unwrap_or(text);
    if language == ENGLISH {
        return english;
    }
    let row = table().get(text);
    row.and_then(|row| row[language]).unwrap_or(english)
}

/// [`tr`], with `{0}`, `{1}`… replaced by `values`.
pub(crate) fn fill(text: &'static str, values: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut rest = tr(text);
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let place = after.split_once('}').and_then(|(index, after)| {
            let value = values.get(index.parse::<usize>().ok()?)?;
            Some((value, after))
        });
        match place {
            Some((value, after)) => {
                let value = value.to_string();
                let counted = arabic().then(|| crate::arabic::counted(&out, &value, after));
                let (value, after) = counted.flatten().unwrap_or((value, after));
                out.push_str(&value);
                rest = after;
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out + rest
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::Path;

    const ITALIAN: usize = 0;

    thread_local! {
        /// Language of this test alone, while the others run in English.
        pub(crate) static LANGUAGE: Cell<Option<usize>> = const { Cell::new(None) };
    }

    pub(crate) fn only_here(tag: &str) {
        let language = TAGS.iter().position(|known| *known == tag);
        LANGUAGE.set(Some(language.unwrap_or(ENGLISH)));
    }

    /// Every text given to `tr` or `fill` in the file.
    fn texts(source: &str) -> Vec<String> {
        let mut found = Vec::new();
        for call in ["tr(", "fill("] {
            for (at, _) in source.match_indices(call) {
                let name = source[..at].chars().next_back();
                let rest = source[at + call.len()..].trim_start();
                let Some(rest) = rest.strip_prefix('"') else {
                    continue;
                };
                if name.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let mut text = String::new();
                let mut chars = rest.chars().peekable();
                while let Some(c) = chars.next().filter(|c| *c != '"') {
                    if c != '\\' {
                        text.push(c);
                    } else if chars
                        .next_if(|next| *next == '\n' || *next == '\r')
                        .is_some()
                    {
                        while chars.next_if(|next| next.is_whitespace()).is_some() {}
                    } else {
                        text.extend(chars.next());
                    }
                }
                found.push(text);
            }
        }
        found
    }

    fn missing(folder: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).expect("sources") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                missing(&path, out);
            } else if path.extension().is_some_and(|kind| kind == "rs")
                && !path.ends_with("lang.rs")
            {
                let source = std::fs::read_to_string(&path).expect("source");
                let known = |text: &String| table().contains_key(text.as_str());
                out.extend(texts(&source).into_iter().filter(|text| !known(text)));
            }
        }
    }

    #[test]
    fn each_translation_key_is_defined_once() {
        let mut seen = std::collections::HashSet::new();
        let mut first = true;
        for line in FILE.lines() {
            if first && !line.is_empty() {
                assert!(seen.insert(line), "duplicate translation key: {line}");
            }
            first = line.is_empty();
        }
    }

    #[test]
    fn every_text_is_translated() {
        let mut lost = Vec::new();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        missing(&source, &mut lost);
        assert!(lost.is_empty(), "without translation: {lost:#?}");
        for (text, row) in table() {
            assert!(row[ITALIAN].is_some(), "no Italian for {text}");
        }
    }

    #[test]
    fn turkish_covers_every_text_and_preserves_placeholders() {
        let index = TAGS.iter().position(|tag| *tag == "tr-TR").unwrap();
        let placeholders = |text: &'static str| {
            let mut values: Vec<_> = text
                .split('{')
                .skip(1)
                .filter_map(|rest| rest.split_once('}').map(|(value, _)| value))
                .collect();
            values.sort_unstable();
            values
        };
        for (english, row) in table() {
            let turkish = row[index].unwrap_or_else(|| panic!("no Turkish for {english}"));
            assert!(!turkish.trim().is_empty(), "{english}");
            assert_eq!(placeholders(english), placeholders(turkish), "{english}");
        }

        assert_eq!(selected(Some("tr-TR")), "tr-TR");
        only_here("tr-TR");
        assert_eq!(tr("Settings"), "Ayarlar");
        assert_eq!(tr("Favourites"), "Favoriler");
        assert_eq!(tr("Downloaded|songs"), "İndirilenler");
        assert_eq!(tr("End"), "Bitiş");
        assert_eq!(tr("End|sleep timer"), "Son");
        assert_eq!(fill("{0} of {1} songs", &[&2, &9]), "9 şarkıdan 2 tanesi");
        assert_eq!(
            fill("Playlist “{0}” created", &[&"My Playlist"]),
            "“My Playlist” çalma listesi oluşturuldu"
        );
        assert_eq!(
            fill("Coming {0} {1}", &[&5, &tr("January")]),
            "5 Ocak tarihinde çıkıyor"
        );
        only_here(DEFAULT);
        assert_eq!(tr("Settings"), "Settings");
        assert_eq!(tr("Downloaded|songs"), "Downloaded");
    }

    #[test]
    fn arabic_covers_every_text_and_preserves_placeholders() {
        let index = TAGS.iter().position(|tag| *tag == "ar").unwrap();
        let places = |text: &'static str| {
            let mut found: Vec<_> = text.split('{').skip(1).collect();
            for place in &mut found {
                *place = place.split('}').next().unwrap_or_default();
            }
            found.sort_unstable();
            found
        };
        for (english, row) in table() {
            let arabic = row[index].unwrap_or_else(|| panic!("no Arabic for {english}"));
            assert!(!arabic.trim().is_empty(), "{english}");
            assert_eq!(places(english), places(arabic), "{english}");
        }
        only_here("ar");
        assert_eq!(tr("Settings"), "الإعدادات");
        only_here(DEFAULT);
    }

    #[test]
    fn arabic_words_follow_their_number() {
        only_here("ar");
        let songs = |number: u32| fill("{0} songs", &[&number]);
        assert_eq!(songs(0), "0 أغنية");
        assert_eq!(songs(1), "أغنية واحدة");
        assert_eq!(songs(2), "أغنيتان");
        assert_eq!(songs(3), "3 أغانٍ");
        assert_eq!(songs(11), "11 أغنية");
        assert_eq!(songs(102), "102 أغنية");
        assert_eq!(songs(110), "110 أغانٍ");
        assert_eq!(fill("Updated {0} minutes ago", &[&2]), "حُدّث قبل دقيقتين");
        assert_eq!(
            fill("{0} hours, {1} minutes", &[&5, &2]),
            "5 ساعات ودقيقتان"
        );
        assert_eq!(fill("{0} of {1} songs", &[&2, &9]), "2 من 9 أغانٍ");
        // A title is never taken for a number.
        assert_eq!(fill("Downloaded: {0}", &[&"2"]), "تم التنزيل: 2");
        only_here("it");
        assert_eq!(fill("{0} songs", &[&2]), "2 brani");
        only_here(DEFAULT);
    }

    #[test]
    fn the_sign_in_languages_are_all_here() {
        let offered = crate::glass::LANGUAGES.iter().map(|language| language.tag);
        for tag in offered.filter(|tag| *tag != DEFAULT) {
            assert!(TAGS.contains(&tag), "{tag}");
        }
        assert_eq!(crate::glass::LANGUAGES.len(), TAGS.len() + 1);
    }

    #[test]
    fn english_variants_respect_the_saved_choice_and_leave_song_names_alone() {
        assert_eq!(english_for("en-US"), "en-US");
        assert_eq!(english_for("en_US.UTF-8"), "en-US");
        for locale in ["en-GB", "en-CA", "es-US", "en", ""] {
            assert_eq!(english_for(locale), DEFAULT);
        }
        assert_eq!(selected(Some("en-GB")), "en-GB");
        assert_eq!(selected(Some("en-US")), "en-US");
        assert_eq!(selected(Some("de-DE")), "de-DE");
        let love = "Love songs on Last.fm when you favourite them or play a favourite. Removing a favourite won’t unlove it.";
        only_here("en-US");
        assert_eq!(tr("Love Favourites"), "Love Favorites");
        assert_eq!(tr(love), love.replace("favourite", "favorite"));
        assert_eq!(tr("Favourites"), "Favorites");
        assert_eq!(tr("Remove from Favourites"), "Remove from Favorites");
        assert_eq!(tr("No Favourites"), "No Favorites");
        assert_eq!(tr("Minimise"), "Minimize");
        assert_eq!(
            fill("{0} is in your favourites", &[&"Favourites"]),
            "Favourites is in your favorites"
        );
        assert_eq!(tr("Station not found."), "Station not found.");
        only_here("en-GB");
        assert_eq!(tr("Love Favourites"), "Love Favourites");
        assert_eq!(tr(love), love);
        assert_eq!(tr("Favourites"), "Favourites");
        assert_eq!(tr("Add to Favourites"), "Add to Favourites");
    }

    #[test]
    fn values_follow_the_order_of_the_language() {
        only_here("ja");
        assert_eq!(fill("{0} of {1} songs", &[&2, &9]), "9曲中2曲");
        // Without a word in that language, English is used.
        assert_eq!(tr("Station not found."), "Station not found.");
        only_here(DEFAULT);
        assert_eq!(fill("{0} of {1} songs", &[&2, &9]), "2 of 9 songs");
    }
}
