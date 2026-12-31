import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import test from "node:test";
import worker from "./worker.mjs";

const origin = "https://archivist.1001.digital/archivist/";
const stable = "stable/latest.json";
const filename = "archivist-macos-arm64.dmg";
const archive = "releases/1.2.3/" + filename;
const releases = "https://github.com/1001-digital/archivist/releases/";
const latest = releases + "latest/download/latest.json";
const version = releases + "download/v1.2.3/";
const assets = "https://release-assets.githubusercontent.com/github-production-release-asset/";
const temporary = name => assets + name + "?sig=temporary";
const bytes = Uint8Array.of(0, 1, 2, 255);
const visitor = { Cookie: "private", Authorization: "private", "CF-Connecting-IP": "192.0.2.1" };

function release(t, installers = []) {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  const key = Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url").toString("base64");
  const feed = JSON.stringify({
    schema: 1, app: "art.1001.archivist", artifact: "archivist", channel: "stable", sequence: 42,
    release: { version: "1.2.3", notes: "Faster previews", rollout_percent: 100, targets: {} },
  }) + "\n";
  const sums = createHash("sha256").update(feed).digest("hex") + "  latest.json\n" +
    installers.map(name => createHash("sha256").update(bytes).digest("hex") + "  " + name + "\n").join("");
  const files = {
    "latest.json": feed,
    SHA256SUMS: sums,
    "SHA256SUMS.sig": sign(null, Buffer.from(sums), privateKey),
    [filename]: bytes,
  };
  const calls = [];
  t.mock.method(globalThis, "fetch", async (input, init) => {
    const request = new Request(input, init);
    calls.push(request);
    const url = request.url;
    if (url === latest) return Response.redirect(version + "latest.json", 302);
    if (url.startsWith(version)) return Response.redirect(temporary(url.slice(version.length)), 302);
    const name = Object.keys(files).find(name => url === temporary(name));
    if (!name) return new Response(null, { status: 404 });
    const file = files[name];
    if (typeof file === "function") return file(request);
    return new Response(request.method === "HEAD" ? null : file, {
      headers: { "Content-Length": String(file.length), "Set-Cookie": "private", Location: url },
    });
  });
  function get(path, headers = {}, method = "GET") {
    const request = new Request(origin + path, { method, headers: { ...visitor, ...headers } });
    return worker.fetch(request, { ARCHIVIST_UPDATE_PUBLIC_KEY: key });
  }
  return { calls, files, get };
}

function checkHeaders(calls, response, allowed = {}) {
  for (const request of calls) {
    assert.equal(request.redirect, "manual");
    assert.deepEqual(Object.fromEntries(request.headers), {
      "accept-encoding": "identity", "user-agent": "Archivist-releases", ...allowed,
    });
  }
  assert.equal(response.headers.get("Location"), null);
  assert.equal(response.headers.get("Set-Cookie"), null);
}

function checkError(response, status) {
  assert.equal(response.status, status);
  assert.equal(response.headers.get("Cache-Control"), "no-store");
  assert.equal(response.headers.get("Location"), null);
  assert.equal(response.body, null);
}

test("the stable alias verifies the signed checksum list for both GET and HEAD", async t => {
  const { calls, files, get } = release(t);
  for (const method of ["GET", "HEAD"]) {
    calls.length = 0;
    const response = await get(stable, { Range: "bytes=0-1" }, method);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("Content-Type"), "application/json");
    assert.equal(response.headers.get("Cache-Control"), "no-store");
    if (method === "HEAD") assert.equal(response.body, null);
    else assert.equal(await response.text(), files["latest.json"]);
    assert.deepEqual(calls.map(r => r.url).slice(0, 3), [latest, version + "latest.json", temporary("latest.json")]);
    assert.deepEqual(calls.slice(3).map(r => r.url).sort(), [
      version + "SHA256SUMS", version + "SHA256SUMS.sig", temporary("SHA256SUMS"), temporary("SHA256SUMS.sig"),
    ].sort());
    assert.ok(calls.every(r => r.method === "GET"));
    checkHeaders(calls, response);
  }
});

test("stable installer format follows signed checksums without changing the Rune feed", async t => {
  const intel = "archivist-macos-amd64.dmg";
  for (const [names, format] of [[[], "zip"], [[filename], "zip"], [[filename, intel], "dmg"]]) {
    await t.test(names.join(", ") || "legacy release", async context => {
      const { get, files } = release(context, names);
      const response = await get(stable);
      assert.equal(response.headers.get("X-Archivist-Mac-Installer"), format);
      assert.equal(await response.text(), files["latest.json"]);
      files.SHA256SUMS += "0".repeat(64) + "  " + intel + "\n";
      checkError(await get(stable), 502);
    });
  }
});

test("invalid signatures, edited release notes and missing verification files fail closed", async t => {
  const { files, get } = release(t);
  files["SHA256SUMS.sig"][0] ^= 1;
  checkError(await get(stable), 502);
  files["SHA256SUMS.sig"][0] ^= 1;
  const original = files["latest.json"];
  files["latest.json"] = original.replace("Faster", "Changed");
  checkError(await get(stable), 502);
  files["latest.json"] = original;
  delete files.SHA256SUMS;
  checkError(await get(stable), 502);
});

test("the stable alias rejects oversized feeds and unrelated releases before fetching checksums", async t => {
  const { calls, files, get } = release(t);
  const feed = files["latest.json"];
  for (const invalid of [feed.padEnd(65537), feed.replace("art.1001.archivist", "another.app")]) {
    calls.length = 0;
    files["latest.json"] = invalid;
    checkError(await get(stable), 502);
    assert.equal(calls.length, 3);
  }
});

test("an untrusted redirect is rejected before contacting its destination", async t => {
  const { calls, files, get } = release(t);
  for (const url of ["https://example.org/file", "http://release-assets.githubusercontent.com/file",
    "https://github.com/unrelated/project/releases/download/v1.2.3/file", assets.replace(".com/", ".com:8080/")]) {
    calls.length = 0;
    files[filename] = () => Response.redirect(url, 307);
    checkError(await get(archive), 502);
    assert.deepEqual(calls.map(r => r.url), [version + filename, temporary(filename)]);
  }
});

test("versioned package GET and HEAD hide signed asset URLs and visitor headers", async t => {
  const { calls, get } = release(t);
  for (const method of ["GET", "HEAD"]) {
    calls.length = 0;
    const response = await get(archive, method === "HEAD" ? { Range: "bytes=2-" } : {}, method);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("Content-Length"), "4");
    assert.equal(response.headers.get("Content-Disposition"), 'attachment; filename="' + filename + '"');
    assert.equal(response.headers.get("Cache-Control"), "public, max-age=31536000, immutable");
    if (method === "HEAD") assert.equal(response.body, null);
    else assert.deepEqual(new Uint8Array(await response.arrayBuffer()), bytes);
    assert.deepEqual(calls.map(r => r.url), [version + filename, temporary(filename)]);
    assert.ok(calls.every(r => r.method === method));
    checkHeaders(calls, response);
  }
});

test("resuming a package passes only the range and validator through each redirect", async t => {
  const { calls, files, get } = release(t);
  checkError(await get(archive, { Range: "bytes=0-1,2-3" }), 416);
  assert.equal(calls.length, 0);
  const range = { range: "bytes=2-", "if-range": '"abcd"' };
  files[filename] = () => new Response(bytes.slice(2), {
    status: 206, headers: { "Content-Range": "bytes 2-3/4", "Content-Length": "2", ETag: '"abcd"' },
  });
  const response = await get(archive, range);
  assert.equal(response.status, 206);
  assert.equal(response.headers.get("Content-Range"), "bytes 2-3/4");
  assert.equal(response.headers.get("Content-Length"), "2");
  assert.equal(response.headers.get("ETag"), '"abcd"');
  assert.deepEqual(new Uint8Array(await response.arrayBuffer()), bytes.slice(2));
  checkHeaders(calls, response, range);
});

test("an unsatisfiable GitHub range reports the file size without the upstream diagnostics", async t => {
  const { calls, files, get } = release(t);
  files[filename] = request => new Response(request.url, {
    status: 416, headers: {
      "Content-Range": "bytes */4", "Content-Length": String(request.url.length),
      "Set-Cookie": "private", Location: request.url,
    },
  });
  const range = { range: "bytes=4-" };
  const response = await get(archive, range);
  checkError(response, 416);
  checkHeaders(calls, response, range);
  assert.equal(response.headers.get("Content-Range"), "bytes */4");
  assert.equal(response.headers.get("Content-Length"), null);
  files[filename] = request => new Response(null, { status: 416, headers: { "Content-Range": request.url } });
  assert.equal((await get(archive, range)).headers.get("Content-Range"), null);
});

test("missing releases return 404 and upstream failures do not expose GitHub diagnostics", async t => {
  const { files, get } = release(t);
  delete files["latest.json"];
  checkError(await get(stable), 404);
  delete files[filename];
  checkError(await get(archive), 404);
  files[filename] = () => new Response("private failure", { status: 503 });
  checkError(await get(archive), 502);
  files[filename] = () => new Response(bytes.slice(2), { status: 206 });
  checkError(await get(archive), 502);
  files[filename] = request => { throw Error(request.url); };
  checkError(await get(archive), 502);
});
