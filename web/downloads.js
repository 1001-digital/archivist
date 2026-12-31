// Treat the feed as data. Package names and URL origins stay under site control.
const statusLine = document.querySelector("#release-status");
const desktop = matchMedia("(min-width: 700px)");
const platform = navigator.userAgentData?.platform || navigator.platform;
const primary = document.querySelector(".actions .cta");

function choosePlatform() {
  const mac = desktop.matches && /Mac/.test(platform) && navigator.maxTouchPoints < 2;
  const linux = desktop.matches && /Linux/.test(platform) && !/Android/.test(navigator.userAgent);
  document.querySelector("#primary-label").textContent =
    mac ? "Download for macOS" : linux ? "Download for Linux" : "Get the desktop app";
  primary.href = mac ? "#macos" : linux ? "#linux" : "#install";
}

async function loadDownloads() {
  statusLine.textContent = "Checking for the latest release…";
  const response = await fetch("/archivist/stable/latest.json", {
    cache: "no-cache", credentials: "omit", redirect: "error",
  });
  if (response.status === 404) {
    statusLine.textContent = "Public downloads are coming soon.";
    return;
  }
  if (!response.ok) throw new Error();
  const { schema, app, artifact, channel, release } = await response.json();
  if (schema !== 1 || app !== "art.1001.archivist" || artifact !== "archivist" || channel !== "stable"
      || typeof release?.version !== "string" || !/^\d{1,10}\.\d{1,10}\.\d{1,10}$/.test(release.version)
      || !release.version.split(".").every(part => Number(part) <= 4294967295 && String(Number(part)) === part)) {
    throw new Error();
  }
  const base = "/archivist/releases/" + release.version + "/";
  // Older releases only shipped ZIPs. Keep their links and instructions
  // usable until the stable channel has signed disk images for both Macs.
  if (response.headers.get("X-Archivist-Mac-Installer") !== "dmg") {
    for (const link of document.querySelectorAll("#macos a[data-file]")) {
      link.dataset.file = link.dataset.file.replace(/\.dmg$/, ".zip");
      const label = link.querySelector("small");
      label.textContent = label.textContent.replace(".dmg", ".zip");
    }
    document.querySelector("#mac-install").textContent =
      "Open the ZIP and drag Archivist into Applications. Open Archivist from there.";
  }
  for (const link of document.querySelectorAll("a[data-file]")) {
    link.href = base + link.dataset.file;
    link.removeAttribute("aria-disabled");
  }
  const verify = document.querySelector("#verify");
  verify.textContent = "Verify your download · v" + release.version;
  verify.href = "https://github.com/1001-digital/archivist/blob/v" + release.version + "/docs/verify.md";
  verify.hidden = false;
  statusLine.textContent = "Choose your operating system and processor.";
  choosePlatform();
  desktop.addEventListener("change", choosePlatform);
}

loadDownloads().catch(() => {
  statusLine.textContent = "Downloads are unavailable. Reload the page to try again.";
});
