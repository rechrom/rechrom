//! Navigator (core/frame/navigator.cc, navigator_id.cc, navigator_language.cc,
//! navigator_on_line.cc, navigator_cookies.cc, core/events navigator_events.cc,
//! modules/plugins navigator_plugins.cc), its empty MimeTypeArray /
//! PluginArray (modules/plugins dom_plugin_array.cc, dom_mime_type_array.cc)
//! and Screen (core/frame/screen.cc) behind their generated `*Impl` traits
//! (idl/navigator*.idl, plugin_array.idl, mime_type_array.idl, screen.idl).

use crate::idl::{MimeTypeArrayImpl, NavigatorImpl, PluginArrayImpl, ScreenImpl};
use crate::window_objects::{MIME_TYPES, PLUGINS};
use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::idl::{DOMString, IDLResult};

fn text(value: &str) -> IDLResult<DOMString> {
    Ok(DOMString::Text(value.to_owned()))
}

/// The Window's Navigator for a Window whose user agent is `user_agent`.
pub struct NavigatorBinding<'a> {
    pub user_agent: &'a str,
    /// The Window's current Document, if it has one.
    pub document: Option<&'a dyn crate::doors::WindowDocument>,
    /// The frame's Settings::GetMaxTouchPoints (the host's
    /// WebPreferences::pointer_events_max_touch_points).
    pub max_touch_points: i32,
}

impl NavigatorImpl for NavigatorBinding<'_> {
    // navigator.cc: vendorSub is empty, productSub is "20030107" and vendor
    // is the embedder's (Chromium: "Google Inc.").
    fn vendorSub(&self) -> IDLResult<DOMString> {
        text("")
    }
    fn productSub(&self) -> IDLResult<DOMString> {
        text("20030107")
    }
    fn vendor(&self) -> IDLResult<DOMString> {
        text("Google Inc.")
    }
    // navigator_cookies.cc NavigatorCookies::cookieEnabled: false without a
    // Window document, else Document::CookiesEnabled.
    fn cookieEnabled(&self) -> IDLResult<bool> {
        Ok(self.document.is_some_and(|document| document.CookiesEnabled()))
    }
    // navigator_id.cc: appCodeName / appName / product are constants.
    fn appCodeName(&self) -> IDLResult<DOMString> {
        text("Mozilla")
    }
    fn appName(&self) -> IDLResult<DOMString> {
        text("Netscape")
    }
    // NavigatorID::appVersion: the user agent after its "Mozilla/" prefix.
    fn appVersion(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            String::from_utf8_lossy(
                self.user_agent
                    .as_bytes()
                    .get(8..)
                    .expect("user agent shorter than source substr offset"),
            )
            .into_owned(),
        ))
    }
    // navigator_id.cc:61-84 NavigatorID::platform: "MacIntel" on Mac,
    // "Win32" on Windows, uname's "<sysname> <machine>" elsewhere.
    fn platform(&self) -> IDLResult<DOMString> {
        if cfg!(target_os = "macos") {
            text("MacIntel")
        } else if cfg!(target_os = "windows") {
            text("Win32")
        } else {
            text(&format!("Linux {}", std::env::consts::ARCH))
        }
    }
    fn product(&self) -> IDLResult<DOMString> {
        text("Gecko")
    }
    fn userAgent(&self) -> IDLResult<DOMString> {
        text(self.user_agent)
    }
    fn language(&self) -> IDLResult<DOMString> {
        text("en-US")
    }
    // NavigatorLanguage::languages: the accept-languages list, whose first
    // entry is `language`.
    fn languages(&self) -> IDLResult<Vec<DOMString>> {
        Ok(vec![DOMString::Text("en-US".into())])
    }
    fn onLine(&self) -> IDLResult<bool> {
        Ok(true)
    }
    // NavigatorPlugins: the Window's empty plugin and MIME type arrays.
    fn plugins(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef { id: PLUGINS })
    }
    fn mimeTypes(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef { id: MIME_TYPES })
    }
    fn javaEnabled(&mut self) -> IDLResult<bool> {
        Ok(false)
    }
    // NavigatorPlugins::pdfViewerEnabled: no PDF viewer plugin.
    fn pdfViewerEnabled(&self) -> IDLResult<bool> {
        Ok(false)
    }
    // NavigatorEvents::maxTouchPoints (navigator_events.cc:40-42): the
    // frame's Settings::GetMaxTouchPoints, which the Page injects into the
    // Window (`WebApiMutation::SetPointerDeviceSettings`).
    fn maxTouchPoints(&self) -> IDLResult<i32> {
        Ok(self.max_touch_points)
    }
    // NavigatorUA::userAgentData (navigator_ua.cc:14-38): the Window's
    // NavigatorUAData over the embedder's metadata (`navigator_ua`).
    fn userAgentData(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: crate::window_objects::NAVIGATOR_UA_DATA,
        })
    }
    // NavigatorClipboard::clipboard (modules/clipboard/navigator_clipboard.cc):
    // the Navigator's one Clipboard supplement ([SameObject]), the
    // Window-owned CLIPBOARD object.
    fn clipboard(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: crate::window_objects::CLIPBOARD,
        })
    }
}

/// `navigator.plugins` / `navigator.mimeTypes`: always empty.
pub struct EmptyPluginArray;

impl PluginArrayImpl for EmptyPluginArray {
    fn length(&self) -> IDLResult<u32> {
        Ok(0)
    }
    fn item(&mut self, _index: u32) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
    fn namedItem(&mut self, _name: DOMString) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
    fn refresh(&mut self, _reload: bool) -> IDLResult<()> {
        Ok(())
    }
}

impl MimeTypeArrayImpl for EmptyPluginArray {
    fn length(&self) -> IDLResult<u32> {
        Ok(0)
    }
    fn item(&mut self, _index: u32) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
    fn namedItem(&mut self, _name: DOMString) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
}

/// `screen`: the screen is the injected viewport, 24-bit colour.
pub struct ScreenBinding {
    pub width: f64,
    pub height: f64,
}

impl ScreenImpl for ScreenBinding {
    fn availWidth(&self) -> IDLResult<i32> {
        Ok(self.width as i32)
    }
    fn availHeight(&self) -> IDLResult<i32> {
        Ok(self.height as i32)
    }
    fn width(&self) -> IDLResult<i32> {
        Ok(self.width as i32)
    }
    fn height(&self) -> IDLResult<i32> {
        Ok(self.height as i32)
    }
    fn colorDepth(&self) -> IDLResult<u32> {
        Ok(24)
    }
    fn pixelDepth(&self) -> IDLResult<u32> {
        Ok(24)
    }
    fn availLeft(&self) -> IDLResult<i32> {
        Ok(0)
    }
    fn availTop(&self) -> IDLResult<i32> {
        Ok(0)
    }
}
