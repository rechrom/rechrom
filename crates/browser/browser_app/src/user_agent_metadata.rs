//! The embedder's User-Agent Client Hints metadata: components/
//! embedder_support/user_agent_utils.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15 (GetUserAgentMetadata and the
//! brand-list GREASE algorithm). The embedding supplies platform facts
//! once for the network context shared by pages, workers and XHR.
use weborigin::user_agent_metadata::{
    UserAgentBrandList, UserAgentBrandVersion, UserAgentBrandVersionType, UserAgentMetadata,
};

/// Product identity supplied by this embedder (user_agent_utils.cc:166-168).
/// Keep the Chromium compatibility tokens in the legacy UA, and identify
/// Rechrom both there and in Client Hints, including in headless mode.
const PRODUCT_BRAND: &str = "Rechrom";

/// blink::kDesktopFormFactor (third_party/blink/public/common/user_agent/
/// user_agent_metadata.h).
const DESKTOP_FORM_FACTOR: &str = "Desktop";

/// GetUserAgentInternal and GetUserAgentMetadata (user_agent_utils.cc:
/// 216-220,648-685,841). Headless changes the UA product, not the brands.
pub(crate) fn configure(
    options: &mut loader::network::DefaultURLLoaderOptions,
    platform: &platform::UserAgentPlatform,
    headless: bool,
    user_agent: Option<&str>,
) -> std::io::Result<()> {
    // A custom User-Agent has no matching product metadata. As in
    // content/browser/client_hints/client_hints.cc:683-709, omit UA hints.
    if let Some(value) = user_agent {
        if value.is_empty()
            || value.trim() != value
            || !value.bytes().all(|b| (32..=126).contains(&b))
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "user_agent must be non-empty printable ASCII without surrounding whitespace",
            ));
        }
        options.user_agent = value.to_owned();
        options.user_agent_metadata = None;
        return Ok(());
    }

    let product = if headless { "HeadlessChrome" } else { "Chrome" };
    let form = match platform.form_factor {
        platform::FormFactor::Desktop => DESKTOP_FORM_FACTOR,
        platform::FormFactor::Mobile => "Mobile",
        platform::FormFactor::Tablet => "Tablet",
    };
    let mobile = platform.form_factor == platform::FormFactor::Mobile;
    let suffix = if mobile { " Mobile" } else { "" };
    let version = loader::network::PRODUCT_VERSION;
    options.user_agent = format!(
        "Mozilla/5.0 ({}) AppleWebKit/537.36 (KHTML, like Gecko) {product}/{version}{suffix} Safari/537.36 {PRODUCT_BRAND}/{version}",
        platform.reduced,
    );
    options.user_agent_metadata = Some(UserAgentMetadata {
        brand_version_list: GetUserAgentBrandList(UserAgentBrandVersionType::kMajorVersion),
        mobile,
        platform: platform.name.clone(),
        brand_full_version_list: GetUserAgentBrandList(UserAgentBrandVersionType::kFullVersion),
        full_version: loader::network::PRODUCT_VERSION.to_owned(),
        architecture: platform.architecture.clone(),
        model: String::new(),
        form_factors: vec![form.to_owned()],
        bitness: platform.bitness.clone(),
        wow64: platform.wow64,
        platform_version: platform.version.clone(),
    });
    Ok(())
}

/// GetUserAgentBrandList (user_agent_utils.cc:157-178): the GREASE brand,
/// "Chromium" and the product brand, each with the major or full version,
/// shuffled by the major version number.
fn GetUserAgentBrandList(output_version_type: UserAgentBrandVersionType) -> UserAgentBrandList {
    let major_version_number: usize = loader::network::PRODUCT_MAJOR_VERSION
        .parse()
        .expect("numeric major version");
    let brand_version = match output_version_type {
        UserAgentBrandVersionType::kFullVersion => loader::network::PRODUCT_VERSION,
        UserAgentBrandVersionType::kMajorVersion => loader::network::PRODUCT_MAJOR_VERSION,
    };
    GenerateBrandVersionList(
        major_version_number,
        Some(PRODUCT_BRAND),
        brand_version,
        output_version_type,
    )
}

/// GenerateBrandVersionList (user_agent_utils.cc:491-513).
fn GenerateBrandVersionList(
    seed: usize,
    brand: Option<&str>,
    version: &str,
    output_version_type: UserAgentBrandVersionType,
) -> UserAgentBrandList {
    let mut brand_version_list = vec![
        GetGreasedUserAgentBrandVersion(seed, output_version_type),
        UserAgentBrandVersion::new("Chromium", version),
    ];
    if let Some(brand) = brand {
        brand_version_list.push(UserAgentBrandVersion::new(brand, version));
    }
    ShuffleBrandList(brand_version_list, seed)
}

/// GetGreasedUserAgentBrandVersion (user_agent_utils.cc:549-565) with
/// GetProcessedGreasedBrandVersion (:517-547) for its single-component
/// version: the major version as is, the full version extended by
/// ".0.0.0".
fn GetGreasedUserAgentBrandVersion(
    seed: usize,
    output_version_type: UserAgentBrandVersionType,
) -> UserAgentBrandVersion {
    const GREASEY_CHARS: [&str; 11] = [" ", "(", ":", "-", ".", "/", ")", ";", "=", "?", "_"];
    const GREASED_VERSIONS: [&str; 3] = ["8", "99", "24"];
    let greasey_brand = format!(
        "Not{}A{}Brand",
        GREASEY_CHARS[seed % GREASEY_CHARS.len()],
        GREASEY_CHARS[(seed + 1) % GREASEY_CHARS.len()]
    );
    let greasey_version = GREASED_VERSIONS[seed % GREASED_VERSIONS.len()];
    let version = match output_version_type {
        UserAgentBrandVersionType::kFullVersion => format!("{greasey_version}.0.0.0"),
        UserAgentBrandVersionType::kMajorVersion => greasey_version.to_owned(),
    };
    UserAgentBrandVersion::new(greasey_brand, version)
}

/// GetRandomOrder (user_agent_utils.cc:237-262): a stable permutation of a
/// two- to four-entry list seeded by the major version.
fn GetRandomOrder(seed: usize, size: usize) -> Vec<usize> {
    assert!((2..=4).contains(&size));
    match size {
        2 => vec![seed % size, (seed + 1) % size],
        3 => {
            const ORDERS: [[usize; 3]; 6] = [
                [0, 1, 2],
                [0, 2, 1],
                [1, 0, 2],
                [1, 2, 0],
                [2, 0, 1],
                [2, 1, 0],
            ];
            ORDERS[seed % ORDERS.len()].to_vec()
        }
        _ => {
            const ORDERS: [[usize; 4]; 24] = [
                [0, 1, 2, 3],
                [0, 1, 3, 2],
                [0, 2, 1, 3],
                [0, 2, 3, 1],
                [0, 3, 1, 2],
                [0, 3, 2, 1],
                [1, 0, 2, 3],
                [1, 0, 3, 2],
                [1, 2, 0, 3],
                [1, 2, 3, 0],
                [1, 3, 0, 2],
                [1, 3, 2, 0],
                [2, 0, 1, 3],
                [2, 0, 3, 1],
                [2, 1, 0, 3],
                [2, 1, 3, 0],
                [2, 3, 0, 1],
                [2, 3, 1, 0],
                [3, 0, 1, 2],
                [3, 0, 2, 1],
                [3, 1, 0, 2],
                [3, 1, 2, 0],
                [3, 2, 0, 1],
                [3, 2, 1, 0],
            ];
            ORDERS[seed % ORDERS.len()].to_vec()
        }
    }
}

/// ShuffleBrandList (user_agent_utils.cc:265-279).
fn ShuffleBrandList(brand_version_list: UserAgentBrandList, seed: usize) -> UserAgentBrandList {
    let order = GetRandomOrder(seed, brand_version_list.len());
    let mut shuffled = vec![UserAgentBrandVersion::default(); brand_version_list.len()];
    for (index, brand_version) in brand_version_list.into_iter().enumerate() {
        shuffled[order[index]] = brand_version;
    }
    shuffled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rechrom_identity_matches_across_platforms_and_client_hints() {
        use loader::network::{PRODUCT_MAJOR_VERSION, PRODUCT_VERSION};
        use platform::FormFactor::{Desktop, Mobile, Tablet};

        for form_factor in [Desktop, Mobile, Tablet] {
            for headless in [false, true] {
                let mut options = loader::network::DefaultURLLoaderOptions::default();
                let mobile = form_factor == Mobile;
                let platform = platform::UserAgentPlatform {
                    form_factor,
                    ..Default::default()
                };
                configure(&mut options, &platform, headless, None).unwrap();
                let ua = &options.user_agent;
                assert!(ua.ends_with(&format!(" Safari/537.36 Rechrom/{PRODUCT_VERSION}")));
                assert_eq!(ua.matches(" Rechrom/").count(), 1);
                assert_eq!(ua.contains(" Mobile "), mobile);
                assert_eq!(ua.contains(" HeadlessChrome/"), headless);
                let hints = options.user_agent_metadata.unwrap();
                assert_eq!(hints.mobile, mobile);
                for (brands, version) in [
                    (hints.brand_version_list, PRODUCT_MAJOR_VERSION),
                    (hints.brand_full_version_list, PRODUCT_VERSION),
                ] {
                    assert!(brands.contains(&UserAgentBrandVersion::new("Rechrom", version)));
                    assert!(brands.contains(&UserAgentBrandVersion::new("Chromium", version)));
                    assert!(!brands.iter().any(|item| item.brand == "Google Chrome"));
                }
            }
        }
    }

    #[test]
    fn custom_identity_is_local_and_disables_default_client_hints() {
        let platform = platform::UserAgentPlatform::default();
        let mut custom = loader::network::DefaultURLLoaderOptions::default();
        configure(&mut custom, &platform, false, None).unwrap();
        let original = custom.clone();
        configure(&mut custom, &platform, false, Some("Reader/1")).unwrap();
        assert_eq!(custom.user_agent, "Reader/1");
        assert!(custom.user_agent_metadata.is_none());
        assert!(original.user_agent.contains(" Rechrom/"));
        assert!(original.user_agent_metadata.is_some());
        for bad in ["", " ", " Foo", "Foo ", "A\r\nB", "A\0B", "A\tB", "雪"] {
            assert!(configure(&mut custom, &platform, false, Some(bad)).is_err());
        }
    }

    #[test]
    fn contexts_keep_their_own_user_agent_and_hints() {
        let make = |name: &str, headless| {
            let mut options = loader::network::DefaultURLLoaderOptions::default();
            configure(
                &mut options,
                &platform::UserAgentPlatform {
                    reduced: format!("{name} token"),
                    name: name.into(),
                    ..Default::default()
                },
                headless,
                None,
            )
            .unwrap();
            options
        };
        let first = make("A", true);
        let second = make("B", false);
        assert!(first.user_agent.contains("(A token)"));
        assert!(first.user_agent.contains(" HeadlessChrome/"));
        assert!(second.user_agent.contains("(B token)"));
        assert!(second.user_agent.contains(" Chrome/"));
        let a = first.user_agent_metadata.unwrap();
        let b = second.user_agent_metadata.unwrap();
        assert_eq!(a.platform, "A");
        assert_eq!(b.platform, "B");
        assert_eq!(a.brand_version_list, b.brand_version_list);
    }
}
