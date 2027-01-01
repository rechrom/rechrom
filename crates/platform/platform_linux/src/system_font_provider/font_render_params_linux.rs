//! Chromium 6c1d401f, ui/gfx/font_render_params_linux.cc:121-194, 239-272
//! and ui/gfx/linux/fontconfig_util.cc:285-318. Native page defaults.

use super::{Api, OwnedPattern};
use platform::font::{FontHinting, FontRenderSettings};

/// The empty query reads the host settings without binding them to a
/// particular default family or size. The Page keeps this value for its
/// FontEngine and paint replay, so neither queries Fontconfig during layout.
pub fn ApplyFontRenderParams(render: &mut FontRenderSettings) {
    let Some(api) = Api::Get() else { return };
    // SAFETY: A null config selects Fontconfig's current configuration.
    // Both patterns are owned here and no Fontconfig pointer escapes.
    unsafe {
        let config = std::ptr::null_mut();
        let raw = (api.pattern_new)();
        if raw.is_null() {
            return;
        }
        let query = OwnedPattern { api, raw };
        (api.add_bool)(query.raw, c"scalable".as_ptr(), 1);
        api.AddString(query.raw, c"fontwrapper", "SFNT");
        if (api.substitute)(config, query.raw, 0) == 0 {
            return;
        }
        (api.defaults)(query.raw);
        let raw = (api.pattern_duplicate)(query.raw);
        if raw.is_null() {
            return;
        }
        let result = OwnedPattern { api, raw };
        for key in [c"family", c"pixelsize", c"size"] {
            (api.pattern_del)(result.raw, key.as_ptr());
        }
        if (api.substitute_with_pattern)(config, result.raw, query.raw, 1) == 0 {
            return;
        }
        // FontRenderParams defaults antialiasing to true and hinting to
        // medium when a property is absent. FC_HINTING=false disables it.
        let mut antialias = 1;
        (api.get_bool)(result.raw, c"antialias".as_ptr(), 0, &mut antialias);
        render.antialiased_text_enabled = antialias != 0;
        render.autohinter = api.Bool(result.raw, c"autohint");
        let mut hinting = 0;
        render.hinting = Some(if !render.antialiased_text_enabled {
            FontHinting::Full
        } else if (api.get_bool)(result.raw, c"hinting".as_ptr(), 0, &mut hinting) != 0 {
            FontHinting::Medium
        } else if hinting == 0 {
            FontHinting::None
        } else {
            match api.Integer(result.raw, c"hintstyle", 0) {
                1 => FontHinting::Slight,
                2 => FontHinting::Medium,
                3 => FontHinting::Full,
                _ => FontHinting::None,
            }
        });
        let rgba = api.Integer(result.raw, c"rgba", 0);
        render.lcd_text_enabled = render.antialiased_text_enabled && matches!(rgba, 1..=4);
        render.lcd_bgr_order = render.lcd_text_enabled && rgba == 2;
    }
}
