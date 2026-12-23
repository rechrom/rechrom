//! The browser profile's storage location: Chromium's user data directory
//! (chrome/common/chrome_paths*.cc GetDefaultUserDataDirectory, overridden
//! by `--user-data-dir`) and its initial profile, `Default`
//! (chrome/common/chrome_constants.cc kInitialProfile).
//!
//! Kept there so far:
//! - IndexedDB: `<profile>/IndexedDB` (storage::kIndexedDbDirectory, the
//!   directory IndexedDBContextImpl is given by StoragePartitionImpl);
//! - cookies: `<profile>/Network/Cookies` (chrome::kNetworkDataDirname and
//!   chrome::kCookieFilename, the `cookie_database_name` ProfileNetworkContext
//!   Service gives the profile's NetworkContext), the persistent store under
//!   its CookieMonster (NetworkContext::MakeSessionCleanupCookieStore);
//! - localStorage: `<profile>/Local Storage` (the LocalStorageImpl of the
//!   partition's DOMStorageContextWrapper; sessionStorage stays in memory,
//!   one namespace per Page);
//! - the script code cache: `<profile>/Code Cache/js` (the
//!   GeneratedCodeCacheContext's JavaScript cache).
//!
//! An ephemeral profile has no files: its cookies stay in memory.

use loader::network::cookies::{CookieMonster, PersistentCookieStore};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// The profile's cookie store (StoragePartitionImpl's NetworkContext
/// cookie store), one for the browser's lifetime.
static COOKIE_STORE: OnceLock<Arc<CookieMonster>> = OnceLock::new();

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
    // localStorage: `<profile>/Local Storage` (content's kLocalStoragePath
    // under the partition path, the directory LocalStorageImpl opens). In
    // memory only for an ephemeral profile.
    let local_storage = ProfileDirectory(options).map(|profile| profile.join("Local Storage"));
    if let Some(directory) = &local_storage {
        eprintln!("rechrom-profile\tlocal_storage={}", directory.display());
    }
    browser::page::InitializeLocalStorage(local_storage);
    // The script code cache: `<profile>/Code Cache` (content::
    // kCodeCacheDirectory under the partition path; its `js` directory
    // holds the GeneratedCodeCache for JavaScript). In memory only for an
    // ephemeral profile.
    let code_cache = ProfileDirectory(options).map(|profile| profile.join("Code Cache"));
    if let Some(directory) = &code_cache {
        eprintln!("rechrom-profile\tcode_cache={}", directory.join("js").display());
    }
    browser::page::InitializeCodeCache(code_cache);
    // NetworkContext::MakeSessionCleanupCookieStore: a store only when the
    // context has a cookie file path; an in-memory CookieMonster otherwise.
    let cookie_path = ProfileDirectory(options).map(|profile| profile.join("Network").join("Cookies"));
    let store = cookie_path.and_then(|path| match PersistentCookieStore::new(&path) {
        Ok(store) => {
            eprintln!("rechrom-profile\tcookies={}", path.display());
            Some(Arc::new(store))
        }
        Err(error) => {
            eprintln!("rechrom-cookie-store-error\tcreate\t{}\t{error}", path.display());
            None
        }
    });
    let monster = match store {
        Some(store) => CookieMonster::WithStore(store),
        None => CookieMonster::new(),
    };
    let _ = COOKIE_STORE.set(Arc::new(monster));
}

/// The profile's cookie store, shared by every Page and worker the browser
/// creates. In memory when the storage was never initialized.
pub(crate) fn CookieStore() -> Arc<CookieMonster> {
    COOKIE_STORE.get_or_init(|| Arc::new(CookieMonster::new())).clone()
}

/// The profile's storage at browser shutdown (BrowserContext teardown
/// destroying the NetworkContext, whose cookie store's Close commits what
/// is queued): commit the cookie store's pending changes before the
/// process exits, as the process ends without running the store's drop.
pub(crate) fn ShutdownStorage() {
    if let Some(cookie_store) = COOKIE_STORE.get() {
        cookie_store.FlushStore();
    }
}
