# Unicode and locale services

| Package | Consumers | Responsibilities |
|---|---|---|
| [icu_text](icu_text/src/lib.rs) | Foundation, text breaking, shaping and layout | UTF-16 operations, case mapping, Unicode properties, bidi, segmentation and text codecs. |
| [icu](icu/src/lib.rs) | Browser, platform, script and locale-aware services | Intl provider assembly, calendars, formatting, collation, search, time zones, filename and IDN processing. |

The full `icu` facade imports the same word providers and `TextBreakLocale`
that `icu_text::ubrk_ffi` accepts. The page supplies its selected provider
on each use of the pooled iterator. Text-only callers can use the Unicode
operations independently of the browser's Intl configuration.

Use `icu::text_search_icu` and `icu::string_search::StartsWithIgnoringCaseAndAccents`
for locale-aware search. The plain case-folded prefix comparison stays in
`foundation::unicode`.
