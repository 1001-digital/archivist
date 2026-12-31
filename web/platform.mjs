export async function detectPlatform(nav) {
  const data = nav.userAgentData;
  const ua = nav.userAgent || "";
  const legacy = `${nav.platform || ""} ${ua}`;
  const unknown = { os: null, arch: null };
  if (data?.mobile || /\b(Android|iPhone|iPad|iPod|Mobile|Tablet|CrOS|Chrome OS|Windows|Win32)\b/i.test(legacy)) {
    return unknown;
  }

  const platform = data?.platform || legacy;
  const mac = /\b(MacIntel|Macintosh|Mac OS X|macOS)\b/i.test(platform);
  if (mac && nav.maxTouchPoints > 1) return unknown; // iPad requesting the desktop site.
  if (!mac && !/\bLinux\b/i.test(platform)) return unknown;
  if (/\b(i[3-6]86|armv[5-8]l)\b/i.test(legacy)) return unknown;

  const keys = ["architecture", "bitness"];
  if (mac) keys.push("platformVersion");
  let hints;
  try {
    hints = await data?.getHighEntropyValues?.(keys);
  } catch {
    // A browser may withhold hardware details even when it exposes the API.
  }

  if (mac && parseInt(hints?.platformVersion, 10) < 13) return unknown;
  if (hints?.bitness && hints.bitness !== "64") return unknown;
  const result = { os: mac ? "macos" : "linux", arch: null };
  const cpu = hints?.architecture;
  if (cpu) {
    if ((cpu === "arm" || cpu === "x86") && !hints.bitness) return result;
    if (["arm", "arm64", "aarch64"].includes(cpu)) result.arch = "arm64";
    else if (["x86", "amd64", "x86_64"].includes(cpu)) result.arch = "amd64";
    else return unknown;
  } else if (!mac) {
    // Macs can report Intel on Apple silicon. Chromium also freezes Linux
    // at x86_64, so only use that fallback with an explicit Firefox signal.
    if (/\bLinux (aarch64|arm64)\b/i.test(legacy)) result.arch = "arm64";
    else if (/\bFirefox\//i.test(ua) && /\bLinux (x86_64|amd64)\b/i.test(legacy)) result.arch = "amd64";
  }
  return result;
}
