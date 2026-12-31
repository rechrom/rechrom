#![cfg(target_vendor = "apple")]

use font_engine::{description::FontVariation, embedder::IFontRasterEngine};
use raster::FontRasterBackendFactory;

const OPSZ: u32 = u32::from_be_bytes(*b"opsz");
const WGHT: u32 = u32::from_be_bytes(*b"wght");

fn variations(values: &[(u32, f32)]) -> Vec<FontVariation> {
    values
        .iter()
        .map(|(tag, value)| FontVariation {
            tag: *tag,
            value: *value,
        })
        .collect()
}

#[test]
#[ignore = "diagnostic matrix for Chromium/CoreText variable-font metric parity"]
fn mona_sans_variable_axes_change_dpr2_metrics() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../work/MonaSansVF-wdth-wght-opsz-7a868ff47c93bd97.woff2",
    ))
    .expect("Mona Sans diagnostic fixture");
    let factory = FontRasterBackendFactory::new(raster::FontRenderSettings::default());
    let bytes = font_engine::embedder::SharedFontBytes::from(bytes.as_slice());
    let cases = [
        ("defaults", variations(&[])),
        ("wght440", variations(&[(WGHT, 440.0)])),
        ("opsz56", variations(&[(OPSZ, 56.0)])),
        ("wght440_opsz56", variations(&[(WGHT, 440.0), (OPSZ, 56.0)])),
        ("opsz56_wght440", variations(&[(OPSZ, 56.0), (WGHT, 440.0)])),
        ("wght440_opsz14", variations(&[(WGHT, 440.0), (OPSZ, 14.0)])),
    ];

    for (name, axes) in cases {
        let backend = factory.Create(&font_engine::description::FontFace {
            bytes: bytes.clone(),
            variations: axes,
            resolved_family: "Mona Sans VF".into(),
            metrics_family: "Mona Sans VF".into(),
            weight: 440.,
            ..Default::default()
        });
        for size in [56.0, 112.0] {
            let metrics = backend.Metrics(size, false, false);
            eprintln!(
                "{name:>18} size={size:>5.1} ascent={:.6} descent={:.6} leading={:.6} cap={:.6} x={:.6}",
                metrics.ascent,
                metrics.descent,
                metrics.leading,
                metrics.cap_height,
                metrics.x_height,
            );
        }
    }
}
