use style_values::NativeSystemColors;

// winuser.h GetSysColor indices.
const COLOR_SCROLLBAR: i32 = 0;
const COLOR_WINDOW: i32 = 5;
const COLOR_WINDOWTEXT: i32 = 8;
const COLOR_HIGHLIGHT: i32 = 13;
const COLOR_HIGHLIGHTTEXT: i32 = 14;
const COLOR_BTNFACE: i32 = 15;
const COLOR_GRAYTEXT: i32 = 17;
const COLOR_BTNTEXT: i32 = 18;
const COLOR_HOTLIGHT: i32 = 26;
const COLOR_MENUHILIGHT: i32 = 29;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetSysColor(index: i32) -> u32;
}

// skia::COLORREFToSkColor (skia/ext/skia_utils_win.cc): COLORREF is
// 0x00BBGGRR; the SkColor is opaque 0xFFRRGGBB.
fn SysColor(index: i32) -> u32 {
    // SAFETY: GetSysColor takes a plain index and has no preconditions.
    let colorref = unsafe { GetSysColor(index) };
    let r = colorref & 0xFF;
    let g = (colorref >> 8) & 0xFF;
    let b = (colorref >> 16) & 0xFF;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

pub fn GetCurrentSysColors() -> Option<NativeSystemColors> {
    Some(NativeSystemColors {
        btn_face: SysColor(COLOR_BTNFACE),
        btn_text: SysColor(COLOR_BTNTEXT),
        gray_text: SysColor(COLOR_GRAYTEXT),
        highlight: SysColor(COLOR_HIGHLIGHT),
        highlight_text: SysColor(COLOR_HIGHLIGHTTEXT),
        hotlight: SysColor(COLOR_HOTLIGHT),
        menu_hilight: SysColor(COLOR_MENUHILIGHT),
        scrollbar: SysColor(COLOR_SCROLLBAR),
        window: SysColor(COLOR_WINDOW),
        window_text: SysColor(COLOR_WINDOWTEXT),
    })
}
