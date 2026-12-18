use std::{
    io,
    path::Path,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
};

// The process command line's smooth-scrolling switches, read as Chromium's
// browser reads base::CommandLine::ForCurrentProcess() when it computes each
// WebContents' WebPreferences.
const SMOOTH_SCROLLING_DEFAULT: u8 = 0;
const SMOOTH_SCROLLING_ENABLE: u8 = 1;
const SMOOTH_SCROLLING_DISABLE: u8 = 2;
static SMOOTH_SCROLLING: AtomicU8 = AtomicU8::new(SMOOTH_SCROLLING_DEFAULT);

/// WebPreferences::enable_scroll_animator (Settings::ScrollAnimatorEnabled),
/// web_contents_impl.cc:3955-3958:
/// `HasSwitch(kEnableSmoothScrolling) || (!HasSwitch(kDisableSmoothScrolling)
/// && gfx::Animation::ScrollAnimationsEnabledBySystem())`.
/// TODO: the system half (animation_win.cc:19-43 SPI_GETCLIENTAREAANIMATION,
/// animation_mac.mm:20-32 NSScrollAnimationEnabled, animation_linux.cc:28-30)
/// is not queried yet; without a switch the embedding keeps animating.
pub(crate) fn scroll_animator_enabled() -> bool {
    SMOOTH_SCROLLING.load(Ordering::Relaxed) != SMOOTH_SCROLLING_DISABLE
}

// The process command line's `--headless` switch, read as
// embedder_support::GetUserAgentInternal reads
// base::CommandLine::ForCurrentProcess()->HasSwitch(kHeadless).
static HEADLESS_SWITCH: AtomicBool = AtomicBool::new(false);

/// components/embedder_support/user_agent_utils.cc:216-220
/// GetUserAgentInternal: with `--headless` the product token becomes
/// "HeadlessChrome/<version>" (`product.insert(0, "Headless")`), so the
/// User-Agent header and navigator.userAgent name the headless browser as
/// Chromium's headless mode does.
pub(crate) fn has_headless_switch() -> bool {
    HEADLESS_SWITCH.load(Ordering::Relaxed)
}

pub struct Options {
    pub address: String,
    pub width: u32,
    pub height: u32,
    pub headless: bool,
    pub device_scale_factor: f64,
    pub prefers_reduced_motion: bool,
    pub exit_after: Option<std::time::Duration>,
    pub devtools_port: u16,
    /// `--user-data-dir` (chrome/common/chrome_switches.cc kUserDataDir):
    /// where the profile keeps its data; None for the default.
    pub user_data_dir: Option<std::path::PathBuf>,
}

impl Options {
    pub fn parse() -> io::Result<Option<Self>> {
        let mut options = Self {
            address: "about:home".into(),
            width: 1280,
            height: 800,
            headless: false,
            device_scale_factor: 1.0,
            prefers_reduced_motion: false,
            exit_after: None,
            devtools_port: 9223,
            user_data_dir: None,
        };
        let mut address_set = false;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--version" | "-V" => {
                    println!("Rechrom {}", env!("CARGO_PKG_VERSION"));
                    return Ok(None);
                }
                "--help" | "-h" => {
                    println!("rechrom [URL or file] [--url URL | --input FILE] [--width N] [--height N] [--headless]\n\
                        Shortcuts: Ctrl/Cmd+L address, Ctrl/Cmd+R reload, Alt+Left/Right history, F12 Performance DevTools.\n\
                        --devtools-port PORT selects the localhost Performance server (default 9223, 0 automatic).\n\
                        --headless renders without a display server or native window (default DPR 1).\n\
                        --force-device-scale-factor N sets headless DPR (0.25..4).\n\
                        --force-prefers-reduced-motion exposes the reduced-motion accessibility preference.\n\
                        --disable-smooth-scrolling / --enable-smooth-scrolling turn animated user scrolls off / on.\n\
                        With --headless, --width and --height are the page viewport in CSS pixels.\n\
                        --user-data-dir DIR keeps the profile (IndexedDB) in DIR; headless without it uses an ephemeral profile.\n\
                        --exit-after SECONDS stops the browser after a timed smoke run.");
                    return Ok(None);
                }
                "--url" | "--input" => {
                    options.address = args.next().ok_or_else(|| invalid("address required"))?;
                    address_set = true;
                }
                "--width" => options.width = parse_number(args.next(), "width")?,
                "--height" => options.height = parse_number(args.next(), "height")?,
                "--headless" => {
                    options.headless = true;
                    HEADLESS_SWITCH.store(true, Ordering::Relaxed);
                }
                "--force-device-scale-factor" => {
                    options.device_scale_factor = parse_number(args.next(), "device scale factor")?
                }
                "--force-prefers-reduced-motion" => options.prefers_reduced_motion = true,
                "--enable-smooth-scrolling" => {
                    SMOOTH_SCROLLING.store(SMOOTH_SCROLLING_ENABLE, Ordering::Relaxed)
                }
                "--disable-smooth-scrolling" => {
                    if SMOOTH_SCROLLING.load(Ordering::Relaxed) != SMOOTH_SCROLLING_ENABLE {
                        SMOOTH_SCROLLING.store(SMOOTH_SCROLLING_DISABLE, Ordering::Relaxed)
                    }
                }
                "--devtools-port" => {
                    options.devtools_port = parse_number(args.next(), "devtools-port")?
                }
                _ if arg == "--user-data-dir" || arg.starts_with("--user-data-dir=") => {
                    // Chromium spells it `--user-data-dir=DIR`; the
                    // separate-value form matches this parser's other switches.
                    let directory = match arg.strip_prefix("--user-data-dir=") {
                        Some(directory) => directory.to_owned(),
                        None => args.next().ok_or_else(|| invalid("user-data-dir needs a value"))?,
                    };
                    if directory.is_empty() {
                        return Err(invalid("user-data-dir is empty"));
                    }
                    options.user_data_dir = Some(std::path::PathBuf::from(directory));
                }
                "--exit-after" => {
                    let seconds: f64 = parse_number(args.next(), "exit-after")?;
                    if !seconds.is_finite() || seconds <= 0.0 || seconds > 86400.0 {
                        return Err(invalid("invalid exit-after"));
                    }
                    options.exit_after = Some(std::time::Duration::from_secs_f64(seconds));
                }
                _ if !arg.starts_with('-') && !address_set => {
                    options.address = arg;
                    address_set = true;
                }
                _ => return Err(invalid(format!("unsupported argument: {arg}"))),
            }
        }
        if !(320..=4096).contains(&options.width) || !(200..=4096).contains(&options.height) {
            return Err(invalid("window dimensions must be 320..4096 by 200..4096"));
        }
        if !options.device_scale_factor.is_finite()
            || !(0.25..=4.0).contains(&options.device_scale_factor)
            || (!options.headless && options.device_scale_factor != 1.0)
        {
            return Err(invalid(
                "device scale factor must be 0.25..4 and requires --headless",
            ));
        }
        options.address = normalize_address(&options.address)?;
        Ok(Some(options))
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn parse_number<T: std::str::FromStr>(value: Option<String>, name: &str) -> io::Result<T> {
    value
        .ok_or_else(|| invalid(format!("{name} needs a value")))?
        .parse()
        .map_err(|_| invalid(format!("invalid {name}")))
}

pub fn normalize_address(input: &str) -> io::Result<String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(invalid("address is empty"));
    }
    if input == "about:home" || input == "about:blank" {
        return Ok(input.into());
    }
    if Path::new(input).exists() {
        let path = std::fs::canonicalize(input)?;
        return url::Url::from_file_path(path)
            .map(String::from)
            .map_err(|_| invalid("invalid file path"));
    }
    let address = if input.contains("://") || input.starts_with("data:") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = url::Url::parse(&address).map_err(|error| invalid(error.to_string()))?;
    if !matches!(url.scheme(), "http" | "https" | "file" | "data") {
        return Err(invalid("unsupported URL scheme"));
    }
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_keep_queries_and_default_to_https() {
        assert_eq!(
            normalize_address(" baidu.com/s?wd=rust ").unwrap(),
            "https://baidu.com/s?wd=rust"
        );
        assert_eq!(normalize_address("about:blank").unwrap(), "about:blank");
        assert!(normalize_address("javascript://anything").is_err());
    }
}
