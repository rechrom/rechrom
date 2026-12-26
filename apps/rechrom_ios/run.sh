#!/bin/bash
# Build the Iteration configuration, then install and open the app.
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
project=apps/rechrom_ios/Rechrom.xcodeproj
build=(xcodebuild -project "$project" -configuration Iteration "RECHROM_BUNDLE_ID=$bundle")
scheme=(-scheme Rechrom -derivedDataPath "$derived")
if [[ "$mode" == device ]]; then
  device="${2:?Supply the paired iPhone or iPad UDID from xcrun xctrace list devices}"
  : "${DEVELOPMENT_TEAM:?Set DEVELOPMENT_TEAM to your Apple development team ID}"
  # A paired phone can be installable through devicectl even when Xcode
  # rejects scheme destinations because a simulator runtime is missing.
  "${build[@]}" -target Rechrom -sdk iphoneos -allowProvisioningUpdates \
      "SYMROOT=$derived/Build/Products" "OBJROOT=$derived/Build/Intermediates.noindex" \
      "DEVELOPMENT_TEAM=$DEVELOPMENT_TEAM" build
  xcrun devicectl device install app --device "$device" "$derived/Build/Products/Iteration-iphoneos/Rechrom.app"
  xcrun devicectl device process launch --device "$device" --terminate-existing "$bundle"
  exit
fi

# The SDK is used for compilation only. CoreSimulator may have a different
# set of runnable OS versions than the destinations advertised by the scheme.
if ! sdk=$(xcrun --sdk iphonesimulator --show-sdk-version); then
  echo "The selected Xcode lacks the iOS Simulator SDK. Check xcode-select -p and Xcode Settings > Components." >&2
  exit 1
fi
echo "Building with iOS Simulator SDK $sdk"
minimum=$(awk '/^[[:space:]]*IPHONEOS_DEPLOYMENT_TARGET = / {sub(/;/, "", $3); print $3; exit}' "$project/project.pbxproj")
device=$(xcrun simctl list --json | python3 apps/rechrom_ios/ios/simulator.py "$minimum" "${2:-}")

if [[ "$mode" == simulator ]]; then
  # Building the target with an explicit SDK avoids scheme destination
  # resolution entirely. Only simctl needs the UDID to run this product.
  "${build[@]}" -target Rechrom -sdk iphonesimulator \
    "SYMROOT=$derived/Build/Products" "OBJROOT=$derived/Build/Intermediates.noindex" build
fi

xcrun simctl bootstatus "$device" -b
open -a Simulator --args -CurrentDeviceUDID "$device"
if [[ "$mode" == test ]]; then
  # XCTest itself needs a concrete run destination.
  "${build[@]}" "${scheme[@]}" -sdk iphonesimulator -destination "platform=iOS Simulator,id=$device" \
    -parallel-testing-enabled NO test
else
  xcrun simctl install "$device" "$derived/Build/Products/Iteration-iphonesimulator/Rechrom.app"
  xcrun simctl launch --terminate-running-process "$device" "$bundle"
fi
