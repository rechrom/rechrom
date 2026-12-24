#!/bin/bash
# Build the same Iteration scheme used by Xcode, then install and open the app.
set -euo pipefail
cd "$(dirname "$0")/../.."
mode="${1:-simulator}"
case "$mode" in
  simulator|test) target=aarch64-apple-ios-sim ;;
  device) target=aarch64-apple-ios ;;
  *) echo "Usage: $0 [simulator|test|device] [UDID]" >&2; exit 2 ;;
esac
if [[ $(uname -s) != Darwin || $(uname -m) != arm64 ]]; then
  echo "Rechrom iOS builds need Apple Silicon, full Xcode and the iOS SDK." >&2
  exit 1
fi
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:/opt/homebrew/bin:$PATH"
xcrun --find xcodebuild >/dev/null
if ! rustup target list --installed | grep -Fxq "$target"; then
  rustup target add "$target"
fi
derived="$PWD/target/ios-xcode"
bundle="${RECHROM_BUNDLE_ID:-org.rechrom.browser}"
build=(xcodebuild -project apps/rechrom_ios/Rechrom.xcodeproj -scheme Rechrom
       -configuration Iteration -derivedDataPath "$derived" "RECHROM_BUNDLE_ID=$bundle")
if [[ "$mode" == device ]]; then
  device="${2:?Supply the paired iPhone or iPad UDID from xcrun xctrace list devices}"
  : "${DEVELOPMENT_TEAM:?Set DEVELOPMENT_TEAM to your Apple development team ID}"
  "${build[@]}" -destination "platform=iOS,id=$device" -allowProvisioningUpdates \
      "DEVELOPMENT_TEAM=$DEVELOPMENT_TEAM" build
  xcrun devicectl device install app --device "$device" "$derived/Build/Products/Iteration-iphoneos/Rechrom.app"
  xcrun devicectl device process launch --device "$device" --terminate-existing "$bundle"
  exit
fi

# Prefer an already booted iPhone, then the newest available iOS runtime.
# Avoid changing or erasing other simulator sessions.
read -r device state < <(xcrun simctl list devices available --json | python3 -c '
import json, re, sys
requested = sys.argv[1].lower()
candidates = []
for runtime, devices in json.load(sys.stdin)["devices"].items():
    match = re.search(r"\.iOS-(\d+(?:-\d+)*)$", runtime)
    if not match:
        continue
    version = tuple(map(int, match[1].split("-")))
    if version < (16,):
        continue
    for device in devices:
        udid, state = device["udid"], device["state"]
        if requested and requested != udid.lower():
            continue
        candidates.append((device["name"].startswith("iPhone"), state=="Booted", version, udid, state))
if not candidates:
    sys.exit("No matching iOS 16+ simulator. Install a runtime and create a simulator in Xcode.")
print(*max(candidates)[-2:])
' "${2:-}") || exit 1
if [[ "$state" == Shutdown ]]; then xcrun simctl boot "$device"; fi
open -a Simulator --args -CurrentDeviceUDID "$device"
xcrun simctl bootstatus "$device" -b
build+=(-destination "platform=iOS Simulator,id=$device")
if [[ "$mode" == test ]]; then
  "${build[@]}" -parallel-testing-enabled NO test
else
  "${build[@]}" build
  xcrun simctl install "$device" "$derived/Build/Products/Iteration-iphonesimulator/Rechrom.app"
  xcrun simctl launch --terminate-running-process "$device" "$bundle"
fi
