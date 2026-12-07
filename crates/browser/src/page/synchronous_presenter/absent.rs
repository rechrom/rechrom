//! Production builds: the Page holds no in-process presenter. The embedding
//! owns the compositor impl side (ProxyImpl, Viz, the Renderer) and drives
//! it through `Page::StartExternalCompositor`, `RunCompositorImplTask` and
//! `RunExternalBeginMainFrame`, as `apps/rechrom` does. Every presenter
//! entry reports that; the presenter type has no values.
use super::super::*;
use compositor::{mutation::CompositorMutation, output::CompositorOutput, CompositorViewportState};

/// No in-Page presenter exists in this build.
pub(in crate::page) enum SynchronousPresenter {}

fn NoPresenter() -> io::Error {
    io::Error::other(
        "no in-Page presenter in this build: the embedding drives the compositor \
         (Page::StartExternalCompositor)",
    )
}

impl PageDomainServices {
    pub(in crate::page) fn EnsureCompositor(
        &self,
        _viewport: Option<CompositorViewportState>,
    ) -> io::Result<()> {
        // As the present build in external mode: the main half exists once
        // the embedding started it.
        if self.external_presentation.get() && self.HasMainCompositor() {
            return Ok(());
        }
        if self.external_presentation.get() {
            return Err(io::Error::other("external Page compositor is not started"));
        }
        Err(NoPresenter())
    }
    pub(in crate::page) fn WithSynchronousPresenter<T>(
        &self,
        _f: impl FnOnce(&mut SynchronousPresenter, &PageDomainServices) -> io::Result<T>,
    ) -> io::Result<T> {
        self.EnsureCompositor(None)?;
        Err(io::Error::other("Page compositor is externally presented"))
    }
    pub(in crate::page) fn WithResidentSynchronousPresenter<T>(
        &self,
        _f: impl FnOnce(&mut SynchronousPresenter, &PageDomainServices) -> io::Result<T>,
    ) -> io::Result<T> {
        Err(io::Error::other("wheel input requires a committed resident compositor"))
    }
    pub(in crate::page) fn SynchronousPresenterNeedsBeginFrames(&self) -> bool {
        false
    }
    pub(in crate::page) fn SynchronousPresenterNeedsPump(&self) -> bool {
        false
    }
    pub(in crate::page) fn SynchronousPresenterInputScale(&self) -> f64 {
        1.0
    }
    pub(in crate::page) fn InvalidatePreparedArtifact(&self) {}
    pub(in crate::page) fn ContinueMainCompositorMutation(
        &self,
        mutation: layerize::mutation::LayerizeMutation<'_>,
    ) -> io::Result<CompositorWheelResult> {
        self.EnsureCompositor(None)?;
        self.MutateMainCompositor(mutation)?;
        Ok(CompositorWheelResult {
            effects: self.DidMutateMainCompositor()?,
            ..Default::default()
        })
    }
    pub(in crate::page) fn ContinueImplInput(
        &self,
        _input: InputToImpl,
    ) -> io::Result<CompositorWheelResult> {
        self.WithSynchronousPresenter(|presenter, _| match *presenter {})
    }
    pub(in crate::page) fn ContinueGestureScroll(
        &self,
        _gesture: &interaction::input_events::WebGestureEvent,
    ) -> io::Result<CompositorWheelResult> {
        self.WithSynchronousPresenter(|presenter, _| match *presenter {})
    }
    pub(in crate::page) fn DidMutateMainCompositor(
        &self,
    ) -> io::Result<Vec<CompositorMainThreadEffect>> {
        Ok(self.TakeMainCompositorEffects())
    }
    pub(in crate::page) fn CommitArtifact(
        &self,
        _artifact: &Arc<paint::artifact::PaintArtifact>,
        _width: u32,
        _height: u32,
        _scale: f64,
    ) -> io::Result<()> {
        if self.external_presentation.get() {
            return Err(io::Error::other(
                "external Page artifacts are pushed by ProxyMain::BeginMainFrame",
            ));
        }
        Err(NoPresenter())
    }
    #[allow(clippy::too_many_arguments)]
    pub(in crate::page) fn Render(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
        _target: &mut [u32],
        _format: PixelFormat,
        _stride: usize,
    ) -> io::Result<RenderUpdate> {
        self.CommitArtifact(artifact, width, height, scale)?;
        Err(NoPresenter())
    }
}

impl SynchronousPresenter {
    pub(in crate::page) fn Shutdown(&mut self) {
        match *self {}
    }
    pub(in crate::page) fn RunInProcessProxyTasks(
        &mut self,
        _main: &PageDomainServices,
    ) -> io::Result<()> {
        match *self {}
    }
    pub(in crate::page) fn AcceptOutput(
        &mut self,
        _main: &PageDomainServices,
        _first: CompositorOutput,
    ) -> io::Result<(bool, bool, bool, bool)> {
        match *self {}
    }
    pub(in crate::page) fn SubmitChildFrame(
        &mut self,
        _surface_id: viz::adapter::SurfaceId,
        _frame: compositor::frame::CompositorFrame,
    ) -> io::Result<()> {
        match *self {}
    }
    pub(in crate::page) fn NeedsPump(&self) -> bool {
        match *self {}
    }
    pub(in crate::page) fn Pump(
        &mut self,
        _main: &PageDomainServices,
    ) -> io::Result<CompositorWheelResult> {
        match *self {}
    }
    pub(in crate::page) fn Wheel(
        &mut self,
        _main: &PageDomainServices,
        _wheel: &::interaction::input_events::WheelEvent,
    ) -> io::Result<CompositorWheelResult> {
        match *self {}
    }
    pub(in crate::page) fn WheelInput(
        &mut self,
        _main: &PageDomainServices,
        _input: CompositorMutation,
        _allow_input_frame: bool,
    ) -> io::Result<CompositorWheelResult> {
        match *self {}
    }
}
