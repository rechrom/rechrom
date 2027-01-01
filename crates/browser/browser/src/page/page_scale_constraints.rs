//! Blink ViewportDescription::Resolve and PageScaleConstraintsSet for a
//! mobile layout viewport. Layout sizes are CSS pixels. The frame and scroll
//! bounds use Layout's zoomed pixels, independent of the pinch scale.
use super::*;
use layout::values::Size;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PageScaleConstraints {
    pub(super) layout: Size,
    pub(super) initial: Option<f32>,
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
    pub(super) fn FitToContentsWidth(self, width: i32, contents: i32) -> (f32, f32, f32) {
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
    // Only present when ViewportEnabled. A desktop widget is already
    // represented by LocalFrameView's layout size.
    widget: Option<Size>,
    viewport_meta_enabled: bool,
    pub(super) touch_zoom: bool,
    pub(super) resolved: Option<PageScaleConstraints>,
    generation: Option<u64>,
    meta: Option<Rc<str>>,
    pub(super) needs_reset: bool,
    pub(super) contents_width: i32,
}

impl PageScaleConstraintsSet {
    pub(super) fn EnableViewport(&mut self, widget: Size, meta: bool, touch_zoom: bool) {
        self.viewport_meta_enabled = meta;
        self.touch_zoom = touch_zoom;
        self.SetWidgetSize(widget);
    }

    pub(super) fn WidgetSize(&self) -> Option<Size> {
        self.widget
    }

    pub(super) fn Resize(&mut self, widget: Size) {
        if self.widget.is_some() {
            self.SetWidgetSize(widget);
        }
    }

    fn SetWidgetSize(&mut self, widget: Size) {
        if self.widget != Some(widget) {
            self.widget = Some(widget);
            self.resolved = None;
        }
    }

    pub(super) fn UpdatePageDefinedConstraints(
        &mut self,
        generation: u64,
        read_meta: impl FnOnce() -> Option<Rc<str>>,
    ) -> Option<Size> {
        let widget = self.widget?;
        let meta = if self.viewport_meta_enabled {
            read_meta()
        } else {
            None
        };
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
