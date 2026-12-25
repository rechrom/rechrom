#!/usr/bin/env python3
"""Inspect the matching installed Simulator runtime locally. No code injection."""
import argparse
import glob
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

IMAGE = "B884823E-A2D6-35D0-B824-1F812A7D7BC1"
# Offsets reported for the arm64 slice in 22G86. These are locations to
# inspect, not a claim that other iOS releases share the same arithmetic.
LOCATIONS = {
    0x98F838: "pan velocity",
    0x1356588: "update velocity",
    0x1358D1C: "release blend",
    0x1369434: "inheritance",
    0x1356924: "direction and speed reset",
    0x1358AD0: "release threshold",
    0x1359050: "flick count",
    0x1356AA0: "flick eligibility",
    0x1356C58: "gain",
    0x1357D10: "projection",
    0x136142C: "deceleration",
    0x13610B8: "return envelope",
    0x13678D4: "rubber band",
    0x1367AB8: "resistance",
    0x1358834: "first interval",
    0x1358F50: "release step",
}


def tool(*args):
    return subprocess.check_output(["xcrun", *args], text=True)


def candidates():
    for prefix in ["/Library/Developer/CoreSimulator/Volumes/*", "", os.path.expanduser("~")]:
        root = prefix + "/Library/Developer/CoreSimulator/Profiles/Runtimes"
        yield from glob.glob(root + "/iOS*.simruntime/Contents/Resources/RuntimeRoot/"
                             "System/Library/PrivateFrameworks/UIKitCore.framework/UIKitCore")


def find_image(paths):
    for image in paths:
        uuids = tool("dwarfdump", "--uuid", image)
        print(uuids, end="")
        if re.search(r"UUID:\s+" + IMAGE + r"\s+\(arm64\)", uuids, re.I):
            return image
    raise SystemExit("No matching installed arm64 22G86 image. Refusing to apply offsets.")


def inspect(image):
    with tempfile.TemporaryDirectory() as tmp:
        if len(tool("lipo", "-archs", image).split()) > 1:
            thin = str(Path(tmp) / "UIKitCore")
            tool("lipo", image, "-thin", "arm64", "-output", thin)
            image = thin
        headers = tool("otool", "-l", image)
        segment = re.search(r"segname\s+__TEXT\s+vmaddr\s+(0x[0-9a-fA-F]+)", headers)
        if not segment:
            raise SystemExit("No __TEXT segment")
        base = int(segment[1], 16)
        for offset, label in LOCATIONS.items():
            address = base + offset
            print(f"\n{label} (+0x{offset:x}, VA 0x{address:x})")
            window = tool("llvm-objdump", "--disassemble", "--no-show-raw-insn",
                          f"--start-address={address-64:#x}", f"--stop-address={address+128:#x}", image)
            if not re.search(rf"^\s*0*{address:x}:", window, re.M | re.I):
                raise SystemExit(f"No instruction at 0x{address:x}. Check the image manually.")
            print(window)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", nargs="?", help="Simulator UIKitCore Mach-O file")
    args = parser.parse_args()
    if not shutil.which("xcrun"):
        raise SystemExit("Apple command-line tools and an installed Simulator runtime are required.")
    inspect(find_image([args.image] if args.image else candidates()))
