# Unicode and locale services

| Package | Consumers | Responsibilities |
|---|---|---|
| [icu_text](icu_text/src/lib.rs) | Foundation, text breaking, shaping and layout | UTF-16 operations, case mapping, Unicode properties and bidi classes. |
| [icu_bidi](icu_bidi/src/lib.rs) | Paragraph layout and the Intl facade | Embedding levels, logical runs and visual reordering. |
| [text_codec](text_codec/src/lib.rs) | Parsing, script, network filenames and form submission | WHATWG labels, streaming decoders and legacy encoders. |
| [icu_break](icu_break/src/lib.rs) | Text breaking, list markers, layout counters and the Intl facade | Grapheme boundaries, word providers, sentence and line iterators. |
| [icu](icu/src/lib.rs) | Browser, platform, script and locale-aware services | Intl provider assembly, calendars, formatting, collation, search, time zones, filename and IDN processing. |

The full `icu` facade imports the same word providers and `TextBreakLocale`
that `icu_break::ubrk_ffi` accepts. The page supplies its selected provider
on each use of the pooled iterator. Text-only callers can use the Unicode
operations independently of the browser's Intl configuration.

Use `icu::text_search_icu` and `icu::string_search::StartsWithIgnoringCaseAndAccents`
for locale-aware search. The plain case-folded prefix comparison stays in
`foundation::unicode`.


[CounterStyle](../../layout/layout_style/src/style/counter_style.rs) accepts
a grapheme counter when generating a representation. Layout supplies
`icu_break::count_graphemes`, which reads the UTF-8 symbol strings directly
using the same ICU4X grapheme rules as the UTF-16 character iterator.
Only padded counter values call it. The numeric and named counter systems
keep their original fallback order.
