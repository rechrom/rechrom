# How do Flutter and WebKit get a drag into a Core Animation update?

**Verified in source.** Flutter can schedule the frame during touch delivery.
A standard Flutter scroll still needs new rendered output to change
what its surface shows. A separate unmerged prototype holds the main thread to
keep the transaction open. WebKit delegates the main viewport to a native
scroll view, so already available content can move before the web process
sends more pixels. These are different ways to meet different deadlines.

**Scope.** Source snapshots from Flutter `df2f99c347cf` and WebKit
`30221bde4cea`, plus explicitly identified proposals. These describe
source behavior. They give no measured latency for a released Flutter
app or the WebKit build on a specific phone. Our only device evidence is
the [existing Rechrom trace](iosurface-scroll-latency.md).

## Two deadlines during an ordinary finger drag

Time runs right. The vertical bar marks UIKit's normal CA flush. Late
surface arrival is illustrative for Flutter and observed for Rechrom.

```text
                     event          refresh          | later
Flutter              request frame  build -> raster..|..> assign image
Flutter draft        request frame  build -> wait -> assign |
WebKit               move viewport  adjust layers    | web work continues
Rechrom today        send input     pulse -> render..|..> assign image
Rechrom candidate    move plane     check geometry   | replace ready pixels
```

The first question is whether an input requests this update in time.
The second is whether the change that moves pixels reaches the layer
tree before submission. [UIKit](https://developer.apple.com/documentation/uikit/uiupdateactionphase/aftercatransactioncommit)
normally carries post-flush changes into a later update. A later system
completion deadline does not reopen the original transaction.

## Flutter on iOS

### What merged

[PR 191444](https://github.com/flutter/flutter/pull/191444) merged the
input and frame scheduling changes. It removed the extra pointer queue
and secondary callbacks. In [issue 191199](https://github.com/flutter/flutter/issues/191199)
the developers report that removing the queue alone could halve drag
cadence when the display link was repeatedly paused and rearmed.

1. [Touch delivery](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterViewController.mm#L1288-L1302) enters
   [FlutterEngine](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterEngine.mm#L372-L394) with a dispatch flag set.
   [Shell](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/common/shell.cc#L1301-L1328) runs synchronously on the UI runner when
   Dart reentrancy permits. UI and platform share a thread here. Raster
   work can still run elsewhere. [Gesture resampling](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/packages/flutter/lib/src/gestures/binding.dart#L605-L613)
   defaults to off.
2. [Drag handling](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/packages/flutter/lib/src/widgets/scroll_activity.dart#L392-L415) applies
   [physics and the offset](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/packages/flutter/lib/src/widgets/scroll_position_with_single_context.dart#L127-L133).
   [Changing pixels](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/packages/flutter/lib/src/widgets/scroll_position.dart#L386-L427) notifies listeners.
   A [viewport](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/packages/flutter/lib/src/rendering/viewport.dart#L708-L718) can mark layout dirty. A Dart
   scroll position is distinct from a native layer position.
3. [Animator](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/common/animator.cc#L265-L307) coalesces requests.
   [VsyncWaiterIOS](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/vsync_waiter_ios.mm#L18-L88) short-circuits only when
   the link was paused **and** a request arrives synchronously within
   event delivery. It arms the link and synthesizes timing for that
   request. [FireCallback](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/common/vsync_waiter.cc#L48-L100) still posts the
   callback to the UI task runner. An active link takes the normal
   [CADisplayLink path](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/VSyncClient.swift#L147-L202). It stays active
   across demand and pauses on an unused callback. Flutter does not
   run a whole frame inline on every touch. If the pipeline is full,
   [Animator retries](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/common/animator.cc#L109-L138) on another interval.
4. The [default selection](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/rendering_api_selection.mm#L32-L48) uses the
   [custom layer unless disabled](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterMetalLayer.mm#L378-L392). It
   implements a drawable interface over IOSurfaces. [Impeller](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/impeller/renderer/backend/metal/surface_mtl.mm#L265-L311)
   normally calls present from the command buffer's scheduled handler.
   Transaction presentation, main thread, capture and simulator branches
   differ. Metal scheduling, GPU completion and display are separate.
5. [FlutterMetalLayer](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterMetalLayer.mm#L325-L364) sends the image to
   the main thread when necessary and sets contents inside a transaction
   with actions disabled. Its texture time is recorded before that hop.
   The [drawable getter](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterMetalLayer.mm#L100-L116) returns zero and
   the presentation handler is unsupported. Neither provides scanout.
   [Resource selection](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterMetalLayer.mm#L240-L311) checks front GPU
   completion and prefers a free surface among three, then age. It can
   choose an in-use candidate. Rechrom's CPU writer must keep its own
   safe reuse checks.

**Native platform views.** The [embedder](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/ios_external_view_embedder.mm#L156-L174)
has a direct submit path when both current and preceding frames lack
native views. With views or during their removal it prepares overlays
and [submits together](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/ios_external_view_embedder.mm#L245-L300).
[PlatformViewsController](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/PlatformViewsController.swift#L399-L445) wraps
native transforms, surface presentation, removals and ordering in one
main-thread transaction. This protects relative alignment. It cannot
guarantee the current UIKit update. Two Rechrom pages aggregated into
one output are also distinct from native UIKit views in this example.

### What the experiments actually change

| Source | Mechanism | Evidence boundary |
| --- | --- | --- |
| [191388](https://github.com/flutter/flutter/pull/191388) | Poll Flutter tasks from the display link until a surface is presented or a guard expires. | Early proof of concept. The author distinguishes recognition delay from steady tracking. |
| [193073](https://github.com/flutter/flutter/pull/193073) | Restore CAMetalLayer, enable transaction presentation and delay submission using a layout callback. | Draft at `ee3153c62466`. [The loop](https://github.com/flutter/flutter/blob/ee3153c624660b2e6f67934c808bb9ab9a62ae6a/engine/src/flutter/shell/platform/darwin/ios/framework/Source/vsync_waiter_ios.mm#L109-L149) polls Flutter messages on the main thread until FrameSubmitted or a 100 ms guard. The guard is an upper bound in the loop condition, not a normal wait time. |
| [194189](https://github.com/flutter/flutter/pull/194189) | Process Flutter work in a dedicated run loop mode. | Proposed prerequisite. Does not demonstrate an independent latency fix. |
| [192794](https://github.com/flutter/flutter/pull/192794) | Blit IOSurface content into a native drawable for final presentation. | Closed without merge. [Discussion](https://github.com/flutter/flutter/pull/192794#issuecomment-5838588746) disputes reliable acceptance of later transactions under load. |

The [maintainer's observation](https://github.com/flutter/flutter/issues/110431#issuecomment-5382917211)
that manual flush often failed while tracking lowers its priority as a
fix. Apple [warns about premature submission](https://developer.apple.com/documentation/quartzcore/catransaction/flush%28%29).
An early second send, server receipt and inclusion in the same display
swap are three distinct outcomes. A wait can delay the native reference
in a side-by-side test. Measure absolute input-to-visible time on both.

## WebKit on iOS

```text
UI process    gesture allowed -> WKScrollView moves existing content
                                           |
                              scrollViewDidScroll
                                           |
                         coalesced visible-rect update
                           /                        \
               local scrolling tree               async IPC
               fixed / sticky positions             |
Web process                                   latest rect per page
                                              layout / tile coverage
                                                    |
UI process    reapply live geometry <---- returned layer + scroll trees
```

* **Input ownership.** [WKContentView](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/ios/WKContentViewInteraction.mm#L1728-L1755)
  distinguishes preventable touch events. It can [defer a native
  gesture](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/ios/WKContentViewInteraction.mm#L1979-L1994). Fast scrolling after
  authorization does not eliminate gesture recognition or cancellation.
* **Move.** [WKWebView](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/API/ios/WKWebViewIOS.mm#L234-L266) places the content
  view inside WKScrollView. [The main frame node](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/RemoteLayerTree/ios/ScrollingTreeFrameScrollingNodeRemoteIOS.mm#L138-L166)
  delegates root movement to it. [Nested scrollers](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/RemoteLayerTree/ios/ScrollingTreeScrollingNodeDelegateIOS.mm#L601-L616)
  can convert their own content offset to scroll coordinates, account for
  origin and distinguish user motion from a state update. A nested node
  can have a different owner from its parent.
* **Coordinate.** [Scroll callbacks](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/API/ios/WKWebViewIOS.mm#L2588-L2606) schedule
  [one visible-rect update](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/API/ios/WKWebViewIOS.mm#L3309-L3359) using CA phases.
  Late requests can be deferred. This bookkeeping happens after viewport
  movement. [WKContentView](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/ios/WKContentView.mm#L781-L804) invokes
  [WebPageProxy](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/Cocoa/WebPageProxyCocoa.mm#L2848-L2886), which can send an
  asynchronous update and adjust layers locally without a reply.
  [Delegated scrolling](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebCore/page/scrolling/ScrollingTree.cpp#L377-L401) updates the
  [current position and related nodes](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebCore/page/scrolling/ScrollingTreeScrollingNode.cpp#L541-L554).
  [Fixed](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebCore/page/scrolling/cocoa/ScrollingTreeFixedNodeCocoa.mm#L64-L79) and
  [sticky](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebCore/page/scrolling/cocoa/ScrollingTreeStickyNodeCocoa.mm#L64-L87) have their own
  constraints, positions and clipping.
* **Replenish.** [ViewUpdateDispatcher](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/WebProcess/WebPage/ViewUpdateDispatcher.cpp#L68-L99)
  retains the newest pending geometry per page and the oldest timestamp.
  [WebPage](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/WebProcess/WebPage/Cocoa/WebPageCocoa.mm#L5204-L5245) checks for stale geometry around
  navigation. [GraphicsLayerCA](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebCore/platform/graphics/ca/GraphicsLayerCA.cpp#L2041-L2058) requests
  [velocity-aware tile coverage](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebCore/platform/graphics/ca/TileController.mm#L676-L759). Memory
  pressure can shrink coverage to the visible area. Forecasting coverage
  changes what gets painted ahead, without predicting a displayed offset.
* **Reconcile.** [ScrollingTreeScrollingNode](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebCore/page/scrolling/ScrollingTreeScrollingNode.cpp#L78-L100)
  stores last committed and current offsets separately. A regular later
  commit does not reset the live offset from the snapshot. Explicit
  scroll requests have [separate IDs and stale response handling](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/WebProcess/WebPage/RemoteLayerTree/RemoteScrollingCoordinator.mm#L205-L259).
  [RemoteLayerTreeDrawingAreaProxy](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/RemoteLayerTree/RemoteLayerTreeDrawingAreaProxy.mm#L766-L786)
  commits the layer and scrolling trees and reapplies positions.
  The tempting [flush hook](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/RemoteLayerTree/RemoteScrollingCoordinatorProxy.h#L107-L113)
  is empty in the base. [The iOS subclass](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/RemoteLayerTree/ios/RemoteScrollingCoordinatorProxyIOS.h#L50-L159)
  inherits that implementation. [macOS](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/RemoteLayerTree/mac/RemoteScrollingCoordinatorProxyMac.mm#L302-L305)
  overrides it. This call site provides no evidence of a per-drag iOS flush.

## What to try in Rechrom

**Observed and derived.** Reuse the 597 recorded update rows. First means
first observed native movement within a drag, after recognition. The
remaining columns are medians in ms. For each row compute slack as
`(commitStart - windowDelivery) - (imageReady - pulse)`. This assumes the
same work duration and a fixed UIKit commit time if the whole image were
started at window entry. It even omits handoff. It is a sensitivity
calculation, not a replay.

| Motion | N | Host pan to CA start | Pulse to ready | Slack |
| --- | ---: | ---: | ---: | ---: |
| First | 86 | 0.0263 | 3.75 | -3.567 |
| Continued | 511 | 0.0375 | 3.26 | -2.988 |

Even the best slack was -0.612 ms. A clock substitution alone has no
support here. The [host](../../../crates/platform/platform_ios/ios/RCViewController.m)
already observes the update before CADisplayLink dispatch on iOS 18+.
The [input gate](../../../crates/browser/browser_app/src/page_runtime/input_frame.rs)
can defer a cancelable move. Keep this distinct from a sustained miss.
The [output](../../../crates/platform/platform_ios/ios/RCIOSurface.m) can
only assign a finished image today.

**Proposed first slice.** Start with a single scroll node, no fixed or
sticky descendants, stable clip and scale, existing valid pixels beyond
the viewport and resolved nonblocking ownership. Keep the Rechrom physics
owner. Before the event, publish eligibility and immutable bounds from
that owner. During input the same authority must be able to advance its
offset cheaply, without a blocking cross-thread call. This is the main
unproven engineering requirement. If the current worker is the only path
to an authorized offset, adding another callback will not supply it.

On iOS 18+ use the public [before-commit phase](https://developer.apple.com/documentation/uikit/uiupdateactionphase/beforecatransactioncommit)
only to apply already resolved geometry if needed. Keep the existing clock
for repaint and animation. Avoid a nested run loop, waiting for raster,
or copying WebKit's private CA phase methods.

```text
content origin B = 100     live scroll S = 112     translation = -12
older repaint B' = 108     live scroll S = 115     translation =  -7
```

The content coordinate at the viewport top stays 115 across the second
swap if the old plane was already at -15. Apply contents and B' - S in
one transaction with implicit actions disabled. Keep coordinates in
one space. Validate generation, coverage, clip, scale and scroll node.
Reject obsolete paints and reconcile hit testing with the visible state.
Keep the browser toolbar and embedded siblings outside this transform.
If ownership is uncertain, use the ordinary path. If coverage runs out,
preserve the last coherent state until replacement without double motion.

**Falsifier.** Record sample ID, authorization, offset publication, transform
write, raster origin and pre-flush state. A missed geometry deadline calls
for input ownership work. Timely transforms with delayed visible markers
point downstream. Test first movement, continued motion, reversal, a
prevented gesture, content replacement and scrolling under a fixed bar.
Require lower absolute latency with steady reference timing and no worse
motion tails, repeated frames, blank edges or hit-test drift. No such
experiment was run for this source review.
