#!/bin/bash
# Use the regular app’s single-job Iteration archive build, with an isolated UIKit target.
set -euo pipefail
cd "$(dirname "$0")/../.."
case "${1:-simulator}" in
  simulator) sdk=iphonesimulator ;;
  device) sdk=iphoneos; : "${DEVELOPMENT_TEAM:?Specify an Apple development team}" ;;
  *) echo "Usage: $0 [simulator|device]" >&2; exit 2 ;;
esac
bundle=${PROBE_ID:-org.rechrom.scrollprobe}
if [[ $sdk == iphoneos && -z "${PROBE_ID:-}" ]]; then bundle+=.$DEVELOPMENT_TEAM; fi
if [[ $bundle != org.rechrom.scrollprobe && $bundle != org.rechrom.scrollprobe.* ]] ||
   [[ $bundle == "${RECHROM_BUNDLE_ID:-org.rechrom.browser}" ]]; then
  echo "Set a separate PROBE_ID under org.rechrom.scrollprobe" >&2
  exit 1
fi
if ! command -v xcodebuild >/dev/null || ! xcrun --sdk "$sdk" --show-sdk-path >/dev/null; then
  echo "The scroll probe requires full Xcode and the $sdk SDK." >&2
  exit 1
fi
out="$PWD/target/scroll-probe"
work="$out/$sdk"
mkdir -p "$work/Rechrom.xcodeproj" "$work/ios" "$work/library"
# Run the exact same locked -j 1 build and archive refresh as Rechrom.
RC_SCROLL_PROBE=1 SRCROOT="$PWD/apps/rechrom_ios" PLATFORM_NAME="$sdk" ARCHS=arm64 RECHROM_PROFILE=iteration \
  BUILT_PRODUCTS_DIR="$work/library" /bin/bash apps/rechrom_ios/ios/build-rust.sh
# Reuse the exact platform source list, link flags and signing settings. Keep
# the generated target, entry point, profile and build products separate.
python3 -B tools/ios_scroll_probe/project.py "$work"
args=(-project "$work/Rechrom.xcodeproj" -target Rechrom -configuration Iteration -sdk "$sdk"
      "SYMROOT=$out/Products" "OBJROOT=$work/Intermediates.noindex" "RECHROM_BUNDLE_ID=$bundle"
      'LIBRARY_SEARCH_PATHS=$(inherited) "$(SRCROOT)/library"'
      'GCC_PREPROCESSOR_DEFINITIONS=$(inherited) RC_SCROLL_PROBE=1')
if [[ $sdk == iphoneos ]]; then args+=("DEVELOPMENT_TEAM=$DEVELOPMENT_TEAM" -allowProvisioningUpdates); fi
xcodebuild "${args[@]}" build
echo "$bundle  $out/Products/Iteration-$sdk/Rechrom.app"
