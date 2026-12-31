"""Assemble the desktop package notices from the locked, prefetched Cargo sources."""
import argparse
from collections import defaultdict
import json
from pathlib import Path
import shutil
import subprocess


ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "assets"
LICENSES = {
    "Archivist.txt": ROOT / "LICENSE",
    "Rune.txt": ASSETS / "Rune-LICENSE",
    "Newsreader.txt": ROOT / "web/fonts/newsreader-LICENSE.txt",
    "model-viewer.txt": ASSETS / "model-viewer/LICENSE",
    "model-viewer-third-party.txt": ASSETS / "model-viewer/THIRD_PARTY_NOTICES.txt",
    "lucide.txt": ASSETS / "icons/LICENSE",
    "kubo.txt": ASSETS / "kubo/LICENSE-MIT",
}
# These crate archives omit the license files. See docs/third-party.md for
# provenance. Review the upstream notices again when bumping any of them.
SUPPLEMENT = {
    "const-str-0.4.3": ASSETS / "rust/const-str-0.4.3.txt",
    "match-lookup-0.1.3": ASSETS / "rust/match-lookup-0.1.3.txt",
    "base256emoji-1.0.2": ASSETS / "rust/multibase-MIT.txt",
    "base45-3.2.0": ASSETS / "rust/multibase-MIT.txt",
    "cid-0.11.4": ASSETS / "rust/multibase-MIT.txt",
    "ethabi-18.0.0": ASSETS / "rust/parity-APACHE.txt",
    "ethereum-types-0.14.1": ASSETS / "rust/parity-APACHE.txt",
    "fixed-hash-0.8.0": ASSETS / "rust/parity-APACHE.txt",
    "primitive-types-0.12.2": ASSETS / "rust/parity-APACHE.txt",
    "uint-0.9.5": ASSETS / "rust/parity-APACHE.txt",
}


def cargo(command, *args):
    return subprocess.check_output(
        ["cargo", command, "--locked", "--offline", "--color", "never", *args],
        cwd=ROOT, encoding="utf-8",
    )


def dependencies(target):
    # cargo metadata includes dev dependencies and optional features. Select
    # only packages in the normal tree for this build, including proc macros.
    metadata = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", target))
    tree = cargo("tree", "--target", target, "--edges", "normal", "--prefix", "none", "--format", "{p}")
    names = {tuple(line.split()[:2]) for line in tree.splitlines()}
    packages = {}
    for package in metadata["packages"]:
        key = (package["name"], "v" + package["version"])
        if key in names:
            if key in packages:
                raise ValueError(f"Ambiguous source for {key}")
            packages[key] = package
    if names != packages.keys():
        raise ValueError(f"Missing package metadata for {names - packages.keys()}")
    return [p for key, p in sorted(packages.items()) if p["id"] != metadata["resolve"]["root"]]


def notices(package, rune):
    root = Path(package["manifest_path"]).parent
    name = package["name"]
    label = f"{name}-{package['version']}"
    texts = sorted(f for f in root.iterdir() if f.is_file() and f.name.lower().startswith(
        ("license", "licence", "notice", "copying", "copyright", "unlicense", "third_party_notices")
    ))
    if root.is_relative_to(rune):
        texts.append(rune / "LICENSE")
        if name == "rune":
            texts.append(rune / "THIRD_PARTY_NOTICES.md")
        if name == "rune-text-fonts":
            texts.extend(root / "assets" / f"{font}-LICENSE.txt" for font in ("Inter", "IBMPlexMono"))
    if name == "aws-lc-sys":
        texts.append(root / "aws-lc/third_party/fiat/LICENSE")
    if label in SUPPLEMENT:
        texts.append(SUPPLEMENT[label])
    if not texts or not package["license"]:
        raise ValueError(f"Review the license and notices for {label}")
    return texts


def rust_notices(target):
    packages = dependencies(target)
    rune = next(Path(p["manifest_path"]).parents[2] for p in packages if p["name"] == "rune")
    if (rune / "LICENSE").read_bytes() != LICENSES["Rune.txt"].read_bytes():
        raise ValueError("Update assets/Rune-LICENSE for the locked Rune revision")
    sections = defaultdict(list)
    for p in packages:
        label = f"{p['name']} {p['version']} ({p['license']})"
        if p["license"] == "MPL-2.0":
            label += f"\nUnmodified source under MPL 2.0: https://static.crates.io/crates/{p['name']}/{p['name']}-{p['version']}.crate"
        for path in notices(p, rune):
            body = path.read_bytes()
            if not body.strip():
                raise ValueError(f"Empty notice for {label}")
            sections[body].append(label)

    # Keep upstream bytes intact and group exactly identical texts.
    output = [b"Archivist Rust dependencies\n"]
    for body, labels in sections.items():
        output.extend(["\n".join(labels).encode(), b"-" * 72, body, b""])
    return b"\n".join(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--target", default="host-tuple")
    args = parser.parse_args()
    rust = rust_notices(args.target)
    args.directory.mkdir(parents=True, exist_ok=True)
    for name, path in LICENSES.items():
        shutil.copyfile(path, args.directory / name)
    (args.directory / "Rust-dependencies.txt").write_bytes(rust)


if __name__ == "__main__":
    main()
