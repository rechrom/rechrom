//! The browser profile's storage location: Chromium's user data directory
//! (chrome/common/chrome_paths*.cc GetDefaultUserDataDirectory, overridden
//! by `--user-data-dir`) and its initial profile, `Default`
//! (chrome/common/chrome_constants.cc kInitialProfile).
//!
//! Only IndexedDB is kept there so far: `<profile>/IndexedDB`
//! (storage::kIndexedDbDirectory, the directory IndexedDBContextImpl is
//! given by StoragePartitionImpl). Cookies stay in memory.

use std::path::PathBuf;

/// The application folder name under the platform's per-user data folder
/// (Chromium uses "Chromium" / "chromium").
#[cfg(any(target_os = "windows", target_os = "macos"))]
const PRODUCT_DIRECTORY: &str = "Rechrom";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const PRODUCT_DIRECTORY: &str = "rechrom";

/// chrome::GetDefaultUserDataDirectory for the platform:
/// - Windows (chrome_paths_win.cc): `%LOCALAPPDATA%\Rechrom\User Data`;
/// - macOS (chrome_paths_mac.mm): `~/Library/Application Support/Rechrom`;
/// - Linux (chrome_paths_linux.cc): `$XDG_CONFIG_HOME/rechrom`, else
///   `~/.config/rechrom`.
fn DefaultUserDataDirectory() -> Option<PathBuf> {
    let non_empty = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    #[cfg(target_os = "windows")]
    {
        non_empty("LOCALAPPDATA").map(|base| base.join(PRODUCT_DIRECTORY).join("User Data"))
    }
    #[cfg(target_os = "macos")]
    {
        non_empty("HOME").map(|home| {
            home.join("Library")
                .join("Application Support")
                .join(PRODUCT_DIRECTORY)
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        non_empty("XDG_CONFIG_HOME")
            .or_else(|| non_empty("HOME").map(|home| home.join(".config")))
            .map(|base| base.join(PRODUCT_DIRECTORY))
    }
}

/// The profile directory the browser keeps its data in, or None for an
/// ephemeral profile whose data lives only in memory.
///
/// `--user-data-dir` always wins. A headless run without it is ephemeral,
/// as headless Chrome gives such a run a temporary profile that is gone
/// when it exits, so test runs never see each other's (or the user's)
/// data. Otherwise the platform's default user data directory is used.
pub(crate) fn ProfileDirectory(options: &crate::options::Options) -> Option<PathBuf> {
    let user_data_dir = match &options.user_data_dir {
        Some(directory) => Some(directory.clone()),
        None if options.headless => None,
        None => DefaultUserDataDirectory(),
    }?;
    Some(user_data_dir.join("Default"))
}

/// Select the profile's storage before the first Page exists
/// (StoragePartitionImpl::Initialize).
pub(crate) fn InitializeStorage(options: &crate::options::Options) {
    let indexed_db = ProfileDirectory(options).map(|profile| profile.join("IndexedDB"));
    if let Some(directory) = &indexed_db {
        eprintln!("rechrom-profile\tindexeddb={}", directory.display());
    }
    browser::page::InitializeIndexedDB(indexed_db);
}
