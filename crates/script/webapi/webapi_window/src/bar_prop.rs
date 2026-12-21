//! BarProp (Chromium core/frame/bar_prop.cc at 6c1d401f) and External
//! (core/frame/external.h) behind their generated `BarPropImpl` /
//! `ExternalImpl` (idl/bar_prop.idl, idl/external.idl). The Window's six
//! BarProps and its External are Window-owned platform objects
//! (`window_objects`).

use crate::idl::{BarPropImpl, ExternalImpl};
use webapi_bindings::idl::IDLResult;

/// One of LocalDOMWindow's BarProp objects.
pub struct BarPropBinding {
    /// WebWindowFeatures::is_popup of the Window's Page.
    pub is_popup: bool,
}

impl BarPropImpl for BarPropBinding {
    /// BarProp::visible (bar_prop.cc:43-50): `!features.is_popup` of the
    /// Page's WebWindowFeatures. The embedder injects no window features
    /// yet, so every Page reads as a normal (non-popup) window.
    fn visible(&self) -> IDLResult<bool> {
        Ok(!self.is_popup)
    }
}

/// LocalDOMWindow's External: both operations do nothing (external.h).
pub struct ExternalBinding;

impl ExternalImpl for ExternalBinding {
    fn AddSearchProvider(&mut self) -> IDLResult<()> {
        Ok(())
    }
    fn IsSearchProviderInstalled(&mut self) -> IDLResult<()> {
        Ok(())
    }
}
