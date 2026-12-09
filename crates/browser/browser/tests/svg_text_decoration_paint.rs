//! SVG text decorations use the declaring ancestor's paint, not the leaf
//! LayoutSVGInlineText paint.  Paint-order remains stroke/fill ordered.

mod support;
use support::test_thread;

use browser::page::Page;
use layout::{values::{FontFace, NodeKind}, result::PaintFragmentCursor};
use paint::artifact::DecorationPaintPass;
use std::{cell::RefCell, io, rc::Rc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

struct Operation(Option<URLResponse>);

impl URLLoadOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}

struct FixtureLoader(Vec<u8>);

impl URLLoader for FixtureLoader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        Ok(Box::new(Operation(Some(URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            mime_type: "text/html".into(),
            body: self.0.clone(),
            ..Default::default()
        }))))
    }
}

fn find_svg_text(fragment: PaintFragmentCursor<'_>) -> Option<PaintFragmentCursor<'_>> {
    let paint = fragment.PaintData();
    if paint.paint.SourceKind() == NodeKind::kText && paint.ViewSvgText().is_some() {
        return Some(fragment);
    }
    fragment.Children().into_iter().find_map(find_svg_text)
}

#[test]
fn svg_decoration_uses_declaring_ancestor_and_paint_order() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let html = br#"<!doctype html><body style="margin:0"><svg width="320" height="100">
          <text y="40" style="font:20px DecorationFixture;fill:red;stroke:green;stroke-width:2px;paint-order:stroke fill;text-decoration-line:underline;text-decoration-style:dashed;outline:3px solid black">
            <tspan style="fill:blue;stroke:purple">Decorated</tspan>
          </text>
        </svg>"#;
        let registry = browser::CreateLayoutRegistry();
        let mut constraints = browser::CreatePageHostEnvironment(320, 100);
        constraints.fonts = vec![FontFace {
            family: "DecorationFixture".into(),
            bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
                .as_slice()
                .into(),
            ..Default::default()
        }]
        .into();
        let mut page = Page::Create(
            Rc::new(RefCell::new(FixtureLoader(html.to_vec()))),
            Rc::new(RefCell::new(
                image_decoders::skia_image_decoder::SkiaImageDecoder,
            )),
            Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
            constraints,
            None,
            None,
        );
        page.Open("https://svg-decoration.test/", 16_384, 4_096)
            .unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() {
                break;
            }
        }
        assert!(!page.IsLoading());

        let frame = page.CurrentFrame().unwrap();
        let frame_artifact = page.CurrentPaintArtifact().unwrap().clone();
        let text = find_svg_text(PaintFragmentCursor::FromHandle(&frame.fragments))
            .expect("SVG inline text fragment");
        let text_data = text.PaintData();
        let decoration = text_data
            .paint
            .SvgTextDecorationSource(text_data.Style().expect("live text style"))
            .expect("declaring SVG decoration style");
        let decoration_style = decoration.style;
        assert!(decoration_style.FillPaint().HasColor(), "ancestor fill");
        assert!(decoration_style.StrokePaint().HasColor(), "ancestor stroke");
        let (red, green, blue) = decoration_style
            .ResolvedColor(decoration_style.FillPaint().GetColor(), None)
            .ToSRGB();
        assert!(red > 0.99 && green < 0.01 && blue < 0.01);
        let (red, green, blue) = decoration_style
            .ResolvedColor(decoration_style.StrokePaint().GetColor(), None)
            .ToSRGB();
        assert!(green > 0.49 && red < 0.01 && blue < 0.01);

        let passes: Vec<_> = frame_artifact
            .items
            .iter()
            .filter(|item| item.is_text_decoration && !item.is_shadow)
            .map(|item| item.decoration_paint_pass)
            .collect();
        assert!(
            passes.len() >= 2,
            "SVG decoration passes: {passes:?}; applied={}; ops={:?}",
            text_data
                .Style()
                .is_some_and(|style| style.HasAppliedTextDecorations()),
            frame_artifact
                .items
                .iter()
                .map(|item| (item.r#type, item.is_text_decoration))
                .collect::<Vec<_>>()
        );
        assert_eq!(passes[0], DecorationPaintPass::SvgStroke);
        assert_eq!(passes[1], DecorationPaintPass::SvgFill);
    });
}
