# `interaction`: InteractionEngine

`interaction` is the Page-facing interaction engine. Each interactive
Page owns one `IInteractionEngine`. Leave `PageRendering::interaction` empty for a preview.
The Document still installs its frame lifecycle host and compositor work
runs independently of input dispatch. The Page supplies shared services through
`Bind(PageBinding)`, sends page-wide changes through `ApplyPage` and reads
focus, cursor and hit-test values through `Query()`. The scheduler borrows
`WidgetInput` from the engine. The input package admits packets and owns
coalescing. Page selects the rendering opportunity and compositor route.

## Assembling the interaction engine

`InteractionModule::default()` creates the browser's default `InteractionEngine`.
For a different implementation, pass `InteractionModule::new(Box::new(engine))`.
To keep the same engine and supply its parts, pass the instances in an
`InteractionComponents` value. Conversion constructs the engine immediately.
Page binds its widget clock and input preferences through `PageBinding::Widget`
before the first frame. An engine that has already handled standalone input
keeps its original queue. Outside a Page, construct the
engine directly with `InteractionEngine::new(components)` and call
`SetOutput` before attachment.

```rust
let components = browser::InteractionComponents {
    events: Box::new(browser::EventDispatchEngine),
    handling: Some(Box::new(browser::WheelEventHandlingEngine)),
    hit_testing: Some(Box::new(browser::HitTestingEngine)),
    scrolling: Some(Box::new(browser::ScrollingEngine::default())),
    focus: None,
    selection: None,
    editing: None,
    default_actions: None,
};
config.rendering.interaction = Some(components.into());
```

The example handles wheel input and dispatches DOM events. The full
`EventHandlingEngine` uses the same wheel path, including hit testing,
target latching, child frames and cancellation. Substituting it in the
example also routes keyboard events to the focused frame or the main frame.
The native widget binding uses the frame's scroll owners. Keyboard, mouse,
pointer and gesture dispatch can run without selection, editing, focus
navigation or default actions. Button state, hover and SVG pan stay with
the mouse manager. Focus navigation runs only when focus is bound.

`ISelectionEngine::BindPointerSelection` lends an `IPointerSelection` for
one input call. Its native implementation handles text selection, gesture
selection, drag and drop, and keyboard context menu placement. A frame
without this binding still dispatches the event to its DOM target. The
binding shares the live hit result and the current listener scope.

The widget consumes the queue's borrowed packet. Mouse and pointer conversion
iterate the original coalesced and predicted samples. Touch conversion
selects samples for each changed contact before invoking its handler.
Composition and committed text enter through `IEditingEngine::Input` in
the focused frame. Both paths share the synchronous listener scope and
result handling.

`IEditingEngine::HandleKeyboardEvent` receives a borrowed `KeyboardEditContext`.
Use `TakeEditCommands()` to consume the current key's commands once, before
reentering script. The default action engine handles popup input, form
tooltips and select-control commands. History activation still reaches
the Page when that engine is absent.

For programmatic focus, supply `EventDispatchEngine` and `FocusEngine` alone.
Host focus and blur use the same `IFocusEngine::Targeted` transaction as
script focus. A blur with no explicit target uses the focused element.
The transaction needs no widget input packet or fragment view. Without
a selection client, focus can still scroll the element into view. When
scrolling is installed, its engine can stop autoscroll before focus changes.

The widget asks `IFocusEngine::FocusedFrame` for the destination before
binding a key. With no focus engine, the main frame receives the key.
`IFocusEngine::BindInput` lends an `IInputFocus` during each input call.
Tab navigation, focus groups, access keys, mouse focus and gesture queries
share that binding. The focus engine supplies the listener scope and
resolves navigation again after script callbacks. The input managers own
neither the focus controller nor the document's focus state.

When a Document acquires focus navigation, `ISelectionEngine::BindFocus`
can return its `ISelectionFocus` client. The frame owns the client until
the Document is replaced and the focus transaction holds a weak reference.
The native client owns the connection to FrameSelection and FrameCaret.
During blur, `IEditingEngine` finishes composition and `IDefaultActionEngine`
resets select type-ahead and dismisses an open native popup. Omitted
engines receive no callbacks.

`DefaultActionEngine::default()` owns the Page's validation message client.
It checks the anchor after layout and dismisses the message on focus change
or early frame detach. Installing focus alone leaves form validation out of
the graph.

`IHitTestingEngine` finds the hit node and its local coordinates. For a
caret query, the native hit result asks the frame's `ISelectionEngine` to
resolve the DOM position. `PositionForPoint` borrows a `SelectionHit` for
the duration of the call. `CaretPosition` handles node boundaries, including
generated content and display locks. Without selection, both queries return
`None` while node and scroll-target queries remain available.

Drag overlays and pre-paint read the same selection engine. Its
`WithLayoutSelection` query lends the flat-tree traversal to Layout for one
commit. An absent selection engine yields an empty range, clearing any
pending highlight. Frames allocate native editor and IME state on first use.

Use the full graph for forms, native text input and scripted editing.
`InteractionComponents::default()` constructs all eight engines. A
size-sensitive embedder should name only the implementations it wants to link.

| Interface | Responsibility |
| --- | --- |
| `IEventDispatchEngine` | Required binding and trusted DOM event entry |
| `IEventHandlingEngine` | Widget packets, hover, cursor, timers and drag |
| `IHitTestingEngine` | Resident node and bounds queries, scroll targets and caret hit tests |
| `IScrollingEngine` | Frame scroll owners, scroll offsets, scrollbars and animation ticks |
| `IFocusEngine` | Host and script focus, page activation, autofocus, focus navigation and cleanup |
| `ISelectionEngine` | Pointer and focus selection, caret positions, selection handles, autoscroll, DOM ranges and text-control selection |
| `IEditingEngine` | IME, text state, caret appearance and document editing commands |
| `IDefaultActionEngine` | Activation, node defaults, select controls, popups, form validation and submission |

The graph is shared by the Page's frames and nested listener scopes. Attach
receives a borrowed `AttachedFrame`. Index any retained document state by the
frame id and retire it on detach. Do not retain a strong frame reference
inside a component. The EventHandler registration lives on the attached
document and holds the native source alive until detach. Listener scopes keep
the original script invocation and borrow the current layout without copying it.

During synchronous dispatch, `DispatchContext` borrows the active listener
turn. A `NodeActionContext` belongs to one event. Its native activation
state is created on first use and survives nested dispatch until completion.
The default-action engine can install a form controller for the document.
Without one, both Page and Window leave form history unregistered.

During DOM mutation, `ObservedDocument` lends the document the DOM already
has open. Use that reference directly. These callbacks cannot run script.
Subtree focus removal runs separately, before unlink, so blur listeners
can reenter. Selection, event handling and drag caret then process the
removal in that order.

The frame and scroll registries pin their membership across callbacks.
A reentrant attach or detach copies the affected registry's handles so
the current traversal can finish. Ordinary animation ticks and focus
queries borrow entries without building a frame list. Queued work owns
what it needs after the turn.

The graph controls dispatch. The native implementations still share Blink
frame state. For example, the native selection client and the editor share
the frame's selection endpoints. The widget owns its event queue. Omitting an interface
does not imply that every type in the corresponding crate disappears.
Measure the linked binary for the specific set of installed engines.

A preview-only embedder lets the linker discard those implementations.
A binary that can also create interactive Pages retains them even when
the current Page is a preview. Some shared code still serves passive
Documents, including event timing and viewport zoom.

`Attach` binds a Document to one frame. A frame's `Interaction` shares its
units and task queue across listener scopes. The attachment retains the
EventHandler source and the frame references that source weakly. Detaching
releases it even if a script still holds the old frame. The frame takes
`InteractionBinding`, `InteractionMutation` with its `TurnScope`, and
`InteractionQuery` reads. Web API form checks use the same live validation
service as style. No caller needs the units or the default action state.

The frame host supplies the lifecycle barrier before a hit test. Script
listeners run in the borrowed Window scope. Deliver `InteractionOutput`
synchronously in emission order so reentrant listeners observe each DOM
mutation and effect before the next step.

The facade coordinates eight units across nine subcrates. The extra
package, `interaction_input`, owns the widget input stream used by event
handling. Units keep their state across turns and receive document lifecycle
notifications from the facade.

## Ownership and call graph

```text
Page
 ├─ InteractionEngine
 │   ├─ Page units and output sink
 │   ├─ attached documents (services and EventHandler sources)
 │   └─ frame handles ──► shared FrameUnits and task queue
 └─ rendering opportunity and compositor routing
          │
          ▼
      WidgetInput (borrowed) ──► frame-aligned input queue
          │ dispatch
          ▼
      Apply(frame, mutation, TurnScope) ──► synchronous InteractionOutput
          └─ window listener ──► ApplyInTurn (nested frame callback)
```

The engine clones the frame handle before dispatch. A listener can detach
a frame or replace its Document. Never keep a frame table borrow, fragment
view or queue borrow across a callback. `TurnScope` lends the Document,
optional fragments and script invocation for one call. Only the outer turn
completes pending form submissions.

## Units

| Unit (crate) | Layer | Owns | Guarantees | Input (Chromium names) | May call |
|---|---|---|---|---|---|
| `EventHandlingUnit` (`interaction_event_handling`) | L1 | `MainThreadEventQueue`; `EventHandlerRegistry` (core/frame); mouse state (position, button, click count, click node); pointer capture; hover node; touch and gesture sequence; `DragController`; `AutoscrollController` | one input event in flight; every press ends in release or cancel; hover and capture nodes are connected or None | `HandleInputEvent`, `QueueInputEvent`, `DispatchRafAlignedInput`, `DragEnded`, `AutoscrollTick` | all units |
| `DefaultActionsUnit` (`interaction_default`) | L2 | open `<select>` popup; activation in progress; shown validation message; form submission in progress (`FormController`) | at most one open popup; `PopupClosed` matches it; pre/run activation paired | `HasActivationBehavior`, `LegacyPreActivationBehavior`, `RunActivationBehavior`, `DefaultEventHandler`, `DidSelectPopupOption` | Editing, Focus, EventDispatch, Output |
| `EditingUnit` (`interaction_editing`) | L2 | `FrameSelection`, `SelectionController`, `Editor` (undo, typing style), `InputMethodController` (composition) | selection is a valid range in the bound document; composition stays inside editable content; every edit leaves as `DOMMutation` with beforeinput/input | `HandleMousePress/Dragged/ReleaseEvent`, `HandleKeyboardEvent`, `InsertText`, `ExecuteCommand`, `SetComposition`, `CommitText`, `◇ FocusChangedObserver` | Focus, HitTesting, EventDispatch, Output |
| `FocusUnit` (`interaction_focus`) | L2 | `FocusController`: focused element and frame, window active/focused, sequential navigation start, last focus type | focused element is focusable, connected and in the bound document, or None; blur precedes focus | `SetFocusedElement`, `AdvanceFocus`, `FocusedElement`, `SetActive`, `SetFocused` | EventDispatch, Output, `┄▶ FocusChangedObserver` |
| `ScrollingUnit` (`interaction_scrolling`) | L2 | wheel latch; gesture scroll chain; `ScrollManager`, `MouseWheelEventManager` | at most one active gesture scroll; registry counts match live listeners; one ack per compositor wheel | `HandleWheelEvent`, `HandleGestureScrollEvent`, `LogicalScroll`, `HasBlockingWheelListener` | HitTesting, EventDispatch, Output |
| `EventDispatchUnit` (`interaction_event_dispatch`) | L3 | in-flight event stack and per-event dispatch flags (listener lists live on DOM EventTargets) | an event is never dispatched twice at once; author listeners run in their Window realm; defaults run after listeners, in path order | `DispatchEvent`, `DispatchSimulatedClick` | Window listeners, DefaultActions |
| `HitTestingUnit` (`interaction_hit_testing`) | L3 | `HitTestCache` and its layout generation | read-only over Layout; results valid only for the current layout generation | `HitTestResultAtLocation`, `SelectCursor`, `PositionForPoint`, `AdjustTouchTarget` | none (leaf) |
| `OutputUnit` (`interaction_output`) | L3 | `InteractionChromeClient` (◇ ChromeClient), `InteractionFrameClient` (◇ LocalFrameClient), `OutputSink` | emits each output to the bound sink immediately, in order; holds none across a call | `SetCursor`, `OpenPopupMenu`, `ShowValidationMessage`, `StartDragging`, `StartAutoscroll`, `BeginNavigation`, `SubmitForm`, `PushDOMMutation`, `PushStateMutation`, `PostToCompositor` | none (leaf) |

`interaction_input` owns the input event and packet types, gesture
detection, touch routing and frame-aligned coalescing. `interaction_output`
owns the output emitter and chrome client types. Both are leaf packages.

## Lifecycle

```text
  DOM change / document bind
          │
  InteractionEngine ──fan-out──▶ every unit: ◇ SynchronousMutationObserver
          ├─ DidBindDocument(doc)      all units reset for doc
          ├─ NodeWillBeRemoved(node)   EventHandling: drop hover/capture/click node
          │                            Focus: blur if the focused element is inside
          │                            Editing: move selection out of node
          │                            Scrolling: drop latch inside node
          │                            DefaultActions: close the popup of a removed <select>
          │                            HitTesting: invalidate cache
          ├─ DidChangeLayout(gen)      HitTesting: bump cache generation
          └─ WillDetachDocument        all units drop node references
```

Today (D1): `InteractionEngine::DidBindDocument` runs the bind step of every
unit in LocalFrame::DidAttachDocument's order and then registers the frame's
`FrameDocumentObserver` with the Document; the observer carries
`RemoveFocusedElementOfSubtree` (FocusUnit, before the removal, no DOM
borrow), `NodeWillBeRemoved` (Selection, then EventHandler, then the drag
caret) and `ElementRemoved` (PointerEventManager, then the wheel latch) to the
units in Document's order; `DetachFrame` unregisters it. A mutation applied from
a script turn lends it to the DOM (`MutationFocusTurn`), and the focus step
runs with that turn's listeners instead of the observer's. See the D1 row for
what is not yet covered.

## Crates

Browser and WebAPI depend on `interaction` alone within this family.
The facade coordinates the following subcrates. Each row lists its direct
dependencies inside this family, with the `interaction_` prefix omitted.

| Package | Depends on |
|---|---|
| `input`, `output` | none |
| `hit_testing`, `event_dispatch` | input, output |
| `focus` | event_dispatch, hit_testing |
| `scrolling` | event_dispatch, hit_testing, input |
| `editing` | scrolling, event_dispatch, input, output, hit_testing, focus |
| `default` | event_dispatch, focus, input, editing, hit_testing, output |
| `event_handling` | input, output, hit_testing, event_dispatch, focus, editing, default, scrolling |

`tools/crate_ladder` checks the allowed dependency directions and the public
facade in `interaction_three_doors`.

## Plan

Historical migration notes follow. The sections above describe the current interfaces.

The refactor is a re-wiring. Today the Chromium objects are rebuilt for every
call: state lives in loose `Rc<…State>` bags (some on the Page side), and the
adapter assembles a temporary `FocusController`, `MouseEventManager`, port
structs and closures around them, then drops them. `FocusController::new` alone
runs at five call sites with different ports. In the target, every Chromium
object is constructed once, owned by its unit, and keeps its own state across
turns, as in Blink.

Each step is one commit checked with one `cargo check`. The interaction matrix
(A2) runs at E1, against results recorded before the refactor.

| # | Step | Status |
|---|---|---|
| — | Design (this file) | done |
| — | Crate names: facade at `crates/interaction/interaction`; `interaction_hit_testing`, `interaction_event_dispatch`, `interaction_scrolling` | done |
| **A1** | `cargo check` the crate renames | done |
| **A2** | Headless interaction matrix (click, typing, Tab focus, `<select>`, checkbox/radio, label click, form submit and validation, link navigation, wheel scroll, hover cursor); record results on the pre-refactor binary | |
| **B1** | Skeleton: `InteractionEngine`, `InteractionUnits`, `InteractionCx`, `TurnScope`, `InteractionMutation`, `DispatchHost` (listeners, `UpdateStyleAndLayout`, synchronous `InteractionOutput`) | done |
| **B2** | Page owns one `InteractionEngine`; root and child frames attach as their documents install and detach with the frame. Input, hover recompute, EventHandler/gesture/scrollbar timers and the popup, drag, autoscroll and directory tasks all run through `Advance` with one of three `DispatchHost`s (no script, root Window, child frame), replacing the three duplicated realm-entry blocks and the two copies of the task match. Output routing moves with C1 | done |
| **C1** | `OutputUnit` (new crate `interaction_output`), owned by `InteractionEngine`: Blink's per-Page `ChromeClient` state and tooltip logic (`chrome_client.cc:158-240`: mouse-over URL, tooltip cache, clear-then-update, scrollbar clear) moves out of Page; every ChromeClient effect leaves through `OutputUnit` to the embedder's sink. Page still derives the hit facts (title, `DefaultToolTip`) until C6/C8; the validation and form-navigation clients return values, so they move with `DefaultActionsUnit` in C6 | done |
| **C2a** | `HitTestingUnit`, owned by `InteractionEngine`: the cursor the widget last set (WebFrameWidgetImpl::SetCursor keeps it and drops repeats). Page's three cursor writers (cursor selection, middle-click panning, forced re-hit-test) and its cursor field go through the unit; the embedder hears only changes | done |
| **C2b** | `HitTestingUnit` over concrete DOM nodes: `interaction_hit_testing` depends on `dom` and its Blink classes hold DOM nodes as Blink's `Member<Node>`; the Rechrom-only port model (`NodeRef = Rc<dyn HitTestNode>` and the 24 `HitTest*` traits, 387 uses) and its facade adapters (`page_cursor`, `resident_hit_metadata`, `page_pointer_hit_test`) go; cursor selection and `HitTestCache` move into the unit; Page `SelectNativeCursor` and `EventClock` impl are deleted | done, unchecked: `interaction_hit_testing` depends on `dom` and `image_resource`; `NodeRef = Rc<Node>` is a concrete handle (live document owner, node id, DOM identity, native `layout::input::Node`) in `core/dom/node.rs`, with the `ElementRef` / `LayoutObjectRef` / `DocumentRef` / `PseudoElementRef` views and concrete `ShadowRoot`, `HTMLMapElement`, `HTMLMediaElement`, `ImageResourceContent`, `Image`, `KURL`, `LocalFrame`, `Scrollbar`, `PositionWithAffinityValue`; the 17 DOM port traits (`HitTestNode`, `HitTestElement`, `HitTestLayout`, `HitTestDocument`, `HitTestFrame`, `HitTestPseudoElement`, `HitTestShadowRoot`, `HitTestImageMap`, `HitTestImage`, `HitTestImageContent`, `HitTestMedia`, `HitTestMediaStreamDescriptor`, `HitTestMediaSourceHandle`, `HitTestUrl`, `HitTestPosition`, `HitTestScrollbar`, `HitTestInvalidationGuard`) and `ResidentQueryNodes` are gone (76 → 59 traits); `ResidentDOMNodes` (`resident/dom_nodes.rs`) resolves nodes for a query. Facade: `resident_hit_metadata` deleted, `page_cursor` keeps only the projection into EventHandler's cursor policy (that port model goes with C8b), `ResidentCursorResolver` / `ResidentDOMNodeOwners` / `Interaction::CursorAtResident` deleted; about 23 adapter impls removed. Cursor selection runs in `HitTestingUnit` (`HitTestForCursor`, `SelectAndSetCursor`, `SelectAndSetCursorForHitTestResult`); Page `SelectNativeCursor` only finds the hit node's frame and lends its Interaction. Left: `HitTestCache` stays with its LayoutView (`LayoutViewHitTestState`, per frame), as Blink's `LayoutView` owns it; `ResidentEditingPositionQueries` (the LocalFrame editing owner, moved into `interaction_hit_testing`) stays a service until C5b; the `EventClock` impl is an `interaction_event_dispatch` trait (C3b); `page_pointer_hit_test` keeps `PagePointerGeometry` / `PreparedPointerHitTest` (EventHandler's geometry, C8b) |
| **C3a** | The per-frame `Interaction` splits into the frame's persistent entity and its turn scope: `units: Rc<FrameUnits>` holds the state grouped by owning unit (`event_handling`, `event_dispatch`, `focus`, `editing`, `default_actions`, `scrolling`, plus `emit` and `state`); only `listeners` and `script_invocation` vary between scoped copies | done |
| **C3b** | `EventDispatchUnit`: one `EventDispatcher` with its in-flight stack; delete `PageDispatchPorts`, `PageSimulatedClickPorts`, `SyntheticEventDispatcher` closures | in progress: the compatibility Event is gone and every event is the Blink Event (`9f0c70d0`, `e65625b8`, `52e7da7a`, `646c7d89`, `3acb6664`). `EventDispatchUnit` (`event_dispatch_unit.rs`, `483eacfa`) owns each frame's `FrameEventDispatch` (clock, event timing, listener interest, the Document's `PageDispatchState`, node-removal observer). One EventDispatcher: the frame's `FrameEventDispatcher` (Document, `PageDispatchState` with its targets, paths and scoped queue, the DOM mutation emitter, focus services, FrameSelection) is constructed once per Document and kept by `FrameEventDispatch::Dispatcher`; each call passes a `DispatchTurn` (listener scope, script invocation, form-submission continuation, editing geometry and revision, input result slot, the turn's in-flight dispatch stack) and `EventDispatcher<'listener,'frame>` is only that pair plus the frame's units. The other unit owners (InputMethodController state, pointer frame, ScrollManager, event timing, output) are read from their units at use instead of copied per call. `PageDispatchPorts` and `PageSimulatedClickPorts` are gone: the dispatcher itself is the `EventDispatcherContext` (DispatchDocument, LocalEventDispatch, ScopedEventQueue, simulated-click factory and defaults, observer) and the DefaultActionsUnit's `DefaultActionsHost`; the Node default actions with their pre-dispatch activation state are the unit's `DefaultActions`, held on each `EventDispatcher::Dispatch`'s stack as Blink keeps them (C6b), and the propagation result is that dispatch's in-flight entry. Node::DispatchScopedEvent / CreateDOMActivateEvent / DispatchDOMActivateEvent are `interaction_event_dispatch::core::dom::node`. core/input names the frame's dispatcher as `LocalFrameEventDispatch` (DispatchEvent, DispatchScopedEvent, DispatchSimulatedClick, Clock), lent by `EventHandlerTurn::Dispatcher(frame)` / `EventHandler::Dispatcher(turn)` (C8b (b)). Left: the keyboard and middle-click Node default edges are direct EventHandler calls over the turn the input lends the DispatchTurn (C8b (10)); the text-input edge and the editing command event are still carried on the turn (C8b left (c)); the remaining facade methods of the dispatcher (editing commands, composition, focus-event creation) move with C4b/C5b |
| **C4a** | `FocusUnit`, owned by `InteractionEngine`, holds the Page's one Blink `FocusController` (Page-level in Blink); the Page-side `LocalFrameDomain::focus_controller` slot and its nine readers go through the unit | done |
| **C4b** | `FocusUnit` (split crate `interaction_focus`): the adapter's per-call `page_focus_controller::FocusController` wrapper (built at five call sites with different ports) becomes a borrow of the unit; the `FocusPage` / `FocusFrame` / `FocusDocument` / `FocusElement` port model gives way to concrete DOM; delete `page_focus_*`, `page_mouse_focus`, Page `FocusNavigationLayout` | partly done, not yet `cargo check`ed. (1) Split: `interaction_focus` holds FocusController, focus navigation, focusgroups, FocusParams, Document's focus transaction (`document_focus`), `focus_delegate` and `SelectionBehaviorOnFocus` at their Blink paths; `interaction_default` and the facade depend on it, and it depends on `dom`, `foundation` and `interaction_event_dispatch`. (2) Concrete DOM: the `FocusDocument` / `FocusElement` traits are gone. `core/dom/document.rs` `Document` and `core/dom/element.rs` `Element` (document + node id) read and write the live `Rc<RefCell<dom::DOM>>` directly: focused/active element, sequential starting point, editability, frame-owner and plugin checks, Element::SetFocused and SetHasFocusWithinUpToAncestor, and focus/blur dispatch through the call-scoped dispatcher. The facade's per-element wrapper and its identity caches are deleted. The leaves DOM does not own reach the facade through one `DocumentFocusHost` interface: frame, LocalFrame view/paused, the Document transaction owner, the layout barrier, layout-dependent keyboard focusability, content frame, interest and snap-area updates. (3) One Document focus owner: the per-call wrapper and `DocumentFocusServices` are one `page_focus_controller::DocumentFocus` (Document, interaction state, Editor, control state, the Document's Layout, lifecycle and FrameSelection), constructed once per Document by `BindFocusNavigation` and kept by the frame's `focus_unit::FrameFocus` (moved out of `interaction.rs`, with the Document's `PageFocusNavigation`); `FrameEventDispatcher` (its `focus_services` field), `PageFocusNavigationActions` and `PageMouseFocus` share it. No focus owner keeps a dispatcher: every entry (`Focus`, `Blur`, `FocusWithParams`, `SetFocusedElementWithMouse`, the `*WithScope` forms) takes the turn's `FocusEventDispatch`, and `DocumentFocusOwner::DispatchFocusEvent` reads it from the scope; the unscoped `document_focus::SetFocusedElement` / `ClearFocusedElement` are deleted. `InputTypeContext` (still rebuilt per dispatch, C6b) takes `DocumentFocusTurn` (the owner plus the turn's dispatcher); the dialog/popup focus edges of the DefaultActionsUnit's `popup_lifecycle` call the owner directly instead of building a whole `InputTypeContext`. (4) The facade's single-implementation `FocusNavigationActions` / `FocusNavigationSpecialOwners` traits are gone: `PageFocusNavigation` holds the concrete `PageFocusNavigationActions` / `PageFocusNavigationSpecialOwners`. (5) D2 (c): the remaining `page_focus_*` modules and `page_element_focusability` are gone from the adapter (see D2). `DocumentFocusOwner`, `DocumentFocusHost` and `FocusNavigationTree` are concrete: `DocumentFocus`, `PageFocusNavigationOwner` and the `FocusNavigationTree` struct in `interaction_focus`. Still open: `FocusPage` / `FocusFrame` over the Page's FrameTree, which DOM does not own (C8b); `page_mouse_focus` (its constructor still takes the now-unused control state, because the EventHandler call site in `gesture_input/event_handler_managers.rs` is C8b's; it folds into MouseEventManager's focus port with that move); (6) not yet `cargo check`ed (README item #5): the Page focus ports are one LocalFrame owner. `FocusNavigationLayout`, `FocusNavigationFramePort` and `DocumentFocusLifecycle` (two Page implementations each: root `PageMouseFrameGeometry` and `ChildFocusServices`) are the concrete `core/frame/local_frame_focus.rs` `LocalFrameFocus` in `interaction_focus`, built once per Document by `BindFocusNavigation` and shared by `DocumentFocus` (its `lifecycle`), `FrameFocusClient`, `PageFocusNavigationActions` (one `frame` field, `Layout()` returns it), the special owners, the traversal tree and the focusgroups. It reads the frame's resident Layout through the `layout` facade (LayoutObject presence via the EventRegistry, `FocusNavigationFacts`, reading-flow nodes, `QueryGridFocusgroup`, IsA<LayoutEmbeddedContent>), applies Element::SetFocused's editing facts and the snap containers' UpdateFocusDataForSnapAreas, runs ScrollFocusIntoView(true), and translates the Document's own leaves over the live Document (GetFrame = IsActive, the never-scheduled clear-focus timer, the Navigation API's FocusedElementChanged, Page::Paused = false); it implements `ElementFocusLayout`. The real Page edges are the smaller `LocalFrameFocusHost` (WithLayout / WithLayoutMut, UpdateStyleAndLayoutTree / UpdateStyleAndLayout / UpdateStyleAndLayoutForNode, HasView, IsPageFocused, FrameTree, PageFocusTarget, ChromeClient CanTakeFocus / TakeFocus, FrameEffect, StopAutoscroll, HandleInterestForHoverOrFocus, ApplyNativeScrollResult, FocusedElementChanged); the browser implements it and `FrameFocusEmbedder` once, `page/local_frame_focus.rs` `LocalFrameFocusServices` (Root / Child over the LocalFrame domain, as `ResidentFrameSelectionHost` does), and `BindFocusNavigation(host, embedder, policy, effects)` replaces the four ports. `ElementFocusLayout` stays as the borrow `ElementFocusability` takes (implemented by `LocalFrameFocus`, by `layout::output::LayoutOutput` for the editing reads, and by the EventHandler's `MouseFrameGeometry` adapters). Left: `FocusPage` / `FocusFrame` / `FocusNavigationFrameTree` over the Page's FrameTree (C8b); `page_mouse_focus` and the pointer-input `FocusGeometry` still lend `MouseFrameGeometry` as their `ElementFocusLayout` (C8b's EventHandler files) |
| **C5a** | `EditingUnit`, owned by `InteractionEngine`, names the root frame's FrameSelection; the Page-side `resident_frame_selection` slot goes | done |
| **C5b** | `EditingUnit` (split crate `interaction_editing`): `FrameSelection`, `SelectionController`, `Editor`, `InputMethodController` owned by the unit per frame; delete `page_frame_selection`, `page_editing_*`, `page_input_method_*`, `resident_editing_positions` | in progress: (1) `interaction_editing` holds `core/editing/**` (and WTF `line_ending`) at the Blink paths; `interaction_default` depends on it; the facade re-exports it as `interaction::editing`. (2) `EditingUnit` keeps each attached frame's `FrameEditing` (FrameSelection, Editor and typing state, InputMethodController state, text-control selections), registered by `AttachFrame` and dropped by `DetachFrame`; the FrameSelection slot moves there from the focus services, the dispatcher reads it from the unit, Page asks `Editing().FrameSelection(frame)` and its `SetFrameSelection` call goes. (3) unchecked: `interaction_editing` depends on `dom` and reads the live Document directly where Blink editing only reads DOM: the serializers' `MarkupDocument` and `FragmentDocument` traits are gone (`MarkupDocument<'a>` is the borrowed `dom::Document`, `CreateFragmentFromText` builds into `&mut dom::Document`), `StyledMarkupDocument` keeps only LayoutObject facts, rendered text and the Style owner's EditingStyle reads (DOM / flat-tree traversal reads the Document), `editing_strategy::DocumentTree` is EditingStrategy / EditingInFlatTreeStrategy over the Document (the facade's `EditingPositionContext` `PositionTree` delegates to it), `SelectionHasFocus` / `IsHidden` read tree, editability, shadow and text-control facts from the Document (`SelectionFocusDOM` 19 → 9 methods: visible selection, focusability, VisiblePosition), `SetFocusedNodeIfNeeded` walks the flat-tree parent from the frame's document owner, and the dead `ParagraphDOM` / `ParagraphVisibleUnits` / `ParagraphComposite` / `ParagraphEditingStyle` ports are deleted (about 135 → 129 traits). Facade: `NativeMarkupDocument`, `NativeFragmentDocument` and `NativeStyledMarkup`'s markup and traversal impls are deleted. (4) unchecked (`6e2a1377`): the editing commands hold the Document. `commands/editing_document.rs` `EditingDocument` is EditCommand::GetDocument: the frame's live `Rc<RefCell<dom::DOM>>`, its synchronous DOMMutation emitter (each mutation emitted where Blink mutates, no buffering) and the command's document identity; it reads the tree, attributes, text, editability and `EnclosingTextControl` concretely, implements `PositionTree` / `PositionDOM`, and keeps ReplacementFragment's `IsInterchangeNewline` / `RemoveFragmentNode` (the live emitter while the fragment sits in the connected test holder, in place on the detached fragment). The elementary commands (`simple_edit_commands`, `ReplaceNodeWithSpanCommand`) are concrete over it and `EditingAttributeValue` (text or compiled inline style; `interaction_editing` depends on `cssom`). `SimpleEditingDOM`, `SpanReplacementDOM` and `ReplacementFragmentDOM` are gone with the facade's `CommandDOM` impls; `StructuralEditingContext` gains `GetDocument` / `ApplyCommandToComposite` and its DOM reads and elementary mutations (AttributeEquals, IsElement, TextCodeUnit, ReplaceText, UpdateStyleAndLayout, RootEditable, Editable, Tag, HasAttributes, Compare, CreateElement, CloneWithoutChildren, RemoveId, Append, InsertBefore, Remove, SplitText, SplitElement, DeleteText, InsertText) are default methods over them, as are `ReplacementPreparationContext`'s DOM leaves (FragmentTextContent, EnclosingTextControl, CreateEmptyFragment, CreateFragmentElement, AppendFragmentChild, AppendTextOrBr). Only Document members outside the DOM arena stay behind `EditingDocumentLifecycle` (HasFrame, the editing lifecycle barrier, DocumentMarkerController::MoveMarkers), implemented by the facade's `FrameEditingLifecycle`. Left: the command contexts' style, visible-position, selection and Layout facts (`PositionBoolean`, `QueryPosition`, `NodeFacts`, `EnclosingBlock`, the replacement/list/apply-style geometry queries) still go through `PageFrameSelection::CompositionText(Query)`; the many DOM-only leaves of the derived contexts (ReplacementFacts, GeneralReplacementContext, ReplacementMarkupContext, ReplacementStyleContext, ListEditingContext) can become defaults over `GetDocument` the same way; `EditingDocument::IsDisplayInsideTable` still lacks Blink's LayoutObject check. (5) unchecked (D2 (b)): the Layout reads moved into `interaction_editing` as one unit (the orphan rule keeps the context and its impls together): `core/editing/editing_position_context.rs` (+ `editing_position_context/*`) is `EditingPositionContext` over the live `dom::Document` and the frame's `layout::output::LayoutOutput`, read through the `layout` facade as `interaction_scrolling` does, with its `interaction_editing` trait impls, the composition / selection / mouse-selection / markup / typing-deletion / apply-style / non-located context-menu geometry queries, HitTestResult's editing positions (`resident_editing_positions`), `PreparedEditingGeometry`, `FrameSelectionValue` and `CurrentDOMSelectionForFocus`; `serializers/selection_markup.rs` is serialization.cc's CreateFragmentFrom{Markup,Text,Element} / CreateMarkup and SelectedHTMLForClipboard over the frame's Document owner; `core/display_lock/display_lock_utilities` moved down from `interaction_default`; `NonLocatedCaret` / `NonLocatedSelectionFlags` are declared there and re-exported by EventHandler. `interaction_editing` now depends on `layout`, `layout_style`, `html_parser` and `interaction_hit_testing`. Element::IsFocusable (the DefaultActions Element range, above this crate) is lent through `ElementFocusability`, implemented by `editing_unit::EditingElementFocusability`; `QueryCompositionText` and `FrameCaretForSelection` take it. The per-frame `PageEditingOwners` is `editing_unit::editing_owners`. (6) `cargo check -p rechrom_app` passes (`4ce606fb`, D2 (e)): the LocalFrame's FrameSelection (`page_frame_selection`: `PageFrameSelection` with `PageFrameSelectionHost`) is `interaction_editing` `core/editing/local_frame_selection.rs`; the Editor's per-frame owners (`PageEditingOwners`) with the IME typing state (`ImeTypingState`, `ImeTypingSelection`, the Editor state and EditingStyle types, formerly in `page_input_method_controller/typing.rs`) are `core/editing/editing_owners.rs`; serialization.cc's markup sanitization (`page_markup_sanitization`) is `core/editing/serializers/markup_sanitization.rs`; `InteractionTextSettings` is `core/editing/editing_behavior.rs`'s; `NativeKeyboardModifiers` is the `interaction_input` value `ui/events/keyboard_modifiers.rs`. The facade re-exports them as `editing_unit::{frame_selection, editing_owners}`. FrameSelection keeps its focus owner through `FrameSelectionFocusActions` (implemented for FocusUnit's `SelectionFocusActions`); `ContainsPoint` is `event_handling_unit::operations::gesture_selection::ContainsPoint` and the caps-lock notification `keyboard_event_manager::caps_lock::NotifyCapsLockStateMayHaveChanged`. (7) `cargo check -p rechrom_app` passes (`d420f090`, D2 interim, as D2 (a)): InputMethodController, TypingCommand and the structural commands (`page_input_method_controller{,/**}`) are `editing_unit/input_method_controller{,/**}`, and Editor::Command execution with its clipboard, query, target-range, link, list and style families (`page_event_dispatcher/editor_commands.rs` and siblings) is `editing_unit/editor_commands{,/*}`; the adapter holds no editing code. (8) not yet `cargo check`ed (D2 (e)): both modules are in `interaction_editing` over a Blink-shaped frame interface. `core/editing/editing_event_dispatch.rs` `EditingEventDispatch` is what Editor, EditorCommand, ClipboardCommands, TypingCommand and InputMethodController reach through LocalFrame: the owners (Document, FrameSelection, SelectionState, Editor, InputMethodController state, EventTargets, focus state, EventClock, mutation emitter, EventQueueScope, the widget's handling-input flag `WidgetInputHandlingFlag`, HasTransientUserActivation, GetAttributeEventListener), the dispatch leaves (DispatchEvent, DispatchCompositionEvent, DispatchBeforeInputEvent, DispatchInputEvent, DispatchTextEvent, DispatchIncrementalTextEvent, DispatchEditorCommandTextEvent, the composition event queue scope) and the frame services above the crate (CreatePasteTextFragment, HTMLSelectElement::SelectAll, the EventHandler scroll / print / spelling / find host commands `ExecuteFrameHostCommand`, and the textarea / text-field BeforeTextInsertedEvent default filters); `EditorCommandError` moved with it. The facade's `EventDispatcher` implements it in `event_dispatch_unit/editing_dispatch.rs` (each method lends the unit owner or calls the existing dispatch leaf; nothing queued). `ime/local_input_method_controller{,/typing/**}` is the former `editing_unit/input_method_controller{,/typing/**}` (`PageCompositionCommands<'scope>` holds `&dyn EditingEventDispatch`), `ime/local_input_method_controller/editor_text_event.rs` is Editor::HandleTextEvent / Editor::CanEdit with an `EditorTextInputHost` (EventHandler::HandleTextInputEvent and the transaction's fault), and `commands/local_editor_commands{,/*}` is the former `editing_unit/editor_commands{,/*}` plus Editor::Command execution (`ExecuteEditorCommand{,WithValue,FromSource}`, `EditingBeforeInputFromSource`, formerly dispatcher.rs); the former `impl EventDispatcher` command families are `impl dyn EditingEventDispatch` blocks. The facade keeps `editing_unit::{input_method_controller, editor_commands}` as glob re-exports (callers in `event_handling_unit::operations` keep their paths), `input_method_controller::event_handler_text_input` (the EventHandlerTextInput transaction, a `core/input` member) and thin `EventDispatcher` wrappers for the Editor::Command entry points; the IME entries return `ImeInputResult`, projected to the facade `DispatchEventResult` in `DispatchHostComposition` / `DispatchHostTextInput`. `interaction_editing` now depends on `base64` (PNG paste markup). Left: `CreatePasteTextFragment` / `ApplyPasteReplacement` still have inherent `EventDispatcher` bodies in `event_handling_unit::operations::mouse_selection_services` (the trait method calls the former; the latter forwards to `local_input_method_controller::ApplyPasteReplacement`); `ExecuteFrameHostCommand` keeps the scroll command mapping in the facade because `interaction_scrolling` is above `interaction_editing`. (9) not yet `cargo check`ed (README item #5): `interaction_editing` depends on `interaction_focus` (Editing → Focus) and calls `ElementFocusability` over the frame's `LayoutOutput` directly (`editing_position_context::IsElementFocusable`); the editing `ElementFocusability` trait, the facade's `editing_unit::EditingElementFocusability` bridge and the `focusability` parameter of `QueryCompositionText`, `QueryMouseSelectionGeometry`, `QuerySelectionFocus` and `FrameCaretForSelection` are gone. Left: Page `frame_selection_host` is already one `ResidentFrameSelectionHost` over Root / Child, but `PageFrameSelectionHost` is still a wide host (clipboard, the Style owner's EditingStyle, Page effects, and Layout-only reads such as `HasLayoutObject`, `ContainingBlockForTextOverflow`, the caret bounds and `CompositionText` that could move into `interaction_editing` over a LocalFrame Layout borrow like `LocalFrameFocusHost::WithLayout`), and its `RootApplyEffect` / `ApplyChildEffect` still duplicate the effect routing; Page `resident_editing_positions` (root) and `ChildResidentEditingPositions` (child, `local_frame.rs`) still implement `ResidentEditingPositionQueries` twice with different lifecycle preparation (root: pre-paint pointer geometry and page-scale visible rect; child: asserted PrePaintClean). `SelectionControllerState` stays in the EventHandling unit's `ResidentCursorOwners`: Blink's SelectionController is an EventHandler member (`event_handler.h` `selection_controller_`), so EventHandling, not the EditingUnit, is its owner |
| **C6a** | Default-action dispatch by element class: `HTMLElementClass` (Blink's HTMLElementFactory classes, `html_tag_names.json5`) names each element once, and `HasActivationBehavior`, `LegacyPreActivationBehavior`, `RunActivationBehavior` and `DefaultEventHandler` match on it in place of the tag-string chain; each arm falls through to the HTMLElement / Node defaults as Blink's overrides call their base | done |
| **C6b** | `DefaultActionsUnit` (split crate `interaction_default_actions`): `NodeDefaultActions` implemented in the unit; popup and activation state owned there; the facade's own InputType implementations (`page_input_type`, about 2,000 lines beside `interaction_default`'s translated input types) merge into the translated ones; delete `page_default_event_handler`, its three closures, Page `SelectControlHost`, `AnchorNavigationHost`; validation and form-navigation clients (they return values) move here from C1 | in progress, not yet `cargo check`ed: the checkable, text-field, button, select and temporal facade InputTypes follow Blink keyboard handling; select/form outputs and ValidationMessageClient are OutputUnit effects (`8b9c0718`, `4d01ac3f`). (1) Crate edge: `interaction_default` depends on `dom`, `interaction_output` and `fileapi`. (2) NodeDefaultActions in the unit: `interaction_default::default_actions_unit` holds `DefaultActions` (the `NodeDefaultActions` impl, with the pre-dispatch activation state on the dispatch's own stack), the class dispatch `DefaultEventHandler` and its anchor defaults (from the facade's `page_default_event_handler` / `anchor.rs`, deleted), the Blink Event view `DefaultEvent` (event type names, no compatibility `EventType`), the live-DOM helpers (`ReadNode`, `Attribute`, `HasAttribute`, `IsElement`; the facade's `ownership` re-exports them), and the InputType model, form submission / reset / state, select, validation and temporal-locale code (`input_types`, `form_validation`, `select_control`, `temporal_input_locale`; the facade modules of those names are re-export paths for Page, webapi and the app). The facade dispatcher no longer implements `NodeDefaultActions`; `DispatchNative` builds the unit's `DefaultActions` per dispatch. (3) `InputTypeContext` is a borrow: the nine dispatch closures and the facade members (`PageEditingOwners`, the focus wrapper, `PreparedEditingGeometry`) are gone; the frame's dispatcher is the context's `host: Rc<dyn DefaultActionsHost>` (EventDispatchUnit dispatch edges, Focus, EditingUnit selection / reset, the turn's geometry queries, and the C8b keyboard / TextEvent / middle-click tails). (4) unchecked: one InputType model (step 3 below). `core/html/forms/html_input_element.rs` `HTMLInputElement` is the concrete element (the turn's `InputTypeContext` + node id: checkedness, indeterminate, user-edit, active state, form owner, radio group, focusability, simulated click and the input/change dispatch read and write the live DOM or go through the host) with Blink's PreDispatchEventHandler / PostDispatchEventHandler / DefaultEventHandler (html_input_element.cc:1566-1701); `InputTypeView` is the trait of the view virtuals and `InputType::CreateView` the factory over the DOM's parsed type; `CheckboxInputType`, `RadioInputType`, `BaseButtonInputType` with `SubmitInputType` / `ResetInputType` / `ButtonInputType` / `ImageInputType`, `KeyboardClickableInputTypeView` (also file / color), `TextFieldInputTypeView`, `RangeInputTypeView` and the temporal view are the translated classes over that element. Deleted: the `InputElement` / `InputElementRef` / `ButtonInputElement` port model, `RadioButtonGroupScope` / `RadioInputEnvironment`, the `CheckboxActivationOperations` / `RadioActivationOperations` / `RadioKeyboardOperations` / `KeyboardClickableOperations` ports, the dead `HTMLInputElement` operations struct and its `HTMLInputTypeViewOperations` / `HTMLInputElementOperations` / `HTMLInputEventProjection` / `HTMLInputFormSubmission` ports, and the facade-origin `InputType` trait, `ActivationState`, `CreateInputType` and its Checkable / TextField / Button / Range / Base types; `<button>` defaults are `default_event_handler/button.rs` (HTMLButtonElement), `<select>` defaults `input_types::SelectDefaultEventHandler`. Behaviour now follows Blink where the facade differed: implicit submission (Enter keypress) for every input type whose view does not handle the key, with `CanTriggerImplicitSubmission`; TextEvent "\n" submission excludes paste / drop; radio click is default-handled; checked change events need a connected element (and a checked radio); file / color inputs are keyboard-clickable; image / submit / reset check the disabled state. (5) `FrameDefaultActions` (`DefaultActionState`, the form navigation preparation and LocalFrame's history user activation) and the `FormNavigationPreparation` trait live in the unit; the facade re-exports both. (6) unchecked (D2 (f)): popup and activation behaviour is the unit's `popup_lifecycle::PopupLifecycle` (popover, dialog, CloseWatcher, details toggle, interestfor, menu safe triangle, SetHadUserInteraction). Open: the form-side ports (`FormEntryListOperations`, `FormResetOperations`, `ImplicitSubmissionOperations`, `RequestSubmitOperations`, the reset / form-data / form-state operations in `input_types`), the select ports (`PageSelectOperations` over `select_type` / `html_select_element`, which also reach Layout through the host), `HTMLButtonElement`'s, and the TextFieldInputType / RangeInputType `RangeControl` / text-control value ports; the host's focus edges becoming the FocusUnit owner (C4b); AnchorNavigationHost; FormNavigationPreparation as a frame-lifecycle request (see plan) |
| **C7a** | `ScrollingUnit`, owned by `InteractionEngine`, holds each frame's ProgrammaticScrollAnimators (root and per child frame, dropped when the frame detaches); the root `PageState` and child-runtime registries go | done |
| **C7b** | `ScrollingUnit` (crate `interaction_scrolling`): `ScrollManager`, `MouseWheelEventManager`, `EventHandlerRegistry`, wheel latch owned by the unit; delete `page_scroll_manager`, `page_main_thread_scroll`, wheel-region adapters, Page `PageScrollRuntime` and scroll sinks | in progress (`c8da4310`..`584dc145`, not yet `cargo check`ed): `interaction_scrolling` depends on `dom` and `layout`. `MouseWheelEventManager` reads the DOM for its target (`WheelNodeQueries`, `WheelDOMDispatch`, `WheelDocument::DocumentElement` gone). The frame's ScrollManager assembly (Node / LayoutBox / ScrollableArea over the live LayoutEngine, RootFrameViewport, wheel traversal, user ScrollAnimators) is the package's `core/frame/local_frame_scroll.rs`; `ScrollingUnit` assembles and keeps each frame's `LocalFrameScrollOwners`, and owns the blocking wheel-region resolver and the wheel DOM acknowledgement value. `page_scroll_manager`, `page_main_thread_scroll` and the wheel-region adapters are gone; Page's `PageLogicalScrollLayout`, `PageScrollRuntime`, `PageScrollFrameState` and user ScrollAnimator sink became one `LocalFrameScrollHost` (the LayoutEngine lent per call, plus frame facts) and synchronous `ScrollEffect` outputs (`SetOffset`, `ScrollFinished`, `ProgrammaticScroll`, `RequestAnimationFrame`, `MarkHoverStateDirty`). The C7a ProgrammaticScrollAnimators' sink is the package's `FrameProgrammaticScrollAnimatorSink`, built by `ScrollingUnit::InstallRootAnimators` / `InstallFrameAnimators`: offsets leave as `ScrollEffect::SetOffset` (now carrying its `ScrollType`, kProgrammatic here), frame requests as `ScrollEffect::RequestAnimationFrame`, and ScheduleAnimation's acceptance is the frame's `ProgrammaticScrollFrameHost::CanScheduleAnimation` query (root: BeginFrame source; child: also the animators' document still current); Page's `RootScrollSink` / `ChildScrollSink` are gone. Compositor admission stays the main-thread branch (no scroll-offset keyframe model reaches the main AnimationHost yet). Left: `FrameScrolling` (the frame's wheel routing and owners handle in `FrameUnits`) still holds clones bound by `BindNativeWheelEventHandler`; the host's mouse, keyboard, autoscroll and parent-frame bubbling reads wait for C8b; `EventHandlerRegistry` moved to `interaction_event_handling` (WebAPI R0) |
| **C8a** | The root frame's `Interaction` is reached through the engine's frame registry (`PageState::RootInteraction`); Page's duplicate `popup_source_interaction` slot goes | done |
| **C8b** | `EventHandlingUnit` (new crate `interaction_event_handling`): `MainThreadEventQueue`, `WebFrameWidgetImpl`, `EventHandler` with concrete managers, `DragController`, `AutoscrollController`, engine-owned timers; delete `page_event_handler_*`, `event_handler_managers`, the `Rc<dyn …Port>` members, Page `InteractionHost`, `MouseFrameGeometry`, `FrameInputClient` (f) closed as not pursued: Blink keeps ChromeClient, LocalFrameClient and LocalFrameView as long-lived members of Page / LocalFrame (page.h chrome_client_, local_frame.h client_ / view_), used by timers, autoscroll and script-started dispatch outside any input, and reads their results back synchronously within an input; the long-lived Rc host ports match that shape, so per-turn borrows would diverge from Chromium. | in progress (`ab0100e4`, `3487a68e`, `43f7a008`, `4be35078`, `0c040587`, `18b37793`, `2e9703d2`, `5ef677b7`, `c2a9a819`; `cargo check -p rechrom_app` passes). Done: (1) `event_handling_unit.rs`: `InteractionEngine` owns an `EventHandlingUnit` that keeps each attached frame's `FrameEventHandling` (registered by `AttachFrame`, dropped by `DetachFrame`; `FrameUnits::event_handling` shares the same `Rc`, as `FrameEditing` does): the manager states (`ResidentCursorOwners`: mouse, keyboard, pointer, touch, gesture, selection, drag, autoscroll), pointer binding, mouse frame geometry, widget cursor control and WebFrameWidgetImpl's `WidgetKeyboardState`. (2) `EventHandlerState` is constructed with the frame's owners. (3) Engine-owned timers: one concrete core `EventHandlerTimer` (Blink `HeapTaskRunnerTimer<EventHandler>`), constructed once per frame Document as `EventHandlerTimers` when the embedding binds, over the frame's task runner (`EventHandlerTaskRunner`). (4) `EventHandlerFactory` / `page_event_handler_factory` are gone; `EventHandler::WithState` takes `EventHandlerMembers` in Blink's member order. (5) Concrete Blink nodes and results: EventHandler, its ports, gesture targeting, the located and non-located context menus and `NativeInteraction` take `interaction_hit_testing`'s `NodeRef` (`Rc<Node>`) and `HitTestResult<'static, ()>`; the `R` generic, the `EventHandlerHitResult` and `EventHandlerNode` ports, `PageEventHandlerHitResult`, the node-wrapper registry and the files `page_event_handler_hit_test` / `page_event_handler_node` are gone (the frame's hit test and the Node↔EventTarget resolution `PageEventHandlerNodes` live in `page_event_handler_frame`; node identity compares `DOMIdentity`); the embedding's `NodeGeometry` / `AtomicMoveState` leaves and Page's `PageEventHandlerAtomicMoveState` impl go. (6) EventHandler holds the frame's concrete `ScrollManager` and its scroll slice `EventHandlerScrollRouting` (which owns `MouseWheelEventManager`); the resize-control check of `HandleMousePressEvent` is EventHandler code again; the `EventHandlerScrollPort` / `EventHandlerWheel` ports and `PageEventHandlerScroll`, `PageEventHandlerWheel` and the resize-coordinate adapters are gone. (7) EventHandler is constructed once per frame (`FrameEventHandling::EventHandler`, reused while its timers, ScrollManager, scroll routing and registry are the same) and no longer holds its LocalFrame or dispatcher-bound managers: every entry point takes the input's turn, `EventHandlerTurn<'scope>` (core trait; `BindingRegistry` implements it), which lends each frame's LocalFrame view and its selection, mouse, keyboard, pointer, gesture and gesture-targeting managers bound to that input, by frame identity; the turn is never stored (the located / non-located context menus and gesture targeting carry it in short-lived views; `NativeInteraction`, the widget keyboard, hover recompute, timers and middle-click autoscroll pass it). (8) Manager members (`0c040587`): EventHandler holds `selection_controller_`, `mouse_event_manager_`, `keyboard_event_manager_`, `pointer_event_manager_` (with its touch manager's state), `gesture_manager_` and its gesture-targeting leaves as concrete members in Blink's member order (`EventHandlerManagers`: `FrameSelectionController`, `FrameMouseEventManager`, `FrameKeyboardEventManager`, `FramePointerEventManager`, `FrameGestureManager`, `FrameGestureTargeting`, named by core through `adapter::event_handler_managers`), constructed once per frame by `FrameEventHandling::Managers` over the frame's `ResidentCursorOwners` and kept across EventHandler rebuilds. Each method takes the input's turn and binds the frame's dispatcher, geometry, scroll controls and ScrollManager for that call only (`FrameCallServices`, stack values); failures are kept per member and drained at the input's end (`EventHandlerManagersFinish`). The turn keeps only `Frame`, `Dispatcher` and `Binding` (the facade `PageEventHandlerFrameRegistry`, which gives the members the input's facade dispatcher, modifiers, current key, page activity, cursor visibility and frame domain). The ports `EventHandlerSelection`, `EventHandlerMouse`, `EventHandlerPointer`, `EventHandlerKeyboard`, `EventHandlerGesture`, `gesture::EventHandlerGestureTargeting` and the per-input views `PageEventHandlerInputManagers`, `PageEventHandlerPointer`, `PageEventHandlerKeyboard`, `PageEventHandlerGestureTargeting` (and their unread dispatch-result slots) are gone. (9) Core members (`2e9703d2`): EventHandler's members `FrameSelectionController`, `FrameMouseEventManager`, `FrameKeyboardEventManager`, `FramePointerEventManager`, `FrameGestureManager` and `FrameGestureTargeting` are core types (`core/input/event_handler_managers.rs`, `EventHandlerManagers::new` over the frame's `SelectionControllerState`, `MouseEventManagerState` and `KeyboardEventManagerState`), kept by `FrameEventHandling::Managers`; reads of the retained state (mouse pressed / drag / position, single-click-in-selection, selection over link, handling key event, resizer and rect-based hit results) are answered by the members, and every other call goes through the turn's dispatcher: `LocalFrameEventDispatch<'scope>` is `LocalFrameDOMDispatch` (DispatchEvent, DispatchScopedEvent, DispatchSimulatedClick, Clock) plus `EventHandlerManagerDispatch` (`SelectionControllerDispatch`, `MouseEventManagerDispatch`, `KeyboardEventManagerDispatch`, `PointerEventManagerDispatch`, `GestureManagerDispatch`, `GestureTargetingDispatch`, 77 operations). The facade implements them on the binding's `BoundFrameDispatch` (`page_event_handler_binding/manager_dispatch.rs`: the frame's dispatcher, the input's registry and the frame's `PageEventHandlerOperations`, kept by `FrameEventHandling::Operations` with the per-input failure sinks). `EventHandlerTurn::Binding`, core's re-export of facade member types and `adapter::event_handler_managers` are gone: core names no facade type. (10) Node default edges (`18b37793`): each frame's `DispatchTurn` is lent the input's `EventHandlerTurn` (`SetEventHandlerTurn`, a weak reference set when the binding binds the frame); Node::DefaultEventHandler calls the frame's EventHandler directly (`EventDispatcher::EventHandlerForTurn`): keydown/keypress run `EventHandler::DefaultKeyboardEventHandler` (node.cc:3406-3413) and a middle-button mousedown outside a link runs `EventHandler::StartMiddleClickAutoscroll` over the node's autoscrollable LayoutBox (node.cc:3424-3436), which reaches Page's AutoscrollController through `EventHandlerFrame::StartMiddleClickAutoscroll`. The keyboard and middle-click closures on `DispatchTurn` are gone; the KeyEvent's edit commands are the keyboard operations' pending slot (WebFrameWidgetImpl edit_commands_), consumed once by Editor::HandleKeyboardEvent; the dead `DispatchPageKeyboardEvent` path is deleted. A script or embedding turn lends no EventHandler turn, so its keyboard events run no EventHandler default. (11) Out of the adapter (`b19dcea5`): EventHandler's input binding and frame leaves (`event_handling_unit::{event_handler_binding, event_handler_frame}`, formerly `adapter::page_event_handler_{binding,frame}`), the keyboard operations (`event_handling_unit::keyboard_event_manager`), mouse focus (`event_handling_unit::mouse_focus`) and the operation bodies that ran under `adapter::page_event_dispatcher` (`event_handling_unit::operations::{pointer_input, gesture_input(+event_handler_managers), gesture_mouse_defaults, gesture_selection, mouse_selection, mouse_selection_services, mouse_drag(+editing), mouse_frame_services, event_handler_frame_services, event_handler_pointer}`) are EventHandlingUnit modules; `operations` re-exports the facade dispatcher's items, whose imports and fields are now crate-visible. (12) State operations in their members (`c7c6c383`): MouseEventManager's SetClickCount, InvalidateClick, SetLastKnownMousePosition, ClearDragHeuristicState, ReleaseMousePress, HandleMouseReleaseEventUpdateStates (with the member's SelectionController state), SetMouseDownMayStartAutoscroll and SetLastMousePositionAsUnknown, and GestureManager's Clear, GestureContextMenuDeferred and ResetLongTapContextMenuStates run on the member's retained state; their `*Dispatch` methods are gone (77 → 66 operations). They no longer stop after an earlier failure of the same input, as Blink has no such state. (13) More operations in their members (`5a83d603`, `c00bb737`): `LocalFrameDOMDispatch` gained the Node↔EventTarget resolution (`EventTargetForNode`, `NodeForEventTarget`), `HoverElement`, `HasActiveElement` and the Document's tree relations (`NodeRelations`); `EventHandlerFrame` gained the LocalFrame tree leaves (`NodeFrame`, `ParentLocalFrame`, `OwnerElement`, `ContentFrameForOwner`, `TouchAdjustmentScales`); `FramePointerEventManager` holds the pointer and touch states. Moved: MouseEventManager's SetMousePressNode, MousePressNode, SetMouseDownElement, GetElementUnderMouse, HandleMousePressEventUpdateStates, NodeWillBeRemoved, NodeChildrenWillBeRemoved, HandlePseudoElementRemoval, MarkHoverStateDirty; PointerEventManager's RemoveLastMousePosition, AppendTouchIdForCanceledPointerDown, IsActive, Set/Release/HasPointerCapture, ReleaseMousePointerCapture, ElementRemoved, GetMouseCaptureTarget, IsAnyTouchActive, CurrentTouchDownElement, IsPointerIdActiveOnFrame; GestureManager's GetHitTypeForGestureType; gesture targeting's Now, HoverElement, InnerNodeFrame, NodeFrame, ParentLocalFrame, OwnerElement, ContentFrameForOwner, AdjustmentScales (66 → 36 operations). A node of another Document now resolves to no target silently instead of failing the input (`DetachedTarget`), as Blink's Node is its own EventTarget. (14) PointerEventManager in its member: the turn's dispatcher lends the frame's pointer interfaces for one call (`LocalFrameEventDispatch::PointerFrame` → core `PointerEventManagerFrame`: `PointerEventDOMPort` + `PointerEventEnvironment` + `TouchEventEnvironment` + `PointerMouseManager`, plus the frame's mouse boundary dispatch, its scrollbar/resize-area projection release and the touch-adjustment candidate query); the facade's `PagePointerContext` serves it (failures go to the input's `pointer_errors` sink when the context drops) and `WithPointerManager` builds the same context. `FramePointerEventManager` constructs `PointerEventManager` (and `touch_event_manager_`'s `TouchEventManager`) over its retained `PointerEventManagerState` (pointer_event_factory_, captures, element-under-pointer) and that frame (`PointerEventFeatures::FromRuntimeEnabledFeatures`); `FrameGestureManager` holds the member as `pointer_event_manager_`. Moved: PointerEventManager's Clear, NodeChildrenWillBeRemoved, NodeWillBeRemoved, HandlePseudoElementRemoval, FlushEvents, HandlePointerEvent, SendMouseAndPointerBoundaryEvents, SendEffectivePanActionAtPointer, SendMousePointerEvent, DirectDispatchMousePointerEvent (with GetPointerIdForTouchGesture); MouseEventManager's SetElementUnderMouse, SetElementUnderMouseAndDispatchMouseUp, DispatchContextMenuEvent; GestureManager's GetPointerIdFromWebGestureEvent (the local root's manager for a non-root frame, gesture_manager.cc); gesture targeting's FindBestTouchAdjustmentCandidate (36 → 21 operations). `PointerEventManagerDispatch`, `PagePointerEventManagerOperations` and `operations/event_handler_pointer.rs` are gone. (15) Every member in its core type (`940dbf75`, `85e8953f`): following (14), each member builds its translated manager over its retained state and one frame interface the turn's dispatcher lends for one call (`LocalFrameEventDispatch::{KeyboardFrame, SelectionFrame, MouseFrame, GestureFrame}`): `KeyboardEventManagerFrame` (LocalFrame, ScrollManager, the input key's KeycodeConverter, Node projection, focus dispatch scope, and setting/clearing the KeyEvent's pending edit commands; `FrameKeyboardEventManager` constructs `KeyboardEventManager::WithState` with core's `KeyboardStrings`), `MouseEventManagerFrame` (view, features, the drag transaction ports, DragController::DragEnded, the focus ports and the hit's frame-view scrollbar, and the press/release/drag default interfaces `MouseDefaultFramePorts` over core's `MouseDefaultEvent` hit), `SelectionControllerFrame` (the translated SelectionController, specialized on the frame's selection positions, through `interaction_editing`'s new `SelectionControllerEntry`, plus the Rechrom text-control selection restore after PassMousePressEventToSubframe) and `GestureManagerFrame` (`GestureManagerPorts`: GestureManager's frame, ScrollManager, mouse, pointer and selection interfaces; the gesture hit is core's `FrameGestureHit` over the frame's `GestureHitFrame` resolution, `PageGestureHit` is its alias); GetTargetSubframeForActiveUnboundedElement runs in `FrameGestureTargeting` and records the missing overlay leaf through `LocalFrameEventDispatch::MissingSourceLeaf`. Moved: all 21 remaining operations (SelectionController 4, MouseEventManager 9, KeyboardEventManager 5, GestureManager 2, gesture targeting 1; 21 → 0). `EventHandlerManagerDispatch`, `SelectionControllerDispatch`, `MouseEventManagerDispatch`, `KeyboardEventManagerDispatch`, `GestureManagerDispatch`, `GestureTargetingDispatch`, their `BoundFrameDispatch` impls, `PageSelectionControllerOperations`, `PageMouseEventManagerOperations`, `PageGestureManagerOperations`, `PageKeyboardEventManagerOperations` (now `PageKeyboardEventManagerFrameOwner`, which keeps only the pending edit commands and the failure sink), `CreatePageKeyboardEventManager` and `PageGestureMouseDefaults::Drag` are gone; the facade's per-call `InputCall` implements the selection, mouse and gesture frame interfaces. `event_handling_unit::operations` is `event_handling_unit::frame_interfaces` (only frame-interface implementations remain). Calls whose frame interface fails no longer return a rejected value from an earlier failure of the same input where the member reads only retained state (HandleSvgPanIfNeeded), as in (12). (16) EventHandler's LocalFrame once per frame (`9273074e`, `2ea83e3b`): `EventHandlerFrame` / `EventHandlerHitTest` hold no input state. Their frame-returning leaves take the turn (`LocalFrameRoot`, `NodeFrame`, `ParentLocalFrame`, `OwnerElement`, `ContentFrameForOwner`, `TargetSubframe`, `SubframeForTargetNode`; core EventHandler, gesture, non-located context menu and gesture-targeting call sites pass it), `FrameForIdentity` is `EventHandlerTurn::TryFrame`, and `AnchorTrackerOnMouseMove` / `RecheckMenuSafeTriangle` are `LocalFrameEventDispatch` leaves. Document::PerformMouseEventHitTest (document.cc:5407-5443) and Document::UpdateHoverActiveState's cross-frame walk (document.cc:8957-8975, with EventHandler::NotifyElementActivated) run in core (`EventHandler::PerformMouseEventHitTest`, `UpdateDocumentHoverActiveState`) over the frame dispatcher's own-document leaf (`LocalFrameDOMDispatch::HasFrame`, `UpdateDocumentHoverActiveState`). `FrameEventHandling::LocalFrame` constructs `PageEventHandlerFrame` (with its `PageEventHandlerHitTest`) once per frame Document over `PageEventHandlerFrameOwners` (embedding, Document, targets, resident geometry, scroll controls, EventHandler, the local root's AutoscrollController state, mouse state) and keeps it until one of them changes. Deleted: `PageEventHandlerDocumentState`, `PageEventHandlerChrome`, `PageEventHandlerInput`, `PageEventHandlerFrameServices`, the `PageEventHandlerFrameChrome` / `PageEventHandlerFrameInput` / `PageEventHandlerHoverState` traits, the registry's `NodeForTarget` / `EventTarget` / `OwnerElementForFrame`, `frame_interfaces/event_handler_frame_services.rs` (the ChromeClient / cursor client traits are `event_handler_frame`'s), the dead native packet entry points `DispatchNativePointerPacket`, `DispatchNativeMousePointerPacket`, `DispatchNativeLastScrollbarMouseUp`, `DispatchNativeGesturePacket`, `MousePressFacts` and the unused mouse-frame leaves. (17) Duplicates out of the frame interfaces (`b4721c78`, `1bc58613`): SelectionController's touch / AdjustSelectionReset context menus run the frame's `EventHandler::ShowNonLocatedContextMenu` with the input's turn (`EventDispatcher::EventHandlerForTurn`, selection_controller.cc:1218-1224,1260-1263); `PageMouseSelectionServicesOwner` is only its placement source (`NonLocatedContextMenuSource` over Nodes, shared with the keyboard menu), and its own `NonLocatedEventHandler`, hover copy and `SendGestureContextMenuEvent` are gone. GestureManager's `SendContextMenuEvent` is `EventHandler::SendContextMenuEvent` (core PerformMouseEventHitTest and `UpdateDocumentHoverActiveState`); the gesture `Context`'s located-menu source, hover copy and its unused `GestureTargetQuery` / `GestureTargetingQuery` impls go, with `GestureTargetState`'s parallel deferred-tap timer state (`GestureTimerTask`, `RunGestureTimerTask`, `InteractionMutation::GestureTimer`, the Page `Gesture` task and `GestureTimerServices::{Start,Stop}ActiveInterval`; EventHandler's active-interval timer is the core one). The gesture `Context`'s `IsLocalRoot` / `LocalRootGestureManager` read the turn's LocalFrame (no longer always-root). MouseEventManager's hover recompute reads IsLocalRoot and re-enters `HandleMouseMoveEvent` through the turn (mouse_event_manager.cc:376-440); `MouseFrameViewPort::{IsLocalRoot, HandleSyntheticMouseMove}` and the registry's `FrameForIdentity` (folded into `EventHandlerTurn::TryFrame`) are gone. HandleMouseFocus's Element leaves are `DocumentFocus` queries in `interaction_focus` (`core/dom/element_mouse_focus.rs`: IsMouseFocusable, IsFocusedElementInDocument, IsShadowHostWithDelegatesFocus, flat-tree parent, IsScrollControlPseudoElement, IsDescendantOf the focused element, GetFocusableArea through the translated `focus_delegate`, split into `FocusDelegateTree` + `FocusDelegateEnvironment`) and IsNodeFullyContained is `interaction_editing`'s `editing_utilities`; `mouse_focus` keeps only EventTarget to node resolution (its layout projection, state copy and shadow-tree walk are gone). (18) Gesture hit tests, selection and focus leaves through their owners (`5ef677b7`, `c2a9a819`): the gesture `Context` hit-tests through the frame's EventHandler (`HitTestResultAtLocation` is `EventHandler::HitTestResultAtLocation` with the input's turn, gesture_manager.cc:488-489, including the root-frame retargeting; `HitTestResultInFrame` is the frame's `EventHandlerHitTest::HitTestResultInFrame`, gesture_manager.cc:278,348,437), not `PagePointerGeometry`; a gesture result's node of another Document resolves to no target silently (as `EventTargetForNode`) instead of failing the input (`LocalFrameRouting`). The missing GestureManager leaves are filled: `IsOverSharedHighlight` is AnnotationAgentImpl::IsOverAnnotation over the frame's selection geometry (`AnnotationAtHit`), `IsInsideFocusableElementOrARIAWidget` is AXObjectCache's walk as a `DocumentFocus` query (`interaction_focus` `core/accessibility/ax_object_cache.rs`, ax_object_cache.cc:66-141), and `ShowUnhandledTapUI` is the desktop no-op (the UnhandledTapNotifier is bound only under BUILDFLAG(ENABLE_UNHANDLED_TAP)); none of them faults any more. GestureManager's `selection_controller_` is the frame's SelectionController member (`FrameGestureManager` holds it; core `GestureSelectionMember`): the repeated tap-down press, long-press and two-finger-tap run the translated SelectionController through `SelectionControllerEntry::{HandleMousePressEvent, HandleGestureLongPress, HandleGestureTwoFingerTap}`, so long-press reads the controller's visible current selection and two-finger-tap ends typing, as Blink. The separate port (`SelectionPorts`, `PageGestureSelection`'s own `GestureSelectionController`, `InitializeSelectionState` and gesture entry points, `GestureManagerPorts::selection`, `PageGestureMouseDefaults::SelectionPress`) is gone; what remains of `gesture_selection` is the frame's selection position specialization, `frame_interfaces::selection_positions` (`PageSelectionPositions`, `FrameSelectionPosition`, `FrameFlatSelection`, `ContainsPoint`). The focus-delegate lookups read one Document-backed `FocusDelegateTree` (`DocumentFocus::FocusDelegates`, borrowing the Document per query); `FocusDelegateEnvironment` is no longer its supertrait and `SetFocusForDialog(Legacy)` take both, so `PopupLifecycle`'s own `FocusDelegateTree` copy is deleted. The pointer frame interface's Node relations are the dispatcher's `NodeRelations` and touch adjustment's `IsMouseFocusable` is `DocumentFocus::IsMouseFocusable` (its `FocusGeometry` projection is gone). (19) Core managers read the frame Document (`12787517`, `44bf74b7`): `LocalFrameDOMDispatch::GetDocument` lends the frame's live Document with its Nodes' EventTargets (`DomEventTargets`, which gains Blink's Node reads: `ReadNode`, `RelatedNode`, `ReadDocument`, `IsElement`, `IsTextNode`, `IsPseudoElement`, `ParentNode`, `FlatTreeParent`, `ParentOrShadowHostElement`, `IsShadowIncludingInclusiveAncestorOf`). GestureManager holds `document_` (frame_->GetDocument(), gesture_manager.cc:225-227,373,449-452,680-681): `DomTreeVersion`, `StyleVersion`, the click target's DynamicTo<Element>, `IsTextNode` and `IsContentEditable` leave `GestureFrame`. TouchEventManager reads its Node facts on the Document (touch_event_manager.cc:502-533,678-697); the six `TouchEventEnvironment` leaves (IsTextNode, FlatTreeParent, IsElement, IsPseudoElement, ParentOrShadowHostElement, IsShadowIncludingInclusiveAncestorOf) are gone. `KeyboardDocument`, `KeyboardNode` and `KeyboardAccessKeyElement` are concrete core types over the Document (access key, design mode, editability, text-control state, role, caps-lock guard, had-keyboard-event), with only `KeyboardDocumentServices` (dispatch, focus, access-key action, focus-visible effects, composition, caps lock) and `KeyboardScrollNodes` as frame ports; `PageKeyboardDocument`, `PageKeyboardNode`, `PageKeyboardAccessKeyElement`, `PageKeyboardDocumentServices`, `PageKeyboardScrollNodes` and `KeyboardEventManagerFrame::KeyboardNode` are deleted (the press node resolves through `EventTargetForNode`). MouseEventManager's SVG zoom-and-pan (IsSVGDocument && ZoomAndPanEnabled, StartPan, UpdatePan, mouse_event_manager.cc:684-748,1256-1263) reads the Document; `MouseFrameViewPort::{IsSvgDocumentWithZoomAndPan, StartSvgPan, UpdateSvgPan}`, `MousePressDefaultPort::{IsSvgDocumentWithZoomAndPan, StartSvgPan}` and their three facade copies (`mouse_view`, `gesture_mouse_defaults`, `mouse_frame_services`) are gone; the pan no longer skips when an earlier leaf of the same input failed. `PageMouseFocus` reads the Document (node ids, targets, IsTextControl, selection containment) instead of the EventTarget resolver and the facade `IsTextField`. The removal notifications' Node relations are the Document's (`MouseRemovalNodeRelations for DomEventTargets`); `LocalFrameDOMDispatch::NodeRelations`, the dispatcher's relation impl and `WithNodeRelations` are gone (a Document node now counts as a shadow-including ancestor, as Blink). (20) Frame selection, focus owners and gesture frame leaves in core (`fb78eaf6`, `54d11e59`): `LocalFrameDOMDispatch` gains `Selection` (LocalFrame::Selection(), the frame's `PageFrameSelection`) and `GetDocumentFocus` (the Document's `interaction_focus` owner). MouseEventManager::TryStartDrag reads `PageFrameSelection::IsInPasswordField` (editing_utilities.cc:1711-1716, mouse_event_manager.cc:1062-1071) through `MouseDragTransactionPorts::frame_selection`; `SelectionStartsInPasswordField` leaves `MouseDragSelectionPort` and `MouseSelectionPort`. The drag target's UA-shadow walk runs in core `EventHandlerDragState` (`DragTargetPort::{GetDocument, HitTestInnerElement}` replace `TargetAt`). The drop caret is `interaction_editing`'s concrete `DragCaret` (`core/editing/drag_caret.rs`: placement, IsConnected, IsContentRichlyEditable, the drop TextEvent target, the drop selection, NodeWillBeRemoved), held by DragController as `Rc<DragCaret>`; `DragCaretPosition`, the facade `DropCaret`, its downcasts, `DragTargetContext::SetSelectionToDragCaret` (now `DragTargetContext::Selection`) and the facade `DragCaretNodeWillBeRemoved` are gone. DragController owns CanDragImage and PrepareDataTransferForImageDrag (drag_controller.cc:975-992,1033-1050) over the `DragSourceContext::{GetDocument, Selection, ImageURLAt, CachedImage, DeclareAndWriteDragImage}` leaves (replacing `CanDragImage`, `WriteImage`), and `PageFrameSelection` owns SelectEnclosingAnchorIfContentEditable (drag_controller.cc:1175-1188) and `SelectNode`. SelectionController's text-control and URL-descendant position walks are `editing_utilities::{EnclosingTextControlInnerEditorValueIsEmpty, IsFlatTreeDescendantOf}`. `PageMouseFocus` is core `FrameMouseFocus` (`core/input/mouse_focus.rs`, with `MouseFocusScrollbarHit`) over `interaction_editing`'s editing owners; the facade `mouse_focus` module is deleted. GestureManager's frame_ is core's `GestureLocalFrame` per member call: ActiveElementExists, HasPage, IsLocalRoot, LocalRootGestureManager, HitTestResultInFrame, HitTestResultAtLocation, SendContextMenuEvent(InAllowedScope), DidDispatchMouseDown, IsInsideFocusableElementOrARIAWidget, Features and ShowUnhandledTapUI read the turn, the Document and its focus owner; the facade `Context` implements only `GestureFrameHost`. A gesture tap's DidDispatchMouseDown now reaches the frame's ChromeClient (gesture_manager.cc:334-339) instead of the never-set gesture autofill/record-replay observers (removed). (21) LocalFrameView, Page and selection geometry reachable from core (`78391e87`, `3c94e302`, `cd23f903`): `LocalFrameEventDispatch` lends `View()` (LocalFrame::View(): ConvertFromRootFrame, UpdateAllLifecyclePhasesExceptPaint, ScrollableAreas, GetTapFriendlinessChecker) and `GetPage()` (Settings, FocusController::IsActive, ChromeClient::IsCursorVisible, pointer lock, the current modifiers, VisualViewport's ViewportToRootFrame / RootFrameToViewport) as `core/frame/local_frame_view.rs` interfaces, answered by the facade's `PageLocalFrameView` / `PageLocalFramePage` over the frame's resident geometry and the embedding's `LocalFrameViewOwners` (scrollable areas, gesture Settings, TapFriendlinessChecker; `SetFrameViewScrollableAreas` replaces `SetGestureTimerServices`, `SetTapFriendlinessChecker` the unused `SetGestureObservers`). MouseEventManager's view leaves are core `FrameMouseView` and its features `RuntimeMouseFeatures`; `MouseEventManagerFrame::{View, Features}` and the facade `mouse_view` are gone. GestureManager's Settings, HasView, ConvertFromRootFrame, the root and inner-node-frame lifecycle updates (now the LocalFrameRoot's and the inner node's frame views, gesture_manager.cc:270-273,343-344,432-436, not always this frame's), ViewForNode (the node Document's domWindow, gesture_manager.cc:137-138, without the view gate), HasLayoutObject (the Node's live LayoutObject), RegisterTapEvent, ScrollableAreas, RootFrameToViewport and IsOverSharedHighlight (`SelectionControllerFrame::AnnotationAtHit`) are core `GestureLocalFrame` reads; `GestureFrameHost` keeps only the pointer-stream DispatchEvent, NotifyUserActivation, CommonAncestorForClick and ClientCoordinates, and `GestureTimerServices`, `GestureNodeObserver`, `GestureObservers`, `GestureTargetState` are gone. The frame's SelectionController specialization (`FrameSelectionPosition`, `FrameFlatSelection`, `FrameSelectionPositions`, `ContainsPoint`, `FrameMouseSelection`, `SelectionControllerServices`) is `interaction_editing`'s `frame_selection_positions` / `frame_mouse_selection`, over the frame's `EditingEventDispatch`, `DocumentFocus`, SelectionControllerState and a `SelectionFrameView` (Settings, view conversion, resident hit test; the facade's `PageSelectionFrameView`); the facade `selection_positions`, `mouse_selection`, `gesture_targeting_binding` (the gesture-targeting sink is the frame's `InputErrors`) and the empty `event_handler_frame_services` are deleted (`frame_interfaces` 5.6k → 4.1k lines). Missing view/Page owners in core fail the input through `MissingSourceLeaf`. (22) Gesture pointer-stream leaves, the frame's resident layout view and the gesture mouse defaults in core (`d2b8bc97`, `bc9ff724`, `90c91b0c`): GestureManager's frame_ `DispatchEvent` (EventTarget::DispatchEvent's trusted dispatch through the frame's dispatcher), `NotifyUserActivation` (the frame's pointer user activation, `LocalFrameEventDispatch::PointerFrame`), `CommonAncestorForClick` (the flat-tree common ancestor on the frame Document) and `ClientCoordinates` (MouseEvent client coordinates over the new `LocalFrameEventDispatch::MouseCoordinateContext`) are core `GestureLocalFrame` reads; `GestureFrameHost` and `GestureManagerPorts::frame` are gone. `LocalFrameView` gains `WithLayoutOutput` (the frame's resident LayoutView as a borrowed `layout::output::LayoutOutput` for one call, as `editing_position_context` reads it) and `ConvertToRootFrame`; `LayoutOutput` gains `MouseCoordinateLayout` and `AbsoluteBoundingBoxIncludingDescendants`. The drag source's LayoutObject reads (DraggableNode's LayoutObject chain, CanDragImage's `CachedImage`, the DHTML drag image's bounding box) are core `mouse_drag_layout` over that view, and `MouseFrameGeometry::{DragLayout, DragBoundingBox}` become `WithLayoutOutput`. DragController owns SelectTextInsteadOfDrag and IsLiveHTMLAnchor over the source Document (`DraggableNodeContext::{IsElement, SelectTextInsteadOfDrag, IsLiveHTMLAnchor}` and `DragSourceContext::IsLiveHTMLAnchor` become `DraggableNodeContext::{GetDocument, CanStartSelection}`). GestureManager's mouse_event_manager_ is core `GestureMouseMember`: the frame EventHandler's MouseEventManager member with the input's turn (SetMouseDownElement, SetClickCount, ClearDragHeuristicState, HandleMouseFocus with the window's touch capabilities, HandleMousePressEvent / HandleMouseReleaseEvent over the frame's default interfaces) and the Page FocusController's FocusDocumentView (`LocalFramePage::FocusDocumentView`); the facade's `GestureMouseFrame` keeps only the compatibility mouse dispatch with its pointer click targets and the touch drag. HandleMousePressEvent's ResetDragSource and FocusDocumentView are core `MousePressFrame` leaves (the frame's drag transaction ports and the Page FocusController), leaving `MousePressDefaultPort`. Deleted: `frame_interfaces/mouse_frame_services.rs`, `PageGestureMouseDefaults::{Press, Release}`, `EventDispatcher::HandleNativeMouseFocus` (`frame_interfaces` 4.1k → 3.8k lines). Behaviour: the gesture DOM event dispatch no longer short-circuits after an earlier failure of the same pointer context nor fails the input for a target of another Document (it dispatches nothing, as `LocalFrameDOMDispatch::DispatchEvent`); the gesture tap's compatibility press/release/focus fail through the frame's shared input failure sink (and are skipped once the input has failed) instead of the gesture pointer context; ResetDragSource now runs over the drag transaction (it needs the frame's resident geometry). (23) The Page's DragController and AutoscrollController, drag source and drop leaves in DragController (`953f34c7`, `28309017`, `50f2d875`): left (d) for those two: the EventHandlingUnit constructs them once per Page (page.h `drag_controller_`, `autoscroll_controller_`) as `event_handling_unit::PageInputControllers` (with the embedding's AutoscrollController host, `autoscroll_services`) and hands them to each frame it attaches (`FrameEventHandling::{DragController, AutoscrollController, AutoscrollServices}`, `Interaction::PageInputControllers` for the embedding); `ResidentCursorOwners::{drag, autoscroll, autoscroll_services}` are gone. Core reaches them through the turn (`LocalFramePage::{GetDragController, GetAutoscrollController}`), and MouseEventManager::DragSourceEndedAt ends the Page's drag there (`MouseEventManagerFrame::DragEnded` is gone). A core ChromeClient (`interaction_default::core::page::chrome_client`: StartDragging, DeviceScaleFactor, NodeImage, DragImageForSelection, DragImageForImage, DragImageForLink) is the Page edge for the system drag and drag images, lent by `LocalFramePage::GetChromeClient` and the facade's `page_chrome_client::PageChromeClient` over the embedding's frame owner. DragController's PopulateDragDataTransfer and StartDrag hit-test the origin once through the source frame (`DragSourceContext::HitTestResultAtLocation`) and run the source containment, link/image URLs, WriteURL and DeclareAndWriteDragImage with CreateMarkup, WriteSelection, the drag overlay and StartDragging themselves; ConcludeEditDrag's DeleteSelectionAfterDraggingWithEvents / ReplaceSelectionAfterDraggingWithEvents run in DragController over the drop frame's `EditingEventDispatch` (`DragTargetContext::EditingDispatch`) into interaction_editing's DeleteSelectionCommand / ReplaceSelectionCommand (`DeleteDraggedSelection`, `ApplyDragReplacement`, `BeginDragCommandGroup`). Deleted from the facade: `PageMouseDrag`'s SourceContainsHitAt, LinkURLAt, ImageURLAt, WriteURL, WriteSelection, DeclareAndWriteDragImage, DetermineDragOverlay, DataTransferImageOverlay, SerializeDragData, StartSystemDrag and `PageDragTarget`'s BeginDragAndDropCommandGroup, DeleteSelectionAfterDraggingWithEvents, ReplaceSelectionAfterDraggingWithEvents (`mouse_drag` 921 → 684 lines, `mouse_drag/editing` 508 → 413). Behaviour: child frames share the Page's drag state and autoscroll (a middle-click or selection autoscroll is one Page controller); DragController is destroyed only with the Document of the frame whose drag source state it holds (ExecutionContextLifecycleObserver), not with every frame's Document bind; the Page's AutoscrollController animates only in the frame of its autoscrolling layout (`PageMouseAutoscroll::NeedsAnimationInFrame`); Populate/Start hit-test the origin once instead of once per leaf; drag image and serialization failures fail the input as named source leaves; the insertFromDrop beforeinput dispatches through the frame's editing dispatch rather than the pointer context. (24) The Page's AutoscrollController stops where Blink's does: EventHandler::Clear (event_handler.cc:327-347) no longer stops it (`ClearEventHandler` keeps only the DragController's ContextDestroyed); LayoutObject::WillBeDestroyed's `StopAutoscrollIfNeeded` (layout_object.cc:4086-4091, autoscroll_controller.cc:152-173) is core `AutoscrollControllerState::StopAutoscrollIfNeeded` over the stop services, and `LayoutTreeOfFrameWillBeDestroyed(frame identity)` runs it for each LayoutObject the controller holds (pressed, horizontal, vertical, autoscroll) in the frame whose Document detaches its layout tree, through `PageMouseAutoscroll::LayoutTreeOfFrameWillBeDestroyed`; the embedding calls it before the child frame's commit/removal layout detach (`LocalFrameDomain::LayoutTreeOfFrameWillBeDestroyed`, replacing the middle-click-only `StopMiddleClickAutoscrollForFrame` and `MiddleClickAutoscrollUsesFrame`) and before the root Document's (`PageState::ShutdownDocumentEngines`), with the frame identity the frame's `PageAutoscrollLayout`s report. Behaviour: an iframe binding a new Document no longer stops another frame's selection, drag or middle-click autoscroll; a middle-click autoscroll whose boxes go with a frame ends with AutoscrollEnd only (no cursor-override reset), as StopAutoscrollIfNeeded. (25) The widget's drag entries through a turn, drop and selection leaves in their owners (`68d3c797`, `9d39db12`, `e3cb746b`, `b3b815bf`, `b284b0d9`, `37829849`): WebFrameWidgetImpl's drag target actions and DragSourceEndedAt (web_frame_widget_impl.cc:650-791,1499-1525) bind one EventHandler turn over the local root (`event_handler_binding::{RunPageDragTarget, RunPageDragSourceEndedAt}`, `Interaction::{HandleTargetDrag, DragSourceEndedAt}` in `page_interaction`): core `web_frame_widget_impl::DragTarget` runs the Page's DragController over the frame's new `LocalFrameEventDispatch::DragTargetFrame` (`DragTargetFrame::WithDragTarget`), and `web_frame_widget_impl::DragSourceEndedAt` runs core `EventHandler::DragSourceEndedAt` (event_handler.cc:2477-2493: the release hit test, the target subframe's routing, GestureManager::HandleTouchDragEnd) and then DragSourceSystemDragEnded's DragController::DragEnded (moved out of the MouseEventManager member, mouse_event_manager.cc:1184-1198); the facade `TargetDrag` / `EndDrag` go. DragController owns DocumentFragmentFromDragData (drag_controller.cc:175-218), DispatchTextInputEventFor (577-597), the edit target under the drop (603-660,785-805: the file input through UA shadow hosts, IsEditable, the drag caret), its selection facts, the root editable element (669-672), UpdateDragStateAfterEditDragIfNeeded (762-767, event_handler.cc:2495-2502) and IsEditable(Document) (543) over the drop frame's `EditingEventDispatch`; `DragTargetContext` loses DocumentIsEditable, EditTarget, SelectionFacts, DispatchDropTextInput, CreateDropFragment, RootEditableElement and UpdateDragStateAfterEdit and gains only UpdateAllLifecyclePhasesExceptPaint, HitTestInnerNodeAt, SelectionContains and GetTextSettings (`mouse_drag` 684 → 616 lines, `mouse_drag/editing` 413 → 157). EventHandler::ShowNonLocatedContextMenu (event_handler.cc:2226-2382) reads its placement source in core (`FrameNonLocatedContextMenuSource`: FrameSelection facts, the focused element, `LocalFrameView::{ConvertToRootFrame, ConvertRectFromRootFrame, ConvertPointToRootFrame}`, `LocalFramePage::{ContextMenuCoordinates, GetTextSettings, GetSettings}`), so the keyboard menu and SelectionController's touch / AdjustSelectionReset menus call it directly; `NativeContextMenuFrameCoordinates` is core `core/frame/context_menu_coordinates` (re-exported as `event_handling_unit::nonlocated_context_menu_coordinates`). FrameMouseSelection owns the Document's marker owner, MarkSelectionEndpointsForRepaint (selection_controller.cc:145-160), the potential suggestion tap (selection_controller.cc:554, text_suggestion_controller.cc:215-260) and IsFocusedOrMainFrame, and `EditingEventDispatch::CreatePasteTextFragment` is a provided interaction_editing method (clipboard_commands.cc:547-553); `SelectionControllerServices` keeps Settings, ShowContextMenu and ExecutePasteGlobalSelection. Deleted: `frame_interfaces/gesture_input/event_handler_managers/context_menu.rs` (`FrameManagerState::ShowKeyboardContextMenu`), the selection services' `NonLocatedContextMenuSource` impl, menu-selection cache, node resolution and failure sink, and the facade `EventDispatcher::CreatePasteTextFragment` (`mouse_selection_services` 497 → 156 lines). Behaviour: the system drag's completion now hit-tests (kRelease) and routes to the subframe under the point, and ends a touch drag, as Blink; drag target and drag end failures fail the turn (DragSourceEndedAt returns them instead of parking them on the frame's pointer error); a non-located context menu's leaf failures fail the input at its end instead of returning from the menu call. (26) LayoutObject::WillBeDestroyed's autoscroll stop per object (6fd853ac): Layout calls `page->GetAutoscrollController().StopAutoscrollIfNeeded(this)` (layout_object.cc:4086-4091) for every LayoutObject it destroys (DOM removal detach, reattach, Document shutdown, anonymous children), through the small `layout::scroll::LayoutAutoscrollController` interface the embedding installs on each frame's LayoutEngine (`ScrollMutation::SetAutoscrollController`, bound on the LayoutView); `PageMouseAutoscroll` implements it over core `AutoscrollControllerState::StopAutoscrollIfNeeded(layout_object identity)`. `LayoutTreeOfFrameWillBeDestroyed` (core, facade and the embedding's root/child calls) is deleted; the autoscroll layout's `FrameIdentity` / `IsAttachedOutermostMainFrame` read the frame owner, not Layout or the Document, since they run inside the destroying mutation. Behaviour: a removed or reattached element's box stops a selection, drag or middle-click autoscroll it drives (before: only a whole Document's teardown did); a root-frame Document shutdown notifies AutoscrollSelectionActive(false) for a held selection autoscroll. (27) The drag frame leaves in core (3344dbb7): core `mouse_drag_frame` `FrameMouseDrag` (MouseEventManager's drag transaction: the frame EventHandler's HitTestResultAtLocation, its PointerEventManager member's HandlePointerInterruption, the DragEvent dispatch, view conversions, DragController, ChromeClient) and `FrameDragTarget` (the drop target: HasDocumentAt, drop user activation, file-input drop state and files, load drops, EventHandler's drop state, which EventHandler now holds as `DragState`, and its ScrollManager for ClearDragState) replace the facade `PageMouseDrag` / `PageDragTarget`; `LocalFrameEventDispatch` gains ExecutionContextIdentity, FrameSelectionContains, CanStartSelection, HasContentLayoutObject, NotifyUserActivation, AcceptsLoadDrops, LoadDroppedURL, SetCanReceiveDroppedFiles, FileInput (the facade `file_input_drop::DropFiles` host with EnumerateDroppedDirectory), EditingDispatch, UpdateDragAndDropAutoscroll and StopNodeAutoscroll, and `LocalFrameView` gains FrameToViewport. MouseEventManager's HandleDrag is an argument of HandleMouseDraggedEventWithDefaultPorts instead of a `MouseDraggedDefaultPort` leaf, and GestureManager's HandleDragDropIfPossible runs the MouseEventManager member (`GestureMouseFrame::HandleDragDropIfPossible` is gone). Deleted: `frame_interfaces/mouse_drag.rs`, `frame_interfaces/mouse_drag/editing.rs`, `MouseEventManagerFrame::WithDragPorts`, `DragTargetFrame` and `LocalFrameEventDispatch::DragTargetFrame`. Behaviour: drag hit tests go through EventHandler::HitTestResultAtLocation (root-frame retargeting and lifecycle update, a node of another Document is no target); drop-target hit tests convert the event from the root frame; drag leaf failures fail the input through the frame's sink instead of the pointer context; a drag event to a detached target no longer fails the input. (28) The frame interfaces in core (`4bf72011`, `916c8a5f`): PointerEventManager's and TouchEventManager's frame_ (the facade `PagePointerContext`) is core `pointer_event_manager_frame::FramePointerFrame`, constructed by the PointerEventManager member (`FramePointerEventManager::WithFrame`, which now holds mouse_event_manager_'s state) over the turn's dispatcher, its LocalFrameView and Page; its PagePointerGeometry reads are `LocalFrameView` leaves (HitTest, HitTestAdjustmentRect, BestTouchAdjustment, HitTestNode, EffectiveTouchAction, ChildrenOrSiblingsAffectedByActiveOrHover, GetHitTestRectForAdjustment, LayoutViewportScrollOffset, LayoutZoomFactor, ScrollControls = core `FrameScrollControls`, implemented by `PagePointerScrollControlOwners`), the scale factors `LocalFramePage::{DeviceScaleFactor, PageScaleFactor}`, and the EventHandlerRegistry, listener, boundary DOM, mouse dispatch (core `MouseFrameDispatch`), popup light dismiss / interest-for and widget unbuffered/touch/pan-action effects `LocalFrameEventDispatch` leaves; `PointerAdjustmentDOMFacts` is core `touch_adjustment`'s. GestureManager's pointer_event_manager_, its compatibility mouse dispatch (`GestureMouseMember` over the pointer frame) and its HitTestResult resolution (`FrameGestureHitResolver`) are built in core; the tap's click result is the click dispatch's own (`PointerMouseManager::DispatchMouseClickIfNeeded` returns it, as GestureManager::HandleGestureTap reads DispatchMouseEvent's result). SelectionController (interaction_editing's `FrameMouseSelection`), MouseEventManager's press/release/drag default interfaces and the Page AutoscrollController's selection frame and stop services run in core `mouse_selection_frame` (`FrameSelectionView` over LocalFrameView/LocalFramePage, Settings `LocalFramePage::GetMouseSelectionSettings`, context menus the frame EventHandler's ShowNonLocatedContextMenu, middle-click paste `interaction_editing` ClipboardCommands::ExecutePasteGlobalSelection, `LocalFrameView::AutoscrollLayoutForNode`, `LocalFramePage::{GetAutoscrollHost, ScheduleAnimation}`); HandleMouseFocus reads the hit's frame-view Scrollbar in core over the `LocalFrameEventDispatch::MouseFocus` host method; the drag-and-drop autoscroll update is core's, and the Page's autoscroll animation is a turn entry (`event_handler_binding::RunPageAutoscrollAnimation`, `Interaction::AnimateSelectionAutoscroll`). Deleted: `event_handling_unit::frame_interfaces` (`pointer_input`, `gesture_input{,/event_handler_managers}`, `gesture_mouse_defaults`, `mouse_selection_services`), `LocalFrameEventDispatch::{PointerFrame, SelectionFrame, MouseFrame, GestureFrame, UpdateDragAndDropAutoscroll}`, `PointerEventManagerFrame`, `SelectionControllerFrame`, `MouseEventManagerFrame`, `GestureManagerFrame`, `GestureManagerPorts`, `GestureMouseFrame`, the facade `InputCall`, `PageGestureHitFrame`, `PageGestureMouseDefaults`, `PageMouseSelectionServicesOwner`, `PageSelectionFrameView` (the browser's geometry-only FrameSelection::Contains view is `hit_testing_unit::pointer_hit_test::PointerGeometrySelectionView`), the facade `PointerNodeEventContexts`, the dead `FrameInteraction::DispatchLocalFrameMouseBoundary` / `CompleteInput` and `pointer_input_error`; the failure sinks are `event_handling_unit::{input_errors, event_handler_operations}`. Behaviour: pointer, gesture, selection and mouse-default calls no longer short-circuit after an earlier failure of the same input (the input still fails at its end); a pointer or touch event to a target of no Node dispatches nothing instead of failing the input; a pointer call without a LocalFrameView is skipped and fails the input as a missing leaf; MouseEventManager's SetElementUnderMouse / mouseup / contextmenu dispatch no longer need the pointer frame; HandleMouseFocus' detached scrollbar owner fails as a missing leaf. Left, in order: (a) done in (28): the frame-interface leaf bodies are core's; what stays facade are the dispatcher's own leaves in `event_handler_binding::manager_dispatch` (`BoundFrameDispatch`, `PageLocalFrameView`, `PageLocalFramePage` over `PagePointerGeometry`, `MouseFrameGeometry`, the listener interest and popup lifecycle) and the `MouseFocus` host method (the facade's FocusController navigation owner); (b) done in (16): `BindingRegistry::Bind` still binds each frame's dispatcher, NativeInteraction and completion per input, and `PageEventHandlerFrameRegistry` stays as the frame interfaces' input services (dispatcher, modifiers, key, page activity, cursor visibility, frame domain); `EventHandler`'s `EventHandlerRegistry` member stays an empty identity trait over `PageDispatchState`; Blink's registry (`EventHandlerRegistryTargets`, the counted per-class target sets) is `interaction_event_handling`'s `core/frame/event_handler_registry.rs`, which `webapi`'s listener registration calls; (c) done: Node::DefaultEventHandler runs EventHandler::DefaultTextInputEventHandler -> Editor::HandleTextEvent for every TextEvent (node.cc:3432-3437; `PageEventDispatcher::TextEventDefaultHandler` opens a `PageEventHandlerTextInput` for the call, and its first failure unwinds as the turn's `InteractionError::SourceInput`); the `DispatchTurn` slot (`SetTextInputDefaultHandler`, `WithDefaultHandling`) is gone. The initiators leave insertion where Blink does: paste (`PastePlainText`, `PasteFromClipboard`) only dispatches its TextEvent (clipboard_commands.cc:486-510); Editor::InsertText and the composition cancel dispatch a keyboard / composition TextEvent at EventTargetNodeForDocument (editor.cc:486-489, input_method_controller.cc:494-499); the key-binding InsertTab / InsertBacktab / InsertNewline / InsertLineBreak return the TextEvent's handled state (insert_commands.cc:88-95,160-189,218-225; a DOM InsertLineBreak runs TypingCommand directly); a text-control composition confirm dispatches typing_command.cc:100-118's IncrementalInsertion TextEvent at the focused element instead of a composition TextEvent; drop and incremental insertion keep inserting from DragController / TypingCommand (editor.cc:145-154). The editing command event is still carried on the turn; (d) done: `DragController` and `AutoscrollController` in (23); `MainThreadEventQueue` (`frame_aligned_input_queue::FrameAlignedInputQueue`) is the EventHandlingUnit's constructed per-widget object (WidgetInputHandlerManager `input_event_queue_`, widget_input_handler_manager.cc:307-312): `EventHandlingUnit::new(input_clock)` (`InteractionEngine::ForWidget`) constructs it for the widget's first Document, a committed replacement Document's unit keeps it (`ForWidgetOf`, `InteractionEngine::ForNextDocument`), and the Page routes admission, dispatch, gesture timeouts, unbuffered requests and the acknowledgement poster through `EventHandling().MainThreadEventQueue()`; `PageBeginFrame::inputs` and the domain's `document_input_queue` are gone and the queue's admission methods take `&self`; (e) done: crate `interaction_event_handling` holds core/input, core/frame and core/events (re-exported as `interaction::core`) and the unit files that name no facade type (`source_input_managers`, `mouse_autoscroll`, `keycodes`; re-exported under `interaction::event_handling_unit`); core already named no facade item (its facade edges are the frame interfaces it declares and the facade implements: `LocalFrameEventDispatch`, `LocalFrameDOMDispatch`, `LocalFrameView`, `LocalFramePage`, `VisualViewport`, `EventHandlerFrame`, `EventHandlerHitTest`, `EventHandlerTurn`, the Mouse/Pointer dispatch ports, `FrameScrollControls`, `EventHandlerScrollbar`, the Keyboard* frame traits), so no trait was added; the facade impls that became orphans moved with their types (`CursorEventHandlerState for EventHandlerCursorState`, `CursorBitmap for image_resource::ImmutableImageBitmap` into `event_handler_cursor`; `WidgetInputHandlingFlag for PointerFrameInputState` into `source_input_managers`), and the facade's blanket `CursorComputedStyle for T: NativeCursorStyleAccess` became one impl per cursor owner (`impl_cursor_computed_style!`). The facade keeps `event_handler_binding` (+ `manager_dispatch`), `event_handler_frame`, `event_handler_operations`, `event_handler_services`, `file_input_drop`, `input_errors` and `keyboard_event_manager` (+ `caps_lock`, `editing_keyboard`), which name the facade dispatcher, editing and hit-test owners; later, `MouseFrameGeometry` (with `MouseFrameGeometryRef`, re-exported as `interaction::event_dispatcher::MouseFrameGeometry`) and `page_chrome_client` (DragController's ChromeClient over it) moved into `interaction_event_handling::event_handling_unit` (the crate gains the `fileapi` value root for `EnumerateDroppedDirectory`); `event_handler_binding`, `event_handler_frame`, `keyboard_event_manager` and `file_input_drop` still name the facade `EventDispatcher`, `DomEventTargets`, `PagePointerGeometry` / `PagePointerScrollControlOwners` and `ownership`, so they stay until (f) and the dispatcher's frame leaves leave the facade
 (f) Page `InteractionHost`, `MouseFrameGeometry` (`PageMouseFrameGeometry`), `PageEventHandlerFrameInputClient` and `NativeEventHandlerEmbedding` become per-turn borrows and outputs per "Page host methods today"; not started: each is still a long-lived `Rc` (`NativeEventHandlerEmbedding` retained in `PageEventHandlerSource` by `SetEventHandlerEmbedding`, its ports cached in the per-Document `PageEventHandlerFrame`; `PageMouseFrameGeometry` stored in `FrameEventHandling::mouse_frame_geometry` at Document install), and their readers include turns the Page does not enter (script-initiated dispatch reaches `mouse_frame_geometry` through default actions and simulated clicks; EventHandler timers and autoscroll animation build an `InteractionAssembly` with `host`), so the borrow needs every `DispatchTurn` / `InteractionAssembly` entry to take the lent host, and the O methods (`SetMouseCapture`, `NotifyUserActivation`, `NotifyInput`, `StartSystemDrag`, ...) stay synchronous calls until an output keeps Blink's synchronous order (user activation and capture are read later in the same input) |
| **D1** | `SynchronousMutationObserver` fan-out to every unit; remove Page-side reset code | in progress, not yet `cargo check`ed. (1) `InteractionEngine::DidBindDocument(frame, main_frame, document)` is the one document bind, in LocalFrame::DidAttachDocument's order (local_frame.cc:1021-1030): EditingUnit (Editor typing state, FrameSelection, InputMethodController) → EventHandling (EventHandler::Clear: capture, drag, autoscroll, pointer, gesture, activation, scrollbar controls, its three timers) → Scrolling (MouseWheelEventManager::Clear, the frame's ScrollManager; for the main frame the committed wheel regions) → Focus (document focus services and navigation) → DefaultActions (input value sanitizer) → Output (close-watcher signal) → the frame's ◇ observer registers with the Document last. The facade's `BindDocumentInputLifecycle` body is split into those per-unit steps; only the standalone `browser::interaction_services::PageInteraction::Install` (no engine) still runs them through `BindDocumentInputLifecycle`. (2) Page calls the engine once per Document right after `AttachFrame`: `InstallRootDocumentInteraction` (no-script root), the root Window's script owners (`PageWindowScriptSnapshot::Create`) and `InstallFrameInteraction` (child frames); `InstallWithRetainedOwner`'s bind, the `bound_by_frame_owner` guard and Page's `Scrolling().DidInstallNewDocument()` are gone. (3) Removal: the DOM's `DocumentNodeRemovalObserver` is one `FrameDocumentObserver` per frame (weak to the frame's units, so no cycle) fanning out in Document::NodeWillBeRemoved's order (document.cc:6459-6464): FrameSelection (no translated body yet; the DOM Range fixup moves the selection), then EventHandler::NodeWillBeRemoved (MouseEventManager, PointerEventManager); `ElementRemoved` follows EventHandler::ElementRemoved (event_handler.cc:1642-1648): PointerEventManager, then MouseWheelEventManager, which now runs for every removed element instead of only the removed subtree root. (4) `DetachFrame` unregisters the frame's observer before the units drop the frame (WillDetachDocument). (5) Focus: Document::RemoveFocusedElementOfSubtree (document.cc:5788-5822) is `interaction_focus::core::dom::document::Document::RemoveFocusedElementOfSubtree`; the DOM's `SharedTree` calls the observer's `RemoveFocusedElementOfSubtree` where ContainerNode::RemoveChild does (container_node.cc:982: before WillRemoveChild, no DOM borrow held; also for the old parent in appendChild/insertBefore and for each Range removal) and once per container, children only, for textContent/innerHTML (RemoveChildren, container_node.cc:1122), then re-checks the parent (NotFoundError when a listener moved the child). A removed focused element is blurred synchronously through Document::ClearFocusedElement (blur, focusout, DOMFocusOut; OmitBlurEventOnElementRemoval is test-only), the state change leaves through the ExitGuard; with no focused element a removed element's :focus-within is cleared (ClearFocusWithinOnSubtreeRemoval, stable); during a state-preserving move only ShouldUpdateSelectionAfterLayout is set. (6) DragCaret::NodeWillBeRemoved (drag_caret.cc:82-93) runs after EventHandler in NodeWillBeRemoved for an active Document: the frame DragController's caret clears when the removed node is a shadow-including inclusive ancestor of the caret's anchor. (7) The removal blur reaches JavaScript listeners: a mutation applied from a script turn lends that turn to the DOM for its one transaction (`dom::node_removal_observer::MutationFocusTurn`, carried by `DocumentEngine::ApplyDOMMutationInTurn` → `PageState::TryApplyDOMMutationInTurn` → `dom::tree_mutation::ApplyMutation`, never retained); for a Document observed by a frame, `SharedTree` runs the focus step through the turn instead of the observer, and the turn (`ScriptMutationFocusTurn` in the binding's scoped mutation emitter, `HostRuntimeFocusTurn` in `PageScripts::ApplyMutation`) runs the same FocusUnit `Interaction::RemoveFocusedElementOfSubtree` under `PageInteraction::WithScriptRuntime`, so blur, focusout and DOMFocusOut listeners run nested in removeChild()/remove()/textContent/innerHTML in the caller's host runtime, before the parent re-check. Left: removals applied without a script turn (Page-internal mutations, `InteractionOutput::DocumentMutation` from an input turn, the WebApiEffect route) still run the observer's step with no listener dispatcher; DefaultActions closing the popup of a removed `<select>` (MenuListSelectType::DidDetachLayoutTree, select_type.cc:991-997) has no production owner: no `NativePopupMenu` implementation exists, `MenuListPopup` is never constructed, `SetSelectNativePopupIsVisible` has no caller and `PageClient::NativeSelectPopupClient` defaults to none, and the OutputUnit has no popup-close effect (only `UpdatePopupFromElement`); NodeChildrenWillBeRemoved (the DOM reports one subtree root per removal); `DidChangeLayout` (HitTestCache stays with LayoutView, see C2b); the per-unit steps move from the facade `Interaction` into the units as C4b-C8b land |
| **D2** | Delete `src/adapter/` and the empty Page interaction hosts; update AGENTS.md and crate_ladder | done for `src/adapter/` (deleted; `cargo check -p rechrom_app` passes); the Page host traits in "Page host methods today" leave with their C steps, and the "Left for" items below stay with the C rows they name. (g) adapter removal, a mechanical move: `page_event_dispatcher{,/ports}` is `event_dispatch_unit/dispatcher{,/ports}.rs` (still `interaction::event_dispatcher`), `event` and `dom_event` are `event_dispatch_unit/{event,dom_event}.rs` (`interaction::event` is now the whole `event` module), `page_event` and `page_event_path` are gone (`interaction::event_path` re-exports `interaction_event_dispatch`'s `event_path`); `interaction` (`Interaction`, `FrameUnits`, the frame binding) is the crate-root `frame.rs`, `interaction_contract` and `page_interaction` are crate-root modules; `page_form_controller` and `page_input_type` are `default_actions_unit/{form_controller,input_type}.rs` (`interaction::input_type` unchanged), and `default_actions_unit` re-exports `interaction_default`'s `form_validation`, `select_control` and `temporal_input_locale` in place of the `page_*` re-export files; `page_pointer_hit_test` is `hit_testing_unit/pointer_hit_test.rs`; `page_mouse_autoscroll`, `page_nonlocated_context_menu_coordinates`, `source_input_managers` and `page_event_handler_services` are `event_handling_unit/{mouse_autoscroll,nonlocated_context_menu_coordinates,source_input_managers,event_handler_services}.rs`; `adapter::LocalFrameScrollOwners` callers name `interaction::scroll::core::frame::local_frame_scroll::LocalFrameScrollOwners`. AGENTS.md named no adapter path and crate_ladder had no adapter allowance. (f) popup lifecycle: the adapter's `page_event_dispatcher/pointer_dom_effects.rs` is `interaction_default::default_actions_unit::popup_lifecycle` (re-exported as `interaction::popup_lifecycle`). `PopupLifecycle` (the unit's `InputTypeContext` borrow, the frame's `FrameDefaultActions`, the FocusUnit's `DocumentFocus` and `PageFocusNavigation`) implements the translated environments over the live Document: popover show/hide and light dismiss on pointerdown/pointerup (html_element.cc), HTMLDialogElement show/showModal/close/requestClose and its focusing steps, CloseWatcher and WatcherStack, HTMLDetailsElement's pending toggle task, interestfor and the menu safe triangle, with the toggle coalescing and every task posted through the Page's `PopupLifecycleServices::PostTask` as Blink posts it (no other queue). LocalFrame's history user activation moved from `PointerFrameInputState` into `FrameDefaultActions::history_activation`; `SetHadUserInteraction` / `RecordHadUserInteraction` are `PopupLifecycle` members. The dispatcher reaches it as `EventDispatcher::PopupLifecycle()` (ports.rs); `DefaultActionsHost` gained only `DispatchCloseWatcherEvent`, `ClearFocusedElement`, `LastKnownMousePositionInViewport` and the two history-activation notifications. Left for (f): the popover / dialog / watcher state stays on `dom::Document::PopupLifecycleState` (Blink keeps the WatcherStack on LocalDOMWindow; it moves with the Window owner); transient user activation (`UserActivationState`) is still `PointerFrameInputState` in EventHandling; `PopupLifecycle` is rebuilt per call from `InputTypeContext` like the other default actions. (d) host input, cursor and scroll controls, not yet `cargo check`ed: the host `InputEvent` values (`input_event`), the embedding clock (`host_event_clock`), the generated-fling wheel sidecar (`generated_fling_input`) and the widget's MainThreadEventQueue admission (`frame_aligned_input_queue`) are `event_handling_unit/*` (still `interaction::input_event` and `interaction::frame_aligned_input_queue`, now also `interaction::host_event_clock` and `interaction::generated_fling_input`); cursor selection (`page_cursor`, with `cursor_image`) is `hit_testing_unit::cursor`; the native scrollbar and resizer pointer controls (`page_pointer_scroll_controls`) are `scrolling_unit::pointer_scroll_controls`; the facade's NativeInteraction surface (`native_interaction`) is the crate-root module `interaction::native_interaction`. Page and the app name the new paths. Then, not yet `cargo check`ed: the host values carry what the browser sends Blink. `KeyEvent::edit_commands` is `Vec<interaction_input::public::mojom::input::input_handler::EditCommand>` (`blink.mojom.EditCommand` name/value), resolved to its `EditingCommandType` and executed with its value in WebFrameWidgetImpl's HandleCurrentKeyboardEvent (`editing_keyboard`); `CompositionEvent` / `TextInputEvent::spans` are `interaction_input::ui::base::ime::ime_text_span::ImeTextSpan` (`ui::ImeTextSpan`), converted by `interaction_editing`'s `ime::ime_text_span_vector_builder::Build` (`ImeTextSpan::FromUi`, ImeTextSpan(const ui::ImeTextSpan&)) on entry to SetComposition / CommitText; the app's DevTools keys and macOS selectors and the browser tests send `EditCommand`s. `input_event`, `host_event_clock` and `generated_fling_input` are `interaction_input::host::*` and `frame_aligned_input_queue` is `interaction_input::platform::widget::input::frame_aligned_input_queue` (`input_event::Offset` is `foundation::LayoutOffset`); the facade keeps `interaction::{input_event, host_event_clock, generated_fling_input, frame_aligned_input_queue}` and the `event_handling_unit::*` paths as re-exports; HostEventClock's `EventClock` impl is in `interaction_event_dispatch` (`core/dom/events/event.rs`). Left for (d): `hit_testing_unit::cursor` still names `adapter::interaction::Interaction` (its `adapter::resident_editing_positions` import is now `interaction_editing`'s, (b)), and `native_interaction` still names `adapter::event` and `adapter::interaction_contract`. (b) editing, not yet `cargo check`ed: `page_editing_visible_position{,/*}`, `resident_editing_positions`, `page_editing_context` and `page_selection_markup` moved into `interaction_editing` (C5b (5)); `page_editing_owners` is `editing_unit::editing_owners`. (e) editing, `cargo check -p rechrom_app` passes: `page_frame_selection`, `editing_unit/editing_owners` and `page_markup_sanitization` are `interaction_editing` (C5b (6)); `page_input_method_controller{,/**}` and `page_event_dispatcher/editor_commands.rs` with its siblings are `editing_unit/{input_method_controller,editor_commands}` (C5b (7)). Then, not yet `cargo check`ed: those two are `interaction_editing`'s `ime::local_input_method_controller{,/**}` and `commands::local_editor_commands{,/*}` over `EditingEventDispatch` (C5b (8)), with Editor::Command execution moved out of `dispatcher.rs`; the facade keeps glob re-exports, `event_handler_text_input` and `event_dispatch_unit/editing_dispatch.rs`. Left for (e): the C5b (8) leftovers. (a) EventHandler, `cargo check -p rechrom_app` passes: `page_event_handler_binding{,/manager_dispatch}`, `page_event_handler_frame`, `page_keyboard_event_manager{,/*}`, `page_mouse_focus` and the `page_event_dispatcher` operation files are `event_handling_unit/*` (C8b (11)); 11 state operations run in their core members (C8b (12)). Left for (a): the other 66 `*Dispatch` operations and their bodies in `event_handling_unit::operations` still run on the facade `EventDispatcher` (they move into core/input once the dispatcher services they use, which `page_event_dispatcher.rs` and its editing/focus/default-action children still own, are below the facade); `PageEventHandlerFrame` / `HitTest` / `DocumentState` / `Chrome` / `Input` are still assembled per input (C8b (b)); `page_event_dispatcher/pointer_dom_effects.rs` (popover, close watcher, user activation) stays with DefaultActions; `page_mouse_autoscroll`, `page_pointer_hit_test`, `page_event_handler_services` and `source_input_managers` remain in the adapter (c) focus, not yet `cargo check`ed: the adapter holds no focus code. `page_focus_controller` (Document's focus transaction owner `DocumentFocus`, `DocumentFocusTurn`, `DocumentFocusLifecycle`) is `interaction_focus` `core/dom/document_focus.rs`, with `DocumentFocusOwner` / `DocumentFocusElement` made concrete (the transaction takes `&DocumentFocus`); `page_element_focusability` is `core/dom/element_focusability.rs` (`ElementFocusLayout`, `ElementFocusability`); Element's `FocusableState` / `IsMouseFocusable` / native arrow-key virtuals and the HTMLElement / input / select / textarea `NativeArrowKeyAxes` moved down from `interaction_default` (which re-exports them) to `core/dom/element.rs`, `core/html/html_element.rs`, `core/html/forms/*`; `page_focus_navigation{,/focusgroup}` (`PageFocusNavigation`, its Owner / Actions / SpecialOwners, the frame ports, focusgroup trees and `QueryGridFocusgroup`) is `core/page/focus_navigation_owner{,/focusgroup}.rs`; `DocumentFocusHost` is the concrete `PageFocusNavigationOwner` and `FocusNavigationTree` a concrete struct. `interaction_focus` now also depends on `layout` (facade) and `layout_style`; `dom::DOMInputType::IsSteppable` (input_type.cc:937-966) replaces the facade's InputType lookup. The leaves above the crate are FocusUnit's (`focus_unit.rs`): `FrameFocusClient` (◇ `DocumentFocusClient`: Editor composition, select type-ahead, Element::UpdateSelectionOnFocus, FrameSelection focus/activation), `SelectionFocusActions` (FrameSelection::SetFocusedNodeIfNeeded, kept by `FrameFocus`), `FocusDocumentEventTarget` and `FrameFocusEmbedder` (the FrameSelection host and cross-Document focus event destinations; `BindFocusNavigation` takes it, Page implements it for the root and child frames), and the dispatcher's ◇ `FocusgroupKeyboardTurn`. The editing `*ForFocus` re-exports callers name `interaction_editing::core::editing::editing_position_context` directly. Left for (c): the Page focus ports (C4b); `page_mouse_focus` is now `event_handling_unit::mouse_focus` ((a), C8b) |
| **E1** | Iteration build; run A2 and compare | |
| **E2** | Fat-LTO Release; run A2; push | |

### The compatibility Event (removed with C3b / C6b)

Besides the translated Blink `Event` (`interaction_event_dispatch`), the
facade keeps a flat Rechrom-only `adapter::event::Event` (about 30 public
fields: `r#type`, `target_node_id`, `default_handled`, `button`, `key`, ...)
with the real event in its `canonical` field. Every dispatch projects one
into the other (`AttachPath`, `EventDispatcherProjection`), and the default
actions and the facade's InputType implementations read the copy. It is a
parallel model. Dispatch is driven by it today: `EventProjection::new` builds
the Blink event from its fields, and `SyncTo` / `Apply` / `Finish` copy state
back and forth. The removal, in order:

1. Readers to native: default actions, the facade InputTypes, validation and
   editing read and write the translated `Event` (type, trusted,
   defaultPrevented / DefaultHandled, button, key, modifiers, target) through
   accessors over the live object, never a copy.
2. Drop the projections: with no reader left, `SyncTo`, `Apply`, `Finish`
   and `BindingEvent` go.
3. What remains is a creation request (type, init flags, button, modifiers,
   key, related target) that `EventProjection::new` turns into the Blink event
   once: rename it `SyntheticEventInit` and strip the read-back fields.

Progress: step 1 is done for the default actions, the facade InputTypes and
the temporal input (`DefaultEvent`, a view over the live Event), and for the
JS Event members (`webapi`'s bound Event getters read the translated Event).
Still on the copy: the binding record's identity and dispatch state (final
target and path, for JS GC references), the listener-invocation argument,
and synthetic event creation (`MakeSyntheticEvent`). The last role is tied to
`webapi`'s JavaScript-implemented `Event` class (`dom_webidl.js`): a script
`new Event()` is a JS object whose state lives in a JS WeakMap and reaches the
host as a synthetic handle, and the compatibility Event stands in for it until
dispatch creates the Blink event. Backing `new Event()` with a translated
Event (Blink creates it in the constructor) is a `webapi` bindings change and
precedes step 3.

Since then: script `new Event/UIEvent/MouseEvent` are native (`9f0c70d0`),
and the default actions create their events as Blink does and dispatch the
Blink Event itself (`e65625b8`): `InputTypeContext::DispatchEvent`
(Node::DispatchEvent) and `DispatchScopedEvent` (Node::DispatchScopedEvent),
with `DispatchInputEvent` / `DispatchChangeEvent` helpers, a translated
`SubmitEvent` (`interaction_event_dispatch::core::events::submit_event`),
and `Event::Create*` for reset, invalid, search and readystatechange. The
file-input drop events follow (`52e7da7a`).

### Plan for the rest of C3b and C6b

**C3b, compatibility Event: done** (`e65625b8`, `52e7da7a`, `646c7d89`,
`3acb6664`). All four steps landed: every creation site builds the Blink
`Event::Create*` / `FocusEvent` / `SubmitEvent` of its Chromium caller (focus
events are created by the destination Document's own dispatcher, so a
cross-document related target resolves there); `EventListenerInvocation`
carries the dispatched `EventRef`; webapi's `BoundEvent` wraps that
`EventRef` (identity `EventRef::Identity`, path, final target, submitter and
related target read from the Event, dispatch end = not being dispatched);
`SyntheticEventHandler` takes the script's own `EventRef`; Page and Open
dispatch through `Interaction::DispatchNativeDOMEvent` /
`DispatchEventForBindings` and `CreateLifecycleEvent`;
`InteractionDOMEvents::Dispatch` takes an `EventRef`. `adapter::event::Event`,
`MakeEvent`, `MakeSyntheticEvent`, `EventProjection::new`,
`EventProjectionOptions`, `EventDispatchState`, the compatibility `EventPath`
and the `SyntheticEventDispatcher` closure are deleted (no
`SyntheticEventInit` was needed). Left for the C3b row: `PageDispatchPorts`
and `PageSimulatedClickPorts` are still per-dispatch port structs (one
`EventDispatcher` with its in-flight stack is the unit's next step), the
selectionchange flags keep the old values until FrameSelection's creator is
translated, and focus events do not yet carry
`FocusParams::source_capabilities`.

With the closure gone, the five `page_focus_controller::FocusController`
constructions differed only in the `FocusEventDispatch` they lent. C4b
folded them into one per-Document owner, `page_focus_controller::DocumentFocus`
(Blink `Document::SetFocusedElement` state and its leaves, not the Page
`FocusController` `focus_unit.rs` holds, which it reaches through
`lifecycle.PageFocusTarget`), kept by the frame's `FrameFocus` on
`FocusUnit`; each call passes the turn's dispatcher.

**C6b, DefaultActionsUnit**:

1. *Crate edge.* `interaction_default` depends on `dom` (an allowed upstream
   edge, as for `interaction_event_dispatch` in C3b). The unit type
   (`DefaultActionsUnit`) is constructed once per frame and owns what
   `DefaultActionState` holds today (anchors, forms, form resets, controls,
   labels, select type-ahead and list-box state), the pre/run activation
   state (`DefaultActivationState`, today a per-dispatch `RefCell` in
   `PageDispatchPorts`) and the open popup.
2. *NodeDefaultActions in the unit.* `HasActivationBehavior`,
   `LegacyPreActivationBehavior`, `RunActivationBehavior`,
   `DefaultEventHandler` and `IsHTMLSelectElement` move from `ports.rs` into
   the unit with `page_default_event_handler.rs` and `anchor.rs`; the
   middle-click autoscroll, TextEvent and keyboard tails stay calls into
   EventHandling / Editing through the unit's call edges.
   Done (C6b row): the move happened without waiting for C4b / C5b by
   lending the facade owners through one `DefaultActionsHost` borrow of the
   frame's dispatcher instead of carrying them in `InputTypeContext`. When
   the Document focus owner moves onto `FocusUnit` (C4b) and the editing
   owners onto `EditingUnit` (C5b), their host methods become direct calls
   on those units and the host keeps only the EventDispatchUnit edges, the
   turn's geometry and the C8b tails. The pre/run activation state is no
   longer a `DispatchTurn` entry: it is `DefaultActions`, on the dispatch's
   stack. The per-frame owner (`DefaultActionState`, the form navigation
   preparation) is the unit's `FrameDefaultActions`.
3. *One InputType model.* Done for the InputTypes (C6b row (4)); the form,
   select, `<button>` and text-control value ports listed there remain.
   The facade types merge into the translated ones,
   whose `*Operations` traits they already implement: `CheckableInputType`
   into `base_checkable_input_type` / `checkbox_input_type` /
   `radio_input_type`; `TextFieldInputType` into `text_field_input_type` and
   `HTMLInputElement::DefaultEventHandler`; `ButtonInputType` into
   `base_button_input_type` / `keyboard_clickable_input_type_view`;
   `RangeInputType` into `range_input_type`; the select types into
   `html_select_element` / `select_type`; `PageTemporalInput` into
   `temporal_input_type`; `CreateInputType` becomes InputType::Create keyed by
   `DOMInputType`. With concrete DOM the Operations impls become the
   translated classes' own element accessors, and the remaining
   `cpp: interaction/…` citations (Rechrom inventions) go. Still to translate
   on the way: the search type's OnSearch task and
   `DispatchFormControlChangeEvent` before implicit submission, and the
   select keyboard submission's underlying event.
4. *Page hosts.* Done for two: the `SelectControlHost` outputs (popup
   update, AXObjectCache control notifications, selection-changed, form tool
   cancel, form reset, NotifyFormStateChanged's DidUpdateCurrentHistoryItem)
   and `ValidationMessageClient` (show / hide) are `ChromeEffect`s emitted
   through the frame's `OutputEmitter` (`8b9c0718`, `4d01ac3f`); Page applies
   them in `PageState::ApplyInteractionOutput`. `SelectControlHost` keeps
   only turn borrows (layout facts, the ExistingAXObjectCache gate, the
   locale string), the user-interaction task runner and the two Layout
   requests (`ScrollOptionIntoView`, the inner-element style); the task
   runner becomes an engine task with C8b. Open:
   `AnchorNavigationHost` is mostly not outputs:
   `CreateHyperlinkFrameLoadRequest` and `FindOrCreateFrameForNavigation`
   return the request and the target frame synchronously, as FrameLoader
   does, and `SendPings` / `HandleDownloadAttribute` run Page-side
   translations (`anchor_element_utils`, PingLoader, download) in the
   current script invocation. They become `OutputUnit` effects only once
   those translations move behind the frame client (a `BeginNavigation` /
   `SendPings` / `Download` value carrying the completed request); the
   modifier and server-map reads are turn borrows and the delayed navigation
   task an engine timer. `FormNavigationPreparation` is the target frame's
   synchronous FrameLoader check (cancel parsing, readystatechange,
   client-navigation reset) and becomes a `DispatchHost` frame-lifecycle
   request; that needs the turn's `DispatchHost` reachable from the default
   actions, which today run inside the frame's dispatcher without it (C8b
   gives the turn scope to the units).
5. *Rename* `interaction_default` → `interaction_default_actions` once
   `core/editing` and `core/page/focus_*` have moved to their own crates
   (C4b, C5b); renaming before then conflicts with those moves.

### E1 for the structural phase (A–C "a" steps)

Iteration build at `a51c9570` and the headless interaction matrix (button
click, click focus, insertText, key events, Tab focus, checkbox, label click,
summary click, required-field submit, hover, wheel scroll, link navigation),
compared with the pre-refactor binary (`c1493637`): **identical, 10/12 on
both**, no page errors or panics. The two failures exist before the refactor
too and are open bugs, not regressions: clicking `<summary>` does not set
`open` on its `<details>`, and clicking a submit button with an empty
`required` field does not fire `invalid` (`validity.valueMissing` is true).

### Script Events backed by Blink Events (webapi, part of C3b)

Today a script-visible event is one of two kinds: a host-bound event (an
Event the engine dispatched, a `BoundEvent` record whose members
`GetBoundEvent` reads from the translated Event) or a JS-constructed event
(`new Event()` and the ten subclasses in `dom_webidl.js` / `window_webidl.js`:
plain JS objects with their state in JS fields and the `eventStates`
WeakMap, which reach the host only at `dispatchEvent`). Blink has one kind:
every Event is native.

Target, following the pattern `EventTarget` already uses
(`__eventTargetCreate`):

1. Each JS event constructor calls `__eventCreate(interface, type, init)`.
   The host builds the translated Event of that interface from the init
   dictionary (the `*_init` structs and constructors in
   `interaction_event_dispatch::core::events`), binds it
   (`BindConstructedNative`) and returns its host object; the constructor sets
   its prototype to `new.target.prototype` and returns it. No JS-side event
   state remains (`eventStates` goes).
2. Every member is answered by `GetBoundEvent` from the translated Event,
   including the subclass members JS computes today (`detail`, `view`,
   `screenX`, `pageX`, `offsetX`, `movementX`, `buttons`, `relatedTarget`,
   `getModifierState`, `init*Event`).
3. `dispatchEvent(event)` dispatches that native Event (the retained-wrapper
   path), never a compatibility copy.
4. Members holding script values (`CustomEvent.detail`, `MessageEvent.data`,
   `PopStateEvent.state`, `ErrorEvent.error`) keep the value on the host
   object, traced for GC like other host references.

Phases: (a) Event, UIEvent, MouseEvent, InputEvent, the interfaces the
engine's default actions and the interaction matrix exercise; (b)
CustomEvent, ErrorEvent, MessageEvent, PopStateEvent, HashChangeEvent;
(c) FormDataEvent, NavigateEvent, NavigationCurrentEntryChangeEvent. Each
phase ends with every class it touches fully native.

### Verification after the first Event steps (`a64ee048`)

Iteration build and the matrix extended to 15 cases (adds a click listener
reading `clientX`/`clientY`, a keydown listener reading `key`, and a script
`dispatchEvent(new MouseEvent('click'))` on a checkbox): **13/15**, against
11/15 for the pre-refactor binary. No regressions, no page errors or panics.
Two script-visible bugs are fixed by reading the Blink Event directly: the
pre-refactor binary gave listeners `clientX/clientY` 0/0 and an empty
`key`. The two remaining failures are the existing summary and `invalid`
bugs above.

### Why the "b" steps are large

The adapter layer exists because no translated package depends on `dom`:
each reaches the DOM through its own port traits, and the facade's former
`src/adapter/` implemented them (396 impls).

| Package | Port traits | Depends on `dom` | Lines |
|---|---|---|---|
| `interaction_event_dispatch` | 102 | no | 16,452 |
| `interaction_hit_testing` | 76 (59 after C2b) | no (yes after C2b) | 11,929 |
| `interaction_default` | 369 | no | 72,486 |
| `interaction_scrolling` | 41 | no | 5,157 |
| `interaction_event_handling` (C8b split) | 121 (frame interfaces) | yes | 18,660 |

Each "b" step therefore gives one package the `dom` dependency (an allowed
upstream edge: `dom` depends on no interaction crate) and rewrites its Blink
classes to hold DOM nodes as Blink's `Member<Node>` / `EventTarget`, deleting
the port traits and their adapter impls. Order: `interaction_event_dispatch`
(C3b), `interaction_hit_testing` (C2b), `interaction_scrolling` (C7b), then
`interaction_default` with its split (C4b, C5b, C6b), then the facade's
EventHandler managers (C8b).


### Page host methods today

Page implements these traits for the engine today; the C steps remove them.
Each method is marked
**O** (an output: becomes an effect), **B** (a per-turn borrow: answered from
`TurnScope`) or **T** (a timer or task: owned by the engine).

| Trait (Chromium owner) | O | B | T |
|---|---|---|---|
| `PageEventHandlerChromeClient` (ChromeClient) | `WillDispatchPointerDown`, `DidDispatchMouseDown`, `MouseDidMoveOverElement` (tooltip), `ClearToolTip` | | |
| `PageEventHandlerCursorClient` (EventHandler cursor) | `SetCursor` half of `SelectAndSetCursor` | `SelectCursor` half (HitTesting) | `CursorUpdateTimerFired` |
| `PageEventHandlerFrameInputClient` (LocalFrame / WebFrameWidget) | `SetMouseCapture`, `NotifyUserActivation`, `SetCaretBlinkingSuspended` | `HasClient`, `ShouldDiscard(Gesture)EventTargetingFrame` | |
| `InteractionHost` (WebFrameWidgetImpl) | `NotifyInput`, `TouchAccessibilityHover`, `HandlePopupKeyEvent` | `HasRootView`, `HasLocalRoot`, `PagePopupCopyPasteEnabled`, `FocusedPluginKeyboardState`, `InputTimestamp`, `Transform{Mouse,Pointer,Wheel,Gesture}Event`, `EnterCurrentInputEvent` | |
| `MouseFrameGeometry` (DragController, AutoscrollController, LocalFrameView) | `LoadDroppedURL`, `DragTargetStateChanged`, `StartSystemDrag`, `ScheduleAutoscrollAnimation` | `DragLayout`, `DragBoundingBox`, `DragFrameToViewport`, `AutoscrollLayoutForNode`, `HasContentLayout`, `HasFrameView`, `HasLayoutObject`, `IsUserScrollable`, `IsCanvasLayoutObject`, `LayoutZoomFactor`, `DevicePixelRatio`, `LayoutViewportScrollOffset`, `ConvertFromRootFrame`, `RootFrameToViewport`, `PointerLockPosition`, `SimulatedClickRootFrameCenter`, `NonLocated*`, `AcceptsLoadDrops`, `EnumerateDroppedDirectory`; drag images (`NodeDragImage`, `SelectionDragOverlay`, `ResourceDragImage`, `LinkDragImage`) move into `StartSystemDrag` as a node to paint | |
| `ValidationMessageClient` | `Apply` (show / hide bubble) | | |
| `SelectControlHost` (HTMLSelectElement, ChromeClient popups) | `ScrollOptionIntoView`, `NativePopupClient.UpdateFromElement`, `AccessibilityClient.Notify`, `FormToolClient.CancelActiveScriptTool`, `DidChangeSelectionInSelectControl`, `NotifyFormStateChanged`, `FormElementReset`, `SetInnerModifiedStyleOutsideStyleRecalc` | `HasLayoutObject`, `HasLayoutBox`, `MultipleOptionsSelectedText` (a locale value) | `PostUserInteractionTask` |
| `AnchorNavigationHost` (HTMLAnchorElement, LocalFrameClient) | `SendPings`, `HandleDownloadAttribute`, `CreateHyperlinkFrameLoadRequest`, `FindOrCreateFrameForNavigation` (→ `BeginNavigation`) | `ServerMapContentPoint`, `CurrentInputNavigationModifiers`, `NewTabModifierSetFromIsolatedWorld`, `CanReadContent`, `HrefTranslateEnabled` | `PostDelayedNavigationTask`, `SetDelayedNavigationTaskHandle` |
| `FormNavigationPreparation` | `Prepare` (→ `SubmitForm`) | | |
| `EventClock` | | `Now` | |
| `LocalFrameFocusHost` (LocalFrame / LocalFrameView / ChromeClient focus leaves; formerly `FocusNavigationLayout`, `FocusNavigationFramePort`, `DocumentFocusLifecycle`) | `FrameEffect`, `FocusedElementChanged`, `ApplyNativeScrollResult`, `StopAutoscroll`, `TakeFocus` | `WithLayout`, `WithLayoutMut`, `HasView`, `IsPageFocused`, `FrameTree`, `PageFocusTarget`, `CanTakeFocus` | |
| `PageScrollRuntime`, `ProgrammaticScrollAnimatorSink` (ScrollableArea, ScrollAnimator) | moved with `ScrollingUnit` in step 7 | | |
| `LayoutShiftInputTracker`, `MarkupSanitizationHost` | kept: Page-side services outside interaction | | |

`UpdateStyleAndLayoutForFocus` is a lifecycle request, not a borrow: focus
navigation needs clean layout in the middle of a turn. It becomes
`DispatchHost::UpdateStyleAndLayout` (Chromium's
`Document::UpdateStyleAndLayoutForNode`), the same call `EventHandler` makes
before hit testing.


# Translation reference

The sections below record the Chromium sources each package translates.

### Source baseline

- Chromium checkout: `/Users/zhenghuaiyu/chromium/src`
- Chromium revision: `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`
- Translation unit: one Chromium logical `.h`/`.cc` pair becomes one `.rs`
  module. Header-only sources become one `.rs` module.
- Rust modules preserve the Chromium relative directory below `src/`. For
  example, Blink's `core/dom/events/event.{h,cc}` maps to
  `interaction_event_dispatch/src/core/dom/events/event.rs`.

This plan is the scope definition, not a separate mapping/status ledger. Each
translated Rust file carries its own source revision and source line ranges.
Translated blocks remain in Chromium declaration/definition order and use a
source marker immediately before the corresponding Rust block:

```text
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/events/event.h:123-151
// Source: third_party/blink/renderer/core/dom/events/event.cc:207-244
```

Mechanical Rust differences such as ownership wrappers, error types, and
traits may change the number of Rust lines. They must not change source method
order, lifecycle, state ownership, or algorithm branches. Rechrom adapters are
kept in the package facade and are never mixed into translated source modules.


### `interaction_input`

Owns host-event values, coalescing rules, timestamps/phases, and frame-aligned
main-thread admission. It has no DOM or rendering dependency.

Complete logical source pairs in the replacement scope:

| Rust module | Chromium sources |
| --- | --- |
| `public/common/input/web_input_event.rs` | `public/common/input/web_input_event.h`, `common/input/web_input_event.cc` |
| `public/common/input/pointer_id.rs` | `public/common/input/pointer_id.h` |
| `public/common/input/web_pointer_properties.rs` | `public/common/input/web_pointer_properties.h` |
| `public/common/input/web_mouse_event.rs` | `public/common/input/web_mouse_event.h`, `common/input/web_mouse_event.cc` |
| `public/common/input/web_mouse_wheel_event.rs` | `public/common/input/web_mouse_wheel_event.h`, `common/input/web_mouse_wheel_event.cc` |
| `public/common/input/web_pointer_event.rs` | `public/common/input/web_pointer_event.h`, `common/input/web_pointer_event.cc` |
| `public/common/input/web_keyboard_event.rs` | `public/common/input/web_keyboard_event.h`, `common/input/web_keyboard_event.cc` |
| `public/common/input/web_coalesced_input_event.rs` | `public/common/input/web_coalesced_input_event.h`, `common/input/web_coalesced_input_event.cc` |
| `platform/widget/input/main_thread_event_queue_task.rs` | `platform/widget/input/main_thread_event_queue_task.h` |
| `platform/widget/input/main_thread_event_queue_task_list.rs` | `platform/widget/input/main_thread_event_queue_task_list.{h,cc}` |
| `platform/widget/input/main_thread_event_queue.rs` | `platform/widget/input/main_thread_event_queue.{h,cc}` |

Small upstream value dependencies are translated in the same crate rather than
redeclared without provenance:

| Rust module | Chromium sources |
| --- | --- |
| `public/mojom/input/input_event.rs` | `public/mojom/input/input_event.mojom` (`Button`, `DispatchType`, `EventType`, `RailsMode`) |
| `ui/events/types/event_type.rs` | `ui/events/types/event_type.h` |
| `ui/events/event_latency_metadata.rs` | `ui/events/event_latency_metadata.h` |
| `base/time/time.rs` | `base/time/time.h` (`TimeTicks` value ranges only; the embedding retains the clock) |

`web_gesture_event` and touch/drag platform events are follow-up translation
scope beyond the initial facade contract.

### `interaction_event_dispatch`

Owns DOM Event values, listener registration state, immutable dispatch paths,
retargeting contexts, capture/target/bubble propagation, cancellation, and
mouse/pointer boundary dispatch. DOM remains the tree/path-snapshot owner.

Event value modules:

| Rust module | Chromium sources |
| --- | --- |
| `core/dom/events/event.rs` | `core/dom/events/event.{h,cc}` |
| `core/dom/events/event_dispatch_result.rs` | `core/dom/events/event_dispatch_result.h` |
| `core/events/mouse_event.rs` | `core/events/mouse_event.{h,cc}` |
| `core/events/pointer_event.rs` | `core/events/pointer_event.{h,cc}` |
| `core/events/keyboard_event.rs` | `core/events/keyboard_event.{h,cc}` |
| `core/events/wheel_event.rs` | `core/events/wheel_event.{h,cc}` |
| `core/events/focus_event.rs` | `core/events/focus_event.{h,cc}` |
| `core/events/input_event.rs` | `core/events/input_event.{h,cc}` |
| `core/events/composition_event.rs` | `core/events/composition_event.{h,cc}` |

Listener and dispatch modules:

| Rust module | Chromium sources |
| --- | --- |
| `core/dom/events/event_listener.rs` | `core/dom/events/event_listener.h` |
| `core/dom/events/registered_event_listener.rs` | `core/dom/events/registered_event_listener.{h,cc}` |
| `core/dom/events/event_listener_map.rs` | `core/dom/events/event_listener_map.{h,cc}` |
| `core/dom/events/event_target.rs` | `core/dom/events/event_target.{h,cc}` |
| `core/dom/events/event_target_impl.rs` | `core/dom/events/event_target_impl.{h,cc}` |
| `core/dom/events/node_event_context.rs` | `core/dom/events/node_event_context.{h,cc}` |
| `core/dom/events/tree_scope_event_context.rs` | `core/dom/events/tree_scope_event_context.{h,cc}` |
| `core/dom/events/window_event_context.rs` | `core/dom/events/window_event_context.{h,cc}` |
| `core/dom/events/event_path.rs` | `core/dom/events/event_path.{h,cc}` |
| `core/dom/events/event_dispatcher.rs` | `core/dom/events/event_dispatcher.{h,cc}` |
| `core/dom/events/event_dispatch_forbidden_scope.rs` | `core/dom/events/event_dispatch_forbidden_scope.{h,cc}` |
| `core/input/boundary_event_dispatcher.rs` | `core/input/boundary_event_dispatcher.{h,cc}` |
| `core/input/event_handling_util.rs` | `core/input/event_handling_util.{h,cc}` |

### `interaction_hit_testing`

Owns hit-test request/location/result semantics and traversal decisions. It
borrows Layout's resident fragments and Paint's canonical property/transform
sidecars. It must not translate an entire painter merely to obtain its
`NodeAtPoint` methods.

Complete logical source pairs:

| Rust module | Chromium sources |
| --- | --- |
| `core/layout/hit_test_phase.rs` | `core/layout/hit_test_phase.h` |
| `core/layout/hit_test_request.rs` | `core/layout/hit_test_request.{h,cc}` |
| `core/layout/hit_test_location.rs` | `core/layout/hit_test_location.{h,cc}` |
| `core/layout/hit_test_result.rs` | `core/layout/hit_test_result.{h,cc}` |
| `core/layout/hit_test_cache.rs` | `core/layout/hit_test_cache.{h,cc}` |
| `core/layout/svg/transformed_hit_test_location.rs` | `core/layout/svg/transformed_hit_test_location.{h,cc}` |
| `core/paint/hit_testing_transform_state.rs` | `core/paint/hit_testing_transform_state.{h,cc}` |
| `core/page/event_with_hit_test_results.rs` | `core/page/event_with_hit_test_results.h` |

Shared-source translated ranges, kept as modules with the same Chromium name:

- `core/paint/box_fragment_painter.rs`: declarations and definitions for
  `HitTestContext`, `NodeAtPoint`, `HitTestAllPhases`, child/item/text/SVG hit
  traversal, and hit-test visibility helpers only.
- `core/layout/layout_inline.rs`: `NodeAtPoint` and culled-inline hit-test
  declarations/definitions only.
- `core/paint/paint_layer_hit_test.rs`: the `PaintLayer::HitTest`, layer-child,
  fragment, transform, clip and border-shape hit-test declarations/definitions
  from `paint_layer.{h,cc}` only. The separate module name avoids overwriting
  Paint's resident `PaintLayer` owner.

Any required non-hit-test painter code stays in `paint`; this crate calls it
through borrowed canonical values rather than duplicating it.

### `interaction_default`

Owns source default actions for controls, activation and form submission.
Focus is `interaction_focus`; text editing and selection are
`interaction_editing`. It depends on `dom` and `interaction_output`: the
DefaultActionsUnit (`default_actions_unit`) runs the Node default actions
(`NodeDefaultActions`) over the live Document and reaches the frame's
dispatcher only through its `DefaultActionsHost` borrow (C6b).

### `interaction_editing`

Owns Blink editing (step C5b): FrameSelection, SelectionController, Editor
and the editing commands, InputMethodController, visible positions,
iterators, markers and serializers, at their `core/editing` paths.
`interaction_default` depends on it, never the reverse. It depends on `dom`
and reads the live Document directly for DOM-only editing work (markup
serialization, fragment creation, EditingStrategy traversal, selection focus),
and reads resident LayoutObjects through the `layout` facade
(`core/editing/editing_position_context`), as `interaction_scrolling` does.
For clipboard and drag markup, the browser's `EditingMarkupHost` and the
staging document's `MarkupSanitizationLifecycle` lend their clean document,
layout output and style queries to a synchronous `MarkupWriter`. Editing owns
both serialization walks and the staging loop's error handling.
Element::IsFocusable, which SelectionHasFocus and FrameCaret read, comes
from `interaction_focus` (Editing → Focus).

| Rust module | Chromium sources |
| --- | --- |
| `core/editing/editor.rs` | `core/editing/editor.{h,cc}` keyboard/text default-action ranges |
| `core/editing/frame_selection.rs` | `core/editing/frame_selection.{h,cc}` selection mutation ranges |
| `core/editing/selection_controller.rs` | `core/editing/selection_controller.{h,cc}` pointer-selection ranges |
| `core/editing/ime/input_method_controller.rs` | `core/editing/ime/input_method_controller.{h,cc}` composition/commit ranges |

Form-control foundations and concrete types:

| Rust module | Chromium sources |
| --- | --- |
| `core/html/forms/input_type.rs` | `core/html/forms/input_type.{h,cc}` relevant factory/base ranges |
| `core/html/forms/input_type_view.rs` | `core/html/forms/input_type_view.{h,cc}` |
| `core/html/forms/base_button_input_type.rs` | `core/html/forms/base_button_input_type.{h,cc}` |
| `core/html/forms/base_checkable_input_type.rs` | `core/html/forms/base_checkable_input_type.{h,cc}` |
| `core/html/forms/base_text_input_type.rs` | `core/html/forms/base_text_input_type.{h,cc}` |
| `core/html/forms/keyboard_clickable_input_type_view.rs` | `core/html/forms/keyboard_clickable_input_type_view.{h,cc}` |
| `core/html/forms/button_input_type.rs` | `core/html/forms/button_input_type.{h,cc}` |
| `core/html/forms/checkbox_input_type.rs` | `core/html/forms/checkbox_input_type.{h,cc}` |
| `core/html/forms/radio_input_type.rs` | `core/html/forms/radio_input_type.{h,cc}` |
| `core/html/forms/range_input_type.rs` | `core/html/forms/range_input_type.{h,cc}` |
| `core/html/forms/reset_input_type.rs` | `core/html/forms/reset_input_type.{h,cc}` |
| `core/html/forms/submit_input_type.rs` | `core/html/forms/submit_input_type.{h,cc}` |
| `core/html/forms/search_input_type.rs` | `core/html/forms/search_input_type.{h,cc}` |
| `core/html/forms/text_input_type.rs` | `core/html/forms/text_input_type.{h,cc}` |
| `core/html/forms/text_field_input_type.rs` | `core/html/forms/text_field_input_type.{h,cc}` |
| `core/html/forms/select_type.rs` | `core/html/forms/select_type.{h,cc}` reachable selection ranges |
| `core/html/forms/step_range.rs` | `core/html/forms/step_range.{h,cc}` |

Owning element default-handler ranges:

- `core/html/html_element.rs`
- `core/html/forms/html_input_element.rs`
- `core/html/forms/html_button_element.rs`
- `core/html/forms/html_label_element.rs`
- `core/html/html_summary_element.rs`
- `core/html/html_details_element.rs`
- `core/html/forms/html_form_element.rs`
- `core/html/forms/html_select_element.rs`
- `core/html/forms/html_text_area_element.rs`
- `core/html/forms/text_control_element.rs`
- `core/html/forms/text_control_inner_elements.rs`

These large element sources are translated only for their dispatch/default
action ranges. DOM storage, parsing, style, and shadow-tree ownership remain in
their existing packages. Additional Chromium input types (date/time, color,
file, image and picker families) are the first post-cutover expansion.

### `interaction_scrolling`

Owns the Blink main-thread wheel path, blocking-listener region decisions,
scroll chaining/default action, and typed scroll updates. Compositor scrolling
and pending/active-tree state remain in `compositor`.

Complete source pairs:

| Rust module | Chromium sources |
| --- | --- |
| `core/input/mouse_wheel_event_manager.rs` | `core/input/mouse_wheel_event_manager.{h,cc}` |
| `core/input/scroll_manager.rs` | `core/input/scroll_manager.{h,cc}` |
| `core/frame/event_handler_registry.rs` | `core/frame/event_handler_registry.{h,cc}` wheel-listener ranges |

Shared-source translated ranges:

- `core/input/event_handler.rs`: wheel dispatch and default-scroll routing.
- `core/scroll/scrollable_area.rs`: shared scroll values and scrollbar
  gesture injection; the resident ScrollableArea lives in Layout.
- `core/paint/paint_layer_scrollable_area.rs`: the scrollbar use-counter
  branch of DidScrollWithScrollbar only.

`WheelEvent` itself lives in `interaction_event_dispatch`; the raw
`WebMouseWheelEvent` lives in `interaction_input`.

### Root `interaction` facade

The facade translates the input managers that orchestrate the five stages and
keeps the per-frame unit assembly in its unit modules (`src/*_unit/`, `frame.rs`):

| Rust module | Chromium sources |
| --- | --- |
| `core/input/widget_event_handler.rs` | `core/input/widget_event_handler.{h,cc}` |
| `core/input/event_handler.rs` | `core/input/event_handler.{h,cc}` non-scroll orchestration ranges |
| `core/input/mouse_event_manager.rs` | `core/input/mouse_event_manager.{h,cc}` |
| `core/input/pointer_event_manager.rs` | `core/input/pointer_event_manager.{h,cc}` |
| `core/input/keyboard_event_manager.rs` | `core/input/keyboard_event_manager.{h,cc}` |
| `core/events/web_input_event_conversion.rs` | `core/events/web_input_event_conversion.{h,cc}` |

The host `InputEvent` values and the widget's input queue are
`event_handling_unit/`, cursor selection `hit_testing_unit/cursor.rs`, the
native scrollbar controls `scrolling_unit/pointer_scroll_controls.rs` (D2).
The frame's event dispatcher is `event_dispatch_unit/dispatcher.rs`, the frame
binding (`Interaction`, `FrameUnits`) `frame.rs`, the Page-facing values
`interaction_contract.rs` and `page_interaction.rs`. These modules convert the
host input, live DOM access, `PaintFragmentCursor`, and output callbacks into
the translated types. They do not reimplement source decisions.

### Progress report format

Every implementation report uses source lines from the pinned revision:

```text
current: interaction_input / public/common/input/web_input_event.rs
source:  web_input_event.h:1-455, web_input_event.cc:1-112
done:    web_input_event.h:1-218
active:  web_input_event.h:219-455
next:    web_input_event.cc:1-112
```

No separate status database is maintained. The source markers in `.rs` files,
the current diff, and the report above are the source of truth.
### `interaction_focus`

FocusUnit's Chromium classes (step C4b split them out of
`interaction_default`; D2 (c) moved the adapter's focus owners here).
Depends on `dom`, `foundation`, `interaction_event_dispatch`, and `layout`
(facade) / `layout_style` for resident focus facts. The Editor,
FrameSelection and control-state leaves it cannot reach are the
`DocumentFocusClient` the facade's FocusUnit implements.

| Rust module | Chromium sources |
| --- | --- |
| `core/page/focus_controller.rs` | `core/page/focus_controller.{h,cc}` focus-transition ranges |
| `core/page/focus_navigation.rs` | `core/page/focus_controller.cc` scope / tabindex traversal |
| `core/page/focusgroup_controller.rs`, `focusgroup_controller_utils.rs`, `grid_focusgroup_structure_info.rs` | `core/page/focusgroup_controller*.{h,cc}`, `grid_focusgroup_structure_info.{h,cc}` |
| `core/page/focus_navigation_owner.rs`, `focus_navigation_owner/focusgroup.rs` | `core/page/focus_controller.cc:2043-2274` per-frame owner: Page / LocalFrame views, `DocumentFocusHost` leaves, `FocusNavigationTree`, focusgroup trees over the live DOM and Layout, `QueryGridFocusgroup` |
| `core/dom/document_focus.rs` | `core/dom/document.cc` `SetFocusedElement` / `ClearFocusedElement`, the Document's focus owner `DocumentFocus` |
| `core/frame/local_frame_focus.rs` | `core/frame/local_frame.cc`, `local_frame_view.cc`, `core/dom/document.cc` and `element.cc` LayoutObject / lifecycle leaves of focus: `LocalFrameFocus` and the Page's `LocalFrameFocusHost` |
| `core/dom/element_focusability.rs` | `core/dom/element.cc` IsFocusable / IsKeyboardFocusable / IsMouseFocusable virtuals, `html_element.cc`, `html_form_control_element.cc`, `html_anchor_element.cc`, `html_summary_element.cc` |
| `core/html/html_element.rs`, `core/html/forms/{html_input,html_select,html_text_area}_element.rs` | their `NativeArrowKeyAxes` virtuals |
| `core/dom/focus_params.rs` | `core/dom/focus_params.h` |
| `core/dom/focus_delegate.rs` | `core/dom/element.cc` focus delegate, `container_node.cc`, `html_dialog_element.cc` focusing steps |
| `core/dom/document.rs` | `core/dom/document.{h,cc}` focus members (FocusedElement, ActiveElement, sequential starting point) over the live DOM |
| `core/dom/element.rs` | `core/dom/element.{h,cc}` `SelectionBehaviorOnFocus`, SetFocused, SetHasFocusWithinUpToAncestor, focus event dispatch |

