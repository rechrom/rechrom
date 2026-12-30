#!/usr/bin/env bash
# Build a single-ABI, locally signed Rechrom APK with the SDK and NDK.
set -euo pipefail
app=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$app/../.." && pwd)
platform="$root/crates/platform/platform_android/android"
cd "$root"

usage() {
    echo "Usage: $0 [--build-only] [--abi arm64-v8a|x86_64] [--device SERIAL]"
}
die() { echo "error: $*" >&2; exit 1; }
install=1
abi=""
serial=${ANDROID_SERIAL:-}
while [[ $# -gt 0 ]]; do
    case "$1" in
        --build-only) install=0 ;;
        --abi) abi=${2:?Missing ABI}; shift ;;
        --device) serial=${2:?Missing adb serial}; shift ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; exit 1 ;;
    esac
    shift
done

sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
[[ -n "$sdk" ]] || die "Set ANDROID_HOME to the Android SDK root"
tools="$sdk/build-tools/${ANDROID_BUILD_TOOLS:-35.0.0}"
android="$sdk/platforms/android-35/android.jar"
ndk=${ANDROID_NDK_HOME:-"$sdk/ndk/27.3.13750724"}
[[ -f "$android" && -x "$tools/aapt2" && -x "$tools/zipalign" ]] ||
    die "Install SDK Platform 35 and Build Tools 35.0.0"
for tool in java keytool kotlinc zip cargo; do
    command -v "$tool" >/dev/null || die "Missing $tool on PATH"
done

adb=("$sdk/platform-tools/adb")
if (( install )); then
    [[ -x "${adb[0]}" ]] || die "Install Android SDK Platform Tools"
    if [[ -n "$serial" ]]; then adb+=(-s "$serial"); fi
    [[ "$("${adb[@]}" get-state)" == device ]] || die "Select one connected device with --device SERIAL"
    api=$("${adb[@]}" shell getprop ro.build.version.sdk | tr -d '\r')
    [[ "$api" -ge 30 ]] || die "Rechrom requires Android 11 or newer"
    supported=$("${adb[@]}" shell getprop ro.product.cpu.abilist | tr -d '\r')
    if [[ -z "$abi" ]]; then abi=${supported%%,*}; fi
    [[ ",$supported," == *",$abi,"* ]] || die "Device does not support $abi"
fi
abi=${abi:-arm64-v8a}
case "$abi" in
    arm64-v8a) target=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android ;;
    *) die "Unsupported ABI $abi" ;;
esac
case "$(uname -s)" in
    Darwin) host=darwin-x86_64 ;;
    Linux) host=linux-x86_64 ;;
    *) die "Use a macOS or Linux build host" ;;
esac
bin="$ndk/toolchains/llvm/prebuilt/$host/bin"
cc="$bin/${target}30-clang"
cxx="$bin/${target}30-clang++"
[[ -x "$cc" ]] || die "Install NDK r27d or set ANDROID_NDK_HOME"
if command -v rustup >/dev/null; then
    rustup target list --installed | grep -qx "$target" || rustup target add "$target"
fi
var=${target//-/_}
export "CC_$var=$cc" "CXX_$var=$cxx" "AR_$var=$bin/llvm-ar"
export "CARGO_TARGET_$(echo "$var" | tr '[:lower:]' '[:upper:]')_LINKER=$cc"
export RUSTC_BOOTSTRAP=1
profile=${RECHROM_PROFILE:-iteration}
out="$root/target/android/$abi/$profile"
mkdir -p "$out/lib/$abi"
# Use the same library boundary as the iOS host. Native entry points in
# bridge.c pull the Rust implementation in from the static archive.
cargo rustc --locked --profile "$profile" -j 1 -p rechrom_android --features global_heap_stats --lib \
    --target "$target" --target-dir "$root/target" --crate-type staticlib
lib="$root/target/$target/$profile/librechrom_android.a"
"$cc" -std=c11 -O2 -fPIC -Wall -Werror -c "$platform/bridge.c" -o "$out/bridge.o"
"$cxx" -shared -static-libstdc++ -Wl,-z,defs,-z,max-page-size=16384,--gc-sections,--exclude-libs,ALL \
    -Wl,-soname,librechrom.so "$out/bridge.o" "$lib" -landroid -llog -ldl -lm -lz \
    -o "$out/lib/$abi/librechrom.so"
"$bin/llvm-strip" --strip-unneeded "$out/lib/$abi/librechrom.so"

kotlinc -no-jdk -classpath "$android" -jvm-target 1.8 -include-runtime -no-reflect \
    "$platform"/*.kt "$app"/android/*.kt -d "$out/host.jar"
"$tools/d8" --min-api 30 --lib "$android" --output "$out" "$out/host.jar"
"$tools/aapt2" compile --dir "$app/android/res" -o "$out/resources.zip"
"$tools/aapt2" link -I "$android" "$out/resources.zip" --manifest "$app/android/AndroidManifest.xml" \
    --min-sdk-version 30 --target-sdk-version 35 -o "$out/base.apk"
(cd "$out" && zip -q -0 base.apk classes.dex "lib/$abi/librechrom.so")
"$tools/zipalign" -P 16 -f 4 "$out/base.apk" "$out/aligned.apk"

# Local development only. Use the same certificate across ABI/profile changes.
key="$root/target/android/debug.keystore"
if [[ ! -f "$key" ]]; then
    keytool -genkeypair -keystore "$key" -alias androiddebugkey -storepass android \
        -keypass android -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug"
fi
apk="$out/Rechrom.apk"
"$tools/apksigner" sign --ks "$key" --ks-pass pass:android --key-pass pass:android \
    --ks-key-alias androiddebugkey --out "$apk" "$out/aligned.apk"
"$tools/apksigner" verify "$apk"
"$tools/zipalign" -c -P 16 4 "$apk"
echo "Built $apk"
if (( install )); then
    "${adb[@]}" install -r "$apk"
    "${adb[@]}" shell am start -W -n org.rechrom.android/.MainActivity
fi
