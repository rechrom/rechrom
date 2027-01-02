# How can we shrink the full StyleEngine while preserving behavior?

The standalone full engine retained 800,230 bytes of Rust library and
container functions and 82,409 bytes of enum formatting data before
Binaryen. These are places to inspect. Only the difference between two
equivalent, optimized builds counts as a saving. The plan keeps the full
CSS registry, the [existing assembly](../../../crates/style/README.md)
and the same host contract.

## Observed baseline

The input was based on `9c9f8d601` with the two animation slot reads in
`engine/animations.rs` guarded by `first()`. Rust 1.98.0 targeted
`wasm32-wasip1-threads` with opt-level s, ThinLTO, 16 codegen units,
tail calls and compressed relocations. The stripped standalone module's
SHA-256 was `f4d11c925b88c004a4f00425ee9bfe02960c07ab2d1bbf4acbf0e56d4bd237e7`.

The host follows the four-node fixture in
[selector_test.rs](../../../crates/style/style/src/engine/selector_test.rs).
It supplies URL and Unicode services and accepts CSS at runtime. Each run
parses the sheet, installs it, constructs the default components, calls
`RecalcStyle()` and reads the target's computed width. Host JavaScript
is excluded. This measures code reachable from one real consumer.
A browser also has additional roots and shared dependencies.

Reusing this single input, we ran the [Web build's post-link modes](../../../apps/rechrom_web/README.md)
with Binaryen 134 (npm 134.0.0, build `version_134.a-2-ge5fd1a390`).
Node 24.22.3 compressed each output at Brotli quality 11 and verified a
byte-exact decompression round trip. Each row is a single artifact.

| Mode | Defined functions | Raw bytes | Brotli bytes |
| --- | ---: | ---: | ---: |
| Compact link | 9,307 | 3,703,952 | 938,474 |
| Repeated duplicate function elimination | 8,124 | 3,580,726 | 930,701 |
| Default `-Oz` | 4,674 | 3,359,844 | 968,001 |

All three data sections measure 677,589 bytes. Each still has three
complete CSSPropertyID name sequences. Compared with the deduplicated
module, the default saves 220,882 raw bytes and costs 37,300 compressed
bytes. Keep both columns when deciding whether a source change helped.
The browser's final link can change this ranking.

All 26 export names and kinds matched. The default optimizer dropped
the WASI `fd_seek` import. Neither mode added imports. Both optimized
outputs passed the same seven width checks as the compact input.
The first five cover child selectors with inactive hover, custom
properties, inherited variables with calc, important declarations and
a URL value. The last two check initial widths with keyframes and
transitions. Animation playback and browser-wide equivalence remain open.

The compact Base comparison was 2,110,854 bytes raw and
579,526 bytes at Brotli 11. It drops property support and returns a
non-fixed width for the same inputs. Use Base only to catch accidental
dependencies on optional capabilities.

## Verified targets before Binaryen

- The 9,307 defined functions occupy 3,011,449 bytes including the code
  section's count and function lengths. Each body was assigned once by
  the first recognizable namespace in its demangled name. Inlining
  changes attribution. Library symbols include project-specific types.
- The data section contains three copies of the 826 CSSPropertyID debug
  names, lengths and pointers at 20,509 bytes each. CSSValueID has one
  20,882-byte copy. Keeping one copy of each would remove 41,018 bytes
  of duplicate table payload before code and alignment costs. The probe
  formats errors, so check the browser's own retention paths too.
- All 12 default sheets occur verbatim once, totaling 184,836 bytes.
  Keep the original text, parser mode, source positions and lazy media
  sheet selection. Brotli already compresses this material.
- Calls from [animations.rs](../../../crates/style/style/src/engine/animations.rs)
  use computed CSS values for keyframe endpoints and transitions.
  The 120,997 bytes attributed to computed declarations serve these
  paths even when the caller only requests a width. Keep those semantics.

## First full-registry implementation

The same compact input fixture and toolchain produced a new standalone
module with SHA-256
`1aa82c63bd6c415b507e14069ce4f621e106cb7043d723df33fe91f86f8c10d0`.
Both builds include the animation slot fix. The comparison isolates the
combined source changes, without attributing the whole difference to any
single edit.

| Mode | Raw bytes | Raw saved | Brotli 11 bytes | Brotli saved |
| --- | ---: | ---: | ---: | ---: |
| Compact link | 3,590,391 | 113,561 | 931,556 | 6,918 |
| Repeated duplicate function elimination | 3,469,008 | 111,718 | 923,136 | 7,565 |
| Default `-Oz` | 3,248,546 | 111,298 | 960,191 | 7,810 |

**Observed.** Before Binaryen the data section fell from 677,589 to
584,373 bytes. The code section fell from 3,011,449 to 2,991,173 bytes.
The library and container group fell by 12,063 bytes, with some growth
in callers. A generic function's symbol size overstates what one call
site can save. Prefer changes that remove temporary work as well.

**Verified.** The full property debug spelling sequence occurs once.
The [property and keyword index](../../../crates/style/style_model/src/hash_tools.rs)
uses occupancy and rank for the original gperf keys. Serialization shares
lowercase lookup bytes and retains mixed-case spellings separately.
[Shorthand metadata](../../../crates/style/style_model/src/property_metadata.rs)
now supplies ordered borrowed slices. The owning Vec API remains available.
Rule collection borrows ordered RuleSets for cascade layers and CSS
functions. Special buckets are already part of RuleSet::AllRuleData, so
a nonempty special bucket rules out an ordinary signature immediately.

The targeted native run passed 50 tests. A separate comparison against
the previous source matched the IDs and Debug strings for 826 properties
and 1,165 keywords, and the shorthand order for every property. The seven
width checks passed for all three output modes. The compact module also
matched the previous compact output on six additional inputs covering
layers, CSS functions, shorthands, mixed case and relational selectors.

**Open.** This batch has no integrated browser size measurement, playback
trace, screenshot comparison or timing distribution. The raw and
compressed stretch targets remain open. Prioritize the largest remaining
shared parsing and application routines after measuring the browser link.

## Sharing code across generic instantiations

This pass compares the preceding full-registry build with compact module
`d786c6cb0e4750640582a0cf1bfe1d69fd774e94bbe08a5a90b547f3677cfbe6`.
The fixture, compiler, enabled components and post-link modes stayed the
same. Savings in this table are incremental.

| Mode | Raw bytes | Raw saved | Brotli 11 bytes | Brotli saved |
| --- | ---: | ---: | ---: | ---: |
| Compact link | 3,533,872 | 56,519 | 929,170 | 2,386 |
| Repeated duplicate function elimination | 3,413,905 | 55,103 | 920,865 | 2,271 |
| Default `-Oz` | 3,196,934 | 51,612 | 958,344 | 1,847 |

Distinct closure types specialized several large functions. Count named
bodies in the compact link to locate the duplication. Only compare final
artifacts for delivery savings. Inlining and helper functions affect the
rest of the module.

| Function | Bodies before → after | Body bytes before → after |
| --- | ---: | ---: |
| CSSMathExpressionNode::Evaluate | 15 → 1 | 28,185 → 2,840 |
| CSSMathExpressionNode::ToCalculationExpression | 3 → 1 | 2,641 → 1,078 |
| CSSMathExpressionNode::ToCalcValue | 3 → 1 | 1,528 → 706 |
| MarkAsCoveredByBucketing | 9 → 1 | 2,552 → 897 |
| ConsumeRuleListWithParser | 5 → 1 | 3,492 → 580 |

[CSS math](../../../crates/layout/layout_style/src/css/css_math_expression_node.rs)
borrows the resolver as a trait object. Only length leaves call it. The
first three arguments fit in stack scratch for operations of arity up to
three. Larger operations use a vector. Both paths preserve operand order
and propagate errors even after a NaN. The two tokenizers still have their
own token loops and share argument validation and expression construction.
The rule parser calls its callback once per accepted rule. Custom property
lookups share the UTF-16 decoder and retain the long-name fallback.

All three modes matched their preceding import and export names and
kinds. Each passed the 13 existing width checks and 18 additional probes
covering arity, variable replay, selectors and UTF-8 names around the
256-byte boundary. Four probes expect a non-fixed width for advanced math
functions already gated at the production property boundary. The native
run covered 39 tests including all eight math integration tests. One old
assertion also failed in the prior test binary. Chromium's
[scope handling](https://github.com/chromium/chromium/blob/main/third_party/blink/renderer/core/css/rule_set.cc)
attaches scope boundaries to child rules. The corrected test passed with
three rules and checks both boundary texts and the absence of separate
class buckets for them.

A small Node timing check used 48 rules with custom properties, calc and
max. Each call parsed the sheet, assembled the engine, recalculated style
and returned 48px. An initial pair of runs gave 3.77 and 3.86 ms per
call. With two instances per version and balanced ordering over 20 batches
of 25 calls, the baseline batch medians were 3.76 and 3.91 ms, and the
new medians were 3.69 and 3.73 ms. The direction varied across runs.
Browser timings and integrated size remain open.

## Embedded sheets and typed keyword tables

The next full-registry compact module has SHA-256
`935d15e63c42a7723b8bd0156bff78d69aedfdfe2b8c7d048b62b6cece2bd56a`.
These savings are relative to the preceding generic instantiation pass.

| Mode | Raw bytes | Raw saved | Brotli 11 bytes | Brotli saved |
| --- | ---: | ---: | ---: | ---: |
| Compact link | 3,424,172 | 109,700 | 926,514 | 2,656 |
| Repeated duplicate function elimination | 3,304,418 | 109,487 | 918,421 | 2,444 |
| Default `-Oz` | 3,090,425 | 106,509 | 955,283 | 3,061 |

The default data section shrank by 92,944 bytes and the code section by
13,574. The [resource packer](../../../crates/style/sheets/user_agent_sheets/build.rs)
encodes 184,836 CSS bytes as 92,110 bytes plus 508 bytes of dictionary
text, excluding slice headers and decoder code. It checks all 12 original
byte sequences. The renderer expands a sheet only when populating its
existing cache. The parser still sees all comments, whitespace and source
positions. The cost includes a transient decode buffer on a cache miss.

The parser now compares typed IDs directly. Comparing the tables against
the earlier source matched 870 entries in 254 keyword lists, 151 named
colors and 376 language and script tags. Fifty focused native tests passed.
All modes preserved their external interfaces and passed the 31 existing
width probes. The compact and default modes matched the prior default
on 28 additional CSS supports conditions. The generator's keyword mapping
was checked locally. Regeneration from Chromium requires its generated
Blink sources, which were unavailable here.

For the same 48-rule workload, two balanced runs with reversed instance
order gave baseline instance medians of 3.74–4.35 ms and candidate
medians of 3.84–4.34 ms. The ordering changed across runs. These timings
do not establish a speedup or measure the first sheet cache miss.

Against the first full-registry baseline the default raw size is down
269,419 bytes (8.02%) and Brotli is down 12,718 bytes (1.31%). This is
a standalone measurement. Keep it separate from browser delivery and from
the cost of assembling an individual engine.

## Measuring a branch through assembly

The standalone host still parses runtime CSS, collects author sheets,
synchronizes rules, matches, recalculates and reads the published width.
The [sheet assembly](../../../crates/style/sheets/README.md) supplies a
borrowed prefix for both normal recalc and on-demand style. Use the same
six instances for both builds, with the first argument of
`StyleSheetEngine::new` set to either the default UA implementation or
`None`. The full build uses `StyleComponents::default()`. Both have the
full property registry. Omitting the prefix changes browser defaults,
including element display and margins. Keep the default in the browser.

| Link | Assembly | Raw bytes | Brotli 11 bytes |
| --- | --- | ---: | ---: |
| Compact | Default | 3,425,085 | 926,642 |
| Compact | Without UA | 3,315,410 | 893,278 |
| Compact | **UA delta** | **109,675** | **33,364** |
| Default `-Oz` | Default | 3,090,330 | 955,801 |
| Default `-Oz` | Without UA | 2,981,679 | 923,281 |
| Default `-Oz` | **UA delta** | **108,651** | **32,520** |

After `-Oz`, the full assembly uses 95 fewer raw bytes and 518 more
Brotli bytes than immediately before this split. The default behavior
still requires the UA implementation. Each of the four artifacts returned
the same 31 widths and the same results on 28 supports conditions.
Import and export descriptors matched within each link mode, including
against the preceding full build. Five native Style tests and three
dependency checks passed. These probes do not exercise browser rendering
or establish equivalence when the UA prefix is omitted.

Of the 109,675 compact bytes, 101,800 are in the data section and
7,821 in the code section. The remaining 54 belong to other sections
and headers. All 12 packed CSS streams are present in the full data
section. None remain in the author-only data section. Two reference-count
destructors for the trait object remain in the compact code section. The model can still parse
and match sheets supplied by a custom provider. The default compact link
grew by 913 raw bytes and 128 Brotli bytes over the pre-split build.

### Where the rest of the full link lives

Assign each compact function body and its length field once by its first
demangled namespace. Inlining and specialization can move work between
rows. Shared library code includes project-specific instantiations.
These rows describe linked bytes. Only the paired builds above measure
the marginal contribution of an implementation.

| Group | Full bytes | Without UA bytes |
| --- | ---: | ---: |
| Rust libraries, hashbrown and smallvec | 774,283 | 771,133 |
| Property, selector and value parser | 489,102 | 489,102 |
| Resolver, cascade, builder and adjustment | 465,500 | 465,500 |
| Sheet model, CSSOM, collection, sync and assembly | 224,772 | 224,426 |
| Computed values and geometry | 189,213 | 189,213 |
| Style parent, traversal, recalc and animation update values | 173,867 | 173,507 |
| Shared project contracts and utilities | 146,864 | 146,864 |
| Matching, selector core and container queries | 126,239 | 126,239 |
| Computed declaration serialization | 120,962 | 120,962 |
| Invalidation and rule changes | 87,578 | 87,578 |
| Style model and IDs | 54,673 | 54,673 |
| Built-in sheet implementation | 4,309 | 0 |
| Probe | 2,461 | 2,461 |
| Other and unclassified functions | 60,949 | 61,293 |
| Data section | 489,557 | 387,757 |
| Headers, code count and other sections | 14,756 | 14,702 |
| **Total** | **3,425,085** | **3,315,410** |

- 🟢 The sheet parent accounts for 392 bytes under its own namespace.
  Collection has 4,214, synchronization 5,246, CSSOM 14,695 and
  `style_sheets` 200,225. That last package still contains parser
  machinery (68,453) and rule-set code (35,140).
- 🟡 The top-level `style` namespace has 164,263 bytes. Its
  `RecalcElements` symbol alone has 58,932 and `UpdateActiveStyle` has
  17,346. The injected recalc engine schedules traversal. The parent still
  handles element work and publication. The [coordinator measurement](#isolating-the-coordinator) below
  separates the external entry and its runnable host.
- 🟡 For the next assembly comparison, isolate CSS animation updates
  including missing keyframe endpoints and transition comparisons. These
  call [computed value serialization](../../../crates/style/style/src/engine/animations.rs)
  during recalc. Check for surviving consumers before attributing any of
  the 120,962 bytes to animations.
- 🔴 The standalone host calls `ParseCSSIn` itself. Replacing the sheet
  provider alone cannot isolate the parser. Measure parsing separately
  from recalc with equivalent typed inputs and account for the code and
  data used to produce those inputs.

## Isolating the coordinator

Use the same Rust entry point in two links for each registry. The
[constructor](../../../crates/style/style/src/engine.rs) receives the
document, environment, Unicode service and all six components as external
instances. Font services and tracing are absent. The entry calls
[RecalcStyle](../../../crates/style/style/src/engine/lifecycle.rs), reads
the computed width published on node 3 and calls `DidDetach`. It directly
calls neither `ParseCSSIn` nor any default subengine constructor.

- **External** measures the linked footprint of that entry, including
  reachable runtime code, data and toolchain exports. This link accepts
  a borrowed Rust input structure. It requires a Rust host with compatible
  types and memory. It alone cannot run from JavaScript with a width value.
- **Runnable** adds the four-node host and concrete instances. The sheet
  engine collects an empty list with no UA prefix and synchronizes it via
  `RebuildAll`. Invalidation marks the whole tree. Recalc visits every
  child. The resolver builds inherited styles, applies one supplied fixed
  width on the target and returns the initial viewport style. There are no
  matching rules or query containers. This probe tests orchestration and
  publication. The browser still uses its normal implementations.
- **Base** selects the existing empty property registry with
  `RECHROM_CSS_CORE=1`. **Full** retains the full property registry.
  Both omit the standalone author's CSS parsing call. The earlier
  2,110,854-byte Base included parsing and default components.

| Registry | Host | Compact | Compact Brotli 11 | Default `-Oz` | `-Oz` Brotli 11 |
| --- | --- | ---: | ---: | ---: | ---: |
| Base | External | 1,309,735 | 389,105 | 1,183,390 | 399,478 |
| Base | Runnable | 1,456,046 | 425,742 | 1,307,610 | 438,171 |
| Full | External | 2,192,238 | 608,138 | 1,985,821 | 626,671 |
| Full | Runnable | 2,340,083 | 641,914 | 2,110,473 | 661,971 |

The runnable links check that all three elements resolved, invalidation,
viewport resolution and sheet synchronization ran, and six detach
callbacks fired. The tests read the result from the document on each call
for nine input widths including zero and fractional values. Neither pair
measures the marginal cost of adding Style to a complete browser.

### Why the coordinator retained CSS before source extraction

The compact Base link has 3,969 defined functions. Following direct calls
from the exported entry reaches 3,137 of them, accounting for 1,001,198
bytes including function lengths. The rest includes functions called
indirectly, exports and runtime support. Direct calls in the linked module
confirm these paths after inlining.

```text
RecalcStyle → RecalcStyleForDocument → UpdateForStyleRequest
  ├── ParseSheet / ParseCSSWithMode
  ├── RecalcElements → ParseSampledInterpolations → ParseDeclarationList
  └── RecalcElements → EvalSet → EvalQuery → … → ComputeValue
```

See [inline style sheet handling](../../../crates/style/style/src/engine/sheets.rs)
and [element recalc](../../../crates/style/style/src/engine/recalc.rs).
With the full registry, pending animation updates also call
`CalculateAnimationUpdate` and `ComputedValueText`. Computed declaration
serialization accounts for 120,962 compact bytes by namespace in that
link and zero in Base. For a smaller Base, investigate the direct parser
paths first. Compilation keeps these paths available even when the
four-node document supplies no sheets.

Attribution of compact external links, in bytes, using the same symbol
grouping as above. Each column includes all module sections.

| Group | Base | Full |
| --- | ---: | ---: |
| Rust libraries, hashbrown and smallvec | 362,626 | 529,285 |
| Data | 196,681 | 314,429 |
| Parser | 155,846 | 471,570 |
| Style parent, traversal, recalc and animation update values | 136,185 | 170,765 |
| Computed values and geometry | 94,812 | 106,091 |
| Sheets and CSSOM | 93,154 | 155,440 |
| Shared contracts and utilities | 84,360 | 108,072 |
| Resolver, cascade, builder and adjustment | 43,871 | 56,332 |
| Selectors, matching and containers | 37,434 | 41,411 |
| Model and IDs | 32,167 | 40,542 |
| Invalidation | 7,751 | 8,242 |
| Computed declaration serialization | 0 | 120,962 |
| Other functions and sections | 64,848 | 69,097 |
| **Total** | **1,309,735** | **2,192,238** |

## Moving source parsing behind the engines

The [coordinator](../../../crates/style/style/src/engine/active_sheets.rs)
still selects work from dirty flags, retains owners, checks revisions,
merges invalidation inputs and publishes computed styles. The six
top-level slots stay in place. The default registry and the default
browser assembly still include every selected capability.

| Branch | What changed |
| --- | --- |
| 🟢 [Sheet sources](../../../crates/style/sheets/sheet_sources/src/lib.rs) | The sheet branch supplies the implementation for style element text, typed source fallback and live CSSOM edits. The document retains its weak cache. The rule synchronizer parses media text on cache misses. |
| 🟢 [Deferred declarations](../../../crates/style/style_sheets/src/parsed_style_sheet.rs) | The sheet parser supplies its declaration function when creating shared lazy state. Existing rules read the same source, offset, context and allocator. One function pointer is stored per shared state. |
| 🟢 [Selector dependencies](../../../crates/style/invalidation/invalidator/src/engine.rs) | Invalidation scans typed selectors or reparses a legacy projection on a cache miss. The document controls cache ownership and scope order. |
| 🟢 [Value resolution](../../../crates/style/resolve/resolver/src/engine.rs) | Ordinary elements and generated pseudos lend animation and transition maps to the resolver. The resolver also parses legacy link colors and resolves borrowed batches of SVG lengths. |
| 🟡 Registered properties and animation serialization | With a full property registry, both still reach the variable token replay parser. |

The external entry is unchanged. The runnable adapter selects no sheet
source engine, supplies no author sheets and reports unsupported inputs
for sampled styles and SVG lengths. The default probe still takes runtime
CSS and supplies the ordinary implementations. Each row compares the
same entry, registry and post-link mode before and after the split.
All sizes are bytes.

| Assembly | Previous raw | Raw | Saved raw | Previous Brotli 11 | Brotli 11 | Saved Brotli |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| External Base compact | 1,309,735 | 929,537 | 380,198 | 389,105 | 279,968 | 109,137 |
| Runnable Base compact | 1,456,046 | 1,171,955 | 284,091 | 425,742 | 346,229 | 79,513 |
| External full registry compact | 2,192,238 | 1,890,419 | 301,819 | 608,138 | 526,607 | 81,531 |
| Default standalone compact | 3,425,085 | 3,428,407 | -3,322 | 926,642 | 926,578 | 64 |
| External Base `-Oz` | 1,183,390 | 839,992 | 343,398 | 399,478 | 288,420 | 111,058 |
| Runnable Base `-Oz` | 1,307,610 | 1,051,602 | 256,008 | 438,171 | 356,033 | 82,138 |
| External full registry `-Oz` | 1,985,821 | 1,644,645 | 341,176 | 626,671 | 521,547 | 105,124 |
| Default standalone `-Oz` | 3,090,330 | 3,090,650 | -320 | 955,801 | 955,737 | 64 |

### Reachable code in the Base registry

The compact external module dropped from 3,969 to 2,921 defined
functions. The first-namespace attribution below includes function
lengths. Inlining affects the groups. They are diagnostic categories.

| Base, compact external | Before | After |
| --- | ---: | ---: |
| Parser | 155,846 | 29,553 |
| Sheet model, CSSOM and sheet engines | 93,154 | 33,130 |
| Style parent, traversal and recalc | 136,185 | 129,877 |
| Rust libraries, hashbrown and smallvec | 362,626 | 297,776 |
| Data section | 196,681 | 165,456 |
| Other functions and sections | 365,243 | 273,745 |
| **Total** | **1,309,735** | **929,537** |

The linked direct-call graph from the external Base entry still reaches
`RecalcElements`. The former paths to `ParseSheet`, `ParseCSSWithMode`,
`ParseSampledInterpolations`, `ParseDeclarationListForLazyStyle` and
selector pseudo parsing are gone. Remaining parser code includes the
tokenizer, media feature lookup and CSS value operations. Numeric
safe-area environment values retain their original px tokens without
parsing a synthetic custom-property declaration.

In the full registry, investigate the following paths together. The
property registry processes initial values for registered properties.
Animation serialization also needs token replay to resolve variables.

```text
UpdateForStyleRequest
├── UpdateDeclaredProperties → FromRule → ParseTokens
└── UpdatePendingCSSAnimations → CalculateAnimationUpdate
    └── ResolveSerializationValue → ComputeSerializationValue
        └── ComputeWithRegistry → ResolveName → ParseTokens
```

On the full-registry external link, filtering only the first edge in
the compact direct-call graph removes 39,817 reachable function bytes.
Filtering both removes 432,804. This is a graph sensitivity check.
Indirect calls, shared roots and optimizer decisions still require
a real paired build before claiming savings.

All 204 native Style tests passed. Four package and boundary checks also
passed. In both compact and optimized modules the runnable probe verified
nine width inputs, traversal, viewport resolution, synchronization and
detach. The default standalone probe matched the prior build on 59
existing cases and ten additional cases covering safe-area substitution,
media, pseudo selectors, declarations and layer order. The Wasm export
descriptors matched and there were no new imports. The Rust embedding API
changed. Custom sheet engines must supply the source and media methods.
Custom resolvers must handle samples, link colors and SVG lengths. See
[the constructor example](../../../crates/style/sheets/README.md).
Browser integration and frame timings were not measured here.

## Work and follow-up measurements

| Priority | Work | Evidence to collect before keeping it |
| --- | --- | --- |
| 🟢 P0 | Freeze the full build and two post-link modes | Same inputs, exports, feature set, optimizer and compression |
| 🟢 P1 | Share enum formatting and compact immutable metadata | Remaining copies, raw and Brotli deltas, identical output for every ID |
| 🟢 P2 | Reduce repeated collection code in style updates | Fewer retained specializations and no extra allocation or traversal |
| 🟡 P3 | Share repeated parsing and property application logic | Equivalent accepted tokens, computed styles, invalidations and timing |
| 🔴 Hold | Remove CSS modules, animation serialization or default sheets | Changes the workload or supported behavior |

### P1. Consolidate data with an exhaustive comparison

1. Locate surviving tables after the production optimizer. Start with
   [CSSPropertyID](../../../crates/base/style_values/src/css_property_id.rs).
   Share one out-of-line formatting implementation per enum. Keep the
   discriminants, public types and exact Debug output, including alternate
   formatting and error messages. Keep the enum declaration as the source
   of names. Check all 826 property IDs and 1,165 value IDs. Avoid a
   second hand-maintained spelling list.
2. [CSS keyword lookup](../../../crates/style/style_model/src/css_value_keywords.rs)
   has two differently ordered string pools and a 10,936-entry i16 lookup
   table. Check whether a single canonical backing store can serve both
   directions while preserving the public Value layout, offsets and
   returned IDs. Abandon that change if consumers require incompatible
   offsets. Keep constant-time lookup and compare hits, misses, embedded
   NULs, case, aliases and parser modes against the current implementation.
3. In [property metadata](../../../crates/style/style_model/src/property_metadata.rs),
   inspect MatchingShorthands first. Use shared ordered slices internally
   for identical lists. Preserve exposure filters, logical property order
   and shorthand indices. Keep the existing public return type where
   required. Measure table growth alongside code shrinkage.

### P2. Share operations where types and semantics already match

Start with [active sheet updates](../../../crates/style/style/src/engine/active_sheets.rs)
and rule invalidation. Rank the remaining map growth, vector collection
and iterator bodies after optimization. Group by actual key, value,
allocator, hasher and operation. Extract repeated cold collection loops
into concrete helpers accepting borrowed inputs. Retain specialized hot
paths. Inspect which call sites disappeared after linking.

Do not replace randomized hashing, change key equality or ordering, erase
ownership types, or copy trees to reduce the number of generic instances.
Compare sheet order, old and new rule identities, dirty targets, consumed
revisions and allocation counts on append, replacement and removal.

### P3. Consolidate common property logic

The full parser accounts for 492,550 bytes and resolution for 466,746
bytes before Binaryen. Keep each public engine and its injected children.
Start with structurally identical branches in
[property parsing](../../../crates/style/style_parser/src/property_parser.rs)
and [longhand application](../../../crates/style/resolve/style_builder/src/longhand_dispatch.rs).
Share cold tails and small immutable mappings. Keep custom setters,
inheritance, visited style and property-specific invalidation intact.
Avoid a generic bytecode interpreter or an extra virtual call per token.
Check generated Wasm to detect helpers inlined back into every arm.

## Acceptance and build budget

- Set a **stretch target** of 10% smaller raw and 5% smaller Brotli for
  the full standalone module against the default `-Oz` baseline. This
  means at most 3,023,859 raw bytes and 919,600 compressed bytes. Report
  both deltas independently. These targets are proposals. No per-item
  savings are additive. Verify both sizes again in the full Web app.
- Preserve CSS capabilities, provider contracts, exports, diagnostics
  and resource bytes. Count any new host code, sidecar or dictionary in
  the delivery total. Keep the default build mode unchanged for the
  source comparison.
- Reuse [existing lifecycle tests](../../../crates/style/style/src/document_style_engine_test.rs)
  and the standalone fixture. Compare full and incremental results for
  variables, shorthands, pseudo-elements, shadow trees, forced colors,
  sheet changes and interrupted updates. Check CSSOM text, dirty flags,
  changed-node sets and actual layout and paint invalidations. Compare
  sampled animations at fixed times, missing endpoints and transitions.
- Run the same headless pages with fixed fonts, viewport, DPR and clock.
  Compare DOM, computed values, screenshot pixels and traces. Measure
  cold start, parsing, full recalc, small edits and sheet replacement.
  Alternate baseline and candidate on the same machine. Establish noise
  from repeated baseline runs and investigate reproducible p50 or p95
  slowdowns, extra node visits or peak memory growth before merging.
- Batch related edits. Reuse one linked artifact per candidate for all
  post-link and compression comparisons. Rebuild Base after a boundary
  change or at final verification. Run the repository's validation tiers
  for the integrated change. Revert a failing batch independently.
