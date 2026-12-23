pub fn show(url: &str) -> std::io::Result<()> {
    unsafe extern "C" {
        fn browser_show_devtools(address: *const std::ffi::c_char);
    }
    let url = std::ffi::CString::new(url).map_err(std::io::Error::other)?;
    // App calls this from winit's main UI thread.
    unsafe {
        browser_show_devtools(url.as_ptr());
    }
    Ok(())
}
