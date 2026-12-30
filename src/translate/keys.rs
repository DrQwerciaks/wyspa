//! The user's own keys for Google and DeepL, kept sealed for this Windows
//! user in `data\translate-keys.json` (see `clipboard::secret`). A key goes
//! only to the provider it is for, and never into the log.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::clipboard::secret;
use crate::config::{TranslateBy, data_dir};
use crate::kept;
use crate::log;

/// Provider to sealed key; `None` until it is first read.
static KEPT: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);

fn file() -> std::path::PathBuf {
    data_dir().join("translate-keys.json")
}

fn with<R>(f: impl FnOnce(&mut BTreeMap<String, String>) -> R) -> R {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    f(kept.get_or_insert_with(|| kept::load(&file())))
}

/// Whether there is a key for `by`.
pub fn has(by: TranslateBy) -> bool {
    with(|k| k.contains_key(by.name()))
}

pub fn get(by: TranslateBy) -> Option<String> {
    with(|k| k.get(by.name()).and_then(|s| secret::unseal(s)))
}

/// What was pasted, when it can be a key: one word of plain signs.
pub fn from_paste(text: &str) -> Option<&str> {
    let t = text.trim();
    let web = t.contains("://");
    (!web && (20..=200).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c))).then_some(t)
}

/// Keeps `key` for `by`, or forgets the one there is; whether it was kept.
pub fn set(by: TranslateBy, key: Option<&str>) -> bool {
    with(|k| {
        let mut new = k.clone();
        match key {
            Some(key) => {
                let Some(sealed) = secret::seal(key) else { return false };
                new.insert(by.name().into(), sealed);
            }
            None => {
                new.remove(by.name());
            }
        }
        if let Err(e) = kept::save(&file(), &new) {
            log::debug(&format!("keeping the translator's key failed: {e}"));
            return false;
        }
        *k = new;
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_can_be_a_key_is_taken() {
        assert_eq!(from_paste(" 279a2e9d-83b3-c416-7e2d-f721593e42a0:fx\r\n"), Some("279a2e9d-83b3-c416-7e2d-f721593e42a0:fx"));
        for no in ["", "short", "a sentence that is long enough to be one", "https://www.deepl.com/your-account/keys", "abcdefghijklmnopqrst\r\nX-Other: 1"] {
            assert_eq!(from_paste(no), None, "{no}");
        }
    }
}
