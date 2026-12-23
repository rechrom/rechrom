//! The common color dialog (commdlg.h ChooseColorW), shown fully open
//! with the input's color selected and its datalist suggestions as the
//! custom colors.
use std::ffi::c_void;
use std::ptr;

/// CHOOSECOLORW (commdlg.h).
#[repr(C)]
struct ChooseColorParams {
    l_struct_size: u32,
    hwnd_owner: *mut c_void,
    h_instance: *mut c_void,
    rgb_result: u32,
    lp_cust_colors: *mut u32,
    flags: u32,
    l_cust_data: isize,
    lpfn_hook: *const c_void,
    lp_template_name: *const u16,
}
const CC_RGBINIT: u32 = 0x1;
const CC_FULLOPEN: u32 = 0x2;
const CC_ANYCOLOR: u32 = 0x100;

#[link(name = "comdlg32")]
extern "system" {
    fn ChooseColorW(params: *mut ChooseColorParams) -> i32;
}

/// SkColor (0xAARRGGBB) → COLORREF (0x00BBGGRR).
fn to_colorref(color: u32) -> u32 {
    let r = (color >> 16) & 0xFF;
    let g = (color >> 8) & 0xFF;
    let b = color & 0xFF;
    r | (g << 8) | (b << 16)
}
/// COLORREF → opaque SkColor.
fn from_colorref(color: u32) -> u32 {
    let r = color & 0xFF;
    let g = (color >> 8) & 0xFF;
    let b = (color >> 16) & 0xFF;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// The chosen color, None when the dialog was dismissed.
pub fn choose_color(initial: u32, suggestions: &[(u32, String)]) -> Option<u32> {
    // The dialog's sixteen custom colors: the suggestions first, then
    // white.
    let mut custom = [0x00FF_FFFFu32; 16];
    for (slot, (color, _)) in custom.iter_mut().zip(suggestions) {
        *slot = to_colorref(*color);
    }
    let mut params = ChooseColorParams {
        l_struct_size: std::mem::size_of::<ChooseColorParams>() as u32,
        // Gap: no owner window, so the dialog is not modal to the
        // browser window.
        hwnd_owner: ptr::null_mut(),
        h_instance: ptr::null_mut(),
        rgb_result: to_colorref(initial),
        lp_cust_colors: custom.as_mut_ptr(),
        flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
        l_cust_data: 0,
        lpfn_hook: ptr::null(),
        lp_template_name: ptr::null(),
    };
    let chosen = unsafe { ChooseColorW(&mut params) };
    (chosen != 0).then(|| from_colorref(params.rgb_result))
}
