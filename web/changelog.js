async function loadChangelog() {
  const response = await fetch("/archivist/changelog.json", { credentials: "omit" });
  if (!response.ok) throw new Error();
  const releases = await response.json();
  const list = document.querySelector("#changelog");
  if (!releases.length) {
    list.textContent = "No public releases yet.";
    return;
  }
  const date = new Intl.DateTimeFormat("en-US", { dateStyle: "medium", timeZone: "UTC" });
  for (const { tag, published, notes } of releases) {
    const details = document.createElement("details");
    details.open = !list.childElementCount;
    const summary = document.createElement("summary");
    const time = document.createElement("time");
    time.dateTime = published;
    time.textContent = date.format(new Date(published));
    summary.append(tag, time);
    const text = document.createElement("p");
    text.textContent = notes;
    const link = document.createElement("a");
    link.href = "https://github.com/1001-digital/archivist/releases/tag/" + tag;
    link.textContent = "View " + tag + " on GitHub ↗";
    details.append(summary, text, link);
    list.append(details);
  }
}

loadChangelog().catch(() => {
  document.querySelector("#changelog").textContent = "Release notes are temporarily unavailable.";
});
