import assert from "node:assert/strict";
import test from "node:test";
import { detectPlatform } from "../../web/platform.mjs";

const mac = {
  platform: "MacIntel", maxTouchPoints: 0,
  userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
};
const linux = {
  platform: "Linux x86_64",
  userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
};

function hints(platform, architecture, bitness = "64", platformVersion = "13.0.0") {
  const values = { architecture, bitness, platformVersion };
  return {
    platform, mobile: false,
    async getHighEntropyValues(keys) {
      return { platform, mobile: false, ...Object.fromEntries(keys.map(key => [key, values[key]])) };
    },
  };
}

test("client hints distinguish both processors even with reduced desktop user agents", async () => {
  for (const [platform, os, nav] of [["macOS", "macos", mac], ["Linux", "linux", linux]]) {
    for (const [cpu, arch] of [["arm", "arm64"], ["x86", "amd64"]]) {
      const result = await detectPlatform({ ...nav, userAgentData: hints(platform, cpu) });
      assert.deepEqual(result, { os, arch }, platform + " " + cpu);
    }
  }
});

test("MacIntel and Intel Mac OS X alone cannot distinguish Apple silicon from Intel", async () => {
  assert.deepEqual(await detectPlatform(mac), { os: "macos", arch: null });
});

test("incomplete hints keep both choices and unsupported processors get no recommendation", async () => {
  const partial = { ...linux, userAgentData: hints("Linux", "arm", "") };
  const unsupported = { ...linux, userAgentData: hints("Linux", "riscv64") };
  assert.deepEqual(await detectPlatform(partial), { os: "linux", arch: null });
  assert.deepEqual(await detectPlatform(unsupported), { os: null, arch: null });
});

test("Firefox on Linux reports the processor without client hints", async () => {
  for (const [cpu, arch] of [["aarch64", "arm64"], ["x86_64", "amd64"]]) {
    const nav = {
      platform: "Linux " + cpu,
      userAgent: `Mozilla/5.0 (X11; Linux ${cpu}; rv:130.0) Gecko/20100101 Firefox/130.0`,
    };
    assert.deepEqual(await detectPlatform(nav), { os: "linux", arch });
  }
});

test("Chrome's reduced Linux x86_64 string is ambiguous when hints are denied", async () => {
  const userAgentData = {
    platform: "Linux", mobile: false,
    async getHighEntropyValues() { throw new Error("Permission denied"); },
  };
  assert.deepEqual(await detectPlatform(linux), { os: "linux", arch: null });
  assert.deepEqual(await detectPlatform({ ...linux, userAgentData }), { os: "linux", arch: null });
});

test("32-bit systems and known macOS versions below 13 get no suggestion", async () => {
  const x86 = { ...linux, userAgentData: hints("Linux", "x86", "32") };
  const olderMac = { ...mac, userAgentData: hints("macOS", "arm", "64", "12.7.6") };
  assert.deepEqual(await detectPlatform(x86), { os: null, arch: null });
  assert.deepEqual(await detectPlatform(olderMac), { os: null, arch: null });
});

test("mobile devices, unsupported desktops and missing hints get no suggestion", async () => {
  const devices = {
    "desktop-mode iPad": { ...mac, maxTouchPoints: 5 },
    Android: { platform: "Linux armv8l", userAgent: "Mozilla/5.0 (Linux; Android 14) Mobile" },
    "mobile hints": { ...linux, userAgentData: { ...hints("Linux", "arm"), mobile: true } },
    "Chrome OS": { platform: "Linux x86_64", userAgent: "Mozilla/5.0 (X11; CrOS x86_64 15886.0.0)" },
    Windows: { platform: "Win32", userAgentData: hints("Windows", "x86") },
    unknown: {},
  };
  for (const [name, nav] of Object.entries(devices)) {
    assert.deepEqual(await detectPlatform(nav), { os: null, arch: null }, name);
  }
});
