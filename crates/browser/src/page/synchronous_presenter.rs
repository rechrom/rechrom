//! The Page's in-process presenter for builds without an embedding-driven
//! compositor: the browser tests and their `RenderHtml` / `PaintInto`
//! helpers. Production builds (the app) always drive the compositor impl
//! side through the external-compositor interface and compile the absent
//! presenter, which holds no compositor, Viz or Renderer.

#[cfg(any(test, feature = "synchronous_presenter"))]
mod present;
#[cfg(any(test, feature = "synchronous_presenter"))]
pub(in crate::page) use present::SynchronousPresenter;

#[cfg(not(any(test, feature = "synchronous_presenter")))]
mod absent;
#[cfg(not(any(test, feature = "synchronous_presenter")))]
pub(in crate::page) use absent::SynchronousPresenter;
