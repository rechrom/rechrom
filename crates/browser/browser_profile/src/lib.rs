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

#![allow(non_snake_case)]

mod agent;

use loader::network::cookies::{CookieMonster, PersistentCookieStore};
use std::path::Path;
use std::sync::Arc;

/// StoragePartitionImpl::Initialize. The host chooses the user data directory
/// before the first Page exists. A missing directory selects memory storage.
pub struct BrowserProfile {
    path: Option<std::path::PathBuf>,
    code_cache: Option<std::path::PathBuf>,
    cookies: Arc<CookieMonster>,
}

impl BrowserProfile {
    pub fn new(directory: Option<&Path>) -> Self {
        let profile = directory.map(|path| path.join("Default"));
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
            path: profile,
            code_cache,
            cookies: Arc::new(monster),
        }
    }
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn code_cache(&self) -> Option<&Path> {
        self.code_cache.as_deref()
    }

    /// All transports created for this profile share its cookie store.
    pub fn network(
        &self,
        platform: &platform::ContextOptions,
        headless: bool,
        user_agent: Option<&str>,
    ) -> std::io::Result<loader::network::DefaultURLLoaderOptions> {
        let mut options = loader::network::DefaultURLLoaderOptions::default();
        // One cookie store per profile: StoragePartitionImpl's NetworkContext
        // owns the URLRequestContext whose cookie_store every renderer's
        // RestrictedCookieManager and every URLLoader of that partition use
        // (services/network/network_context.cc). A navigation's new Page reads
        // and writes the same store as the Page it replaces.
        options.backend = platform.http.clone();
        options.cookie_store = Some(self.cookies.clone());
        // Keep the process-wide admission window bounded. Letting every discovered
        // subresource enter one HTTP/2 connection at once can exhaust the peer's
        // active stream window: late critical resources receive headers but never
        // make body progress. The scheduler partitions these slots by priority, so
        // fonts and render-blocking CSS still bypass ordinary scripts and media.
        options.max_parallel_requests = 32;
        options.trace_requests = std::env::var_os("BROWSER_APP_TRACE_NETWORK").is_some();
        agent::configure(&mut options, &platform.user_agent, headless, user_agent)?;
        Ok(options)
    }
}

impl Drop for BrowserProfile {
    fn drop(&mut self) {
        // NetworkContext teardown commits pending writes before the process exits.
        self.cookies.FlushStore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_settings_keep_cookies_scoped_to_one_profile() {
        let platform = platform::ContextOptions::default();
        let profile = BrowserProfile::new(None);
        let first = profile.network(&platform, false, None).unwrap();
        let next = profile.network(&platform, true, Some("Reader/1")).unwrap();
        let other = BrowserProfile::new(None)
            .network(&platform, false, None)
            .unwrap();
        let store = first.cookie_store.as_ref().unwrap();
        assert!(Arc::ptr_eq(store, next.cookie_store.as_ref().unwrap()));
        assert!(!Arc::ptr_eq(store, other.cookie_store.as_ref().unwrap()));
        assert_eq!(next.user_agent, "Reader/1");
        assert!(next.user_agent_metadata.is_none());
        assert!(first.user_agent_metadata.is_some());
        assert!(profile.path().is_none() && profile.code_cache().is_none());
    }
}
