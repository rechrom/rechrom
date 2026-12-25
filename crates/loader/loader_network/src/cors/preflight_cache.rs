//! Chromium 6c1d401f services/network/cors/preflight_cache.cc:26-28,73-141,
//! preflight_result.cc:35-107,138-278, preflight_controller.cc:480-490,614-630.
//! Each network context owns its cache. The committed storage key carries
//! the initiator (including opaque nonce) and its top-level site partition.
use crate::FetchCredentialsMode;
use hyper::{HeaderMap, Method, Uri};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use weborigin::security::StorageKey;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreflightCacheMode {
    #[default]
    Default,
    Refresh,
    NoStore,
}

impl PreflightCacheMode {
    pub fn FromRequestCache(cache: &str) -> Self {
        match cache {
            "no-store" => Self::NoStore,
            "reload" | "no-cache" => Self::Refresh,
            _ => Self::Default,
        }
    }
}

#[derive(Debug)]
pub(crate) struct PreflightResult {
    credentials: bool,
    methods: HashSet<String>,
    headers: HashSet<String>,
    expires: Instant,
}

fn allow_list(headers: &HeaderMap, key: &str, lowercase: bool) -> Option<HashSet<String>> {
    let mut result = HashSet::new();
    for value in headers.get_all(key) {
        for token in value
            .to_str()
            .ok()?
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            // Both lists use HTTP token syntax. Only header names ignore case.
            Method::from_bytes(token.as_bytes()).ok()?;
            result.insert(if lowercase {
                token.to_ascii_lowercase()
            } else {
                token.into()
            });
        }
    }
    Some(result)
}

impl PreflightResult {
    pub fn Parse(headers: &HeaderMap, credentials: FetchCredentialsMode) -> Option<Self> {
        let age = super::single(headers, "access-control-max-age")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(5)
            .clamp(0, 7200);
        Some(Self {
            credentials: credentials == FetchCredentialsMode::Include,
            methods: allow_list(headers, "access-control-allow-methods", false)?,
            headers: allow_list(headers, "access-control-allow-headers", true)?,
            expires: Instant::now() + Duration::from_secs(age as u64),
        })
    }

    // Use the same permission check on a fresh OPTIONS response and a hit.
    pub fn Allows(
        &self,
        method: &str,
        names: &[String],
        credentials: FetchCredentialsMode,
    ) -> bool {
        if !self.credentials && credentials == FetchCredentialsMode::Include {
            return false;
        }
        let method_allowed = super::IsCorsSafelistedMethod(method)
            || self.methods.contains(method)
            || (!self.credentials && self.methods.contains("*"));
        let wildcard = !self.credentials && self.headers.contains("*");
        method_allowed
            && names
                .iter()
                .all(|name| self.headers.contains(name) || (wildcard && name != "authorization"))
    }
}

pub(crate) type CacheKey = (Arc<StorageKey>, Uri);

#[derive(Debug, Default)]
pub struct PreflightCache(Mutex<HashMap<CacheKey, PreflightResult>>);

impl PreflightCache {
    pub(crate) fn CanSkip(
        &self,
        key: &CacheKey,
        method: &str,
        names: &[String],
        credentials: FetchCredentialsMode,
    ) -> bool {
        let mut cache = self.0.lock().expect("preflight cache");
        let Some(result) = cache.get(key) else {
            return false;
        };
        if result.expires > Instant::now() && result.Allows(method, names, credentials) {
            return true;
        }
        cache.remove(key);
        false
    }

    pub(crate) fn Store(&self, key: CacheKey, result: PreflightResult) {
        let mut cache = self.0.lock().expect("preflight cache");
        if result.expires <= Instant::now() {
            cache.remove(&key);
            return;
        }
        if key.1.to_string().len() >= 1024 {
            return;
        }
        if cache.len() >= 1024 && !cache.contains_key(&key) {
            // Drop a small batch in randomized hash order at the size limit.
            let victims: Vec<_> = cache.keys().take(10).cloned().collect();
            for victim in victims {
                cache.remove(&victim);
            }
        }
        cache.insert(key, result);
    }
}
