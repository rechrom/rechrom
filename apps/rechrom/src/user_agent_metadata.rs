//! The embedder's User-Agent Client Hints metadata: components/
//! embedder_support/user_agent_utils.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15 (GetUserAgentMetadata and the
//! brand-list GREASE algorithm), with the OS facts it reads
//! (GetPlatformVersion, GetCpuArchitecture, GetCpuBitness, IsWoW64) sampled
//! here, in the embedding, and handed to the engines as one typed
//! `UserAgentMetadata` (the network service's Sec-CH-UA headers and every
//! Window's NavigatorUA::userAgentData).
use std::sync::OnceLock;

use weborigin::user_agent_metadata::{
    UserAgentBrandList, UserAgentBrandVersion, UserAgentBrandVersionType, UserAgentMetadata,
};

/// version_info::GetProductName of a GOOGLE_CHROME_BRANDING build
/// (user_agent_utils.cc:166-168 adds it to the brand list unless
/// CHROMIUM_BRANDING): Rechrom reports the Chrome product in its
/// User-Agent string ("Chrome/<version>", navigator.vendor "Google Inc."),
/// so its brand list is Chrome's. `chrome --headless` keeps the same brands
/// (only GetUserAgentInternal's product token gains "Headless"; the brand
/// list does not read kHeadless).
const PRODUCT_BRAND: &str = "Google Chrome";

/// blink::kDesktopFormFactor (third_party/blink/public/common/user_agent/
/// user_agent_metadata.h).
const DESKTOP_FORM_FACTOR: &str = "Desktop";

/// embedder_support::GetUserAgentMetadata (user_agent_utils.cc:648-685)
/// without a command-line User-Agent override: the low-entropy brand list,
/// mobile bit and platform, then the high-entropy values. Computed once per
/// process, as Chromium caches the platform version (NoDestructor).
pub(crate) fn GetUserAgentMetadata() -> UserAgentMetadata {
    static METADATA: OnceLock<UserAgentMetadata> = OnceLock::new();
    METADATA
        .get_or_init(|| {
            let mobile = false;
            UserAgentMetadata {
                brand_version_list: GetUserAgentBrandList(UserAgentBrandVersionType::kMajorVersion),
                mobile,
                platform: GetPlatformForUAMetadata().to_owned(),
                brand_full_version_list: GetUserAgentBrandList(
                    UserAgentBrandVersionType::kFullVersion,
                ),
                full_version: loader::network::PRODUCT_VERSION.to_owned(),
                architecture: GetCpuArchitecture(),
                // BuildModelInfo (user_agent_utils.cc:853-868): Android only.
                model: String::new(),
                // GetFormFactorsClientHint (user_agent_utils.cc:687-700).
                form_factors: vec![DESKTOP_FORM_FACTOR.to_owned()],
                bitness: GetCpuBitness(),
                wow64: IsWoW64(),
                platform_version: GetPlatformVersion(),
            }
        })
        .clone()
}

/// GetUserAgentBrandList (user_agent_utils.cc:157-178): the GREASE brand,
/// "Chromium" and the product brand, each with the major or full version,
/// shuffled by the major version number.
fn GetUserAgentBrandList(output_version_type: UserAgentBrandVersionType) -> UserAgentBrandList {
    let major_version_number: usize = loader::network::PRODUCT_MAJOR_VERSION
        .parse()
        .expect("numeric major version");
    let brand_version = match output_version_type {
        UserAgentBrandVersionType::kFullVersion => loader::network::PRODUCT_VERSION,
        UserAgentBrandVersionType::kMajorVersion => loader::network::PRODUCT_MAJOR_VERSION,
    };
    GenerateBrandVersionList(
        major_version_number,
        Some(PRODUCT_BRAND),
        brand_version,
        output_version_type,
    )
}

/// GenerateBrandVersionList (user_agent_utils.cc:491-513).
fn GenerateBrandVersionList(
    seed: usize,
    brand: Option<&str>,
    version: &str,
    output_version_type: UserAgentBrandVersionType,
) -> UserAgentBrandList {
    let mut brand_version_list = vec![
        GetGreasedUserAgentBrandVersion(seed, output_version_type),
        UserAgentBrandVersion::new("Chromium", version),
    ];
    if let Some(brand) = brand {
        brand_version_list.push(UserAgentBrandVersion::new(brand, version));
    }
    ShuffleBrandList(brand_version_list, seed)
}

/// GetGreasedUserAgentBrandVersion (user_agent_utils.cc:549-565) with
/// GetProcessedGreasedBrandVersion (:517-547) for its single-component
/// version: the major version as is, the full version extended by
/// ".0.0.0".
fn GetGreasedUserAgentBrandVersion(
    seed: usize,
    output_version_type: UserAgentBrandVersionType,
) -> UserAgentBrandVersion {
    const GREASEY_CHARS: [&str; 11] = [" ", "(", ":", "-", ".", "/", ")", ";", "=", "?", "_"];
    const GREASED_VERSIONS: [&str; 3] = ["8", "99", "24"];
    let greasey_brand = format!(
        "Not{}A{}Brand",
        GREASEY_CHARS[seed % GREASEY_CHARS.len()],
        GREASEY_CHARS[(seed + 1) % GREASEY_CHARS.len()]
    );
    let greasey_version = GREASED_VERSIONS[seed % GREASED_VERSIONS.len()];
    let version = match output_version_type {
        UserAgentBrandVersionType::kFullVersion => format!("{greasey_version}.0.0.0"),
        UserAgentBrandVersionType::kMajorVersion => greasey_version.to_owned(),
    };
    UserAgentBrandVersion::new(greasey_brand, version)
}

/// GetRandomOrder (user_agent_utils.cc:237-262): a stable permutation of a
/// two- to four-entry list seeded by the major version.
fn GetRandomOrder(seed: usize, size: usize) -> Vec<usize> {
    assert!((2..=4).contains(&size));
    match size {
        2 => vec![seed % size, (seed + 1) % size],
        3 => {
            const ORDERS: [[usize; 3]; 6] =
                [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
            ORDERS[seed % ORDERS.len()].to_vec()
        }
        _ => {
            const ORDERS: [[usize; 4]; 24] = [
                [0, 1, 2, 3], [0, 1, 3, 2], [0, 2, 1, 3], [0, 2, 3, 1], [0, 3, 1, 2],
                [0, 3, 2, 1], [1, 0, 2, 3], [1, 0, 3, 2], [1, 2, 0, 3], [1, 2, 3, 0],
                [1, 3, 0, 2], [1, 3, 2, 0], [2, 0, 1, 3], [2, 0, 3, 1], [2, 1, 0, 3],
                [2, 1, 3, 0], [2, 3, 0, 1], [2, 3, 1, 0], [3, 0, 1, 2], [3, 0, 2, 1],
                [3, 1, 0, 2], [3, 1, 2, 0], [3, 2, 0, 1], [3, 2, 1, 0],
            ];
            ORDERS[seed % ORDERS.len()].to_vec()
        }
    }
}

/// ShuffleBrandList (user_agent_utils.cc:265-279).
fn ShuffleBrandList(brand_version_list: UserAgentBrandList, seed: usize) -> UserAgentBrandList {
    let order = GetRandomOrder(seed, brand_version_list.len());
    let mut shuffled = vec![UserAgentBrandVersion::default(); brand_version_list.len()];
    for (index, brand_version) in brand_version_list.into_iter().enumerate() {
        shuffled[order[index]] = brand_version;
    }
    shuffled
}

/// GetPlatformForUAMetadata (user_agent_utils.cc:616-646):
/// version_info::GetOSType, "macOS" on Mac.
fn GetPlatformForUAMetadata() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(feature = "chromeos") {
        // GOOGLE_CHROME_BRANDING's ChromeOS name (user_agent_utils.cc:634-642).
        "Chrome OS"
    } else {
        "Linux"
    }
}

/// GetPlatformVersion (user_agent_utils.cc:585-614): Windows'
/// UniversalApiContract version, the macOS version, empty on Linux.
#[cfg(target_os = "windows")]
fn GetPlatformVersion() -> String {
    windows::GetUniversalApiContractVersion()
}

#[cfg(target_os = "macos")]
fn GetPlatformVersion() -> String {
    // base::SysInfo::OperatingSystemVersionNumbers ("%d.%d.%d").
    let (major, minor, bugfix) = mac::OperatingSystemVersionNumbers();
    format!("{major}.{minor}.{bugfix}")
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn GetPlatformVersion() -> String {
    String::new()
}

/// GetCpuArchitecture (user_agent_utils.cc:714-770).
#[cfg(target_os = "windows")]
fn GetCpuArchitecture() -> String {
    // An x86 or x64 process on an ARM64 device reports "arm"
    // (IsWowX86OnARM64 / IsWowAMD64OnARM64).
    match windows::NativeMachine() {
        windows::IMAGE_FILE_MACHINE_ARM64 => "arm".into(),
        windows::IMAGE_FILE_MACHINE_I386 | windows::IMAGE_FILE_MACHINE_AMD64 => "x86".into(),
        _ => String::new(),
    }
}

#[cfg(target_os = "macos")]
fn GetCpuArchitecture() -> String {
    // base::mac::GetCPUType: kArm and kTranslatedIntel (an Intel process
    // under Rosetta) are "arm".
    if cfg!(target_arch = "aarch64") || mac::IsTranslated() {
        "arm".into()
    } else {
        "x86".into()
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn GetCpuArchitecture() -> String {
    let cpu_info = posix::BuildCpuInfo();
    if cpu_info.starts_with("arm") || cpu_info.starts_with("aarch") {
        "arm".into()
    } else if (cpu_info.starts_with('i') && cpu_info.get(2..4) == Some("86"))
        || cpu_info.starts_with("x86")
    {
        "x86".into()
    } else {
        String::new()
    }
}

/// GetCpuBitness (user_agent_utils.cc:774-793).
#[cfg(target_os = "windows")]
fn GetCpuBitness() -> String {
    // base::win::OSInfo::GetArchitecture: the OS's (native) architecture.
    if windows::NativeMachine() == windows::IMAGE_FILE_MACHINE_I386 {
        "32".into()
    } else {
        "64".into()
    }
}

#[cfg(target_os = "macos")]
fn GetCpuBitness() -> String {
    "64".into()
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn GetCpuBitness() -> String {
    if posix::BuildCpuInfo().contains("64") {
        "64".into()
    } else {
        "32".into()
    }
}

/// IsWoW64 (user_agent_utils.cc:934-941): an x86 process on x64 Windows
/// (OSInfo::IsWowX86OnAMD64).
#[cfg(target_os = "windows")]
fn IsWoW64() -> bool {
    windows::ProcessMachine() == windows::IMAGE_FILE_MACHINE_I386
        && windows::NativeMachine() == windows::IMAGE_FILE_MACHINE_AMD64
}

#[cfg(not(target_os = "windows"))]
fn IsWoW64() -> bool {
    false
}

#[cfg(target_os = "windows")]
mod windows {
    use std::ffi::c_void;

    pub(super) const IMAGE_FILE_MACHINE_UNKNOWN: u16 = 0;
    pub(super) const IMAGE_FILE_MACHINE_I386: u16 = 0x014c;
    pub(super) const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
    pub(super) const IMAGE_FILE_MACHINE_ARM64: u16 = 0xAA64;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn IsWow64Process2(process: *mut c_void, process_machine: *mut u16, native_machine: *mut u16) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: *mut c_void,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    /// IsWow64Process2: (process machine, native machine); the process
    /// machine is IMAGE_FILE_MACHINE_UNKNOWN for a process that is not
    /// running under WOW64.
    fn Machines() -> (u16, u16) {
        let mut process_machine = IMAGE_FILE_MACHINE_UNKNOWN;
        let mut native_machine = IMAGE_FILE_MACHINE_UNKNOWN;
        // SAFETY: both out-parameters are valid u16 slots; the pseudo handle
        // of the current process needs no closing.
        let ok = unsafe {
            IsWow64Process2(GetCurrentProcess(), &mut process_machine, &mut native_machine)
        };
        if ok == 0 {
            // IsWow64Process2 needs Windows 10 1709; before it the process
            // runs on its own architecture.
            let own = if cfg!(target_arch = "aarch64") {
                IMAGE_FILE_MACHINE_ARM64
            } else if cfg!(target_arch = "x86") {
                IMAGE_FILE_MACHINE_I386
            } else {
                IMAGE_FILE_MACHINE_AMD64
            };
            return (IMAGE_FILE_MACHINE_UNKNOWN, own);
        }
        (process_machine, native_machine)
    }

    pub(super) fn NativeMachine() -> u16 {
        Machines().1
    }

    pub(super) fn ProcessMachine() -> u16 {
        Machines().0
    }

    /// GetUniversalApiContractVersion (user_agent_utils.cc:111-150) on
    /// Windows 10 RS5 and later (every Windows Rechrom supports): the
    /// HIWORD.LOWORD.0 of HKLM\SOFTWARE\Microsoft\WindowsRuntime\
    /// WellKnownContracts "Windows.Foundation.UniversalApiContract",
    /// kHighestKnownUniversalApiContractVersion (19) when it is unreadable.
    pub(super) fn GetUniversalApiContractVersion() -> String {
        const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
        const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
        // RRF_SUBKEY_WOW6464KEY: KEY_WOW64_64KEY's view of the key.
        const RRF_SUBKEY_WOW6464KEY: u32 = 0x0001_0000;
        const HIGHEST_KNOWN_UNIVERSAL_API_CONTRACT_VERSION: u32 = 19;
        let sub_key: Vec<u16> = "SOFTWARE\\Microsoft\\WindowsRuntime\\WellKnownContracts\0"
            .encode_utf16()
            .collect();
        let value: Vec<u16> = "Windows.Foundation.UniversalApiContract\0".encode_utf16().collect();
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: the key and value names are NUL-terminated and `data` is a
        // DWORD buffer whose size is passed.
        let result = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE as *mut c_void,
                sub_key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
                std::ptr::null_mut(),
                &mut data as *mut u32 as *mut c_void,
                &mut size,
            )
        };
        let (major, minor) = if result == 0 {
            (data >> 16, data & 0xffff)
        } else {
            (HIGHEST_KNOWN_UNIVERSAL_API_CONTRACT_VERSION, 0)
        };
        format!("{major}.{minor}.0")
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::CString;

    fn SysctlString(name: &str) -> Option<String> {
        let name = CString::new(name).ok()?;
        let mut size: libc::size_t = 0;
        // SAFETY: a size query with a null buffer, then a read into a buffer
        // of the reported size.
        unsafe {
            if libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 {
                return None;
            }
            let mut buffer = vec![0u8; size];
            if libc::sysctlbyname(
                name.as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            ) != 0
            {
                return None;
            }
            buffer.truncate(size);
            while buffer.last() == Some(&0) {
                buffer.pop();
            }
            String::from_utf8(buffer).ok()
        }
    }

    /// base::SysInfo::OperatingSystemVersionNumbers (sys_info_mac.mm: the
    /// NSProcessInfo operatingSystemVersion, which kern.osproductversion
    /// reports as "major.minor[.bugfix]").
    pub(super) fn OperatingSystemVersionNumbers() -> (i32, i32, i32) {
        let version = SysctlString("kern.osproductversion").unwrap_or_default();
        let mut parts = version.split('.').map(|part| part.parse::<i32>().unwrap_or(0));
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    }

    /// base::mac::GetCPUType's kTranslatedIntel: sysctl.proc_translated is
    /// 1 for an Intel process under Rosetta 2.
    pub(super) fn IsTranslated() -> bool {
        let name = CString::new("sysctl.proc_translated").expect("sysctl name");
        let mut translated: libc::c_int = 0;
        let mut size = std::mem::size_of::<libc::c_int>();
        // SAFETY: an int-sized read into `translated`.
        let result = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                (&mut translated as *mut libc::c_int).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        result == 0 && translated == 1
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod posix {
    /// BuildCpuInfo (user_agent_utils.cc, POSIX): uname's machine.
    pub(super) fn BuildCpuInfo() -> String {
        // SAFETY: uname fills a caller-owned utsname.
        unsafe {
            let mut info: libc::utsname = std::mem::zeroed();
            if libc::uname(&mut info) != 0 {
                return String::new();
            }
            std::ffi::CStr::from_ptr(info.machine.as_ptr())
                .to_string_lossy()
                .into_owned()
        }
    }
}
