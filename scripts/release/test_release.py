"""Offline release tests. Exercise real Rune signatures and a simulated S3 origin."""
import base64
from html.parser import HTMLParser
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import release


class DownloadPage(unittest.TestCase):
    def test_channel_matches_the_deployed_site_and_published_key(self):
        config = json.loads((release.HERE.parents[1] / "wrangler.jsonc").read_text(encoding="utf-8"))
        with patch.dict(os.environ, ARCHIVIST_UPDATE_ORIGIN="https://archivist.1001.digital",
                        ARCHIVIST_UPDATE_PUBLIC_KEY=config["vars"][release.PUBLIC_KEY],
                        RELEASE_VERSION="0.1.0", ARCHIVIST_UPDATE_SEQUENCE="1"):
            candidate = release.Release(Path("dist"))
            candidate.check_channel()
            candidate.origin = "https://elsewhere.example.org"
            with self.assertRaisesRegex(ValueError, "origin"):
                candidate.check_channel()

    def test_website_matches_the_signed_installer_set(self):
        packages = set(release.INSTALLERS)
        self.assertEqual(len(packages), 4)
        self.assertTrue(packages.isdisjoint(release.TARGETS.values()))
        self.assertEqual(len(release.PUBLIC_FILES), 13)
        site = (release.HERE.parents[1] / "web/index.html").read_text(encoding="utf-8")
        links = []

        class Installers(HTMLParser):
            def handle_starttag(self, tag, attrs):
                attributes = dict(attrs)
                if tag == "a" and "data-file" in attributes:
                    links.append(attributes)

        Installers().feed(site)
        self.assertCountEqual([link["data-file"] for link in links], packages)
        for link in links:
            self.assertNotIn("href", link)
            self.assertEqual(link["aria-disabled"], "true")
        links.clear()
        Installers().feed(release.download_page())
        self.assertCountEqual([link["data-file"] for link in links],
                              [*packages, "SHA256SUMS", "SHA256SUMS.sig", "archivist.pem"])
        self.assertIn('id="verify"', release.download_page())


class Fixture(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        seed = self.root / "key"
        key = subprocess.check_output([release.SIGNER, "keygen", seed], text=True).strip()
        self.assertEqual(seed.stat().st_mode & 0o777, 0o600)
        env = patch.dict(os.environ, ARCHIVIST_UPDATE_ORIGIN="https://downloads.example.org",
                         ARCHIVIST_UPDATE_PUBLIC_KEY=key, ARCHIVIST_UPDATE_SIGNING_KEY=seed.read_text(),
                         ARCHIVIST_RELEASE_BUCKET="archivist-example", ARCHIVIST_FIRST_RELEASE="false")
        env.start()
        self.addCleanup(env.stop)
        self.notes = self.root / "notes"
        self.notes.write_text("Files and folders\nRead <this> before upgrading.")
        self.candidate = self.signed("1.10.0", 10)
        self.dist = self.candidate.directory
        self.feed = (self.dist / "latest.json").read_bytes()

    def signed(self, version, sequence):
        dist = self.root / f"{version}-{sequence}"
        dist.mkdir()
        for package in release.PACKAGES:
            (dist / package).write_text(version + package)
        (dist / "private.txt").write_text("never upload this")
        with patch.dict(os.environ, RELEASE_VERSION=version, ARCHIVIST_UPDATE_SEQUENCE=str(sequence)):
            entry = release.Release(dist)
            entry.sign(self.notes)
            return entry

    def test_all_targets_and_checksums(self):
        manifest = json.loads(self.feed)
        self.assertEqual(set(manifest["release"]["targets"]),
                         {"darwin-x86_64", "darwin-aarch64", "linux-x64-zst", "linux-arm64-zst"})
        self.assertEqual(manifest["release"]["notes"], self.notes.read_text())
        self.assertIn(b"archivist-linux-arm64.tar.gz", (self.dist / "SHA256SUMS").read_bytes())
        self.assertNotIn(b"private.txt", (self.dist / "SHA256SUMS").read_bytes())
        self.assertNotIn((self.root / "key").read_bytes().strip(), self.feed)
        self.candidate.verify()

    def test_mac_installers_are_signed_separately_from_rune_zips(self):
        for arch in ("arm64", "amd64"):
            image = self.dist / f"archivist-macos-{arch}.dmg"
            self.assertIn(image.name, (self.dist / "SHA256SUMS").read_text())
            self.assertNotIn(image.name.encode(), self.feed)
            self.assertIn(image.with_suffix(".zip").name.encode(), self.feed)
            original = image.read_bytes()
            image.write_bytes(b"tampered")
            with self.assertRaisesRegex(ValueError, "Checksum list mismatch"):
                self.candidate.verify()
            image.unlink()
            with self.assertRaisesRegex(ValueError, "Missing or invalid"):
                self.candidate.sign(self.notes)
            image.write_bytes(original)

    def test_live_verification_retries_feed_then_checks_all_files(self):
        with self.assertRaisesRegex(ValueError, "key must agree"):
            self.candidate.check_channel()
        with patch.object(release.time, "sleep") as pause, patch.object(release, "verify_download") as get:
            get.side_effect = [ValueError("not live yet"), None] + [None] * len(release.PUBLIC_FILES)
            self.candidate.verify_live()
        pause.assert_called_once_with(10)
        self.assertEqual([call.args[1] for call in get.call_args_list], [release.INDEX] * 2 +
                         [self.candidate.prefix + name for name in release.PUBLIC_FILES])

    def test_rejects_malformed_or_changed_targets(self):
        for field, value in (("app", "other"), ("sequence", 11), ("channel", "beta"),
                             ("version", "1.11.0"), ("required", True), ("notes", "a" * 1001),
                             ("size", 78), ("signature", ""), ("sha256", "0" * 64),
                             ("url", "https://downloads.example.org/other.zip")):
            with self.subTest(field=field):
                feed = json.loads(self.feed)
                rel = feed["release"]
                record = (feed if field in feed else rel if field in rel or field == "required"
                          else rel["targets"]["darwin-aarch64"])
                record[field] = value
                with self.assertRaises((ValueError, subprocess.CalledProcessError)):
                    self.candidate.validate_feed(json.dumps(feed).encode())
        feed = json.loads(self.feed)
        del feed["release"]["targets"]["linux-x64-zst"]
        with self.assertRaises(ValueError):
            self.candidate.validate_feed(json.dumps(feed).encode())
        with self.assertRaises(ValueError):
            self.candidate.validate_feed(self.feed.replace(b'"schema":', b'"schema": 1, "schema":'))

    def test_bad_release_inputs(self):
        for bad in ["v2.0.0", "2.0.0-rc.3", "2.0.0+build", "02.0.0", "4294967296.0.0"]:
            with self.assertRaises(ValueError):
                release.stable(bad)
        for origin in ["http://downloads.example.org", "https://user@host.org", "https://host.org/",
                       "https://host.org?param", "https://host.org#id", "https://host.org:5001"]:
            with patch.dict(os.environ, ARCHIVIST_UPDATE_ORIGIN=origin, RELEASE_VERSION="1.0.0",
                            ARCHIVIST_UPDATE_SEQUENCE="1"), self.assertRaises(ValueError):
                release.Release(self.dist)
        with patch.dict(os.environ, ARCHIVIST_UPDATE_SIGNING_KEY=base64.b64encode(os.urandom(32)).decode()):
            with self.assertRaises(subprocess.CalledProcessError):
                self.candidate.sign(self.notes)
        (self.dist / "archivist-linux-amd64.tar.gz").write_text("changed")
        with self.assertRaises(ValueError):
            self.candidate.verify()

    def test_missing_stable_and_stale_promotions_fail_closed(self):
        store = S3Stub(None)
        with self.assertRaisesRegex(ValueError, "bootstrap"):
            self.candidate.publish(store)
        for version, sequence in [("1.10.0", 9), ("1.11.0", 9), ("1.9.9", 10), ("1.9.9", 11)]:
            previous = self.signed(version, sequence)
            store.index = (previous.directory / "latest.json").read_bytes()
            with self.assertRaisesRegex(ValueError, "stale"):
                self.candidate.publish(store)
            self.assertFalse(store.writes)
        store.index = b"{}"
        with self.assertRaises(KeyError):
            self.candidate.publish(store)
        self.assertFalse(store.writes)

    def test_promotion_is_last_and_conditional(self):
        old = self.signed("1.9.0", 9)
        previous = (old.directory / "latest.json").read_bytes()
        store = S3Stub(previous)
        with patch("release.http.client.HTTPSConnection", return_value=store):
            for fault in ("redirect", "truncate", "corrupt", "race"):
                store.fault = fault
                with self.assertRaises(ValueError):
                    self.candidate.publish(store)
                self.assertEqual(store.index, previous)
            store.fault = None
            self.candidate.publish(store)
        self.assertEqual(store.index, self.feed)
        page = store.files["archivist/index.html"]
        self.assertNotIn(b"../../assets/", page)
        self.assertIn(b"data:image/png;base64,", page)
        self.assertEqual(page.count(b"data:image/svg+xml;base64,"), 2)
        self.assertEqual(store.writes[-1], release.INDEX)
        self.assertTrue(all(self.candidate.prefix + name in store.checked for name in release.PUBLIC_FILES))
        self.assertNotIn(self.candidate.prefix + "private.txt", store.writes)

    def test_s3_request_conditions(self):
        store = release.S3()
        with patch.object(store, "aws") as aws:
            aws.return_value.stderr = ""
            for key, immutable, etag, flag, value in [
                (release.INDEX, False, None, "--if-none-match", "*"),
                (release.INDEX, False, '"abc"', "--if-match", '"abc"'),
                ("immutable", True, None, "--if-none-match", "*"),
            ]:
                store.put(key, self.notes, immutable=immutable, etag=etag)
                self.assertEqual(aws.call_args.args[-2:], (flag, value))
                self.assertEqual("mac-installer=dmg" in aws.call_args.args, key == release.INDEX)


class S3Stub:
    def __init__(self, previous):
        self.index = previous
        self.files = {}
        self.writes = []
        self.checked = set()
        self.fault = None

    def current(self):
        return self.index, '"abc"'

    def put(self, key, path, *, immutable=False, etag=None):
        if key == release.INDEX:
            if self.fault == "race" or etag != '"abc"':
                raise ValueError("Precondition failed")
            self.index = path.read_bytes()
        elif immutable:
            self.files.setdefault(key, path.read_bytes())
        else:
            self.files[key] = path.read_bytes()
        self.writes.append(key)

    def request(self, method, path, headers):
        self.key = path[1:]

    def getresponse(self):
        data = self.files[self.key]
        if self.fault == "truncate":
            data = data[:-1]
        if self.fault == "corrupt":
            data = b"!" + data[1:]
        response = io.BytesIO(data)
        response.status = 302 if self.fault == "redirect" else 200
        self.checked.add(self.key)
        return response

    def close(self):
        pass


if __name__ == "__main__":
    unittest.main()
