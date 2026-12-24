"""Select a CoreSimulator device independently of the Xcode SDK version."""
import json
import subprocess
import sys


def version(value):
    major, *rest = map(int, value.split("."))
    return (major, *rest, 0, 0)[:3]


def select(inventory, minimum, requested):
    required = version(minimum)
    runtimes = sorted(
        (r for r in inventory["runtimes"]
         if r["identifier"].startswith("com.apple.CoreSimulator.SimRuntime.iOS-")
         and r["isAvailable"] and version(r["version"]) >= required),
        key=lambda r: version(r["version"]), reverse=True,
    )
    candidates = []
    for runtime in runtimes:
        for device in inventory["devices"].get(runtime["identifier"], []):
            if not device["isAvailable"] or device["state"] not in ("Booted", "Booting", "Shutdown"):
                continue
            if requested and requested.lower() != device["udid"].lower():
                continue
            phone = ".iPhone-" in device.get("deviceTypeIdentifier", "") or device["name"].startswith("iPhone")
            rank = (phone, device["state"] == "Booted", version(runtime["version"]))
            candidates.append((rank, runtime, device))
    if candidates:
        _, runtime, device = max(candidates, key=lambda item: item[0])
        return runtime, device["udid"]

    if requested:
        sys.exit(f"Simulator {requested} is unavailable or below iOS {minimum}. "
                 "Run xcrun simctl list devices available.")
    if not runtimes:
        sys.exit(f"No available iOS {minimum}+ runtime. Check Xcode Settings > Components.")

    # An installed runtime may have no devices yet. Its supported device
    # types are authoritative, including for older runtimes on newer SDKs.
    for runtime in runtimes:
        for model in runtime.get("supportedDeviceTypes", []):
            if model.get("productFamily") == "iPhone" or model["name"].startswith("iPhone"):
                print(f"Creating a {model['name']} simulator on {runtime['name']}", file=sys.stderr)
                udid = subprocess.check_output([
                    "xcrun", "simctl", "create", "Rechrom iPhone",
                    model["identifier"], runtime["identifier"],
                ], text=True).strip()
                return runtime, udid
    sys.exit("No compatible device. Create an iPhone or iPad in Xcode > Devices and Simulators.")


if __name__ == "__main__":
    minimum, requested = sys.argv[1:]
    if not minimum:
        sys.exit("Missing IPHONEOS_DEPLOYMENT_TARGET in Rechrom.xcodeproj")
    runtime, udid = select(json.load(sys.stdin), minimum, requested)
    print(f"Selected {runtime['name']} simulator {udid}", file=sys.stderr)
    print(udid)
