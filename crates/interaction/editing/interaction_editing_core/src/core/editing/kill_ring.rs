//! Chromium kill_ring.h:41-54. The embedding supplies the process-global
//! platform service; Editor retains only the source sequence policy.
use foundation::String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequiredKillRingPlatform {
    HostNotInstalled,
    NativeFailure,
}

/// Exact platform operations, independent of clipboard and thread placement.
/// macOS uses AppKit's kill ring; Chromium's other platforms return empty text.
// Kept: embedder service, Blink KillRing platform split (kill_ring.h:41-54, kill_ring_mac.mm); impl in rechrom_app (NativeKillRing).
pub trait KillRingPlatform {
    fn Append(&self, text: &String) -> Result<(), RequiredKillRingPlatform>;
    fn Prepend(&self, text: &String) -> Result<(), RequiredKillRingPlatform>;
    fn Yank(&self) -> Result<String, RequiredKillRingPlatform>;
    fn StartNewSequence(&self) -> Result<(), RequiredKillRingPlatform>;
    fn SetToYankedState(&self) -> Result<(), RequiredKillRingPlatform>;
}
