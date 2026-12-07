//! Browser constraint snapshots share the platform font catalog's font files
//! instead of copying them (moved from the font catalog's unit tests when the
//! catalog moved to the `platform` crate).
#![allow(non_snake_case)]

use font_engine::embedder::SharedFontBytes;

#[test]
fn font_aliases_and_constraint_snapshots_share_font_files() {
    let space = browser::CreateBrowserConstraints(1280, 900);
    let snapshot = space.clone();
    let another_page = browser::CreateBrowserConstraints(1024, 768);
    for ((face, copy), other) in space.fonts.iter().zip(&snapshot.fonts).zip(&another_page.fonts) {
        assert!(SharedFontBytes::ptr_eq(&face.bytes, &copy.bytes));
        assert!(SharedFontBytes::ptr_eq(&face.bytes, &other.bytes));
    }
    for (i, a) in space.fonts.iter().enumerate() {
        for b in &space.fonts[i + 1..] {
            if a.bytes == b.bytes {
                assert!(SharedFontBytes::ptr_eq(&a.bytes, &b.bytes), "font aliases copied {}", a.family);
            }
        }
    }
}
