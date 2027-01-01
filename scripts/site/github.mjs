// The updater requires one HTTPS origin and rejects redirects. Follow GitHub's
// release redirects here, without forwarding visitor headers or signed URLs.
const project = "https://github.com/1001-digital/archivist/releases/";
const hosts = new Set(["release-assets.githubusercontent.com", "objects.githubusercontent.com"]);
const noCache = { "Cache-Control": "no-store" };
const error = status => new Response(null, { status, headers: noCache });

async function asset(path, headers = {}, method = "GET") {
  let url = new URL(path, project);
  for (let hop = 0; hop < 4; hop++) {
    if (url.protocol !== "https:" || url.port || url.username || url.password ||
        !(url.href.startsWith(project + "download/v") || hosts.has(url.hostname) ||
          url.href === project + "latest/download/latest.json")) throw Error("Unexpected release URL");
    const result = await fetch(url, {
      method, redirect: "manual",
      headers: { "User-Agent": "Archivist-releases", "Accept-Encoding": "identity", ...headers },
    });
    if (![301, 302, 303, 307, 308].includes(result.status)) return result;
    await result.body?.cancel();
    url = new URL(result.headers.get("Location"), url);
  }
  throw Error("Too many release redirects");
}

async function small(response, limit) {
  if (response.status !== 200 || !response.body) throw Error("Missing metadata");
  const bytes = new Uint8Array(limit);
  let length = 0;
  for await (const chunk of response.body) {
    if (length + chunk.byteLength > limit) throw Error("Oversized metadata");
    bytes.set(chunk, length);
    length += chunk.byteLength;
  }
  return bytes.subarray(0, length);
}

async function stable(request, publicKey) {
  const response = await asset("latest/download/latest.json");
  if (response.status === 404) return error(404);
  const bytes = await small(response, 65536);
  const decode = new TextDecoder("utf-8", { fatal: true });
  const doc = JSON.parse(decode.decode(bytes));
  const version = doc.release?.version;
  if (doc.schema !== 1 || doc.app !== "art.1001.archivist" || doc.artifact !== "archivist" ||
      doc.channel !== "stable" || typeof version !== "string" ||
      !/^\d{1,10}\.\d{1,10}\.\d{1,10}$/.test(version)) throw Error("Invalid release");

  // Verify the exact feed, including the release notes, before the website or
  // a client sees it. The app also verifies its own downloaded Rune target.
  const base = "download/v" + version + "/";
  const [sums, signature] = await Promise.all([
    asset(base + "SHA256SUMS").then(r => small(r, 4096)),
    asset(base + "SHA256SUMS.sig").then(r => small(r, 64)),
  ]);
  const key = await crypto.subtle.importKey("raw", Uint8Array.from(atob(publicKey), c => c.charCodeAt(0)),
    "Ed25519", false, ["verify"]);
  if (!await crypto.subtle.verify("Ed25519", key, signature, sums)) throw Error("Bad signature");
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  const hex = Array.from(hash, byte => byte.toString(16).padStart(2, "0")).join("");
  const lines = decode.decode(sums).split("\n");
  if (!lines.includes(hex + "  latest.json")) throw Error("Feed changed");
  // A deployment may precede the first DMG release. Only advertise disk
  // images when both architectures are present in this signed checksum list.
  const hasImages = ["arm64", "amd64"].every(arch =>
    lines.some(line => /^[a-f0-9]{64}/.test(line) && line.slice(64) === "  archivist-macos-" + arch + ".dmg")
  );
  return new Response(request.method === "HEAD" ? null : bytes, {
    headers: { ...noCache, "Content-Type": "application/json", "X-Content-Type-Options": "nosniff",
      "X-Archivist-Mac-Installer": hasImages ? "dmg" : "zip" },
  });
}

export async function githubDownload(request, key, publicKey, archive) {
  try {
    if (key === "archivist/stable/latest.json") return await stable(request, publicKey);
    const [, , version, filename] = key.split("/");
    const headers = {};
    if (archive && request.method === "GET" && request.headers.has("Range")) {
      const range = request.headers.get("Range");
      if (!/^bytes=(?:\d+-\d*|-\d+)$/.test(range)) return error(416);
      headers.Range = range;
      if (request.headers.has("If-Range")) headers["If-Range"] = request.headers.get("If-Range");
    }
    const result = await asset("download/v" + version + "/" + filename, headers, request.method);
    if (result.status === 404) return error(404);
    if (result.status === 416) {
      await result.body?.cancel();
      const invalid = error(416);
      const range = result.headers.get("Content-Range");
      if (/^bytes \*\/\d+$/.test(range)) invalid.headers.set("Content-Range", range);
      return invalid;
    }
    if (result.status !== 200 && !(headers.Range && result.status === 206)) return error(502);
    const out = new Headers({
      "Cache-Control": "public, max-age=31536000, immutable",
      "Content-Type": filename === "latest.json" ? "application/json" : "application/octet-stream",
      "X-Content-Type-Options": "nosniff",
    });
    if (archive) out.set("Content-Disposition", 'attachment; filename="' + filename + '"');
    for (const name of ["Content-Range", "Content-Length", "Accept-Ranges", "ETag", "Last-Modified"]) {
      if (result.headers.has(name)) out.set(name, result.headers.get(name));
    }
    return new Response(result.body, { status: result.status, headers: out });
  } catch {
    // Network errors may include a temporary GitHub URL. Keep them private.
    return error(502);
  }
}

// Display only. The signed stable feed remains the source for installer links.
export async function githubChangelog(method) {
  try {
    const response = await fetch("https://api.github.com/repos/1001-digital/archivist/releases", {
      headers: { "User-Agent": "Archivist-releases", Accept: "application/vnd.github+json" },
      cf: { cacheEverything: true, cacheTtlByStatus: { "200": 300, "400-599": -1 } },
    });
    if (!response.ok) return error(502);
    const releases = (await response.json())
      .filter(r => !r.draft && !r.prerelease && /^v\d+\.\d+\.\d+$/.test(r.tag_name)
        && Number.isFinite(Date.parse(r.published_at)))
      .sort((a, b) => Date.parse(b.published_at) - Date.parse(a.published_at))
      .slice(0, 10)
      .map(({ tag_name, published_at, body }) => ({
        tag: tag_name,
        published: published_at,
        notes: (body ?? "").replace(/^Archivist \d+\.\d+\.\d+\s*(?:\n|$)/, "").trim(),
      }));
    return new Response(method === "HEAD" ? null : JSON.stringify(releases), {
      headers: { "Content-Type": "application/json", "Cache-Control": "public, max-age=60" },
    });
  } catch {
    return error(502);
  }
}
