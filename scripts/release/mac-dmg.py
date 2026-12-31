"""Build and check Archivist's Finder installer without launching Finder."""
import argparse
import filecmp
import os
from pathlib import Path
import subprocess
import tempfile

import dmgbuild
from ds_store import DSStore
from mac_alias import Alias

ART = Path(__file__).resolve().parents[2] / "assets" / "installer"
# Finder icon centers in points, relative to the content below the title bar.
ICONS = {"Archivist.app": (180, 226), "Applications": (460, 226)}
# WindowBounds includes Finder's title bar. Allow the 22 pt minimum so
# older systems never show a blank strip below the 380 pt background.
WINDOW = ((180, 160), (640, 402))


def require(ok, message):
    if not ok:
        raise ValueError(message)


def build(app, destination):
    require(app.name == "Archivist.app" and app.is_dir(), "Expected Archivist.app")
    require(not destination.exists(), "Use a fresh destination for the disk image")
    # dmgbuild combines both PNGs into a multi-resolution TIFF. The draggable
    # icons and localized labels are drawn by Finder, never baked into the art.
    dmgbuild.build_dmg(str(destination), "Archivist", settings={
        "format": "ULFO",
        "files": [str(app)],
        "symlinks": {"Applications": "/Applications"},
        "icon": str(app / "Contents/Resources/Archivist.icns"),
        "background": str(ART / "background.png"),
        "window_rect": WINDOW,
        "icon_locations": ICONS,
        "icon_size": 128,
        "text_size": 13,
    })


def verify_mounted(volume, app):
    visible = {p.name for p in volume.iterdir() if not p.name.startswith(".")}
    require(visible == set(ICONS), "Unexpected installer contents")
    require(os.readlink(volume / "Applications") == "/Applications", "Wrong Applications alias")
    installed = volume / app.name
    require(not installed.is_symlink() and installed.is_dir(), "Expected a real app bundle")
    subprocess.run(["codesign", "--verify", "--deep", "--strict", installed], check=True)
    subprocess.run(["diff", "-qr", app, installed], check=True)
    if os.environ.get("ARCHIVIST_OFFICIAL") == "1":
        subprocess.run(["xcrun", "stapler", "validate", installed], check=True)
    require(filecmp.cmp(volume / ".VolumeIcon.icns", app / "Contents/Resources/Archivist.icns",
                        shallow=False), "Wrong volume icon")
    with DSStore.open(str(volume / ".DS_Store"), "r") as store:
        bounds = store["."]["bwsp"]
        view = store["."]["icvp"]
        require(bounds["WindowBounds"] == "{{180, 160}, {640, 402}}" and
                not any(bounds[k] for k in ("ShowToolbar", "ShowSidebar", "ShowStatusBar", "ShowPathbar")),
                "Incorrect Finder window")
        require(view["iconSize"] == 128 and view["textSize"] == 13 and view["labelOnBottom"]
                and view["arrangeBy"] == "none", "Incorrect Finder view")
        for item, center in ICONS.items():
            require(store[item]["Iloc"] == center, f"Incorrect position of {item}")
        alias = Alias.from_bytes(view["backgroundImageAlias"])
        require(view["backgroundType"] == 2 and alias.target.filename == ".background.tiff",
                "Incorrect background reference")
    # Compare both resolutions with the reviewed artwork, including the DPI.
    with tempfile.TemporaryDirectory() as work:
        expected = Path(work) / "expected.tiff"
        subprocess.run(["tiffutil", "-cathidpicheck", ART / "background.png",
                        ART / "background@2x.png", "-out", expected], check=True)
        require(filecmp.cmp(expected, volume / ".background.tiff", shallow=False),
                "Incorrect installer artwork")


def verify(app, image):
    subprocess.run(["hdiutil", "verify", "-quiet", image], check=True)
    with tempfile.TemporaryDirectory() as work:
        mount = Path(work) / "volume"
        subprocess.run(["hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen",
                        "-quiet", "-mountpoint", mount, image], check=True)
        try:
            verify_mounted(mount, app)
        finally:
            subprocess.run(["hdiutil", "detach", "-quiet", mount], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["build", "verify"])
    parser.add_argument("app", type=Path)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    action = build if args.command == "build" else verify
    action(args.app.resolve(), args.image.absolute())
