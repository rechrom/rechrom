//! OS facts supplied to UA metadata and HTTP client hints.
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
fn GetCpuArchitecture(cpu_info: &str) -> String {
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
fn GetCpuBitness(cpu_info: &str) -> String {
    if cpu_info.contains("64") {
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
        fn IsWow64Process2(
            process: *mut c_void,
            process_machine: *mut u16,
            native_machine: *mut u16,
        ) -> i32;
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
            IsWow64Process2(
                GetCurrentProcess(),
                &mut process_machine,
                &mut native_machine,
            )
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
        let value: Vec<u16> = "Windows.Foundation.UniversalApiContract\0"
            .encode_utf16()
            .collect();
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
            if libc::sysctlbyname(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            ) != 0
            {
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
        let mut parts = version
            .split('.')
            .map(|part| part.parse::<i32>().unwrap_or(0));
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
    /// One uname result supplies NavigatorID::platform (navigator_id.cc:
    /// 68-83) and BuildCpuInfo (user_agent_utils.cc, POSIX).
    pub(super) fn system_and_machine() -> (String, String) {
        // SAFETY: uname initializes the caller-owned structure, whose
        // sysname and machine fields are NUL-terminated on success.
        unsafe {
            let mut info: libc::utsname = std::mem::zeroed();
            if libc::uname(&mut info) != 0 {
                return Default::default();
            }
            let name = std::ffi::CStr::from_ptr(info.sysname.as_ptr()).to_string_lossy();
            let machine = std::ffi::CStr::from_ptr(info.machine.as_ptr()).to_string_lossy();
            let navigator = if machine.is_empty() {
                name.into_owned()
            } else {
                format!("{name} {machine}")
            };
            (navigator, machine.into_owned())
        }
    }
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
    } else if cfg!(target_os = "linux") {
        "Linux"
    } else {
        std::env::consts::OS
    }
}

/// GetUnifiedPlatform (components/embedder_support/user_agent_utils.cc:301-328).
pub fn user_agent_platform() -> platform::UserAgentPlatform {
    let reduced = match std::env::consts::OS {
        "macos" => "Macintosh; Intel Mac OS X 10_15_7",
        "windows" => "Windows NT 10.0; Win64; x64",
        "linux" if cfg!(feature = "chromeos") => "X11; CrOS x86_64 14541.0.0",
        "linux" => "X11; Linux x86_64",
        other => other,
    };
    // NavigatorID::platform (core/frame/navigator_id.cc:61-84).
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let (navigator, architecture, bitness) = (
        if cfg!(target_os = "macos") {
            "MacIntel"
        } else {
            "Win32"
        }
        .to_owned(),
        GetCpuArchitecture(),
        GetCpuBitness(),
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (navigator, architecture, bitness) = {
        let (name, machine) = posix::system_and_machine();
        (name, GetCpuArchitecture(&machine), GetCpuBitness(&machine))
    };
    platform::UserAgentPlatform {
        navigator,
        reduced: reduced.to_owned(),
        name: GetPlatformForUAMetadata().to_owned(),
        version: GetPlatformVersion(),
        architecture,
        bitness,
        wow64: IsWoW64(),
        form_factor: platform::FormFactor::Desktop,
    }
}

/// chrome::GetDefaultUserDataDirectory for the platform:
/// - Windows (chrome_paths_win.cc): `%LOCALAPPDATA%\Rechrom\User Data`;
/// - macOS (chrome_paths_mac.mm): `~/Library/Application Support/Rechrom`;
/// - Linux (chrome_paths_linux.cc): `$XDG_CONFIG_HOME/rechrom`, else
///   `~/.config/rechrom`.
pub fn user_data_directory(product: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let non_empty = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    #[cfg(target_os = "windows")]
    {
        non_empty("LOCALAPPDATA").map(|base| base.join(product).join("User Data"))
    }
    #[cfg(target_os = "macos")]
    {
        non_empty("HOME").map(|home| {
            home.join("Library")
                .join("Application Support")
                .join(product)
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        non_empty("XDG_CONFIG_HOME")
            .or_else(|| non_empty("HOME").map(|home| home.join(".config")))
            .map(|base| base.join(product.to_ascii_lowercase()))
    }
}
