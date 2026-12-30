//! The Translator tab: a short text in, the same in another language out,
//! through MyMemory (<https://mymemory.translated.net>), free and without a
//! key, or Google or DeepL with the user's own key. They may keep what they
//! are sent, so the tab says who gets it, and is off until it is switched on.

pub mod keys;
pub mod panel;

use serde_json::{Value, json};

use crate::config::TranslateBy;

use crate::events::{AppEvent, EventSender};
use crate::i18n::Lang;
use crate::log;
use crate::net::{Net, url_encode};

/// The most one request takes, in UTF-8 bytes: MyMemory's own limit; with a
/// key, a long page, so that a big copy doesn't use up what one pays for.
pub fn most_bytes(by: TranslateBy) -> usize {
    if by.needs_key() { 5000 } else { 500 }
}

/// The languages to translate into: the code sent, and the one shown.
pub const TARGETS: [(&str, &str); 15] = [
    ("en", "EN"),
    ("pl", "PL"),
    ("de", "DE"),
    ("fr", "FR"),
    ("es", "ES"),
    ("it", "IT"),
    ("pt-BR", "PT"),
    ("ru", "RU"),
    ("uk", "UK"),
    ("tr", "TR"),
    ("zh-CN", "ZH"),
    ("ja", "JA"),
    ("ko", "KO"),
    ("vi", "VI"),
    ("hi", "HI"),
];

/// The target one starts with: the island's own language.
pub fn usual_target(lang: Lang) -> &'static str {
    TARGETS.iter().map(|t| t.0).find(|c| *c == lang.code()).unwrap_or("en")
}

/// Why there is no translation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Today's free characters are used up.
    Limit,
    /// The same with one's own key: too much, or too often.
    KeyLimit,
    NoKey,
    /// The provider won't have the key.
    Refused,
    Failed,
}

fn url(text: &str, to: &str) -> String {
    format!("https://api.mymemory.translated.net/get?q={}&langpair=autodetect%7C{}", url_encode(text), url_encode(to))
}

/// MyMemory writes a few signs as web pages do.
fn plain(s: &str) -> String {
    s.replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// What the answer to `asked` says.
fn read(asked: &str, v: &serde_json::Value) -> Result<String, Trouble> {
    let status = v["responseStatus"].as_u64().or_else(|| v["responseStatus"].as_str()?.parse().ok());
    let text = v["responseData"]["translatedText"].as_str().unwrap_or("");
    match status {
        Some(200) if !text.is_empty() => Ok(plain(text)),
        // Already in that language.
        _ if text.contains("TWO DISTINCT LANGUAGES") => Ok(asked.to_string()),
        Some(429) => Err(Trouble::Limit),
        _ if text.contains("MYMEMORY WARNING") => Err(Trouble::Limit),
        _ => Err(Trouble::Failed),
    }
}

/// The code Google and DeepL know a language of `TARGETS` by.
fn code_for(by: TranslateBy, to: &str) -> String {
    match (by, to) {
        (TranslateBy::DeepL, "en") => "EN-US".into(),
        (TranslateBy::DeepL, "zh-CN") => "ZH-HANS".into(),
        (TranslateBy::DeepL, to) => to.to_uppercase(),
        (_, to) => to.into(),
    }
}

/// DeepL's free keys end in ":fx" and have an address of their own.
fn deepl_url(key: &str) -> &'static str {
    if key.ends_with(":fx") { "https://api-free.deepl.com/v2/translate" } else { "https://api.deepl.com/v2/translate" }
}

/// What Google or DeepL answered: the status, and what came with it.
fn read_keyed(by: TranslateBy, status: i32, v: &Value) -> Result<String, Trouble> {
    let text = match by {
        TranslateBy::Google => &v["data"]["translations"][0]["translatedText"],
        _ => &v["translations"][0]["text"],
    };
    let why = v["error"].to_string();
    match status {
        200 => text.as_str().map(str::to_string).ok_or(Trouble::Failed),
        // DeepL: this month's characters are used up.
        429 | 456 => Err(Trouble::KeyLimit),
        // Google says both with 403.
        403 if why.contains("LimitExceeded") || why.contains("RATE_LIMIT") => Err(Trouble::KeyLimit),
        401 | 403 => Err(Trouble::Refused),
        400 if why.contains("API_KEY_INVALID") || why.contains("API key") => Err(Trouble::Refused),
        _ => Err(Trouble::Failed),
    }
}

fn ask_keyed(by: TranslateBy, key: &str, text: &str, to: &str) -> windows::core::Result<Result<String, Trouble>> {
    let to = code_for(by, to);
    let net = Net::new()?;
    // The key goes in a header: an address can end up in logs.
    let (status, v) = match by {
        TranslateBy::Google => net.post_json("https://translation.googleapis.com/language/translate/v2", ("X-goog-api-key", key), &json!({"q": text, "target": to, "format": "text"}))?,
        _ => net.post_json(deepl_url(key), ("Authorization", &format!("DeepL-Auth-Key {key}")), &json!({"text": [text], "target_lang": to}))?,
    };
    if status != 200 {
        log::debug(&format!("{} answered {status}", by.name()));
    }
    Ok(read_keyed(by, status, &v))
}

fn ask_mymemory(text: &str, to: &str) -> windows::core::Result<Result<String, Trouble>> {
    Ok(match Net::new()?.json_sure(&url(text, to))? {
        Some(v) => read(text, &v),
        None => Err(Trouble::Failed),
    })
}

/// Asks in the background; `AppEvent::Translated` brings the answer, with `run`.
pub fn fetch(run: u64, by: TranslateBy, text: String, to: &'static str, tx: EventSender) {
    crate::net::spawn("translate", move || {
        let answer = if by.needs_key() {
            keys::get(by).map_or(Ok(Err(Trouble::NoKey)), |key| ask_keyed(by, &key, &text, to))
        } else {
            ask_mymemory(&text, to)
        };
        let answer = answer.unwrap_or_else(|e| {
            // Never the text: only that it failed, and how.
            log::debug(&format!("translating failed: {:#010x}", e.code().0));
            Err(if e.message().contains("429") { Trouble::Limit } else { Trouble::Failed })
        });
        tx.send(AppEvent::Translated { run, answer });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(json: &str) -> Result<String, Trouble> {
        read("Cześć", &serde_json::from_str(json).unwrap())
    }

    #[test]
    fn answers_are_read() {
        assert_eq!(answer(r#"{"responseStatus":200,"responseData":{"translatedText":"It&#39;s me &amp; you"}}"#), Ok("It's me & you".into()));
        assert_eq!(answer(r#"{"responseStatus":"403","responseData":{"translatedText":"PLEASE SELECT TWO DISTINCT LANGUAGES"}}"#), Ok("Cześć".into()));
        assert_eq!(answer(r#"{"responseStatus":429,"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS"}}"#), Err(Trouble::Limit));
        assert_eq!(answer(r#"{"responseStatus":500}"#), Err(Trouble::Failed));
    }

    #[test]
    fn answers_with_a_key_are_read() {
        use TranslateBy::{DeepL, Google};
        let read = |by, status, s: &str| read_keyed(by, status, &serde_json::from_str(s).unwrap_or_default());
        assert_eq!(read(Google, 200, r#"{"data":{"translations":[{"translatedText":"It's & you","detectedSourceLanguage":"pl"}]}}"#), Ok("It's & you".into()));
        assert_eq!(read(DeepL, 200, r#"{"translations":[{"detected_source_language":"EN","text":"Hallo"}]}"#), Ok("Hallo".into()));
        assert_eq!(read(Google, 400, r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","details":[{"reason":"API_KEY_INVALID"}]}}"#), Err(Trouble::Refused));
        assert_eq!(read(Google, 403, r#"{"error":{"code":403,"errors":[{"reason":"dailyLimitExceeded"}]}}"#), Err(Trouble::KeyLimit));
        assert_eq!(read(Google, 403, r#"{"error":{"code":403,"errors":[{"reason":"accessNotConfigured"}]}}"#), Err(Trouble::Refused));
        assert_eq!((read(DeepL, 403, ""), read(DeepL, 456, ""), read(DeepL, 500, "")), (Err(Trouble::Refused), Err(Trouble::KeyLimit), Err(Trouble::Failed)));
        assert_eq!(read(DeepL, 200, "<html>"), Err(Trouble::Failed));
    }

    #[test]
    fn each_provider_has_its_own_codes_and_address() {
        assert_eq!(["en", "pt-BR", "zh-CN", "fr"].map(|c| code_for(TranslateBy::DeepL, c)), ["EN-US", "PT-BR", "ZH-HANS", "FR"]);
        assert_eq!(code_for(TranslateBy::Google, "zh-CN"), "zh-CN");
        assert!(deepl_url("abc:fx").contains("api-free") && !deepl_url("abc").contains("free"));
    }

    #[test]
    #[ignore = "asks Google and DeepL, with a key they refuse"]
    fn live_refusals() {
        for by in [TranslateBy::Google, TranslateBy::DeepL] {
            for key in ["279a2e9d-83b3-c416-7e2d-f721593e42a0:fx", "279a2e9d-83b3-c416-7e2d-f721593e42a0"] {
                assert_eq!(ask_keyed(by, key, "Hello", "fr").unwrap(), Err(Trouble::Refused), "{by:?}");
            }
        }
    }

    #[test]
    fn what_is_sent_is_encoded() {
        assert_eq!(url("a&b c", "pt-BR"), "https://api.mymemory.translated.net/get?q=a%26b%20c&langpair=autodetect%7Cpt-BR");
    }

    #[test]
    #[ignore = "asks MyMemory"]
    fn live_translation() {
        let v = Net::new().unwrap().json_sure(&url("Where is the train station?", "pl")).unwrap().unwrap();
        let got = read("", &v).unwrap();
        println!("{got}");
        assert!(got.to_lowercase().contains("stacja") || got.to_lowercase().contains("dworzec"), "{got}");
    }

    #[test]
    fn it_starts_in_the_islands_language() {
        assert_eq!((usual_target(Lang::Pl), usual_target(Lang::En)), ("pl", "en"));
    }
}
