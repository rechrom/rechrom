//! Chrome's Linux defaults (en-US UI) from chrome/app/resources/locale_settings_linux.grd
//! and chrome/browser/ui/prefs/prefs_tab_helper.cc at 6c1d401f. Blink's
//! GenericFontFamilySettings selects the first available family in each list
//! using the *content* locale's script, falling back to the common preference.
//! system-ui is a platform UI font and has no entry in these preferences.

use text_break::locale_to_script_mapping::{LocaleToScriptCodeForFontSelection, Script};

pub(super) fn PreferredFamilies(generic: &str, locale: &str) -> &'static [&'static str] {
    let script = LocaleToScriptCodeForFontSelection(locale);
    match generic.to_ascii_lowercase().as_str() {
        "-webkit-standard" => match script {
            Script::KatakanaOrHiragana => &["Noto Sans JP", "Noto Sans CJK JP", "Times New Roman"],
            Script::Hangul => &["Noto Sans KR", "Noto Sans CJK KR", "Times New Roman"],
            Script::SimplifiedHan => &["Noto Sans SC", "Noto Sans CJK SC", "Times New Roman"],
            Script::TraditionalHan => &["Noto Sans TC", "Noto Sans CJK TC", "Times New Roman"],
            Script::Devanagari => &["Noto Sans Devanagari"],
            _ => &["Times New Roman"],
        },
        "sans-serif" => match script {
            Script::KatakanaOrHiragana => &["Noto Sans JP", "Noto Sans CJK JP", "Arial"],
            Script::Hangul => &["Noto Sans KR", "Noto Sans CJK KR", "Arial"],
            Script::SimplifiedHan => &["Noto Sans SC", "Noto Sans CJK SC", "Arial"],
            Script::TraditionalHan => &["Noto Sans TC", "Noto Sans CJK TC", "Arial"],
            Script::Devanagari => &["Noto Sans Devanagari"],
            _ => &["Arial"],
        },
        "serif" => match script {
            Script::KatakanaOrHiragana => {
                &["Noto Serif JP", "Noto Serif CJK JP", "Times New Roman"]
            }
            Script::Hangul => &["Noto Serif KR", "Noto Serif CJK KR", "Times New Roman"],
            Script::SimplifiedHan => &["Noto Serif SC", "Noto Serif CJK SC", "Times New Roman"],
            Script::TraditionalHan => &["Noto Serif TC", "Noto Serif CJK TC", "Times New Roman"],
            Script::Devanagari => &["Noto Serif Devanagari"],
            _ => &["Times New Roman"],
        },
        "monospace" => match script {
            Script::KatakanaOrHiragana => &["Noto Sans Mono CJK JP"],
            Script::Devanagari => &["Noto Sans Mono"],
            _ => &["Monospace"],
        },
        "cursive" => &["Comic Sans MS"],
        "fantasy" => &["Impact"],
        "math" => &["Latin Modern Math"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_script_selects_the_ordered_linux_preferences() {
        assert_eq!(
            PreferredFamilies("sans-serif", "zh-TW"),
            &["Noto Sans TC", "Noto Sans CJK TC", "Arial"]
        );
        assert_eq!(
            PreferredFamilies("sans-serif", "zh_Hans_HK")[0],
            "Noto Sans SC"
        );
        assert_eq!(PreferredFamilies("serif", "zh-Hant-CN")[0], "Noto Serif TC");
        assert_eq!(
            PreferredFamilies("monospace", "ja")[0],
            "Noto Sans Mono CJK JP"
        );
        assert_eq!(PreferredFamilies("serif", "ko")[0], "Noto Serif KR");
        assert_eq!(
            PreferredFamilies("sans-serif", "hi")[0],
            "Noto Sans Devanagari"
        );
        assert_eq!(
            PreferredFamilies("-webkit-standard", "hi")[0],
            "Noto Sans Devanagari"
        );
        assert_eq!(PreferredFamilies("serif", "hi")[0], "Noto Serif Devanagari");
        assert_eq!(PreferredFamilies("SANS-SERIF", "el"), &["Arial"]);
        assert!(PreferredFamilies("system-ui", "ja").is_empty());
    }
}
