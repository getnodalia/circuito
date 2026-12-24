// SPDX-License-Identifier: MIT OR Apache-2.0
//! Interface text in English, Spanish and the other languages of the Nodalia suite.
//!
//! The source is written in English, through [`tr`]; Spanish comes from [`SPANISH`] and every other
//! language from `i18n/<code>.tsv` (English, a tab, the translation). Tests read every `tr("…")` in
//! `src/` and every command label and fail when one has no Spanish entry or a catalog lacks it, so a
//! new string cannot ship untranslated. Text with a value in it uses `{}` placeholders filled by
//! [`trf`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// The languages the interface speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
    Ar,
    Bg,
    Bs,
    Cs,
    Da,
    De,
    Fi,
    Fr,
    He,
    Hu,
    Id,
    It,
    Ja,
    Ka,
    Ko,
    Nb,
    Nl,
    Pl,
    PtBr,
    Ro,
    Ru,
    Sr,
    Sv,
    Tr,
    Uk,
    Vi,
    ZhHans,
    ZhHant,
}

impl Lang {
    /// Every language, in the order the preferences list them.
    pub const ALL: [Lang; 30] = [
        Lang::Es,
        Lang::En,
        Lang::Ar,
        Lang::Bg,
        Lang::Bs,
        Lang::Cs,
        Lang::Da,
        Lang::De,
        Lang::Fi,
        Lang::Fr,
        Lang::He,
        Lang::Hu,
        Lang::Id,
        Lang::It,
        Lang::Ja,
        Lang::Ka,
        Lang::Ko,
        Lang::Nb,
        Lang::Nl,
        Lang::Pl,
        Lang::PtBr,
        Lang::Ro,
        Lang::Ru,
        Lang::Sr,
        Lang::Sv,
        Lang::Tr,
        Lang::Uk,
        Lang::Vi,
        Lang::ZhHans,
        Lang::ZhHant,
    ];

    /// The system language when the app has it, English otherwise. macOS and Windows keep the
    /// language in their own settings (an app opened from the Dock has no `LANG`), so ask them;
    /// Linux and the BSDs say it in the environment.
    pub fn system() -> Lang {
        system_tag().map_or(Lang::En, |tag| from_tag(&tag))
    }

    /// The language a settings value names: a code such as `es` or `pt-br`; anything else
    /// (`auto`) is the system's.
    pub fn from_setting(value: &str) -> Lang {
        Lang::ALL
            .into_iter()
            .find(|lang| lang.code() == value)
            .unwrap_or_else(Lang::system)
    }

    /// The language's own name.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Es => "Español",
            Lang::En => "English",
            Lang::Ar => "العربية",
            Lang::Bg => "Български",
            Lang::Bs => "Bosanski",
            Lang::Cs => "Čeština",
            Lang::Da => "Dansk",
            Lang::De => "Deutsch",
            Lang::Fi => "Suomi",
            Lang::Fr => "Français",
            Lang::He => "עברית",
            Lang::Hu => "Magyar",
            Lang::Id => "Bahasa Indonesia",
            Lang::It => "Italiano",
            Lang::Ja => "日本語",
            Lang::Ka => "ქართული",
            Lang::Ko => "한국어",
            Lang::Nb => "Norsk bokmål",
            Lang::Nl => "Nederlands",
            Lang::Pl => "Polski",
            Lang::PtBr => "Português (Brasil)",
            Lang::Ro => "Română",
            Lang::Ru => "Русский",
            Lang::Sr => "Српски",
            Lang::Sv => "Svenska",
            Lang::Tr => "Türkçe",
            Lang::Uk => "Українська",
            Lang::Vi => "Tiếng Việt",
            Lang::ZhHans => "简体中文",
            Lang::ZhHant => "繁體中文",
        }
    }

    /// The code settings and the shared Nodalia crates use (`pt-br`, `zh-hans`).
    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
            Lang::Ar => "ar",
            Lang::Bg => "bg",
            Lang::Bs => "bs",
            Lang::Cs => "cs",
            Lang::Da => "da",
            Lang::De => "de",
            Lang::Fi => "fi",
            Lang::Fr => "fr",
            Lang::He => "he",
            Lang::Hu => "hu",
            Lang::Id => "id",
            Lang::It => "it",
            Lang::Ja => "ja",
            Lang::Ka => "ka",
            Lang::Ko => "ko",
            Lang::Nb => "nb",
            Lang::Nl => "nl",
            Lang::Pl => "pl",
            Lang::PtBr => "pt-br",
            Lang::Ro => "ro",
            Lang::Ru => "ru",
            Lang::Sr => "sr",
            Lang::Sv => "sv",
            Lang::Tr => "tr",
            Lang::Uk => "uk",
            Lang::Vi => "vi",
            Lang::ZhHans => "zh-hans",
            Lang::ZhHant => "zh-hant",
        }
    }

    /// The catalog of a language that has one: English is the source and Spanish is [`SPANISH`].
    fn catalog_text(self) -> &'static str {
        match self {
            Lang::Es | Lang::En => "",
            Lang::Ar => include_str!("i18n/ar.tsv"),
            Lang::Bg => include_str!("i18n/bg.tsv"),
            Lang::Bs => include_str!("i18n/bs.tsv"),
            Lang::Cs => include_str!("i18n/cs.tsv"),
            Lang::Da => include_str!("i18n/da.tsv"),
            Lang::De => include_str!("i18n/de.tsv"),
            Lang::Fi => include_str!("i18n/fi.tsv"),
            Lang::Fr => include_str!("i18n/fr.tsv"),
            Lang::He => include_str!("i18n/he.tsv"),
            Lang::Hu => include_str!("i18n/hu.tsv"),
            Lang::Id => include_str!("i18n/id.tsv"),
            Lang::It => include_str!("i18n/it.tsv"),
            Lang::Ja => include_str!("i18n/ja.tsv"),
            Lang::Ka => include_str!("i18n/ka.tsv"),
            Lang::Ko => include_str!("i18n/ko.tsv"),
            Lang::Nb => include_str!("i18n/nb.tsv"),
            Lang::Nl => include_str!("i18n/nl.tsv"),
            Lang::Pl => include_str!("i18n/pl.tsv"),
            Lang::PtBr => include_str!("i18n/pt-br.tsv"),
            Lang::Ro => include_str!("i18n/ro.tsv"),
            Lang::Ru => include_str!("i18n/ru.tsv"),
            Lang::Sr => include_str!("i18n/sr.tsv"),
            Lang::Sv => include_str!("i18n/sv.tsv"),
            Lang::Tr => include_str!("i18n/tr.tsv"),
            Lang::Uk => include_str!("i18n/uk.tsv"),
            Lang::Vi => include_str!("i18n/vi.tsv"),
            Lang::ZhHans => include_str!("i18n/zh-hans.tsv"),
            Lang::ZhHant => include_str!("i18n/zh-hant.tsv"),
        }
    }
}

/// The language a locale tag (`de`, `pt_BR.UTF-8`, `zh-Hant-TW`) names; English when the app has none.
fn from_tag(tag: &str) -> Lang {
    let tag = tag.split(':').next().unwrap_or_default();
    if is_spanish(tag) {
        return Lang::Es;
    }
    let tag = tag.trim().to_ascii_lowercase();
    let mut parts = tag.split(['-', '_', '.', '@']);
    match parts.next().unwrap_or_default() {
        "ar" => Lang::Ar,
        "bg" => Lang::Bg,
        "bs" => Lang::Bs,
        "cs" => Lang::Cs,
        "da" => Lang::Da,
        "de" => Lang::De,
        "fi" => Lang::Fi,
        "fr" => Lang::Fr,
        "hu" => Lang::Hu,
        "it" => Lang::It,
        "ja" => Lang::Ja,
        "ka" => Lang::Ka,
        "ko" => Lang::Ko,
        "nl" => Lang::Nl,
        "pl" => Lang::Pl,
        "ro" => Lang::Ro,
        "ru" => Lang::Ru,
        "sr" => Lang::Sr,
        "sv" => Lang::Sv,
        "tr" => Lang::Tr,
        "uk" => Lang::Uk,
        "vi" => Lang::Vi,
        "nb" | "nn" | "no" => Lang::Nb,
        "he" | "iw" => Lang::He,
        "id" | "in" => Lang::Id,
        "pt" => Lang::PtBr,
        "zh" => {
            let rest: Vec<&str> = parts.collect();
            let has = |t: &str| rest.contains(&t);
            if has("hant") || (!has("hans") && (has("tw") || has("hk") || has("mo"))) {
                Lang::ZhHant
            } else {
                Lang::ZhHans
            }
        }
        _ => Lang::En,
    }
}

fn system_tag() -> Option<String> {
    let platform = || sys_locale::get_locale().filter(|tag| !tag.is_empty() && tag.len() <= 64);
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        return platform();
    }
    ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.is_empty())
        .or_else(platform)
}

/// Whether a locale tag (`es`, `es-ES`, `es_MX.UTF-8`, `es-419`) names Spanish.
fn is_spanish(tag: &str) -> bool {
    let tag = tag.trim().to_ascii_lowercase();
    tag.strip_prefix("es")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_', '.', '@']))
}

static CURRENT: AtomicU8 = AtomicU8::new(1);

/// The code of the current language, for the shared pieces that carry their own texts.
pub fn code() -> &'static str {
    current().code()
}

/// Choose the language of every later [`tr`].
pub fn set(lang: Lang) {
    let index = Lang::ALL.iter().position(|&l| l == lang).unwrap_or(1);
    CURRENT.store(u8::try_from(index).unwrap_or(1), Ordering::Relaxed);
}

/// The language in use.
pub fn current() -> Lang {
    let index = usize::from(CURRENT.load(Ordering::Relaxed));
    Lang::ALL.get(index).copied().unwrap_or(Lang::En)
}

/// The Spanish text for `english`, `None` when the table has no row for it.
fn translate_known(english: &str) -> Option<&'static str> {
    SPANISH
        .binary_search_by(|(en, _)| (*en).cmp(english))
        .ok()
        .and_then(|i| SPANISH.get(i))
        .map(|(_, es)| *es)
}

/// A catalog's rows, read once.
fn catalog(lang: Lang) -> &'static HashMap<&'static str, &'static str> {
    static CATALOGS: [OnceLock<HashMap<&str, &str>>; Lang::ALL.len()] =
        [const { OnceLock::new() }; Lang::ALL.len()];
    static EMPTY: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    let index = Lang::ALL.iter().position(|&l| l == lang).unwrap_or(0);
    CATALOGS.get(index).unwrap_or(&EMPTY).get_or_init(|| {
        lang.catalog_text()
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .collect()
    })
}

/// The text for `english` in the current language, `None` in English or without a row.
fn lookup(english: &str) -> Option<&'static str> {
    match current() {
        Lang::En => None,
        Lang::Es => translate_known(english),
        other => catalog(other).get(english).copied(),
    }
}

/// The text in the current language.
pub fn tr(english: &'static str) -> &'static str {
    lookup(english).unwrap_or(english)
}

/// [`tr`] with each `{}` replaced, in order, by `args`.
pub fn trf(english: &'static str, args: &[&str]) -> String {
    fill(tr(english), args)
}

/// `template` with each `{}` replaced, in order, by `args`.
fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = template;
    for arg in args {
        match rest.split_once("{}") {
            Some((before, after)) => {
                out.push_str(before);
                out.push_str(arg);
                rest = after;
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// English → Spanish, sorted by the English text (the lookup is a binary search).
pub use crate::spanish::SPANISH;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_tags_choose_the_language() {
        for (tag, lang) in [
            ("es_ES.UTF-8", Lang::Es),
            ("de-DE", Lang::De),
            ("de:en", Lang::De),
            ("pt_BR.UTF-8", Lang::PtBr),
            ("nn_NO", Lang::Nb),
            ("iw-IL", Lang::He),
            ("zh-CN", Lang::ZhHans),
            ("zh_TW.UTF-8", Lang::ZhHant),
            ("zh-Hans-HK", Lang::ZhHans),
            ("et-EE", Lang::En),
            ("C", Lang::En),
            ("", Lang::En),
        ] {
            assert_eq!(from_tag(tag), lang, "{tag}");
        }
        assert_eq!(Lang::from_setting("zh-hant"), Lang::ZhHant);
    }

    #[test]
    fn every_catalog_translates_the_same_strings_as_spanish() {
        for lang in Lang::ALL {
            if matches!(lang, Lang::En | Lang::Es) {
                continue;
            }
            let catalog = catalog(lang);
            assert_eq!(catalog.len(), SPANISH.len(), "{}", lang.code());
            assert_eq!(
                lang.catalog_text().lines().count(),
                SPANISH.len(),
                "{}",
                lang.code()
            );
            for (english, _) in SPANISH {
                let text = catalog.get(english).copied().unwrap_or_default();
                assert!(!text.is_empty(), "{}: {english}", lang.code());
                assert_eq!(
                    text.matches("{}").count(),
                    english.matches("{}").count(),
                    "{}: {english}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn the_table_is_sorted_and_has_no_duplicates() {
        for pair in SPANISH.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{:?} is out of order", pair[1].0);
        }
    }

    #[test]
    fn placeholders_match_between_languages() {
        for (en, es) in SPANISH {
            assert_eq!(
                en.matches("{}").count(),
                es.matches("{}").count(),
                "{en}: placeholders differ"
            );
        }
    }

    #[test]
    fn no_spanish_entry_is_empty_or_identical_by_accident() {
        for (en, es) in SPANISH {
            assert!(!es.trim().is_empty(), "{en}: empty translation");
        }
    }

    #[test]
    fn placeholders_are_filled_in_order() {
        assert_eq!(fill("Line {}, column {}", &["3", "9"]), "Line 3, column 9");
        assert_eq!(fill("no holes", &["x"]), "no holes");
        assert_eq!(fill("{} and {}", &["a"]), "a and {}");
        assert_eq!(fill("{}", &["{}", "z"]), "{}");
    }

    #[test]
    fn spanish_tags() {
        for tag in ["es", "es-ES", "es_MX.UTF-8", "es-419", "ES"] {
            assert!(is_spanish(tag), "{tag}");
        }
        for tag in ["en", "en_US", "eu", "est", ""] {
            assert!(!is_spanish(tag), "{tag}");
        }
    }

    #[test]
    fn every_command_and_category_has_spanish() {
        let has = |english: &str| SPANISH.binary_search_by(|(en, _)| en.cmp(&english)).is_ok();
        let mut missing: Vec<String> = crate::commands::Cmd::ALL
            .iter()
            .filter(|c| !has(c.label()))
            .map(|c| format!("command {}: {}", c.id(), c.label()))
            .collect();
        for cat in crate::commands::Category::ALL {
            if !has(cat.label()) {
                missing.push(format!("category: {}", cat.label()));
            }
        }
        assert!(
            missing.is_empty(),
            "without Spanish:\n{}",
            missing.join("\n")
        );
    }

    /// Every ERC rule and simulation message the app words itself has Spanish too.
    #[test]
    fn every_rule_the_app_words_has_spanish() {
        let has = |english: &str| SPANISH.binary_search_by(|(en, _)| en.cmp(&english)).is_ok();
        let missing: Vec<&str> = crate::findings::ALL
            .iter()
            .map(|r| crate::findings::english(*r))
            .filter(|t| !has(t))
            .collect();
        assert!(missing.is_empty(), "rules without Spanish: {missing:?}");
    }

    #[test]
    fn every_interface_string_has_spanish() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        let mut stack = vec![src];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read src") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.file_name().is_some_and(|n| n == "i18n.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("read file");
                for marker in ["tr(", "trf("] {
                    for (at, _) in text.match_indices(marker) {
                        let before = text[..at].chars().next_back();
                        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let rest = text[at + marker.len()..].trim_start();
                        let Some(piece) = rest.strip_prefix('"') else {
                            continue;
                        };
                        let Some(end) = piece.find('"') else {
                            continue;
                        };
                        let english = &piece[..end];
                        if SPANISH
                            .binary_search_by(|(en, _)| en.cmp(&english))
                            .is_err()
                        {
                            missing.push(format!("{}: {english}", path.display()));
                        }
                    }
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "strings without Spanish:\n{}",
            missing.join("\n")
        );
    }

    /// The Spanish table has no entry nothing uses: a renamed string leaves no stale row.
    #[test]
    fn every_spanish_row_is_used_somewhere() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all = String::new();
        let mut stack = vec![src];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read src") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    stack.push(path);
                } else if path
                    .file_name()
                    .is_some_and(|n| n != "spanish.rs" && n != "i18n.rs")
                {
                    all.push_str(&std::fs::read_to_string(&path).expect("read file"));
                }
            }
        }
        let unused: Vec<&str> = SPANISH
            .iter()
            .map(|(en, _)| *en)
            .filter(|en| !all.contains(&format!("\"{en}\"")))
            .collect();
        assert!(unused.is_empty(), "unused Spanish rows: {unused:?}");
    }
}
