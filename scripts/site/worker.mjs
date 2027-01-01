import { githubDownload, githubChangelog } from "./github.mjs";
import { evmRequest } from "./evm.mjs";

// Mirror PUBLIC_FILES and stable() in scripts/release/release.py. The release
// bucket may also contain private objects. Never list it or pass through keys.
const packages = new Set([
  "archivist-macos-amd64.dmg",
  "archivist-macos-arm64.dmg",
  "archivist-macos-amd64.zip",
  "archivist-macos-arm64.zip",
  "archivist-linux-amd64.tar.gz",
  "archivist-linux-arm64.tar.gz",
  "archivist-linux-amd64.tar.zst",
  "archivist-linux-arm64.tar.zst",
]);
const files = new Set([...packages, "NOTES.txt", "latest.json", "archivist.pem", "SHA256SUMS", "SHA256SUMS.sig"]);
const index = "archivist/index.html";

function isPublicObject(key) {
  if (key === index || key === "archivist/stable/latest.json") return true;
  const match = /^archivist\/releases\/(\d{1,10}\.\d{1,10}\.\d{1,10})\/([^/]+)$/.exec(key);
  return match && files.has(match[2]) && match[1].split(".").every(
    part => Number(part) <= 4294967295 && String(Number(part)) === part,
  );
}

function missing() {
  return new Response(null, { status: 404, headers: { "Cache-Control": "no-store" } });
}

async function download(request, bucket, key) {
  const head = request.method === "HEAD";
  const archive = packages.has(key.split("/").pop());
  let range = archive && !head && request.headers.has("Range");
  if (range && request.headers.has("If-Range")) {
    // Only immutable packages support resumed downloads.
    const meta = await bucket.head(key);
    if (!meta) return missing();
    const validator = request.headers.get("If-Range");
    range = validator === meta.httpEtag || validator === meta.uploaded.toUTCString();
  }
  let object;
  try {
    const options = range ? { range: request.headers } : {};
    object = head ? await bucket.head(key) : await bucket.get(key, options);
  } catch (error) {
    if (!range || !error.message?.endsWith("(10039)")) throw error;
    const meta = await bucket.head(key);
    if (!meta) return missing();
    return new Response(null, {
      status: 416,
      headers: { "Content-Range": `bytes */${meta.size}`, "Cache-Control": "no-store" },
    });
  }
  if (!object) return missing();

  const headers = new Headers();
  object.writeHttpMetadata(headers);
  headers.set("ETag", object.httpEtag);
  headers.set("Last-Modified", object.uploaded.toUTCString());
  headers.set("Content-Length", object.size);
  headers.set("X-Content-Type-Options", "nosniff");
  if (archive) {
    headers.set("Accept-Ranges", "bytes");
    headers.set("Content-Disposition", 'attachment; filename="' + key.split("/").pop() + '"');
  }
  if (key === "archivist/stable/latest.json") {
    headers.set("X-Archivist-Mac-Installer", object.customMetadata?.["mac-installer"] === "dmg" ? "dmg" : "zip");
  }
  // R2 can report a range spanning the entire object, even on a normal GET.
  if (range && object.range?.length < object.size) {
    const { offset, length } = object.range;
    headers.set("Content-Length", length);
    headers.set("Content-Range", `bytes ${offset}-${offset + length - 1}/${object.size}`);
    return new Response(object.body, { status: 206, headers });
  }
  return new Response(head ? null : object.body, { headers });
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path === "/evm" || path.startsWith("/evm/")) return evmRequest(request, env);
    if (path !== "/archivist" && !path.startsWith("/archivist/")) return env.ASSETS.fetch(request);
    if (request.method !== "GET" && request.method !== "HEAD") {
      return new Response(null, { status: 405, headers: { Allow: "GET, HEAD" } });
    }
    if (path === "/archivist" || (path === "/archivist/" && !env.RELEASES)) {
      return Response.redirect(new URL(env.RELEASES ? "/archivist/" : "/#install", url), 302);
    }
    if (path === "/archivist/changelog.json" && !env.RELEASES) return githubChangelog(request.method);
    const key = path === "/archivist/" ? index : path.slice(1);
    if (!isPublicObject(key)) return missing();
    if (env.RELEASES) return download(request, env.RELEASES, key);
    if (!env.ARCHIVIST_UPDATE_PUBLIC_KEY || key === index) return missing();
    return githubDownload(request, key, env.ARCHIVIST_UPDATE_PUBLIC_KEY, packages.has(key.split("/").pop()));
  },
};
