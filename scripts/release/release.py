"""Build and validate a signed Archivist release. Only 'publish' and 'live' use the network."""
import argparse
import base64
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
SIGNER = HERE.parents[1] / "target/debug/archivist-sign"
TARGETS = {
    "darwin-aarch64": "archivist-macos-arm64.zip",
    "darwin-x86_64": "archivist-macos-amd64.zip",
    "linux-arm64-zst": "archivist-linux-arm64.tar.zst",
    "linux-x64-zst": "archivist-linux-amd64.tar.zst",
}
# First installs and Rune payloads are different files on both platforms.
INSTALLERS = [
    "archivist-macos-arm64.dmg", "archivist-macos-amd64.dmg",
    "archivist-linux-arm64.tar.gz", "archivist-linux-amd64.tar.gz",
]
PACKAGES = sorted([*TARGETS.values(), *INSTALLERS])
CHECKED = [*PACKAGES, "NOTES.txt", "latest.json", "archivist.pem"]
PUBLIC_FILES = [*CHECKED, "SHA256SUMS", "SHA256SUMS.sig"]
INDEX = "archivist/stable/latest.json"
PUBLIC_KEY = "ARCHIVIST_UPDATE_PUBLIC_KEY"
PRIVATE_KEY = "ARCHIVIST_UPDATE_SIGNING_KEY"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def download_page():
    """Keep the published page self-contained, using the same artwork as the app."""
    html = (HERE / "index.html").read_text(encoding="utf-8")
    for name in ("mark.svg", "wordmark.svg", "archivist-32.png"):
        path = HERE.parents[1] / "assets" / name
        mime = "image/png" if path.suffix == ".png" else "image/svg+xml"
        data = base64.b64encode(path.read_bytes()).decode("ascii")
        html = html.replace(f"../../assets/{name}", f"data:{mime};base64,{data}")
    return html


def stable(version):
    part = r"(?:0|[1-9][0-9]{0,9})"
    require(re.fullmatch(rf"{part}\.{part}\.{part}", version), "Expected a stable version")
    components = tuple(map(int, version.split(".")))
    require(max(components) < 2**32, "Oversized version component")
    return components


def notes(text):
    require(text.strip() and len(text) <= 1000 and
            all(c == "\n" or c.isprintable() for c in text), "Invalid release notes")
    return text


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs), "Duplicate manifest field")
    return obj


def digest(stream, limit):
    sha = hashlib.sha256()
    size = 0
    for block in iter(lambda: stream.read(1024 * 1024), b""):
        size += len(block)
        require(size <= limit, "File exceeds expected size")
        sha.update(block)
    require(size == limit and size > 0, "Empty or truncated file")
    return sha.hexdigest()


def file_digest(path):
    require(path.is_file() and not path.is_symlink(), f"Missing or invalid file {path.name}")
    with path.open("rb") as stream:
        return digest(stream, path.stat().st_size)


def checksums(directory):
    return "".join(f"{file_digest(directory / name)}  {name}\n" for name in CHECKED).encode()


class Release:
    def __init__(self, directory):
        self.directory = directory
        self.version = os.environ["RELEASE_VERSION"]
        stable(self.version)
        self.sequence = int(os.environ["ARCHIVIST_UPDATE_SEQUENCE"])
        require(0 < self.sequence < 2**64, "Invalid release sequence")
        self.origin = os.environ["ARCHIVIST_UPDATE_ORIGIN"]
        require(re.fullmatch(r"https://(?=.{1,253}$)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}",
                             self.origin), "Use a canonical HTTPS origin without a trailing slash")
        self.prefix = f"archivist/releases/{self.version}/"
        self.key = os.environ[PUBLIC_KEY]
        raw = base64.b64decode(self.key, validate=True)
        require(len(raw) == 32, "Invalid Ed25519 public key")
        # Ed25519 SubjectPublicKeyInfo in PEM for OpenSSL.
        der = bytes.fromhex("302a300506032b6570032100") + raw
        self.pem = b"-----BEGIN PUBLIC KEY-----\n" + base64.b64encode(der) + b"\n-----END PUBLIC KEY-----\n"

    def run(self, *args, data=b"", sign=False):
        env = {PUBLIC_KEY: self.key}
        if sign:
            env[PRIVATE_KEY] = os.environ[PRIVATE_KEY]
        return subprocess.run([SIGNER, *args], input=data, stdout=subprocess.PIPE,
                              env=env, check=True).stdout

    def sign(self, notes_file):
        text = read_notes(notes_file)
        args = ["manifest", self.version, str(self.sequence)]
        for key, name in TARGETS.items():
            args.extend([key, self.directory / name, f"{self.origin}/{self.prefix}{name}"])
        feed = self.run(*args, data=text, sign=True)
        for name, body in [("latest.json", feed), ("NOTES.txt", text), ("archivist.pem", self.pem)]:
            (self.directory / name).write_bytes(body)
        sums = checksums(self.directory)
        (self.directory / "SHA256SUMS").write_bytes(sums)
        signature = self.run("sign-checksums", data=sums, sign=True)
        (self.directory / "SHA256SUMS.sig").write_bytes(signature)
        self.verify()

    def validate_feed(self, data, local=False):
        require(len(data) <= 64 * 1024, "Oversized manifest")
        doc = json.loads(data.decode(), object_pairs_hook=unique)
        release = doc["release"]
        version, sequence = release["version"], doc["sequence"]
        stable(version)
        require(type(sequence) is int and 0 < sequence < 2**64, "Invalid sequence")
        require(set(doc) == {"schema", "app", "artifact", "channel", "sequence", "release"}
                and type(doc["schema"]) is int and doc["schema"] == 1
                and (doc["app"], doc["artifact"], doc["channel"]) ==
                ("art.1001.archivist", "archivist", "stable"), "Unexpected feed identity")
        require(set(release) == {"version", "rollout_percent", "notes", "targets"}
                and type(release["rollout_percent"]) is int and release["rollout_percent"] == 100
                and set(release["targets"]) == set(TARGETS), "Unexpected release or target set")
        text = notes(release["notes"])
        if local:
            require((version, sequence) == (self.version, self.sequence), "Wrong release")
            require((self.directory / "NOTES.txt").read_bytes() == text.encode(), "Wrong notes")
        for key, name in TARGETS.items():
            t = release["targets"][key]
            require(set(t) == {"url", "size", "sha256", "signature"}
                    and t["url"] == f"{self.origin}/archivist/releases/{version}/{name}"
                    and type(t["size"]) is int and 0 < t["size"] <= 512 * 1024**2
                    and re.fullmatch("[a-f0-9]{64}", t["sha256"]), f"Invalid target {key}")
            self.run("verify-target", version, str(sequence), key, str(t["size"]), t["sha256"], t["signature"])
            if local:
                path = self.directory / name
                require(path.stat().st_size == t["size"] and file_digest(path) == t["sha256"],
                        f"Payload mismatch for {key}")
        return version, sequence

    def check_channel(self):
        root = HERE.parents[1]
        site = json.loads((root / "wrangler.jsonc").read_text(encoding="utf-8"))
        require(site["vars"][PUBLIC_KEY] == self.key and
                (root / "docs/archivist.pem").read_bytes() == self.pem,
                "The updater, download service and published key must agree")
        require(any(route.get("custom_domain") and "https://" + route["pattern"] == self.origin
                    for route in site["routes"]), "Unknown update origin")

    def verify(self):
        self.validate_feed((self.directory / "latest.json").read_bytes(), local=True)
        require((self.directory / "archivist.pem").read_bytes() == self.pem, "Wrong release key")
        sums = checksums(self.directory)
        require((self.directory / "SHA256SUMS").read_bytes() == sums, "Checksum list mismatch")
        signature = (self.directory / "SHA256SUMS.sig").read_bytes()
        self.run("verify-checksums", base64.b64encode(signature).decode(), data=sums)

    def check_previous(self, current):
        old_version, old_sequence = self.validate_feed(current)
        require(stable(self.version) > stable(old_version) and self.sequence > old_sequence,
                "Refusing stale version or sequence")

    def verify_live(self):
        self.verify()
        # GitHub's latest alias may take a short time to catch up with publication.
        for attempt in range(12):
            try:
                verify_download(self.origin, INDEX, self.directory / "latest.json")
                break
            except (OSError, ValueError, http.client.HTTPException):
                if attempt == 11:
                    raise
                time.sleep(10)
        for name in PUBLIC_FILES:
            verify_download(self.origin, self.prefix + name, self.directory / name)

    def publish(self, store):
        self.verify()
        current, etag = store.current()
        if current is None:
            require(os.environ.get("ARCHIVIST_FIRST_RELEASE") == "true", "No stable feed. Confirm bootstrap.")
        else:
            self.check_previous(current)
        for name in PUBLIC_FILES:
            path = self.directory / name
            key = self.prefix + name
            store.put(key, path, immutable=True)
            verify_download(self.origin, key, path)
        # This page always follows the feed and never embeds the candidate version.
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "index.html"
            page.write_text(download_page(), encoding="utf-8")
            store.put("archivist/index.html", page)
            verify_download(self.origin, "archivist/index.html", page)
        store.put(INDEX, self.directory / "latest.json", etag=etag)


def verify_download(origin, key, path):
    conn = http.client.HTTPSConnection(origin.removeprefix("https://"), timeout=60)
    try:
        conn.request("GET", "/" + key, headers={"Cache-Control": "no-cache"})
        response = conn.getresponse()
        require(response.status == 200, f"Unexpected download status for {key}")
        require(digest(response, path.stat().st_size) == file_digest(path), f"Wrong bytes at {key}")
    finally:
        conn.close()


class S3:
    def __init__(self):
        self.bucket = os.environ["ARCHIVIST_RELEASE_BUCKET"]
        require(re.fullmatch(r"[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]", self.bucket), "Invalid bucket")

    def aws(self, action, key, *args):
        return subprocess.run(["aws", "s3api", action, "--bucket", self.bucket, "--key", key, *args],
                              capture_output=True, text=True, timeout=600)

    def current(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "latest.json"
            result = self.aws("get-object", INDEX, "--query", "ETag", "--output", "text", path)
            if result.returncode and "(NoSuchKey)" in result.stderr:
                return None, None
            result.check_returncode()
            etag = result.stdout.strip()
            require(re.fullmatch(r'"[0-9a-f]+(?:-[0-9]+)?"', etag), "Invalid ETag")
            return path.read_bytes(), etag

    def put(self, key, path, *, immutable=False, etag=None):
        condition = []
        if immutable or key == INDEX:
            condition = ["--if-match", etag] if etag else ["--if-none-match", "*"]
        content_type = {".html": "text/html; charset=utf-8", ".json": "application/json",
                        ".txt": "text/plain; charset=utf-8"}.get(path.suffix, "application/octet-stream")
        cache = "public, max-age=31536000, immutable" if immutable else "no-cache, must-revalidate"
        metadata = ["--metadata", "mac-installer=dmg"] if key == INDEX else []
        result = self.aws("put-object", key, "--body", path, "--cache-control", cache, *metadata,
                          "--content-type", content_type, *condition)
        # A retry may find a partially uploaded version. HTTPS verification still
        # requires the existing object to match every byte of this signed build.
        if immutable and "(PreconditionFailed)" in result.stderr:
            return
        result.check_returncode()


def read_notes(path):
    require(path.is_file() and not path.is_symlink(), "Use a reviewed release notes file")
    return notes(path.read_text(encoding="utf-8").strip()).encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["check", "sign", "verify", "publish", "live", "advance"])
    parser.add_argument("directory", type=Path)
    parser.add_argument("file", type=Path, nargs="?")
    args = parser.parse_args()
    release = Release(args.directory)
    if args.command in ("check", "sign", "advance") and not args.file:
        parser.error("Provide release notes for check/sign or the previous feed for advance")
    if args.command == "check":
        release.check_channel()
        read_notes(args.file)
    elif args.command == "sign":
        release.sign(args.file)
    elif args.command == "advance":
        release.check_previous(args.file.read_bytes())
    elif args.command == "live":
        release.verify_live()
    elif args.command == "verify":
        release.verify()
    else:
        require(os.environ.get("ARCHIVIST_PUBLISH_STABLE") == "true", "Publication is disabled")
        require(PRIVATE_KEY not in os.environ, "Keep signing credentials out of the publisher")
        release.publish(S3())


if __name__ == "__main__":
    main()
