// Screenshots of the built UI (ui/dist) against build/ui-mock.js and its data, with
// Chromium: node build/ui-shots.js <out folder>, after `npm install` in ui/
// (playwright-core is a dev dependency there). CHROMIUM overrides the browser
// (default /usr/bin/chromium, as in build/Containerfile). MAC=1 takes the
// pictures as the macOS app shows the page, SCALE=2 at twice the pixels.
const { chromium } = require(require("path").join(__dirname, "..", "ui", "node_modules", "playwright-core"));
const http = require("http"), fs = require("fs"), path = require("path");
const root = path.join(__dirname, "..", "ui", "dist");
const mock = "window.MOCK_DATA = " + fs.readFileSync(path.join(__dirname, "ui-mock-data.json")) + ";\n" + fs.readFileSync(path.join(__dirname, "ui-mock.js"));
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
  ["install-one", async (p) => {
    // A row's own button installs only that update.
    await p.click("nav >> text=Updates"); await p.waitForSelector(".list .row");
    await p.locator(".list .row", { hasText: "System Software Bundle" }).locator("button", { hasText: "Install" }).click();
    await p.waitForFunction(() => window.mockInstalled);
    const keys = await p.evaluate(() => window.mockInstalled);
    if (keys.length !== 1) throw new Error("installed " + keys.join(", "));
  }],
  ["register", async (p) => {
    // A Connect IQ update of an unregistered watch: Install all leaves it out, its own button asks.
    await p.click("nav >> text=Updates"); await p.waitForSelector(".list .row");
    const all = await p.locator(".sect button.primary").textContent();
    if (!all.includes("124.2 MB")) throw new Error("Install all: " + all); // 124.3 MB with the app update
    await p.locator(".list .row", { hasText: "Weather Radar" }).locator("button", { hasText: "Register" }).click();
    await p.waitForSelector(".dialog:has-text('not registered')");
  }],
  ["updates-more", async (p) => { await p.click("nav >> text=Updates"); await p.click("text=Show what can be reinstalled"); await p.waitForSelector("text=TopoActive Central Europe"); }],
  ["apps-hidden", async (p) => {
    await p.click("nav >> text=Apps"); await p.waitForSelector("text=ECG App");
    // The Connect IQ Store is not in the app drawer: it is listed apart, under the fold, with Add.
    if (await p.locator(".row", { hasText: "Connect IQ Store" }).count()) throw new Error("Connect IQ Store is in the menu list");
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
  ["fit-save", async (p) => {
    // Save copies the watch's courses and workouts into the activity folder.
    await p.click("nav >> text=Activities"); await p.waitForSelector("text=Courses and workouts");
    await p.locator(".row2", { hasText: "Courses and workouts" }).locator("button", { hasText: "Save" }).click();
    await p.waitForSelector(".output :text('2 courses and 1 workout saved')");
  }],
  ["delete-activities", async (p) => {
    // Delete all asks first and says how many are not saved; an older activity shows its year.
    await p.click("nav >> text=Activities"); await p.waitForSelector("text=Hiking");
    await p.waitForSelector(".row:has-text('2024')");
    const h = await p.locator(".sect .actions").boundingBox(), w = await p.locator(".sect").boundingBox();
    if (h.height > 40 || h.x + h.width > w.x + w.width + 1) throw new Error("the buttons do not fit on one line");
    await p.click("button:has-text('Delete all')"); await p.waitForSelector(".dialog:has-text('2 of them are not saved')");
  }],
  ["restore-all", async (p) => {
    // The two activities only on the PC go to the watch with one button, after the question.
    await p.click("nav >> text=Activities"); await p.waitForSelector("text=Hiking");
    await p.click(".sect button:has-text('Restore 2')"); await p.waitForSelector(".dialog:has-text('Put 2 activities')");
  }],
  ["backup", async (p) => { await p.click("nav >> text=Backup"); }],
  ["settings", async (p) => { await p.click("[aria-label=Settings]"); }],
  ["garmin-mode", null, true],
  ["forget", async (p) => {
    // The x of a watch that is not connected removes it after the question.
    const card = p.locator(".devwrap", { hasText: "fenix 6 Pro Solar" });
    await card.hover(); await card.locator(".forget").click();
    await p.waitForSelector(".dialog"); await p.locator(".dialog button.danger").click();
    await p.waitForSelector(".devwrap:has-text('fenix 6 Pro Solar')", { state: "detached" });
    await p.locator(".devwrap", { hasText: "fenix 9" }).locator(".forget").hover();
  }],
  ["progress", async (p) => {
    await p.click("nav >> text=Updates"); await p.waitForSelector(".list .row");
    await p.locator("button.primary", { hasText: "Install" }).first().click();
    while (!(await p.$(".status .sbtn .spin, .status button:has-text('Downloading'), .status button:has-text('Copying')"))) {
      await p.waitForSelector(".dialog, .status button:has-text('Copying'), .status button:has-text('Downloading')");
      if (await p.$(".dialog")) await p.locator(".dialog button.primary, .dialog button.danger").first().click();
    }
    // Per file events as the install sends them: each file's bytes start at 0
    // again. The bar of the whole install may only go up.
    const ev = [];
    for (const [part, files] of [["System Software", [78000000, 726701]], ["Etyp DA69900.sid", [1735829]], ["Garmin Ski Map", [43700000]]]) {
      for (const stage of ["download", "transfer"]) for (const total of files) for (const f of [0, 0.5, 1]) ev.push({ job: "install", stage, part, done: Math.round(total * f), total, message: "" });
      ev.push({ job: "install", stage: "installed", part, done: 1, total: 1, message: "" });
    }
    let last = -1;
    for (const e of ev.slice(0, -10)) {
      await p.evaluate((e) => window.mockEmit(e), e);
      const t = await p.locator(".status button", { hasText: "%" }).first().textContent();
      const pct = Number(t.match(/(\d+)%/)[1]);
      if (pct < last) throw new Error(`progress went back from ${last}% to ${pct}% at ${e.part} ${e.stage} ${e.done}/${e.total}`);
      last = pct;
    }
    if (last < 40) throw new Error("progress only reached " + last + "%");
  }, false, false, true],
  ["error", async (p) => {
    await p.click("nav >> text=Updates"); await p.waitForSelector(".list .row");
    await p.locator("button.primary", { hasText: "Install" }).first().click();
    // The list has an app update and maps, so registration and the download
    // are asked first: each question is answered with its main button.
    while (!(await p.$(".errorbox"))) {
      await p.waitForSelector(".dialog, .errorbox");
      if (await p.$(".dialog")) await p.locator(".dialog button.primary, .dialog button.danger").first().click();
    }
    // The error is also a line of its own in the output, in red, to copy from.
    await p.waitForSelector(".output .lines .err");
  }, false, true],
];

srv.listen(0, "127.0.0.1", async () => {
  const url = `http://127.0.0.1:${srv.address().port}/`;
  const b = await chromium.launch({ executablePath: process.env.CHROMIUM || "/usr/bin/chromium", args: ["--no-sandbox"] });
  let failed = 0;
  for (const [name, setup, garminMode, mockFail, mockProgress] of views) {
    // MAC=1: as WebKit on macOS reports itself, so the page takes its macOS look
    const mac = process.env.MAC ? { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)" } : {};
    const ctx = await b.newContext({ viewport: { width: 520, height: 820 }, deviceScaleFactor: Number(process.env.SCALE || 1), ...mac });
    const p = await ctx.newPage();
    const errs = [];
    p.on("pageerror", (e) => errs.push(e.message));
    p.on("console", (m) => m.type() === "error" && errs.push(m.text()));
    if (garminMode) await p.addInitScript(() => { window.GARMIN_MODE = 1; });
    if (mockFail) await p.addInitScript(() => { window.MOCK_FAIL = 1; });
    if (mockProgress) await p.addInitScript(() => { window.MOCK_PROGRESS = 1; });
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
