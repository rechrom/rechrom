use browser_app::{layout::BrowserLayout, normalize_address, Options};
use std::io;

pub fn parse() -> io::Result<Option<(Options, bool, Option<u16>)>> {
    let mut options = Options {
        layout: Some(BrowserLayout::DESKTOP),
        ..Options::default()
    };
    let mut port = None;
    let mut headless = false;
    let mut enable_smooth_scrolling = false;
    let mut disable_smooth_scrolling = false;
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
                        Shortcuts: Ctrl/Cmd+L address, Ctrl/Cmd+R reload, Alt+Left/Right history.\n\
                        --headless renders without a display server or native window (default DPR 1).\n\
                        --force-device-scale-factor N sets headless DPR (0.25..4).\n\
                        --force-prefers-reduced-motion exposes the reduced-motion accessibility preference.\n\
                        --disable-smooth-scrolling / --enable-smooth-scrolling turn animated user scrolls off / on.\n\
                        With --headless, --width and --height are the page viewport in CSS pixels.\n\
                        --user-data-dir DIR keeps the profile (IndexedDB) in DIR; headless without it uses an ephemeral profile.\n\
                        --exit-after SECONDS stops the browser after a timed smoke run.");
                if cfg!(feature = "devtools-ui") {
                    println!("F12 opens the docked DevTools page.");
                }
                if cfg!(feature = "devtools-remote") {
                    println!("--devtools-port PORT enables loopback CDP discovery and WebSocket (0 selects a free port). Listening is off by default.");
                }
                return Ok(None);
            }
            "--url" | "--input" => {
                options.address = args.next().ok_or_else(|| invalid("address required"))?;
                address_set = true;
            }
            "--width" => options.width = parse_number(args.next(), "width")?,
            "--height" => options.height = parse_number(args.next(), "height")?,
            "--headless" => headless = true,
            "--force-device-scale-factor" => {
                options.device_scale_factor = parse_number(args.next(), "device scale factor")?
            }
            "--force-prefers-reduced-motion" => options.prefers_reduced_motion = true,
            "--enable-smooth-scrolling" => enable_smooth_scrolling = true,
            "--disable-smooth-scrolling" => disable_smooth_scrolling = true,
            "--devtools-port" => {
                if !cfg!(feature = "devtools-remote") {
                    return Err(invalid(
                        "--devtools-port requires the devtools-remote feature",
                    ));
                }
                port = Some(parse_number(args.next(), "devtools-port")?)
            }
            _ if arg == "--user-data-dir" || arg.starts_with("--user-data-dir=") => {
                // Chromium spells it `--user-data-dir=DIR`; the
                // separate-value form matches this parser's other switches.
                let directory = match arg.strip_prefix("--user-data-dir=") {
                    Some(directory) => directory.to_owned(),
                    None => args
                        .next()
                        .ok_or_else(|| invalid("user-data-dir needs a value"))?,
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
        || (!headless && options.device_scale_factor != 1.0)
    {
        return Err(invalid(
            "device scale factor must be 0.25..4 and requires --headless",
        ));
    }
    options.address = normalize_address(&options.address)?;
    // web_contents_impl.cc:3955-3958 gives the enable switch precedence.
    options.smooth_scrolling = enable_smooth_scrolling || !disable_smooth_scrolling;
    Ok(Some((options, headless, port)))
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
