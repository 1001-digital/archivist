// Treat the feed as data. Package names and URL origins stay under site control.
const statusLine = document.querySelector("#release-status");
const primary = document.querySelector(".actions .cta");
// Detection is optional. Slow or blocked hints must never hold up the download list.
const platform = import("./platform.mjs")
  .then(({ detectPlatform }) => detectPlatform(navigator))
  .catch(() => null);

function suggestDownload({ os, arch }) {
  const section = document.getElementById(os);
  const label = document.querySelector("#primary-label");
  const match = arch && section.querySelector(`a[href][data-file^="archivist-${os}-${arch}."]`);
  if (!match) {
    label.textContent = os === "macos" ? "Choose a Mac download" : "Choose a Linux download";
    primary.href = "#" + os;
    section.querySelector(".processor-help").hidden = false;
    return;
  }

  // Reuse the enabled link so the release version and DMG/ZIP choice stay in sync.
  primary.href = match.href;
  primary.download = match.dataset.file;
  label.textContent = match.getAttribute("aria-label");
  const badge = document.createElement("span");
  badge.id = "recommended";
  badge.textContent = "Recommended";
  match.querySelector("img").before(badge);
  match.setAttribute("aria-describedby", badge.id);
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

  const device = await platform;
  if (device?.os) suggestDownload(device);
}

loadDownloads().catch(() => {
  statusLine.textContent = "Downloads are unavailable. Reload the page to try again.";
});
