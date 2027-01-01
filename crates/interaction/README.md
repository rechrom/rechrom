# `interaction`: InteractionEngine

`interaction` is the Page-facing interaction engine. Each interactive
Page owns one `IInteractionEngine`. Both scripted and static previews
can leave `PageRendering::interaction` empty.
The Document still installs its frame lifecycle host and compositor work
runs independently of input dispatch. The Page supplies shared services through
`Bind(PageBinding)`, sends page-wide changes through `ApplyPage` and reads
focus, cursor and hit-test values through `Query()`. The scheduler borrows
`WidgetInput` from the engine. The input package admits packets and owns
coalescing. Page selects the rendering opportunity and compositor route.
The queue borrows mouse, pointer, touch, gesture and wheel values to check
admission. It constructs a packet only when the host has not supplied one.
Keyboard conversion stays on the immediate dispatch path. The touch router
borrows the caller's contact through conversion and generation checks.

## Preview with and without script

A scripted Window needs a frame dispatcher even when the host never sends
input. For example, a DOMContentLoaded listener can dispatch a bubbling
event whose listener changes the visible text.

| Page | Window | DOM listener owner | Widget input queue |
| --- | --- | --- | --- |
| Static preview | No | None | No |
| Scripted preview | Yes | DocumentEventEngine | No |
| Interactive | Optional | DocumentEventEngine | Yes |

For a scripted preview use a profile with a script provider and a composited
Page. Both scripted and interactive Pages accept a replacement. Pass
the instance before creating the Page.

```rust,ignore
let context = browser::BrowserContext::default();
let rendering = browser::PageRendering::default_in(
    &context.memory_allocator, context.options.fonts.render, None,
);
let mut config = browser::PageConfig::new(&context, 800., 600., rendering);
config.scripts = browser::ScriptConfig::Enabled;
config.rendering.document_events = Some(browser::DocumentEventEngine::new(
    Box::new(browser::EventDispatchEngine),
));
let page = browser::Page::new(config)?;
```

The Page keeps the supplied `DocumentEventEngine` across navigations.
The first scripted Window or input attachment installs the default if the
embedder omitted it. The engine owns one `IEventDispatchEngine`. Each
Document gets fresh event targets, listeners and scoped dispatch state.

```text
Page
├─ DocumentEventEngine → IEventDispatchEngine
│  └─ DocumentEventRegistration per Document
│     ├─ IDocumentDefaultActionEngine ← IDocumentEngine
│     └─ IDefaultActionEngine ← IInteractionEngine (optional)
└─ IInteractionEngine (optional)
   ├─ IEventHandlingEngine → native input
   └─ IFrameInteraction per attached frame
      ├─ FrameFocus and LocalFrameEditing
      └─ IDocumentInteraction → bound focus and selection, when present
```

`DocumentEngines::RegisterEvents` opens one registration scope on the Page's
`DocumentEventEngine` before each attachment. Both owners register with
the event engine. The returned registration has no mutation API.

```rust,ignore
let registration = events.RegisterDefaultActions(|registry| {
    document.RegisterDefaultActions(registry);
    if let Some(input) = interaction {
        input.RegisterDefaultActions(registry);
    }
});
```

Each owner can omit its slot. The standard document provider selects
`DOMActivate` for an eligible click and forwards inner-editor scroll events
to the text control. The interaction provider shares its `Rc<dyn IDefaultActionEngine>`
with each registration. Its element overrides can consume the action or call
the document base. The dispatcher checks cancellation before running defaults
and releases event and DOM borrows before nested delivery. Registering these
actions as listeners would run them too early.

A scripted preview attaches the registration directly. Interactive frames
also install `IFrameInteraction` for input, focus, editing, timers and the
document removal observer. Each event turn borrows the installed engines.
Both paths use `DocumentEngines::EventFrame` for native and JS delivery.
Custom dispatchers
receive the frame id and borrowed `InteractionDocument` in `Attach`. Each
registration ends with `Detach` at replacement or shutdown.

The dispatcher keeps an `IDocumentInteraction` binding only when the frame
has a `DocumentFocus` or `PageFrameSelection`. It compares the two owners
by identity before reusing a dispatcher. If a listener replaces either
owner, nested delivery picks up the replacement. The outer call keeps its
original references until it returns. No borrow of an owner slot crosses
a listener call.

The browser test `scripted_page_without_user_input_still_dispatches_dom_events`
covers propagation, activation, cancellation, replacement and rendered output.
Scripts that need focus, editing, scrolling or form control activation may
need the corresponding interaction components. The preview shares the live
`SelectionState` used by layout. It omits the native focus and editing
owners, input controllers and widget queue. Linking a full graph elsewhere
may retain code.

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

### Synchronous output

A Page installs one `Rc<dyn IInteractionOutput>` for all attached frames.
`InteractionMutation` is input to the engine. The receiver's
`Apply(OutputMutation<'_>)` handles changes leaving it. Existing frames use
the latest receiver, so an embedder can wrap the installed sink to observe
a turn and then restore it.

```rust
use interaction::output::{IInteractionOutput, OutputMutation, PageOutputSink};
use std::rc::Rc;

struct Trace(PageOutputSink);

impl IInteractionOutput for Trace {
    fn Apply(&self, change: OutputMutation<'_>) {
        if let OutputMutation::Frame { frame, .. } = &change {
            eprintln!("interaction frame {frame}");
        }
        self.0.Apply(change);
    }
}

let original = engine.Output().unwrap();
engine.SetOutput(Rc::new(Trace(original.clone())));
// Run input and nested listener turns.
engine.SetOutput(original);
```

| Output | Receiver and ownership |
| --- | --- |
| Frame / DocumentMutation | LocalFrame applies a borrowed tree mutation through DOMWindow and its resource clients. |
| Frame / DocumentState | The current Document applies focus, user-action, control and popup changes. Check the original owner before writing after navigation. |
| Frame / StateMutation | Document applies the hover, active and focus snapshot and publishes invalidation. |
| Frame / FrameMutation | LocalFrame applies style, layout, scrolling and paint requests. The widget owns scroll animations even during frame detach. |
| Frame / Effect | The original frame routes navigation, selection events and widget notifications. |
| Host | The original document's clients apply navigation, downloads, drag, clipboard writes, choosers, popup menus, visual updates and compositor gesture injection. |
| Editing | The current frame's LayoutEditingState applies selection, composition, caret and drag caret changes. |
| Chrome, Cursor, Validation | Page delivers these to the embedder. |

`InteractionEngine::Attach` wraps the frame services before calling the
first component. A component retains the routed interface. The original
host stays private to the adapter. A pending link target uses the receiver
installed when navigation resumes.

Forward a mutation once before returning, or consume it to suppress the
write. A receiver may fill a borrowed reply synchronously. Consuming
a request without a reply leaves the caller's declined result in place.
No second call goes to the original host. A nested dispatch can
read the new state immediately. Drop owner and receiver-slot borrows before
forwarding. Scroll results reach the frame after the Layout lease ends.
Outside a Page, an unbound Document applies its own state changes locally.
Frame queries, scheduler tasks, input acknowledgements and internal state
such as pending popup timers stay with their respective owners.


```rust
let components = browser::InteractionComponents {
    gesture_detection: None,
    handling: Some(Box::new(browser::WheelEventHandlingEngine::new(
        Box::new(browser::WheelInputEngine),
        Box::new(browser::ScrollControlsEngine),
    ))),
    hit_testing: Some(Box::new(browser::HitTestingEngine::default())),
    scrolling: Some(Box::new(browser::ScrollingEngine::default())),
    focus: None,
    selection: None,
    editing: None,
    default_actions: None,
};
config.rendering.interaction = Some(components.into());
```

The example handles wheel input and dispatches DOM events. The full
`EventHandlingEngine::default()` uses the same wheel path, including hit testing,
target latching, child frames and cancellation. Substituting it in the
example also routes keyboard events to the focused frame or the main frame.
The widget and the frame handle gestures at different times.
`InteractionComponents::gesture_detection` takes an optional
`Box<dyn IGestureDetectionEngine>`. The first widget binding moves it into
the input queue. The default `interaction_gesture_detection` package converts
the original widget samples to DIPs and feeds real history to Chromium's
filtered provider. The compositor and the detector use one touch-action filter.
The frame's `IGestureInputEngine` handles gestures after recognition, including
events supplied directly by a host.

Use `gesture_detection: Some(Box::new(browser::GestureDetectionEngine::default()))`
to add native recognition to the wheel example. With `None`, the queue still
admits raw touches, tracks the first move, coalesces samples and completes
acknowledgements. Document commit advances the generation in both cases.
Only a live detector can emit gestures or request a recognition timeout.
Standalone queue callers supply the same instance explicitly through
`FrameAlignedInputQueue::new(clock, scroll_preferences, detector)`.

The engine retains each attached LocalFrame once in its frame list. Listener
turns share that frame's dispatch state. Page input controllers provide a
weak index by frame ID for cross-frame routing. Detach keeps the outgoing
frame alive through callbacks and drag cleanup. When a callback reuses the
same ID, cleanup checks the original binding before removing the index entry.

The full widget installs an `IFrameEventHandler` per document. A wheel-only
widget and a standalone DOM dispatcher omit it. The installed handler
retains the LocalFrame. Each input turn keeps its handler and scroll input
together, so a nested dispatch can replace the viewport without changing
the outer turn's default actions.

The first full EventHandler binding constructs the frame's pointer, touch,
gesture and drop-target state. It borrows the same managers on later turns,
including after a change of scroll owners. Element capture and DOM removal
consult the existing pointer manager without creating one. The mouse state
read by cursor queries and the keyboard state used by scroll completion
remain available independently of the full handler.

Both widgets inject the [scroll controls engine](event_handling/interaction_scroll_controls/src/lib.rs)
next to wheel input. During attachment the selected engine receives a
weak frame client and returns one registry per document. Rebinding the
viewport keeps that registry. Navigation clears its timers and the new
document receives a fresh registry.

The wheel widget requests `IScrollControlsEngine<dyn IFrameScrollbars>`
for activity, timers and document teardown. Its `ScrollbarRegistry` holds
only scrollbar state. The full widget requests `IScrollControlsEngine`
and receives one `FrameScrollControls` instance. Its `ScrollControlRegistry`
adds resize handles to that same scrollbar registry. Hit testing,
pointer capture and timer delivery all refer to the same native scrollbar.
Only the full widget installs the frame view used to cancel scroll animations
on gesture tap-down.

The default action engine binds form controls when it installs the document
sanitizer. A frame without that engine can still answer an explicit Window
validity query. The first such request uses the same frame-owned control state
as dispatch. An earlier pattern or locale binding alone does not initialize
the number parser or temporal editor. History activation stays on the frame.

`InteractionEngine::EnsureScrollOwners` owns frame traversal. It lets the
installed handler bind its shared controller through `BindAutoscroll` and
passes each live document to `IScrollingEngine::EnsureFrameScroll`. A
`ScrollFrame` borrows that document and the optional layout callback.
The traversal pins frame membership for the turn and skips a document if
a preceding callback detached or replaced it. A replacement joins the next
turn. No registry borrow survives a callback.

During a cursor lifecycle update the parent prepares these owners first.
`IEventHandlingEngine::UpdateCursor` receives one `CursorUpdateRequest`.
The full handler calls `Refresh()` with the original root, force flag and
image failure buffer. The wheel-only handler calls `FlushScrollbarActivities()`
and reports a coalesced update. The cursor timer retains its separate path.

The native widget binding uses the frame's scroll owners.
`IScrollingEngine::Attach` returns an optional `Rc<dyn IFrameScrollInput>`
for that document. A programmatic-only implementation can return `None`.
A native widget needs the source. Its `Bind()` returns `None` until the
viewport exists, then lends one retained `Rc<FrameScrollInput>`. The
scrolling package pairs the ScrollManager and wheel routing at construction.
The keyboard uses the pair bound by its EventHandler. A wheel packet uses
the same child routing for target latching and dispatch. Document lifecycle
and queries borrow the installed source to clear or inspect its latch.
An unavailable viewport leaves the latch alone. A missing source never
installs a default manager. On viewport replacement or detach the
native source releases its pair. An in-flight handler can finish with its
existing handle. Keyboard, mouse,
pointer and gesture dispatch can run without selection, editing, focus
navigation or default actions. Button state, hover and SVG pan stay with
the mouse manager. Focus navigation runs only when focus is bound.

`ISelectionEngine::BindPointerSelection` returns a `PointerSelectionBinding`
for one input call. Its `IPointerSelection` client supplies live frame
services, drag queries and keyboard context menu placement. Its
`IPointerSelectionEngine` handles selection across mouse and gesture events.
A frame without this binding still dispatches the event to its DOM target.
The manager borrows that same pair when it builds the mouse context.
Only a new operation asks the parent for another binding. A nested
listener can therefore dispatch input without replacing the outer pair.

The `event_handling/interaction_event_handling` crate assembles widget input.
Pass each child through its own interface. The full graph uses the
following defaults. Replace an argument to change one policy.

```rust,ignore
let handling = browser::EventHandlingEngine::new(
    Box::new(browser::PointerInputEngine),
    Box::new(browser::MouseInputEngine),
    Box::new(browser::KeyboardInputEngine),
    Box::new(browser::GestureInputEngine),
    Box::new(browser::WheelInputEngine),
    Box::new(browser::ScrollControlsEngine),
    Box::new(browser::CursorEngine),
    Box::new(browser::HoverEngine),
    Box::new(browser::DragTargetEngine),
    Box::new(browser::DragSourceEngine),
    Box::new(browser::AutoscrollEngine::default()),
);
config.rendering.interaction = Some(browser::InteractionComponents {
    handling: Some(Box::new(handling)),
    ..Default::default()
}.into());
```

During construction, the widget calls `RegisterNodeRemoval` on the mouse
child and then the pointer child, in Blink's pre-unlink order. Each child
chooses its listener. The mouse listener uses `RegisterBeforeUnlink`.
The pointer listener uses `Register` to also clear pending capture when
each element leaves the tree. Both borrow the affected frame's existing
state. During unlink, read the tree through `node.relations` because the
Document is already mutably borrowed.

A custom `IMouseInputEngine` can keep the default registration or override
this method to manage its lifetime. For example, a child with a
`removal: Option<browser::NodeRemovalRegistration>` field can install its
own `INodeRemovalListener` and cancel it later with `self.removal.take()`.

```rust,ignore
fn RegisterNodeRemoval(
    &mut self,
    registry: &mut browser::NodeRemovalRegistry,
) -> Option<browser::NodeRemovalRegistration> {
    self.removal = Some(registry.RegisterBeforeUnlink(Box::new(MouseListener)));
    None
}
```

Returning the handle transfers ownership to the widget. Dropping it
cancels subsequent callbacks, including nested dispatch during the current
call. A replacement listener that uses native mouse state should call
`node.UpdateMouseTargets()` in `NodeWillBeRemoved`.

The full constructor accepts an `ICursorEngine`. Its default implementation
in `event_handling/interaction_cursor` selects a cursor from CSS, images and
the hit frame's input state. Mouse movement reuses the existing hit. The
cursor timer and lifecycle updates query from the local root, then lend
the original hit to the same engine. Returning `Ok(None)` keeps the current
cursor. A replacement can select a standard cursor without allocating CSS
image diagnostics or querying editing positions.

During assembly the widget calls `ICursorEngine::RegisterCursorUpdates`
on the injected instance. The default `events.Register()` subscribes it
to both lifecycle and timer refreshes. For example, a child can retain
the timer subscription and leave lifecycle refreshes with the widget.

```rust,ignore
fn RegisterCursorUpdates(
    &mut self,
    events: &mut browser::CursorUpdateRegistry,
) -> Option<browser::CursorUpdateRegistration> {
    self.timer = Some(events.RegisterTimer());
    Some(events.RegisterPostLayout())
}
```

Dropping `self.timer.take()` suppresses even a previously queued cursor
refresh. The frame still consumes the timer generation. A lifecycle pass
flushes pending scrollbar activities before checking the subscription.
Forced refreshes bypass the hit cache only for a subscribed listener.
Returning `None` without retaining any handles keeps synchronous mouse
selection alone. Cursor and Hover use separate widget registries.

The `IHoverEngine` child in `event_handling/interaction_hover` handles two
different updates. After layout the mouse manager consumes its dirty bit
before calling the child, so a listener can invalidate hover again. The
child may return a synthetic move for dispatch through that frame. The
hover timer instead asks the same child to update the document's hover
state with a move hit test. Detaching the current hovered element (including
a pseudo-element) moves the target to the surviving ancestor and schedules
one zero-delay update for a visible, known mouse. A real move cancels the
pending timer. The frame owns timer generation and cancellation.

The widget calls `IHoverEngine::RegisterHover` once. By default,
`HoverRegistry::Register()` subscribes that instance to both paths.
`RegisterPostLayout()` selects synthetic moves. `RegisterTimer()` pairs
the detach notification with its timer. A custom child can own one
registration and let the widget retain the other.

```rust,ignore
fn RegisterHover(
    &mut self,
    events: &mut browser::HoverRegistry,
) -> Option<browser::HoverRegistration> {
    self.timer = Some(events.RegisterTimer());
    Some(events.RegisterPostLayout())
}
```

Dropping `self.timer.take()` stops further detach requests and hover timer
callbacks. An already posted task still consumes its frame generation.
It cannot hit-test through a cancelled subscription. Post-layout moves,
cursor updates and the active interval timer continue independently.
`HoveredElementDetached` runs inside the document mutation and only
returns whether the frame should schedule a deferred update.

The widget sends each action to `IDragTargetEngine::HandleDrag`. Its default
implementation enters the Page controller once and calls `HandleInput` on
the installed instance for each target phase. The Page's DragController
owns each transfer, its permissions and the accepted operation. It borrows
two interfaces for the duration of the action.

- `DragTargetRoot` starts DOM delivery at the local root. Each frame hit-tests
  its own document, retains the target in its EventHandler and lends the
  same event and transfer to the injected child in
  `event_handling/interaction_drag`. A local iframe reenters that instance.
  An unhandled event in the child stays unhandled. When crossing a frame
  boundary the new target enters before the previous child sees the update
  that takes the pointer outside. Cancellation and drop clear both frames.
- `DragTargetContext` belongs to the document under the pointer. It supplies
  user activation, file input and editing operations. The controller keeps
  document identity across events and checks an internal drag against its
  initiating origin. A document change invalidates the previous drop target.

External drag events and file input drops work without a native selection
or editor. Editable text needs a bound selection and an installed
`IDragEditEngine`. DragController selects the drop document and caret,
decides whether to copy or move, and offers HTML, a link or plain text in
Chromium order (drag_controller.cc:175–218,599–767). The same installed
child requests each fragment from the drop document through the frame's
mutation sink. Returning
`None` lets the controller try the next representation before opening the
undo group. HTML goes through the installed sanitizer and importer. Link
titles stay text. Plain text uses the live drop caret. The controller
lends the original UTF-16 spans and transfers the parsed URL to the anchor.
Host strings enter through the explicit UTF-8 constructor. A transfer
already holding UTF-16 units keeps them intact, including unpaired units.

The [editor](editing/interaction_editing/src/drag.rs)
dispatches cancelable `beforeinput` for deletion and insertion. It checks
the frame and target again after script, including an active EditContext
(editor.cc:340–412). The [child](editing/drag_editing/src/lib.rs)
groups both edits for undo and applies the accepted operations to the
live selection. It borrows the fragment. The input event can retain the
same transfer used by `beforeinput`. [Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/drop_editing.rs)
enter through `TargetSystemDrag`. The move test starts a selected-text
drag with mouse input, returns the host payload to the same document and
checks that `deleteByDrag` and `insertFromDrop` form one undo step.

Mouse, pen and touch gestures share the injected `IDragSourceEngine` in
`event_handling/interaction_drag_source`. The mouse manager owns the press
and lends a `DragSourceInput` for each attempt. The default child resolves
a draggable node at the press, checks per-axis distance for button drags,
orders transfer preparation, `dragstart` and system drag initiation, and
cleans up canceled attempts. Gesture drags use their gesture threshold.
A canceled `dragstart` never reaches the system drag service. When a system
drag finishes, the same engine receives `EndDrag`. The default child routes
the end event before clearing the Page controller.

The Page owns one `DragController` directly. Local frames borrow it through
`LocalFramePage::GetDragController`. The pointer and drag paths share the
frame's mouse manager. An idle hover check reads `HasDragSource()` without
creating a drag state. A source transaction retains the active state across
script callbacks. Destroying its execution context detaches that state so a
new document cannot inherit the old source or transfer.

`DragImageFrame` holds the source frame binding during image painting.
After publishing the source state, the controller calls `StartDragging`
through the live frame. It resolves the current ChromeClient and checks for
input errors immediately before entering the host. A missing frame and a
host that does not support system drag keep their separate error paths.

Selecting text or an editable image can use the frame's native selection.
Element and link drags can reach DOM listeners without that binding.
Only the fallback for extending a selection binds mouse selection geometry
after a drag attempt. The system host supplies Chromium's touch drag defaults
for Android, Linux and Windows through the input preferences.

The last argument installs one `IAutoscrollEngine` for the Page. Its default
implementation in `event_handling/interaction_autoscroll` owns selection,
drag-and-drop and middle-click autoscroll. Input calls borrow the active
frame. The widget shares the engine with the Page's scroll owners so a
child frame can request a tick, Page animation can locate that frame, and
ScrollManager or Layout destruction can stop the same operation. The Page
attaches the local root's stop services once. A wheel-only widget leaves
autoscroll out and still binds the viewport, wheel manager and animators.

`LocalFrameEventDispatch::GetPage()` lends the current dispatcher's
`LocalFramePage` interface for the duration of the call. Mouse selection,
drag and pointer input use this same view. The Page installs the controller
and its stop services together once, after resolving the local root. Input
borrows both. Layout and ScrollManager can retain the controller across
calls.

For a selection or drag tick, Page animation asks the controller for its
target once before reading the attached frames. A frame lookup can call
back into the host and end the scroll. The default engine discards that
answer if its active layout object changed. The Page then checks the target
against current membership. `AutoscrollLayout::FrameIdentity` and
`IAutoscrollEngine::AutoscrollFrameIdentity` return `Option<u64>` on every
target, including WASM32. Layout object identity remains pointer-sized.

Both constructors accept an `IWheelInputEngine`. The default child in
`event_handling/interaction_wheel_input` handles phase changes, target
selection and subframe delivery. Each frame lends a `WheelInput` to the
same selected instance. The widget transforms the event once at the root.
Each frame's scroll manager retains its own target and weak links to
the adjacent managers on the latched path. Canceling a wheel in a child
releases the parent latch. The next packet can hit another element even
if its phase is `Changed`.

The [widget](event_handling/interaction_event_handling/src/widget_event_handler.rs)
routes borrowed packets. [InputFrame](event_handling/interaction_input_frame/src/lib.rs)
pairs the local frame's retained EventHandler with the current listener turn.
A child may consume an input without entering the default handler. The frame
retains capture, focus and timer state across calls. The widget and frame
never construct another device engine during dispatch.

The [pointer child](event_handling/interaction_pointer_input/src/routing.rs)
notifies the widget and reads the live view for each changed contact because
the preceding listener may have changed it. It transforms the contact and
its coalesced and predicted samples in place, tracks implicit capture across
local frames and flushes each contacted frame once after the last contact.

The [mouse child](event_handling/interaction_mouse_input/src/widget_event_handler.rs)
accepts `MouseInput::Widget` for physical packets and `MouseInput::Hover`
for a post-layout move. Physical samples share one root transform. The
synthetic move already has frame coordinates and no platform samples.
A press or release can run script. Before sending a context menu the
child queries the live widget again and skips the menu if it detached.
The [browser tests](../browser/browser/src/page/layout_output_tests/interaction_components.rs)
check both paths through the same injected instance.

The `event_handling/interaction_keyboard_input` child converts a borrowed
host key through `IKeyboardInputEngine::ConvertKey`. It needs no pointer
scale or frame queue packet. An existing canonical packet bypasses this
conversion, so its native codes, modifiers and timestamp survive dispatch.
The default converter and DOM event construction use the same
[UI Events key tables](interaction_input/src/ui/events/keycodes/dom/keycode_data.rs).
Names are sorted for lookup. A compile-time index maps numeric values
back to those rows. A single Unicode scalar takes the direct path.

Both paths use the local root's `WidgetKeyboardState`. A consumed keydown
can suppress the next character across separate input calls.
`IKeyboardInputClient::WithFocusedFrame` lends one frame for both
access-key handling and character dispatch.
A keyboard context menu resolves focus again after the key listener runs.
Composition and committed text enter `IEditingEngine::Input` in the focused
frame. The listener binding lends a dispatcher to the editor and combines
the input method's result with any DOM cancellation in that turn.

Page routes double tap to zoom and scroll gestures to the compositor.
For the remaining gestures, the widget passes the event and live view to
`event_handling/interaction_gesture_input`. The child transforms the gesture
and resolves one adjusted target for both highlighting and DOM dispatch.

`IEditingEngine::HandleKeyboardEvent` receives a borrowed `KeyboardEditContext`.
Use `TakeEditCommands()` to consume the current key's commands once, before
reentering script. The editor resolves a binding against the live selection.
Only the key that triggered a binding travels with its command. A nested
Document command has no implicit key. Ordinary characters, line breaks and
tabs use the same EventHandler text input path. A canceled event consumes
that input without preventing the next key from editing.
The [independent selection and editing tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_editing.rs)
exercise a nested script command during a native key and a positioned
label click with an injected selection owner.

The default action engine handles popup input, form
tooltips and select-control commands. History activation still reaches
the Page when that engine is absent.

The `focus/` branch mirrors its assembly boundary. Its root package
`interaction_focus` owns the Page's `FocusEngine`. It assembles the
controller, navigation and Document transaction from
`interaction_focus_controller`. Siblings depend on the branch root.
The frame lends an `IFocusAttachment` for one call. Focus installs the
Document owners together before requesting a dispatcher. If a Window
focus listener navigates synchronously, the previous attachment cannot
notify the new Document's selection.

For programmatic focus, supply `FocusEngine` and use the Page dispatcher.
Host focus and blur use the same `IFocusEngine::Targeted` transaction as
script focus. A blur with no explicit target uses the focused element.
The transaction needs no widget input packet or fragment view. Without
a selection client, focus can still scroll the element into view. When
scrolling is installed, its engine can stop autoscroll before focus changes.

The widget asks `IFocusEngine::FocusedFrame` for the destination before
binding a key. With no focus engine, the main frame receives the key.
`IFocusEngine::BindInput` lends an `IInputFocus` during each input call.
Tab navigation, focus groups, access keys, mouse focus and gesture queries
share that binding. Default actions and popups also use it to request,
query or clear focus. The native implementation borrows the dispatcher
for the current listener scope and resolves navigation again after script
callbacks. No focus request needs a second dispatcher or a retained turn.

When a Document acquires focus navigation, `ISelectionEngine::BindFocus`
can return its `ISelectionFocus` client. The frame owns the client until
the Document is replaced and the focus transaction holds a weak reference.
The native client owns the connection to FrameSelection and FrameCaret.
Binding a selection shares the frame's selection state without creating
an Editor. The weak `ISelectionFrameClient` routes typing and kill-ring
notifications through the frame to the installed `IEditingEngine`. It
ignores a previous Document's selection after a reentrant bind.
During blur, `IEditingEngine` finishes composition and `IDefaultActionEngine`
resets select type-ahead and dismisses an open native popup. Omitted
engines receive no callbacks.

The `default_actions/` branch assembles the Page's default actions. Its
root crate `interaction_default` takes fifteen children through interfaces.

| Child interface | Sibling crate | Responsibility |
| --- | --- | --- |
| `IActivationEngine` | [`activation/activation`](default_actions/activation/activation/src/lib.rs) | Select targets, intercept implicit text input and route each activation hook |
| ├ `ICheckableActivationEngine` | [`activation/checkable_activation`](default_actions/activation/checkable_activation/src/lib.rs) | Toggle checkboxes and radios before listeners, then commit or restore |
| ├ `ILabelActivationEngine` | [`activation/label_activation`](default_actions/activation/label_activation/src/lib.rs) | Decide when a label click focuses and activates its associated control |
| ├ `ISummaryActivationEngine` | [`activation/summary_activation`](default_actions/activation/summary_activation/src/lib.rs) | Check the main summary and nested controls before activation |
| └ `IKeyboardActivationEngine` | [`activation/keyboard/keyboard_activation`](default_actions/activation/keyboard/keyboard_activation/src/lib.rs) | Handle keyboard clicks and coordinate radio focus and activation |
|   └ `IRadioNavigationEngine` | [`activation/keyboard/radio_navigation`](default_actions/activation/keyboard/radio_navigation/src/lib.rs) | Find a focusable group member in DOM order, including wraparound |
| `IFormValidationEngine` | `interaction_form_validation` | Evaluate control constraints, compute validation messages and range flags, dispatch invalid events and choose the first reportable control |
| `IFormSubmissionEngine` | `interaction_form_submission` | Admit submission, run interactive checks, dispatch submit and schedule dialog or navigation work |
| `IFormDataEngine` | [`form_data`](default_actions/form_data/src/lib.rs) | Construct the ordered entries for script, submission and POST navigation |
| `IFormResetEngine` | [`form_reset`](default_actions/form_reset/src/lib.rs) | Run cancelable reset, restore associated controls and notify the frame |
| `IFormHistoryEngine` | [`form_history`](default_actions/form_history/src/lib.rs) | Attach a document controller for lazy history snapshots, matching and restoration |
| `ITemporalInputEngine` | [`temporal_input`](default_actions/temporal_input/src/lib.rs) | Share partial date and time edits across keyboard, focus, validation and history |
| `IRangeInputEngine` | [`range_input`](default_actions/range_input/src/lib.rs) | Interpret range keys using the live step constraints, writing direction and slider appearance |
| `IKeyboardDefaultEngine` | [`keyboard_default`](default_actions/keyboard_default/src/lib.rs) | Order editor, focus, dismissal and page scrolling actions for keyboard events |
| `ISpinButtonEngine` | [`spin_button`](default_actions/spin_button/src/lib.rs) | Route spin button mouse input, arrow keys, wheel steps, capture and scheduled repeats |
| `IAnchorEngine` | [`anchor`](default_actions/anchor/src/lib.rs) | Select live links and handle keyboard activation, clicks and deferred navigation |
| `IPickerEngine` | [`picker/picker`](default_actions/picker/picker/src/lib.rs) | Route activation, script requests, native replies and file drops to the installed children |
| ├ `IFilePickerEngine` | [`picker/file_picker`](default_actions/picker/file_picker/src/lib.rs) | Build file requests and apply chooser, directory and drop results |
| └ `IColorPickerEngine` | [`picker/color_picker`](default_actions/picker/color_picker/src/lib.rs) | Prepare suggestions and manage open state, color edits and deferred change |
| `IPopupEngine` | `popup/popup` | Handle popovers, dialogs, invoker interest, light dismissal and deferred element events |
| ├ `ICloseWatcherEngine` | `popup/close_watcher` | Register watchers, admit cancellation and route native close signals through the Document's groups |
| ├ `IDialogEngine` | `popup/dialog` | Open and close dialogs, handle light dismissal and watcher events, restore focus and coalesce toggle events |
| ├ `IPopoverInvokerEngine` | [`popup/popover_invoker`](default_actions/popup/popover_invoker/src/lib.rs) | Resolve form control eligibility, nested targets and the popover command |
| ├ `IPopoverEngine` | `popup/popover` | Invoke commands, manage auto and hint stacks, dismiss popovers and restore focus |
| ├ `IInterestEngine` | `popup/interest` | Resolve invokers, schedule hover and focus changes, dispatch interest events and resume deferred changes |
| ├ `IMenuTriangleEngine` | `popup/menu_triangle` | Track submenu geometry, defer competing transitions and replay them in order |
| └ `IDetailsToggleEngine` | [`popup/details_toggle`](default_actions/popup/details_toggle/src/lib.rs) | Coalesce and dispatch details toggle events |
| `ISelectControlEngine` | [`select/select_control`](default_actions/select/select_control/src/lib.rs) | Choose menu or list-box handling, maintain selection and own form reset and history |
| ├ `ISelectPopupEngine` | [`select/select_popup`](default_actions/select/select_popup/src/lib.rs) | Route native and document pickers, build native requests and process replies, blur and cancellation |
| ├ `IMenuListSelectionEngine` | [`select/menu_list_selection`](default_actions/select/menu_list_selection/src/lib.rs) | Choose menu options, update the label and dispatch selection and accessibility events |
| ├ `IListBoxSelectionEngine` | [`select/list_box_selection`](default_actions/select/list_box_selection/src/lib.rs) | Handle keys, tap, mouse drag, Select All and change on release |
| └ `IOptionSelectionEngine` | [`select/option_selection`](default_actions/select/option_selection/src/lib.rs) | Handle custom option activation, directional focus, page keys and Tab |
| `IValidationMessageEngine` | `interaction_validation_message` | Track the visible validation anchor, overlay and accessibility alert |

```rust,ignore
let actions = browser::DefaultActionEngine::new(
    Box::new(browser::ActivationEngine::new(
        Box::new(browser::CheckableActivationEngine),
        Box::new(browser::LabelActivationEngine),
        Box::new(browser::KeyboardActivationEngine::new(
            Box::new(browser::RadioNavigationEngine),
        )),
        Box::new(browser::SummaryActivationEngine),
    )),
    Box::new(browser::FormValidationEngine),
    Box::new(browser::FormSubmissionEngine),
    Box::new(browser::FormDataEngine),
    Box::new(browser::FormResetEngine),
    Box::new(browser::FormHistoryEngine),
    Box::new(browser::TemporalInputEngine),
    Box::new(browser::SpinButtonEngine),
    Box::new(browser::RangeInputEngine),
    Box::new(browser::KeyboardDefaultEngine),
    Box::new(browser::AnchorEngine),
    Box::new(browser::PickerEngine::new(
        Box::new(browser::FilePickerEngine),
        Box::new(browser::ColorPickerEngine),
    )),
    Box::new(browser::PopupEngine::new(
        Box::new(browser::CloseWatcherEngine),
        Box::new(browser::DialogEngine),
        Box::new(browser::PopoverEngine),
        Box::new(browser::InterestEngine),
        Box::new(browser::MenuTriangleEngine),
        Box::new(browser::DetailsToggleEngine),
        Box::new(browser::PopoverInvokerEngine),
    )),
    Box::new(browser::SelectControlEngine::new(
        Box::new(browser::SelectPopupEngine),
        Box::new(browser::MenuListSelectionEngine),
        Box::new(browser::ListBoxSelectionEngine),
        Box::new(browser::OptionSelectionEngine),
    )),
    Box::new(browser::ValidationMessageEngine::default()),
);
config.rendering.interaction = Some(browser::InteractionComponents {
    default_actions: Some(std::rc::Rc::new(actions)),
    ..Default::default()
}.into());
```

`IDefaultActionEngine::CreateFrame` creates fresh form state for the
Document. The built-in engine shares its eleven selected control policies
across frames. The validation client stays with the Page because it can
retain a frame's form state. Event dispatch, nested listeners and history
restoration use the choices installed on that frame. A frame without
default actions has no control policies.

EventDispatcher walks the frozen event path. It asks the default action
owner about each candidate. For an input, the selected activation child runs
before listeners and can stop propagation of an implicit-submit TextEvent.
The input's default handler still submits through the form policy. For a
checkable click, the dispatcher retains the `ICheckableActivationEngine` child's `ClickHandlingState`
until listeners return. Each nested dispatch has its own result. Completion
reads the current input type and, on cancellation, rechecks the previous
radio's type, form and name before restoring it. The live event and element
are borrowed separately for each hook.

Every label is an activation candidate. `ILabelActivationEngine` resolves
the associated control at default-action time, so a listener can change
`for`. It examines the raw target and the original dispatch path. Moving
a nested button during a listener therefore cannot turn its click into a
label click. The frame lends the event's node contexts for that read.
The child checks selection after layout and forwards the original event
to the control. Each document keeps a stack of labels currently forwarding
clicks. Nested activation of other labels remains possible.

`ISummaryActivationEngine` checks the main summary and the raw DOMActivate
target. A nested control handles its own click. The parent routes key events
through its installed keyboard child. For a toggle, the frame reads the live
details owner and changes its `open` attribute through the DOM. Activation
does not depend on the task queue.

`KeyboardActivationEngine` receives the key phase and target kind from
the element or input view. Space keydown sets the element's active flag
and leaves keypress enabled. Enter on a button uses the character code,
while a button input uses the key value. Keyup dispatches the click
through the original event. A checked radio only clears its active flag.

For a radio arrow, `IRadioNavigationEngine` chooses the next focusable
input in the same form, tree scope and name group. The frame lends one
DOM traversal step at a time. The search follows the current document
order even after a listener moves a radio. It skips unfocusable members
and wraps at the boundary without collecting the group. The keyboard
parent focuses the returned node and dispatches its simulated click.
Declining navigation leaves the key for subsequent default handlers.

Script, style and native checks use the same `IFormValidationEngine`
installed on the frame. The frame lends `EvaluateControl` the Document,
pattern cache, number parser and access to the temporal and textarea
editors. It writes the returned validity and range flags to the live
control and releases the borrow before dispatching `invalid`. Script
can also use the built-in evaluator on a frame without default actions.

After `submit` listeners return, `IFormSubmissionEngine` borrows the live
Document to resolve the form and submitter attributes. An empty override
still wins. A dialog submission skips entry construction. For navigation,
the engine freezes the target, action, method, encoding and history policy
and releases its borrow before calling the frame. The frame carries these
values with the form guard and task version through any layout update.
The same submission parameters reach the loader even if a `formdata`
listener changes the form.

The Page selects one `IFormDataEngine` for `new FormData(form, submitter)`,
native submission and the Navigation API's POST data. The
[`form_data` package](default_actions/form_data/Cargo.toml) depends on
`dom` and `fileapi`. It borrows the listed control IDs, live Document and
submitter for one call. The engine checks textarea layout, then appends
successful controls in order. It gets layout values and image click
coordinates from the current frame. It can return a layout request
without publishing a partial list.

Validation errors and prepared entries return through
`host.ContinueFormSubmission(result)`. The host reuses the current script
invocation and listener scope. Only submissions that need updated geometry
leave a token and navigation parameters on the frame. Ordinary DOM events
do not allocate a submission callback or capture the Document for it.

The parent shares one form guard with submission. It releases the Document
and layout borrows before dispatching `formdata`, with the guard still
active. The constructor and submission consume the resulting entries.
They take a snapshot if script retained the event object. POST navigation
uses the event's original object. The
[browser test](../browser/browser/src/page/layout_output_tests/interaction_components.rs)
`form_data_policy_builds_constructor_submission_and_navigation_entries`
adds one entry in a replacement engine and verifies it through the callers.

The Page selects one `IFormResetEngine` for `form.reset()`, reset buttons
and reset inputs. A Document tracks active forms so a listener can reset
another form without recursively resetting its own. After a listener
allows the reset, the engine reads the current list of associated controls.
It retains the shared list of identities across callbacks and reads live
control values from the Document. Selects use the Page's existing
`ISelectControlEngine` through `IFormResetFrame`. The
[public caller test](../browser/browser/src/page/layout_output_tests/interaction_components.rs)
`form_reset_policy_controls_script_and_both_activation_paths` installs a
replacement that declines the first request and delegates later calls.

The Page selects one `IFormHistoryEngine`. The
[frame adapter](interaction/src/default_actions_unit/form_controller.rs)
calls `Attach` for each Document and binds the returned
`IFormHistoryController` to both weak DOM slots. The browser and script
runner keep that same controller. The [history package](default_actions/form_history/Cargo.toml)
uses `dom`, `navigation_history`, `fileapi` and `foundation`. It asks
`IFormHistoryFrame` for the installed select and temporal editors,
control mutations and scoped event delivery.

`ControlStates()` gives the navigation item a live source. Its snapshot
reads the values then current, including edits made after attachment.
The controller shares an ordered list of control IDs until membership
changes. During restoration, a callback may invalidate that cache while
the active walk retains its original list. Each matching name and type
has a FIFO queue. A failed native file read leaves the state available for
retry. Deferred work holds a weak reference to the controller.

The [browser test](../browser/browser/src/page/layout_output_tests/interaction_components.rs)
`form_history_policy_attaches_per_document_and_restores_live_duplicate_controls`
checks the identity installed by a replacement, saves two same-name
controls, then restores them in order in another Document.

The Page chooses `ITemporalInputEngine` alongside form history and validation.
Each frame attaches one `ITemporalInputSession` to the value sanitizer.
The session keys its editors by DOM node identity. The input view lends
`ITemporalInputFrame` for focus and notifications during a call. A detached
Document can still synchronize control values without retaining that frame.

The [shared input values](default_actions/input_values/src/lib.rs) supply
HTML number conversion, step arithmetic and date components to script,
sanitization and the editor. The [editor](default_actions/temporal_input/src/session.rs)
owns partial fields, locale order, precision, key handling and history.
For example, a minute without an hour leaves the input value empty.
The same session reports bad input and saves the minute for restoration.
`temporal_input_policy_shares_partial_edits_with_validity_and_history`
substitutes a different digit through the public constructor, drives a
native key at the minute field and restores the edit in a second Page.

A range control lends its Document, index, number parser and key to
[`IRangeInputEngine`](default_actions/range_input/src/lib.rs). The engine
maps arrow keys through the writing direction, uses one percent of the
interval for `step=any`, and clamps each step. `Handled` consumes a key
at the limit without a value change. For `SetValue`, the view releases
the Document borrow before the scoped input and change events. Only
`Ignored` leaves the key available for the remaining default actions.

[`IKeyboardDefaultEngine`](default_actions/keyboard_default/src/lib.rs)
runs on the input turn. A text field calls the base handler early and
skips the later Node call. Other controls get the first opportunity to
consume the event. The installed engine orders focusgroup and editor
handling, routes Tab and Escape, and maps navigation keys to scrolling.
The frame lends the current event and mouse press node through a short
adapter. It owns the scrolling key and weak scrollend target across
events. This policy is independent of widget input conversion and
keyboard activation of buttons and radio groups.

The Page selects one [`ISpinButtonEngine`](default_actions/spin_button/src/lib.rs).
A mouse event arrives at the inner shadow button. Arrow keys, wheel and
focus events arrive at its owner. Both paths borrow `SpinButtonInput`.
The button chooses the direction and applies the number input's constraints
using the live attributes. Script and user actions share decimal alignment
and clamping in `input_values::step::StepRange::ApplyStep`. Script rejects
`step=any` while a user action uses the default step. Only the spin path
asks `ISpinButtonOwner` to dispatch cancelable `beforeinput`. The owner
also commits the value and sends input, change and accessibility events.
`ISpinButtonFrame` provides layout reads, pointer capture, blocking
wheel registration and scheduling. The frame keeps button state by document
identity and node ID.

A press arms its timer before stepping so a synchronous handler can cancel
it. Delivery checks the handle and schedules the next firing before stepping.
Release and blur cancel pending work. The browser test
`spin_button_policy_routes_owner_mouse_and_scheduled_repeat_through_one_engine`
reverses an arrow key, dispatches a wheel event and drives a real repeat
through the Page scheduler. Popup-opening and layout-detach notifications
remain open for capture release.

The activation walk and the Node default handler consult the same
[`IAnchorEngine`](default_actions/anchor/src/lib.rs) for `a` and `area`.
The dispatcher lends the event and live document through `AnchorInput`.
`IAnchorActions` handles simulated clicks, the Node fallback and image
map geometry. The link engine builds the request and asks
`IAnchorNavigationClient` to resolve the target. The browser's
`FrameNavigationClient` implements that interface and handles admission.

The [shared requests](default_actions/navigation_request/src/lib.rs)
carry navigation policy, source identity and resource data for links,
frames and forms. The synchronous path keeps no per-link cache. A delayed
click or a pending target lookup keeps the request, weak references to
its source and the original node identity. Resumption checks the active
Document and releases its borrow before calling the target.
`anchor_policy_routes_activation_delayed_clicks_and_pending_targets`
replaces the client through the injected engine and checks Enter, an area
click, admission, denial and a late reply after the source Page closes.

The Page supplies a single `IPickerEngine` to `DefaultActionEngine`.
`PickerEngine::new` receives the file and color children. DOM activation
checks the disabled state and consumes transient activation once. Script
`showPicker()` checks eligibility in the binding. The frame consumes
activation and asks `IDefaultActionEngine::ShowPicker` to open the input
view. Both paths use the installed picker's `OpenPopupView` behavior.

The Page owns request IDs and rejects stale replies. Default actions pass
a `PickerReply` to `IPickerEngine::Complete` with the live input and the
owned result. The parent routes file selections and directory results to
`IFilePickerEngine` and color edits and closure to `IColorPickerEngine`.
The color child updates the value on each edit and queues change on close.
Drag dispatch calls `IDefaultActionEngine::ReceiveDroppedFiles` and returns
the installed picker's result to the drag controller.

The private [file selection adapter](interaction/src/default_actions_unit/file_selection.rs)
borrows one dispatcher for file chooser results, DevTools paths, drops and
directory enumeration. It checks the live target before delivering a
reply and releases the frame binding before calling the directory host.
`picker_policy_routes_click_script_chooser_replies_and_directory_results`
replaces the parent and both children. It verifies that a rejected path
update leaves the original lazy File installed and that an accepted drop
preserves the same File identity.

The Page installs one `IPopupEngine` for script, pointer input, Escape,
invoker activation and dialog-method submission. Each call borrows a
`PopupContext`. The Document owns the popover and watcher stacks. The
dispatcher supplies synchronous events and focus through `IPopupFrame`.
`IPopupServices` provides the frame binding and cancellable task scheduling.

Within `default_actions/popup/`, `popup/src/lib.rs` assembles seven children.
The shared `popup_context` crate defines the live frame, document operations,
trigger actions and task values. The parent lends each child the context
it needs for the current call.

Form controls and UA select pickers enter `IDefaultActionEngine::HandlePopupInput`
through the frame dispatcher. Dialog submission and script watcher commands
use the same input. Creating a watcher returns a live handle through
`CreateScriptCloseWatcher`. For an unhandled DOMActivate, `PopupEngine`
passes the invoker and raw target to `IPopoverInvokerEngine`. The resolver in
`popover_invoker/src/lib.rs` checks the live form owner, control type and
referenced element. It excludes clicks originating in a nested popover.
The document borrow ends before the parent sends `PopoverEvent::Invoke`
to `IPopoverEngine`, so listeners may change the DOM. A rejected invocation
stops there. UA pickers already have a target and skip this resolver.

`details_toggle/src/lib.rs` receives committed `open` changes from summary
activation, scripts and the parser. `IDetailsToggleEngine` keeps the first
old state and latest new state when replacing a queued task. It removes
the pending entry before dispatch, so a listener can schedule another
toggle on the same element. The DOM owns visibility and group exclusivity.

`dialog/src/lib.rs` owns HTMLDialogElement transitions. Script commands,
form results, changes to `open` and `closedby`, insertion, removal and queued
toggles all reach the same `IDialogEngine`. The child tests the backdrop and
live geometry in `dismiss.rs` and runs focus steps in `focus.rs`. When a
dialog opens, `IDialogHost` lets it hide popovers through the parent before
moving focus. A popover on a dialog uses that same child's focus algorithm.

The Page's `IPopoverEngine` receives script commands, button activation,
interest changes, light dismissal, watcher callbacks and deferred toggles.
In `popover/src/stack.rs`, an opening dialog keeps its nearest open popover
ancestor and unwinds the entries above it. The menu safe triangle asks
`IsTopmostMenu` and `IsInMenuChain` on that same instance. These queries
borrow the live stack without copying it or retaining a borrow across a
listener. `dismiss.rs` resolves pointer targets and `focus.rs` handles
autofocus and restoration. `IPopoverHost` connects these steps to dialog
focus, interest and menu behavior through the parent.

`interest/src/schedule.rs` walks the live invoker chain and posts gain or
loss tasks with the computed CSS delays. The parent routes those tasks to
the same `IInterestEngine` as pointer input, focus, attribute changes and
element removal. The child asks `IMenuTriangleEngine` through the parent
whether to defer each change before dispatching a cancelable event.

`menu_triangle/src/geometry.rs` checks the mouse position against the menu
item and submenu quads. The triangle owner detaches its queues before
replaying losses and then gains through `IInterestEngine`. Each replay
can run script and install a new triangle. The timer identity belongs to
the original triangle, so stale expiry callbacks leave the new one intact.

Both element owners publish the watcher ID before registration.
`ICloseWatcherEngine` handles group selection and cancellation in
`close_watcher/src/{lib,stack}.rs`. The dialog receives cancel and close
through the parent's listener, even when script reenters synchronously.
The script object in `close_watcher/src/native.rs` retains the EventTarget
and abort handle. The same engine receives script requests, Escape, and
platform close signals.

The child calls back through `ICloseWatcherEvents`. The parent routes
each event to the original listener in `popup/src/listeners.rs`. A close
signal snapshots only the last group's IDs. Recheck each watcher's state
before dispatch because a listener may have closed another watcher or
created a new one. Clear the dispatch guard on return, including errors.

`interaction_default/src/action_tasks.rs` stores task bodies on the owning
Document. The scheduler holds only the handle. The default action engine
removes the body before invoking script, so cancellation and nested delivery
cannot run a task twice. It routes popup tasks to the installed child and
spin-button timers to the installed `ISpinButtonEngine`. The native select menu follows the
separate `ISelectControlEngine` path.

The frame lends the installed `ISelectControlEngine` a live document,
per-document control state and synchronous effects through `ISelectControlFrame`.
The dispatcher retains the event and marks it handled when the child consumes
it. Focus loss, popup completion, parser updates, form reset and history use
the same installed child. The child replaces its SelectType state when a
select switches between menu and list box. A queued scroll holds a weak
reference to that list box. Rebinding the frame to a different document
drops the old control map, even if the next document reuses a node ID.

For a menu, `SelectControlEngine` offers the key to the popup child first.
If the popup declines navigation, the
[`IMenuListSelectionEngine`](default_actions/select/menu_list_selection/src/lib.rs)
child chooses a destination through the same list traversal as the list box.
Keyboard selection, type-ahead and popup replies all apply the selection
through the live HTMLSelectElement. The menu child records the option ID
before updating the label, refreshing the popup and sending input and
change events. It checks the current subtype again after those callbacks
before sending the active-option notification.

The menu child chooses the displayed option, its text and direction, and
the localized count for multiple selections. A single DOM read supplies
the count and first selected ID. History restoration and DOM changes
refresh the label through the installed child. The frame retains the
current subtype's active index and first-notification flag. The document
owns the option style and label text.

For a list box, `SelectControlEngine` lends the installed
[`IListBoxSelectionEngine`](default_actions/select/list_box_selection/src/lib.rs)
the current subtype's state and an `IListBoxSelectionOwner`. The child
maintains the selection anchor, range end and snapshots for change events.
The owner supplies live options and applies mutations, scroll tasks and
frame effects. Both menu and list navigation call the same next-option
search. The parent keeps type-ahead across subtype changes. When it matches
a list option, the selection and change callbacks return to the same child.

Customizable options enter through `HTMLOptionElement`. The parent resolves
the owning select and lends the document's option order to
[`IOptionSelectionEngine`](default_actions/select/option_selection/src/lib.rs).
The child distinguishes an opening press from a drag, handles in-page
clicks and moves focus without changing selection. Page keys use the
live picker or list bounds. The parent commits by option identity through
the same selection operations as a native reply and dismisses the picker
through `ISelectPopupEngine`. In-page and multiple selections toggle the
chosen option in place.

The DOM already tracks each option, optgroup and separator's owning
select. When that owner changes, the document queues the select ID and,
for a departing option, its ID. After the DOM borrow ends, the frame
routes the change to the installed select control. Only a retained list
box has state to invalidate. Its child clears the change snapshot and
drops any scroll target, anchor or range end pointing at a removed
option. Removing and reinserting the same option before mouse release
still invalidates the press. Blur clears the snapshot and preserves the
range (HTMLSelectElement, html_select_element.cc:938-1046 and
ListBoxSelectType, select_type.cc:1619-1630).

Tap and primary press focus the select and recheck its subtype and option
owner after script callbacks. Gesture hit testing can target an option's
text. The owner resolves that text and native shadow labels to their
option while preserving the original DOM event target. A native `gesturetap`
reaches the list-box child before compatibility mouse dispatch.
A tap toggles an option in a multiple select, while Shift extends the
range. The child commits the change immediately and consumes the tap.
GestureManager skips mouse synthesis for handled and canceled gestures.
A menu list keeps its usual popup path.

The list-box child extends the range on a held mouse move and compares
selection on release. It borrows
`IListBoxAutoscroll` from the current dispatcher. The frame prepares the view
and resolves the live layout box before calling the Page's existing
`IAutoscrollEngine`. A resize suppresses drag selection. On mouseup only the
matching layout box stops the controller. Its pressed node receives the
release through the installed select engine. Without an active controller
the list-box child completes the change directly.

The [select owner](default_actions/select/select_control/src/control.rs)
lends an `ISelectPopupOwner` to the installed `ISelectPopupEngine`.
The child handles mouse and keyboard requests, focus rechecks, native
visibility, cancellation and the close event sequence. It can decline
a key so the parent continues navigation or type-ahead. The child
[serializes the list](default_actions/select/select_popup/src/request.rs)
in DOM list order, including groups and separators. It releases the
document borrow before calling the frame's `ISelectPopupHost`.

The Page retains the request shown by its host. At the end of a rendering
opportunity, a change to the owner document's DOM or style version, or an
explicit `UpdatePopupFromElement`, routes one refresh through the installed
control and popup engines. The popup child reads the current layout and
options. The Page skips unchanged requests. A host may update in place or
use the default close and open pair without sending a selection back.
Losing the layout object, switching to a list box or detaching the control
dismisses the menu. A document replacement discards the old request.

The Page checks the document and select identities before delivering a
reply. The child asks the same select owner to apply the list index.
The owner applies the ordinary selection rules and calls the installed
menu selection child to decide whether to send input and change.
The child then hides the popup and dispatches mouseup for a pointer pick
and click for either kind of pick. Blur closes the host through the
same child.

For a menu list, the popup child checks keyboard opening before
ordinary navigation. A select with `appearance: base-select` admits all
four arrows. The appearance of `::picker(select)` separately determines
whether a single-select picker is a document popover. The frame lends
`ISelectPickerHost` to the popup child. Show and hide return through
`IPopupEngine` to the installed `IPopoverEngine`. The document picker
uses the select's existing UA shadow element and the document's top
layer, focus and CloseWatcher state. The native menu stays with the
Page host. For a refresh, the frame passes the previous menu request to
`IDefaultActionEngine::UpdateSelectPopup`. The action engine binds the
current select input and calls the installed select control, which delegates
to its popup child. Neither the select nor popup package imports the other.
The stylesheet indexes `::picker(select)` by the UA shadow name
`picker(select)` so the collector can match the author's rule before
applying its tree-scope filter.

The document records the original mouse location and select for a
picker press. A mouseup clears the press even if the target changed or
a listener canceled the default action. On open, recheck the current
picker after focus callbacks. A change to native appearance cancels the
popover without restoring focus or waiting for transitions
(`select_type.cc` 137–199, 454–591, 728–797, 857–873).

`select_popup_policy_owns_native_open_reply_cancel_and_blur` replaces
the child, redirects a choice and checks the live selection, events and
late replies through Page. The browser application's
[document client](../browser/browser_window/src/controller/document.rs) forwards
open and close requests to the browser window and sends a completed
choice to `Page::PopupMenuDidClose`.

Select and temporal controls share Blink's matching algorithm in
`interaction_type_ahead`. Each control owns its own search session.
A select keeps its session across SelectType changes and clears it on blur.

The dispatcher lends the same form policies to script and native control
activation. `checkValidity()` and `reportValidity()` enter the validation child.
It holds the DOM collection's shared ID list across invalid listeners and
rechecks ownership after each callback. Control values, patterns, cached
validity and CSS range flags stay with the control owner. Reading those facts
does not dispatch events.

`requestSubmit()` checks the submitter and shares preparation with button
activation. Implicit submission first tries a simulated click. Preparation
uses the installed validation child unless the form or submitter opts out.
The binding maps the engine's submitter error to `TypeError` or
`NotFoundError`. A Window without frame interaction and the FormData
constructor use the same control and ownership checks directly.
Direct `submit()` ignores extra arguments and skips validation and the
submit event. Both paths honor the same per-form submission and entry-list
guards. The frame supplies the dialog event scope and hands the retained
transaction to the loader.

The DOM owns `HTMLButtonElement`'s type. An explicit valid type wins.
For a missing or invalid type, `command` or `commandfor` makes the element
a command button. Script, validation, activation and form-data construction
read the retained type. Both implicit submission and CSS `:default` use
`CanBeSuccessfulSubmitButton`, which also excludes a select's slotted button.
A preview can therefore match the default button without installing actions.

Focus, attachment, dismissal and pre-paint reach the selected default action
owner through `ApplyValidation(ValidationInput)`. It releases the Document
borrow before calling the message child, which can synchronously detach it.
The message child receives a `browser::validation::ValidationMessageFrame` for
each attached Document. The frame supplies its root identity and host binding.
Only an installed validation client needs `IDefaultActionEngine::ValidationSource`,
which supplies a live `ValidationMessageSource` over the control owner.
ListedElement keeps the validity calculation. The child uses the current message and the
anchor's visible bounds to update one Page overlay and its accessibility
alert. The frame view ends before either notification. Focus changes and
early Document detach dismiss the alert. Detach also runs when the Page
omits focus. A focus-only Page has no validation client.

Page queries such as `interaction.Query().NodesAtPoint(...)` dispatch
to the installed `IHitTestingEngine`. Input routing can reuse its traversal
inside a prepared frame. The hit engines decide which candidates to visit,
whether to enter child frames and which targets to return
(layout_view.cc:123-231, tree_scope.cc:246-271). Layout supplies geometry
and a published result. Paint supplies committed layer order. The frame
query provider serves requests for facts about an already identified node.

The public `FrameView` lends a `FrameLayout` with queries and read-only
`Fragments()`. Its consumers cannot recover the engine or open paint writes
from this value. `WithPreparedHitTest` belongs to the hit-testing core.
The hit walk borrows the committed paint cursor in
`FrameView::WithHitTestGeometry` for one operation. A mouse press can
rebuild the control's internal layout before selection or user-agent
shadow retargeting runs. Cached hits keep the node identity and the
local point. A later cursor read resolves the current attachment for
that read. A destroyed box cannot serve as the current attachment
(hit_test_result.cc:203-280).

`HitTestingEngine::new(layers, fragments, touch)` accepts three boxed
engines. The layer walk and the fragment walk can call each other.
Touch adjustment uses the same walks to resolve a candidate. The Page,
EventHandler and selection host share the assembled `Rc<HitTestEngines>`.
Each query borrows its layer, area, location and result. The layer
walk returns whether it hit inside the layer.
A child LayoutView owns the cache lookup and calls the same traversal
on a miss, with its own SVG resource scope. SVG `foreignObject` starts
at its own layer after mapping the point into local coordinates.
BoxFragmentPainter sends replaced inline content through the same
interface with `HitTestTraversal::ReplacedNormalFlowInline`. The walk
finds the enclosing container for this entry (paint_layer.cc:1096–1116).
Detaching releases the frame clients. Omitting hit testing
leaves point requests without a target and keeps geometry reads available.

For caret queries, the frame's `ISelectionEngine` receives a
`SelectionHit` value for `PositionForPoint` or receives a `dom::Node` for
`CaretPosition` at a boundary. Both return a value carrying the anchor
node, offset, anchor type and text affinity. Consumers check the node
against the current document before using its local ID. Without selection,
both queries return `None` while node and scroll queries remain available.

Input routing can enter a child frame. The selection in the parent
continues to query its own LayoutView for containment, drag updates and
caret movement (frame_selection.cc:931–954, selection_controller.cc:1183–1219,
visible_units.cc:490–505). Each call borrows the selection host's
`FrameSelectionView` and checks the live layout.

A hit keeps a weak link to its original frame for editing queries. The
frame owns the Editor and the live host bindings. Each query upgrades
the link for one call and reads those bindings again after any lifecycle
update. Once the frame is released, the hit yields no editing position.
Reusing a frame ID cannot redirect an old hit into a new Document.

Drag overlays and pre-paint read the same selection engine. Its
`WithLayoutSelection` query lends the flat-tree traversal to Layout for one
commit. An absent selection engine yields an empty range, clearing any
pending highlight. Frames allocate native editor and IME state on first use.

Use the full graph for forms, native text input and scripted editing.
`InteractionComponents::default()` constructs all eight interaction engines. A
size-sensitive embedder should name only the implementations it wants to link.

| Interface | Responsibility |
| --- | --- |
| `IGestureDetectionEngine` | Widget touch recognition, acknowledgement order, fling cancellation and gesture deadlines |
| `IEventHandlingEngine` | Widget packets, hover, cursor, timers and drag |
| └ `IFrameEventHandler` | Bind the LocalFrame, preserve input managers and clear retained targets |
| `IHitTestingEngine` | Resident node and bounds queries, scroll targets and caret hit tests |
| `IScrollingEngine` | Frame scroll owners, scroll offsets, scrollbars and animation ticks |
| └ `IFrameScrollInput` | Attach a document-local source and bind one viewport's scroll manager and wheel routing together |
| `IFocusEngine` | Host and script focus, page activation, autofocus, focus navigation and cleanup |
| `ISelectionEngine` | Pointer and focus selection, caret positions, selection handles, autoscroll, DOM ranges and text-control selection |
| ├ `ISelectionModifierEngine` | Move or extend the flat-tree selection for navigation, page keys, target ranges and deletion |
| │ ├ `IWordNavigationEngine` | Step to the previous or next word using the platform space policy |
| │ ├ `ISentenceNavigationEngine` | Step between sentences or find the current sentence's start or end |
| │ └ `ILineNavigationEngine` | Resolve logical line edges and adjacent carets using the current flat tree and inline layout |
| ├ `ISelectionGeometryEngine` | Hit positions, caret boundaries, selection containment, absolute bounds and menu endpoints |
| ├ `IDOMSelectionEngine` | Script selection endpoints, primary range, range writes and selected text |
| ├ `ITextControlSelectionEngine` | Cached UTF-16 offsets, reset, focus restoration and range writes |
| ├ `ISelectionFocusEngine` | Frame focus effects, editable selection and revealing a focused element or control |
| ├ `ISelectionMutationEngine` | Adjust both endpoints for text replacement, split, merge and node removal |
| ├ `IPointerSelectionEngine` | Mouse, gesture and context-menu selection, subframe press, autoscroll and FrameSelection feedback |
| │ ├ `FrameMouseSelection` (shared) | Borrow the current frame's positions, selection state, settings and event services for one call |
| │ ├ `IPointerSelectionRangeEngine` | Respect user-select boundaries, adjust hits and extend the selection by granularity |
| │ └ `IPointerSelectionCommitEngine` | Publish placement, drag or end-typing writes and restore the original bidi anchor |
| └ `ISelectionHandleEngine` | Resolve a widget caret, two range points or the moving extent in viewport coordinates |
| `IEditingEngine` | Focused frame, IME acknowledgement, text state, caret and document commands |
| ├ `ICaretEngine` | Order drag and insertion geometry, commit appearance and schedule visual updates |
| │ ├ `IFrameCaretEngine` | Insertion position, blink deadline, visibility and direct opacity update |
| │ ├ `IDragCaretEngine` | Place or clear the drop caret and invalidate changed owners |
| │ └ `ISelectionPaintEngine` | Compare old and new selection coverage over borrowed fragments |
| ├ `IEditorKeyboardEngine` | Try an interpreted command and decide when a character can follow |
| │ ├ `IKeyBindingEngine` | Map a key to a command ID and check character eligibility under the host conventions |
| │ └ `ICharacterInputEngine` | Recheck the live target, dispatch beforeinput and deliver text to EditContext or EventHandler |
| ├ `IInputMethodEngine` | Widget preedit and commit, selection replacement and focus change |
| │ └ `ICompositionMarkerEngine` | Composition underlines, suggestion spans and marker cleanup in the original document |
| ├ `ITextInputEngine` | Prepare frame editing, scope queued events and route TextEvent defaults |
| │ ├ `ITextEntryEngine` | Resolve the triggering control's selection, composition and password echo |
| │ ├ `ITextNewlineEngine` | Choose line break or paragraph separator according to editability |
| │ └ `ITextPasteEngine` | Replace a selection from plain UTF-16 or a retained DOM fragment |
| ├ `ITextInputInfoEngine` | Keyboard target before focus, focused widget snapshot and caret presence check |
| ├ `IControlInsertionEngine` | Filter user text for single-line inputs and textareas before insertion |
| ├ `ISelectionReplacementEngine` | Prepare a detached fragment and apply it inside the caller's edit |
| │ ├ `IFragmentPreparationEngine` | Interchange breaks, test rendering, text control filtering and fragment reconstruction |
| │ └ `IFragmentInsertionEngine` | Insert, merge and select the replacement in the live document |
| │   ├ `ISmartReplaceEngine` | Adjust leading and trailing space around a smart insertion |
| │   └ `INbspNormalizationEngine` | Convert eligible non-breaking spaces inside a paste or drop |
| ├ `ITypingEngine` | Sequence runs, newlines and directional editing in the open typing command |
| │ ├ `ITextInsertionEngine` | Replace the target range, insert UTF-16 text and return the styled endpoints |
| │ └ `ITypingDeletionEngine` | Resolve directional typing edits, including selection, cell edges and empty roots |
| ├ `IParagraphBreakEngine` | Insert lines and paragraphs, split mail quotes and exit empty quotes or list items |
| ├ `IWhitespaceRebalanceEngine` | Keep whitespace visible across typing, composition, deletion and fragment splits |
| ├ `IMarkupExportEngine` | Serialize DOM nodes, live ranges and sanitized staging bodies |
| ├ `IMarkupImportEngine` | Parse HTML or sanitize a selected UTF-16 range for a detached fragment |
| ├ `IParagraphMoveEngine` | Move nodes, clone paragraph structure or transfer a fragment in the current edit |
| ├ `IApplyStyleEngine` | Apply resolved styles, edit inline elements and restore the caret on paragraph moves |
| ├ `ISelectionDeletionEngine` | Delete a structural range and return the caret inside the active edit |
| ├ `IDragEditEngine` | Drop fragment construction and a shared undo group for drag deletion and insertion |
| └ `IEditorCommandEngine` | Command support, enablement, state, value and execution |
| 　 ├ `IClipboardCommandEngine` | Copy, cut and paste events and edits on the frame's selection |
| 　 ├ `IStyleCommandEngine` | CSS command state, values, formatting and paragraph alignment |
| 　 ├ `IBlockFormattingEngine` | Prepare and restore the selection and traverse paragraphs for formatting and indentation |
| 　 ├ `IListCommandEngine` | Ordered and unordered list state, list toggles, indent and outdent |
| 　 ├ `IFormatCommandEngine` | Block value and formatting, create link, unlink and remove formatting |
| 　 ├ `IFragmentCommandEngine` | HTML, image and horizontal rule insertion |
| 　 ├ `IMoveCommandEngine` | Move the caret or extend the selection by direction, granularity or page |
| 　 ├ `ISelectionCommandEngine` | Select all, unselect, expand, mark, swap, delete to mark and transpose |
| 　 ├ `IDeleteCommandEngine` | Delete a selection, delete by direction and granularity, yank and yank with selection |
| 　 ├ `ITypingCommandEngine` | Text, tab, backtab, line break and paragraph commands |
| 　 └ `IHistoryCommandEngine` | Undo and redo availability, event targeting and dispatch |
| 　 　 └ `IHistoryReplayEngine` | Replay order, edit events, selection restoration and registration on the opposite stack |
| `IDefaultActionEngine` | Activation, node defaults, links, select, temporal and spin controls, popups, validation, submission, entry lists, reset and history |
| ├ `IActivationEngine` | Target eligibility, implicit text input and activation routing |
| │ ├ `ICheckableActivationEngine` | Checkbox and radio transitions before and after listeners |
| │ ├ `ILabelActivationEngine` | Label click forwarding, selection and focus |
| │ ├ `ISummaryActivationEngine` | Main summary eligibility and nested control exclusion |
| │ └ `IKeyboardActivationEngine` | Button, summary, clickable input, checkbox and radio key handling |
| │   └ `IRadioNavigationEngine` | Arrow direction, focusable group traversal and wraparound |
| ├ `IFormValidationEngine` | Control validity, messages, range flags and invalid event ordering |
| ├ `IFormSubmissionEngine` | Script, button and implicit submission, reentry and task scheduling |
| ├ `IFormDataEngine` | Layout preflight, ordered control entries, file identity and password metadata |
| ├ `IFormResetEngine` | Script and native activation, cancellation, per-form reentry and control defaults |
| ├ `IFormHistoryEngine` | Per-document controller, lazy serialization, duplicate control matching and queued restoration |
| ├ `ITemporalInputEngine` | Frame editor session, field focus, numeric and symbolic input, validation and history |
| ├ `IRangeInputEngine` | Range key handling, direction and step constraints |
| ├ `IKeyboardDefaultEngine` | Keyboard default order, focus, editor and scrolling requests |
| ├ `ISpinButtonEngine` | Number stepping, owner events, pointer capture and repeat scheduling |
| ├ `IAnchorEngine` | Link eligibility, Enter, clicks, download policy, audit pings and navigation continuations |
| ├ `IPickerEngine` | File and color activation, script opening, replies and drops |
| │ ├ `IFilePickerEngine` | File requests, selection identity, directory results and drops |
| │ └ `IColorPickerEngine` | Color suggestions, edits, open state and completion |
| ├ `IPopupEngine` | Popover and dialog commands, input and deferred events |
| │ ├ `ICloseWatcherEngine` | Native and script watcher registration, cancellation, signals, groups and teardown |
| │ ├ `IDialogEngine` | Modal lifecycle, light dismissal, watcher events, focus and deferred toggles |
| │ ├ `IPopoverInvokerEngine` | Form control targets and popover actions |
| │ ├ `IPopoverEngine` | Popover commands, light dismissal, auto and hint stacks, menu queries and focus |
| │ ├ `IInterestEngine` | Interest targets, scheduling, cancellation and deferred delivery |
| │ ├ `IMenuTriangleEngine` | Submenu geometry, deferral, timer and replay |
| │ └ `IDetailsToggleEngine` | Details toggle coalescing and reentrant dispatch |
| ├ `ISelectControlEngine` | Menu and list-box interaction, popup completion, form reset and history |
| │ ├ `ISelectPopupEngine` | Native and document picker routing, keyboard and mouse input, refresh, replies, blur and dismissal |
| │ ├ `IMenuListSelectionEngine` | Key navigation, selection events, label text and style, active option |
| │ ├ `IListBoxSelectionEngine` | Keyboard, touch and mouse ranges, programmatic selection, Select All, release, blur and item removal |
| │ └ `IOptionSelectionEngine` | Custom picker and in-page option activation and focus navigation |
| └ `IValidationMessageEngine` | Validation overlay, anchor geometry, dismissal and accessibility visibility |

The graph is shared by the Page's frames and nested listener scopes. Attach
receives a borrowed `AttachedFrame`. Index any retained document state by the
frame id and retire it on detach. Do not retain a strong frame reference
inside a component. The EventHandler registration lives on the attached
document and holds the native source alive until detach. Listener scopes keep
the original script invocation and borrow the current layout without copying it.

After resolving the original target, the frame lends `EventDispatch` to
the installed engine. Native input, a nested script dispatch and a scoped
event delivered from the queue all enter here. The default implementation
in `interaction_event_dispatch` chooses direct Window delivery, the Event's
dispatch hook or simulated click delivery. Direct targets such as a
CloseWatcher keep their own listener list outside the Node and Window path.

`DispatchContext` borrows the active listener turn. Its `Apply` method can
enter another component synchronously. The frame captures propagation
before Blink clears it and combines each event's result with the input
packet after dispatch. Each invocation owns its propagation flag, even
when a listener reenters. A `NodeActionContext` belongs to one event. Its native activation
state is created on first use and survives nested dispatch until completion.
The default-action engine can install a form controller for the document.
Without one, both Page and Window leave form history unregistered.

For native input, `BindingRegistry` owns a `BoundFrame` per frame in that
input. The binding keeps its original handler and scroll input together.
The dispatcher holds a weak `IInputDispatchTurn` reference to the binding.
A nested listener can switch viewports without changing the outer turn's
scroll target. Registry cleanup releases the binding on return or unwind.
An expired binding cannot fall back to a later viewport. A standalone
editor command with no input binding can still use the current frame.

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
      Apply(frame, mutation, TurnScope) ──► IInteractionOutput::Apply(OutputMutation)
          └─ window listener ──► ApplyInTurn (nested frame callback)
```

The engine clones the frame handle before dispatch. A listener can detach
a frame or replace its Document. Never keep a frame table borrow, fragment
view or queue borrow across a callback. `TurnScope` lends the Document,
optional presented fragment cursor and script invocation for one call.
The cursor admits input and defers form submissions to the outer turn.
EventHandler and the editor borrow live geometry from the target frame
for each query. A listener can change that frame before the next query.

## Units

| Unit (crate) | Layer | Owns | Guarantees | Input (Chromium names) | May call |
|---|---|---|---|---|---|
| `EventHandlingUnit` (`interaction_event_handling`) | L1 | `MainThreadEventQueue`; `EventHandlerRegistry` (core/frame); mouse state (position, button, click count, click node); pointer capture; hover node; touch and gesture sequence; `DragController`; `AutoscrollController` | one input event in flight; every press ends in release or cancel; hover and capture nodes are connected or None | `HandleInputEvent`, `QueueInputEvent`, `DispatchRafAlignedInput`, `DragEnded`, `AutoscrollTick` | all units |
| `DefaultActionsUnit` (`interaction_default`) | L2 | open `<select>` popup, shown validation message, form submission in progress (`FormController`) | at most one open popup; `PopupClosed` matches it; pre/run activation paired | `HasActivationBehavior`, `LegacyPreActivationBehavior`, `RunActivationBehavior`, `DefaultEventHandler`, `DidSelectPopupOption` | Editing, Focus, EventDispatch, Output |
| `EditingUnit` (`interaction_editing`) | L2 | `FrameSelection`, `SelectionController`, `Editor` (undo, typing style), `InputMethodController` (composition) | selection is a valid range in the bound document; composition stays inside editable content; every edit leaves as `DOMMutation` with beforeinput/input | `HandleMousePress/Dragged/ReleaseEvent`, `HandleKeyboardEvent`, `InsertText`, `ExecuteCommand`, `SetComposition`, `CommitText`, `◇ FocusChangedObserver` | Focus, HitTesting, EventDispatch, Output |
| `FocusUnit` (`interaction_focus`) | L2 | `FocusController`: focused element and frame, window active/focused, sequential navigation start, last focus type | focused element is focusable, connected and in the bound document, or None; blur precedes focus | `SetFocusedElement`, `AdvanceFocus`, `FocusedElement`, `SetActive`, `SetFocused` | EventDispatch, Output, `┄▶ FocusChangedObserver` |
| `ScrollingUnit` (`interaction_scrolling`) | L2 | wheel latch; gesture scroll chain; `ScrollManager`, `MouseWheelEventManager` | at most one active gesture scroll; registry counts match live listeners; one ack per compositor wheel | `HandleWheelEvent`, `HandleGestureScrollEvent`, `LogicalScroll`, `HasBlockingWheelListener` | HitTesting, EventDispatch, Output |
| `EventDispatchUnit` (`interaction_event_dispatch`) | L3 | the scoped event queue and per-call propagation state (listener lists live on DOM EventTargets) | an event is never dispatched twice at once; author listeners run in their Window realm; defaults run after listeners, in path order | `DispatchEvent`, `DispatchSimulatedClick` | Window listeners, DefaultActions |
| `HitTestingUnit` (`interaction_hit_testing`) | L3 | `HitTestCache` and its layout generation | read-only over Layout; results valid only for the current layout generation | `HitTestResultAtLocation`, `SelectCursor`, `PositionForPoint`, `AdjustTouchTarget` | none (leaf) |
| `OutputUnit` (`interaction_output`) | L3 | `InteractionChromeClient` (◇ ChromeClient), `InteractionFrameClient` (◇ LocalFrameClient), `OutputSink` | emits each output to the bound sink immediately, in order; holds none across a call | `SetCursor`, `OpenPopupMenu`, `ShowValidationMessage`, `StartDragging`, `StartAutoscroll`, `BeginNavigation`, `SubmitForm`, `PushDOMMutation`, `PushStateMutation`, `PostToCompositor` | none (leaf) |

`interaction_input` owns the input event and packet types, gesture
detection, touch routing and frame-aligned coalescing. `interaction_output`
owns the output emitter and chrome client types. [`interaction_query`](interaction_query/src/lib.rs)
defines read-only frame and selection contracts. These three leaf packages
have no dependency on the Interaction engines that use them.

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
Inside the family, a branch owns the calls that combine its children.
The facade and sibling branches depend on the branch root. For example,
`hit_testing/interaction_hit_testing` binds the frame view and chooses
the request. It installs the layer walk, fragment walk and touch adjustment
through one constructor. Each can be replaced independently. A child frame
borrows the same engines with its own document and coordinates. For a
gesture spanning frames, Hit Testing reads each candidate's layout and
style in its owning view. EventHandler supplies listener and focus facts
through `ITouchAdjustmentClient` using the same DOM handle. Adjustment
returns a node and a point in root coordinates. EventHandler owns the
subsequent point query and the gesture cache.

`tools/crate_ladder` checks these dependency directions and the public
facade in `interaction_three_doors`. The manifests record the exact edges.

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
| **C3b** | Deliver the same Node or Window event through the installed `IEventDispatchEngine` | The frame resolves a target and lends its live `DispatchContext`. `interaction_event_dispatch` selects Window, normal or simulated delivery. Each call owns the activation state and propagation flag. The frame combines input results. See [the replacement test](../browser/browser/src/page/layout_output_tests/interaction_components.rs) for nested native and script delivery. |
| **C4a** | `FocusUnit`, owned by `InteractionEngine`, holds the Page's one Blink `FocusController` (Page-level in Blink); the Page-side `LocalFrameDomain::focus_controller` slot and its nine readers go through the unit | done |
| **C4b** | `FocusUnit` (split crate `interaction_focus`): the adapter's per-call `page_focus_controller::FocusController` wrapper (built at five call sites with different ports) becomes a borrow of the unit; the `FocusPage` / `FocusFrame` / `FocusDocument` / `FocusElement` port model gives way to concrete DOM; delete `page_focus_*`, `page_mouse_focus`, Page `FocusNavigationLayout` | partly done, not yet `cargo check`ed. (1) Split: `interaction_focus` holds FocusController, focus navigation, focusgroups, FocusParams, Document's focus transaction (`document_focus`), `focus_delegate` and `SelectionBehaviorOnFocus` at their Blink paths; `interaction_default` and the facade depend on it, and it depends on `dom`, `foundation` and `interaction_event_dispatch`. (2) Concrete DOM: the `FocusDocument` / `FocusElement` traits are gone. `core/dom/document.rs` `Document` and `core/dom/element.rs` `Element` (document + node id) read and write the live `Rc<RefCell<dom::DOM>>` directly: focused/active element, sequential starting point, editability, frame-owner and plugin checks, Element::SetFocused and SetHasFocusWithinUpToAncestor, and focus/blur dispatch through the call-scoped dispatcher. The facade's per-element wrapper and its identity caches are deleted. The leaves DOM does not own reach the facade through one `DocumentFocusHost` interface: frame, LocalFrame view/paused, the Document transaction owner, the layout barrier, layout-dependent keyboard focusability, content frame, interest and snap-area updates. (3) One Document focus owner: the per-call wrapper and `DocumentFocusServices` are one `page_focus_controller::DocumentFocus` (Document, interaction state, Editor, control state, the Document's Layout, lifecycle and FrameSelection), constructed once per Document by `BindFocusNavigation` and kept by the frame's `focus_unit::FrameFocus` (moved out of `interaction.rs`, with the Document's `PageFocusNavigation`); `FrameEventDispatcher` (its `focus_services` field), `PageFocusNavigationActions` and `PageMouseFocus` share it. No focus owner keeps a dispatcher: every entry (`Focus`, `Blur`, `FocusWithParams`, `SetFocusedElementWithMouse`, the `*WithScope` forms) takes the turn's `FocusEventDispatch`, and `DocumentFocusOwner::DispatchFocusEvent` reads it from the scope; the unscoped `document_focus::SetFocusedElement` / `ClearFocusedElement` are deleted. `InputTypeContext` (still rebuilt per dispatch, C6b) takes `DocumentFocusTurn` (the owner plus the turn's dispatcher); the dialog/popup focus edges of the DefaultActionsUnit's `popup_lifecycle` call the owner directly instead of building a whole `InputTypeContext`. (4) The facade's single-implementation `FocusNavigationActions` / `FocusNavigationSpecialOwners` traits are gone: `PageFocusNavigation` holds the concrete `PageFocusNavigationActions` / `PageFocusNavigationSpecialOwners`. (5) D2 (c): the remaining `page_focus_*` modules and `page_element_focusability` are gone from the adapter (see D2). `DocumentFocusOwner`, `DocumentFocusHost` and `FocusNavigationTree` are concrete: `DocumentFocus`, `PageFocusNavigationOwner` and the `FocusNavigationTree` struct in `interaction_focus`. Still open: `FocusPage` / `FocusFrame` over the Page's FrameTree, which DOM does not own (C8b); `page_mouse_focus` (its constructor still takes the now-unused control state, because the EventHandler call site in `gesture_input/event_handler_managers.rs` is C8b's; it folds into MouseEventManager's focus port with that move); (6) not yet `cargo check`ed (README item #5): the Page focus ports are one LocalFrame owner. `FocusNavigationLayout`, `FocusNavigationFramePort` and `DocumentFocusLifecycle` (two Page implementations each: root `PageMouseFrameGeometry` and `ChildFocusServices`) are the concrete `core/frame/local_frame_focus.rs` `LocalFrameFocus` in `interaction_focus`, built once per Document by `BindFocusNavigation` and shared by `DocumentFocus` (its `lifecycle`), `FrameFocusClient`, `PageFocusNavigationActions` (one `frame` field, `Layout()` returns it), the special owners, the traversal tree and the focusgroups. It reads the frame's resident Layout through the `layout` facade (LayoutObject presence via the EventRegistry, `FocusNavigationFacts`, reading-flow nodes, `QueryGridFocusgroup`, IsA<LayoutEmbeddedContent>), applies Element::SetFocused's editing facts and the snap containers' UpdateFocusDataForSnapAreas, runs ScrollFocusIntoView(true), and translates the Document's own leaves over the live Document (GetFrame = IsActive, the never-scheduled clear-focus timer, the Navigation API's FocusedElementChanged, Page::Paused = false); it implements `ElementFocusLayout`. The real Page edges are the smaller `LocalFrameFocusHost` (WithLayout / WithLayoutMut, UpdateStyleAndLayoutTree / UpdateStyleAndLayout / UpdateStyleAndLayoutForNode, HasView, IsPageFocused, FrameTree, PageFocusTarget, ChromeClient CanTakeFocus / TakeFocus, FrameEffect, StopAutoscroll, HandleInterestForHoverOrFocus, ApplyNativeScrollResult, FocusedElementChanged); the browser implements it and `FrameFocusEmbedder` once, `page/local_frame_focus.rs` `LocalFrameFocusServices` (Root / Child over the LocalFrame domain, as `ResidentFrameSelectionHost` does), and `BindFocusNavigation(host, embedder, policy, effects)` replaces the four ports. `ElementFocusLayout` stays as the borrow `ElementFocusability` takes (implemented by `LocalFrameFocus`, by `layout::output::LayoutOutput` for the editing reads, and by the EventHandler's `MouseFrameGeometry` adapters). Left: `FocusPage` / `FocusFrame` / `FocusNavigationFrameTree` over the Page's FrameTree (C8b); `page_mouse_focus` and the pointer-input `FocusGeometry` still lend `MouseFrameGeometry` as their `ElementFocusLayout` (C8b's EventHandler files) |
| **C5a** | `EditingUnit`, owned by `InteractionEngine`, names the root frame's FrameSelection; the Page-side `resident_frame_selection` slot goes | done |
| **C5b** | `EditingUnit` (split crate `interaction_editing`): `FrameSelection`, `SelectionController`, `Editor`, `InputMethodController` owned by the unit per frame; delete `page_frame_selection`, `page_editing_*`, `page_input_method_*`, `resident_editing_positions` | in progress: (1) `interaction_editing` holds `core/editing/**` (and WTF `line_ending`) at the Blink paths; `interaction_default` depends on it; the facade re-exports it as `interaction::editing`. (2) `EditingUnit` keeps each attached frame's `FrameEditing` (FrameSelection, Editor and typing state, InputMethodController state, text-control selections), registered by `AttachFrame` and dropped by `DetachFrame`; the FrameSelection slot moves there from the focus services, the dispatcher reads it from the unit, Page asks `Editing().FrameSelection(frame)` and its `SetFrameSelection` call goes. (3) unchecked: `interaction_editing` depends on `dom` and reads the live Document directly where Blink editing only reads DOM: the serializers' `MarkupDocument` and `FragmentDocument` traits are gone (`MarkupDocument<'a>` is the borrowed `dom::Document`, `CreateFragmentFromText` builds into `&mut dom::Document`), `StyledMarkupDocument` keeps only LayoutObject facts, rendered text and the Style owner's EditingStyle reads (DOM / flat-tree traversal reads the Document), `editing_strategy::DocumentTree` is EditingStrategy / EditingInFlatTreeStrategy over the Document (the facade's `EditingPositionContext` `PositionTree` delegates to it), `SelectionHasFocus` / `IsHidden` read tree, editability, shadow and text-control facts from the Document (`SelectionFocusDOM` 19 → 9 methods: visible selection, focusability, VisiblePosition), `SetFocusedNodeIfNeeded` walks the flat-tree parent from the frame's document owner, and the dead `ParagraphDOM` / `ParagraphVisibleUnits` / `ParagraphComposite` / `ParagraphEditingStyle` ports are deleted (about 135 → 129 traits). Facade: `NativeMarkupDocument`, `NativeFragmentDocument` and `NativeStyledMarkup`'s markup and traversal impls are deleted. (4) unchecked (`6e2a1377`): the editing commands hold the Document. `commands/editing_document.rs` `EditingDocument` is EditCommand::GetDocument: the frame's live `Rc<RefCell<dom::DOM>>`, its synchronous DOMMutation emitter (each mutation emitted where Blink mutates, no buffering) and the command's document identity; it reads the tree, attributes, text, editability and `EnclosingTextControl` concretely, implements `PositionTree` / `PositionDOM`, and keeps ReplacementFragment's `IsInterchangeNewline` / `RemoveFragmentNode` (the live emitter while the fragment sits in the connected test holder, in place on the detached fragment). The elementary commands (`simple_edit_commands`, `ReplaceNodeWithSpanCommand`) are concrete over it and `EditingAttributeValue` (text or compiled inline style; `interaction_editing` depends on `cssom`). `SimpleEditingDOM`, `SpanReplacementDOM` and `ReplacementFragmentDOM` are gone with the facade's `CommandDOM` impls; `StructuralEditingContext` gains `GetDocument` / `ApplyCommandToComposite` and its DOM reads and elementary mutations (AttributeEquals, IsElement, TextCodeUnit, ReplaceText, UpdateStyleAndLayout, RootEditable, Editable, Tag, HasAttributes, Compare, CreateElement, CloneWithoutChildren, RemoveId, Append, InsertBefore, Remove, SplitText, SplitElement, DeleteText, InsertText) are default methods over them, as are `ReplacementPreparationContext`'s DOM leaves (FragmentTextContent, EnclosingTextControl, CreateEmptyFragment, CreateFragmentElement, AppendFragmentChild, AppendTextOrBr). Only Document members outside the DOM arena stay behind `EditingDocumentLifecycle` (HasFrame, the editing lifecycle barrier, DocumentMarkerController::MoveMarkers), implemented by the facade's `FrameEditingLifecycle`. Left: the command contexts' style, visible-position, selection and Layout facts (`PositionBoolean`, `QueryPosition`, `NodeFacts`, `EnclosingBlock`, the replacement/list/apply-style geometry queries) still go through `PageFrameSelection::CompositionText(Query)`; the many DOM-only leaves of the derived contexts (ReplacementFacts, GeneralReplacementContext, ReplacementMarkupContext, ReplacementStyleContext, ListEditingContext) can become defaults over `GetDocument` the same way; `EditingDocument::IsDisplayInsideTable` still lacks Blink's LayoutObject check. (5) unchecked (D2 (b)): the Layout reads moved into `interaction_editing` as one unit (the orphan rule keeps the context and its impls together): `core/editing/editing_position_context.rs` (+ `editing_position_context/*`) is `EditingPositionContext` over the live `dom::Document` and the frame's `layout::output::LayoutOutput`, read through the `layout` facade as `interaction_scrolling` does, with its `interaction_editing` trait impls, the composition / selection / mouse-selection / markup / typing-deletion / apply-style / non-located context-menu geometry queries, HitTestResult's editing positions (`resident_editing_positions`), `PreparedEditingGeometry`, `FrameSelectionValue` and `CurrentDOMSelectionForFocus`; `serializers/selection_markup.rs` is serialization.cc's CreateFragmentFrom{Markup,Text,Element} / CreateMarkup and SelectedHTMLForClipboard over the frame's Document owner; `core/display_lock/display_lock_utilities` moved down from `interaction_default`; `NonLocatedCaret` / `NonLocatedSelectionFlags` are declared there and re-exported by EventHandler. `interaction_editing` now depends on `layout`, `layout_style`, `html_parser` and `interaction_hit_testing`. Element::IsFocusable (the DefaultActions Element range, above this crate) is lent through `ElementFocusability`, implemented by `editing_unit::EditingElementFocusability`; `QueryCompositionText` and `FrameCaretForSelection` take it. The per-frame `PageEditingOwners` is `editing_unit::editing_owners`. (6) `cargo check -p rechrom_app` passes (`4ce606fb`, D2 (e)): the LocalFrame's FrameSelection (`page_frame_selection`: `PageFrameSelection` with `PageFrameSelectionHost`) is `interaction_editing` `core/editing/local_frame_selection.rs`; the Editor's per-frame owners (`PageEditingOwners`) with the IME typing state (`ImeTypingState`, `ImeTypingSelection`, the Editor state and EditingStyle types, formerly in `page_input_method_controller/typing.rs`) are `core/editing/editing_owners.rs`; serialization.cc's markup sanitization (`page_markup_sanitization`) is `core/editing/serializers/markup_sanitization.rs`; `InteractionTextSettings` is `core/editing/editing_behavior.rs`'s; `NativeKeyboardModifiers` is the `interaction_input` value `ui/events/keyboard_modifiers.rs`. The facade re-exports them as `editing_unit::{frame_selection, editing_owners}`. FrameSelection keeps its focus owner through `FrameSelectionFocusActions` (implemented for FocusUnit's `SelectionFocusActions`); `ContainsPoint` is `event_handling_unit::operations::gesture_selection::ContainsPoint` and the caps-lock notification `keyboard_event_manager::caps_lock::NotifyCapsLockStateMayHaveChanged`. (7) `cargo check -p rechrom_app` passes (`d420f090`, D2 interim, as D2 (a)): InputMethodController, TypingCommand and the structural commands (`page_input_method_controller{,/**}`) are `editing_unit/input_method_controller{,/**}`, and Editor::Command execution with its clipboard, query, target-range, link, list and style families (`page_event_dispatcher/editor_commands.rs` and siblings) is `editing_unit/editor_commands{,/*}`; the adapter holds no editing code. (8) not yet `cargo check`ed (D2 (e)): both modules are in `interaction_editing` over a Blink-shaped frame interface. `core/editing/editing_event_dispatch.rs` `EditingEventDispatch` is what Editor, EditorCommand, ClipboardCommands, TypingCommand and InputMethodController reach through LocalFrame: the owners (Document, FrameSelection, SelectionState, Editor, InputMethodController state, EventTargets, focus state, EventClock, mutation emitter, EventQueueScope, the widget's handling-input flag `WidgetInputHandlingFlag`, HasTransientUserActivation, GetAttributeEventListener), the dispatch leaves (DispatchEvent, DispatchCompositionEvent, DispatchBeforeInputEvent, DispatchInputEvent, DispatchTextEvent, DispatchIncrementalTextEvent, DispatchEditorCommandTextEvent, the composition event queue scope) and the frame services above the crate (CreatePasteTextFragment, HTMLSelectElement::SelectAll, the EventHandler scroll / print / spelling / find host commands `ExecuteFrameHostCommand`, and the textarea / text-field BeforeTextInsertedEvent default filters); `EditorCommandError` moved with it. The facade's `EventDispatcher` implements it in `event_dispatch_unit/editing_dispatch.rs` (each method lends the unit owner or calls the existing dispatch leaf; nothing queued). `ime/local_input_method_controller{,/typing/**}` is the former `editing_unit/input_method_controller{,/typing/**}` (`PageCompositionCommands<'scope>` holds `&dyn EditingEventDispatch`), `ime/local_input_method_controller/editor_text_event.rs` is Editor::HandleTextEvent / Editor::CanEdit over a borrowed `EditingEventDispatch` (EventHandler::HandleTextInputEvent), and `commands/local_editor_commands{,/*}` is the former `editing_unit/editor_commands{,/*}` plus Editor::Command execution (`ExecuteEditorCommand{,WithValue,FromSource}`, `EditingBeforeInputFromSource`, formerly dispatcher.rs); the former `impl EventDispatcher` command families are `impl dyn EditingEventDispatch` blocks. The facade keeps `editing_unit::{input_method_controller, editor_commands}` as glob re-exports (callers in `event_handling_unit::operations` keep their paths), `input_method_controller::event_handler_text_input` (the EventHandlerTextInput transaction, a `core/input` member) and thin `EventDispatcher` wrappers for the Editor::Command entry points; the IME entries return `ImeInputResult`, projected to the facade `DispatchEventResult` in `DispatchHostComposition` / `DispatchHostTextInput`. `interaction_editing` now depends on `base64` (PNG paste markup). Left: `CreatePasteTextFragment` / `ApplyPasteReplacement` still have inherent `EventDispatcher` bodies in `event_handling_unit::operations::mouse_selection_services` (the trait method calls the former; the latter forwards to `local_input_method_controller::ApplyPasteReplacement`); `ExecuteFrameHostCommand` keeps the scroll command mapping in the facade because `interaction_scrolling` is above `interaction_editing`. (9) not yet `cargo check`ed (README item #5): `interaction_editing` depends on `interaction_focus` (Editing → Focus) and calls `ElementFocusability` over the frame's `LayoutOutput` directly (`editing_position_context::IsElementFocusable`); the editing `ElementFocusability` trait, the facade's `editing_unit::EditingElementFocusability` bridge and the `focusability` parameter of `QueryCompositionText`, `QueryMouseSelectionGeometry`, `QuerySelectionFocus` and `FrameCaretForSelection` are gone. Left: Page `frame_selection_host` is already one `ResidentFrameSelectionHost` over Root / Child, but `PageFrameSelectionHost` is still a wide host (clipboard, the Style owner's EditingStyle, Page effects, and Layout-only reads such as `HasLayoutObject`, `ContainingBlockForTextOverflow`, the caret bounds and `CompositionText` that could move into `interaction_editing` over a LocalFrame Layout borrow like `LocalFrameFocusHost::WithLayout`), and its `RootApplyEffect` / `ApplyChildEffect` still duplicate the effect routing; Page `resident_editing_positions` (root) and `ChildResidentEditingPositions` (child, `local_frame.rs`) still implement `ResidentEditingPositionQueries` twice with different lifecycle preparation (root: pre-paint pointer geometry and page-scale visible rect; child: asserted PrePaintClean). `SelectionControllerState` stays in the EventHandling unit's `ResidentCursorOwners`: Blink's SelectionController is an EventHandler member (`event_handler.h` `selection_controller_`), so EventHandling, not the EditingUnit, is its owner |
| **C6a** | Default-action dispatch by element class: `HTMLElementClass` (Blink's HTMLElementFactory classes, `html_tag_names.json5`) names each element once, and `HasActivationBehavior`, `LegacyPreActivationBehavior`, `RunActivationBehavior` and `DefaultEventHandler` match on it in place of the tag-string chain; each arm falls through to the HTMLElement / Node defaults as Blink's overrides call their base | done |
| **C6b** | `DefaultActionsUnit` (split crate `interaction_default_actions`): `NodeDefaultActions` implemented in the unit; popup owned there and activation result owned by EventDispatcher, the facade's own InputType implementations (`page_input_type`, about 2,000 lines beside `interaction_default`'s translated input types) merge into the translated ones; delete `page_default_event_handler`, its three closures, Page `SelectControlHost`, `AnchorNavigationHost`; validation and form-navigation clients (they return values) move here from C1 | in progress, not yet `cargo check`ed: the checkable, text-field, button, select and temporal facade InputTypes follow Blink keyboard handling; select/form outputs and ValidationMessageClient are OutputUnit effects (`8b9c0718`, `4d01ac3f`). (1) Crate edge: `interaction_default` depends on `dom`, `interaction_output` and `fileapi`. (2) NodeDefaultActions in the unit: `interaction_default::default_actions_unit` holds `DefaultActions` (the `NodeDefaultActions` impl, forwarding activation to the installed child), the class dispatch `DefaultEventHandler` and its anchor defaults (from the facade's `page_default_event_handler` / `anchor.rs`, deleted), the Blink Event view `DefaultEvent` (event type names, no compatibility `EventType`), the live-DOM helpers (`ReadNode`, `Attribute`, `HasAttribute`, `IsElement`; the facade's `ownership` re-exports them), and the InputType model, form submission / reset / state, select, validation and temporal-locale code (`input_types`, `form_validation`, `select_control`, `temporal_input_locale`; the facade modules of those names are re-export paths for Page, webapi and the app). The facade dispatcher no longer implements `NodeDefaultActions`; `DispatchNative` builds the unit's `DefaultActions` per dispatch. (3) `InputTypeContext` is a borrow: the nine dispatch closures and the facade members (`PageEditingOwners`, the focus wrapper, `PreparedEditingGeometry`) are gone; the frame's dispatcher is the context's `host: Rc<dyn DefaultActionsHost>` (EventDispatchUnit dispatch edges, Focus, EditingUnit selection / reset, the turn's geometry queries, and the C8b keyboard / TextEvent / middle-click tails). (4) unchecked: one InputType model (step 3 below). `core/html/forms/html_input_element.rs` `HTMLInputElement` is the concrete element (the turn's `InputTypeContext` + node id: checkedness, indeterminate, user-edit, active state, form owner, radio group, focusability, simulated click and the input/change dispatch read and write the live DOM or go through the host) with Blink's PreDispatchEventHandler / PostDispatchEventHandler / DefaultEventHandler (html_input_element.cc:1566-1701); `InputTypeView` is the trait of the view virtuals and `InputType::CreateView` the factory over the DOM's parsed type; `CheckboxInputType`, `RadioInputType`, `BaseButtonInputType` with `SubmitInputType` / `ResetInputType` / `ButtonInputType` / `ImageInputType`, `KeyboardClickableInputTypeView` (also file / color), `TextFieldInputTypeView`, `RangeInputTypeView` and the temporal view are the translated classes over that element. Deleted: the `InputElement` / `InputElementRef` / `ButtonInputElement` port model, `RadioButtonGroupScope` / `RadioInputEnvironment`, the `CheckboxActivationOperations` / `RadioActivationOperations` / `RadioKeyboardOperations` / `KeyboardClickableOperations` ports, the dead `HTMLInputElement` operations struct and its `HTMLInputTypeViewOperations` / `HTMLInputElementOperations` / `HTMLInputEventProjection` / `HTMLInputFormSubmission` ports, and the facade-origin `InputType` trait, `ActivationState`, `CreateInputType` and its Checkable / TextField / Button / Range / Base types; `<button>` defaults are `default_event_handler/button.rs` (HTMLButtonElement), `<select>` defaults `input_types::SelectDefaultEventHandler`. Behaviour now follows Blink where the facade differed: implicit submission (Enter keypress) for every input type whose view does not handle the key, with `CanTriggerImplicitSubmission`; TextEvent "\n" submission excludes paste / drop; radio click is default-handled; checked change events need a connected element (and a checked radio); file / color inputs are keyboard-clickable; image / submit / reset check the disabled state. (5) `FrameDefaultActions` (`DefaultActionState`, the form navigation preparation and LocalFrame's history user activation) and the `FormNavigationPreparation` trait live in the unit; the facade re-exports both. (6) unchecked (D2 (f)): popup and activation behaviour is the unit's `popup_lifecycle::PopupLifecycle` (popover, dialog, CloseWatcher, details toggle, interestfor, menu safe triangle, SetHadUserInteraction). Open: the form-side ports (`FormEntryListOperations`, `FormResetOperations`, `ImplicitSubmissionOperations`, `RequestSubmitOperations`, the reset / form-data / form-state operations in `input_types`), the select ports (`PageSelectOperations` over `select_type` / `html_select_element`, which also reach Layout through the host), `HTMLButtonElement`'s, and the TextFieldInputType / RangeInputType `RangeControl` / text-control value ports; the host's focus edges becoming the FocusUnit owner (C4b); AnchorNavigationHost; FormNavigationPreparation as a frame-lifecycle request (see plan) |
| **C7a** | `ScrollingUnit`, owned by `InteractionEngine`, holds each frame's ProgrammaticScrollAnimators (root and per child frame, dropped when the frame detaches); the root `PageState` and child-runtime registries go | done |
| **C7b** | `ScrollingUnit` (crate `interaction_scrolling`): `ScrollManager`, `MouseWheelEventManager`, `EventHandlerRegistry`, wheel latch owned by the unit; delete `page_scroll_manager`, `page_main_thread_scroll`, wheel-region adapters, Page `PageScrollRuntime` and scroll sinks | in progress (`c8da4310`..`584dc145`, not yet `cargo check`ed): `interaction_scrolling` depends on `dom` and `layout`. `MouseWheelEventManager` reads the DOM for its target (`WheelNodeQueries`, `WheelDOMDispatch`, `WheelDocument::DocumentElement` gone). The frame's ScrollManager assembly (Node / LayoutBox / ScrollableArea over the live LayoutEngine, RootFrameViewport, wheel traversal, user ScrollAnimators) is the package's `core/frame/local_frame_scroll.rs`; `ScrollingUnit` assembles and keeps each frame's `LocalFrameScrollOwners`, and owns the blocking wheel-region resolver and the wheel DOM acknowledgement value. `page_scroll_manager`, `page_main_thread_scroll` and the wheel-region adapters are gone; Page's `PageLogicalScrollLayout`, `PageScrollRuntime`, `PageScrollFrameState` and user ScrollAnimator sink became one `LocalFrameScrollHost` (the LayoutEngine lent per call, plus frame facts) and synchronous `ScrollEffect` outputs (`SetOffset`, `ScrollFinished`, `ProgrammaticScroll`, `RequestAnimationFrame`, `MarkHoverStateDirty`). The C7a ProgrammaticScrollAnimators' sink is the package's `FrameProgrammaticScrollAnimatorSink`, built by `ScrollingUnit::InstallRootAnimators` / `InstallFrameAnimators`: offsets leave as `ScrollEffect::SetOffset` (now carrying its `ScrollType`, kProgrammatic here), frame requests as `ScrollEffect::RequestAnimationFrame`, and ScheduleAnimation's acceptance is the frame's `ProgrammaticScrollFrameHost::CanScheduleAnimation` query (root: BeginFrame source; child: also the animators' document still current); Page's `RootScrollSink` / `ChildScrollSink` are gone. Compositor admission stays the main-thread branch (no scroll-offset keyframe model reaches the main AnimationHost yet). `FrameScrolling` now retains the document's injected input source and widget controls. The scrolling package pairs the native members in `FrameScrollInput`. `EventHandlerRegistry` moved to `interaction_event_handling` (WebAPI R0) |
| **C8a** | The root frame's `Interaction` is reached through the engine's frame registry (`PageState::RootInteraction`); Page's duplicate `popup_source_interaction` slot goes | done |
| **C8b** | `EventHandlingUnit` (new crate `interaction_event_handling`): `MainThreadEventQueue`, `WebFrameWidgetImpl`, `EventHandler` with concrete managers, `DragController`, `AutoscrollController`, engine-owned timers; delete `page_event_handler_*`, `event_handler_managers`, the `Rc<dyn …Port>` members, Page `InteractionHost`, `MouseFrameGeometry`, `FrameInputClient` (f) closed as not pursued: Blink keeps ChromeClient, LocalFrameClient and LocalFrameView as long-lived members of Page / LocalFrame (page.h chrome_client_, local_frame.h client_ / view_), used by timers, autoscroll and script-started dispatch outside any input, and reads their results back synchronously within an input; the long-lived Rc host ports match that shape, so per-turn borrows would diverge from Chromium. | in progress (`ab0100e4`, `3487a68e`, `43f7a008`, `4be35078`, `0c040587`, `18b37793`, `2e9703d2`, `5ef677b7`, `c2a9a819`; `cargo check -p rechrom_app` passes). Done: (1) `event_handling_unit.rs`: `InteractionEngine` owns an `EventHandlingUnit` that keeps each attached frame's `FrameEventHandling` (registered by `AttachFrame`, dropped by `DetachFrame`; `FrameUnits::event_handling` shares the same `Rc`, as `FrameEditing` does): the manager states (`ResidentCursorOwners`: mouse, keyboard, pointer, touch, gesture, selection, drag, autoscroll), pointer binding, mouse frame geometry, widget cursor control and WebFrameWidgetImpl's `WidgetKeyboardState`. (2) `EventHandlerState` is constructed with the frame's owners. (3) Engine-owned timers: one concrete core `EventHandlerTimer` (Blink `HeapTaskRunnerTimer<EventHandler>`), constructed once per frame Document as `EventHandlerTimers` when the embedding binds, over the frame's task runner (`EventHandlerTaskRunner`). (4) `EventHandlerFactory` / `page_event_handler_factory` are gone; `EventHandler::WithState` takes `EventHandlerMembers` in Blink's member order. (5) Concrete Blink nodes and results: EventHandler, its ports, gesture targeting, the located and non-located context menus and `NativeInteraction` take `interaction_hit_testing`'s `NodeRef` (`Rc<Node>`) and `HitTestResult<'static, ()>`; the `R` generic, the `EventHandlerHitResult` and `EventHandlerNode` ports, `PageEventHandlerHitResult`, the node-wrapper registry and the files `page_event_handler_hit_test` / `page_event_handler_node` are gone (the frame's hit test and the Node↔EventTarget resolution `PageEventHandlerNodes` live in `page_event_handler_frame`; node identity compares `DOMIdentity`); the embedding's `NodeGeometry` / `AtomicMoveState` leaves and Page's `PageEventHandlerAtomicMoveState` impl go. (6) EventHandler holds the frame's concrete `ScrollManager` and its scroll slice `EventHandlerScrollRouting` (which owns `MouseWheelEventManager`); the resize-control check of `HandleMousePressEvent` is EventHandler code again; the `EventHandlerScrollPort` / `EventHandlerWheel` ports and `PageEventHandlerScroll`, `PageEventHandlerWheel` and the resize-coordinate adapters are gone. (7) EventHandler is constructed once per frame (`FrameEventHandling::EventHandler`, reused while its timers, ScrollManager, scroll routing and registry are the same) and no longer holds its LocalFrame or dispatcher-bound managers: every entry point takes the input's turn, `EventHandlerTurn<'scope>` (core trait; `BindingRegistry` implements it), which lends each frame's LocalFrame view and its selection, mouse, keyboard, pointer, gesture and gesture-targeting managers bound to that input, by frame identity; the turn is never stored (the located / non-located context menus and gesture targeting carry it in short-lived views; `NativeInteraction`, the widget keyboard, hover recompute, timers and middle-click autoscroll pass it). (8) Manager members (`0c040587`): EventHandler holds `selection_controller_`, `mouse_event_manager_`, `keyboard_event_manager_`, `pointer_event_manager_` (with its touch manager's state), `gesture_manager_` and its gesture-targeting leaves as concrete members in Blink's member order (`EventHandlerManagers`: `FrameSelectionController`, `FrameMouseEventManager`, `FrameKeyboardEventManager`, `FramePointerEventManager`, `FrameGestureManager`, `FrameGestureTargeting`, named by core through `adapter::event_handler_managers`), constructed once per frame by `FrameEventHandling::Managers` over the frame's `ResidentCursorOwners` and kept across EventHandler rebuilds. Each method takes the input's turn and binds the frame's dispatcher, geometry, scroll controls and ScrollManager for that call only (`FrameCallServices`, stack values); failures are kept per member and drained at the input's end (`EventHandlerManagersFinish`). The turn keeps only `Frame`, `Dispatcher` and `Binding` (the facade `PageEventHandlerFrameRegistry`, which gives the members the input's facade dispatcher, modifiers, current key, page activity, cursor visibility and frame domain). The ports `EventHandlerSelection`, `EventHandlerMouse`, `EventHandlerPointer`, `EventHandlerKeyboard`, `EventHandlerGesture`, `gesture::EventHandlerGestureTargeting` and the per-input views `PageEventHandlerInputManagers`, `PageEventHandlerPointer`, `PageEventHandlerKeyboard`, `PageEventHandlerGestureTargeting` (and their unread dispatch-result slots) are gone. (9) Core members (`2e9703d2`): EventHandler's members `FrameSelectionController`, `FrameMouseEventManager`, `FrameKeyboardEventManager`, `FramePointerEventManager`, `FrameGestureManager` and `FrameGestureTargeting` are core types (`core/input/event_handler_managers.rs`, `EventHandlerManagers::new` over the frame's `SelectionControllerState`, `MouseEventManagerState` and `KeyboardEventManagerState`), kept by `FrameEventHandling::Managers`; reads of the retained state (mouse pressed / drag / position, single-click-in-selection, selection over link, handling key event, resizer and rect-based hit results) are answered by the members, and every other call goes through the turn's dispatcher: `LocalFrameEventDispatch<'scope>` is `LocalFrameDOMDispatch` (DispatchEvent, DispatchScopedEvent, DispatchSimulatedClick, Clock) plus `EventHandlerManagerDispatch` (`SelectionControllerDispatch`, `MouseEventManagerDispatch`, `KeyboardEventManagerDispatch`, `PointerEventManagerDispatch`, `GestureManagerDispatch`, `GestureTargetingDispatch`, 77 operations). The facade implements them on the binding's `BoundFrameDispatch` (`page_event_handler_binding/manager_dispatch.rs`: the frame's dispatcher, the input's registry and the frame's `PageEventHandlerOperations`, kept by `FrameEventHandling::Operations` with the per-input failure sinks). `EventHandlerTurn::Binding`, core's re-export of facade member types and `adapter::event_handler_managers` are gone: core names no facade type. (10) Node default edges (`18b37793`): each frame's `DispatchTurn` is lent the input's `EventHandlerTurn` (`SetEventHandlerTurn`, a weak reference set when the binding binds the frame); Node::DefaultEventHandler calls the frame's EventHandler directly (`EventDispatcher::EventHandlerForTurn`): keydown/keypress run `EventHandler::DefaultKeyboardEventHandler` (node.cc:3406-3413) and a middle-button mousedown outside a link runs `EventHandler::StartMiddleClickAutoscroll` over the node's autoscrollable LayoutBox (node.cc:3424-3436), which reaches Page's AutoscrollController through `EventHandlerFrame::StartMiddleClickAutoscroll`. The keyboard and middle-click closures on `DispatchTurn` are gone; the KeyEvent's edit commands are the keyboard operations' pending slot (WebFrameWidgetImpl edit_commands_), consumed once by Editor::HandleKeyboardEvent; the dead `DispatchPageKeyboardEvent` path is deleted. A script or embedding turn lends no EventHandler turn, so its keyboard events run no EventHandler default. (11) Out of the adapter (`b19dcea5`): EventHandler's input binding and frame leaves (`event_handling_unit::{event_handler_binding, event_handler_frame}`, formerly `adapter::page_event_handler_{binding,frame}`), the keyboard operations (`event_handling_unit::keyboard_event_manager`), mouse focus (`event_handling_unit::mouse_focus`) and the operation bodies that ran under `adapter::page_event_dispatcher` (`event_handling_unit::operations::{pointer_input, gesture_input(+event_handler_managers), gesture_mouse_defaults, gesture_selection, mouse_selection, mouse_selection_services, mouse_drag(+editing), mouse_frame_services, event_handler_frame_services, event_handler_pointer}`) are EventHandlingUnit modules; `operations` re-exports the facade dispatcher's items, whose imports and fields are now crate-visible. (12) State operations in their members (`c7c6c383`): MouseEventManager's SetClickCount, InvalidateClick, SetLastKnownMousePosition, ClearDragHeuristicState, ReleaseMousePress, HandleMouseReleaseEventUpdateStates (with the member's SelectionController state), SetMouseDownMayStartAutoscroll and SetLastMousePositionAsUnknown, and GestureManager's Clear, GestureContextMenuDeferred and ResetLongTapContextMenuStates run on the member's retained state; their `*Dispatch` methods are gone (77 → 66 operations). They no longer stop after an earlier failure of the same input, as Blink has no such state. (13) More operations in their members (`5a83d603`, `c00bb737`): `LocalFrameDOMDispatch` gained the Node↔EventTarget resolution (`EventTargetForNode`, `NodeForEventTarget`), `HoverElement`, `HasActiveElement` and the Document's tree relations (`NodeRelations`); `EventHandlerFrame` gained the LocalFrame tree leaves (`NodeFrame`, `ParentLocalFrame`, `OwnerElement`, `ContentFrameForOwner`, `TouchAdjustmentScales`); `FramePointerEventManager` holds the pointer and touch states. Moved: MouseEventManager's SetMousePressNode, MousePressNode, SetMouseDownElement, GetElementUnderMouse, HandleMousePressEventUpdateStates, NodeWillBeRemoved, NodeChildrenWillBeRemoved, HandlePseudoElementRemoval, MarkHoverStateDirty; PointerEventManager's RemoveLastMousePosition, AppendTouchIdForCanceledPointerDown, IsActive, Set/Release/HasPointerCapture, ReleaseMousePointerCapture, ElementRemoved, GetMouseCaptureTarget, IsAnyTouchActive, CurrentTouchDownElement, IsPointerIdActiveOnFrame; GestureManager's GetHitTypeForGestureType; gesture targeting's Now, HoverElement, InnerNodeFrame, NodeFrame, ParentLocalFrame, OwnerElement, ContentFrameForOwner, AdjustmentScales (66 → 36 operations). A node of another Document now resolves to no target silently instead of failing the input (`DetachedTarget`), as Blink's Node is its own EventTarget. (14) PointerEventManager in its member: the turn's dispatcher lends the frame's pointer interfaces for one call (`LocalFrameEventDispatch::PointerFrame` → core `PointerEventManagerFrame`: `PointerEventDOMPort` + `PointerEventEnvironment` + `TouchEventEnvironment` + `PointerMouseManager`, plus the frame's mouse boundary dispatch, its scrollbar/resize-area projection release and the touch-adjustment candidate query); the facade's `PagePointerContext` serves it (failures go to the input's `pointer_errors` sink when the context drops) and `WithPointerManager` builds the same context. `FramePointerEventManager` constructs `PointerEventManager` (and `touch_event_manager_`'s `TouchEventManager`) over its retained `PointerEventManagerState` (pointer_event_factory_, captures, element-under-pointer) and that frame (`PointerEventFeatures::FromRuntimeEnabledFeatures`); `FrameGestureManager` holds the member as `pointer_event_manager_`. Moved: PointerEventManager's Clear, NodeChildrenWillBeRemoved, NodeWillBeRemoved, HandlePseudoElementRemoval, FlushEvents, HandlePointerEvent, SendMouseAndPointerBoundaryEvents, SendEffectivePanActionAtPointer, SendMousePointerEvent, DirectDispatchMousePointerEvent (with GetPointerIdForTouchGesture); MouseEventManager's SetElementUnderMouse, SetElementUnderMouseAndDispatchMouseUp, DispatchContextMenuEvent; GestureManager's GetPointerIdFromWebGestureEvent (the local root's manager for a non-root frame, gesture_manager.cc); gesture targeting's FindBestTouchAdjustmentCandidate (36 → 21 operations). `PointerEventManagerDispatch`, `PagePointerEventManagerOperations` and `operations/event_handler_pointer.rs` are gone. (15) Every member in its core type (`940dbf75`, `85e8953f`): following (14), each member builds its translated manager over its retained state and one frame interface the turn's dispatcher lends for one call (`LocalFrameEventDispatch::{KeyboardFrame, SelectionFrame, MouseFrame, GestureFrame}`): `KeyboardEventManagerFrame` (LocalFrame, ScrollManager, the input key's KeycodeConverter, Node projection, focus dispatch scope, and setting/clearing the KeyEvent's pending edit commands; `FrameKeyboardEventManager` constructs `KeyboardEventManager::WithState` with core's `KeyboardStrings`), `MouseEventManagerFrame` (view, features, the drag transaction ports, DragController::DragEnded, the focus ports and the hit's frame-view scrollbar, and the press/release/drag default interfaces `MouseDefaultFramePorts` over core's `MouseDefaultEvent` hit), `SelectionControllerFrame` (the translated SelectionController, specialized on the frame's selection positions, through `interaction_editing`'s new `SelectionControllerEntry`, plus the Rechrom text-control selection restore after PassMousePressEventToSubframe) and `GestureManagerFrame` (`GestureManagerPorts`: GestureManager's frame, ScrollManager, mouse, pointer and selection interfaces; the gesture hit is core's `FrameGestureHit` over the frame's `GestureHitFrame` resolution, `PageGestureHit` is its alias); GetTargetSubframeForActiveUnboundedElement runs in `FrameGestureTargeting` and records the missing overlay leaf through `LocalFrameEventDispatch::MissingSourceLeaf`. Moved: all 21 remaining operations (SelectionController 4, MouseEventManager 9, KeyboardEventManager 5, GestureManager 2, gesture targeting 1; 21 → 0). `EventHandlerManagerDispatch`, `SelectionControllerDispatch`, `MouseEventManagerDispatch`, `KeyboardEventManagerDispatch`, `GestureManagerDispatch`, `GestureTargetingDispatch`, their `BoundFrameDispatch` impls, `PageSelectionControllerOperations`, `PageMouseEventManagerOperations`, `PageGestureManagerOperations`, `PageKeyboardEventManagerOperations` (now `PageKeyboardEventManagerFrameOwner`, which keeps only the pending edit commands and the failure sink), `CreatePageKeyboardEventManager` and `PageGestureMouseDefaults::Drag` are gone; the facade's per-call `InputCall` implements the selection, mouse and gesture frame interfaces. `event_handling_unit::operations` is `event_handling_unit::frame_interfaces` (only frame-interface implementations remain). Calls whose frame interface fails no longer return a rejected value from an earlier failure of the same input where the member reads only retained state (HandleSvgPanIfNeeded), as in (12). (16) EventHandler's LocalFrame once per frame (`9273074e`, `2ea83e3b`): `EventHandlerFrame` / `EventHandlerHitTest` hold no input state. Their frame-returning leaves take the turn (`LocalFrameRoot`, `NodeFrame`, `ParentLocalFrame`, `OwnerElement`, `ContentFrameForOwner`, `TargetSubframe`, `SubframeForTargetNode`; core EventHandler, gesture, non-located context menu and gesture-targeting call sites pass it), `FrameForIdentity` is `EventHandlerTurn::TryFrame`, and `AnchorTrackerOnMouseMove` / `RecheckMenuSafeTriangle` are `LocalFrameEventDispatch` leaves. Document::PerformMouseEventHitTest (document.cc:5407-5443) and Document::UpdateHoverActiveState's cross-frame walk (document.cc:8957-8975, with EventHandler::NotifyElementActivated) run in core (`EventHandler::PerformMouseEventHitTest`, `UpdateDocumentHoverActiveState`) over the frame dispatcher's own-document leaf (`LocalFrameDOMDispatch::HasFrame`, `UpdateDocumentHoverActiveState`). `FrameEventHandling::LocalFrame` constructs `PageEventHandlerFrame` (with its `PageEventHandlerHitTest`) once per frame Document over `PageEventHandlerFrameOwners` (embedding, Document, targets, resident geometry, scroll controls, EventHandler, the local root's AutoscrollController state, mouse state) and keeps it until one of them changes. Deleted: `PageEventHandlerDocumentState`, `PageEventHandlerChrome`, `PageEventHandlerInput`, `PageEventHandlerFrameServices`, the `PageEventHandlerFrameChrome` / `PageEventHandlerFrameInput` / `PageEventHandlerHoverState` traits, the registry's `NodeForTarget` / `EventTarget` / `OwnerElementForFrame`, `frame_interfaces/event_handler_frame_services.rs` (the ChromeClient / cursor client traits are `event_handler_frame`'s), the dead native packet entry points `DispatchNativePointerPacket`, `DispatchNativeMousePointerPacket`, `DispatchNativeLastScrollbarMouseUp`, `DispatchNativeGesturePacket`, `MousePressFacts` and the unused mouse-frame leaves. (17) Duplicates out of the frame interfaces (`b4721c78`, `1bc58613`): SelectionController's touch / AdjustSelectionReset context menus run the frame's `EventHandler::ShowNonLocatedContextMenu` with the input's turn (`EventDispatcher::EventHandlerForTurn`, selection_controller.cc:1218-1224,1260-1263); `PageMouseSelectionServicesOwner` is only its placement source (`NonLocatedContextMenuSource` over Nodes, shared with the keyboard menu), and its own `NonLocatedEventHandler`, hover copy and `SendGestureContextMenuEvent` are gone. GestureManager's `SendContextMenuEvent` is `EventHandler::SendContextMenuEvent` (core PerformMouseEventHitTest and `UpdateDocumentHoverActiveState`); the gesture `Context`'s located-menu source, hover copy and its unused `GestureTargetQuery` / `GestureTargetingQuery` impls go, with `GestureTargetState`'s parallel deferred-tap timer state (`GestureTimerTask`, `RunGestureTimerTask`, `InteractionMutation::GestureTimer`, the Page `Gesture` task and `GestureTimerServices::{Start,Stop}ActiveInterval`; EventHandler's active-interval timer is the core one). The gesture `Context`'s `IsLocalRoot` / `LocalRootGestureManager` read the turn's LocalFrame (no longer always-root). MouseEventManager's hover recompute reads IsLocalRoot and re-enters `HandleMouseMoveEvent` through the turn (mouse_event_manager.cc:376-440); `MouseFrameViewPort::{IsLocalRoot, HandleSyntheticMouseMove}` and the registry's `FrameForIdentity` (folded into `EventHandlerTurn::TryFrame`) are gone. HandleMouseFocus's Element leaves are `DocumentFocus` queries in `interaction_focus` (`core/dom/element_mouse_focus.rs`: IsMouseFocusable, IsFocusedElementInDocument, IsShadowHostWithDelegatesFocus, flat-tree parent, IsScrollControlPseudoElement, IsDescendantOf the focused element, GetFocusableArea through the translated `focus_delegate`, split into `FocusDelegateTree` + `FocusDelegateEnvironment`) and IsNodeFullyContained is `interaction_editing`'s `editing_utilities`; `mouse_focus` keeps only EventTarget to node resolution (its layout projection, state copy and shadow-tree walk are gone). (18) Gesture hit tests, selection and focus leaves through their owners (`5ef677b7`, `c2a9a819`): the gesture `Context` hit-tests through the frame's EventHandler (`HitTestResultAtLocation` is `EventHandler::HitTestResultAtLocation` with the input's turn, gesture_manager.cc:488-489, including the root-frame retargeting; `HitTestResultInFrame` is the frame's `EventHandlerHitTest::HitTestResultInFrame`, gesture_manager.cc:278,348,437), not `PagePointerGeometry`; a gesture result's node of another Document resolves to no target silently (as `EventTargetForNode`) instead of failing the input (`LocalFrameRouting`). The missing GestureManager leaves are filled: `IsOverSharedHighlight` is AnnotationAgentImpl::IsOverAnnotation over the frame's selection geometry (`AnnotationAtHit`), `IsInsideFocusableElementOrARIAWidget` is AXObjectCache's walk as a `DocumentFocus` query (`interaction_focus` `core/accessibility/ax_object_cache.rs`, ax_object_cache.cc:66-141), and `ShowUnhandledTapUI` is the desktop no-op (the UnhandledTapNotifier is bound only under BUILDFLAG(ENABLE_UNHANDLED_TAP)); none of them faults any more. GestureManager's `selection_controller_` is the frame's SelectionController member (`FrameGestureManager` holds it; core `GestureSelectionMember`): the repeated tap-down press, long-press and two-finger-tap run the translated SelectionController through `SelectionControllerEntry::{HandleMousePressEvent, HandleGestureLongPress, HandleGestureTwoFingerTap}`, so long-press reads the controller's visible current selection and two-finger-tap ends typing, as Blink. The separate port (`SelectionPorts`, `PageGestureSelection`'s own `GestureSelectionController`, `InitializeSelectionState` and gesture entry points, `GestureManagerPorts::selection`, `PageGestureMouseDefaults::SelectionPress`) is gone; what remains of `gesture_selection` is the frame's selection position specialization, `frame_interfaces::selection_positions` (`PageSelectionPositions`, `FrameSelectionPosition`, `FrameFlatSelection`, `ContainsPoint`). The focus-delegate lookups read one Document-backed `FocusDelegateTree` (`DocumentFocus::FocusDelegates`, borrowing the Document per query); `FocusDelegateEnvironment` is no longer its supertrait and `SetFocusForDialog(Legacy)` take both, so `PopupLifecycle`'s own `FocusDelegateTree` copy is deleted. The pointer frame interface's Node relations are the dispatcher's `NodeRelations` and touch adjustment's `IsMouseFocusable` is `DocumentFocus::IsMouseFocusable` (its `FocusGeometry` projection is gone). (19) Core managers read the frame Document (`12787517`, `44bf74b7`): `LocalFrameDOMDispatch::GetDocument` lends the frame's live Document with its Nodes' EventTargets (`DomEventTargets`, which gains Blink's Node reads: `ReadNode`, `RelatedNode`, `ReadDocument`, `IsElement`, `IsTextNode`, `IsPseudoElement`, `ParentNode`, `FlatTreeParent`, `ParentOrShadowHostElement`, `IsShadowIncludingInclusiveAncestorOf`). GestureManager holds `document_` (frame_->GetDocument(), gesture_manager.cc:225-227,373,449-452,680-681): `DomTreeVersion`, `StyleVersion`, the click target's DynamicTo<Element>, `IsTextNode` and `IsContentEditable` leave `GestureFrame`. TouchEventManager reads its Node facts on the Document (touch_event_manager.cc:502-533,678-697); the six `TouchEventEnvironment` leaves (IsTextNode, FlatTreeParent, IsElement, IsPseudoElement, ParentOrShadowHostElement, IsShadowIncludingInclusiveAncestorOf) are gone. `KeyboardDocument`, `KeyboardNode` and `KeyboardAccessKeyElement` are concrete core types over the Document (access key, design mode, editability, text-control state, role, caps-lock guard, had-keyboard-event), with only `KeyboardDocumentServices` (dispatch, focus, access-key action, focus-visible effects, composition, caps lock) and `KeyboardScrollNodes` as frame ports; `PageKeyboardDocument`, `PageKeyboardNode`, `PageKeyboardAccessKeyElement`, `PageKeyboardDocumentServices`, `PageKeyboardScrollNodes` and `KeyboardEventManagerFrame::KeyboardNode` are deleted (the press node resolves through `EventTargetForNode`). MouseEventManager's SVG zoom-and-pan (IsSVGDocument && ZoomAndPanEnabled, StartPan, UpdatePan, mouse_event_manager.cc:684-748,1256-1263) reads the Document; `MouseFrameViewPort::{IsSvgDocumentWithZoomAndPan, StartSvgPan, UpdateSvgPan}`, `MousePressDefaultPort::{IsSvgDocumentWithZoomAndPan, StartSvgPan}` and their three facade copies (`mouse_view`, `gesture_mouse_defaults`, `mouse_frame_services`) are gone; the pan no longer skips when an earlier leaf of the same input failed. `PageMouseFocus` reads the Document (node ids, targets, IsTextControl, selection containment) instead of the EventTarget resolver and the facade `IsTextField`. The removal notifications' Node relations are the Document's (`MouseRemovalNodeRelations for DomEventTargets`); `LocalFrameDOMDispatch::NodeRelations`, the dispatcher's relation impl and `WithNodeRelations` are gone (a Document node now counts as a shadow-including ancestor, as Blink). (20) Frame selection, focus owners and gesture frame leaves in core (`fb78eaf6`, `54d11e59`): `LocalFrameDOMDispatch` gains `Selection` (LocalFrame::Selection(), the frame's `PageFrameSelection`) and `GetDocumentFocus` (the Document's `interaction_focus` owner). MouseEventManager::TryStartDrag reads `PageFrameSelection::IsInPasswordField` (editing_utilities.cc:1711-1716, mouse_event_manager.cc:1062-1071) through `MouseDragTransactionPorts::frame_selection`; `SelectionStartsInPasswordField` leaves `MouseDragSelectionPort` and `MouseSelectionPort`. The drag target's UA-shadow walk runs in core `EventHandlerDragState` (`DragTargetPort::{GetDocument, HitTestInnerElement}` replace `TargetAt`). The drop caret is `interaction_editing`'s concrete `DragCaret` (`core/editing/drag_caret.rs`: placement, IsConnected, IsContentRichlyEditable, the drop TextEvent target, the drop selection, NodeWillBeRemoved), held by DragController as `Rc<DragCaret>`; `DragCaretPosition`, the facade `DropCaret`, its downcasts, `DragTargetContext::SetSelectionToDragCaret` (now `DragTargetContext::Selection`) and the facade `DragCaretNodeWillBeRemoved` are gone. DragController owns CanDragImage and PrepareDataTransferForImageDrag (drag_controller.cc:975-992,1033-1050) over the `DragSourceContext::{GetDocument, Selection, ImageURLAt, CachedImage, DeclareAndWriteDragImage}` leaves (replacing `CanDragImage`, `WriteImage`), and `PageFrameSelection` owns SelectEnclosingAnchorIfContentEditable (drag_controller.cc:1175-1188) and `SelectNode`. SelectionController's text-control and URL-descendant position walks are `editing_utilities::{EnclosingTextControlInnerEditorValueIsEmpty, IsFlatTreeDescendantOf}`. `PageMouseFocus` is core `FrameMouseFocus` (`core/input/mouse_focus.rs`, with `MouseFocusScrollbarHit`) over `interaction_editing`'s editing owners; the facade `mouse_focus` module is deleted. GestureManager's frame_ is core's `GestureLocalFrame` per member call: ActiveElementExists, HasPage, IsLocalRoot, LocalRootGestureManager, HitTestResultInFrame, HitTestResultAtLocation, SendContextMenuEvent(InAllowedScope), DidDispatchMouseDown, IsInsideFocusableElementOrARIAWidget, Features and ShowUnhandledTapUI read the turn, the Document and its focus owner; the facade `Context` implements only `GestureFrameHost`. A gesture tap's DidDispatchMouseDown now reaches the frame's ChromeClient (gesture_manager.cc:334-339) instead of the never-set gesture autofill/record-replay observers (removed). (21) LocalFrameView, Page and selection geometry reachable from core (`78391e87`, `3c94e302`, `cd23f903`): `LocalFrameEventDispatch` lends `View()` (LocalFrame::View(): ConvertFromRootFrame, UpdateAllLifecyclePhasesExceptPaint, ScrollableAreas, GetTapFriendlinessChecker) and `GetPage()` (Settings, FocusController::IsActive, ChromeClient::IsCursorVisible, pointer lock, the current modifiers, VisualViewport's ViewportToRootFrame / RootFrameToViewport) as `core/frame/local_frame_view.rs` interfaces, answered by the facade's `PageLocalFrameView` / `PageLocalFramePage` over the frame's resident geometry and the embedding's `LocalFrameViewOwners` (scrollable areas, gesture Settings, TapFriendlinessChecker; `SetFrameViewScrollableAreas` replaces `SetGestureTimerServices`, `SetTapFriendlinessChecker` the unused `SetGestureObservers`). MouseEventManager's view leaves are core `FrameMouseView` and its features `RuntimeMouseFeatures`; `MouseEventManagerFrame::{View, Features}` and the facade `mouse_view` are gone. GestureManager's Settings, HasView, ConvertFromRootFrame, the root and inner-node-frame lifecycle updates (now the LocalFrameRoot's and the inner node's frame views, gesture_manager.cc:270-273,343-344,432-436, not always this frame's), ViewForNode (the node Document's domWindow, gesture_manager.cc:137-138, without the view gate), HasLayoutObject (the Node's live LayoutObject), RegisterTapEvent, ScrollableAreas, RootFrameToViewport and IsOverSharedHighlight (`SelectionControllerFrame::AnnotationAtHit`) are core `GestureLocalFrame` reads; `GestureFrameHost` keeps only the pointer-stream DispatchEvent, NotifyUserActivation, CommonAncestorForClick and ClientCoordinates, and `GestureTimerServices`, `GestureNodeObserver`, `GestureObservers`, `GestureTargetState` are gone. `interaction_editing_core` retains document-bound `FrameSelectionPosition` anchors. `selection_geometry` owns `ContainsPoint`. The shared `pointer_selection_frame` package binds `FrameFlatSelection`, `FrameSelectionPositions`, `FrameMouseSelection` and `SelectionControllerServices` over the frame's `EditingEventDispatch`, `DocumentFocus`, SelectionControllerState and a `SelectionFrameView` (Settings, view conversion, resident hit test; the facade's `PageSelectionFrameView`); the facade `selection_positions`, `mouse_selection`, `gesture_targeting_binding` (the gesture-targeting sink is the frame's `InputErrors`) and the empty `event_handler_frame_services` are deleted (`frame_interfaces` 5.6k → 4.1k lines). Missing view/Page owners in core fail the input through `MissingSourceLeaf`. (22) Gesture pointer-stream leaves, the frame's resident layout view and the gesture mouse defaults in core (`d2b8bc97`, `bc9ff724`, `90c91b0c`): GestureManager's frame_ `DispatchEvent` (EventTarget::DispatchEvent's trusted dispatch through the frame's dispatcher), `NotifyUserActivation` (the frame's pointer user activation, `LocalFrameEventDispatch::PointerFrame`), `CommonAncestorForClick` (the flat-tree common ancestor on the frame Document) and `ClientCoordinates` (MouseEvent client coordinates over the new `LocalFrameEventDispatch::MouseCoordinateContext`) are core `GestureLocalFrame` reads; `GestureFrameHost` and `GestureManagerPorts::frame` are gone. `LocalFrameView` gains `WithLayoutOutput` (the frame's resident LayoutView as a borrowed `layout::output::LayoutOutput` for one call, as `editing_position_context` reads it) and `ConvertToRootFrame`; `LayoutOutput` gains `MouseCoordinateLayout` and `AbsoluteBoundingBoxIncludingDescendants`. The drag source's LayoutObject reads (DraggableNode's LayoutObject chain, CanDragImage's `CachedImage`, the DHTML drag image's bounding box) are core `mouse_drag_layout` over that view, and `MouseFrameGeometry::{DragLayout, DragBoundingBox}` become `WithLayoutOutput`. DragController owns SelectTextInsteadOfDrag and IsLiveHTMLAnchor over the source Document (`DraggableNodeContext::{IsElement, SelectTextInsteadOfDrag, IsLiveHTMLAnchor}` and `DragSourceContext::IsLiveHTMLAnchor` become `DraggableNodeContext::{GetDocument, CanStartSelection}`). GestureManager's mouse_event_manager_ is core `GestureMouseMember`: the frame EventHandler's MouseEventManager member with the input's turn (SetMouseDownElement, SetClickCount, ClearDragHeuristicState, HandleMouseFocus with the window's touch capabilities, HandleMousePressEvent / HandleMouseReleaseEvent over the frame's default interfaces) and the Page FocusController's FocusDocumentView (`LocalFramePage::FocusDocumentView`); the facade's `GestureMouseFrame` keeps only the compatibility mouse dispatch with its pointer click targets and the touch drag. HandleMousePressEvent's ResetDragSource and FocusDocumentView are core `MousePressFrame` leaves (the frame's drag transaction ports and the Page FocusController), leaving `MousePressDefaultPort`. Deleted: `frame_interfaces/mouse_frame_services.rs`, `PageGestureMouseDefaults::{Press, Release}`, `EventDispatcher::HandleNativeMouseFocus` (`frame_interfaces` 4.1k → 3.8k lines). Behaviour: the gesture DOM event dispatch no longer short-circuits after an earlier failure of the same pointer context nor fails the input for a target of another Document (it dispatches nothing, as `LocalFrameDOMDispatch::DispatchEvent`); the gesture tap's compatibility press/release/focus fail through the frame's shared input failure sink (and are skipped once the input has failed) instead of the gesture pointer context; ResetDragSource now runs over the drag transaction (it needs the frame's resident geometry). (23) The Page's DragController and AutoscrollController, drag source and drop leaves in DragController (`953f34c7`, `28309017`, `50f2d875`): left (d) for those two: the EventHandlingUnit constructs them once per Page (page.h `drag_controller_`, `autoscroll_controller_`) as `event_handling_unit::PageInputControllers` (with the embedding's AutoscrollController host, `autoscroll_services`) and hands them to each frame it attaches (`FrameEventHandling::{DragController, AutoscrollServices}`, `Interaction::PageInputControllers` for the embedding); `ResidentCursorOwners::{drag, autoscroll, autoscroll_services}` are gone. Core reaches them through the turn (`LocalFramePage::{GetDragController, GetAutoscrollController}`), and MouseEventManager::DragSourceEndedAt ends the Page's drag there (`MouseEventManagerFrame::DragEnded` is gone). A core ChromeClient (`interaction_default::core::page::chrome_client`: StartDragging, DeviceScaleFactor, NodeImage, DragImageForSelection, DragImageForImage, DragImageForLink) is the Page edge for the system drag and drag images, lent by `LocalFramePage::GetChromeClient` and the facade's `page_chrome_client::PageChromeClient` over the embedding's frame owner. DragController's PopulateDragDataTransfer and StartDrag hit-test the origin once through the source frame (`DragSourceContext::HitTestResultAtLocation`) and run the source containment, link/image URLs, WriteURL and DeclareAndWriteDragImage with CreateMarkup, WriteSelection, the drag overlay and StartDragging themselves; ConcludeEditDrag's DeleteSelectionAfterDraggingWithEvents / ReplaceSelectionAfterDraggingWithEvents run in DragController over the drop frame's `EditingEventDispatch` (`DragTargetContext::EditingDispatch`) into interaction_editing's DeleteSelectionCommand / ReplaceSelectionCommand (`DeleteDraggedSelection`, `ApplyDragReplacement`, `BeginDragCommandGroup`). Deleted from the facade: `PageMouseDrag`'s SourceContainsHitAt, LinkURLAt, ImageURLAt, WriteURL, WriteSelection, DeclareAndWriteDragImage, DetermineDragOverlay, DataTransferImageOverlay, SerializeDragData, StartSystemDrag and `PageDragTarget`'s BeginDragAndDropCommandGroup, DeleteSelectionAfterDraggingWithEvents, ReplaceSelectionAfterDraggingWithEvents (`mouse_drag` 921 → 684 lines, `mouse_drag/editing` 508 → 413). Behaviour: child frames share the Page's drag state and autoscroll (a middle-click or selection autoscroll is one Page controller); DragController is destroyed only with the Document of the frame whose drag source state it holds (ExecutionContextLifecycleObserver), not with every frame's Document bind; the Page's AutoscrollController animates only in the frame of its autoscrolling layout (`PageMouseAutoscroll::NeedsAnimationInFrame`); Populate/Start hit-test the origin once instead of once per leaf; drag image and serialization failures fail the input as named source leaves; the insertFromDrop beforeinput dispatches through the frame's editing dispatch rather than the pointer context. (24) The Page's AutoscrollController stops where Blink's does: EventHandler::Clear (event_handler.cc:327-347) no longer stops it (`ClearEventHandler` keeps only the DragController's ContextDestroyed); LayoutObject::WillBeDestroyed's `StopAutoscrollIfNeeded` (layout_object.cc:4086-4091, autoscroll_controller.cc:152-173) is core `AutoscrollEngine::StopAutoscrollIfNeeded` over the stop services, and `LayoutTreeOfFrameWillBeDestroyed(frame identity)` runs it for each LayoutObject the controller holds (pressed, horizontal, vertical, autoscroll) in the frame whose Document detaches its layout tree, through `PageMouseAutoscroll::LayoutTreeOfFrameWillBeDestroyed`; the embedding calls it before the child frame's commit/removal layout detach (`LocalFrameDomain::LayoutTreeOfFrameWillBeDestroyed`, replacing the middle-click-only `StopMiddleClickAutoscrollForFrame` and `MiddleClickAutoscrollUsesFrame`) and before the root Document's (`PageState::ShutdownDocumentEngines`), with the frame identity the frame's `PageAutoscrollLayout`s report. Behaviour: an iframe binding a new Document no longer stops another frame's selection, drag or middle-click autoscroll; a middle-click autoscroll whose boxes go with a frame ends with AutoscrollEnd only (no cursor-override reset), as StopAutoscrollIfNeeded. (25) The widget's drag entries through a turn, drop and selection leaves in their owners (`68d3c797`, `9d39db12`, `e3cb746b`, `b3b815bf`, `b284b0d9`, `37829849`): WebFrameWidgetImpl's drag target actions and DragSourceEndedAt (web_frame_widget_impl.cc:650-791,1499-1525) bind one EventHandler turn over the local root (`event_handler_binding::{RunPageDragTarget, RunPageDragSourceEndedAt}`, `Interaction::{HandleTargetDrag, DragSourceEndedAt}` in `page_interaction`): core `web_frame_widget_impl::DragTarget` runs the Page's DragController over the frame's new `LocalFrameEventDispatch::DragTargetFrame` (`DragTargetFrame::WithDragTarget`), and `web_frame_widget_impl::DragSourceEndedAt` runs core `EventHandler::DragSourceEndedAt` (event_handler.cc:2477-2493: the release hit test, the target subframe's routing, GestureManager::HandleTouchDragEnd) and then DragSourceSystemDragEnded's DragController::DragEnded (moved out of the MouseEventManager member, mouse_event_manager.cc:1184-1198); the facade `TargetDrag` / `EndDrag` go. DragController owns DocumentFragmentFromDragData (drag_controller.cc:175-218), DispatchTextInputEventFor (577-597), the edit target under the drop (603-660,785-805: the file input through UA shadow hosts, IsEditable, the drag caret), its selection facts, the root editable element (669-672), UpdateDragStateAfterEditDragIfNeeded (762-767, event_handler.cc:2495-2502) and IsEditable(Document) (543) over the drop frame's `EditingEventDispatch`; `DragTargetContext` loses DocumentIsEditable, EditTarget, SelectionFacts, DispatchDropTextInput, CreateDropFragment, RootEditableElement and UpdateDragStateAfterEdit and gains only UpdateAllLifecyclePhasesExceptPaint, HitTestInnerNodeAt, SelectionContains and GetTextSettings (`mouse_drag` 684 → 616 lines, `mouse_drag/editing` 413 → 157). EventHandler::ShowNonLocatedContextMenu (event_handler.cc:2226-2382) reads its placement source in core (`FrameNonLocatedContextMenuSource`: FrameSelection facts, the focused element, `LocalFrameView::{ConvertToRootFrame, ConvertRectFromRootFrame, ConvertPointToRootFrame}`, `LocalFramePage::{ContextMenuCoordinates, GetTextSettings, GetSettings}`), so the keyboard menu and SelectionController's touch / AdjustSelectionReset menus call it directly; `NativeContextMenuFrameCoordinates` is core `core/frame/context_menu_coordinates` (re-exported as `event_handling_unit::nonlocated_context_menu_coordinates`). FrameMouseSelection owns the Document's marker owner, MarkSelectionEndpointsForRepaint (selection_controller.cc:145-160), the potential suggestion tap (selection_controller.cc:554, text_suggestion_controller.cc:215-260) and IsFocusedOrMainFrame, and `EditingEventDispatch::CreatePasteTextFragment` is a provided interaction_editing method (clipboard_commands.cc:547-553); `SelectionControllerServices` keeps Settings, ShowContextMenu and ExecutePasteGlobalSelection. Deleted: `frame_interfaces/gesture_input/event_handler_managers/context_menu.rs` (`FrameManagerState::ShowKeyboardContextMenu`), the selection services' `NonLocatedContextMenuSource` impl, menu-selection cache, node resolution and failure sink, and the facade `EventDispatcher::CreatePasteTextFragment` (`mouse_selection_services` 497 → 156 lines). Behaviour: the system drag's completion now hit-tests (kRelease) and routes to the subframe under the point, and ends a touch drag, as Blink; drag target and drag end failures fail the turn (DragSourceEndedAt returns them instead of parking them on the frame's pointer error); a non-located context menu's leaf failures fail the input at its end instead of returning from the menu call. (26) LayoutObject::WillBeDestroyed's autoscroll stop per object (6fd853ac): Layout calls `page->GetAutoscrollController().StopAutoscrollIfNeeded(this)` (layout_object.cc:4086-4091) for every LayoutObject it destroys (DOM removal detach, reattach, Document shutdown, anonymous children), through the small `layout::scroll::LayoutAutoscrollController` interface the embedding installs on each frame's LayoutEngine (`ScrollMutation::SetAutoscrollController`, bound on the LayoutView); `PageMouseAutoscroll` implements it over core `AutoscrollEngine::StopAutoscrollIfNeeded(layout_object identity)`. `LayoutTreeOfFrameWillBeDestroyed` (core, facade and the embedding's root/child calls) is deleted; the autoscroll layout's `FrameIdentity` / `IsAttachedOutermostMainFrame` read the frame owner, not Layout or the Document, since they run inside the destroying mutation. Behaviour: a removed or reattached element's box stops a selection, drag or middle-click autoscroll it drives (before: only a whole Document's teardown did); a root-frame Document shutdown notifies AutoscrollSelectionActive(false) for a held selection autoscroll. (27) The drag frame leaves in core (3344dbb7): core `mouse_drag_frame` `FrameMouseDrag` (MouseEventManager's drag transaction: the frame EventHandler's HitTestResultAtLocation, its PointerEventManager member's HandlePointerInterruption, the DragEvent dispatch, view conversions, DragController, ChromeClient) and `FrameDragTarget` (the drop target: HasDocumentAt, drop user activation, file-input drop state and files, load drops, EventHandler's drop state, which EventHandler now holds as `DragState`, and its ScrollManager for ClearDragState) replace the facade `PageMouseDrag` / `PageDragTarget`; `LocalFrameEventDispatch` gains ExecutionContextIdentity, FrameSelectionContains, CanStartSelection, HasContentLayoutObject, NotifyUserActivation, AcceptsLoadDrops, LoadDroppedURL, SetCanReceiveDroppedFiles, FileInput (the facade `default_actions_unit::file_selection::FileSelection` host with EnumerateDroppedDirectory), EditingDispatch, UpdateDragAndDropAutoscroll and StopNodeAutoscroll, and `LocalFrameView` gains FrameToViewport. MouseEventManager's HandleDrag is an argument of HandleMouseDraggedEventWithDefaultPorts instead of a `MouseDraggedDefaultPort` leaf, and GestureManager's HandleDragDropIfPossible runs the MouseEventManager member (`GestureMouseFrame::HandleDragDropIfPossible` is gone). Deleted: `frame_interfaces/mouse_drag.rs`, `frame_interfaces/mouse_drag/editing.rs`, `MouseEventManagerFrame::WithDragPorts`, `DragTargetFrame` and `LocalFrameEventDispatch::DragTargetFrame`. Behaviour: drag hit tests go through EventHandler::HitTestResultAtLocation (root-frame retargeting and lifecycle update, a node of another Document is no target); drop-target hit tests convert the event from the root frame; drag leaf failures fail the input through the frame's sink instead of the pointer context; a drag event to a detached target no longer fails the input. (28) The frame interfaces in core (`4bf72011`, `916c8a5f`): PointerEventManager's and TouchEventManager's frame_ (the facade `PagePointerContext`) is core `pointer_event_manager_frame::FramePointerFrame`, constructed by the PointerEventManager member (`FramePointerEventManager::WithFrame`, which now holds mouse_event_manager_'s state) over the turn's dispatcher, its LocalFrameView and Page; its PagePointerGeometry reads are `LocalFrameView` leaves (HitTest, HitTestAdjustmentRect, BestTouchAdjustment, HitTestNode, EffectiveTouchAction, ChildrenOrSiblingsAffectedByActiveOrHover, GetHitTestRectForAdjustment, LayoutViewportScrollOffset, LayoutZoomFactor, ScrollControls = core `FrameScrollControls`, implemented by `PagePointerScrollControlOwners`), the scale factors `LocalFramePage::{DeviceScaleFactor, PageScaleFactor}`, and the EventHandlerRegistry, listener, boundary DOM, mouse dispatch (core `MouseFrameDispatch`), popup light dismiss / interest-for and widget unbuffered/touch/pan-action effects `LocalFrameEventDispatch` leaves; `PointerAdjustmentDOMFacts` is core `touch_adjustment`'s. GestureManager's pointer_event_manager_, its compatibility mouse dispatch (`GestureMouseMember` over the pointer frame) and its HitTestResult resolution (`FrameGestureHitResolver`) are built in core; the tap's click result is the click dispatch's own (`PointerMouseManager::DispatchMouseClickIfNeeded` returns it, as GestureManager::HandleGestureTap reads DispatchMouseEvent's result). SelectionController (interaction_editing's `FrameMouseSelection`), MouseEventManager's press/release/drag default interfaces and the Page AutoscrollController's selection frame and stop services run in core `mouse_selection_frame` (`FrameSelectionView` over LocalFrameView/LocalFramePage, Settings `LocalFramePage::GetMouseSelectionSettings`, context menus the frame EventHandler's ShowNonLocatedContextMenu, middle-click paste `interaction_editing` ClipboardCommands::ExecutePasteGlobalSelection, `LocalFrameView::AutoscrollLayoutForNode`, `LocalFramePage::{GetAutoscrollHost, ScheduleAnimation}`); HandleMouseFocus reads the hit's frame-view Scrollbar in core over the `LocalFrameEventDispatch::MouseFocus` host method; the drag-and-drop autoscroll update is core's, and the Page's autoscroll animation is a turn entry (`event_handler_binding::RunPageAutoscrollAnimation`, `Interaction::AnimateSelectionAutoscroll`). Deleted: `event_handling_unit::frame_interfaces` (`pointer_input`, `gesture_input{,/event_handler_managers}`, `gesture_mouse_defaults`, `mouse_selection_services`), `LocalFrameEventDispatch::{PointerFrame, SelectionFrame, MouseFrame, GestureFrame, UpdateDragAndDropAutoscroll}`, `PointerEventManagerFrame`, `SelectionControllerFrame`, `MouseEventManagerFrame`, `GestureManagerFrame`, `GestureManagerPorts`, `GestureMouseFrame`, the facade `InputCall`, `PageGestureHitFrame`, `PageGestureMouseDefaults`, `PageMouseSelectionServicesOwner`, `PageSelectionFrameView` (the browser's geometry-only FrameSelection::Contains view is `hit_testing_unit::pointer_hit_test::PointerGeometrySelectionView`), the facade `PointerNodeEventContexts`, the dead `FrameInteraction::DispatchLocalFrameMouseBoundary` / `CompleteInput` and `pointer_input_error`; the failure sinks are `event_handling_unit::{input_errors, event_handler_operations}`. Behaviour: pointer, gesture, selection and mouse-default calls no longer short-circuit after an earlier failure of the same input (the input still fails at its end); a pointer or touch event to a target of no Node dispatches nothing instead of failing the input; a pointer call without a LocalFrameView is skipped and fails the input as a missing leaf; MouseEventManager's SetElementUnderMouse / mouseup / contextmenu dispatch no longer need the pointer frame; HandleMouseFocus' detached scrollbar owner fails as a missing leaf. Left, in order: (a) done in (28): the frame-interface leaf bodies are core's; what stays facade are the dispatcher's own leaves in `event_handler_binding::manager_dispatch` (`BoundFrameDispatch`, `PageLocalFrameView`, `PageLocalFramePage` over `PagePointerGeometry`, `MouseFrameGeometry`, the listener interest and popup lifecycle) and the `MouseFocus` host method (the facade's FocusController navigation owner); (b) done in (16): `BindingRegistry::Bind` still binds each frame's dispatcher, NativeInteraction and completion per input, and `PageEventHandlerFrameRegistry` stays as the frame interfaces' input services (dispatcher, modifiers, key, page activity, cursor visibility, frame domain); `EventHandler`'s `EventHandlerRegistry` member stays an empty identity trait over `PageDispatchState`; Blink's registry (`EventHandlerRegistryTargets`, the counted per-class target sets) is `interaction_event_handling`'s `core/frame/event_handler_registry.rs`, which `webapi`'s listener registration calls; (c) done: Node::DefaultEventHandler runs EventHandler::DefaultTextInputEventHandler -> Editor::HandleTextEvent for every TextEvent (node.cc:3432-3437; `PageEventDispatcher::TextEventDefaultHandler` opens a `PageEventHandlerTextInput` for the call, and its first failure unwinds as the turn's `InteractionError::SourceInput`); the `DispatchTurn` slot (`SetTextInputDefaultHandler`, `WithDefaultHandling`) is gone. The initiators leave insertion where Blink does: paste (`PastePlainText`, `PasteFromClipboard`) only dispatches its TextEvent (clipboard_commands.cc:486-510); Editor::InsertText and the composition cancel dispatch a keyboard / composition TextEvent at EventTargetNodeForDocument (editor.cc:486-489, input_method_controller.cc:494-499); the key-binding InsertTab / InsertBacktab / InsertNewline / InsertLineBreak return the TextEvent's handled state (insert_commands.cc:88-95,160-189,218-225; a DOM InsertLineBreak runs TypingCommand directly); a text-control composition confirm dispatches typing_command.cc:100-118's IncrementalInsertion TextEvent at the focused element instead of a composition TextEvent; drop and incremental insertion keep inserting from DragController / TypingCommand (editor.cc:145-154). A key binding passes its triggering event directly to the command. Nested Document commands start without a key. (d) done: `DragController` and `AutoscrollController` in (23); `MainThreadEventQueue` (`frame_aligned_input_queue::FrameAlignedInputQueue`) is the EventHandlingUnit's constructed per-widget object (WidgetInputHandlerManager `input_event_queue_`, widget_input_handler_manager.cc:307-312): `EventHandlingUnit::new(input_clock)` (`InteractionEngine::ForWidget`) constructs it for the widget's first Document, a committed replacement Document's unit keeps it (`ForWidgetOf`, `InteractionEngine::ForNextDocument`), and the Page routes admission, dispatch, gesture timeouts, unbuffered requests and the acknowledgement poster through `EventHandling().MainThreadEventQueue()`; `PageBeginFrame::inputs` and the domain's `document_input_queue` are gone and the queue's admission methods take `&self`; (e) done: crate `interaction_event_handling` holds core/input, core/frame and core/events (re-exported as `interaction::core`) and the unit files that name no facade type (`source_input_managers`, `mouse_autoscroll`, `keycodes`; re-exported under `interaction::event_handling_unit`); core already named no facade item (its facade edges are the frame interfaces it declares and the facade implements: `LocalFrameEventDispatch`, `LocalFrameDOMDispatch`, `LocalFrameView`, `LocalFramePage`, `VisualViewport`, `EventHandlerFrame`, `EventHandlerHitTest`, `EventHandlerTurn`, the Mouse/Pointer dispatch ports, `FrameScrollControls`, `EventHandlerScrollbar`, the Keyboard* frame traits), so no trait was added; the facade impls that became orphans moved with their types (`CursorEventHandlerState for EventHandlerCursorState`, `CursorBitmap for image_resource::ImmutableImageBitmap` into `event_handler_cursor`; `WidgetInputHandlingFlag for PointerFrameInputState` into `source_input_managers`), and the facade's blanket `CursorComputedStyle for T: NativeCursorStyleAccess` became one impl per cursor owner (`impl_cursor_computed_style!`). The facade keeps `event_handler_binding` (+ `manager_dispatch`), `event_handler_frame`, `event_handler_operations`, `event_handler_services`, `input_errors` and `keyboard_event_manager` (+ `caps_lock`, `editing_keyboard`), which name the facade dispatcher, editing and hit-test owners; later, `MouseFrameGeometry` (with `MouseFrameGeometryRef`, re-exported as `interaction::event_dispatcher::MouseFrameGeometry`) and `page_chrome_client` (DragController's ChromeClient over it) moved into `interaction_event_handling::event_handling_unit` (the crate gains the `fileapi` value root for `EnumerateDroppedDirectory`); `event_handler_binding`, `event_handler_frame` and `keyboard_event_manager` still name the facade `EventDispatcher`, `DomEventTargets`, `PagePointerGeometry` / `PagePointerScrollControlOwners` and `ownership`, so they stay until (f) and the dispatcher's frame leaves leave the facade
 (f) Page `InteractionHost`, `MouseFrameGeometry` (`PageMouseFrameGeometry`), `PageEventHandlerFrameInputClient` and `NativeEventHandlerEmbedding` become per-turn borrows and outputs per "Page host methods today"; not started: each is still a long-lived `Rc` (`NativeEventHandlerEmbedding` retained in `PageEventHandlerSource` by `SetEventHandlerEmbedding`, its ports cached in the per-Document `PageEventHandlerFrame`; `PageMouseFrameGeometry` stored in `FrameEventHandling::mouse_frame_geometry` at Document install), and their readers include turns the Page does not enter (script-initiated dispatch reaches `mouse_frame_geometry` through default actions and simulated clicks; EventHandler timers and autoscroll animation build an `InteractionAssembly` with `host`), so the borrow needs every `DispatchTurn` / `InteractionAssembly` entry to take the lent host, and the O methods (`SetMouseCapture`, `NotifyUserActivation`, `NotifyInput`, `StartSystemDrag`, ...) stay synchronous calls until an output keeps Blink's synchronous order (user activation and capture are read later in the same input) |
| **D1** | `SynchronousMutationObserver` fan-out to every unit; remove Page-side reset code | in progress, not yet `cargo check`ed. (1) `InteractionEngine::DidBindDocument(frame, main_frame, document)` is the one document bind, in LocalFrame::DidAttachDocument's order (local_frame.cc:1021-1030): EditingUnit (Editor typing state, FrameSelection, InputMethodController) → EventHandling (EventHandler::Clear: capture, drag, autoscroll, pointer, gesture, activation, scrollbar controls, its three timers) → Scrolling (MouseWheelEventManager::Clear, the frame's ScrollManager; for the main frame the committed wheel regions) → Focus (document focus services and navigation) → DefaultActions (input value sanitizer) → Output (close-watcher signal) → the frame's ◇ observer registers with the Document last. The facade's `BindDocumentInputLifecycle` body is split into those per-unit steps; only the standalone `browser::interaction_services::PageInteraction::Install` (no engine) still runs them through `BindDocumentInputLifecycle`. (2) Page calls the engine once per Document right after `AttachFrame`: `InstallRootDocumentInteraction` (no-script root), the root Window's script owners (`PageWindowScriptSnapshot::Create`) and `InstallFrameInteraction` (child frames); `InstallWithRetainedOwner`'s bind, the `bound_by_frame_owner` guard and Page's `Scrolling().DidInstallNewDocument()` are gone. (3) Removal: the DOM's `DocumentNodeRemovalObserver` is one `FrameDocumentObserver` per frame (weak to the frame's units, so no cycle) fanning out in Document::NodeWillBeRemoved's order (document.cc:6459-6464): FrameSelection (no translated body yet; the DOM Range fixup moves the selection), then EventHandler::NodeWillBeRemoved (MouseEventManager, PointerEventManager); `ElementRemoved` follows EventHandler::ElementRemoved (event_handler.cc:1642-1648): PointerEventManager, then MouseWheelEventManager, which now runs for every removed element instead of only the removed subtree root. (4) `DetachFrame` unregisters the frame's observer before the units drop the frame (WillDetachDocument). (5) Focus: Document::RemoveFocusedElementOfSubtree (document.cc:5788-5822) is `interaction_focus::core::dom::document::Document::RemoveFocusedElementOfSubtree`; the DOM's `SharedTree` calls the observer's `RemoveFocusedElementOfSubtree` where ContainerNode::RemoveChild does (container_node.cc:982: before WillRemoveChild, no DOM borrow held; also for the old parent in appendChild/insertBefore and for each Range removal) and once per container, children only, for textContent/innerHTML (RemoveChildren, container_node.cc:1122), then re-checks the parent (NotFoundError when a listener moved the child). A removed focused element is blurred synchronously through Document::ClearFocusedElement (blur, focusout, DOMFocusOut; OmitBlurEventOnElementRemoval is test-only), the state change leaves through the ExitGuard; with no focused element a removed element's :focus-within is cleared (ClearFocusWithinOnSubtreeRemoval, stable); during a state-preserving move only ShouldUpdateSelectionAfterLayout is set. (6) DragCaret::NodeWillBeRemoved (drag_caret.cc:82-93) runs after EventHandler in NodeWillBeRemoved for an active Document: the frame DragController's caret clears when the removed node is a shadow-including inclusive ancestor of the caret's anchor. (7) The removal blur reaches JavaScript listeners: a mutation applied from a script turn lends that turn to the DOM for its one transaction (`dom::node_removal_observer::MutationFocusTurn`, carried by `DocumentEngine::ApplyDOMMutationInTurn` → `PageState::TryApplyDOMMutationInTurn` → `dom::tree_mutation::ApplyMutation`, never retained); for a Document observed by a frame, `SharedTree` runs the focus step through the turn instead of the observer, and the turn (`ScriptMutationFocusTurn` in the binding's scoped mutation emitter, `HostRuntimeFocusTurn` in `PageScripts::ApplyMutation`) runs the same FocusUnit `Interaction::RemoveFocusedElementOfSubtree` under `PageInteraction::WithScriptRuntime`, so blur, focusout and DOMFocusOut listeners run nested in removeChild()/remove()/textContent/innerHTML in the caller's host runtime, before the parent re-check. Left: removals applied without a script turn (Page-internal mutations, `InteractionOutput::DocumentMutation` from an input turn, the WebApiEffect route) still run the observer's step with no listener dispatcher; layout detach for a native select menu runs after layout through `ISelectPopupEngine` (MenuListSelectType::DidDetachLayoutTree, select_type.cc:991-997). Remaining observer work includes NodeChildrenWillBeRemoved (the DOM reports one subtree root per removal); `DidChangeLayout` (HitTestCache stays with LayoutView, see C2b); the per-unit steps move from the facade `Interaction` into the units as C4b-C8b land |
| **D2** | Delete `src/adapter/` and the empty Page interaction hosts; update AGENTS.md and crate_ladder | done for `src/adapter/` (deleted; `cargo check -p rechrom_app` passes); the Page host traits in "Page host methods today" leave with their C steps, and the "Left for" items below stay with the C rows they name. (g) adapter removal, a mechanical move: `page_event_dispatcher{,/ports}` is `event_dispatch_unit/dispatcher{,/ports}.rs` (still `interaction::event_dispatcher`), `event` and `dom_event` are `event_dispatch_unit/{event,dom_event}.rs` (`interaction::event` is now the whole `event` module), `page_event` and `page_event_path` are gone (`interaction::event_path` re-exports `interaction_event_dispatch`'s `event_path`); `interaction` (`Interaction`, `FrameUnits`, the frame binding) is the crate-root `frame.rs`, `interaction_contract` and `page_interaction` are crate-root modules; `page_form_controller` and `page_input_type` are `default_actions_unit/{form_controller,input_type}.rs` (`interaction::input_type` unchanged), and `default_actions_unit` re-exports `interaction_default`'s `form_validation`, `select_control` and `temporal_input_locale` in place of the `page_*` re-export files; `page_pointer_hit_test` is `hit_testing_unit/pointer_hit_test.rs`; `page_mouse_autoscroll`, `page_nonlocated_context_menu_coordinates`, `source_input_managers` and `page_event_handler_services` are `event_handling_unit/{mouse_autoscroll,nonlocated_context_menu_coordinates,source_input_managers,event_handler_services}.rs`; `adapter::LocalFrameScrollOwners` callers name `interaction::scroll::core::frame::local_frame_scroll::LocalFrameScrollOwners`. AGENTS.md named no adapter path and crate_ladder had no adapter allowance. (f) popup lifecycle: the adapter's `page_event_dispatcher/pointer_dom_effects.rs` is `interaction_default::default_actions_unit::popup_lifecycle` (re-exported as `interaction::popup_lifecycle`). `PopupLifecycle` (the unit's `InputTypeContext` borrow, the frame's `FrameDefaultActions`, the FocusUnit's `DocumentFocus` and `PageFocusNavigation`) implements the translated environments over the live Document: popover show/hide and light dismiss on pointerdown/pointerup (html_element.cc), HTMLDialogElement show/showModal/close/requestClose and its focusing steps, CloseWatcher and WatcherStack, HTMLDetailsElement's pending toggle task, interestfor and the menu safe triangle, with the toggle coalescing and every task posted through the Page's `PopupLifecycleServices::PostTask` as Blink posts it (no other queue). LocalFrame's history user activation moved from `PointerFrameInputState` into `FrameDefaultActions::history_activation`; `SetHadUserInteraction` / `RecordHadUserInteraction` are `PopupLifecycle` members. The dispatcher reaches it as `EventDispatcher::PopupLifecycle()` (ports.rs); `DefaultActionsHost` gained only `DispatchCloseWatcherEvent`, `ClearFocusedElement`, `LastKnownMousePositionInViewport` and the two history-activation notifications. Left for (f): the popover / dialog / watcher state stays on `dom::Document::PopupLifecycleState` (Blink keeps the WatcherStack on LocalDOMWindow; it moves with the Window owner); transient user activation (`UserActivationState`) is still `PointerFrameInputState` in EventHandling; `PopupLifecycle` is rebuilt per call from `InputTypeContext` like the other default actions. (d) host input, cursor and scroll controls, not yet `cargo check`ed: the host `InputEvent` values (`input_event`), the embedding clock (`host_event_clock`), the generated-fling wheel sidecar (`generated_fling_input`) and the widget's MainThreadEventQueue admission (`frame_aligned_input_queue`) are `event_handling_unit/*` (still `interaction::input_event` and `interaction::frame_aligned_input_queue`, now also `interaction::host_event_clock` and `interaction::generated_fling_input`); cursor selection (`page_cursor`, with `cursor_image`) is `hit_testing_unit::cursor`; the native scrollbar and resizer pointer controls (`page_pointer_scroll_controls`) are `scrolling_unit::pointer_scroll_controls`; the facade's NativeInteraction surface (`native_interaction`) is the crate-root module `interaction::native_interaction`. Page and the app name the new paths. Then, not yet `cargo check`ed: the host values carry what the browser sends Blink. `KeyEvent::edit_commands` is `Vec<interaction_input::public::mojom::input::input_handler::EditCommand>` (`blink.mojom.EditCommand` name/value), resolved to its `EditingCommandType` and executed with its value in WebFrameWidgetImpl's HandleCurrentKeyboardEvent (`editing_keyboard`); `CompositionEvent` / `TextInputEvent::spans` are `interaction_input::ui::base::ime::ime_text_span::ImeTextSpan` (`ui::ImeTextSpan`), converted by `interaction_editing`'s `ime::ime_text_span_vector_builder::Build` (`ImeTextSpan::FromUi`, ImeTextSpan(const ui::ImeTextSpan&)) on entry to SetComposition / CommitText; the app's DevTools keys and macOS selectors and the browser tests send `EditCommand`s. `input_event`, `host_event_clock` and `generated_fling_input` are `interaction_input::host::*` and `frame_aligned_input_queue` is `interaction_input::platform::widget::input::frame_aligned_input_queue` (`input_event::Offset` is `foundation::LayoutOffset`); the facade keeps `interaction::{input_event, host_event_clock, generated_fling_input, frame_aligned_input_queue}` and the `event_handling_unit::*` paths as re-exports; HostEventClock's `EventClock` impl is in `interaction_event_dispatch` (`core/dom/events/event.rs`). Left for (d): `hit_testing_unit::cursor` still names `adapter::interaction::Interaction` (its `adapter::resident_editing_positions` import is now `interaction_editing`'s, (b)), and `native_interaction` still names `adapter::event` and `adapter::interaction_contract`. (b) editing, not yet `cargo check`ed: `page_editing_visible_position{,/*}`, `resident_editing_positions`, `page_editing_context` and `page_selection_markup` moved into `interaction_editing` (C5b (5)); `page_editing_owners` is `editing_unit::editing_owners`. (e) editing, `cargo check -p rechrom_app` passes: `page_frame_selection`, `editing_unit/editing_owners` and `page_markup_sanitization` are `interaction_editing` (C5b (6)); `page_input_method_controller{,/**}` and `page_event_dispatcher/editor_commands.rs` with its siblings are `editing_unit/{input_method_controller,editor_commands}` (C5b (7)). Then, not yet `cargo check`ed: those two are `interaction_editing`'s `ime::local_input_method_controller{,/**}` and `commands::local_editor_commands{,/*}` over `EditingEventDispatch` (C5b (8)), with Editor::Command execution moved out of `dispatcher.rs`; the facade keeps glob re-exports, `event_handler_text_input` and `event_dispatch_unit/editing_dispatch.rs`. Left for (e): the C5b (8) leftovers. (a) EventHandler, `cargo check -p rechrom_app` passes: `page_event_handler_binding{,/manager_dispatch}`, `page_event_handler_frame`, `page_keyboard_event_manager{,/*}`, `page_mouse_focus` and the `page_event_dispatcher` operation files are `event_handling_unit/*` (C8b (11)); 11 state operations run in their core members (C8b (12)). Left for (a): the other 66 `*Dispatch` operations and their bodies in `event_handling_unit::operations` still run on the facade `EventDispatcher` (they move into core/input once the dispatcher services they use, which `page_event_dispatcher.rs` and its editing/focus/default-action children still own, are below the facade); `PageEventHandlerFrame` / `HitTest` / `DocumentState` / `Chrome` / `Input` are still assembled per input (C8b (b)); `page_event_dispatcher/pointer_dom_effects.rs` (popover, close watcher, user activation) stays with DefaultActions; `page_mouse_autoscroll`, `page_pointer_hit_test`, `page_event_handler_services` and `source_input_managers` remain in the adapter (c) focus, not yet `cargo check`ed: the adapter holds no focus code. `page_focus_controller` (Document's focus transaction owner `DocumentFocus`, `DocumentFocusTurn`, `DocumentFocusLifecycle`) is `interaction_focus` `core/dom/document_focus.rs`, with `DocumentFocusOwner` / `DocumentFocusElement` made concrete (the transaction takes `&DocumentFocus`); `page_element_focusability` is `core/dom/element_focusability.rs` (`ElementFocusLayout`, `ElementFocusability`); Element's `FocusableState` / `IsMouseFocusable` / native arrow-key virtuals and the HTMLElement / input / select / textarea `NativeArrowKeyAxes` moved down from `interaction_default` (which re-exports them) to `core/dom/element.rs`, `core/html/html_element.rs`, `core/html/forms/*`; `page_focus_navigation{,/focusgroup}` (`PageFocusNavigation`, its Owner / Actions / SpecialOwners, the frame ports, focusgroup trees and `QueryGridFocusgroup`) is `core/page/focus_navigation_owner{,/focusgroup}.rs`; `DocumentFocusHost` is the concrete `PageFocusNavigationOwner` and `FocusNavigationTree` a concrete struct. `interaction_focus` now also depends on `layout` (facade) and `layout_style`; `dom::DOMInputType::IsSteppable` (input_type.cc:937-966) replaces the facade's InputType lookup. The leaves above the crate are FocusUnit's (`focus_unit.rs`): `FrameFocusClient` (◇ `DocumentFocusClient`: Editor composition, select type-ahead, Element::UpdateSelectionOnFocus, FrameSelection focus/activation), `SelectionFocusActions` (FrameSelection::SetFocusedNodeIfNeeded, kept by `FrameFocus`), `FocusDocumentEventTarget` and `FrameFocusEmbedder` (the FrameSelection host and cross-Document focus event destinations; `BindFocusNavigation` takes it, Page implements it for the root and child frames), and the dispatcher's ◇ `FocusgroupKeyboardTurn`. The editing `*ForFocus` re-exports callers name `interaction_editing::core::editing::editing_position_context` directly. Left for (c): the Page focus ports (C4b); `page_mouse_focus` is now `event_handling_unit::mouse_focus` ((a), C8b) |
| **E1** | Iteration build; run A2 and compare | |
| **E2** | Fat-LTO Release; run A2; push | |

### The compatibility Event (removed with C3b / C6b)

The former adapter mirrored the event and copied flags between the
listener, default actions and the DOM. The migration (`9f0c70d0`,
`e65625b8`, `52e7da7a`, `646c7d89`, `3acb6664`) moved event creation to the
caller and kept the same Blink `EventRef` across the bindings. WebAPI
retains listener registration. The frame applies the listener's requests
to that event while its passive-listener mode is active.

The original script event enters through `DispatchEventForBindings`.
`DispatchNativeDOMEvent` marks a user-agent event trusted. Both paths
meet widget input at the resolved target. The selected engine borrows the
event and the frame services for one delivery. A queued event retains
its target until flush. Simulated clicks skip the MouseEvent override.
The old `SyntheticEventDispatcher` closure and the dispatch-time
`EventProjection` wrapper have both been removed.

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
   `DefaultActionState` holds today (forms, form resets, controls,
   labels, select type-ahead and list-box state) and the open popup.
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
   turn's geometry and the C8b tails. EventDispatcher keeps the activation
   result on the dispatch stack. `FrameUnits` owns history activation
   so navigation and CloseWatcher borrow the same state. `FrameDefaultActions`
   keeps Window bindings until the first control or validity query. Registered
   actions provide the frame's control engines. Without them, an explicit
   script validation request can still create form state on demand. Select
   mutations only notify existing controls. Each dispatch borrows its
   dispatcher and live control state through `InputTypeContext`. Validation
   queries and document services that can outlive the turn retain their
   own handles.
3. *One InputType model.* Done for the InputTypes (C6b row (4)); the form,
   select, `<button>` and text-control value ports listed there remain.
   The facade types merge into the translated ones,
   whose `*Operations` traits they already implement: `CheckableInputType`
   into `base_checkable_input_type` / `checkbox_input_type` /
   `radio_input_type`; `TextFieldInputType` into `text_field_input_type` and
   `HTMLInputElement::DefaultEventHandler`; `ButtonInputType` into
   `base_button_input_type` / `keyboard_clickable_input_type_view`;
   `RangeInputType` into `range_input_type`; the select types into
   `html_select_element` / `select_type`; `PageTemporalInput` delegates to
   `ITemporalInputSession`; `CreateInputType` becomes InputType::Create keyed by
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
   The link implementation now lives in `anchor`. Its frame client
   resolves targets immediately or resumes through `AnchorNavigationPending`.
   `FormNavigationPreparation` is the target frame's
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
| `IAnchorEngine` and `IAnchorNavigationClient` | `SendPings`, `HandleDownloadAttribute`, `CreateHyperlinkFrameLoadRequest`, `FindOrCreateFrameForNavigation` (→ `BeginNavigation`) | `ServerMapContentPoint`, `CurrentInputNavigationModifiers`, `NewTabModifierSetFromIsolatedWorld`, `CanReadContent`, `HrefTranslateEnabled` | `PostDelayedNavigationTask`, `SetDelayedNavigationTaskHandle` |
| `FormNavigationPreparation` | `Prepare` (→ `SubmitForm`) | | |
| `EventClock` | | `Now` | |
| `LocalFrameFocusHost` (LocalFrame / LocalFrameView / ChromeClient focus leaves; formerly `FocusNavigationLayout`, `FocusNavigationFramePort`, `DocumentFocusLifecycle`) | `FrameEffect`, `FocusedElementChanged`, `ApplyNativeScrollResult`, `StopAutoscroll`, `TakeFocus` | `QueryRequest::Focus`, `HasView`, `IsPageFocused`, `FrameTree`, `PageFocusTarget`, `CanTakeFocus` | |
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

Pointer dispatch, selection and page queries share
`prepared::WithPreparedHitTest`. The caller admits lifecycle updates.
`FrameView::WithHitTestGeometry` lends committed fragments and scopes SVG
resources to the traversal. The widget may enter child content. TreeScope
and visual inspection stay local.

A cross-frame hit keeps its DOM handle. `FrameView::ReadNodeOwner` lends
the view and document index together for touch adjustment, scroll chains
and block bounds. Scroll queries return the owning frame's element ID.
Double-tap zoom maps the enclosing block back to root coordinates.
EventHandler can select a cursor after the view closes.

Complete logical source pairs:

| Rust module | Chromium sources |
| --- | --- |
| `core/layout/hit_test_phase.rs` | `core/layout/hit_test_phase.h` |
| `core/layout/hit_test_request.rs` | `core/layout/hit_test_request.{h,cc}` |
| `core/layout/hit_test_location.rs` | `core/layout/hit_test_location.{h,cc}` |
| `core/layout/hit_test_result.rs` | `core/layout/hit_test_result.{h,cc}` |
| `core/layout/hit_test_cache.rs` | `core/layout/hit_test_cache.{h,cc}` |
| `core/layout/svg/transformed_hit_test_location.rs` | `core/layout/svg/transformed_hit_test_location.{h,cc}` |
| `interaction_hit_test_traversal/src/hit_testing_transform_state.rs` | `core/paint/hit_testing_transform_state.{h,cc}` |
| `core/page/event_with_hit_test_results.rs` | `core/page/event_with_hit_test_results.h` |

Shared-source translated ranges, kept as modules with the same Chromium name:

- `interaction_fragment_hit_testing/src/box_fragment_painter.rs`: declarations and definitions for
  `HitTestContext`, `NodeAtPoint`, `HitTestAllPhases`, child/item/text/SVG hit
  traversal, and hit-test visibility helpers only.
- `core/layout/layout_inline.rs`: `NodeAtPoint` and culled-inline hit-test
  declarations/definitions only.
- `interaction_hit_test_traversal/src/paint_layer_hit_test.rs`: the `PaintLayer::HitTest`, layer-child,
  fragment, transform, clip and border-shape hit-test declarations/definitions
  from `paint_layer.{h,cc}` only. The separate module name avoids overwriting
  Paint's resident `PaintLayer` owner.

Any required non-hit-test painter code stays in `paint`; this crate calls it
through borrowed canonical values rather than duplicating it.

### `default_actions/interaction_default`

Owns source default actions for controls, activation and form submission.
Focus is `interaction_focus`; text editing and selection are
`interaction_editing`. It depends on `dom` and `interaction_output`: the
DefaultActionsUnit (`default_actions_unit`) runs the Node default actions
(`NodeDefaultActions`) over the live Document and reaches the frame's
dispatcher only through its `DefaultActionsHost` borrow (C6b).

### `interaction_editing`

The `editing/` branch owns one set of selection endpoints per frame.
Its root, `interaction_editing`, shares Layout's existing `SelectionState`
with the lazy Editor and the attached FrameSelection. A Document change
resets the IME, typing sequence and caret appearance and releases the
previous FrameSelection. Caret updates use that selection's own Document,
layout state and scheduler.

The embedding can replace keyboard editing, widget IME, DOM text insertion,
command handling, drag editing, text control filtering, selection replacement,
structural range deletion, style application, markup export, markup import,
paragraph moves, whitespace rebalancing, paragraph breaks, typing, caret
appearance and text control queries independently. The editor keeps these instances across
input turns and Document changes. The typing engine owns the selected
text insertion and directional deletion engines.

```rust
let editing = EditingEngine::new(
    Box::new(EditorKeyboardEngine::new(
        Box::new(KeyBindingEngine),
        Box::new(CharacterInputEngine),
    )),
    Box::new(InputMethodEngine::new(
        Box::new(CompositionMarkerEngine),
    )),
    Box::new(TextInputEngine::new(
        Box::new(TextEntryEngine),
        Box::new(TextNewlineEngine),
        Box::new(TextPasteEngine),
    )),
    Box::new(EditorCommandEngine::new(
        Box::new(ClipboardCommandEngine),
        Box::new(StyleCommandEngine),
        Box::new(BlockFormattingEngine),
        Box::new(ListCommandEngine),
        Box::new(FormatCommandEngine),
        Box::new(FragmentCommandEngine),
        Box::new(MoveCommandEngine),
        Box::new(SelectionCommandEngine),
        Box::new(DeleteCommandEngine),
        Box::new(TypingCommandEngine),
        Box::new(HistoryCommandEngine::new(
            Box::new(HistoryReplayEngine),
        )),
    )),
    Box::new(DragEditEngine),
    Box::new(ControlInsertionEngine),
    Box::new(SelectionReplacementEngine::new(
        Box::new(FragmentPreparationEngine),
        Box::new(FragmentInsertionEngine::new(
            Box::new(SmartReplaceEngine),
            Box::new(NbspNormalizationEngine),
        )),
    )),
    Box::new(SelectionDeletionEngine),
    Box::new(ApplyStyleEngine),
    Box::new(MarkupExportEngine),
    Box::new(MarkupImportEngine),
    Box::new(ParagraphMoveEngine),
    Box::new(WhitespaceRebalanceEngine),
    Box::new(ParagraphBreakEngine),
    Box::new(TypingEngine::new(
        Box::new(TextInsertionEngine),
        Box::new(TypingDeletionEngine),
    )),
    Box::new(CaretEngine::new(
        Box::new(FrameCaretEngine),
        Box::new(DragCaretEngine),
        Box::new(SelectionPaintEngine),
    )),
    Box::new(TextInputInfoEngine),
);
let components = InteractionComponents {
    editing: Some(Box::new(editing)),
    ..InteractionComponents::default()
};
```

One [text input information engine](editing/text_input_info/src/lib.rs)
answers three reads. Before focus, `Target` walks from the hit through
shadow hosts and applies automatic keyboard policy. An editor without
this capability returns no target. After focus, `State` gives the widget
an owned UTF-16 snapshot, including the selection, composition and IME
sequence. During caret updates, `HasState` checks the active selection
without copying text. A read-only field can still own a selection.
The [widget test](../browser/browser/src/page/layout_output_tests/interaction_components/text_input.rs)
replaces the keyboard action both before and after focus and checks that
a caret turn skips the full snapshot.

The [caret parent](editing/caret/interaction_caret/src/lib.rs) borrows the
current frame selection and its previous appearance for one turn. It runs
[drag placement](editing/caret/drag_caret/src/lib.rs) first because that
step may advance layout. It then reads focus and text input state for
[the insertion caret](editing/caret/frame_caret/src/lib.rs). The page
scheduler and the update predicate ask this same child for the next blink.
An absent editing engine contributes no deadline.

The frame binding sends one [`QueryRequest`](interaction_query/src/lib.rs)
to the injected provider. The binding supplies the frame ID. The provider
implements one method, `IFrameQueryProvider::Query(frame, request)`.
Only `ActiveDocument` can resolve a root without a previously bound one.
All other requests carry the original root, including layout presence
checks. A missing provider or a stale document leaves the caller's initial
result unchanged and skips the callback.

```rust
use interaction::embedder::frame::{
    FocusNavigationNode, FocusQuery, QueryRequest, ReadingFlowItem, SelectionQuery,
};

let mut has_object = false;
binding.Query(QueryRequest::HasLayoutObject {
    document: root,
    node,
    result: &mut has_object,
});

let mut items = [first, second].map(|id| ReadingFlowItem::new(FocusNavigationNode(id)));
binding.Query(QueryRequest::Focus {
    document: root,
    query: FocusQuery::ReadingOrder { items: &mut items },
});

let mut bounds = None;
binding.Query(QueryRequest::Selection {
    document: root,
    query: SelectionQuery::AbsoluteBounds { result: &mut bounds },
});
```

The caller prepares layout before sending a geometry request. Point queries
write directly into the caller's storage. Only text and position walks use
scoped visitors. End the read before applying a mutation or dispatching an
event. A selection command can request visible endpoints and caret
editability together, keeping both on the same layout.

```text
FrameHostBinding::Query(request)
  QueryRequest::ActiveDocument
  QueryRequest::IsPageFocused
  QueryRequest::HasLayoutView
  QueryRequest::HasLayoutObject
  QueryRequest::Focus
    FocusQuery            Facts, ReadingFlowNodes, ReadingOrder, Grid
  QueryRequest::Selection
    SelectionQuery        Caret, Visible, RootEditableElement, TextOverflowOwner
                          HitPosition, AbsoluteBounds, CaretBounds
      Text(read)
        ISelectionTextQuery  visit text node IDs and logical tree order
      CommandPositions(read, status)
        ISelectionCommandQuery  normalize DOM endpoints and read bounded rendered text
          IDOMPositionQuery     compare endpoints in DOM order
          IVisibleCaretQuery    walk within the current editing boundary
      Positions(read)
        IEditingPositionQuery  focus, editing commands, clipboard and caret writing mode
          ITextRangeQuery      UTF-16 offsets, DOM ranges, text and borrowed runs
          StructuralPositions() -> IStructuralPositionQuery  caret and block edges
          Paragraphs()          -> IParagraphQuery   paragraph transfer and visible indices
          Replacement()         -> IReplacementQuery fragments, lists and placeholders
          StyleRanges()         -> IStyleRangeQuery  styled text and range restoration
          IContextMenuQuery    keyboard menu endpoints, bounds and outlines
          IMarkerGeometryQuery  text offsets surrounding a suggestion tap
          CompositionMarkers() -> ICompositionMarkerQuery  rendered spans and intersections
          WithMovement(settings, read)
            ISelectionMovementQuery  flat-tree steps and lines
            IDeletionQuery           DOM editing boundaries and tables
              ITargetRangeQuery      beforeinput and deletion units
          WithFlatTree(locale, read)
            IFlatTreeQuery     caret comparison, selection focus, granularity and bidi
              IFlatRangeQuery  range lengths, user-select bounds and position walks
              IMarkerGeometryQuery  word spans, spelling eligibility and DOM order
```

[LocalFrameFocus](focus/interaction_focus_controller/src/core/frame/local_frame_focus.rs)
captures the document root at attachment. Sequential navigation prepares
layout once, then sends [FocusQuery](interaction_query/src/focus.rs)
requests by document-local ID. After slot promotion and de-duplication,
one `ReadingOrder` request fills the candidate slice from the bound document.
A missing key excludes non-elements, pseudo-elements and missing nodes.
Zero is a valid key. Focus sorts the remaining items stably using those
keys without querying during comparisons. The slice lives for one
traversal (element.cc:877–939). The grid algorithm keeps anonymous row and cell
cursors inside one query and returns a node ID or index. Page focus and
view presence work before the first Layout result. Neither requires Paint
(focus_controller.cc:369–928, grid_focusgroup_structure_info.cc:20–486).

FrameSelection captures the same document root. The
[browser provider](../browser/browser/src/page/frame_view_host/queries.rs)
checks that root before answering each
[SelectionQuery](interaction_query/src/selection.rs). Insertion and drag prepare layout before the
read. The [geometry algorithms](editing/caret/interaction_caret/src/geometry.rs)
use the existing text fragments. The provider borrows no Paint engine.

[Selection paint](editing/caret/selection_paint/src/lib.rs) compares old and
new membership in one walk of the committed text owners. The host retains
the fragment cursor. If a synchronous edit invalidated the paint input,
only the old and new caret owners are invalidated. An empty committed tree
still permits endpoint offset invalidation. The parent releases the query
before sending Layout mutations. Changing opacity on a stationary caret
can schedule a commit without repaint.
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/caret.rs)
cover replacement, drag, deadlines and selection queries while Paint is busy.

[`FrameSelectionView::WithEditingPositions`](editing/interaction_editing_core/src/core/editing/frame_selection_view.rs)
prepares layout and checks the source document against the bound root. The
provider verifies the current document before lending a
[position query](interaction_query/src/positions.rs). The
[native implementation](editing/interaction_editing_core/src/core/editing/editing_position_context/position_query.rs)
scopes `EditingPositionContext` and the lifecycle guard to this callback.
A live composition range resolves its endpoints after layout preparation.
IME validates and converts a UTF-16 range in the same read. Its length
query walks the text iterator without materializing the string. Clipboard
serialization retains its own rules for unselectable content, text controls
and image alt text. DOM edits, paint invalidation and listener dispatch
happen after the read. Movement and composition markers follow this same
path. A declined query ends the read without opening Layout directly.
Hit testing still borrows a FrameView.

The page installs one [input method](editing/ime/input_method/src/lib.rs)
and its marker policy. Each LocalFrame owns a separate `InputMethodSession`.
The [widget entry](editing/ime/input_method/src/widget.rs) translates preedit,
commit and selection-only packets. It binds the frame's retained state to
the current dispatcher for one callback. The [controller](editing/ime/input_method/src/controller.rs)
keeps the original live DOM range across updates and borrows the shared
editor transaction for [selection changes](editing/ime/input_method/src/selection.rs)
(input_method_controller.cc:563–598,694–717,892–964,1009–1192).
A document replacement resets the frame slot. A listener already handling
the old document can finish using its own retained state.

Before blur the old frame visits the same input method
(focus_controller.cc:2397–2398). Keyboard, drag, clipboard and command
queries ask the dispatcher only for the current `EditContext`. Probing
an unused frame leaves its native controller unallocated.

The [frame binding](editing/ime/input_method/src/frame.rs) prepares layout,
checks the document identity and lends
[`ICompositionMarkerQuery`](interaction_query/src/markers.rs) and the
document's marker controller to [composition_markers](editing/ime/composition_markers/src/lib.rs).
The [provider](editing/interaction_editing_core/src/core/editing/editing_position_context/marker_query.rs)
walks rendered DOM text runs for insertion. The controller groups those
runs under one marker group. Grammar checks stop at the first overlapping
spelling marker in the flat tree. Finishing composition visits suggestions
in DOM order (input_method_controller.cc:810–887).
The child receives a slice of the [translated spans](editing/ime/composition_markers/src/spans.rs).
After the view is released the parent publishes paint ranges and invalidates
each affected node once. The [widget test](../browser/browser/src/page/layout_output_tests/interaction_components/selection_editing.rs)
tracks a UTF-16 span across preedit, rejected and accepted commits, and
marker cleanup on focus change.

The [composition range](editing/ime/input_method/src/range.rs) retains
one registered DOM range. Updating the preedit validates both endpoints
before publishing them. Switching controls in the same document reuses
the handle and changes the editable root. Rich text reads resolve the
live endpoints after layout. Selection restoration validates the length
and converts both endpoints in one borrow using the shared
[text ranges](editing/interaction_editing_core/src/core/editing/editing_position_context/text_ranges.rs).
The borrow ends before the editor changes the selection. Text controls
read only the requested UTF-16 units from the inner editor, including
line breaks and excluding the placeholder. Computing the length of the
old preedit uses its offsets or the text iterator directly
(input_method_controller.cc:1128–1141,1280–1292,1377–1415).

The keyboard reads a text node's writing mode from
its own layout object. Pointer selection checks suggestion markers at
the flat-tree caret. The [keyboard menu](event_handling/interaction_input_frame/src/core/input/event_handler/nonlocated_context_menu.rs)
caches selection facts for one placement. Dragging an editable link
uses the same ordered endpoints and DOM link lookup without computing
caret rectangles (event_handler.cc:2239–2382, drag_controller.cc:1175–1188).

The [selection_replacement](editing/replacement/selection_replacement/src/lib.rs)
parent receives two children. The frame lends it the detached fragment,
the destination positions and the active structural command.
[fragment_preparation](editing/replacement/fragment_preparation/src/prepare.rs)
handles interchange newlines and temporary test rendering. It can rebuild
a fragment when a text control changes its proposed text. The parent
checks the live editing root again before handing the prepared nodes to
[fragment_insertion](editing/replacement/insertion/fragment_insertion/src/insert.rs).
That child owns the trivial and general insertion algorithms. Its private
`positions.rs`, `markup.rs` and `styles.rs` modules work on the same inserted
range. For smart insertion outside a password field, the parent lends the
mutable range to [smart_replace](editing/replacement/insertion/smart_replace/src/lib.rs)
before completing the replacement. Both paste and drop can then use
[nbsp_normalization](editing/replacement/insertion/nbsp_normalization/src/lib.rs),
even for a trivial text replacement with smart spacing disabled. The child
reads the original UTF-16 data, collects changed strings and only then
applies them to the same composite edit.

The [structural command](editing/interaction_editing_core/src/core/editing/frame_editing/typing/structural.rs)
checks the command's active document before and after layout. The frame lends
[structural queries](interaction_query/src/structural.rs) through
`IEditingPositionQuery`. Each accessor borrows the provider's implementation
for the current read. The command and provider share
[Position](interaction_query/src/position.rs) and its tree interfaces.
Only the provider traverses resident layout. The command keeps its live
document for elementary DOM edits, range tracking and undo.

[Replacement geometry](editing/interaction_editing_core/src/core/editing/editing_position_context/replace_selection_geometry.rs)
supplies layout facts and grapheme moves. Line-break tests use the
caller's DOM positions directly. Smart replacement reads the full Unicode
code point. Whitespace normalization reads the narrowed UTF-16 unit
(replace_selection_command.cc:2097–2212,2411–2492).
[Plain text fragments](editing/interaction_editing_core/src/core/editing/editing_position_context/markup_geometry.rs)
use the ordered selection start for block cloning and newline handling.
The [fragment helpers](editing/interaction_editing_core/src/core/editing/serializers/selection_markup.rs)
borrow the frame through `&dyn EditingEventDispatch`. They are inherent
methods on the trait object, so a dispatch table alone does not pull in
fragment construction. They use the live editor selection for paste and the
[drop caret](default_actions/interaction_default/src/core/page/drag_controller/target.rs)
for plain text drops (clipboard_commands.cc:547–553, drag_controller.cc:175–218).
All layout reads finish before fragment mutation.

The frame retains the caller's input type. A paragraph move during list
editing uses the outer composite command for deletion and insertion. The
[page tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_replacement.rs)
trace fragment identity and check undo through the public editor assembly.
[Frame editing](editing/interaction_editing_core/src/core/editing/frame_editing.rs)
computes range, direction and offsets from one selection after layout.
When a text control needs the selection length for a fragment,
[control insertion](editing/interaction_editing_core/src/core/editing/control_insertion.rs)
measures borrowed UTF-16 runs. A textarea counts a CRLF pair once even
when the two units belong to different runs (html_text_area_element.cc:94–102,512–548).

The [typing engine](editing/typing/interaction_typing/src/lib.rs) receives
the frame's open command through a borrowed
[TypingContext](editing/interaction_editing_core/src/core/editing/commands/typing.rs).
It splits normalized UTF-16 input on line feeds. Each nonempty run uses its
installed [insertion engine](editing/typing/text_insertion/src/lib.rs).
Empty input can still delete a range. A bare return in quoted content takes
the ordinary paragraph path inside a table. Paragraph breaks stay at the
editing level because pasted fragments can split paragraphs independently.

Each run resolves its target after the previous input event. The child
removes a placeholder, inserts into a text node or creates one, then uses
the shared whitespace and style engines. It returns both endpoints after
styling. The frame publishes the result through the original undo owner.
The [page tests](../browser/browser/src/page/layout_output_tests/interaction_components/text_insertion.rs)
replace explicit Return in the parent and one UTF-16 run in its child.

The [typing_deletion](editing/typing/typing_deletion/src/lib.rs) child handles
directional edits inside the retained typing command. The command router
chooses the direction and granularity. The open command owns coalescing,
scroll suppression and undo. A new command emits
[`FrameMutation::SuppressScrollAnchoring`](hit_testing/interaction_hit_testing_core/src/frame/frame_mutation.rs)
with the bound document root and anchor container. The frame verifies the
root and returns a guard for the original scroller's suppression count.
The edit holds no Layout borrow. Dropping the guard balances that count
even on early return or navigation. Reused commands skip this operation
(scroll_anchor.cc:933–945). The installed child receives its borrowed
[context](editing/interaction_editing_core/src/core/editing/commands/typing_deletion.rs)
after cancelable input dispatch. It can keep the caret, select a table,
delete a range or exit an empty paragraph through the installed break engine.
Standalone menu selection deletion and yank commands stay in the router.

Each [geometry read](editing/typing/typing_deletion/src/geometry.rs) borrows the
current frame after layout. The selection modifier moves between reads.
A mail quote exit can publish input and continue from the updated selection.
The frame borrow ends before each effect. The
[page tests](../browser/browser/src/page/layout_output_tests/interaction_components/typing_deletion.rs)
exercise independent replacement, input cancellation, undo, Unicode and
cell boundaries.

The [paragraph_break](editing/paragraph_break/src/lib.rs) child borrows
the active structural command. Typing passes the selection so a break can
replace a range in one undo step. A quoted return outside a mail quote
leaves the selection intact. Inside tables the typing command chooses the
ordinary paragraph path before dispatch. Fragment insertion supplies its
existing caret for paragraph and quote splits. Backspace asks the same
engine to exit an empty mail quote or list item. The
[page tests](../browser/browser/src/page/layout_output_tests/interaction_components/paragraph_break.rs)
show how an embedder can substitute a line break for a paragraph break
while keeping the original edit and undo history.

The [whitespace_rebalance](editing/whitespace_rebalance/src/lib.rs) child
borrows the current structural command and a `WhitespaceEdit`. Ordinary
typing checks insertion edges. Composition checks the complete inserted
run. Fragment insertion passes a mutable split position so the child can
relocate it after removing invisible text. Deletion and paragraph breaks
use the same child for local boundaries. All changes use the caller's undo
owner. Smart spacing and normalization of a pasted fragment remain with
the fragment insertion engine.

The [range algorithm](editing/whitespace_rebalance/src/rebalance.rs)
keeps the text node's shared UTF-16 storage across layout. It passes a
slice to the string helper shared with serialization. Unchanged runs
stay borrowed. The [page tests](../browser/browser/src/page/layout_output_tests/interaction_components/whitespace_rebalance.rs)
inject a policy independently of typing, deletion and fragment insertion.

The [markup_export](editing/markup_export/src/lib.rs) child writes UTF-16
markup. `EditingEngine::new` takes the export and import instances in that
order. Both operations use the same selected writer during an editing turn.
The [contract](editing/interaction_editing_core/src/core/editing/serializers/markup_export.rs)
distinguishes two kinds of borrowed input.

| Entry point | Caller | What the writer borrows |
| --- | --- | --- |
| `SerializeNode` | Link or image drag, plain staging passes and final URL resolution | Document, node index and URL policy |
| `SerializeRange` with `Selection` | Copy, selection drag, autoscroll probe or paragraph transfer | Live document, resident layout, style queries, selection and optional ancestor |
| `SerializeRange` with `StagingBody` | Import with style inlining | Inert document, its own prepared view and body |

The [range walk](editing/markup_export/src/geometry.rs) uses the frame's
flat tree for a live selection and the DOM tree for an inert body. The
frame keeps selection ownership and performs the layout update before
lending its view. Plain text uses the shared range computation directly.
[Clipboard tests](../browser/browser/src/page/layout_output_tests/interaction_components/clipboard_commands.rs)
install one writer that delegates node output to the default engine and
supplies its own range output. They check the value and UTF-16 end offset
received by the clipboard host. XMLSerializer uses the native writer directly.

The [markup_import](editing/markup_import/src/lib.rs) child supplies
`IMarkupImportEngine` to four editing paths. The [contract](editing/interaction_editing_core/src/core/editing/serializers/markup_import.rs)
lends the importer the UTF-16 input and source policy. The default importer
requests a fragment through the frame's synchronous `InteractionOutput::Fragment`.
The request carries the original document identity, borrowed inputs and a reply
slot. The [document receiver](../browser/document/document_fragments/src/lib.rs)
checks the active document before allocation. The reply contains only a
`dom::Node` handle with its arena identity. The dispatcher resolves the handle
against the live document and verifies the node type before insertion. A sink can decline by dropping
the request. The Interaction crates have no dependency on `html_parser`.

| Caller | Default import policy | When the importer returns `Ok(None)` |
| --- | --- | --- |
| InsertHTML | Parse with the command's scripting policy | Decline the command |
| Paste | Sanitize selected HTML, then try generated PNG markup with scripting disabled | Try the next format in the same snapshot, ending with plain text |
| Drop | Sanitize HTML with the drag's base URL | Continue with the URL or text |
| Move a serialized paragraph | Sanitize the serialized range | Abort before deleting a nonempty source |

The [staging loop](../browser/document/document_fragments/src/staging.rs)
borrows the initial slice and owns the result of each serialization. The caller
keeps selection, insertion and undo. Plain text, images, horizontal rules and
dropped links use the same output with typed sources, without HTML parsing.
The async Clipboard reader and writer use the frame's `SystemClipboardHost`
outside an editing transaction.

For example, install `Box::new(InsertOnly)` in the importer slot to retain
InsertHTML while declining clipboard, drop and paragraph imports. The caller
chooses the next representation according to the table above.

```rust
use interaction::embedder::components::{
    IMarkupImportEngine, MarkupImportContext, MarkupImportResult, MarkupSource,
};

pub struct InsertOnly;

impl IMarkupImportEngine for InsertOnly {
    fn Import(&self, ctx: &MarkupImportContext<'_>) -> MarkupImportResult {
        match ctx.source {
            MarkupSource::InsertHTML => ctx.RequestFragment(),
            _ => Ok(None),
        }
    }
}
```

The [paragraph_move](editing/paragraph_move/src/lib.rs) child provides three
operations within the caller's composite command. The editor selects its
implementation once. Each caller chooses the operation whose result it needs.

| Operation | Caller | Ownership and result |
| --- | --- | --- |
| [MoveNodes](editing/paragraph_move/src/nodes.rs) | Deletion, fragment insertion and block styling | Move the original nodes and return the inserted range for subsequent merges |
| [MoveWithClones](editing/paragraph_move/src/cloning.rs) | Block formatting, list insertion and indentation | Clone the selected hierarchy under the new block before deleting the source |
| [MoveWithFragment](editing/paragraph_move/src/serialized.rs) | List changes and outdent | Use the frame's serializer and fragment insertion, then recover the selection from text offsets |

The latter two operations share [source cleanup](editing/paragraph_move/src/cleanup.rs).
The frame host lends its command to the transfer and keeps its input and
undo ownership. The [page tests](../browser/browser/src/page/layout_output_tests/interaction_components/paragraph_move.rs)
replace the mover independently of list, formatting and deletion commands.

The [apply_style](editing/apply_style/src/lib.rs) child applies styles
inside an open edit. The caller moves a resolved declaration or passes
the identity of the element to wrap or unwrap. `Apply` borrows the live
command and endpoints. Its default implementation handles block properties
before inline properties and updates the ending selection through that
command. `ApplyAtCaret` returns the insertion position inside the restored
wrappers after a paragraph split or move. Both operations share one engine
instance across input turns. The command layer still handles cancellation,
input events and undo. The
[page tests](../browser/browser/src/page/layout_output_tests/interaction_components/apply_style.rs)
replace the style child independently of the command handlers.

[Style declaration operations](editing/interaction_editing_core/src/core/editing/frame_editing/typing/structural/style_declarations.rs)
are typed methods on the borrowed `StructuralCommand`. Style owns the
compiled CSS operations. The command checks their replies at the frame
boundary. The same methods serve the style child, format removal, typing
styles and paragraph moves. `StylePropertyCount` and `StylePresent` borrow
the source style. `MergeStyleInto` keeps the destination's original HTML
tags and takes the overriding style. `ExtractBlockStyle` leaves the inline
declaration in place. The [style child](editing/apply_style/src/lib.rs)
keeps its endpoints while it passes this declaration from block extraction
through font adjustment to inline application. A missing frame or an
unexpected CSSOM reply returns `EditingAborted` to the caller.

For [block styles](editing/apply_style/src/block.rs) the command records
both text indices under one layout borrow, including shadow-root contents.
It releases the borrow before changing any paragraph. Once layout is ready,
[style geometry](editing/interaction_editing_core/src/core/editing/editing_position_context/apply_style_geometry.rs)
restores both endpoints in one traversal. Each index belongs to the first
run that reaches it. If either index is missing the command leaves the
selection alone. Styles and IME ranges share the
[text run positions](editing/interaction_editing_core/src/core/editing/editing_position_context/text_run_positions.rs)
for breaks, tabs and atomic inline elements. The style command stops at
editing boundaries. Plain text range conversion may cross them
(apply_style_command.cc:242–353, plain_text_range.cc:59–205).

The [selection_deletion](editing/selection_deletion/src/delete.rs) child
receives range endpoints, the active structural command and options for
smart spacing, block merging and expansion around special elements.
Typing, breaks, paragraph moves and fragment insertion borrow the same
installed engine. The child returns the caret. The outer edit owns the
input event and undo group. Command routing and direction remain in
[delete_commands](editing/commands/delete_commands/src/lib.rs).
The [page tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_deletion.rs)
replace just deletion, check the caret used for typing and undo nested edits.

The [control_insertion](editing/control_insertion/src/lib.rs) child filters
the proposed UTF-16 text before a text field or textarea changes. Typing,
fragment preparation and IME commits share the frame's installed instance.
A preedit can temporarily exceed `maxlength`. Single-line fields collapse
internal line breaks to spaces. Textareas count CRLF once and only request
the live selection at the length limit. During fragment preparation that
request may update layout. The caller aborts if the selection is lost.
Unchanged input and truncated prefixes borrow their original buffer.
The [page tests](../browser/browser/src/page/layout_output_tests/interaction_components/control_insertion.rs)
exercise replacement through widget input and document commands.

The [frame editing operations](editing/interaction_editing_core/src/core/editing/frame_editing.rs)
bind one selection to the caller's document. The
[IME](editing/ime/input_method/src/frame.rs)
borrows the dispatcher and uses that selection for the whole callback.
Its events, commands and selection live by value. The controller retains
composition state across callbacks. Only the IME captures the widget flag
that it clears and restores around composition selection
(input_method_controller.cc:563–598). A [Page test](../browser/browser/src/page/layout_output_tests/interaction_components/history_commands.rs)
commits a composition, undoes it through a widget binding and redoes it
through Document.

The [TextEvent default](editing/text_events/text_input/src/handler.rs),
editor commands and drag operations use the same [typing and history operations](editing/interaction_editing_core/src/core/editing/frame_editing/typing.rs).
They do not construct an input method controller. Editor commands resolve
the keyboard target document after event dispatch. A frame edit uses the
frame's document. Both paths keep the existing Editor and undo stack
(editor.cc:114–201,491–559, typing_command.cc:402–537).

The parent acknowledges a nonzero sequence even if the child rejects an
edit. A listener can replace the Document, so the parent checks selection
identity before publishing the sequence. The child returns a fallback
target and cancellation flag. A DOM target and listener cancellation
already recorded for this turn survive the return.

The [TextEvent bridge](interaction/src/editing_unit/text_input.rs) lends the
original event to `IEditingEngine::HandleTextEvent` at the raw target.
The event dispatcher checks trust and cancellation first. EventHandler
sets `DefaultHandled` only when the installed editor returns true
(node.cc:3432–3437, event_handler.cc:2504–2535). Omitting the editor
leaves the default action unhandled.

The default editor leaves drag and incremental insertion with their
initiators. It routes the other events through `ITextInputEngine`. The
[text_input](editing/text_events/text_input/src/lib.rs) package checks
the frame and document, prepares editing and holds one command event
queue scope (editor.cc:145–201). It releases the event borrow before a
child can run script. Each child borrows the same frame commands.

* [text_entry](editing/text_events/text_entry/src/lib.rs) selects the
  current or saved control range and borrows the event's UTF-16 data.
* [text_newline](editing/text_events/text_newline/src/lib.rs) maps a
  paragraph separator to a line break in a plain-text editor.
* [text_paste](editing/text_events/text_paste/src/lib.rs) uses the retained
  fragment and transfer or builds a fragment from plain text. Clipboard
  permissions remain with the initiating command.

The [Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/text_input.rs)
replace the editor, the TextEvent parent and its entry and newline children.
The [clipboard tests](../browser/browser/src/page/layout_output_tests/interaction_components/clipboard_commands.rs)
install a paste child for both script and menu commands.

The native [selection owner](editing/selection/interaction_selection/src/lib.rs)
assembles [selection movement](editing/selection/movement/selection_modifier/src/lib.rs),
[geometry](editing/selection/selection_geometry/src/lib.rs),
[DOM selection](editing/selection/dom_selection/src/lib.rs),
[text control selection](editing/selection/text_control_selection/src/lib.rs),
[selection focus](editing/selection/selection_focus/src/lib.rs),
[mutation adjustment](editing/selection/selection_mutation/src/lib.rs),
[pointer selection](editing/selection/pointer/pointer_selection/src/lib.rs) and
[selection handles](editing/selection/selection_handles/src/lib.rs).
Queries borrow the live frame or Document. Focus effects belong to one
frame binding and survive individual input calls.

```rust
let selection = SelectionEngine::new(
    Box::new(SelectionModifierEngine::new(
        Box::new(WordNavigationEngine),
        Box::new(SentenceNavigationEngine),
        Box::new(LineNavigationEngine),
    )),
    Box::new(SelectionGeometryEngine),
    Box::new(DOMSelectionEngine),
    Box::new(TextControlSelectionEngine),
    Box::new(SelectionFocusEngine),
    Box::new(SelectionMutationEngine),
    Box::new(PointerSelectionEngine::new(
        Box::new(PointerSelectionRangeEngine),
        Box::new(PointerSelectionCommitEngine),
    )),
    Box::new(SelectionHandleEngine),
);
```

The selection owner shares its installed `ISelectionModifierEngine` with
each [frame view](editing/interaction_editing_core/src/core/editing/frame_selection_view.rs).
`WithSelectionModifier` lends the modifier an
[ISelectionMovementQuery](interaction_query/src/movement.rs).
Its three children receive only `IWordNavigationQuery`,
`ISentenceNavigationQuery` or `ILineNavigationQuery`. Word and sentence
finders borrow UTF-16 runs. Line walks use the provider's tree relations
and layout results. `IEditingPositionQuery::WithMovement` pairs this flat
tree with a DOM [IDeletionQuery](interaction_query/src/deletion.rs) for
one read with the same borrowed locale and platform settings.
Beforeinput prediction and typing deletion use the same installed
modifier and `ITargetRangeQuery` for backward deletion units. The
[typing engine](editing/typing/typing_deletion/src/geometry.rs) decides
whether to select a table, leave a list or delete the range. Across an
edit it keeps the movement state and endpoints, then borrows fresh geometry
(typing_command.cc:931–1067,1124–1223).
A step or page move borrows the current layout and updates a single
[SelectionMovement](editing/interaction_editing_core/src/core/editing/selection_modifier.rs).
The frame owns the preferred horizontal position and bidi state across
keys. It uses the prepared range for accessibility direction, then
publishes the new endpoints after `selectstart` permits the change
(frame_selection.cc:583–715, selection_modifier.cc:54–1165).

The modifier resolves direction and passes the platform space policy to
[word_navigation](editing/selection/movement/word_navigation/src/lib.rs)
for a forward step. It chooses the focus for a sentence step and the
platform endpoint for a sentence boundary. The same
[sentence_navigation](editing/selection/movement/sentence_navigation/src/lib.rs)
instance handles both. Each child borrows the live position and geometry.
The modifier canonicalizes the result, including its affinity. A null
result stops the move. Word selection and marker expansion still use the
shared [text traversal](editing/interaction_editing_core/src/core/editing/text_segments.rs)
and boundary queries independently of the installed movement engines
(position_units_word.cc:102–281, position_units_sentence.cc:44–205).

The modifier lends [line_navigation](editing/selection/movement/line_navigation/src/lib.rs)
the live geometry, current position, preferred coordinate and direction
for one adjacent line. It also asks this child for logical line edges,
including directional selection extension. The modifier decides
whether a paragraph boundary or page distance ends the walk. The same
child handles each step. If the line is missing, the default child can
look outside an atomic inline or search the flat tree. If a line exists
without a usable caret, it resolves the content boundary instead
(selection_modifier_line.cc:240–682).

A deletion first predicts the range for `beforeinput`. After listeners
run, the typing command reads the live caret and uses the same engine
again. It can move its positions across a paragraph exit, borrowing
fresh geometry for the next step. The
[Page test](../browser/browser/src/page/layout_output_tests/interaction_components/selection_geometry.rs)
reverses a character move and refuses a page move. It also cancels one
deletion and moves the caret during the next. Other cases reject word,
sentence and line moves, expand a word range independently and trace
both phases of word deletion through one injected word engine.

The [parent](editing/selection/interaction_selection/src/geometry.rs)
prepares the local root and reacquires the binding and text settings.
`SelectionPositionContext` carries the document root ID, the binding and
settings. The child sends `SelectionQuery::HitPosition` with a node and
local point or caret policy. The browser checks the active document and
resolves the current layout attachment. The child receives a position
value or no position. The parent checks whether the visible selection
is empty using the current endpoints.

The browser's `ISelectionTextQuery` walks `tree.Ids()` and calls
`tree.Query(id)` once per occurrence to read text node IDs and logical order. Only this read needs a
published paint result for text enumeration. No result is installed in
the interaction constructor.

Containment can start a local hit test, so it runs outside the position
read. Mouse selection and drag borrow the current frame and settings
through `SelectionContainment`. Both preserve geometry errors for their
input handlers. A retained hit treats inaccessible geometry as outside
the selection.

A widget query and a request to scroll the whole range into view both use
`ISelectionEngine::AbsoluteSelectionBounds` with a borrowed `SelectionGeometry`.
For a reveal, the weak frame client checks the source selection after the
node's layout update. The native geometry child updates layout and checks
the active Document before committing the range. It releases the document
borrow and reads `SelectionQuery::AbsoluteBounds` from the same
document without a second layout update. An empty rectangle is a valid
answer. A detached or replaced document yields no result.
A replacement can decline the scroll by returning `None`. To request the
native calculation, call `SelectionGeometryEngine.AbsoluteSelectionBounds(frame)`.
A collapsed caret and a request to show just the extent go through
`ISelectionGeometryEngine::CaretBounds` on the same child. The first reads
the current selection. The second borrows the visible focus resolved after
layout. Neither commits the whole range. Missing geometry skips the scroll.

For a [keyboard context menu](event_handling/interaction_input_frame/src/core/input/event_handler/nonlocated_context_menu.rs),
EventHandler updates layout and requests `ContextMenuSelection` through
the installed selection engine. The geometry child reads both endpoints
in one frame view. Return `Some(NonLocatedSelection::default())` for an
empty selection and `None` for unavailable geometry. EventHandler owns
menu placement and caches the result for this menu only.
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_geometry.rs)
exercise geometry replacement across reflow, document changes, range reveal
and repeated menu requests.

For pointer input the parent checks that the frame has a live selection
and lends the installed pointer child alongside its frame client.
[Mouse and gesture dispatch](event_handling/interaction_input_frame/src/core/input/mouse_selection_frame.rs)
binds one [FrameMouseSelection](editing/selection/pointer/pointer_selection_frame/src/lib.rs)
for the call. The pointer parent and both children share that view. Its
[live positions](editing/selection/pointer/pointer_selection_frame/src/positions.rs)
check the document before resolving a target. A label click or an event
manager can query `CanStartSelectionForTarget` without acquiring gesture state.
The cursor and selection controller share the [node policy](hit_testing/interaction_hit_testing_core/src/core/dom/node_hit_test.rs).
It walks flat-tree ancestors with one current node. A locked ancestor can
request a style update. The caller releases the view first and reads the
updated facts from the same document.
A drag orders the endpoints in the live document. After `selectstart` the
controller rechecks the candidate before publishing it, since a listener
can replace the text node. The [containment hit test](editing/selection/selection_geometry/src/containment.rs)
can run independently of pointer input. The frame services expire when
the manager finishes.

[Pointer geometry](editing/selection/pointer/pointer_selection_frame/src/geometry.rs)
computes word and paragraph boundaries and bidi adjustments through
`PageFrameSelection::WithFlatPositions`. After layout and document validation,
`IEditingPositionQuery::WithFlatTree` borrows the locale and lends an
[IFlatTreeQuery](interaction_query/src/flat_tree.rs). The range child
uses its `IFlatRangeQuery` for Shift-click distances, selectable words,
user-select bounds and whitespace. It walks both sides of a paragraph in
one read. The provider keeps the native iterator and its ancestor offsets
on the stack for the walk. The range child compares each candidate to its
limit and stops the walk as soon as it reaches a boundary. After selectstart,
both endpoints are validated together against the live document. A declined
read is distinct from a valid read that yields no visible selection.

[IMarkerGeometryQuery](interaction_query/src/markers.rs) visits text offsets
in the flat tree. Spelling checks first resolve the parent-anchored DOM
position, and suggestion taps use the range surrounding the caret.
DocumentMarkerController retains the markers and their original groups.
Group bounds use DOM order. An overlapping Glic annotation takes precedence
over a shared highlight anywhere in the word.

Keyboard menu placement, dragging and mouse selection use the same
[selection focus calculation](editing/interaction_editing_core/src/core/editing/editing_position_context/selection_focus_geometry.rs).
[Hit geometry](editing/interaction_editing_core/src/core/editing/editing_position_context/selection_hit_geometry.rs)
supplies the editing boundary rules shared with frame caret placement.

The [controller](editing/selection/pointer/pointer_selection/src/controller.rs) and
[gesture algorithms](editing/selection/pointer/pointer_selection/src/gesture.rs)
borrow that frame for hit geometry and editing. The frame's retained
`SelectionControllerState` owns click flags, extension state and the
original bidi anchor. Calls can reenter through `selectstart` and see
updates to those same cells. The manager collects geometry errors after
the call and restores the focused control's offsets after mouse defaults.

The [range child](editing/selection/pointer/pointer_selection_range/src/lib.rs)
receives the current candidate by value and borrows the target and frame.
It expands `user-select: all`, clamps paragraph selection and appends
trailing whitespace only to ranges. Shift-click and drag adjust the hit
before extending. Drag keeps the anchor fixed. Shift-click uses the
platform direction policy and can move the closer endpoint instead.
[Range geometry](editing/selection/pointer/pointer_selection_frame/src/range_geometry.rs)
measures the two UTF-16 distances with `RangeLength` in one frame read.
Touch selection checks the first character and scans for non-whitespace
directly in `TextIterator`. Neither operation needs a copy of the text.
The range child returns the proposal to the controller
(selection_controller.cc:88–136,162–262,275–413).

The pointer engine lends the same [commit child](editing/selection/pointer/pointer_selection_commit/src/lib.rs)
to each controller. The controller dispatches `selectstart`, checks the
live selection after listeners run and supplies a borrowed flat selection.
The child receives `Place` for clicks and gestures or `Drag` for extension.
Only drag adjusts endpoints at bidi boundaries. Both paths restore the
original anchor when appropriate and skip a redundant write if the visible
selection, handle visibility and direction already match. Release inside
an existing range and a press over a selected subframe can request
`EndTyping`, which publishes the collapse and ends typing directly
(selection_controller.cc:955–1024,1222–1265,1428–1453).

For a trusted `contextmenu`, the [raw target default action](default_actions/interaction_default/src/default_actions_unit.rs)
runs after listeners and respects cancellation. The [event handler](event_handling/interaction_input_frame/src/core/input/event_handler.rs)
reads the mouse fields and drops the event borrow before a fresh
read-only hit test. The hit frame binds its own pointer engine. The
controller preserves an existing selection under the pointer and consults
the frame's editing behavior before selecting a word. This path handles
selection only. Native menu presentation belongs to the host
(node.cc:3426–3431, context_menu_controller.cc:231–241,463–506,
selection_controller.cc:1373–1426).

A script can change the selection between input calls.
`FrameSelection::NotifyEventHandlerForSelectionChange` tells the
[frame client](interaction/src/editing_unit/selection_focus.rs) which
selection changed. The client checks that the frame still owns that
selection after listener reentry. `ISelectionEngine::NotifySelectionController`
then lends the controller state and the new value to the installed child's
`NotifySelectionChanged`. The default child tracks whether the selection
is empty, a caret or a range. This path needs no hit test.
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/pointer_selection.rs)
replace the child during page construction and observe its state through
script changes, mouse press, drag, release, long press and two-finger tap.
A listener that cancels `selectstart` and writes its own range keeps
that range when the mouse handler resumes. An injected range engine can
hold a Shift-click at the original caret or collapse a long-pressed word
at its end. Replacing just the commit child
lets the test suppress the final write while keeping the input handlers live.
An autoscroll tick reuses the drag's controller. A press on an iframe
reaches the parent controller first and the child's own controller next.

Widget handle input and cursor-control gestures enter `ISelectionEngine::MoveHandle`.
The parent skips range adjustments while handles are hidden. A caret
gesture can show them. `ISelectionHandleEngine::Resolve` borrows the live
frame for one call. It can keep the current selection, clear it, or return
new endpoints. The parent checks that the original frame still owns its
Document before committing the result with the usual typing and focus
effects. Moving just the extent preserves the anchor even when crossing it.

The [frame](editing/interaction_editing_core/src/core/editing/local_frame_selection.rs)
updates layout before mapping viewport coordinates. Handle movement and
drag caret placement share the same boundary-aware hit test. The drag
caret retains its own range without going through the handle engine.
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_handles.rs)
send all three edits through `PageHostInput`, substitute the resolver and
read the actual DOM endpoints. A cursor-control scroll sequence updates
the same caret through widget gesture dispatch.

`SelectionEngine::BindDocument` pairs one Document, frame binding and
layout editing state in `FrameSelectionHost`. The parent calls
`ISelectionFocusEngine::BindFrame` with this host before it creates
`FrameSelection`. The returned [frame effects](editing/selection/selection_focus/src/frame_selection_focus.rs)
update the caret, focus styles, selection paint and parent frame selection.
The parent then connects the [Document callbacks](editing/selection/interaction_selection/src/focus_actions.rs)
before publishing the binding. An input call borrows
`FrameSelection`. A saved anchor retains it to identify its original
Document after navigation. The frame client and focus actions can
detach independently, so links back to them stay weak.

`FrameSelection` orders typing, focus, scrolling and notifications on
that same instance. A new selection clears the cached DOM Range. A handle
change preserves it. Layout owns selection bounds.

During a synchronous DOM write, `ObservedDocument` checks the frame's
Document identity without borrowing the owner again. If a DOM selection
exists, `SelectionEngine::ApplyMutation` lends the writer's Document and
both endpoints to `ISelectionMutationEngine`. The child sees the removed
node while it still has a parent. It can leave either position unchanged.
The parent keeps the original affinity and chooses how to commit the result.

[SelectionEditor](editing/interaction_editing_core/src/core/editing/selection_editor.rs)
moves an explicit API Range with the endpoints, invalidates a derived visible
range and refreshes the active control's offsets. A text replacement, split
or merge queues `selectionchange` only when the positions changed. Removal
updates the caches silently (selection_editor.cc:226–247,360–524).
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_ranges.rs)
exercise the installed child across `splitText`, `normalize` and removal,
including a policy that keeps existing offsets after a text replacement.
[Endpoint tests](editing/selection/selection_mutation/tests/endpoints.rs)
cover a backward selection at a UTF-16 split and removal across a shadow root.

When requested, `WillSet` closes typing or clears the typing style before
the unchanged-selection check. `DidSet` follows the other notifications
(frame_selection.cc:253–465). Until the first edit the default engine
only records whether the next kill should start a new sequence
(editor.cc:705–713). A frame without an editor still restores cached
control offsets and reads keyboard and scrolling preferences from the page.

Native calls and Document bindings share `IEditingEngine::Command`.
The [Document entry](editing/interaction_editing/src/document.rs) resolves
a canonical command and lends an `EditorCommandContext` to the installed
`IEditorCommandEngine` (document_exec_command.cc:53–93, 126–150).
Queries use the same instance and remain available during value conversion.
Only execution enters the recursion guard and event queue. The editor
resolves the value once after identifying the HTML sink and checks that
the Document still owns the frame before applying the command. Queued
events drain before the recursion guard is released.

The shared [command IDs](editing/interaction_editing_core/src/core/editing/commands/command.rs)
keep Blink's histogram numbers and case-insensitive names. Raw keydown
uses the ID to defer text insertion until a character arrives. Only the
default `EditorCommandEngine` reads its [dispatch table](editing/commands/editor_commands/src/table.rs)
(editor_command.cc:1462–1985). It resolves source, availability, state,
value and execution independently for each ID. A replacement receives
the original ID without consulting that table. The frame host matches
only `FrameHostCommand` operations, including the six scrolling bindings.

The [keyboard entry](editing/interaction_editing/src/keyboard.rs) consumes
the widget commands once and stops at the first refusal. If any command
succeeded, the editor marks the key handled. Otherwise it lends the key
and a synchronous command callback to the installed
[editor_keyboard](editing/keyboard/editor_keyboard/src/lib.rs) engine
(editor_key_bindings.cc:46–135). Both routes use the same command instance.
Only an interpreted binding supplies the triggering KeyboardEvent.

The keyboard engine reads the writing mode and asks
[key_bindings](editing/keyboard/key_bindings/src/lib.rs) for an
`EditingCommandType`. Raw keydown defers insertion. The engine releases
the event borrow before calling `EditorKeyboardContext::Execute`. After
a refused character binding it checks character eligibility and lends
the key's UTF-16 text to
[character_input](editing/keyboard/character_input/src/lib.rs). That child
checks the active EditContext or current focus and selection, then sends
`beforeinput`. Cancellation consumes this character. An accepted character
goes to the EditContext or through the normal TextEvent path.

The [default command engine](editing/commands/editor_commands/src/execute.rs)
checks the descriptor and dispatches to editing algorithms on the frame's
existing selection and undo stack (editor_command.cc:2096–2198).
The [Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/editor_commands.rs)
exercise a replacement across script reentry, successive key events,
conversion failure and a native SelectAll. A separate test replaces the
keyboard parent and both children, checking widget precedence, rebinding,
character fallback and cancellation in the same focused control.

The [command parent](editing/commands/editor_commands/src/execute.rs) keeps
the same `IStyleCommandEngine` for Document state, value and execution and
for widget and interpreted commands. It dispatches cancelable `beforeinput`
for applicable bindings and checks that the selection and Document survived
reentry before calling the child (editor_command.cc:2096–2198). List state
and `formatBlock` values use the DOM directly (editor_command.cc:1330–1457).

The [style child](editing/commands/style_commands/src/lib.rs) reads live
computed declarations and maps a command to a CSS edit. `AlignRight` and
`JustifyRight` apply the same alignment. Only `JustifyRight` is available
through Document and answers the alignment state query. Paragraph alignment
uses block properties even at a caret (editor_command.cc:303–321,737–771).
The shared [selection edit](editing/interaction_editing_core/src/core/editing/commands/style_edit.rs)
resolves toggles, preserves the frame's typing style and applies changes
through the existing composite command and undo stack. CSS values move
into the edit. No DOM subtree or selection snapshot crosses the child
interface. [Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/style_commands.rs)
exercise a replacement, cancellation, the default alignment path and undo.

The [command parent](editing/commands/editor_commands/src/lib.rs) owns one
[block formatting engine](editing/commands/block_formatting/src/lib.rs).
It lends that instance to the list and format children through
`ParagraphCommandContext`. Each edit provides a borrowed
[range formatter](editing/interaction_editing_core/src/core/editing/commands/block_formatting.rs)
and moves the original endpoints into the call. The default engine prepares
the selection, records its editable scope and restores the endpoints after
the edit. The formatter invokes the shared paragraph walk for indent and
`formatBlock`. Outdent instead handles the entire prepared region inside
the same transaction (apply_block_element_command.cc:61–302).
[Text splits](editing/commands/block_formatting/src/split.rs) adjust
positions as the walk crosses preserved line breaks (lines 304–497).
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/block_formatting.rs)
exercise one replacement through both families, cancellation and undo.
A backward selection ending at the start of the next paragraph leaves
that paragraph untouched.

[Structural commands](editing/interaction_editing_core/src/core/editing/frame_editing/typing/structural/positions.rs)
borrow the frame's positions for the duration of each read. Navigation
specifies whether it can cross an editing boundary. For edge checks the
command derives the boundary from the original DOM position, then compares
both visible positions in the same layout. The paragraph test requires a
visible position. The block comparison used by editing utilities accepts
two null positions (visible_units_paragraph.cc:161–183,
editing_commands_utilities.cc:866–879).

[Block formatting](editing/commands/block_formatting/src/lib.rs) and
[list insertion](editing/commands/list_commands/src/insert.rs) record both
[visible indices](editing/interaction_editing_core/src/core/editing/editing_position_context/structural_geometry.rs)
in one read before mutation. After layout the formatter resolves an ordered
pair within the same scope. Lists can recover a detached endpoint while
keeping the other endpoint connected. Paragraph transfers count object
replacement characters separately. `IParagraphQuery` keeps these iteration
policies distinct (editing_utilities.cc:1561–1587,1632–1648).
[Style ranges](editing/interaction_editing_core/src/core/editing/editing_position_context/apply_style_geometry.rs)
restore both endpoints in one walk, including shadow-root text.

The [list child](editing/commands/list_commands/src/lib.rs) handles list
state and both list toggles, indent and outdent. The parent derives list
values from the same state query (editor_command.cc:347–380,1373–1379).
The frame lends a [paragraph edit](editing/interaction_editing_core/src/core/editing/commands/paragraph_editing_context.rs)
the live selection and composite command. When outdent removes a list
item, it calls the list algorithm inside that edit, preserving a single
undo step (indent_outdent_command.cc:279–484). Block formatting shares
[paragraph iteration](editing/interaction_editing_core/src/core/editing/commands/paragraph_iteration.rs)
without depending on the list child.
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/list_commands.rs)
cover replacement, cancellation, mixed list selections and undo.

The [format child](editing/commands/format_commands/src/lib.rs) keeps
`formatBlock` lookup and execution on one tag set (format_block_command.cc:160–195).
It borrows the same paragraph transaction as list commands. Undo restores
the DOM selection for markup edits and the visible selection for list edits.
[Inline edits](editing/commands/format_commands/src/inline.rs) reuse the
existing style algorithms. A caret link shares its UTF-16 URL among the
attribute edit, inserted text and input event (create_link_command.cc:41–84).
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/format_commands.rs)
exercise a replacement, cancellation, formatting and undo.

The [fragment child](editing/commands/fragment_commands/src/lib.rs) receives
the converted command value after the parent's event and document checks.
HTML goes through the installed `IMarkupImportEngine`. Images and horizontal
rules use typed requests so that attribute values never pass through the parser.
The document returns a `dom::Node` handle. The frame resolves it in the
current arena and inserts the fragment through ReplaceSelection. The DOM command returns the apply
result (insert_commands.cc:65–74). A replacement aborted by the child
returns false before the frame publishes input or registers an undo step.
A successful replacement may have no text payload. The
[replacement tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_replacement.rs)
exercise an abort followed by another edit on the same instance.
For HTML in an input, the frame inserts the fragment's text through
InsertText (insert_commands.cc:116–133).
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/fragment_commands.rs)
cover independent substitution, rich insertion and text controls.

The [movement child](editing/commands/move_commands/src/lib.rs) receives
the original command ID from the parent. It maps directional, word,
line and page bindings to FrameSelection operations. Arrow commands can
return unhandled at a boundary to allow scrolling (move_commands.cc:113–164,
189–661). [Widget tests](../browser/browser/src/page/layout_output_tests/interaction_components/move_commands.rs)
cover a replacement, interpreted arrows and cancelable `selectstart`.
[Page movement](editing/commands/move_commands/src/page.rs) computes the
step from the focused box and viewport with `ScrollUtils` (move_commands.cc:65–112).
The frame lends [live positions and its installed modifier](editing/interaction_editing_core/src/core/editing/local_frame_selection.rs)
to page moves, ordinary moves, deletion and
[beforeinput target ranges](editing/interaction_editing_core/src/core/editing/commands/local_editor_commands/editor_target_ranges.rs)
(editor_command.cc:221–259). A layout read ends before event dispatch or
selection publication.

The [selection command child](editing/commands/selection_commands/src/lib.rs)
receives SelectAll, Unselect, granularity expansion, mark commands and
transpose. Both command children borrow the same frame selection used by
pointer input and DOM Selection. Availability and execution both read
[SelectAll facts](editing/interaction_editing_core/src/core/editing/editing_position_context/selection_focus_geometry.rs)
from the active frame (editor_command.cc:1320–1364, frame_selection.cc:1049–1130).
The frame retains the mark. The browser lends the current text settings
and prepared layout to [ISelectionCommandQuery](interaction_query/src/commands.rs)
through `SelectionQuery::CommandPositions`. The command chooses the
granularity and [combines normalized ranges with the mark](editing/commands/selection_commands/src/mark.rs).
The [position provider](editing/interaction_editing_core/src/core/editing/editing_position_context/command_query.rs)
keeps the original DOM anchor types and uses the same DOM ordering as
cross-node marker groups (editor_command.cc:325–342,382–396).

[Transpose](editing/commands/selection_commands/src/transpose.rs) borrows an
`IVisibleCaretQuery`. The command decides how far to step and rejects
cross-paragraph ranges. The provider preserves affinity and editing boundaries.
It reads the rendered text into a two-unit UTF-16 buffer and stops on overflow.
The command releases the read before `beforeinput`, validates the attached
document and resolves the range and text again before applying the edit
(editor_command.cc:964–1037).
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_commands.rs)
exercise child replacement, the retained mark and listener reentry.

The [deletion child](editing/commands/delete_commands/src/lib.rs) borrows
the live frame after the [parent](editing/commands/editor_commands/src/execute.rs)
has checked cancellation, document identity and EditContext. Menu Delete
requires a range and sends the deleted text to the kill ring. DOM Delete
and ForwardDelete can edit at the caret without updating the ring or
scrolling the selection into view (editor_command.cc:430–539,693–716,
1236–1249). DeleteToMark stays with the mark commands. It uses the same
range operation as menu Delete after combining the mark and selection.

[Yank](editing/commands/delete_commands/src/yank.rs) dispatches its own
`beforeinput` with the native text. Only YankAndSelect reads the ring again
after dispatch and layout (editor_command.cc:1065–1120).
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/delete_commands.rs)
exercise replacement, cancellation, caret changes, undo and native ring reads.

The [typing child](editing/commands/typing_commands/src/lib.rs) decides
when a binding sends a cancelable TextEvent and when a DOM command edits
the current selection directly (insert_commands.cc:88–95,160–198,218–234).
`ITextInputEngine` still runs TextEvent defaults. When InsertHTML targets
an input, the parent lends the fragment child a synchronous insertion
function bound to the same typing child. It accepts the fragment's UTF-16
slice without a round trip through UTF-8 or another command event
(insert_commands.cc:116–133).
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/typing_commands.rs)
cover the binding, DOM and fragment paths.

The [history child](editing/commands/history/history_commands/src/lib.rs) answers
availability and supplies the pending step's editable root when enabled
(editor_command.cc:1294–1300,2096–2135). Only the target ID crosses back
to the parent. After listeners run, the command lends the injected
[replay engine](editing/commands/history/history_replay/src/lib.rs) a
[live frame context](editing/interaction_editing_core/src/core/editing/frame_editing/history.rs)
(editor_command.cc:803–809,1041–1047). A replacement can decline before
`WithStep` without closing typing or consuming the pending entry.

The default implementation closes typing and takes the current step
(undo_stack.cc:44–93). It visits the original commands in reverse for undo
and in order for redo. It fixes the count at entry and retains one command
at a time, allowing callbacks to edit without holding a borrow on either
collection. It queues edit events, restores the selection and registers
the same step on the opposite stack (undo_step.cc:46–136).
[Command tests](../browser/browser/src/page/layout_output_tests/interaction_components/history_commands.rs)
replace the parent on an empty stack.
[Replay tests](../browser/browser/src/page/layout_output_tests/interaction_components/history_replay.rs)
keep that parent and replace only its child.

The same `EditorCommandEngine` handles middle-click paste. After mouseup,
SelectionController checks the target, frame focus and settings before
requesting `PasteGlobalSelection` (selection_controller.cc:1274–1318).
A frame without an editor leaves the command unhandled.

The [command parent](editing/commands/editor_commands/src/availability.rs)
checks the source, permissions and live activation before lending the
command to `IClipboardCommandEngine`. A disabled action can still dispatch
a clipboard event when the descriptor permits it. The parent checks
permission again after the probe, since listeners can consume activation.
The [clipboard child](editing/commands/clipboard_commands/src/lib.rs)
owns event cancellation and [paste format selection](editing/commands/clipboard_commands/src/paste.rs).
Each paste borrows the frame and owns one snapshot. For a rich target it
tries sanitized HTML, PNG and finally plain text converted to a fragment.
The menu/key path passes its `beforeinput` DataTransfer to the fragment
TextEvent. Document paste skips `beforeinput` and supplies no transfer
(clipboard_commands.cc:486–639, text_event.cc:51–61). The frame resolves
the event target again after script runs. The installed `ITextInputEngine`
performs the default insertion on the same selection and undo stack.

`PageFrameSelection::CanEditRichly` only queries the visible anchor.
DragController and ClipboardCommands share the
[clipboard target and text algorithms](editing/interaction_editing_core/src/core/editing/editing_position_context/clipboard_geometry.rs).
The [command dispatcher](editing/interaction_editing_core/src/core/editing/commands/local_editor_commands.rs)
releases keyboard state before layout. A menu command resolves selection
focus and the ordered start container during one layout read. DOM commands
and drag deletion supply their own focus policy (clipboard_commands.cc:177–219).
The read ends before dispatch, so a listener that moves the selection during
`beforecopy` can change the target of `copy`. Drag, clipboard and DOM
Selection read rendered UTF-16 text through `PageFrameSelection::SelectedTextForClipboard`.
Only the result outlives the borrowed positions.
The [Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/clipboard_commands.rs)
replace the clipboard child to verify permissions and routing. The default
child also runs against a frame clipboard host, with a text input observer
that forwards the original event to the native editor.

The selection parent checks Document identity before asking
`IDOMSelectionEngine` for directional endpoints or the primary range.
The native child validates the projected boundary points against the live
Document. For a script write, FrameSelection
commits the explicit Range after updating the endpoints and before running
focus callbacks (dom_selection.cc:76–95). A nested write owns the result.
Clearing the selection uses the same path as `removeAllRanges()`.

Mouse focus and positioned label clicks ask the installed
`ISelectionEngine::IsRange` about the same live Document. If a label
click may start a selection, `CanStartSelection` checks the target after
the label updates style and layout. The native implementation uses the
prepared geometry when available and the live frame otherwise.
For this check the parent compares the live endpoints in `SelectionState`.
If they do not form a range, it asks `ITextControlSelectionEngine` for
the active control's cached offsets.

Form reset and history restoration notify `ISelectionEngine::DidResetControlValue`
when the value changes. `TextControlSelectionEngine`
collapses the cached range at the new inner editor length in UTF-16 units.
It leaves focus and the active control alone. Neither range reads nor
reset notifications require a native Editor.

Script and spin-button actions reach the installed
`ISelectionEngine::SetControlRange` with a borrowed `ControlSelectionContext`.
It identifies the Document, node and caller. The native implementation
shares `ITextControlSelectionEngine::SetSelectionRange` with focus restoration.
It clamps UTF-16 offsets using the inner editor's text runs. An unfocused
control updates its own cache. A focused control captures the previous
endpoints before updating the cache and publishing through FrameSelection.
Only the binding and restore paths enqueue `select` for a changed range
(text_control_element.cc:485–496, 576–639, 871–875).

`SelectionFocusActions` keeps a single weak link to the installed control
and focus engines. It skips `kNone`. A control first restores or resets
its offsets through the same child that serves script writes. The parent
then lends `SelectionFocusTarget` to the focus engine. A text field can
scroll its box before revealing the selection. A textarea only reveals
the selection. Ordinary elements go straight to the
[Element algorithm](editing/selection/selection_focus/src/element.rs).
`preventScroll` suppresses scrolling while keeping the selection update.
[Page tests](../browser/browser/src/page/layout_output_tests/interaction_components/selection_ranges.rs)
cover foreign Documents, backward selection across a surrogate pair,
declined writes, form reset, spin-button defaults, frame identity and the
order of control restoration and focus callbacks.

The observer borrows the writer's Document to resolve the event target.
`FrameEventTasks` coalesces pending `selectionchange` events by target and
releases the pending bit before dispatch so a listener can schedule another
change. The event bubbles from a text control. A Document dispatches a
non-bubbling event. Neither event is cancelable or composed.

The host keeps one weak `ISelectionFrameClient` for access to the live
frame. The caret and LayoutSelection update their own state directly.
Element and text control focus work without default actions.

When selection enters or leaves an editable block with text overflow,
`SelectionEditor` changes its focus flag synchronously. It posts the
changed block's node ID on that Document's internal-default runner
(selection_editor.cc:172–212). The task upgrades a weak host and asks
Layout to resolve the block again and invalidate its cached child layouts.
No LayoutObject pointer survives the selection transaction.

`interaction_editing_core` keeps the Blink classes at their `core/editing`
paths. Other branches import them through `interaction_editing`.
The core reads the live Document directly for DOM-only editing work (text
and element fragments, EditingStrategy traversal, selection focus),
and reads resident LayoutObjects through the `layout` facade
(`core/editing/editing_position_context`), as `interaction_scrolling` does.
For clipboard and drag markup, the browser's `EditingMarkupHost` and the
staging document's `MarkupSanitizationLifecycle` lend their clean document,
layout output and style queries to a synchronous `MarkupWriter`. The selected
exporter performs the serialization walks. The importer owns staging and cleanup.
Element::IsFocusable, which SelectionHasFocus and FrameCaret read, comes
from `interaction_focus` (Editing → Focus).

| Rust module | Chromium sources |
| --- | --- |
| `core/editing/editor.rs` | `core/editing/editor.{h,cc}` keyboard/text default-action ranges |
| `core/editing/frame_selection.rs` | `core/editing/frame_selection.{h,cc}` selection mutation ranges |
| `core/editing/selection_controller.rs` | `core/editing/selection_controller.h` shared state and event types |
| `editing/selection/selection_handles/src/lib.rs` | `core/editing/frame_selection.cc` and `granularity_strategy.cc` caret placement and range extension |
| `editing/selection/pointer/pointer_selection/src/{controller,gesture}.rs` | `core/editing/selection_controller.cc` mouse and gesture algorithms |
| `editing/selection/selection_geometry/src/containment.rs` | `core/editing/frame_selection.cc:931-970` read-only hit and visible endpoints |
| `editing/selection/pointer/pointer_selection_frame/src/geometry.rs` | `core/editing/selection_controller.cc` resident range reads, iteration and spelling hits |
| `editing/selection/pointer/pointer_selection_frame/src/range_geometry.rs` | `core/editing/selection_controller.cc:372-413,749-826` text distances and touch word checks |
| `editing/selection/pointer/pointer_selection_frame/src/positions.rs` | `core/editing/selection_controller.cc` flat selections and live node queries |
| `editing/selection/pointer/pointer_selection_frame/src/lib.rs` | `core/editing/selection_controller.cc` call-scoped frame and service access |
| `editing/selection/pointer/pointer_selection_range/src/lib.rs` | `core/editing/selection_controller.cc` user-select, word boundaries and range extension |
| `editing/selection/pointer/pointer_selection_commit/src/lib.rs` | `core/editing/selection_controller.cc` pointer selection writes and bidi anchor restoration |
| `editing/ime/input_method/src/{controller,frame,range,selection}.rs` | `core/editing/ime/input_method_controller.{h,cc}` composition and commit ranges |
| `editing/ime/composition_markers/src/{lib,spans}.rs` | `core/editing/ime/input_method_controller.cc` marker operations and `ime_text_span.cc` |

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
| `default_actions/select/select_control/src/selection.rs` | `core/html/forms/select_type.cc` common SelectType option traversal |
| `default_actions/select/menu_list_selection/src/lib.rs` | `core/html/forms/select_type.cc` MenuListSelectType keyboard, selection, label style and accessibility |
| `default_actions/select/select_control/src/element.rs` | `core/html/forms/html_select_element.cc` keyboard handling, form reset and history |
| `default_actions/select/list_box_selection/src/lib.rs` | `core/html/forms/select_type.cc` list-box ranges, keyboard, touch and mouse selection, change notifications |
| `default_actions/select/option_selection/src/lib.rs` | `core/html/forms/html_option_element.cc` and `option_list.cc` activation, directional focus and page keys |
| `default_actions/select/select_popup/src/lib.rs` | `core/html/forms/select_type.cc` menu opening, refresh, selection and dismissal |
| `default_actions/input_values/src/` | HTML parser idioms, StepRange, DateComponents and typed input values |
| `default_actions/picker/picker/src/` | File and color picker assembly, activation, reply and drop routing |
| `default_actions/picker/file_picker/src/` | FileInputType chooser and drop processing |
| `default_actions/picker/color_picker/src/` | ColorInputType chooser and ColorChooserClient |
| `default_actions/anchor/src/` | HTMLAnchorElementBase, HTMLAreaElement, anchor utilities and target admission |
| `default_actions/navigation_request/src/` | FrameLoadRequest, ResourceRequest and navigation policy |
| `default_actions/range_input/src/` | RangeInputType keyboard stepping |
| `default_actions/keyboard_default/src/` | KeyboardEventManager default actions for DOM keys |
| `default_actions/spin_button/src/` | SpinButtonElement and TextFieldInputType spin button defaults |
| `default_actions/temporal_input/src/` | MultipleFieldsTemporalInputTypeView, DateTimeEditElement and field state |
| `default_actions/interaction_type_ahead/src/lib.rs` | `core/html/forms/type_ahead.{h,cc}` incremental search |
| `core/html/forms/step_range.rs` | `core/html/forms/step_range.{h,cc}` |

Owning element default-handler ranges:

- `core/html/html_element.rs`
- `core/html/forms/html_input_element.rs`
- `core/html/forms/html_button_element.rs`
- `default_actions/activation/activation/src/lib.rs` (target selection and input hooks)
- `default_actions/activation/checkable_activation/src/lib.rs` (checkbox and radio clicks)
- `default_actions/activation/label_activation/src/lib.rs` (HTMLLabelElement)
- `default_actions/activation/keyboard/keyboard_activation/src/lib.rs` (HTMLElement and InputTypeView keyboard activation)
- `default_actions/activation/keyboard/radio_navigation/src/lib.rs` (RadioInputType arrow navigation)
- `default_actions/interaction_default/src/default_actions_unit/default_event_handler/keyboard.rs` (live frame operations)
- `default_actions/interaction_default/src/default_actions_unit/default_event_handler/label.rs` (live frame operations)
- `default_actions/activation/summary_activation/src/lib.rs` (HTMLSummaryElement)
- `default_actions/interaction_default/src/default_actions_unit/default_event_handler/summary.rs` (live frame operations)
- `default_actions/popup/popover_invoker/src/lib.rs` (HTMLFormControlElement popover target)
- `default_actions/popup/details_toggle/src/lib.rs` (HTMLDetailsElement toggle tasks)
- [HTMLDetailsElement DOM owner](../dom/dom_node/src/persistent_document/html_details_owner.rs) (slots and group exclusivity)
- `core/html/forms/html_form_element.rs`
- `default_actions/interaction_default/src/core/html/forms/html_select_element.rs` (form data and missing values)
- `default_actions/interaction_default/src/select_frame.rs` (event dispatch and frame effects)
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

For a pointer resize (paint_layer_scrollable_area.cc:2442–2515), Layout
plans pixel lengths. The [scroll controls engine](event_handling/interaction_scroll_controls/src/controls.rs)
asks the document's [Style query](../style/style/src/engine/queries.rs)
for the next inline declaration. It releases the view before sending the
DOM mutation. The second dimension reads the declaration left by the first.
The frame updates its lifecycle after both dimensions.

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
native scrollbar controls in `interaction_scroll_controls` (D2).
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

