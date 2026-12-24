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
use std::path::Path;
use std::sync::Arc;

/// StoragePartitionImpl::Initialize. The host chooses the user data directory
/// before the first Page exists. A missing directory selects memory storage.
pub(crate) struct Profile {
    pub cookies: Arc<CookieMonster>,
}

impl Profile {
    pub fn open(directory: Option<&Path>) -> Self {
        let profile = directory.map(|path| path.join("Default"));
        let indexed_db = profile.as_ref().map(|profile| profile.join("IndexedDB"));
        if let Some(directory) = &indexed_db {
            eprintln!("rechrom-profile\tindexeddb={}", directory.display());
        }
        browser::page::InitializeIndexedDB(indexed_db);
        // localStorage: `<profile>/Local Storage` (content's kLocalStoragePath
        // under the partition path, the directory LocalStorageImpl opens). In
        // memory only for an ephemeral profile.
        let local_storage = profile
            .as_ref()
            .map(|profile| profile.join("Local Storage"));
        if let Some(directory) = &local_storage {
            eprintln!("rechrom-profile\tlocal_storage={}", directory.display());
        }
        browser::page::InitializeLocalStorage(local_storage);
        // The script code cache: `<profile>/Code Cache` (content::
        // kCodeCacheDirectory under the partition path; its `js` directory
        // holds the GeneratedCodeCache for JavaScript). In memory only for an
        // ephemeral profile.
        let code_cache = profile.as_ref().map(|profile| profile.join("Code Cache"));
        if let Some(directory) = &code_cache {
            eprintln!(
                "rechrom-profile\tcode_cache={}",
                directory.join("js").display()
            );
        }
        browser::page::InitializeCodeCache(code_cache);
        // NetworkContext::MakeSessionCleanupCookieStore: a store only when the
        // context has a cookie file path; an in-memory CookieMonster otherwise.
        let cookie_path = profile
            .as_ref()
            .map(|profile| profile.join("Network").join("Cookies"));
        let store = cookie_path.and_then(|path| match PersistentCookieStore::new(&path) {
            Ok(store) => {
                eprintln!("rechrom-profile\tcookies={}", path.display());
                Some(Arc::new(store))
            }
            Err(error) => {
                eprintln!(
                    "rechrom-cookie-store-error\tcreate\t{}\t{error}",
                    path.display()
                );
                None
            }
        });
        let monster = match store {
            Some(store) => CookieMonster::WithStore(store),
            None => CookieMonster::new(),
        };
        Self {
            cookies: Arc::new(monster),
        }
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        // NetworkContext teardown commits pending writes before the process exits.
        self.cookies.FlushStore();
    }
}
