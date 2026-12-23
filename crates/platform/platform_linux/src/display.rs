//! X11 work area and output orientation (ui/display/util/x11/ and
//! ui/base/x/x11_display_util.cc). No X server is opened on Wayland.
use platform::display::{ScreenInfo, ScreenRect};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::{ConnectionExt as _, Rotation},
        xproto::{Atom, AtomEnum, ConnectionExt as _, VisualClass, Visualtype, Window},
    },
    rust_connection::RustConnection,
};

pub struct X11Display {
    connection: RustConnection,
    root: Window,
    depth: u8,
    depth_per_component: u8,
    desktop: Atom,
    work_area: Atom,
}

impl X11Display {
    pub fn open(screen: i32) -> Option<Self> {
        let (connection, _) = x11rb::connect(None).ok()?;
        let root = connection
            .setup()
            .roots
            .get(usize::try_from(screen).ok()?)?;
        let visual = root
            .allowed_depths
            .iter()
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.visual_id == root.root_visual)?;
        let desktop = connection
            .intern_atom(false, b"_NET_CURRENT_DESKTOP")
            .ok()?;
        let work_area = connection.intern_atom(false, b"_NET_WORKAREA").ok()?;
        Some(Self {
            root: root.root,
            depth: root.root_depth,
            depth_per_component: bits_per_component(visual),
            desktop: desktop.reply().ok()?.atom,
            work_area: work_area.reply().ok()?.atom,
            connection,
        })
    }

    pub fn populate(&self, crtc: u32, monitor: ScreenRect, info: &mut ScreenInfo) {
        info.display_id = Some(crtc);
        info.depth = u16::from(self.depth);
        info.depth_per_component = self.depth_per_component;
        info.monochrome = self.depth == 1;

        // Issue all queries together. _NET_WORKAREA has one rectangle per
        // virtual desktop, in root pixels. The window manager may omit it.
        let desktop =
            self.connection
                .get_property(false, self.root, self.desktop, AtomEnum::CARDINAL, 0, 1);
        let work = self.connection.get_property(
            false,
            self.root,
            self.work_area,
            AtomEnum::CARDINAL,
            0,
            4096,
        );
        let rotation = self
            .connection
            .randr_get_crtc_info(crtc, x11rb::CURRENT_TIME);
        if let Some(crtc) = rotation.ok().and_then(|c| c.reply().ok()) {
            info.orientation_angle = rotation_angle(crtc.rotation);
        }
        let current = desktop
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|property| property.value32()?.next())
            .unwrap_or(0);
        let Some(property) = work.ok().and_then(|c| c.reply().ok()) else {
            return;
        };
        let Some(values) = property.value32() else {
            return;
        };
        if let Some(area) = work_area(values, current, monitor) {
            info.available_rect = area.to_dip(info.device_scale_factor);
        }
    }
}

// ui/base/x/x11_display_util.cc:196-226, DefaultBitsPerComponent.
// Some 30-bit visuals advertise an inaccurate bits_per_rgb_value.
fn bits_per_component(visual: &Visualtype) -> u8 {
    if matches!(
        visual.class,
        VisualClass::DIRECT_COLOR | VisualClass::TRUE_COLOR
    ) {
        let bits = visual.red_mask.count_ones();
        if bits == visual.green_mask.count_ones() && bits == visual.blue_mask.count_ones() {
            return bits as u8;
        }
    }
    if visual.colormap_entries.is_power_of_two() {
        return visual.colormap_entries.ilog2() as u8;
    }
    visual.bits_per_rgb_value
}

// ui/base/x/x11_display_util.cc:446-461 maps the RandR rotation
// directly to Display::Rotation. Reflection flags do not rotate the screen.
fn rotation_angle(rotation: Rotation) -> u16 {
    match u16::from(rotation) & 0xf {
        bits if bits == u16::from(Rotation::ROTATE90) => 90,
        bits if bits == u16::from(Rotation::ROTATE180) => 180,
        bits if bits == u16::from(Rotation::ROTATE270) => 270,
        _ => 0,
    }
}

fn work_area(
    values: impl Iterator<Item = u32>,
    desktop: u32,
    monitor: ScreenRect,
) -> Option<ScreenRect> {
    let mut words = values.skip((desktop as usize).checked_mul(4)?);
    let area = ScreenRect::new(
        words.next()? as i32,
        words.next()? as i32,
        i32::try_from(words.next()?).ok()?,
        i32::try_from(words.next()?).ok()?,
    );
    monitor.intersection(area)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn randr_rotation_uses_the_display_angle() {
        assert_eq!(rotation_angle(Rotation::ROTATE0), 0);
        assert_eq!(rotation_angle(Rotation::ROTATE90 | Rotation::REFLECT_X), 90);
        assert_eq!(rotation_angle(Rotation::ROTATE180), 180);
        assert_eq!(rotation_angle(Rotation::ROTATE270), 270);
    }

    #[test]
    fn work_area_clips_the_current_desktop_before_scaling() {
        let monitor = ScreenRect::new(1920, 0, 2560, 1440);
        let words = [0, 0, 4480, 1440, 0, 48, 4480, 1392];
        assert_eq!(
            work_area(words.into_iter(), 1, monitor)
                .unwrap()
                .to_dip(2.0),
            ScreenRect::new(960, 24, 1280, 696)
        );
        assert!(work_area(words.into_iter(), 2, monitor).is_none());
        assert!(work_area(words.into_iter(), u32::MAX, monitor).is_none());
    }
}
