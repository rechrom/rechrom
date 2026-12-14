//! The host's default time zone for ECMA-402. In Chromium, V8's
//! Intl::DefaultTimeZone asks ICU's TimeZone::detectHostTimeZone, whose
//! platform half (icu/source/common/putil.cpp uprv_tzname,
//! wintz.cpp uprv_detectWindowsTimeZone) reads the OS. The embedding samples
//! the same OS facts here and hands them to the script runtime as a typed
//! value; the runtime maps them to a CLDR zone without OS calls.
use javascript::quickjs_javascript_runtime::HostTimeZone;

#[cfg(target_os = "windows")]
pub(crate) fn current() -> Option<HostTimeZone> {
    #[repr(C)]
    struct SystemTime {
        fields: [u16; 8],
    }
    // DYNAMIC_TIME_ZONE_INFORMATION (timezoneapi.h).
    #[repr(C)]
    struct DynamicTimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
        time_zone_key_name: [u16; 128],
        dynamic_daylight_time_disabled: u8,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDynamicTimeZoneInformation(information: *mut DynamicTimeZoneInformation) -> u32;
        fn GetUserDefaultGeoName(name: *mut u16, count: i32) -> i32;
    }
    const TIME_ZONE_ID_INVALID: u32 = u32::MAX;
    fn wide(units: &[u16]) -> String {
        let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    }
    // SAFETY: both calls write into caller-owned, correctly sized buffers.
    let (key_name, region) = unsafe {
        let mut information: DynamicTimeZoneInformation = std::mem::zeroed();
        if GetDynamicTimeZoneInformation(&mut information) == TIME_ZONE_ID_INVALID {
            return None;
        }
        // uprv_detectWindowsTimeZone refines the windowsZones mapping by the
        // user's geographic region (GetGeoInfoW(GetUserGeoID, GEO_ISO2)).
        let mut geo = [0u16; 16];
        let length = GetUserDefaultGeoName(geo.as_mut_ptr(), geo.len() as i32);
        let region = (length > 1)
            .then(|| wide(&geo))
            .filter(|region| region.len() == 2 && region.chars().all(|c| c.is_ascii_alphabetic()));
        (wide(&information.time_zone_key_name), region)
    };
    (!key_name.is_empty()).then_some(HostTimeZone::Windows { key_name, region })
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn current() -> Option<HostTimeZone> {
    // uprv_tzname: TZ when set, then the zone the /etc/localtime symlink
    // names below a zoneinfo directory (macOS: /var/db/timezone/zoneinfo),
    // then Debian's /etc/timezone.
    fn below_zoneinfo(path: &str) -> Option<String> {
        let at = path.rfind("zoneinfo/")?;
        Some(path[at + "zoneinfo/".len()..].to_owned())
    }
    if let Some(tz) = std::env::var_os("TZ") {
        let tz = tz.to_string_lossy();
        let tz = tz.strip_prefix(':').unwrap_or(&tz);
        if !tz.is_empty() {
            let name = if tz.starts_with('/') {
                below_zoneinfo(tz)
            } else {
                Some(tz.to_owned())
            };
            if let Some(name) = name {
                return Some(HostTimeZone::Iana(name));
            }
        }
    }
    if let Some(name) = std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|target| below_zoneinfo(&target.to_string_lossy()))
    {
        return Some(HostTimeZone::Iana(name));
    }
    std::fs::read_to_string("/etc/timezone")
        .ok()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .map(HostTimeZone::Iana)
}
