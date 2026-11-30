//! Navigator (core/frame/navigator.cc, navigator_id.cc, navigator_language.cc,
//! navigator_on_line.cc), its empty MimeTypeArray/PluginArray
//! (core/page/plugins) and Screen (core/frame/screen.cc) attribute values.
//! Moved from crates/webapi/webapi/src/window_bindings.rs.

use crate::window_objects::{MIME_TYPES, PLUGINS};
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::{method, number, object, string, unhandled, value};

/// `navigator.<name>` for a Window whose user agent is `user_agent`.
pub fn NavigatorAttribute(user_agent: &str, name: &str) -> HostResult {
    match name {
        "userAgent" => string(user_agent.to_owned()),
        "appVersion" => string(
            String::from_utf8_lossy(
                user_agent
                    .as_bytes()
                    .get(8..)
                    .expect("user agent shorter than source substr offset"),
            )
            .into_owned(),
        ),
        "platform" => string("MacIntel"),
        "language" => string("en-US"),
        "vendor" => string("Google Inc."),
        "cookieEnabled" => value(HostValue::Boolean(false)),
        "onLine" => value(HostValue::Boolean(true)),
        "maxTouchPoints" => number(0.0),
        "mimeTypes" => object(MIME_TYPES),
        "plugins" => object(PLUGINS),
        _ => unhandled(),
    }
}

/// A member read of the empty `navigator.mimeTypes` / `navigator.plugins`.
pub fn PluginArrayAttribute(receiver: u64, name: &str) -> HostResult {
    match name {
        "length" => number(0.0),
        "item" | "namedItem" => method(receiver, name),
        _ => unhandled(),
    }
}

/// `item()` / `namedItem()` of an empty array.
pub fn PluginArrayItem() -> HostResult {
    value(HostValue::Null(JavaScriptNull))
}

/// `screen.<name>`: the screen is the injected viewport, 24-bit colour.
pub fn ScreenAttribute(width: f64, height: f64, name: &str) -> HostResult {
    match name {
        "width" | "availWidth" => number(width),
        "height" | "availHeight" => number(height),
        "availLeft" | "availTop" => number(0.0),
        "colorDepth" | "pixelDepth" => number(24.0),
        _ => unhandled(),
    }
}
