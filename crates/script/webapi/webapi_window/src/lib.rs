//! WebAPI Window area (Blink core/frame): the native members of one
//! LocalDOMWindow that the facade's Window bindings dispatch to
//! (crates/script/webapi/README.md). Phase R moved them here from
//! crates/script/webapi/webapi/src/window_bindings.rs and
//! dom_bindings/viewport_scroll.rs on the existing host-call glue.
//!
//! - `bindings` (wave B1): the generated interfaces of `idl/` (Chromium's
//!   location, navigator + mixins, plugin / MIME type arrays and screen
//!   `.idl` files) and the selection of the Window-owned object that
//!   implements them; the facade's Window bindings route their generated
//!   members here.
//! - `location`: Location attributes, Location::SetLocation (the generated
//!   `LocationImpl`) and History's same-origin URL update.
//! - `history`: History (the generated `HistoryImpl`) over interaction's
//!   History and the Window's History owner slot (prepared; the bootstrap
//!   History class still answers script).
//! - `navigator`: Navigator, its empty plugin arrays, Screen (the generated
//!   `NavigatorImpl`, `PluginArrayImpl`, `MimeTypeArrayImpl`, `ScreenImpl`).
//! - `navigator_ua`: NavigatorUAData (`navigator.userAgentData`, the
//!   generated `NavigatorUADataImpl`) over the embedder's UserAgentMetadata.
//! - `chrome_object`: the embedder's `window.chrome` object (Chrome's
//!   renderer: chrome.loadTimes / chrome.csi and the extension system's
//!   chrome.app as an ordinary web page sees them).
//! - `viewport`: inner/outer size, devicePixelRatio, media preferences and
//!   matchMedia.
//! - `media_query_list`: MediaQueryList (the generated
//!   `MediaQueryListImpl`) and the Window's MediaQueryMatcher (routed by the
//!   facade's Window store).
//! - `viewport_scroll`: CSSOM View's Window scroll conversion.
//! - `timers`: DOMTimer (setTimeout / setInterval).
//! - `scripted_animation`: ScriptedAnimationController and its
//!   FrameRequestCallbackCollection (requestAnimationFrame).
//! - `task_queue`: the Window's host task source.
//! - `performance`: the Window clock, Performance time origin and Event
//!   Timing records, and the PerformanceTimeline (the native object of
//!   `window.performance` in the facade's Window store), entries,
//!   PerformanceObserver and the generated `Performance*Impl` traits.
//! - `scripted_idle_task_controller`: requestIdleCallback /
//!   cancelIdleCallback (generated Window members) and IdleDeadline
//!   (prepared).
//! - `storage`: localStorage / sessionStorage areas (the generated
//!   `StorageImpl`; prepared).
//! - `base64`: UniversalGlobalScope btoa / atob (the generated Window
//!   members).
//! - `crypto`: the Window's Crypto, the Window-owned CRYPTO object
//!   (randomUUID is the generated `CryptoImpl` member; getRandomValues is
//!   window_webidl.js script, see `CheckRandomValuesView`).
//! - `doors`: the backward edges to Page (navigation, animation ticks, task
//!   registration, viewport scrolling).
//! - `window_global`: LocalDOMWindow's own state (`WindowGlobalScope`) and
//!   the dispatch of a host call on the realm global to the generated
//!   Window members, the Window-owned platform objects and the realm's
//!   fixed globals; the facade's realm global host delegates to it.
//!
//! It names `webapi_bindings`, value roots and its upstream engines
//! (`style`, `interaction`), never `webapi` or another `webapi_*` area.
#![allow(non_snake_case)]

pub mod bar_prop;
pub mod base64;
pub mod bindings;
pub mod crypto;
pub mod doors;
pub mod history;
mod idl;
pub mod location;
pub mod media_query_list;
pub mod navigator;
pub mod navigator_ua;
pub mod chrome_object;
pub mod performance;
pub mod scripted_animation;
pub mod scripted_idle_task_controller;
pub mod storage;
pub mod task_queue;
pub mod timers;
pub mod viewport;
pub mod viewport_scroll;
pub mod window_calls;
pub mod window_global;
pub mod window_members;
pub mod window_supplements;

/// Host object ids of the Window-owned platform objects (one per Window).
// cpp: webapi/window_bindings.cc:17-23
pub mod window_objects {
    /// The top of the id range. Its id was the Window-owned Performance,
    /// which is now a wrapper of the facade's Window store; it names no
    /// object.
    const BASE: u64 = u64::MAX;
    pub const LOCATION: u64 = BASE - 1;
    pub const NAVIGATOR: u64 = BASE - 2;
    /// Performance.timing (PerformanceTiming, its attributes read the time
    /// origin).
    pub const PERFORMANCE_TIMING: u64 = BASE - 3;
    pub const MIME_TYPES: u64 = BASE - 4;
    pub const PLUGINS: u64 = BASE - 5;
    pub const SCREEN: u64 = BASE - 6;
    /// GlobalCrypto::crypto (window_or_worker_global_scope_crypto.idl).
    pub const CRYPTO: u64 = BASE - 7;
    /// Performance.navigation (PerformanceNavigation, its attributes read
    /// the Window's committed navigation).
    pub const PERFORMANCE_NAVIGATION: u64 = BASE - 8;
    /// NavigatorUA::userAgentData (NavigatorUAData over the embedder's
    /// UserAgentMetadata).
    pub const NAVIGATOR_UA_DATA: u64 = BASE - 9;
    /// NavigatorClipboard::clipboard (navigator_clipboard.idl: the
    /// Navigator's one Clipboard, [SameObject]).
    pub const CLIPBOARD: u64 = BASE - 10;
    /// LocalDOMWindow's six BarProp objects (locationbar_ ... toolbar_,
    /// local_dom_window.cc locationbar() ... toolbar()).
    pub const LOCATIONBAR: u64 = BASE - 11;
    pub const MENUBAR: u64 = BASE - 12;
    pub const PERSONALBAR: u64 = BASE - 13;
    pub const SCROLLBARS: u64 = BASE - 14;
    pub const STATUSBAR: u64 = BASE - 15;
    pub const TOOLBAR: u64 = BASE - 16;
    /// LocalDOMWindow::external (external_, [SameObject]).
    pub const EXTERNAL: u64 = BASE - 17;
    /// Every BarProp id.
    pub const BAR_PROPS: [u64; 6] = [LOCATIONBAR, MENUBAR, PERSONALBAR, SCROLLBARS, STATUSBAR, TOOLBAR];
    /// Every id above, for ownership and unhandled-member checks.
    pub const ALL: [u64; 17] = [
        LOCATIONBAR,
        MENUBAR,
        PERSONALBAR,
        SCROLLBARS,
        STATUSBAR,
        TOOLBAR,
        EXTERNAL,
        CLIPBOARD,
        CRYPTO,
        LOCATION,
        PERFORMANCE_TIMING,
        PERFORMANCE_NAVIGATION,
        NAVIGATOR,
        NAVIGATOR_UA_DATA,
        MIME_TYPES,
        PLUGINS,
        SCREEN,
    ];
}
