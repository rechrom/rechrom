use loader_network_base::ReferrerPolicy as NetworkReferrerPolicy;
use navigation_history::ReferrerPolicy;

/// network::mojom::ReferrerPolicy for a Blink network::mojom::ReferrerPolicy
/// held by a HistoryItem or FrameLoadRequest.
pub fn LoaderReferrerPolicy(policy: ReferrerPolicy) -> NetworkReferrerPolicy {
    match policy {
        ReferrerPolicy::Default | ReferrerPolicy::StrictOriginWhenCrossOrigin => {
            NetworkReferrerPolicy::StrictOriginWhenCrossOrigin
        }
        ReferrerPolicy::Never => NetworkReferrerPolicy::NoReferrer,
        ReferrerPolicy::NoReferrerWhenDowngrade => NetworkReferrerPolicy::NoReferrerWhenDowngrade,
        ReferrerPolicy::Origin => NetworkReferrerPolicy::Origin,
        ReferrerPolicy::OriginWhenCrossOrigin => NetworkReferrerPolicy::OriginWhenCrossOrigin,
        ReferrerPolicy::SameOrigin => NetworkReferrerPolicy::SameOrigin,
        ReferrerPolicy::StrictOrigin => NetworkReferrerPolicy::StrictOrigin,
        ReferrerPolicy::Always => NetworkReferrerPolicy::UnsafeUrl,
    }
}

/// The inverse of `LoaderReferrerPolicy`: the history/frame-request policy a
/// fetch context's referrer policy names.
pub fn HistoryReferrerPolicy(policy: NetworkReferrerPolicy) -> ReferrerPolicy {
    match policy {
        NetworkReferrerPolicy::NoReferrer => ReferrerPolicy::Never,
        NetworkReferrerPolicy::NoReferrerWhenDowngrade => ReferrerPolicy::NoReferrerWhenDowngrade,
        NetworkReferrerPolicy::Origin => ReferrerPolicy::Origin,
        NetworkReferrerPolicy::OriginWhenCrossOrigin => ReferrerPolicy::OriginWhenCrossOrigin,
        NetworkReferrerPolicy::SameOrigin => ReferrerPolicy::SameOrigin,
        NetworkReferrerPolicy::StrictOrigin => ReferrerPolicy::StrictOrigin,
        NetworkReferrerPolicy::StrictOriginWhenCrossOrigin => {
            ReferrerPolicy::StrictOriginWhenCrossOrigin
        }
        NetworkReferrerPolicy::UnsafeUrl => ReferrerPolicy::Always,
    }
}
