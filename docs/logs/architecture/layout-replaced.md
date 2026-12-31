# Replaced elements in LayoutEngine

A host can install one engine to create an image or media box, update its
resources, measure the box and lay it out. The [public example](../../../crates/layout/README.md#replaced-elements)
uses only the Layout facade. The reference revision is `c3ce9f5c9`.

## Who selects the implementation

| Responsibility | At the reference | Current implementation |
|---|---|---|
| Host selection | Fixed registration inside the facade | [layout/src/lib.rs](../../../crates/layout/layout/src/lib.rs) accepts `LayoutOptions.replaced` or `RegisterReplaced` with an instance |
| One engine for both views | Registration allocated the default and the two slots exposed separate traits | [replaced_layout/src/engine.rs](../../../crates/layout/replaced_layout/src/engine.rs) registers one `Arc<dyn IReplacedLayoutEngine>` in both slots |
| Measure min and max widths | BlockNode returned directly and the registered Measure reached a trap | BlockNode lends the intrinsic geometry to the installed engine's `Measure` |
| Build the fragment | `layout_algo_replaced/src/replaced_layout_algorithm.rs` | [replaced_layout/src/algorithm.rs](../../../crates/layout/replaced_layout/src/algorithm.rs) builds the fragment and lays out media children |
| Validate assembly | A hand-built registry could mix different instances | [layout_base/src/layout_registry.rs](../../../crates/layout/layout_base/src/layout_registry.rs) checks identity before constructing the tree |
| Keep the box and its resource | Resident types in the shared base | [layout_base/src/internal/layout_replaced/objects.rs](../../../crates/layout/layout_base/src/internal/layout_replaced/objects.rs) keeps the same members and virtuals |

The grouping directory is `crates/layout/`. The direct package edges are
`layout → replaced_layout → layout_base`. The facade supplies a default
`ReplacedLayoutEngine` and the leaf keeps `engine.rs` and `algorithm.rs`
private. The host may deliberately leave both slots empty. Neither
`BlockNode` nor the tree builder creates a fallback implementation.
Table no longer imports the Replaced package in its object test.

The registry freezes the engine once. Tree objects borrow the same
instance through their retained factories, including after a layout
pass. For detached calls the active pass supplies the algorithm.
The engine holds no document-specific state. The tree retains each
`LayoutImageResource`, its current content and the dimensions used by
the next pass.

## Call paths

Source references use
[Chromium 6c1d401f](https://github.com/chromium/chromium/tree/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core).

1. In `loader/image_loader.cc:896` and `layout/layout_image_resource.cc:82`,
   the new content reaches the attached box. Rechrom's
   `persistent_tree_builder.rs` installs the first image. On a later
   notification `LayoutEngine::UpdateHTMLImageResource` compares natural
   dimensions before and after updating the resident object. A change
   invalidates intrinsic widths and layout. Equal dimensions only require
   paint invalidation.
2. `layout/layout_image.cc:139,191,208–221,393` handles resource changes,
   image density and natural dimensions. The selected factory handles
   updates, errors and broken images. Poster updates follow
   `layout/layout_video.cc:56,74,114`. These operations share the box
   created by the engine.
3. `layout/layout_input_node.cc:153` and `layout/block_node.cc:1329`
   read natural dimensions and aspect ratio. Rechrom's
   `LayoutInputNode::WithReplacedEngine` borrows the owner for these calls
   and for the intrinsic-width measurement.
4. `layout/block_node.cc:1010–1026` handles replaced widths before
   consulting the ordinary cache. `layout/replaced_layout_algorithm.cc:40`
   marks the fragment algorithm's min/max method unreachable. The engine
   therefore implements `Measure` directly. It sets both widths from the
   initial border-box inline size and preserves the dependency on block
   constraints. Orthogonal flow and the direct `ComputeReplacedSize`
   calculations stay at their original callers.
5. `layout/block_node.cc:175–176` and
   `layout/replaced_layout_algorithm.cc:24–38,70–105` dispatch layout
   and process children. The selected `Layout` constructs fresh builder
   state for that call. The package owns the `Measure`, `Layout` and
   `NaturalSizingInfo` trace names.

## Native checks

All 70 selected tests passed. There were 48 browser output and package
checks, nine image integration checks, one package example, three
dependency and source checks, three base package checks, five ladder
checks and one DevTools attribution test. The Table test target compiled.

The [Page regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages.rs)
installs an observing engine through `LayoutOptions`, drops the original
registry and uses an image as a min-content Flex item. The Page's Paint
service supplies the SVG document decoder. Updating `src` changes the
image width from 36 to 52 px. A replacement document then changes it
from 52 to 68 px. Both updates call the installed resource handler,
natural-size lookup, measurement and layout without creating another
image box. A clean update leaves creation, measurement and layout counts
unchanged. After Page destruction the observer has only its own reference.

The independent Rust host checks default, supplied, omitted and selective
registrations. It rejects a missing object slot, a missing algorithm slot
and two separately allocated default engines. It checks the reference
count after dropping the registries and engines.

The image integration suites cover responsive image selection, lazy
loading, Content-DPR, opacity, clipping, object-fit, visual overflow and
style changes. The Table object test needs the external Chromium files
`artifacts/cpp-reference/table-source-tree.*`, which are absent from this
checkout. The repository-wide source check for `#[path]` still has five
pre-existing exceptions recorded in the [Grid and Flex report](layout-grid-flex.md).
This run selected the dependency, module-tree and symbol checks.

```sh
cargo check --locked -p browser --lib
cargo test --locked -p browser --lib -- layout_output_tests:: installed_layout_algorithms_keep_their_performance_owner --test-threads=1
cargo test --locked -p browser --test responsive_images --test layout_image_opacity --no-fail-fast -- --test-threads=1
cargo test --locked -p replaced_layout --no-fail-fast
cargo test --locked -p layout --test dependency_boundary --test source_layout -- layout_module_trees_stay_inside_their_package layout_packages_do_not_pair_symbols_at_link_time only_the_facade_depends_on_layout_internals
cargo test --locked -p layout_base --features translation_in_progress --test package_contracts
cargo test --locked -p crate_ladder --test ladder -- layout_three_doors folders_are_groups_or_leaf_crates every_crate_has_a_tier_and_the_table_is_a_ladder dependencies_follow_the_ladder constraint_space_is_layout_internal
cargo test --locked -p browser_app --features cdp-diagnostics --lib -- layout_package_prefix_owns_stage_and_self_time_statistics
cargo check --locked -p table_layout --tests
cargo build --locked --profile iteration -p rechrom_app
```

### Browser comparison

A local fixture served two documents to headless Rechrom and Chromium
at 320 × 200 and DPR 1. Each document contained a Flex item with a PNG
whose natural width started at 46 or 78 px. A second resource added
28 px, CSS doubled the displayed height from 20 to 40 px, then the
original resource was restored. The script checked natural width,
three DOM rectangles and the complete RGBA frame at all four steps.

The earlier and updated iteration binaries matched Chromium in all eight
states with zero differing pixels. The observed spans were as follows.

| Package operation | Earlier | Current |
|---|---:|---:|
| NaturalSizingInfo | 332 | 332 |
| Measure | 0 | 60 |
| Layout | 21 | 21 |

The earlier binary performed the calculation inside BlockNode. The new
measurement spans show the operation crossing the engine boundary.
This trace demonstrates dispatch on the fixture. Release performance,
video poster replacement, pagination and orthogonal writing modes were
outside this comparison.

## Wasm footprint

The probe links a boxed `ILayoutEngine` retaining 14 methods. Base accepts
a supplied registry. Minimal installs Block, Inline and PrePaint. Full
selects the standard families, both Table children, SVG and Skia paths,
geometry services and the four query engines. The final variant changes
only `LayoutOptions.replaced`. All comparisons use this same host.
The external-registry modules were measured only for size. Node 24 created
and destroyed the engine twice in each of the five self-contained modules.

Measurements are bytes for one `wasm32-wasip1-threads` module. The compiler
was Rust 1.98.0 with tail calls, opt-level 1, LTO off, 16 codegen units,
panic abort and stripped symbols. Binaryen 125 applied
`wasm-opt --all-features -Oz --strip-debug --strip-producers`. Brotli
quality 11 compressed the optimized module.

| Composition | Linked | Optimized | Brotli |
|---|---:|---:|---:|
| Earlier base | 1,334,329 | 1,046,839 | 340,533 |
| Current base | 1,332,655 | 1,044,597 | 339,354 |
| Earlier minimal | 2,792,842 | 2,322,278 | 686,780 |
| Current minimal | 2,790,390 | 2,318,988 | 685,456 |
| Earlier full | 5,454,968 | 4,510,920 | 1,333,683 |
| Current full | 5,452,423 | 4,507,465 | 1,331,886 |
| Current full without Replaced | 5,443,633 | 4,500,845 | 1,330,777 |

The new full build is 2,545 bytes smaller after linking and 1,797 bytes
smaller after Brotli. Omitting Replaced saves a further 8,790 linked
bytes and 1,109 compressed bytes. These are whole-module differences.
The link map for the omitted build drops the concrete engine and fragment
algorithm. A registration function and base-owned code for image and
video objects remain reachable.

## Next boundary

`layout_algo_forms/src/registration.rs` creates a form object factory and
a separate fieldset algorithm in the same function. Trace legend positioning,
field sizing and fieldset child changes. Keep fieldset measurement and
layout paired, with control metrics and editor updates on their actual
object interfaces.
