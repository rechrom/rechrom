//! Backward edges from the Window area to its Page (crates/script/webapi/README.md
//! "Doors only for backward edges"). Each door is a narrow typed value or
//! callback the facade wires to a `WebApiEffect` or a `DOMBindingsHost`
//! entry; nothing here names Page state.
//!
//! - Navigation: Location::SetLocation requests a navigation and
//!   Location::reload a reload of the Window's frame (`LocationNavigator`,
//!   surfaced as `WebApiEffect::Navigate`).
//! - Animation ticks: ScriptedAnimationController reports the frame time to
//!   the document's animation timeline (`AnimationTick`, surfaced as
//!   `WebApiEffect::AnimationTick`).
//! - Task posting: Page releases the Window borrow before registering its
//!   deferred task owners (`TaskRegistrationFlusher`).
//! - Viewport scrolling: CSSOM View's Window branch reads the layout
//!   viewport and writes programmatic scrolls (`ReadViewportScroll`,
//!   `WriteViewportScroll`), installed through the facade's
//!   `DOMBindingsHost`. Its fallback, the Element scroll door
//!   `DOMBindingsHost::write_scroll`, stays with the DOM side.
//!
//! - History: History's frame edge (`NavigationApiEnvironment`: fully active,
//!   the current HistoryItem, back/forward length, traversal, the document
//!   URL, CanChangeToUrlForHistoryApi, the navigate event and the URL and
//!   history update steps) is implemented by the Page
//!   (browser/src/page/navigation_api.rs) and held by interaction's
//!   History, which `history::HistoryBinding` borrows. The binding itself
//!   names no Page state.
//!
//! Document focus (`DocumentFocusState`, Document.hasFocus/activeElement)
//! stays on the DOM side's `DOMBindingsHost`: Blink answers it from
//! Document/FocusController, not LocalDOMWindow.

use foundation::LayoutOffset as Offset;
use javascript::javascript_runtime::HostObjectId;
use std::{cell::RefCell, rc::Rc};

/// History's LocalFrame / DocumentLoader edge (core/frame/history.cc's
/// DomWindow()->GetFrame() calls), implemented by the Page.
pub use interaction::navigation::NavigationApiEnvironment;

/// Navigation is handed to the embedder; it must start after active script returns.
#[derive(Clone, Debug)]
pub struct LocationNavigation {
    pub url: String,
    pub referrer: String,
    pub replace_history: bool,
    /// Location::reload (location.cc:262-272): LocalFrame::Reload(kReload)
    /// of the Window's own frame instead of a navigation to `url` (which is
    /// then the Document's URL).
    pub reload: bool,
}
/// Location::SetLocation's FrameLoader request (kStandard or
/// kReplaceCurrentItem), or Location::reload's LocalFrame::Reload (kReload),
/// delivered to Page as `WebApiEffect::Navigate`.
/// `runtime` is the calling script's (the incumbent Window's ScriptState)
/// when the setter runs outside the Window's borrow: LocalFrame::Navigate
/// then runs FrameLoader::StartNavigation synchronously in it (navigate
/// event, same-document commit; location.cc:335-342,
/// frame_loader.cc:778-819).
pub type LocationNavigator =
    Rc<dyn Fn(LocationNavigation, Option<&mut dyn javascript::javascript_runtime::JavaScriptHostRuntime>)>;

/// The animation-timeline tick ScriptedAnimationController issues before
/// running frame callbacks (DOMHighResTimeStamp milliseconds).
pub type AnimationTick = Rc<RefCell<Box<dyn FnMut(f64)>>>;

/// Releases the Window host borrow before Page registers its deferred Rust
/// ownership adapters. Source EnqueueTask itself remains synchronous.
pub type TaskRegistrationFlusher = Rc<dyn Fn()>;

/// Immutable values from the current layout viewport, in LayoutZoomFactor
/// coordinates. This does not expose a LayoutObject, scroll area or Page.
#[derive(Clone, Copy, Debug)]
pub struct ViewportScrollState {
    pub target_node_id: HostObjectId,
    pub offset: Offset,
    pub minimum: Offset,
    pub maximum: Offset,
    pub layout_zoom_factor: f64,
    pub smooth_behavior: bool,
    pub snap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportScrollBehavior {
    Instant,
    Smooth,
}

/// The Window's current Document (LocalDOMWindow::document(),
/// core/frame/local_dom_window.h; a reused Window gets its new Document in
/// DocumentLoader::CommitNavigation -> LocalDOMWindow::ClearForReuse, and
/// the facade replaces this handle with it). The Window's own members read
/// and write the Document state they need through it, typed, instead of
/// calling the Document's bindings by member name.
pub trait WindowDocument {
    /// ExecutionContext::IsSecureContext, including the ancestor check
    /// in SecurityContext::SetSecurityOrigin (security_context.cc:117-140).
    fn IsSecureContext(&self) -> bool;
    /// Serialized security origin of the active document (including inherited
    /// and opaque origins), independent of the document URL.
    fn Origin(&self) -> String;
    /// LocalDOMWindow::GetViewportSize in CSS pixels when page scale
    /// determines the main frame's dimensions.
    fn ViewportSize(&self) -> Option<(i32, i32)>;
    /// LocalDOMWindow::scrollX / scrollY (local_dom_window.cc): the layout
    /// viewport's scroll offset on one axis, after the style/layout update.
    fn ViewportScrollOffset(&self, axis_x: bool) -> f64;
    /// LocalDOMWindow::scrollTo / scrollBy's write
    /// (`viewport_scroll::ResolveViewportScroll`). `Err` carries the
    /// message of a refused request.
    fn ScrollViewport(
        &self,
        relative: bool,
        left: Option<f64>,
        top: Option<f64>,
        behavior: &str,
    ) -> Result<(), String>;
    /// Document::domain (core/dom/document.cc): the origin's domain.
    fn Domain(&self) -> String;
    /// Document::setDomain's write once the Window checked the new value
    /// against its Location (SecurityOrigin::SetDomainFromDOM).
    fn SetDomain(&self, domain: String);
    /// Document::cookie (document.cc:6846-6874): the CookieJar's cookie
    /// string, or the SecurityError a Document whose origin cannot access
    /// cookies throws.
    fn Cookie(&self) -> javascript::javascript_runtime::HostResult;
    /// Document::setCookie (document.cc:6876-6901): CookieJar::SetCookie, or
    /// the same SecurityError.
    fn SetCookie(&self, value: &str) -> javascript::javascript_runtime::HostResult;
    /// Document::CookiesEnabled (document.cc:6903-6910), which
    /// NavigatorCookies::cookieEnabled reads.
    fn CookiesEnabled(&self) -> bool;
}

/// LocalDOMWindow updates style/layout before reading the layout viewport;
/// the embedder returns current DOM-owned offsets.
pub type ReadViewportScroll = Box<dyn FnMut() -> Option<ViewportScrollState>>;
/// Programmatic viewport scrolls retain their behavior so Page can route
/// smooth requests through the translated Chromium animation curve.
pub type WriteViewportScroll = Box<dyn FnMut(HostObjectId, Offset, ViewportScrollBehavior)>;
