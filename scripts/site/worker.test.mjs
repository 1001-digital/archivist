import assert from "node:assert/strict";
import test from "node:test";
import worker from "./worker.mjs";

const origin = "https://archivist.1001.digital";
const feed = "/archivist/stable/latest.json";
const version = "/archivist/releases/1.2.3/";
const archive = version + "archivist-linux-arm64.tar.zst";
const bytes = Uint8Array.of(0, 1, 2, 255);

function fetchPath(path, RELEASES, init) {
  return worker.fetch(new Request(origin + path, init), { RELEASES });
}

function metadata() {
  return {
    size: bytes.length,
    httpEtag: '"abcd"',
    uploaded: new Date("2026-01-01T00:00:00Z"),
    writeHttpMetadata(headers) {
      headers.set("Content-Type", "application/octet-stream");
      headers.set("Cache-Control", "public, max-age=31536000, immutable");
    },
  };
}

test("the landing page and ordinary paths use the original assets request", async () => {
  for (const path of ["/", "/assets/mark.svg", "/archivist-other"]) {
    const request = new Request(origin + path);
    const ASSETS = { fetch(input) { assert.equal(input, request); return new Response("site"); } };
    const response = await worker.fetch(request, { ASSETS, RELEASES: {} });
    assert.equal(await response.text(), "site");
  }
});

test("only the download page redirects to the install section before binding R2", async () => {
  for (const path of ["/archivist", "/archivist/"]) {
    const response = await fetchPath(path);
    assert.equal(response.status, 302);
    assert.equal(response.headers.get("Location"), origin + "/#install");
  }
  for (const path of ["/archivist/index.html", feed, archive]) {
    const response = await fetchPath(path);
    assert.equal(response.status, 404);
    assert.equal(response.headers.get("Location"), null);
    assert.equal(response.headers.get("Cache-Control"), "no-store");
  }
});

test("the standalone page has a trailing slash for relative links, objects have exact keys", async () => {
  const redirect = await fetchPath("/archivist", {});
  assert.equal(redirect.status, 302);
  assert.equal(redirect.headers.get("Location"), origin + "/archivist/");
  const files = [
    "archivist-macos-amd64.zip", "archivist-macos-arm64.zip",
    "archivist-macos-amd64.dmg", "archivist-macos-arm64.dmg",
    "archivist-linux-amd64.tar.gz", "archivist-linux-arm64.tar.gz",
    "archivist-linux-amd64.tar.zst", "archivist-linux-arm64.tar.zst",
    "NOTES.txt", "latest.json", "archivist.pem", "SHA256SUMS", "SHA256SUMS.sig",
  ];
  for (const path of ["/archivist/", "/archivist/index.html", feed, ...files.map(name => version + name)]) {
    const response = await fetchPath(path, {
      get(key, options) {
        assert.equal(key, path === "/archivist/" ? "archivist/index.html" : path.slice(1));
        assert.equal(options.range, undefined);
        return { ...metadata(), range: { offset: 0, length: bytes.length }, body: new Response(bytes).body };
      },
    });
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("Location"), null);
    assert.equal(response.headers.get("Content-Length"), "4");
    assert.deepEqual(new Uint8Array(await response.arrayBuffer()), bytes);
  }
});

test("R2 advertises DMGs only after the stable object is promoted", async () => {
  for (const format of ["dmg", "zip"]) {
    const customMetadata = format === "dmg" ? { "mac-installer": "dmg" } : undefined;
    const response = await fetchPath(feed, { get: () => ({ ...metadata(), customMetadata, body: bytes }) });
    assert.equal(response.headers.get("X-Archivist-Mac-Installer"), format);
  }
});

test("reject private keys, invalid versions and writes before accessing either binding", async () => {
  for (const path of [
    "/archivist/secrets", "/archivist/stable/NOTES.txt", "/archivist//index.html",
    version + "archivist-macos-arm64.dmg.sha256", version + "archivist-macos-x86_64.dmg",
    version + "latest.json.bak", version + "archivist.pem/private", version + "%4EOTES.txt",
    ...["1.2", "1.02.3", "0.1.0-beta", "4294967296.0.0"].map(v => `/archivist/releases/${v}/NOTES.txt`),
  ]) {
    assert.equal((await fetchPath(path, {})).status, 404, path);
  }
  for (const method of ["POST", "PUT", "DELETE"]) {
    const response = await fetchPath(archive, {}, { method });
    assert.equal(response.status, 405);
    assert.equal(response.headers.get("Allow"), "GET, HEAD");
  }
  assert.equal((await fetchPath(feed, { get: () => null })).status, 404);
});

test("HEAD uses metadata only and preserves the publisher's headers", async () => {
  const response = await fetchPath(archive, { head: metadata }, { method: "HEAD" });
  assert.equal(response.status, 200);
  assert.equal(response.body, null);
  assert.equal(response.headers.get("ETag"), '"abcd"');
  assert.equal(response.headers.get("Last-Modified"), metadata().uploaded.toUTCString());
  assert.equal(response.headers.get("Content-Type"), "application/octet-stream");
  assert.equal(response.headers.get("Cache-Control"), "public, max-age=31536000, immutable");
  assert.equal(response.headers.get("Accept-Ranges"), "bytes");
  assert.equal(response.headers.get("Content-Length"), "4");
});

test("package ranges stream only the bytes R2 returned", async () => {
  const response = await fetchPath(archive, {
    get(key, { range }) {
      assert.equal(range.get("Range"), "bytes=-2");
      return { ...metadata(), range: { offset: 2, length: 2 }, body: new Response(bytes.slice(2)).body };
    },
  }, { headers: { Range: "bytes=-2" } });
  assert.equal(response.status, 206);
  assert.equal(response.headers.get("Content-Range"), "bytes 2-3/4");
  assert.equal(response.headers.get("Content-Length"), "2");
  assert.deepEqual(new Uint8Array(await response.arrayBuffer()), bytes.slice(2));
});

test("If-Range requires the same package before resuming the download", async () => {
  const bucket = {
    head: metadata,
    get(key, { range }) {
      if (!range) return { ...metadata(), body: bytes };
      return { ...metadata(), range: { offset: 1, length: 3 }, body: bytes.slice(1) };
    },
  };
  for (const [validator, status] of [['"abcd"', 206], ['"old"', 200]]) {
    const response = await fetchPath(archive, bucket, { headers: { Range: "bytes=1-", "If-Range": validator } });
    assert.equal(response.status, status);
    assert.deepEqual(new Uint8Array(await response.arrayBuffer()), status === 206 ? bytes.slice(1) : bytes);
  }
});

test("out of bounds R2 byte ranges return 416 with the full size", async () => {
  const response = await fetchPath(archive, {
    get() { throw new Error("Requested Range Not Satisfiable (10039)"); },
    head: metadata,
  }, { headers: { Range: "bytes=4-" } });
  assert.equal(response.status, 416);
  assert.equal(response.headers.get("Content-Range"), "bytes */4");
  assert.equal(response.body, null);
});

test("the changelog lists published stable versions newest first without exposing asset metadata", async t => {
  const first = {
    tag_name: "v1.0.0", published_at: "2026-01-01T12:00:00Z",
    body: "Archivist 1.0.0\r\n\r\nFirst release.", assets: [{ name: "installer" }],
  };
  t.mock.method(globalThis, "fetch", async () => Response.json([
    first,
    { ...first, draft: true },
    { ...first, prerelease: true },
    { ...first, tag_name: "nightly" },
    { ...first, tag_name: "v1.0.1", published_at: "2026-01-02T12:00:00Z", body: "A fix." },
  ]));
  const path = "/archivist/changelog.json";
  const response = await fetchPath(path);
  assert.deepEqual(await response.json(), [
    { tag: "v1.0.1", published: "2026-01-02T12:00:00Z", notes: "A fix." },
    { tag: "v1.0.0", published: first.published_at, notes: "First release." },
  ]);
  assert.equal((await fetchPath(path, undefined, { method: "HEAD" })).body, null);
  assert.equal((await fetchPath(path, undefined, { method: "POST" })).status, 405);
  assert.equal((await fetchPath(path, {})).status, 404);
});

test("changelog failures are not cached", async t => {
  t.mock.method(globalThis, "fetch", async () => new Response(null, { status: 429 }));
  const response = await fetchPath("/archivist/changelog.json");
  assert.equal(response.status, 502);
  assert.equal(response.headers.get("Cache-Control"), "no-store");
});
