//! Public PrePaint boundary for injected SVG text outlines.
use paint_input_types::layout_input::Offset;
use paint_input_types::paint_input::{
    PaintShader, PaintShaderKind, SvgPatternCommand, SvgPatternData,
};
use paint_input_types::PaintResources;
use prepaint::paint_shader_resolver::ResolvePaintShader;
use std::sync::Arc;

#[test]
fn svg_text_clip_and_pattern_borrow_the_same_outline_service() {
    use font_engine::description::FontFace;
    use font_engine::embedder::{
        ClipTextRequest, IFontOutlineEngine, OutlineCommand, OutlineVerb, OutlinedGlyph,
    };
    use paint_input_types::paint_input::{
        SvgClipPathChild, SvgClipPathGraph, SvgClipPathUnits, SvgClipText, SvgPatternText,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Outlines {
        calls: AtomicUsize,
        catalog: usize,
    }
    impl IFontOutlineEngine for Outlines {
        fn Shape(
            &self,
            request: &ClipTextRequest<'_>,
            faces: &[FontFace],
        ) -> Result<Vec<OutlinedGlyph>, String> {
            assert_eq!(request.text, "X");
            assert_eq!(faces[0].family, "Host");
            assert_eq!(faces.as_ptr() as usize, self.catalog);
            self.calls.fetch_add(1, Ordering::Relaxed);
            let command = |verb, x, y| OutlineCommand {
                verb,
                values: [x, y, 0., 0., 0., 0.],
            };
            Ok(vec![OutlinedGlyph {
                commands: vec![
                    command(OutlineVerb::MoveTo, 0., 0.),
                    command(OutlineVerb::LineTo, 4., 0.),
                    command(OutlineVerb::LineTo, 0., 6.),
                    command(OutlineVerb::Close, 0., 0.),
                ],
                cluster: 0,
                x_offset: 1.,
                y_offset: 2.,
                advance: 5.,
            }])
        }
    }

    let defaults = font_engine::embedder::FontComponents::default();
    assert_eq!(
        defaults.outlines.is_some(),
        foundation::WEB_MODULES.svg.is_some()
    );
    if defaults.outlines.is_none() {
        return;
    }
    let fonts = vec![FontFace {
        family: "Host".into(),
        ..Default::default()
    }];
    let outlines = Arc::new(Outlines {
        calls: AtomicUsize::new(0),
        catalog: fonts.as_ptr() as usize,
    });
    let mut resources = PaintResources {
        fonts: fonts.into(),
        font_outlines: Some(outlines.clone()),
        ..Default::default()
    };
    let text = SvgClipText {
        text: "X".into(),
        font_size: 12.,
        ..Default::default()
    };
    let pattern = SvgPatternCommand::DrawText(SvgPatternText {
        text: text.clone(),
        paint: Default::default(),
        reset_cursor: true,
    });
    let size = (80., 40.);
    let shader = PaintShader {
        kind: PaintShaderKind::kPattern,
        tile_width: size.0,
        tile_height: size.1,
        pattern: Some(Arc::new(SvgPatternData {
            commands: vec![pattern],
            ..Default::default()
        })),
        ..Default::default()
    };
    let render_pattern = |resources: &PaintResources| {
        ResolvePaintShader(&shader, Some(resources), Offset::default(), None)
            .pattern
            .unwrap()
    };
    let rendered = render_pattern(&resources);
    let commands = &rendered.commands;
    let [SvgPatternCommand::DrawGlyph(glyph)] = commands.as_slice() else {
        panic!("expected a glyph path")
    };
    let mut graph = SvgClipPathGraph {
        id: "clip".into(),
        units: SvgClipPathUnits::kUserSpaceOnUse,
        transform: Default::default(),
        children: vec![SvgClipPathChild {
            commands: Vec::new(),
            geometry: None,
            text: Some(text),
            even_odd: false,
            transforms: Vec::new(),
        }],
        unsupported: None,
    };
    let resolve = |graph: &SvgClipPathGraph| {
        let mut error = None;
        let mut path = Vec::new();
        let bounds = prepaint::pre_paint_tree_walk::ResolveReferenceClipPath(
            graph,
            paint_artifact::PaintRect {
                x: 0.,
                y: 0.,
                width: size.0,
                height: size.1,
            },
            Offset::default(),
            1.,
            true,
            None,
            None,
            Some(&resources),
            &mut error,
            &mut path,
            &mut Vec::new(),
        );
        (error, path, bounds)
    };
    let (error, path, bounds) = resolve(&graph);
    assert_eq!(error, None);
    assert_eq!(path, glyph.shape.path);
    assert_eq!(
        (bounds.x, bounds.y, bounds.width, bounds.height),
        (1., 2., 4., 6.)
    );
    assert_eq!(outlines.calls.load(Ordering::Relaxed), 2);
    graph.children.push(graph.children[0].clone());
    assert!(resolve(&graph).0.unwrap().contains("union/mask"));
    let previous = resources.clone();
    resources.font_outlines = None;
    assert!(resources != previous);
    assert!(!layout::result::SamePaintResourcesFor(
        &Arc::new(previous),
        &Arc::new(resources.clone()),
        layout::result::RESOURCE_USAGE_WITHOUT_IMAGE_CLIENTS,
    ));
    assert!(render_pattern(&resources).commands.is_empty());

    // Restoring the built-in service must also work with a real outline.
    resources.font_outlines = defaults.outlines;
    resources.fonts[0].bytes = font_engine::embedder::SharedFontBytes::from_static(include_bytes!(
        "../../../../../assets/fonts/Roboto-Regular.ttf"
    ));
    let native = render_pattern(&resources);
    assert!(
        matches!(native.commands.as_slice(), [SvgPatternCommand::DrawGlyph(glyph)] if !glyph.shape.path.is_empty())
    );
}
