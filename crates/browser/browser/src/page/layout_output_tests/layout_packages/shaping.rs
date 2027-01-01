use super::*;
use crate::{
    BrowserContext, ContextOptions, FontComponents, FontRun, FontServices, FontShapingEngine,
    IFontShapingEngine, Utf16Run,
};
use std::sync::{atomic::Ordering::Relaxed, Mutex};

/// Keep real glyphs, clusters and fallback. Change only the advances that
/// intrinsic measurement and the line breaker must both consume.
struct AdvanceProbe {
    step: i32,
    calls: AtomicUsize,
    mixed: Mutex<Vec<std::ops::Range<u32>>>,
    latin: Mutex<Vec<std::ops::Range<u32>>>,
}

impl IFontShapingEngine for AdvanceProbe {
    fn Shape(&self, run: &FontRun<'_>) -> Utf16Run {
        let mut result = FontShapingEngine.Shape(run);
        if run.text.iter().copied().eq("abcαβγ".encode_utf16()) {
            self.mixed.lock().unwrap().push(run.range.clone());
        } else if run
            .text
            .starts_with(&[b'a' as u16, b'b' as u16, b'c' as u16])
        {
            self.calls.fetch_add(1, Relaxed);
            self.latin.lock().unwrap().push(run.range.clone());
            for glyph in &mut result.glyphs {
                glyph.x_advance = self.step << 16;
            }
        }
        result
    }
}

fn shaping_context(step: i32) -> (BrowserContext, Arc<AdvanceProbe>) {
    let probe = Arc::new(AdvanceProbe {
        step,
        calls: AtomicUsize::new(0),
        mixed: Mutex::default(),
        latin: Mutex::default(),
    });
    let fonts = FontServices::new(
        FontComponents {
            shaping: Some(probe.clone()),
            ..Default::default()
        },
        None,
    );
    let context = BrowserContext::new(None, ContextOptions::new(fonts.into()));
    (context, probe)
}

#[test]
fn math_token_ink_and_width_follow_the_document_shaper() {
    crate::test_thread::run(|| {
        for step in [13, 19] {
            let (context, probe) = shaping_context(step);
            let mut page = optional::host_page(
                &context,
                layout::LayoutOptions {
                    mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine)),
                    ..Default::default()
                },
            );
            for text in ["abc", "abcd"] {
                let before = probe.calls.load(Relaxed);
                page.ParseDocumentSource(&format!(
                    r#"<!doctype html><math display="block" style="font:20px sans-serif;width:max-content">
                    <mtext id="box">{text}</mtext></math>"#
                )).unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                let rect = &geometry(&page.state, id(&page.state, "box"))[0];
                assert_eq!(rect.width, f64::from(step) * text.len() as f64);
                assert!(rect.height > 0.);
                let after = probe.calls.load(Relaxed);
                assert!(after > before);
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(probe.calls.load(Relaxed), after);
            }
        }
    });
}

#[test]
fn font_shaping_drives_inline_measurement_and_line_breaks() {
    crate::test_thread::run(|| {
        for step in [13, 19] {
            let (context, probe) = shaping_context(step);
            let alloc = context.memory_allocator.child("Page");
            let rendering = PageRendering::default_in(&alloc, context.options.fonts.render, None);
            let mut config = PageConfig::new(&context, 320., 200., rendering);
            config.allocator = Some(alloc);
            let mut page = Page::new(config).unwrap();
            for (text, width) in [
                ("abc", "max-content"),
                ("abcd", "max-content"),
                ("abcdef", "44px"),
                ("abcαβγ", "max-content"),
            ] {
                page.ParseDocumentSource(&format!(
                    "<!doctype html><div id='box' style='font:20px/20px sans-serif;width:{width};word-break:break-all'>{text}</div>"
                )).unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                let rect = &geometry(&page.state, id(&page.state, "box"))[0];
                match text {
                    "abcαβγ" => {
                        let runs = probe.mixed.lock().unwrap();
                        assert!(runs.contains(&(0..3)) && runs.contains(&(3..6)), "{runs:?}");
                    }
                    "abcdef" => {
                        assert_eq!(rect.width, 44.);
                        assert_eq!(rect.height, if step == 13 { 40. } else { 60. });
                    }
                    _ => assert_eq!(rect.width, f64::from(step) * text.len() as f64),
                }
                let count = probe.calls.load(Relaxed);
                assert!(count > 0);
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(probe.calls.load(Relaxed), count);
            }
            // Losing the prepared items before the edit used to send the
            // entire paragraph back through the shaper on every change.
            let text = "abcdefghijklmnopqrstuvwxyz0123456789";
            page.ParseDocumentSource(&format!(
                "<!doctype html><div id='box' style='font:20px/20px sans-serif;width:max-content'>{text}</div>"
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let node = inline::text_id(&page, text);
            for (offset, count, value, length) in
                [(12, 1, "WW", 37), (9, 0, "M", 38), (10, 2, "", 36)]
            {
                probe.latin.lock().unwrap().clear();
                inline::edit(&mut page, node, offset, count, value);
                let rect = &geometry(&page.state, id(&page.state, "box"))[0];
                assert_eq!(rect.width, f64::from(step * length));
                let ranges = probe.latin.lock().unwrap();
                assert!(
                    ranges.iter().any(|r| r.contains(&(offset as u32))),
                    "{ranges:?}"
                );
                assert!(
                    ranges.iter().all(|r| r.len() < length as usize),
                    "{ranges:?}"
                );
            }
        }
    });
}
