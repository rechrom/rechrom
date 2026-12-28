//! The Window's typed handle to its current Document's bindings
//! (`webapi_window::doors::WindowDocument`; LocalDOMWindow::document()).
//! `WebApiEngine` gives the Window one per Document and replaces it when a
//! reused Window gets its new Document, so the Window's scroll,
//! document.domain and document.cookie members never call the Document's
//! bindings by name.
use super::*;

/// The Document's bindings and its CookieJar's backend (Document::
/// SetCookieManager: the frame's RestrictedCookieManager, `None` when the
/// network context has no cookie store).
struct CurrentWindowDocument {
    bindings: Rc<RefCell<DOMJavaScriptBindings>>,
    cookies: Option<loader::network::cookies::RestrictedCookieManager>,
}

/// The Window's handle to `bindings`' Document, whose CookieJar uses
/// `cookies`.
pub fn WindowDocumentHandle(
    bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
    cookies: Option<loader::network::cookies::RestrictedCookieManager>,
) -> Rc<dyn webapi_window::doors::WindowDocument> {
    Rc::new(CurrentWindowDocument {
        bindings: bindings.clone(),
        cookies,
    })
}

/// What a cookie access of the Document needs: its cookie URL
/// (Document::CookieURL), its SiteForCookies (the origin's scheme and host)
/// and, when its origin cannot access cookies, the SecurityError message of
/// document.cc:6857-6868.
struct CookieAccess {
    url: String,
    site_for_cookies: Option<(String, String)>,
    denied: Option<&'static str>,
}

impl CurrentWindowDocument {
    fn CookieAccess(&self) -> CookieAccess {
        let bindings = self.bindings.borrow();
        let owner = bindings.document.borrow();
        let document = owner.GetDocument();
        let url = document.DocumentURL().to_owned();
        let security = document.SecurityContext();
        let origin = security.Origin();
        // SecurityOrigin::CanAccessCookies: an opaque origin cannot.
        let denied = origin.IsOpaque().then(|| {
            if security.IsSandboxed(weborigin::security::SandboxFlags::ORIGIN) {
                "The document is sandboxed and lacks the 'allow-same-origin' flag."
            } else if url.starts_with("data:") {
                "Cookies are disabled inside 'data:' URLs."
            } else {
                "Access is denied for this document."
            }
        });
        let site_for_cookies = origin
            .Tuple()
            .map(|tuple| (tuple.scheme.clone(), tuple.host.clone()));
        CookieAccess {
            url,
            site_for_cookies,
            denied,
        }
    }

    /// ExceptionState::ThrowSecurityError as the realm's DOMException.
    fn ThrowSecurityError(&self, message: &str) -> HostResult {
        let thrown = self.bindings.borrow().CreateNativeDOMExceptionValues(
            HostValue::String("SecurityError".into()),
            HostValue::String(message.into()),
        );
        HostResult {
            thrown: Some(thrown),
            ..Default::default()
        }
    }
}

impl webapi_window::doors::WindowDocument for CurrentWindowDocument {
    fn IsSecureContext(&self) -> bool {
        let bindings = self.bindings.borrow();
        let owner = bindings.document.borrow();
        owner.GetDocument().SecurityContext().IsSecureContext()
    }

    fn Origin(&self) -> String {
        let bindings = self.bindings.borrow();
        let owner = bindings.document.borrow();
        owner.GetDocument().SecurityContext().Origin().ToString()
    }

    fn ViewportSize(&self) -> Option<(i32, i32)> {
        let bindings = self.bindings.borrow();
        let read = bindings.services.host.read_viewport_size.as_ref()?;
        read()
    }

    fn ViewportScrollOffset(&self, axis_x: bool) -> f64 {
        self.bindings.borrow_mut().ViewportScrollOffset(axis_x)
    }

    fn ScrollViewport(
        &self,
        relative: bool,
        left: Option<f64>,
        top: Option<f64>,
        behavior: &str,
    ) -> Result<(), String> {
        self.bindings
            .borrow_mut()
            .ScrollViewport(relative, left, top, behavior)
    }

    // Document::domain (core/dom/document.cc): the security origin's domain.
    fn Domain(&self) -> String {
        let bindings = self.bindings.borrow();
        let owner = bindings.document.borrow();
        owner.GetDocument().SecurityContext().Origin().Domain()
    }

    // Document::setDomain (core/dom/document.cc) once the Window checked the
    // value: SecurityOrigin::SetDomainFromDOM.
    fn SetDomain(&self, domain: String) {
        let bindings = self.bindings.borrow();
        let owner = bindings.document.borrow();
        owner.GetDocument().SecurityContext().Origin().SetDomainFromDOM(domain);
    }

    // Document::cookie (document.cc:6846-6874) -> CookieJar::Cookies
    // (cookie_jar.cc) -> RestrictedCookieManager::GetCookiesString.
    fn Cookie(&self) -> HostResult {
        // Cookies disabled: a null String, which reads as "".
        let Some(cookies) = &self.cookies else {
            return webapi_bindings::host_result::string("");
        };
        let access = self.CookieAccess();
        if let Some(message) = access.denied {
            return self.ThrowSecurityError(message);
        }
        let site = access
            .site_for_cookies
            .as_ref()
            .map(|(scheme, host)| (scheme.as_str(), host.as_str()));
        webapi_bindings::host_result::string(cookies.GetCookiesString(&access.url, site))
    }

    // Document::setCookie (document.cc:6876-6901) -> CookieJar::SetCookie ->
    // RestrictedCookieManager::SetCookieFromString.
    fn SetCookie(&self, value: &str) -> HostResult {
        let Some(cookies) = &self.cookies else {
            return HostResult::default();
        };
        let access = self.CookieAccess();
        if let Some(message) = access.denied {
            return self.ThrowSecurityError(message);
        }
        let site = access
            .site_for_cookies
            .as_ref()
            .map(|(scheme, host)| (scheme.as_str(), host.as_str()));
        cookies.SetCookieFromString(&access.url, site, value);
        HostResult::default()
    }

    // Document::CookiesEnabled (document.cc:6903-6910): an origin without
    // cookie access reports true for compatibility; otherwise the
    // CookieJar's CookiesEnabledFor.
    fn CookiesEnabled(&self) -> bool {
        let Some(cookies) = &self.cookies else {
            return false;
        };
        let access = self.CookieAccess();
        if access.denied.is_some() {
            return true;
        }
        cookies.CookiesEnabledFor(&access.url)
    }
}
