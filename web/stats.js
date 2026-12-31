const statsDialog = document.querySelector("#stats-dialog");
const enlarge = document.querySelector('[aria-controls="stats-dialog"]');

if (typeof statsDialog.showModal === "function") {
  enlarge.hidden = false;
  enlarge.addEventListener("click", () => {
    const slot = statsDialog.querySelector(".preview-slot");
    if (!slot.firstElementChild) {
      const preview = document.querySelector(".stats-window .stats-preview").cloneNode(true);
      preview.removeAttribute("aria-hidden");
      slot.append(preview);
    }
    statsDialog.showModal();
    statsDialog.querySelector(".stats-scroll").scrollTo(0, 0);
  });
  statsDialog.querySelector("button").addEventListener("click", () => statsDialog.close());
  statsDialog.addEventListener("close", () => enlarge.focus({ preventScroll: true }));
  statsDialog.addEventListener("click", event => {
    if (event.target === statsDialog) statsDialog.close();
  });
}
