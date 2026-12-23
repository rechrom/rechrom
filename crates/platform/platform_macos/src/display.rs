//! ScreenMac monitor facts. Only the window's UI sequence reads AppKit.
use platform::display::{ColorGamut, ScreenInfo, ScreenRect};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn RechromReadDisplay(display: u32, values: *mut f64) -> bool;
}

pub fn populate(id: u32, info: &mut ScreenInfo) {
    info.display_id = Some(id);
    let mut values = [0.0; 11];
    // SAFETY: the AppKit helper synchronously fills at most 11 doubles.
    if !unsafe { RechromReadDisplay(id, values.as_mut_ptr()) } {
        return;
    }
    let rect = |i: usize| {
        ScreenRect::new(
            values[i].round() as i32,
            values[i + 1].round() as i32,
            values[i + 2].round() as i32,
            values[i + 3].round() as i32,
        )
    };
    info.rect = rect(0);
    info.available_rect = rect(4);
    info.orientation_angle = values[8].round() as u16 % 360;
    if values[9] != 0.0 {
        info.gamut = ColorGamut::DisplayP3;
    }
    if values[10] > 1.0 {
        info.supports_hdr = true;
        info.depth = 30;
        info.depth_per_component = 10;
    }
}
