//! The Page's in-process presenter: the test embedder of the compositor
//! impl half that the browser tests and their `RenderHtml` / `PaintInto`
//! helpers present through. Production embeddings (the app) drive the impl
//! half themselves through the external-compositor interface
//! (`Page::StartExternalCompositor`, `RunCompositorImplTask`,
//! `RunExternalBeginMainFrame`) and never create it.

mod present;
pub(in crate::page) use present::SynchronousPresenter;
