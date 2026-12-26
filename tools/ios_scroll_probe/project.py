"""Derive the isolated probe target from the app's native sources and settings."""
import os
from pathlib import Path
import sys

from fixtures import pages

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def generate(work):
    work = Path(work).resolve()
    app = ROOT / "apps/rechrom_ios"
    project = (app / "Rechrom.xcodeproj/project.pbxproj").read_text()
    # build.sh has already refreshed the archive via the app's real build
    # phase with its original SRCROOT. Xcode should only compile and link.
    start = project.index("/* Begin PBXShellScriptBuildPhase section */")
    end = project.index("/* End PBXShellScriptBuildPhase section */") + len("/* End PBXShellScriptBuildPhase section */")
    project = project[:start] + project[end:]
    project = project.replace("BD0000000000000000000001, ", "")
    project = project.replace("FC0000000000000000000009,", "")
    project = "\n".join(line for line in project.splitlines() if "build-rust.sh" not in line) + "\n"
    project = project.replace('path = librechrom_ios.a; sourceTree = BUILT_PRODUCTS_DIR;',
                              'path = "library/librechrom_ios.a"; sourceTree = SOURCE_ROOT;')
    platform = ROOT / "crates/platform/platform_ios/ios"
    relative = os.path.relpath(platform, work)
    project = project.replace("path = ../../crates/platform/platform_ios/ios;",
                              f'path = "{relative}";')
    project = project.replace("$(SRCROOT)/../../crates/platform/platform_ios/ios",
                              f"$(SRCROOT)/{relative}")
    required = ["RCIOSurface.m", "RCOutput.m", "library/librechrom_ios.a", f'path = "{relative}";', f"$(SRCROOT)/{relative}"]
    if not (work / relative / "RCBridge.h").resolve().is_file() or not all(token in project for token in required):
        raise SystemExit("Review changed Rechrom native sources and archive paths")
    if "PBXShellScriptBuildPhase" in project or "BD0000000000000000000001" in project:
        raise SystemExit("Unexpected Rechrom build phase")
    # The folder reference keeps HTML, native geometry and relative PNG
    # URLs together in the app bundle. No generated files enter the checkout.
    pages.generate(work / "Fixtures")
    phase = "FC00000000000000000000F1"
    folder = "FC00000000000000000000F2"
    item = "FC00000000000000000000F3"
    project = project.replace("objects = {", """objects = {
        %s = {isa = PBXFileReference; lastKnownFileType = folder; path = Fixtures; sourceTree = SOURCE_ROOT; };
        %s = {isa = PBXBuildFile; fileRef = %s; };
        %s = {isa = PBXResourcesBuildPhase; buildActionMask = 2147483647; files = (%s,); runOnlyForDeploymentPostprocessing = 0; };""" % (folder, item, folder, phase, item), 1)
    project = project.replace("buildPhases = (BA", f"buildPhases = ({phase}, BA", 1)
    if f"buildPhases = ({phase}," not in project:
        raise SystemExit("Check the app target resource phase")
    output = work / "Rechrom.xcodeproj"
    output.mkdir(parents=True, exist_ok=True)
    (output / "project.pbxproj").write_text(project)
    ios = work / "ios"
    ios.mkdir(exist_ok=True)
    (ios / "Info.plist").write_text((app / "ios/Info.plist").read_text().replace(
        "<key>CFBundleDisplayName</key><string>Rechrom</string>",
        "<key>CFBundleDisplayName</key><string>Scroll Probe</string>"))
    for source, name in [("Probe.m", "main.m"), ("Marker.h", "Marker.h"),
                         ("Reference.h", "Reference.h"), ("Recording.h", "Recording.h")]:
        target = ios / name
        if target.is_symlink():
            target.unlink()
        target.write_bytes((HERE / source).read_bytes())


if __name__ == "__main__":
    generate(sys.argv[1])
