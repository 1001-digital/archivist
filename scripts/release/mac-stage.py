"""Verify the ad-hoc macOS build before importing any signing credentials."""
import os
from pathlib import Path
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import zipfile


FILES = (
    "Info.plist", "_CodeSignature/CodeResources",
    "MacOS/archivist", "MacOS/ipfs",
    "Resources/VERSION", "Resources/Archivist.icns",
    "Resources/licenses/Archivist.txt", "Resources/licenses/Rust-dependencies.txt",
    "Resources/licenses/Newsreader.txt",
    "Resources/licenses/model-viewer-third-party.txt",
    "Resources/licenses/Rune.txt", "Resources/licenses/model-viewer.txt",
    "Resources/licenses/lucide.txt", "Resources/licenses/kubo.txt",
)


def require(condition, message):
    if not condition:
        sys.exit(message)


def unpack(package, dest):
    # Never extract paths, symlinks or metadata supplied by another runner.
    # Copy only the expected regular files into a new private directory.
    files = {f"Archivist.app/Contents/{name}" for name in FILES}
    dirs = {f"{p}/" for f in files for p in Path(f).parents if p != Path(".")}
    with zipfile.ZipFile(package) as archive:
        members = archive.infolist()
        names = {m.orig_filename for m in members}
        require(len(names) == len(members) and files <= names <= files | dirs,
                "Unexpected macOS archive contents")
        require(sum(m.file_size for m in members) <= 1024**3, "Oversized macOS archive")
        dest.mkdir()
        for name in sorted(files):
            entry = archive.getinfo(name)
            mode = entry.external_attr >> 16
            executable = "/MacOS/" in name
            require(stat.S_ISREG(mode) and entry.file_size and bool(mode & 0o111) == executable,
                    f"Invalid package file {name}")
            path = dest / name
            path.parent.mkdir(parents=True, exist_ok=True)
            with archive.open(entry) as src, path.open("xb") as target:
                shutil.copyfileobj(src, target)
            path.chmod(0o755 if executable else 0o644)


def main(package, dest):
    arch = os.uname().machine
    label = {"arm64": "arm64", "x86_64": "amd64"}[arch]
    require(package.name == f"archivist-macos-{label}.zip" and not package.is_symlink(),
            "Expected the macOS ZIP for this runner")
    unpack(package, dest)
    app = dest / "Archivist.app"
    contents = app / "Contents"
    version = (contents / "Resources/VERSION").read_text().strip()
    require(version == os.getenv("RELEASE_VERSION", version), "Wrong release version")
    expected = plistlib.loads((Path(__file__).resolve().parents[2] / "native/Info.plist").read_bytes())
    expected["CFBundleShortVersionString"] = re.split("[-+]", version, 1)[0]
    expected["ArchivistVersion"] = version
    if os.getenv("GITHUB_RUN_NUMBER"):
        expected["CFBundleVersion"] = os.environ["GITHUB_RUN_NUMBER"]
    require(plistlib.loads((contents / "Info.plist").read_bytes()) == expected,
            "Wrong app identity, version or Info.plist")
    for binary in ("archivist", "ipfs"):
        path = contents / "MacOS" / binary
        require(subprocess.check_output(["lipo", "-archs", path], text=True).strip() == arch,
                f"Wrong architecture for {binary}")
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
