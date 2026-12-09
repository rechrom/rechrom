//! SVG document images keep their root background on the SVG element.

mod support;
use support::test_thread;

use std::sync::Arc;

use image_resource::{ContainerKey, DocumentImageDecoder};

const ROOT_BACKGROUND_SVG: &[u8] = br#"
<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"
     style="background:rgb(255, 0, 0)">
  <rect x="16" y="8" width="16" height="16" fill="blue"/>
</svg>
"#;

#[test]
fn svg_document_root_background_is_not_transferred_to_the_html_canvas() {
    test_thread::run(|| {
        let registry = browser::CreateLayoutRegistry();
        let mut decoder = browser::CreateSVGImageDecoder(&registry);
        let container = ContainerKey::new(64, 32, 1.0, 1.0);
        let created = decoder
            .create(
                29,
                Arc::from(ROOT_BACKGROUND_SVG),
                "image/svg+xml",
                &container,
            )
            .unwrap();
        let record = paint::artifact::downcast_document_paint_record::<
            paint::artifact::DocumentPaintArtifactRecord,
        >(&created.initial_frame.record)
        .unwrap();
        let artifact = paint::artifact::DocumentRecordArtifact(record).unwrap();

        assert!(artifact.display_items.get(&paint::artifact::artifact_access()).iter().all(|item| item
            .id
            .r#type
            .TypeAsDebugString()
            != "DocumentBackground"));
        assert!(artifact.display_items.get(&paint::artifact::artifact_access()).iter().any(|item| item
            .id
            .r#type
            .TypeAsDebugString()
            == "BoxDecorationBackground"));
    });
}
