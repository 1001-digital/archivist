// Optional development tool. The deployed site only needs the rendered PNGs.
const { chromium } = require("playwright");
const { resolve } = require("node:path");
const { pathToFileURL } = require("node:url");

async function render() {
  const root = resolve(__dirname, "../..");
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
    // Reuse the actual website, including the collection artwork and local fonts.
    await page.route("**/downloads.js", route => route.fulfill({ body: "" }));
    await page.goto(pathToFileURL(resolve(root, "web/index.html")).href);
    await page.evaluate(() => {
      const hero = document.querySelector(".hero");
      const content = [".arch", ".brand", "h1", ".preview-slot"];
      hero.replaceChildren(...content.map(selector => hero.querySelector(selector)));
      document.body.replaceChildren(hero);
    });
    await page.addStyleTag({ content: `
      .hero {
        display: grid;
        justify-items: center;
        align-content: start;
        height: 630px;
        padding: 36px 0 0;
        gap: 20px;
        background: linear-gradient(#fdfcfa, #efedf9 60%, #c2c3df);
      }
      .brand { font-size: 51px; line-height: 1; letter-spacing: -.05em; gap: 11px }
      .brand span { padding-top: 10px }
      .portal { width: 54px }
      .portal img { width: 43px }
      h1 { font-size: 76px }
      .arch { top: 202px }
      .arch img { width: 1000px }
      .preview-slot { width: 510px; margin: 4px 0 0 }
      .app-preview { box-shadow: 0 26px 52px -18px #19163955, 0 4px 14px -2px #1916391a, inset 0 0 0 1px #15152e24 }
    ` });
    await page.evaluate(async () => {
      await Promise.all([...document.images].map(image => image.decode()));
      await document.fonts.ready;
      if ([...document.fonts].some(font => font.status === "error")) throw Error("Font failed to load");
    });
    await page.screenshot({ path: resolve(root, "web/og.png") });

    await page.setViewportSize({ width: 180, height: 180 });
    await page.setContent(`
      <style>
        body { margin: 0; display: grid; place-items: center; background: linear-gradient(#fff, #e4e3ef); height: 100vh }
      </style>
      <img src="../assets/mark.svg" width="146" height="146" alt="">
    `);
    await page.locator("img").evaluate(image => image.decode());
    await page.screenshot({ path: resolve(root, "web/apple-touch-icon.png") });
  } finally {
    await browser.close();
  }
}

render().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
