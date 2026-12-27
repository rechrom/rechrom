//! Blink ViewportDescription::Resolve and PageScaleConstraintsSet for a
//! touch-enabled WebView. Layout sizes are CSS pixels. The frame and scroll
//! bounds use Layout's zoomed pixels, independent of the pinch scale.
use super::*;
use layout::values::{IntSize, Size};

#[derive(Clone, Copy, Debug, PartialEq)]
struct PageScaleConstraints {
    layout: Size,
    initial: Option<f32>,
    minimum: f32,
    maximum: f32,
}

impl PageScaleConstraints {
    // html_meta_element.cc and core/page/viewport_description.cc. A declared
    // dimension has a minimum of extend-to-zoom. If one axis is auto, derive
    // it from the aspect ratio of the initial containing block.
    fn Resolve(widget: Size, content: &str) -> Self {
        let (mut width, mut height) = (None, None);
        let mut initial = None;
        let (mut minimum, mut maximum) = (0.25_f32, 5.0_f32);
        let mut user_zoom = true;
        let content = content.to_ascii_lowercase();
        let mut rest = content.as_str();
        let separator = |c: char| c.is_ascii_whitespace() || matches!(c, ',' | '=' | '\0');
        while !rest.is_empty() {
            rest = rest.trim_start_matches(separator);
            let (key, tail) = rest.split_at(rest.find(separator).unwrap_or(rest.len()));
            rest = tail.trim_start_matches(|c: char| c.is_ascii_whitespace());
            let Some(value) = rest.strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start_matches(|c: char| c.is_ascii_whitespace());
            let (value, tail) = value.split_at(value.find(separator).unwrap_or(value.len()));
            rest = tail;
            let number = value
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.);
            match key {
                "width" | "height" => {
                    let dimension = match value {
                        "device-width" => widget.width,
                        "device-height" => widget.height,
                        _ => match number {
                            Some(n) => f64::from(n.clamp(1., 10000.)),
                            None => continue,
                        },
                    };
                    if key == "width" {
                        width = Some(dimension);
                    } else {
                        height = Some(dimension);
                    }
                }
                "user-scalable" => user_zoom = value != "no" && !number.is_some_and(|n| n < 1.),
                "initial-scale" | "minimum-scale" | "maximum-scale" => {
                    let scale = match value {
                        "yes" => 1.,
                        "device-height" | "device-width" => 10.,
                        _ => match number {
                            Some(n) => n.clamp(0.1, 10.),
                            None => continue,
                        },
                    };
                    match key {
                        "initial-scale" => initial = Some(scale),
                        "minimum-scale" => minimum = scale,
                        _ => maximum = scale,
                    }
                }
                _ => {}
            }
        }
        maximum = maximum.max(minimum);
        let initial = initial.map(|v| v.clamp(minimum, maximum));
        let extend = f64::from(initial.unwrap_or(maximum));
        if width.is_none() && initial.is_none() {
            // WebViewImpl's legacy wide viewport fallback.
            width = Some(980.);
        }
        let height = height.map(|h| h.max(widget.height / extend));
        let width = match (width, height) {
            (Some(w), _) => w.max(widget.width / extend),
            (None, Some(h)) => h * widget.width / widget.height,
            (None, None) => widget.width / extend,
        };
        let height = height.unwrap_or(width * widget.height / widget.width);
        if !user_zoom {
            minimum = initial.unwrap_or_else(|| {
                ((widget.width / width).max(widget.height / height) as f32).clamp(minimum, maximum)
            });
            maximum = minimum;
        }
        Self {
            layout: Size {
                width: width.floor().max(1.),
                height: height.floor().max(1.),
            },
            initial,
            minimum,
            maximum,
        }
    }

    // PageScaleConstraints::FitToContentsWidth and ResolveAutoInitialScale.
    fn FitToContentsWidth(self, width: i32, contents: i32) -> (f32, f32, f32) {
        let fit = width as f32 / contents.max(1) as f32;
        let minimum = self.minimum.max(fit);
        let maximum = self.maximum.max(minimum);
        (
            self.initial.unwrap_or(minimum).clamp(minimum, maximum),
            minimum,
            maximum,
        )
    }
}

#[derive(Default)]
pub(super) struct PageScaleConstraintsSet {
    pub(super) widget: Option<Size>,
    resolved: Option<PageScaleConstraints>,
    generation: Option<u64>,
    meta: Option<Rc<str>>,
    needs_reset: bool,
    contents_width: i32,
}

impl PageScaleConstraintsSet {
    pub(super) fn Resize(&mut self, widget: Size) {
        if self.widget != Some(widget) {
            self.widget = Some(widget);
            self.resolved = None;
        }
    }

    fn UpdatePageDefinedConstraints(
        &mut self,
        generation: u64,
        meta: Option<Rc<str>>,
    ) -> Option<Size> {
        let widget = self.widget?;
        if widget.width <= 0. || widget.height <= 0. {
            return None;
        }
        let new_document = self.generation != Some(generation);
        if !new_document && self.meta == meta && self.resolved.is_some() {
            return None;
        }
        let next = PageScaleConstraints::Resolve(widget, meta.as_deref().unwrap_or_default());
        self.needs_reset |=
            new_document || self.resolved.is_some_and(|c| c.initial != next.initial);
        self.generation = Some(generation);
        self.meta = meta;
        self.resolved = Some(next);
        Some(next.layout)
    }
}

impl PageState {
    /// WebViewImpl::UpdatePageDefinedViewportConstraints, before style and
    /// layout so media queries and viewport units see the layout size.
    pub(super) fn UpdatePageDefinedViewportConstraints(
        &self,
        frame: &local_frame::LocalFrame,
        doc: &FrameDocument,
    ) -> bool {
        let mut set = self.visual_viewport.constraints.borrow_mut();
        if set.widget.is_none() {
            return false;
        }
        let meta = doc.document.borrow().GetDocument().ViewportMetaContent();
        let Some(size) = set.UpdatePageDefinedConstraints(frame.generation.get(), meta) else {
            return false;
        };
        drop(set);
        if doc.view.layout_size.get() != size {
            if let Some(window) = doc.Window() {
                window.ResizeViewport(
                    size.width,
                    size.height,
                    self.FrameEnvironment().device_pixel_ratio,
                );
            }
            self.ResizeLayoutViewport(document::ViewportMutation { size });
        }
        true
    }

    /// WebViewImpl::ResizeAfterLayout. Only a change to the frame bounds
    /// requires another layout pass. Pinches never resize the CSS viewport.
    pub(super) fn RefreshPageScaleFactor(&self, doc: &FrameDocument) -> bool {
        let viewport = &self.visual_viewport;
        let Some(page) = viewport.constraints.borrow().resolved else {
            return false;
        };
        let Some(mut geometry) = doc.view.layout_viewport.get() else {
            return false;
        };
        let Some(mut facts) = viewport.ViewportFacts(self.MainFrame()) else {
            return false;
        };
        let widget = self.WidgetSize();
        let width = self.WidgetViewportSize().width();
        let contents = facts
            .document_size
            .width()
            .max(self.ZoomedSize(page.layout).width());
        let (initial, minimum, maximum) = page.FitToContentsWidth(width, contents);
        let mut zoom = viewport.zoom.borrow_mut();
        let mut settings = zoom.Settings();
        // DidChangeContentsSize: follow late growth only while still at
        // the old fit scale and the page requested a smaller or auto scale.
        let mut set = viewport.constraints.borrow_mut();
        let grew = contents > std::mem::replace(&mut set.contents_width, contents);
        let reset = std::mem::take(&mut set.needs_reset)
            || (grew
                && zoom.Scale() == settings.minimum_scale
                && page.initial.is_none_or(|v| v < settings.minimum_scale));
        drop(set);
        let scale = if reset {
            initial
        } else {
            zoom.Scale().clamp(minimum, maximum)
        };
        if scale != zoom.Scale() {
            viewport.resize_pending.set(true);
        }
        settings.minimum_scale = minimum;
        settings.maximum_scale = maximum;
        zoom.SetScaleAndSettings(scale, settings);
        self.widget.layer_tree.UpdatePageScale(&zoom);
        // WebViewImpl::MainFrameSize: at minimum scale the entire visual
        // viewport must fit inside the scrollable frame.
        let size = IntSize {
            width: (widget.width as f32 / minimum).ceil() as i32,
            height: (widget.height as f32 / minimum).ceil() as i32,
        };
        facts.layout_viewport_size = self.ZoomedSize(Size {
            width: size.width.into(),
            height: size.height.into(),
        });
        let max = zoom.MaximumScrollOffset(&facts);
        let offset = zoom.VisualOffset();
        let delta = gfx::Vector2dF::new(
            offset.x().clamp(0., max.x()) - offset.x(),
            offset.y().clamp(0., max.y()) - offset.y(),
        );
        if delta != gfx::Vector2dF::default() {
            zoom.ApplyVisualOffsetDelta(delta);
            viewport.scroll_pending.set(true);
        }
        drop(zoom);
        let expanded = (size != geometry.size).then_some(size);
        if geometry.root_scroller_visible_size == expanded {
            return false;
        }
        geometry.root_scroller_visible_size = expanded;
        doc.SetLayoutSize(doc.view.layout_size.get(), Some(geometry))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: Size = Size {
        width: 402.,
        height: 722.,
    };

    #[test]
    fn explicit_initial_scale_does_not_lock_overflowing_pages() {
        let page = PageScaleConstraints::Resolve(PHONE, "width=device-width, initial-scale=1");
        assert_eq!(page.layout, PHONE);
        assert_eq!(page.FitToContentsWidth(1206, 4053), (1., 402. / 1351., 5.));
        assert_eq!(page.FitToContentsWidth(1206, 1206), (1., 1., 5.));
    }

    #[test]
    fn wide_viewport_uses_auto_fit_without_changing_css_width() {
        let page = PageScaleConstraints::Resolve(PHONE, "");
        assert_eq!(page.layout.width, 980.);
        assert_eq!(page.FitToContentsWidth(402, 1351).0, 402. / 1351.);
        assert_eq!(page.FitToContentsWidth(402, 2400).0, 0.25);
        let fixed = PageScaleConstraints::Resolve(PHONE, "minimal-ui, WIDTH = 800");
        assert_eq!(fixed.layout.width, 800.);
        assert_eq!(fixed.FitToContentsWidth(402, 800).0, 402. / 800.);
    }

    #[test]
    fn author_limits_and_extend_to_zoom() {
        let page = PageScaleConstraints::Resolve(
            PHONE,
            "width=device-width, initial-scale=1, minimum-scale=.5, maximum-scale=2",
        );
        assert_eq!(page.FitToContentsWidth(402, 1351), (1., 0.5, 2.));
        let fixed = PageScaleConstraints::Resolve(
            PHONE,
            "width=device-width,initial-scale=.5,user-scalable=no",
        );
        assert_eq!(fixed.layout.width, 804.);
        assert_eq!(fixed.FitToContentsWidth(402, 1351), (0.5, 0.5, 0.5));
    }
}
