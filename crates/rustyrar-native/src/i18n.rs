//! Small built-in translations for the native desktop app.
//!
//! The English text is the lookup key. If a language has no entry for a key,
//! `tr` returns the English text, so a new language can be added step by step.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Es,
    Tr,
    De,
    Fr,
    Pt,
    Ru,
    ZhHant,
    ZhHans,
    Ja,
}

impl Language {
    pub const ALL: [Language; 10] = [
        Language::En,
        Language::Es,
        Language::Tr,
        Language::De,
        Language::Fr,
        Language::Pt,
        Language::Ru,
        Language::ZhHant,
        Language::ZhHans,
        Language::Ja,
    ];

    /// Stable code stored in `native_settings.json`.
    pub fn code(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Es => "es",
            Language::Tr => "tr",
            Language::De => "de",
            Language::Fr => "fr",
            Language::Pt => "pt",
            Language::Ru => "ru",
            Language::ZhHant => "zh-hant",
            Language::ZhHans => "zh-hans",
            Language::Ja => "ja",
        }
    }

    /// Name shown in the language menu, written in that language.
    pub fn label(self) -> &'static str {
        match self {
            Language::En => "English",
            Language::Es => "Español",
            Language::Tr => "Türkçe",
            Language::De => "Deutsch",
            Language::Fr => "Français",
            Language::Pt => "Português",
            Language::Ru => "Русский",
            Language::ZhHant => "繁體中文",
            Language::ZhHans => "简体中文",
            Language::Ja => "日本語",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        let code = code.trim().to_ascii_lowercase().replace('_', "-");
        if code.starts_with("zh-hant")
            || code.starts_with("zh-tw")
            || code.starts_with("zh-hk")
            || code.starts_with("zh-mo")
        {
            return Some(Language::ZhHant);
        }
        if code.starts_with("zh-hans")
            || code.starts_with("zh-cn")
            || code.starts_with("zh-sg")
            || code == "zh"
        {
            return Some(Language::ZhHans);
        }
        let base = code.split('-').next().unwrap_or("");
        Self::ALL.into_iter().find(|l| l.code() == base)
    }

    /// Best guess from the operating system, else English.
    pub fn detect() -> Self {
        #[cfg(windows)]
        if let Some(code) = windows_ui_language() {
            if let Some(l) = Self::from_code(code) {
                return l;
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(l) = macos_ui_language() {
            return l;
        }
        for var in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
            if let Ok(v) = std::env::var(var) {
                if let Some(base) = v.split(['.', '@']).next() {
                    if let Some(l) = Self::from_code(base) {
                        return l;
                    }
                }
            }
        }
        Language::En
    }
}

#[cfg(target_os = "macos")]
fn macos_ui_language() -> Option<Language> {
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_apple_languages(&stdout)
}

#[cfg(any(target_os = "macos", test))]
fn parse_apple_languages(raw: &str) -> Option<Language> {
    for line in raw.lines() {
        let token = line.trim().trim_matches(['(', ')', ',', '"', '\'']).trim();
        if token.is_empty() {
            continue;
        }
        if let Some(lang) = Language::from_code(token) {
            return Some(lang);
        }
    }
    None
}

#[cfg(windows)]
fn windows_ui_language() -> Option<&'static str> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // Low 10 bits of a Windows LANGID are the primary language id.
    // Bits 10..16 are the sublanguage id: it tells Traditional from Simplified Chinese.
    let raw = unsafe { GetUserDefaultUILanguage() };
    let langid = raw & 0x03FF;
    let sublang = (raw >> 10) & 0x3F;
    Some(match langid {
        0x04 => match sublang {
            0x01 | 0x03 | 0x05 => "zh-hant",
            _ => "zh-hans",
        },
        0x0A => "es",
        0x1F => "tr",
        0x07 => "de",
        0x0C => "fr",
        0x16 => "pt",
        0x19 => "ru",
        0x11 => "ja",
        _ => "en",
    })
}

/// Translate one UI string. Unknown keys and English return the key itself.
pub fn tr<'a>(lang: Language, key: &'a str) -> &'a str {
    match table(lang).and_then(|t| t.get(key)) {
        Some(translated) => translated.as_str(),
        None => key,
    }
}

/// Translations live in `locales/*.json` (English text -> translated text).
/// They are embedded in the binary and parsed on first use.
fn table(lang: Language) -> Option<&'static HashMap<String, String>> {
    macro_rules! load {
        ($file:literal) => {{
            static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();
            Some(TABLE.get_or_init(|| {
                serde_json::from_str(include_str!(concat!("../locales/", $file)))
                    .expect("invalid locale file")
            }))
        }};
    }
    match lang {
        Language::En => None,
        Language::Es => load!("es.json"),
        Language::Tr => load!("tr.json"),
        Language::De => load!("de.json"),
        Language::Fr => load!("fr.json"),
        Language::Pt => load!("pt.json"),
        Language::Ru => load!("ru.json"),
        Language::ZhHant => load!("zh-hant.json"),
        Language::ZhHans => load!("zh-hans.json"),
        Language::Ja => load!("ja.json"),
    }
}

/// Translate `key`, then fill each `{}` with the next value from `args`.
pub fn trf(lang: Language, key: &str, args: &[&str]) -> String {
    let template = tr(lang, key);
    let mut out = String::with_capacity(template.len() + 16 * args.len());
    let mut parts = template.split("{}");
    if let Some(head) = parts.next() {
        out.push_str(head);
    }
    for (index, tail) in parts.enumerate() {
        out.push_str(args.get(index).copied().unwrap_or(""));
        out.push_str(tail);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_translates_every_english_key() {
        let english: HashMap<String, String> =
            serde_json::from_str(include_str!("../locales/en.json")).unwrap();
        for lang in Language::ALL.into_iter().filter(|l| *l != Language::En) {
            let translations = table(lang).unwrap();
            for key in english.keys() {
                let text = translations.get(key);
                assert!(text.is_some(), "{} has no entry for {key}", lang.code());
                let text = text.unwrap();
                assert!(!text.trim().is_empty(), "{}: empty {key}", lang.code());
                assert_eq!(
                    key.matches("{}").count(),
                    text.matches("{}").count(),
                    "{} placeholder count differs for {key}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn english_and_unknown_keys_return_the_key() {
        assert_eq!(tr(Language::En, "Open Archive"), "Open Archive");
        assert_eq!(tr(Language::Es, "Not a real key"), "Not a real key");
    }

    #[test]
    fn language_codes_round_trip() {
        for lang in Language::ALL {
            assert_eq!(Language::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Language::from_code("es_MX.UTF-8"), Some(Language::Es));
        assert_eq!(Language::from_code("zh_TW.UTF-8"), Some(Language::ZhHant));
        assert_eq!(Language::from_code("zh-Hans-CN"), Some(Language::ZhHans));
        assert_eq!(Language::from_code("zh"), Some(Language::ZhHans));
        assert_eq!(Language::from_code("xx"), None);
    }

    #[test]
    fn apple_languages_parses_first_supported() {
        let sample = "(\n    \"ja-JP\",\n    \"en-TW\"\n)\n";
        assert_eq!(parse_apple_languages(sample), Some(Language::Ja));
    }
}
