import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const web = new URL("../../web/", import.meta.url);
const head = readFileSync(new URL("index.html", web), "utf8").split("</head>")[0];
const meta = Object.fromEntries(
  Array.from(head.matchAll(/<meta (?:name|property)="([^"]+)" content="([^"]+)"/g), match => [match[1], match[2]]),
);

function pngSize(file) {
  const png = readFileSync(new URL(file, web));
  assert.equal(png.toString("hex", 0, 8), "89504e470d0a1a0a");
  return [png.readUInt32BE(16), png.readUInt32BE(20)];
}

test("crawlers get the canonical page and large preview without JavaScript", () => {
  const url = "https://archivist.1001.digital/";
  assert.ok(head.includes(`<link rel="canonical" href="${url}">`));
  assert.equal(meta["og:url"], url);
  assert.equal(meta["og:type"], "website");
  assert.equal(meta["twitter:card"], "summary_large_image");
  for (const prefix of ["og", "twitter"]) {
    assert.equal(meta[`${prefix}:title`], head.match(/<title>(.+)<\/title>/)[1]);
    assert.equal(meta[`${prefix}:description`], meta.description);
    assert.equal(meta[`${prefix}:image`], url + "og.png");
    assert.ok(meta[`${prefix}:image:alt`]?.includes("Archivist"));
  }
  assert.equal(meta["og:image:type"], "image/png");
  const size = pngSize("og.png");
  assert.deepEqual(size, [1200, 630]);
  assert.deepEqual(size, [Number(meta["og:image:width"]), Number(meta["og:image:height"])]);
});

test("the Apple touch icon matches its advertised dimensions", () => {
  assert.match(head, /<link rel="apple-touch-icon" sizes="180x180" href="\/apple-touch-icon.png">/);
  assert.deepEqual(pngSize("apple-touch-icon.png"), [180, 180]);
});

test("the Worker, verification guide and website pin the same release key", async () => {
  const { createHash, createPublicKey } = await import("node:crypto");
  const key = createPublicKey(readFileSync(new URL("../docs/archivist.pem", web)));
  const fingerprint = createHash("sha256").update(key.export({ type: "spki", format: "der" })).digest("hex");
  const config = JSON.parse(readFileSync(new URL("../wrangler.jsonc", web), "utf8"));
  assert.equal(key.asymmetricKeyType, "ed25519");
  assert.equal(config.vars.ARCHIVIST_UPDATE_PUBLIC_KEY,
    Buffer.from(key.export({ format: "jwk" }).x, "base64url").toString("base64"));
  for (const file of ["release-key.txt", "../docs/verify.md"]) {
    assert.ok(readFileSync(new URL(file, web), "utf8").includes(fingerprint));
  }
});
