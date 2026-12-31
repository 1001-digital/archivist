"""Verify the locked desktop notices after cargo fetch --locked --target host-tuple."""
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import notices


class NoticeTests(unittest.TestCase):
    def test_viewer_matches_reviewed_bundle(self):
        js = (notices.ASSETS / "model-viewer/model-viewer.min.js").read_bytes()
        self.assertEqual(hashlib.sha256(js).hexdigest(),
                         "18b2e711035aa4705ee281530a55dc2338ff05eed3d70ae16d54105282a75ed5",
                         "Review the replacement viewer's source map and update bundled notices")

    def test_package(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "licenses"
            subprocess.run([sys.executable, notices.__file__, dest], check=True)
            self.assertEqual({p.name for p in dest.iterdir()},
                             set(notices.LICENSES) | {"Rust-dependencies.txt"})
            for name, source in notices.LICENSES.items():
                self.assertEqual((dest / name).read_bytes(), source.read_bytes())
            text = (dest / "Rust-dependencies.txt").read_text(encoding="utf-8")
            for required in ("rune-a11y", "Chromium Authors", "rune-svg", "Inter Project Authors",
                             "IBM Corp.", "SIL OPEN FONT LICENSE", "Parity Technologies",
                             "https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate"):
                self.assertIn(required, text)
            self.assertNotIn(str(notices.ROOT), text)
            self.assertNotIn(str(Path.home() / ".cargo"), text)

    def test_unknown_crate_without_notice_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            pkg = {"name": "new-crate", "version": "1.0", "license": "MIT",
                   "manifest_path": str(Path(tmp) / "Cargo.toml")}
            with self.assertRaisesRegex(ValueError, "new-crate"):
                notices.notices(pkg, Path(tmp) / "rune")


if __name__ == "__main__":
    unittest.main()
