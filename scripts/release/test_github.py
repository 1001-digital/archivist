"""Offline release integration tests with real Git tags, Rune signatures and a local gh."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import release


# Persist the remote draft separately from the local dist directory across retries.
GH = r'''#!/usr/bin/env python3
import os
from pathlib import Path
import shutil
import subprocess
import sys

_, command, action, *args = sys.argv
assert command == "release" and os.environ["GH_REPO"] == "offline/archivist"
store = Path(os.environ["STORE"])
latest = store / "latest"
current = latest.read_text() if latest.exists() else None
fault = os.environ.get("FAULT")
with (store / "calls").open("a") as log:
    print(action, file=log)

if action == "list":
    if "--exclude-drafts" in args:
        assert "--exclude-pre-releases" in args
        print(int(current is not None))
    else:
        for directory in store.glob("v*"):
            if directory.name != current:
                print(directory.name)
elif action == "view":
    if args[0] == "--json":
        assert current
        print(current)
    else:
        assert "isImmutable" in args[args.index("--jq") + 1]
        print("true" if current == args[0] and fault != "mutable" else "false")
elif action == "create":
    assert "--draft" in args and "--verify-tag" in args
    draft = store / args[0]
    draft.mkdir()
    assert args.pop(args.index("--notes-file") + 1) == "dist/NOTES.txt"
    for path in args:
        if path.startswith("dist/"):
            shutil.copyfile(path, draft / Path(path).name)
elif action == "download":
    target = Path(args[args.index("--dir") + 1])
    source = store / args[0]
    if "--pattern" in args:
        assert args[0] == current and args[args.index("--pattern") + 1] == "latest.json"
        shutil.copyfile(source / "latest.json", target / "latest.json")
    else:
        if fault == "interrupted":
            sys.exit(1)
        shutil.copytree(source, target)
        if fault == "withdraw":
            subprocess.run(["git", "tag", "-d", args[0]], cwd=os.environ["ORIGIN"], check=True)
elif action == "edit":
    assert {"--verify-tag", "--draft=false", "--latest"} <= set(args)
    assert (store / args[0]).is_dir()
    latest.write_text(args[0])
else:
    raise SystemExit("Unexpected gh operation: " + action)
'''


class GitFixture(unittest.TestCase):
    tag = "v1.10.0"

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        home = Path(tmp.name)
        self.origin = home / "origin"
        self.repo = home / "checkout"
        self.store = home / "github"
        self.store.mkdir()
        (home / "gh").write_text(GH)
        (home / "gh").chmod(0o755)
        # No host Git configuration, tokens, SSH agent or non-file transports.
        self.env = dict(HOME=str(home), PATH=f"{home}:{os.defpath}:/sbin", TMPDIR=str(home),
                        GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
                        GIT_ALLOW_PROTOCOL="file", GIT_TERMINAL_PROMPT="0",
                        GITHUB_REPOSITORY="offline/archivist", GITHUB_REF_PROTECTED="true",
                        GITHUB_REF_NAME=self.tag, GITHUB_REF="refs/tags/" + self.tag,
                        ORIGIN=str(self.origin), STORE=str(self.store))
        key = home / "tag-key"
        self.command("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "tester", "-f", key, cwd=home)
        self.env["ARCHIVIST_TAG_SIGNERS"] = "tester " + key.with_suffix(".pub").read_text().strip()
        self.command("git", "init", "-q", "-b", "main", self.origin, cwd=home)
        for setting, value in [("user.name", "Tester"), ("user.email", "tester@example.invalid"),
                               ("gpg.format", "ssh"), ("user.signingkey", key)]:
            self.git("config", setting, value)
        self.git("commit", "--allow-empty", "-m", "Candidate")
        self.git("tag", "-s", self.tag, "-m", "Release")
        self.env["GITHUB_SHA"] = self.git("rev-parse", "HEAD")
        self.command("git", "clone", "-q", "--no-tags", self.origin, self.repo, cwd=home)
        self.command("git", "config", f"url.{self.origin.as_uri()}.insteadOf",
                     "https://github.com/offline/archivist.git")
        (self.repo / "scripts").mkdir()
        (self.repo / "scripts/release").symlink_to(release.HERE)

    def command(self, *args, cwd=None, fail=False, **variables):
        result = subprocess.run(args, cwd=cwd or self.repo, env={**self.env, **variables},
                                text=True, capture_output=True, timeout=30)
        self.assertEqual(result.returncode != 0, fail,
                         f"{args} returned {result.returncode}\n{result.stdout}\n{result.stderr}")
        return result.stdout.strip()

    def git(self, *args):
        return self.command("git", *args, cwd=self.origin)

    def check(self, *args, **kwargs):
        self.command("scripts/release/check-tag.sh", *args, **kwargs)


class SignedTags(GitFixture):
    def test_signed_tag_and_current_main(self):
        self.check("--current")
        self.git("commit", "--allow-empty", "-m", "Later")
        self.check("--current", fail=True)
        self.check()
        newer = self.git("rev-parse", "HEAD")
        self.check(fail=True, GITHUB_SHA=newer)
        self.git("tag", "-fs", self.tag, "-m", "New candidate")
        self.check(fail=True, GITHUB_SHA=newer)  # Tag matches the event, checkout is stale.

    def test_unprotected_ref_and_untrusted_signer(self):
        self.check(fail=True, GITHUB_REF_PROTECTED="false")
        self.check(fail=True, GITHUB_REF="refs/heads/main")
        key = self.store / "untrusted"
        self.command("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", key)
        self.check(fail=True, ARCHIVIST_TAG_SIGNERS="other " + key.with_suffix(".pub").read_text())

    def test_lightweight_unsigned_and_relabelled_tags(self):
        for alias in ("v1.11.0", "v01.10.0"):
            self.git("update-ref", "refs/tags/" + alias, "refs/tags/" + self.tag)
            self.check(fail=True, GITHUB_REF_NAME=alias, GITHUB_REF="refs/tags/" + alias)
        self.git("tag", "-f", self.tag)
        self.check(fail=True)
        self.git("tag", "-fa", self.tag, "-m", "Unsigned")
        self.check(fail=True)


class GitHubRelease(GitFixture):
    def setUp(self):
        super().setUp()
        self.latest = self.store / "latest"
        self.draft = self.store / self.tag
        self.dist = self.repo / "dist"
        seed = self.repo / "seed"
        public = self.command(release.SIGNER, "keygen", seed)
        self.env.update(ARCHIVIST_UPDATE_ORIGIN="https://downloads.example.org",
                        ARCHIVIST_UPDATE_PUBLIC_KEY=public, RELEASE_VERSION="1.10.0",
                        ARCHIVIST_UPDATE_SEQUENCE="10")
        self.sign(self.dist, "1.10.0", 10)
        (self.dist / "private.txt").write_text("never upload this file")

    def sign(self, directory, version, sequence):
        directory.mkdir(exist_ok=True)
        for name in release.PACKAGES:
            body = (version + name).encode()
            (directory / name).write_bytes(body)
            (directory / (name + ".sha256")).write_text(f"{hashlib.sha256(body).hexdigest()}  {name}\n")
        notes = self.repo / "notes"
        notes.write_text("Test release")
        self.command(sys.executable, "scripts/release/release.py", "sign", directory, notes,
                     RELEASE_VERSION=version, ARCHIVIST_UPDATE_SEQUENCE=str(sequence),
                     ARCHIVIST_UPDATE_SIGNING_KEY=(self.repo / "seed").read_text())

    def publish(self, **kwargs):
        self.command("scripts/release/github-release.sh", **kwargs)

    def calls(self, action):
        return (self.store / "calls").read_text().splitlines().count(action)

    def test_transfer_checks_every_package(self):
        script = "scripts/release/verify-packages.sh"
        self.command(script)
        for name in release.PACKAGES:
            path = self.dist / name
            original = path.read_bytes()
            path.write_bytes(b"changed")
            self.command(script, fail=True)
            path.write_bytes(original)

    def test_resume_draft_and_retry_publication(self):
        self.publish(RELEASE_VERSION="1.11.0", fail=True)
        self.assertFalse((self.store / "calls").exists())
        self.publish(FAULT="interrupted", fail=True)
        self.assertFalse(self.latest.exists())
        self.assertCountEqual([p.name for p in self.draft.iterdir()], release.PUBLIC_FILES)
        self.publish()
        self.assertEqual(self.latest.read_text(), self.tag)
        self.publish()
        self.publish(FAULT="mutable", fail=True)
        self.assertEqual(self.calls("create"), 1)
        self.assertEqual(self.calls("edit"), 1)

    def test_reject_incomplete_extra_or_changed_draft(self):
        self.publish(FAULT="interrupted", fail=True)
        extra = self.draft / "unexpected.txt"
        extra.write_text("extra")
        self.publish(fail=True)
        extra.unlink()
        asset = self.draft / release.PACKAGES[0]
        asset.unlink()
        self.publish(fail=True)
        asset.write_bytes(b"different package")
        self.publish(fail=True)
        # Matching local bytes still need a valid signature.
        (self.dist / asset.name).write_bytes(asset.read_bytes())
        self.publish(fail=True)
        self.assertEqual(self.calls("edit"), 0)
        self.assertEqual(self.calls("create"), 1)

    def test_tag_removed_after_upload(self):
        self.publish(FAULT="withdraw", fail=True)
        self.assertEqual(self.calls("create"), 1)
        self.assertEqual(self.calls("edit"), 0)

    def test_previous_release_must_be_older_in_version_and_sequence(self):
        for version, sequence in [("1.11.0", 9), ("1.9.9", 10), ("1.9.9", 9)]:
            self.sign(self.store / ("v" + version), version, sequence)
            self.latest.write_text("v" + version)
            stale = version == "1.11.0" or sequence == 10
            self.publish(fail=stale)
            self.assertEqual(self.calls("create"), int(not stale))
            self.assertEqual(self.calls("edit"), int(not stale))


if __name__ == "__main__":
    unittest.main()
