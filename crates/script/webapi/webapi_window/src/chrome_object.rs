//! The embedder's `window.chrome` object as an ordinary web page sees it in
//! Chrome at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//!
//! - content::GetOrCreateChromeObject (content/renderer/
//!   chrome_object_extensions_utils.cc): a plain object stored on the global
//!   as the `chrome` property, created in every main-world script context
//!   (ChromeRenderFrameObserver::DidCreateScriptContext, chrome/renderer/
//!   chrome_render_frame_observer.cc:391-397).
//! - LoadTimesBindings::Install (chrome/renderer/loadtimes_bindings.cc:
//!   126-162): `chrome.loadTimes()` and `chrome.csi()`.
//! - The extension system's `app` API (chrome/common/extensions/api/
//!   _api_features.json "app": contexts include "web_page", matches
//!   <all_urls>; chrome/common/extensions/api/app.json): `chrome.app` with
//!   `isInstalled` (AppHooksDelegate::InitializeTemplate), the
//!   InstallState / RunningState enums (APIBinding: each value's
//!   upper-cased name) and getIsInstalled / getDetails / installState /
//!   runningState (chrome/renderer/extensions/api/app_hooks_delegate.cc:
//!   84-132). A page that is no hosted app gets false, null,
//!   "not_installed" and "cannot_run".
//!
//! The Window answers the realm-creation read of the `chrome` global with
//! the object's record, unhandled (`WindowGlobalScope::Invoke`): the
//! realm keeps the converted plain object as the global's value, which
//! script may read, replace or extend like Chrome's ordinary data property.
//! The functions are host methods of the global (receiver 0) under their
//! own names; the Window answers their calls here.

use std::time::{SystemTime, UNIX_EPOCH};

use javascript::javascript_runtime::{HostMethodRef, HostValue, JavaScriptNull};
use navigation_history::WebNavigationType;

use crate::performance::WindowPerformanceTiming;

/// The global property name (content::GetOrCreateChromeObject).
pub const CHROME_GLOBAL: &str = "chrome";

const LOAD_TIMES: &str = "loadTimes";
const CSI: &str = "csi";
const APP_GET_IS_INSTALLED: &str = "getIsInstalled";
const APP_GET_DETAILS: &str = "getDetails";
const APP_INSTALL_STATE: &str = "installState";
const APP_RUNNING_STATE: &str = "runningState";

/// extension_misc::kAppStateCannotRun (chrome/common/extensions/
/// extension_constants.h): a frame that is no hosted app.
const APP_STATE_CANNOT_RUN: &str = "cannot_run";
/// The browser's GetAppInstallState answer for a URL of no installed app
/// (extension_misc::kAppStateNotInstalled).
const APP_STATE_NOT_INSTALLED: &str = "not_installed";

/// Whether `member` names one of the chrome object's functions (a host
/// method of the global).
pub fn IsChromeObjectMethod(member: &str) -> bool {
    matches!(
        member,
        LOAD_TIMES
            | CSI
            | APP_GET_IS_INSTALLED
            | APP_GET_DETAILS
            | APP_INSTALL_STATE
            | APP_RUNNING_STATE
    )
}

fn Method(name: &str) -> HostValue {
    HostValue::Method(HostMethodRef {
        receiver: 0,
        name: name.into(),
    })
}

fn Text(value: &str) -> HostValue {
    HostValue::String(value.into())
}

/// An API enum as APIBinding installs it: each value under its upper-cased
/// name (APIBinding's GetJSEnumEntryName: upper case, '-' and ' ' as '_').
fn Enum(values: &[&str]) -> HostValue {
    HostValue::Record(
        values
            .iter()
            .map(|value| (value.to_ascii_uppercase().replace(['-', ' '], "_"), Text(value)))
            .collect(),
    )
}

/// The `chrome` object of a new script context: LoadTimesBindings'
/// functions, then the `app` API object.
pub fn ChromeObject() -> HostValue {
    // app.json's InstallState / RunningState enums, in their declared order.
    let app = HostValue::Record(vec![
        // AppHooksDelegate::IsInstalledGetterCallback: GetIsInstalled.
        ("isInstalled".into(), HostValue::Boolean(false)),
        ("getIsInstalled".into(), Method(APP_GET_IS_INSTALLED)),
        ("installState".into(), Method(APP_INSTALL_STATE)),
        ("runningState".into(), Method(APP_RUNNING_STATE)),
        ("getDetails".into(), Method(APP_GET_DETAILS)),
        ("InstallState".into(), Enum(&["not_installed", "installed", "disabled"])),
        ("RunningState".into(), Enum(&["running", "cannot_run", "ready_to_run"])),
    ]);
    HostValue::Record(vec![
        ("loadTimes".into(), Method(LOAD_TIMES)),
        ("csi".into(), Method(CSI)),
        ("app".into(), app),
    ])
}

/// The chrome object's synchronous function results; `installState`
/// answers through its callback (`ChromeObjectCall::InstallState`).
pub enum ChromeObjectCall {
    /// The function's return value.
    Value(HostValue),
    /// app.installState(callback): the browser's GetAppInstallState answer
    /// is delivered to the callback asynchronously
    /// (AppHooksDelegate::GetInstallState / OnAppInstallStateResponse,
    /// app_hooks_delegate.cc:173-233).
    InstallState(&'static str),
}

/// Run chrome object function `member` for the Window whose navigation
/// timing is `timing` (WebLocalFrame::PerformanceMetricsForReporting and
/// its DocumentLoader's navigation type).
pub fn Call(member: &str, timing: &WindowPerformanceTiming) -> ChromeObjectCall {
    ChromeObjectCall::Value(match member {
        LOAD_TIMES => LoadTimes(timing),
        CSI => GetCSI(timing),
        // AppHooksDelegate::GetIsInstalled (app_hooks_delegate.cc:76-82): a
        // web page has no hosted-app extension.
        APP_GET_IS_INSTALLED => HostValue::Boolean(false),
        // AppHooksDelegate::GetDetails (app_hooks_delegate.cc:151-171): no
        // extension or app owns the document's URL.
        APP_GET_DETAILS => HostValue::Null(JavaScriptNull),
        // AppHooksDelegate::GetRunningState (app_hooks_delegate.cc:186-223):
        // no hosted app for this frame or the top frame.
        APP_RUNNING_STATE => Text(APP_STATE_CANNOT_RUN),
        APP_INSTALL_STATE => return ChromeObjectCall::InstallState(APP_STATE_NOT_INSTALLED),
        _ => HostValue::default(),
    })
}

/// The DocumentLoader's navigation type (blink::WebNavigationType); `Other`
/// before the Window's first commit.
fn NavigationType(timing: &WindowPerformanceTiming) -> WebNavigationType {
    timing
        .CommittedNavigation()
        .map_or(WebNavigationType::Other, |(_, navigation)| navigation.navigation_type)
}

/// GetNavigationType (loadtimes_bindings.cc:37-56).
fn GetNavigationType(navigation_type: WebNavigationType) -> &'static str {
    match navigation_type {
        WebNavigationType::LinkClicked => "LinkClicked",
        WebNavigationType::FormSubmitted => "FormSubmitted",
        WebNavigationType::BackForward | WebNavigationType::Restore => "BackForward",
        WebNavigationType::Reload => "Reload",
        WebNavigationType::FormResubmittedBackForward
        | WebNavigationType::FormResubmittedReload => "Resubmitted",
        WebNavigationType::Other => "Other",
    }
}

/// GetCSITransitionType (loadtimes_bindings.cc:58-74).
fn GetCSITransitionType(navigation_type: WebNavigationType) -> f64 {
    const TRANSITION_LINK: f64 = 0.0;
    const TRANSITION_FORWARD_BACK: f64 = 6.0;
    const TRANSITION_OTHER: f64 = 15.0;
    const TRANSITION_RELOAD: f64 = 16.0;
    match navigation_type {
        WebNavigationType::LinkClicked
        | WebNavigationType::FormSubmitted
        | WebNavigationType::FormResubmittedBackForward
        | WebNavigationType::FormResubmittedReload => TRANSITION_LINK,
        WebNavigationType::BackForward | WebNavigationType::Restore => TRANSITION_FORWARD_BACK,
        WebNavigationType::Reload => TRANSITION_RELOAD,
        WebNavigationType::Other => TRANSITION_OTHER,
    }
}

/// LoadTimesBindings::GetLoadTimes (loadtimes_bindings.cc:173-275), in
/// seconds since the epoch. The Window records no navigation timing beyond
/// its time origin (navigationStart), so, like its PerformanceTiming
/// (`bindings::PerformanceTimingBinding`), every navigation timestamp reads
/// navigationStart; first paint is not recorded (0, as before Chrome's
/// first paint). The response's ALPN / connection facts do not reach the
/// Window: net::HttpConnectionInfo kUNKNOWN ("unknown"), not SPDY, no ALPN.
fn LoadTimes(timing: &WindowPerformanceTiming) -> HostValue {
    let navigation_start = timing.TimeOrigin() / 1000.0;
    let number = |name: &str, value: f64| (name.to_owned(), HostValue::Number(value));
    let boolean = |name: &str, value: bool| (name.to_owned(), HostValue::Boolean(value));
    let text = |name: &str, value: &str| (name.to_owned(), Text(value));
    HostValue::Record(vec![
        number("requestTime", navigation_start),
        number("startLoadTime", navigation_start),
        number("commitLoadTime", navigation_start),
        number("finishDocumentLoadTime", navigation_start),
        number("finishLoadTime", navigation_start),
        number("firstPaintTime", 0.0),
        number("firstPaintAfterLoadTime", 0.0),
        text("navigationType", GetNavigationType(NavigationType(timing))),
        boolean("wasFetchedViaSpdy", false),
        boolean("wasNpnNegotiated", false),
        text("npnNegotiatedProtocol", "unknown"),
        boolean("wasAlternateProtocolAvailable", false),
        text("connectionInfo", "unknown"),
    ])
}

/// LoadTimesBindings::GetCSI (loadtimes_bindings.cc:277-328): startE and
/// onloadT in whole milliseconds since the epoch (onloadT is
/// DOMContentLoaded's end, navigationStart here as in `LoadTimes`), pageT
/// the milliseconds since navigationStart, tran the CSI transition type.
fn GetCSI(timing: &WindowPerformanceTiming) -> HostValue {
    let start = timing.TimeOrigin();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(start, |elapsed| elapsed.as_secs_f64() * 1000.0);
    HostValue::Record(vec![
        ("startE".into(), HostValue::Number(start.floor())),
        ("onloadT".into(), HostValue::Number(start.floor())),
        ("pageT".into(), HostValue::Number(now - start)),
        (
            "tran".into(),
            HostValue::Number(GetCSITransitionType(NavigationType(timing))),
        ),
    ])
}
