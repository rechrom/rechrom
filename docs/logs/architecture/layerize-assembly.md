# Layerize assembly and size measurements

[LayerizeEngine::new](../../../crates/layerize/layerize/src/layerize_engine/lifecycle.rs)
takes three [engine instances](../../../crates/layerize/layerize/src/layerize_engine/assembly.rs).
The widget selects them once. On each attachment the paint engine binds
the cc values, then the host creates a fresh tree and lends a layer
context to the new PAC. See the
[browser assembly example](../../../crates/browser/README.md).

| Responsibility | Status | Evidence |
| --- | --- | --- |
| Attachment and main host | 🟢 Verified | [Host test](../../../crates/layerize/layerize/src/layerize_engine/assembly_tests.rs) changes the committed color, retries after rejected initialization, exercises completed and abandoned leases, and attaches again. |
| Host layer updates | 🟢 Verified | The [presenter](../../../crates/browser/browser/src/page/synchronous_presenter/present.rs) supplies an observer through the public host constructor. It checks that tree updates precede layer selection and verifies the pixels across two document colors. |
| Commit preparation | 🟢 Verified | The same presenter observes rectangle collection on both commits. The host test covers no-root unwind and lease release. |
| Package ownership | 🟢 Verified | The [manifest checks](../../../crates/layerize/layerize/tests/layerize_boundary.rs) restrict the four leaf crates to their own direct parents. |
| PAC lifecycle | 🟢 Verified | [Presenter test](../../../crates/browser/browser/src/page/synchronous_presenter/present.rs) observes one root request, previous artifact identity, repaint, scroll input and destruction with the root still attached. It checks pixels with and without compositor input. |
| Paint chunk walk | 🟢 Verified | [PAC tests](../../../crates/layerize/layerize/src/layerize_engine/paint_artifact_compositor_tests.rs) observe the same artifact in the pending layer, no new walk on repaint, and one old layer on resize. |
| Layer merging | 🟢 Verified | On the same three overlapping chunks, the default produces one layer. A rejecting policy sees only the nearest candidates and leaves three layers in paint order. |
| Property tree construction | 🟢 Verified | [PAC tests](../../../crates/layerize/layerize/src/layerize_engine/paint_artifact_compositor_tests.rs) check the selected builder's host and sequence, skip construction on repaint and preserve a scroll node without a transform for an unpainted container. |
| Direct property updates and queries | 🟢 Verified | The selected engine reads composited scroll state and can reject a direct scroll update. PAC suppresses the next write when a full update is pending. |
| Tree publication | ⚪ Shared by design | PAC registers viewport IDs, orders layer attachment and finalization, sets the sequence number and publishes the root children. |
| Transform, clip and scroll conversion | 🟢 Verified | [Injected converters](../../../crates/layerize/layerize/src/layerize_engine/paint_artifact_compositor_tests.rs) run once per non-root node in the scroll fixture. The scroll converter changes horizontal scrolling. Both layers still use the same scroll node and its link to the contents transform. |
| Effect conversion | 🟢 Verified | An injected opacity converter changes the host's effect node during a full update and a direct write on the same tree sequence. |
| Render surface selection | 🟢 Verified | An injected policy keeps a one-layer opacity surface. Default policy tests cover text, video, a child surface and fast rounded corners. |
| Synthetic clips | 🟢 Verified | Nested rounded clips promote the outer effect to a surface. A single fast clip keeps its isolation ID across updates without a picture. |
| Mask selection | 🟢 Verified | An injected policy forces a picture on the same rounded clip. The mask follows the content, survives a second update and leaves the cache when the clip disappears. An empty group gets no picture. |
| Commit data | ⚪ Shared by design | The main host still supplies the cc tree used by `LayerContext` and `ProtectedCommitLease`. A custom host must preserve the allocation and wait for release. |
| Paint services | 🟢 Verified | [RebindPaint](../../../crates/layerize/layerize/src/layerize_engine/assembly_tests.rs) rejects the first initialization, binds an existing value owner on retry and checks pointer identity in ProxyImpl initialization, recording and the commit lease. |
| Layer pictures | 🟢 Separated | The picture layer resolves live offsets. The solid-color layer selects its background. Both send a borrowed source or a color to [IPictureRecordingEngine](../../../crates/layerize/shared/layerize_layer_tree/src/runtime/paint/picture_recording.rs). |
| Scrollbar rasterization | 🟢 Separated | [PaintedScrollbarLayer](../../../crates/layerize/shared/layerize_layer_tree/src/cc/layers/painted_scrollbar_layer.rs) decides when to rasterize and owns UI resource replacement. The delegate clears its repaint flags and the selected canvas returns the finished bitmap. |
| Shared Skia code | 🟡 Partial | Both default backends reach Skia. Replacing only one saves much less than replacing both. |

## Package ownership

The [family constructor](../../../crates/layerize/layerize/src/layerize_engine/lifecycle.rs)
takes a paint engine, a main host engine and a PAC engine. Each branch
assembles its own children. The two shared packages hold the layer tree
and commit protocol. The browser reaches the family through its facade.

[MainPaintEngine](../../../crates/layerize/main_paint/layerize_paint/src/lib.rs)
binds the picture recorder and scrollbar rasterizer to one service owner.
The layer tree declares the recording contracts used by its layers and
receives the selected instances. It has no dependency on the concrete
leaf crates. PAC accepts the same paint services and owns canvas publication.

[MainLayerTreeHostEngine](../../../crates/layerize/main_layer_tree_host/layerize_host/src/main_host.rs)
keeps the [update](../../../crates/layerize/main_layer_tree_host/layerize_layer_update/src/lib.rs)
and [commit preparation](../../../crates/layerize/main_layer_tree_host/layerize_commit_preparation/src/lib.rs)
instances across attachments. On a populated tree the host updates draw
properties, requests the ordered layer IDs and runs PaintContent. It
collects update rectangles before commit activation. The host controls
empty trees, frame numbering, unwind, protected leases and release.
See Chromium `cc/trees/layer_tree_host.cc` lines 424–503, 958–978,
1093–1125 and 1830–1837.

The following measurements are chronological. Each comparison uses the
toolchain and dependency set described in its section.

## First measurement with two engines

The link probe compared the Layerize sources at `bd931e29` and after the
change against identical cached dependencies. It exported `create` and
`destroy` for a boxed `dyn ILayerizeEngine` on `wasm32-wasip1-threads`
(Rust 1.98.0, opt-level 1, 16 codegen units, LTO off). The map retained
all seven layerizer methods. Each default host or PAC implementation
disappeared when its engine was supplied externally. The probe excludes
the caller's implementation. The tests above exercised the native path.

| Layerize composition | Raw bytes | Brotli 11 on raw bytes |
| --- | ---: | ---: |
| Before, both defaults | 2,692,650 | 694,696 |
| After, both defaults | 2,694,144 | 695,179 |
| Default host, external PAC | 2,078,309 | 555,162 |
| External host, default PAC | 2,610,775 | 673,317 |
| External host and PAC | 1,921,191 | 517,545 |

This isolated module includes shared dependencies. With both engines
external, the link map attributes 1,152,523 code bytes to Skia and 17,469
to the `layerize` crate. Measuring the browser's incremental cost requires
a separate browser link.

## Second measurement after injecting main paint

[IMainPaintEngine](../../../crates/layerize/main_paint/layerize_paint/src/lib.rs)
owns setup and standalone record conversion. The current
`MainPaintEngine::BindPaintValues` lets an implementation supply the existing cc value owner. Both recorders
and the main layer services obtain that owner from the same platform.

Both sides of this comparison rebuilt the four Layerize crates with the
flags above. The cached Wasm dependencies predate the animated image
metadata argument from `6516b7c1`. The probe used the matching older
signature and call in both temporary source trees. Native tests used
the current sources. Compare rows within this table only.

| Layerize composition | Raw bytes | Brotli 11 on raw bytes |
| --- | ---: | ---: |
| Before, external host and PAC | 1,924,361 | 520,462 |
| After, external host and PAC, default paint | 1,924,357 | 520,074 |
| After, all three engines external | 312,979 | 94,871 |
| After, external host and PAC, shared cc values and default conversion | 672,271 | 201,831 |
| After, external paint engine, default host and PAC | 2,645,297 | 687,010 |
| After, shared cc values and default conversion, default host and PAC | 2,648,981 | 687,537 |
| Before, all defaults | 2,722,796 | 704,459 |
| After, all defaults | 2,722,982 | 705,506 |

The smallest probe retains all seven `ILayerizeEngine` methods and
excludes the supplied implementations. It contains 3,651 code bytes
attributed to Skia. Adding only the default host brings Skia to 5,797
bytes. Adding only the default PAC instead brings it to 1,182,502 bytes.
The default paint engine alone brings it to 1,152,523 bytes. These paths
share code. Removing either one by itself from the full assembly frees
only the code the other path can do without.

## Keep the default host and PAC in the comparison

The third measurement isolates two children of
[MainPaintEngine](../../../crates/layerize/main_paint/layerize_paint/src/lib.rs).
A call from PAC into a cc layer can retain the layer's virtual methods.
Here, `GetPicture` reached the recording canvas and the scrollbar update
reached a raster target. That explains why removing the default cc paint
value owner alone had little effect.

The parent still prepares the input and controls frame order. PAC still
chooses full update, repaint or reuse. The children implement picture
recording and drawing into a scaled bitmap. They receive neither a host
nor a callback that can run the rest of the frame. The scrollbar canvas
moves its pixel buffer into the UI bitmap on completion.

The table uses the second measurement's toolchain and dependency versions.
All rows retain the default host, default PAC and Blink record conversion.
The first five rows share an externally supplied cc value owner. An
external implementation contributes no bytes to these isolated link
measurements. All required operations still have a receiver.

| cc values | Picture recording | Scrollbar rasterization | Raw bytes | Brotli 11 |
| --- | --- | --- | ---: | ---: |
| Shared, before | Built in | Built in | 2,648,981 | 687,537 |
| Shared | External | External | 1,481,751 | 399,535 |
| Shared | Default | External | 2,596,427 | 674,063 |
| Shared | External | Default | 2,599,868 | 677,322 |
| Shared | Default | Default | 2,647,727 | 687,625 |
| Default, before | Built in | Built in | 2,722,982 | 705,506 |
| Default, after | Default | Default | 2,721,295 | 704,551 |

The map still contains all seven Layerize methods, `UpdateCompositor`,
`TryFastPathUpdate` and the layer picture entry points. With both children
external, the map attributes 133,478 code bytes to Skia. With both defaults,
it attributes 1,182,502. The all-default raw module shrank by 1,687 bytes.
Report that change separately from the difference between configurations.

## Replace the paint chunk walk or just its merge policy

[PaintArtifactCompositorEngine](../../../crates/layerize/paint_artifact_compositor/layerize_compositing/src/artifact.rs)
keeps the selected walk across attachments. Each PAC owns the pending
layers of its own tree. A full update lends the current artifact and two
scroll collections to the walk. The result moves the new pending layers
and merged sticky transforms back to PAC. Only layers that retain the
artifact need another reference to it.

The [default walk](../../../crates/layerize/paint_artifact_compositor/layerize_compositing/src/third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor/layerization.rs)
processes chunks in paint order within effect groups. It consults the same
merge policy for blend mode decomposition and actual merging. After a
rejection it checks overlap before considering an earlier layer. Moving
that check into the policy would let a replacement reorder painted content.

These are isolated link results using the preceding probe's cached Wasm
dependencies, including its older animated image metadata signature.
The first three rows use the same external cc values, picture recorder
and scrollbar rasterizer. The default host and PAC remain in every row.
An external engine's implementation size is excluded.

| Walk | Merge policy | Raw bytes | Brotli 11 |
| --- | --- | ---: | ---: |
| Default | Default | 1,482,907 | 399,498 |
| Default | External | 1,476,018 | 396,943 |
| External | Supplied by the walk | 1,431,501 | 388,168 |
| All defaults before this change at `c3c8c1d4` | Built in | 2,721,295 | 704,551 |
| All defaults after this change | Default | 2,722,417 | 704,865 |

With only the merge policy external, the link map drops
`PendingLayer::Merge` and retains `LayerizeGroup`. An external walk also
drops `LayerizeGroup`. Both keep `UpdateCompositor`, `TryFastPathUpdate`
and `PropertyTreeManager::Finalize`. The **51,406 raw bytes** for the
walk already include the merge policy. The all-default probe **grew by
1,122 raw bytes and 314 Brotli bytes**.

## Replace property tree conversion while keeping publication in PAC

[PropertyTreeEngine](../../../crates/layerize/paint_artifact_compositor/layerize_compositing/src/third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor/property_tree/engine.rs)
receives the same host, layer list and clip client as the original Blink
manager. Each full update allocates one boxed builder. It borrows the live
state until PAC finishes both anchor passes. Repaint and direct mutations
do not allocate a builder. Direct updates and scrolling queries use the
same engine instance so a replacement can reject a direct change.

[PAC](../../../crates/layerize/paint_artifact_compositor/layerize_compositing/src/third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.rs)
registers the viewport and orders scroll creation. All declared scrollers
get scroll nodes. Only painted scrollers need transforms at this stage.
PAC matches old layers, assigns the returned IDs, closes the effect stack
and releases unused clips. It publishes the sequence number before asking
for conditional surface reasons, then publishes the child list before
resolving unpainted anchor containers. The default manager coordinates node conversion, synthetic masks and its
effect stack through its selected children.

The first three rows use the same isolated link probe, shared cc values
and external picture and scrollbar backends as above. The cached Wasm
dependencies still use the older animated image metadata signature. The
last two rows include all default implementations.

| Paint chunk walk | Property trees | Raw bytes | Brotli 11 |
| --- | --- | ---: | ---: |
| Default | Default | 1,484,500 | 400,379 |
| Default | External | 1,421,423 | 384,818 |
| External | External | 1,368,460 | 373,202 |
| All defaults before the property tree split | Built in | 2,722,417 | 704,865 |
| All defaults after the property tree split | Default | 2,724,061 | 705,611 |

Replacing property tree conversion removes **63,077 raw bytes** from
the isolated link. The map retains PAC's direct opacity entry point,
`TryFastPathUpdate`, `UpdateCompositor` and `LayerizeGroup`. It drops the
concrete manager's node conversion, direct transform write and finalization.
Replacing both children removes **116,040 raw bytes** including shared
dependencies. These figures exclude external implementations. The
all-default probe grew by **1,644 raw bytes and 746 Brotli bytes**.

## Replace node conversion inside the default property tree manager

[PropertyTreeEngine::new](../../../crates/layerize/paint_artifact_compositor/layerize_compositing/src/third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor/property_tree/engine.rs)
initially accepted [five instances](../../../crates/layerize/paint_artifact_compositor/layerize_compositing/src/third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor/property_tree/mod.rs).
Each builder borrows them from the selected engine. A direct write uses
the same matrix, opacity or cull rectangle implementation as a full build.
The converter can work on a borrowed cc node without access to PAC.

| Operation | Child | What stays in the manager |
| --- | --- | --- |
| Transform | `ITransformNodeEngine` | Resolve the parent and scroll parent, register the element, link scroll and transform IDs and publish frame ancestry. |
| Clip | `IClipNodeEngine` | Resolve clip ancestry and local space. Bind forward references to filter effects after the effect stack closes. |
| Effect | `IEffectNodeEngine` | Enter and leave effects in paint order, schedule masks and assign structural IDs. |
| Scroll | `IScrollNodeEngine` | Create ancestors and link painted translations. Ask the PAC client which nodes need composited scrolling. |
| Render surface | `IRenderSurfaceReasonEngine` | Count layer contributions, visit children before parents and propagate one layer for each child surface. |

The manager gathers layer count, text, video and child surface flags in
one scratch vector. It passes each effect's contributions to the surface
policy only after visiting that effect's descendants. The manager also
reads enclosing effect IDs directly from the stack and moves anchor data
into the transform tree after recording the container IDs.

These isolated Wasm links use the same cached dependencies and older
animated image metadata signature as the preceding probe. The first three
rows retain the default host, PAC and paint chunk walk. They use shared
cc values and external picture and scrollbar backends.

| Property tree selection | Raw bytes | Brotli 11 |
| --- | ---: | ---: |
| Default manager and five defaults | 1,483,673 | 399,974 |
| Default manager and five external children | 1,469,563 | 397,540 |
| External property tree engine | 1,421,378 | 385,101 |
| All defaults before the node split | 2,724,061 | 705,611 |
| All defaults after the node split | 2,723,234 | 705,649 |

With all five children external, the linker drops their implementations
but keeps transform, clip and scroll creation, effect switching and
finalization. The **14,110 raw bytes** exclude replacement implementations.
The **48,185 raw bytes** between the second and third rows include the
manager's remaining dependencies. Across revisions the all-default probe
shrank by **827 raw bytes** and grew by **38 Brotli bytes**.

## Select synthetic clips and mask layers

The sixth argument to `PropertyTreeEngine::new` is an `IClipSynthesisEngine`.
The manager walks the clip ancestors and applies the selected effects from
parent to child. It closes each effect after its content and publishes any
mask in the same layer list. PAC retains the cache across builds.

[ClipSynthesisEngine](../../../crates/layerize/paint_artifact_compositor/layerize_compositing/src/third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor/property_tree/clip_synthesis.rs)
handles axis alignment and asks an `IClipMaskEngine` to choose the mask for
an aligned nontrivial clip. The default checks the radii in clip space
and lets Skia normalize them. On exit, a shader clip or an empty group
still needs a stable isolation ID. Only a drawn picture mask needs a
destination-in effect. See Chromium `property_tree_manager.cc` lines
756–806 and 945–1213 and the [PAC tests](../../../crates/layerize/layerize/src/layerize_engine/paint_artifact_compositor_tests.rs).

These isolated `wasm32-wasip1-threads` links use `opt-level=1`, no LTO
and the preceding node probe's cached dependencies and image metadata
adaptation. The first four rows supply external picture and scrollbar
backends. Each probe links a Layerize constructor and destructor and
excludes external implementation bytes. It measures reachability rather
than the size of a browser release.

| Property tree selection | Raw bytes | Brotli 11 |
| --- | ---: | ---: |
| Manager with all six defaults | 1,484,505 | 400,140 |
| External mask selection only | 1,483,310 | 400,225 |
| External synthetic clip engine | 1,475,795 | 397,650 |
| All six children external | 1,461,660 | 395,245 |
| All defaults before the clip split | 2,723,234 | 705,649 |
| All defaults after the clip split | 2,724,130 | 706,111 |

The external synthesis probe drops **8,710 raw bytes** and **2,490 Brotli
bytes**. The link map retains clip traversal, effect switching and closing,
the paint chunk walk and the PAC update loop. Replacing only mask selection
saves 1,195 raw bytes but adds 85 Brotli bytes. The all-default probe
grew by **896 raw bytes and 462 Brotli bytes**.

## Assemble host updates and commit preparation in their parent crate

The isolated links use the preceding clip probe's flags and cached
dependencies, including the older animated image metadata signature.
The host comparisons share external cc values, picture recording and
scrollbar rasterization. External implementation bytes are excluded.

| Assembly | Raw bytes | Brotli 11 |
| --- | ---: | ---: |
| Full defaults before package split | 2,724,130 | 706,111 |
| Full defaults after package split | 2,720,608 | 705,028 |
| Both host children built in | 1,480,339 | 400,420 |
| External layer update | 1,454,436 | 391,815 |
| External commit preparation | 1,479,536 | 399,998 |
| Both host children external | 1,450,654 | 391,246 |
| All three top-level engines external | 312,467 | 95,344 |

The default link shrank by 3,522 raw bytes and 1,083 Brotli bytes. With
both host children external the map drops the selection and rectangle
walks. It retains PaintContent, ActivateCommitState, UnwindCommitState,
UpdateCompositor and TryFastPathUpdate. The smallest link keeps all seven
`ILayerizeEngine` methods. These probes measure linked code and exclude
the cost of any replacement engines.
