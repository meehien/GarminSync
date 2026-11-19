// Screenshots of the built UI (ui/dist) against build/ui-mock.js, with
// Chromium: node build/ui-shots.js <out folder>, after `npm install` in ui/
// (playwright-core is a dev dependency there). CHROMIUM overrides the browser
// (default /usr/bin/chromium, as in build/Containerfile).
const { chromium } = require(require("path").join(__dirname, "..", "ui", "node_modules", "playwright-core"));
const http = require("http"), fs = require("fs"), path = require("path");
const root = path.join(__dirname, "..", "ui", "dist");
const mock = fs.readFileSync(path.join(__dirname, "ui-mock.js"));
const out = process.argv[2] || ".";
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml" };

const srv = http.createServer((q, r) => {
  const u = q.url.split("?")[0];
  if (u === "/mock.js") { r.writeHead(200, { "Content-Type": "text/javascript" }); r.end(mock); return; }
  const f = path.join(root, u === "/" ? "index.html" : u);
  fs.readFile(f, (e, d) => {
    if (e) { r.writeHead(404); r.end(); return; }
    if (f.endsWith("index.html")) d = Buffer.from(String(d).replace("<head>", '<head><script src="/mock.js"></script>'));
    r.writeHead(200, { "Content-Type": types[path.extname(f)] || "application/octet-stream" });
    r.end(d);
  });
});

const views = [
  ["overview", async (p) => { await p.waitForSelector(".tile .big:not(.muted)"); }],
  ["updates", async (p) => { await p.click("nav >> text=Updates"); await p.waitForSelector(".list .row"); }],
  ["updates-more", async (p) => { await p.click("nav >> text=Updates"); await p.click("text=Show what can be reinstalled"); await p.waitForSelector("text=TopoActive Central Europe"); }],
  ["apps-drag", async (p) => {
    await p.click("nav >> text=Apps"); await p.waitForSelector("text=ECG App");
    const row = (n) => p.locator(".row[data-kind='1']", { hasText: n }).first();
    await row("Weather").scrollIntoViewIfNeeded();
    // Weather the app is the second app in the menu; it is dragged above ECG App.
    const h = await row("Weather").locator(".handle").boundingBox(), t = await row("ECG App").boundingBox();
    await p.mouse.move(h.x + 5, h.y + 5); await p.mouse.down();
    await p.mouse.move(h.x + 5, t.y + 4, { steps: 8 });
    const names = await p.$$eval(".row[data-kind='1'] .t", (ts) => ts.map((t) => t.textContent));
    if (names[0] !== "Weather") throw new Error("drag did not move the row: " + names.join(", "));
  }],
  ["apps-hidden", async (p) => {
    await p.click("nav >> text=Apps"); await p.waitForSelector("text=ECG App");
    // The Connect IQ Store is not in the app drawer: it is listed apart, with Add, and has no handle.
    if (await p.locator(".row[data-drag]", { hasText: "Connect IQ Store" }).count()) throw new Error("Connect IQ Store is in the drag list");
    await p.click("text=Not in the menus"); await p.locator(".row", { hasText: "Connect IQ Store" }).locator("text=Add").scrollIntoViewIfNeeded();
  }],
  ["apps", async (p) => { await p.click("nav >> text=Apps"); await p.waitForSelector("text=IntervalTimer"); }],
  ["music", async (p) => { await p.click("nav >> text=Music"); await p.waitForSelector("text=Running Mix"); }],
  ["playlists", async (p) => { await p.click("nav >> text=Music"); await p.click("text=Long run"); await p.waitForSelector(".trow"); }],
  ["playlist-new", async (p) => { await p.click("nav >> text=Music"); await p.click("text=01 Intro.mp3"); await p.click("text=New playlist from"); await p.waitForSelector(".dlginput"); await p.fill(".dlginput", "Tempo"); }],
  ["maps", async (p) => { await p.click("nav >> text=Maps"); await p.waitForSelector("text=OSM Wales"); await p.waitForSelector("text=TopoActive Japan"); }],
  ["dialog", async (p) => { await p.click("nav >> text=Maps"); await p.click(".row:has-text('TopoActive Central Europe') >> text=Remove"); await p.waitForSelector(".dialog"); }],
  ["map-info", async (p) => { await p.click("nav >> text=Maps"); await p.click("text=TopoActive Japan"); await p.waitForSelector(".mapinfo img"); }],
  ["activities", async (p) => { await p.click("nav >> text=Activities"); await p.waitForSelector("text=Hiking"); }],
  ["backup", async (p) => { await p.click("nav >> text=Backup"); }],
  ["settings", async (p) => { await p.click("[aria-label=Settings]"); }],
  ["garmin-mode", null, true],
];

srv.listen(0, "127.0.0.1", async () => {
  const url = `http://127.0.0.1:${srv.address().port}/`;
  const b = await chromium.launch({ executablePath: process.env.CHROMIUM || "/usr/bin/chromium", args: ["--no-sandbox"] });
  let failed = 0;
  for (const [name, setup, garminMode] of views) {
    const ctx = await b.newContext({ viewport: { width: 520, height: 820 }, deviceScaleFactor: 1 });
    const p = await ctx.newPage();
    const errs = [];
    p.on("pageerror", (e) => errs.push(e.message));
    p.on("console", (m) => m.type() === "error" && errs.push(m.text()));
    if (garminMode) await p.addInitScript(() => { window.GARMIN_MODE = 1; });
    await p.goto(url);
    await p.waitForSelector(".devices .dev");
    // A step that fails still gets its screenshot and the page's errors.
    if (setup) await setup(p).catch((e) => errs.push(e.message.split("\n")[0]));
    await p.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    await p.screenshot({ path: path.join(out, name + ".png") });
    console.log(name, errs.length ? "ERRORS: " + errs.join(" | ") : "ok");
    failed += errs.length > 0;
    await ctx.close();
  }
  await b.close();
  srv.close();
  process.exit(failed ? 1 : 0);
});
