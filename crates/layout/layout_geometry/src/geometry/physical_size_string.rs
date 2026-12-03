// cpp: layoutng_geometry/geometry/physical_size_string.cc:3-6
// PhysicalSize belongs to //src/foundation:blink_geometry_api, so the
// PhysicalSize::ToString member defined here is a free function.
use foundation::{PhysicalSize, StrCat, String};

// cpp: layoutng_geometry/geometry/physical_size_string.cc:9-11
#[allow(non_snake_case)]
pub fn PhysicalSizeToString(size: &PhysicalSize) -> String {
    StrCat(&[
        size.width.ToString().into(),
        String::from("x"),
        size.height.ToString().into(),
    ])
}

// cpp: layoutng_geometry/geometry/physical_size_string.cc:13-15
/// Display adapter for the C++ `operator<<(ostream&, PhysicalSize)`.
pub struct PhysicalSizeDisplay<'a>(pub &'a PhysicalSize);

impl std::fmt::Display for PhysicalSizeDisplay<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", PhysicalSizeToString(self.0))
    }
}
