#[cfg(target_os = "macos")]
pub use platform_macos::devtools_window::show;

#[cfg(not(target_os = "macos"))]
pub fn show(url: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("Platform DevTools window unavailable: {url}"),
    ))
}
