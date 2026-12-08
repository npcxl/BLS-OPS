/**
 * Records the 6 real BLS-OPS product scenes from the live Vite dev server
 * inside headless Chrome via CDP at 1280x720 @ 1.5x DPR (= crisp 1920x1080).
 *
 * Usage:
 *   node scripts/record-demo/record-scenes.mjs --out <dir> [--probe]
 */
import { spawn } from "node:child_process";
import { mkdir, readFile, writeFile, rm } from "node:fs/promises";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "../..");
const CHROME_PATH = "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe";
const VITE_PORT = 4215;
const CDP_PORT = 9235;

const args = process.argv.slice(2);
const outIdx = args.indexOf("--out");
const OUT_DIR = outIdx >= 0 ? path.resolve(args[outIdx + 1]) : path.join(REPO_ROOT, ".tmp-demo-frames");
const PROBE_ONLY = args.includes("--probe");
const onlyIdx = args.indexOf("--only");
const ONLY_SET = onlyIdx >= 0 ? new Set(args[onlyIdx + 1].split(",")) : null;
const shouldRecord = (name) => !ONLY_SET || ONLY_SET.has(name);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitForUrl(url, timeoutMs = 20000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(url);
      if (res.ok) return true;
    } catch {}
    await sleep(250);
  }
  throw new Error(`Timeout waiting for ${url}`);
}

function startVite() {
  const viteBin = path.join(REPO_ROOT, "node_modules", ".bin", "vite.cmd");
  const proc = spawn("cmd.exe", ["/c", viteBin, "--port", String(VITE_PORT), "--strictPort", "--host", "127.0.0.1"], {
    cwd: REPO_ROOT,
    stdio: ["ignore", "pipe", "pipe"],
  });
  proc.stdout.on("data", (d) => {
    const s = String(d).trim();
    if (s) console.log("[vite]", s);
  });
  proc.stderr.on("data", (d) => {
    const s = String(d).trim();
    if (s && !s.includes("ExperimentalWarning")) console.error("[vite:err]", s);
  });
  return proc;
}

function startChrome(userDir) {
  const proc = spawn(
    CHROME_PATH,
    [
      "--headless=new",
      "--disable-gpu",
      "--no-sandbox",
      "--disable-dev-shm-usage",
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      `--remote-debugging-port=${CDP_PORT}`,
      `--user-data-dir=${userDir}`,
      "--window-size=1280,720",
      "--lang=zh-CN",
      "about:blank",
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  return proc;
}

async function connectCdp() {
  await waitForUrl(`http://127.0.0.1:${CDP_PORT}/json/list`, 25000);
  const targets = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
  const page = targets.find((t) => t.type === "page");
  if (!page) throw new Error("No page target found");

  const ws = new WebSocket(page.webSocketDebuggerUrl);
  let seq = 0;
  const pending = new Map();
  const handlers = new Map();

  ws.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(new Error(`${msg.error.code}: ${msg.error.message}`));
      else resolve(msg.result);
    } else if (msg.method && handlers.has(msg.method)) {
      for (const fn of handlers.get(msg.method)) fn(msg.params);
    }
  });

  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });

  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = ++seq;
      pending.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params }));
    });

  const on = (method, fn) => {
    if (!handlers.has(method)) handlers.set(method, new Set());
    handlers.get(method).add(fn);
    return () => handlers.get(method)?.delete(fn);
  };

  const evaluate = async (expression) => {
    const res = await send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (res.exceptionDetails) {
      throw new Error(`Eval error: ${res.exceptionDetails.text || JSON.stringify(res.exceptionDetails)}`);
    }
    return res.result?.value;
  };

  return { ws, send, on, evaluate };
}

class SceneRecorder {
  constructor(cdp, outDir) {
    this.cdp = cdp;
    this.outDir = outDir;
    this.activeScene = null;
    this.frames = [];
    this.frameIdx = 0;
    this.t0 = 0;
    this.cursorX = 640;
    this.cursorY = 360;
    this.capturing = false;
    this.captureTimer = null;
  }

  async startScene(name) {
    if (!shouldRecord(name)) {
      this.activeScene = null;
      return;
    }
    const dir = path.join(this.outDir, name);
    await rm(dir, { recursive: true, force: true });
    await mkdir(dir, { recursive: true });
    this.activeScene = { name, dir };
    this.frames = [];
    this.frameIdx = 0;
    this.t0 = performance.now();
    this.capturing = !PROBE_ONLY;
    this.pendingWrites = [];

    if (this.capturing) {
      // Capture initial frame cleanly at t=0
      const initShot = await this.cdp.send("Page.captureScreenshot", { format: "jpeg", quality: 92 });
      const initName = `f_${String(this.frameIdx++).padStart(5, "0")}.jpg`;
      await writeFile(path.join(dir, initName), Buffer.from(initShot.data, "base64"));
      this.frames.push({ file: initName, t: 0 });
      this.t0 = performance.now();

      // Use compositor-level CDP screencast: never blocks Input.dispatchMouseEvent!
      this.unsubScreencast = this.cdp.on("Page.screencastFrame", (params) => {
        if (!this.capturing || !this.activeScene) return;
        const ts = (performance.now() - this.t0) / 1000;
        const fname = `f_${String(this.frameIdx++).padStart(5, "0")}.jpg`;
        this.frames.push({ file: fname, t: Number(ts.toFixed(4)) });
        this.cdp.send("Page.screencastFrameAck", { sessionId: params.sessionId }).catch(() => {});
        const p = writeFile(path.join(dir, fname), Buffer.from(params.data, "base64")).catch(() => {});
        this.pendingWrites.push(p);
      });
      await this.cdp.send("Page.startScreencast", {
        format: "jpeg",
        quality: 92,
        maxWidth: 1920,
        maxHeight: 1080,
        everyNthFrame: 1,
      });
    }
    console.log(`\n=== START SCENE: ${name} ===`);
  }

  async stopScene() {
    if (!this.activeScene) return;
    this.capturing = false;
    if (this.unsubScreencast) {
      this.unsubScreencast();
      this.unsubScreencast = null;
      await this.cdp.send("Page.stopScreencast").catch(() => {});
    }
    if (this.pendingWrites?.length) {
      await Promise.all(this.pendingWrites);
      this.pendingWrites = [];
    }
    const duration = (performance.now() - this.t0) / 1000;
    // Save final frame into manifest + PNG keyframe for visual inspection
    const shot = await this.cdp.send("Page.captureScreenshot", { format: "png" });
    await writeFile(path.join(this.outDir, `${this.activeScene.name}_end.png`), Buffer.from(shot.data, "base64"));
    if (!PROBE_ONLY) {
      const endJpg = await this.cdp.send("Page.captureScreenshot", { format: "jpeg", quality: 92 });
      const fname = `f_${String(this.frameIdx++).padStart(5, "0")}.jpg`;
      await writeFile(path.join(this.activeScene.dir, fname), Buffer.from(endJpg.data, "base64"));
      this.frames.push({ file: fname, t: Number(duration.toFixed(4)) });
      await writeFile(
        path.join(this.activeScene.dir, "manifest.json"),
        JSON.stringify({ scene: this.activeScene.name, duration: Number(duration.toFixed(3)), frames: this.frames }, null, 2),
      );
    }
    console.log(`=== END SCENE: ${this.activeScene.name} (${duration.toFixed(2)}s, ${this.frames.length} frames) ===`);
    this.activeScene = null;
  }

  async snap(label) {
    const shot = await this.cdp.send("Page.captureScreenshot", { format: "png" });
    await writeFile(path.join(this.outDir, `${label}.png`), Buffer.from(shot.data, "base64"));
  }

  async moveTo(x, y, durationMs = 420) {
    const steps = Math.max(8, Math.round(durationMs / 24));
    const sx = this.cursorX;
    const sy = this.cursorY;
    for (let i = 1; i <= steps; i++) {
      const p = i / steps;
      const ease = 1 - Math.pow(1 - p, 3);
      const cx = sx + (x - sx) * ease;
      const cy = sy + (y - sy) * ease;
      await this.cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: cx, y: cy });
      await this.cdp.evaluate(`window.__DEMO_CURSOR__?.move(${cx.toFixed(1)}, ${cy.toFixed(1)})`);
      await sleep(durationMs / steps);
    }
    this.cursorX = x;
    this.cursorY = y;
  }

  async clickAt(x, y, { button = "left", clickCount = 1, moveMs = 400 } = {}) {
    await this.moveTo(x, y, moveMs);
    await sleep(90);
    await this.cdp.evaluate(`window.__DEMO_CURSOR__?.down(${x.toFixed(1)}, ${y.toFixed(1)})`);
    for (let c = 1; c <= clickCount; c++) {
      await this.cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button, clickCount: c });
      await sleep(45);
      await this.cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button, clickCount: c });
      if (c < clickCount) await sleep(55);
    }
    await sleep(70);
    await this.cdp.evaluate(`window.__DEMO_CURSOR__?.up()`);
  }

  async findRect(fnBody) {
    return this.cdp.evaluate(`(() => { ${fnBody} })()`);
  }

  async findByText(text, selector = "button, [role='button'], [role='tab'], [role='menuitem'], a, div, span") {
    return this.cdp.evaluate(`(() => {
      const target = ${JSON.stringify(text)};
      const els = [...document.querySelectorAll(${JSON.stringify(selector)})];
      // Prefer exact or leaf-most visible matches
      const matches = els.filter(el => {
        const r = el.getBoundingClientRect();
        if (r.width < 4 || r.height < 4) return false;
        const t = (el.innerText || el.textContent || '').trim();
        return t === target || (t.includes(target) && t.length <= target.length + 24);
      }).sort((a, b) => (a.innerText || '').length - (b.innerText || '').length);
      const el = matches[0];
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height, text: (el.innerText || '').trim().slice(0, 60) };
    })()`);
  }

  async findByAria(labelPart) {
    return this.cdp.evaluate(`(() => {
      const q = ${JSON.stringify(labelPart)};
      const els = [...document.querySelectorAll('[aria-label], [title]')];
      const el = els.find(e => {
        const r = e.getBoundingClientRect();
        if (r.width < 4 || r.height < 4) return false;
        const a = (e.getAttribute('aria-label') || '') + ' ' + (e.getAttribute('title') || '');
        return a.includes(q);
      });
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height, aria: el.getAttribute('aria-label') || el.getAttribute('title') };
    })()`);
  }

  async typeText(text, charDelayMs = 42) {
    for (const ch of text) {
      await this.cdp.send("Input.insertText", { text: ch });
      await sleep(charDelayMs);
    }
  }

  async pressKey(key, code, windowsVirtualKeyCode, modifiers = 0) {
    await this.cdp.send("Input.dispatchKeyEvent", {
      type: "keyDown",
      key,
      code: code || key,
      windowsVirtualKeyCode,
      nativeVirtualKeyCode: windowsVirtualKeyCode,
      modifiers,
    });
    await sleep(30);
    await this.cdp.send("Input.dispatchKeyEvent", {
      type: "keyUp",
      key,
      code: code || key,
      windowsVirtualKeyCode,
      nativeVirtualKeyCode: windowsVirtualKeyCode,
      modifiers,
    });
  }
}

async function main() {
  await mkdir(OUT_DIR, { recursive: true });
  const userDir = fs.mkdtempSync(path.join(os.tmpdir(), "bls-demo-chrome-"));
  const vite = startVite();
  let chrome = null;

  try {
    await waitForUrl(`http://127.0.0.1:${VITE_PORT}/`, 20000);
    console.log("Vite ready on port", VITE_PORT);

    chrome = startChrome(userDir);
    const cdp = await connectCdp();
    console.log("Chrome CDP connected");

    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    await cdp.send("Log.enable");
    await cdp.send("Network.enable");

    const consoleErrors = [];
    cdp.on("Network.loadingFailed", (p) => {
      console.error("[net.fail]", p.errorText, p.type, p.requestId);
    });
    cdp.on("Network.responseReceived", (p) => {
      if (p.response.status >= 400) console.error("[net.http]", p.response.status, p.response.url);
    });
    cdp.on("Runtime.consoleAPICalled", (p) => {
      if (p.type === "error") {
        const txt = p.args.map((a) => a.value || a.description).join(" ");
        consoleErrors.push(txt);
        console.error("[console.error]", txt);
      }
    });
    cdp.on("Runtime.exceptionThrown", (p) => {
      console.error("[page.exception]", p.exceptionDetails?.text, p.exceptionDetails?.exception?.description);
    });

    // Proven pixel-accurate 1280x720 @ 1.5x DPR = exact 1920x1080 HiDPI output
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: 1280,
      height: 720,
      deviceScaleFactor: 1.5,
      mobile: false,
    });

    const mockScript = await readFile(path.join(__dirname, "mock-tauri-env.js"), "utf8");
    await cdp.send("Page.addScriptToEvaluateOnNewDocument", { source: mockScript });

    const rec = new SceneRecorder(cdp, OUT_DIR);

    await cdp.send("Page.navigate", { url: `http://127.0.0.1:${VITE_PORT}/` });
    // Wait until splash screen is gone AND NavigationRail is fully interactive
    let sshRail = null;
    for (let i = 0; i < 60; i++) {
      const hasSplash = await cdp.evaluate(`Boolean(document.querySelector('[data-testid="splash-screen"]'))`);
      if (hasSplash) {
        await cdp.evaluate(`document.querySelector('[data-testid="splash-screen"]')?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))`);
      }
      sshRail = (await rec.findByAria("终端")) || (await rec.findByAria("Terminal"));
      if (sshRail && !hasSplash) break;
      await sleep(300);
    }
    await sleep(600);

    // Ensure dark theme and sidebar open on SSH servers
    await cdp.evaluate(`document.documentElement.dataset.theme = 'dark'`);
    if (!sshRail) {
      await sleep(1200);
      sshRail = (await rec.findByAria("终端")) || (await rec.findByAria("Terminal"));
    }
    console.log("SSH rail:", sshRail);
    if (!sshRail) {
      const diag = await cdp.evaluate(`({ href: location.href, title: document.title, rootLen: document.getElementById('root')?.innerHTML?.length ?? -1, bodyText: (document.body?.innerText || '').slice(0, 300) })`);
      console.error("[DIAG] Page state:", JSON.stringify(diag));
    }
    if (sshRail) {
      await rec.clickAt(sshRail.x, sshRail.y, { moveMs: 120 });
      await sleep(750);
    }
    await rec.snap("00_home_initial");

    // =========================================================================
    // SCENE 1: SSH 连接 (Server List & One-Click Connect) ~6.5s
    // =========================================================================
    await rec.startScene("scene1_ssh");
    await sleep(600);
    const srvApi = await rec.findByText("staging-api-02");
    if (srvApi) await rec.moveTo(srvApi.x, srvApi.y, 450);
    await sleep(350);
    const srvWeb = await rec.findByText("staging-web-01");
    console.log("Server row staging-web-01:", srvWeb);
    if (srvWeb) {
      await rec.clickAt(srvWeb.x, srvWeb.y, { moveMs: 450 });
    }
    // Wait for xterm canvas to mount (retry click once if splash was still fading)
    for (let w = 0; w < 25; w++) {
      const hasXterm = await cdp.evaluate(`Boolean(document.querySelector('.xterm'))`);
      if (hasXterm) break;
      if (w === 6 && srvWeb) await rec.clickAt(srvWeb.x, srvWeb.y, { moveMs: 120 });
      await sleep(200);
    }
    await sleep(1600);
    await rec.snap("01_ssh_connected");
    await sleep(1200);
    await rec.stopScene();

    // =========================================================================
    // SCENE 2: 终端操作 (Smart Completion + docker ps + systemctl status) ~8s
    // =========================================================================
    await rec.startScene("scene2_terminal");
    await sleep(450);
    // Focus TerminalComposer input
    const composerRect = await rec.findRect(`
      const el = document.querySelector('textarea, input[type="text"], [contenteditable="true"]');
      const inputs = [...document.querySelectorAll('input, textarea')].filter(e => {
        const r = e.getBoundingClientRect();
        return r.width > 180 && r.top > 450;
      });
      const target = inputs[0] || el;
      if (!target) return null;
      const r = target.getBoundingClientRect();
      return { x: r.left + 120, y: r.top + r.height / 2, tag: target.tagName, ph: target.placeholder };
    `);
    console.log("Terminal composer:", composerRect);
    if (composerRect) {
      await rec.clickAt(composerRect.x, composerRect.y, { moveMs: 380 });
      await sleep(250);
      await rec.typeText("doc", 95);
      await sleep(1050); // Show horizontal candidate completion bar!
      await rec.snap("02a_terminal_completion");
      // Press Tab to accept first completion candidate live!
      await rec.pressKey("Tab", "Tab", 9);
      await sleep(450);
      // Submit via Enter (clean, native composer flow)
      await rec.pressKey("Enter", "Enter", 13);
      await sleep(1600);
      await rec.snap("02b_terminal_docker_ps");
      // Second command: systemctl status nginx
      await rec.typeText("systemctl status nginx --no-pager", 38);
      await sleep(280);
      await rec.pressKey("Enter", "Enter", 13);
      await sleep(1700);
    }
    await rec.stopScene();

    // =========================================================================
    // SCENE 3: 服务器监控 (Live ECharts Trends + Process Drilldown) ~7.5s
    // =========================================================================
    if (shouldRecord("scene3_monitor")) {
      if (srvWeb) {
        await rec.clickAt(srvWeb.x, srvWeb.y, { button: "right", moveMs: 220 });
        await sleep(320);
        const openMonItem = (await rec.findByText("打开监控")) || (await rec.findByText("监控")) || (await rec.findByText("Open monitor"));
        console.log("Context menu monitor item:", openMonItem);
        if (openMonItem) {
          await rec.clickAt(openMonItem.x, openMonItem.y, { moveMs: 240 });
        }
      }
      await sleep(900);
      const monRefresh = await rec.findByText("刷新");
      if (monRefresh) {
        for (let k = 0; k < 6; k++) {
          await rec.cdp.evaluate(`[...document.querySelectorAll('button')].find(b => (b.innerText || '').trim() === '刷新')?.click();`);
          await sleep(220);
        }
      }
      await sleep(400);
      await rec.startScene("scene3_monitor");
      await sleep(1000);
      await rec.cdp.evaluate(`[...document.querySelectorAll('button')].find(b => (b.innerText || '').trim() === '刷新')?.click()`);
      await sleep(1200);
      await rec.snap("03a_monitor_trends");
      const procTab = (await rec.findByText("进程")) || (await rec.findByText("Processes"));
      console.log("Monitor processes tab:", procTab);
      if (procTab) {
        await rec.clickAt(procTab.x, procTab.y, { moveMs: 420 });
        await sleep(900);
        await rec.cdp.evaluate(`[...document.querySelectorAll('button')].find(b => (b.innerText || '').trim() === '刷新')?.click()`);
        await cdp.evaluate(`
          const sc = [...document.querySelectorAll('*')].find(el => el.scrollHeight > el.clientHeight + 40 && getComputedStyle(el).overflowY !== 'visible' && el.getBoundingClientRect().width > 600);
          if (sc) sc.scrollTo({ top: 220, behavior: 'smooth' });
        `);
        await sleep(1900);
      }
      await rec.snap("03b_monitor_processes");
      await rec.stopScene();
    }

    // =========================================================================
    // SCENE 4: SFTP 文件管理 (Follow Terminal + Online Config Editor) ~8s
    // =========================================================================
    // Switch back to staging-web-01 terminal tab
    const termTab = await rec.findRect(`
      const tabs = [...document.querySelectorAll('[role="tab"], button')].filter(e => {
        const r = e.getBoundingClientRect();
        return r.top < 110 && r.height > 20 && r.height < 48 && (e.innerText || '').includes('staging-web-01');
      });
      // First staging-web-01 tab is terminal
      const t = tabs[0];
      if (!t) return null;
      const r = t.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, count: tabs.length };
    `);
    console.log("Terminal tab:", termTab);
    if (termTab) {
      await rec.clickAt(termTab.x, termTab.y, { moveMs: 240 });
      await sleep(400);
    }
    // cd to /etc/nginx/conf.d before starting SFTP scene (or right at start)
    await rec.startScene("scene4_sftp");
    await sleep(300);
    if (composerRect) {
      await rec.clickAt(composerRect.x, composerRect.y, { moveMs: 260 });
      await rec.typeText("cd /etc/nginx/conf.d", 42);
      await sleep(220);
      await rec.pressKey("Enter", "Enter", 13);
      await sleep(800);
    }
    // Click Remote Files toolbar button
    const filesBtn = (await rec.findByAria("远程文件")) || (await rec.findByAria("Remote Files"));
    console.log("Remote files button:", filesBtn);
    if (filesBtn) {
      await rec.clickAt(filesBtn.x, filesBtn.y, { moveMs: 380 });
      await sleep(1100);
    }
    await rec.snap("04a_sftp_panel");
    // Double-click api-gateway.conf to open inline CodeMirror editor
    const nginxFile = await rec.findByText("api-gateway.conf");
    console.log("SFTP file api-gateway.conf:", nginxFile);
    if (nginxFile) {
      await rec.clickAt(nginxFile.x, nginxFile.y, { clickCount: 2, moveMs: 420 });
      // Wait for lazy CodeMirror editor to finish loading
      for (let w = 0; w < 30; w++) {
        const ready = await cdp.evaluate(`Boolean(document.querySelector('.cm-line'))`);
        if (ready) break;
        await sleep(200);
      }
      await sleep(500);
      await rec.snap("04b_sftp_editor");
      // Click inside CodeMirror editor and insert gzip on;
      const cmLine = await rec.findRect(`
        const lines = [...document.querySelectorAll('.cm-line')];
        const target = lines.find(l => (l.innerText || '').includes('server_name')) || lines[6];
        if (!target) return null;
        const r = target.getBoundingClientRect();
        return { x: r.left + Math.min(r.width - 8, 320), y: r.top + r.height / 2 };
      `);
      if (cmLine) {
        await rec.clickAt(cmLine.x, cmLine.y, { moveMs: 320 });
        await rec.pressKey("End", "End", 35);
        await rec.pressKey("Enter", "Enter", 13);
        await rec.typeText("    gzip on;", 50);
        await sleep(750);
      }
      const saveBtn = (await rec.findByText("保存")) || (await rec.findByText("Save"));
      console.log("Editor save button:", saveBtn);
      if (saveBtn) {
        await rec.clickAt(saveBtn.x, saveBtn.y, { moveMs: 340 });
        await sleep(950);
      } else {
        await rec.pressKey("Escape", "Escape", 27);
        await sleep(400);
      }
    }
    await rec.stopScene();

    // =========================================================================
    // SCENE 5: 数据库工作台 (MySQL Tree + SQL Query + Grid Browse/Edit) ~8s
    // =========================================================================
    if (shouldRecord("scene5_database")) {
    const dbRail = (await rec.findByAria("数据库")) || (await rec.findByAria("Database"));
    console.log("Database rail:", dbRail);
    if (dbRail) {
      await rec.clickAt(dbRail.x, dbRail.y, { moveMs: 260 });
      await sleep(750);
    }
    await rec.startScene("scene5_database");
    await sleep(450);
    // Click staging-mysql profile on left side (chevron/name) to expand + double-click to connect
    const mysqlRow = await rec.findRect(`
      const els = [...document.querySelectorAll('[data-tree-row]')];
      const el = els.find(e => (e.innerText || '').includes('staging-mysql'));
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left + 52, y: r.top + r.height / 2, chevX: r.left + 16 };
    `);
    console.log("MySQL profile row:", mysqlRow);
    if (mysqlRow) {
      await rec.clickAt(mysqlRow.chevX, mysqlRow.y, { moveMs: 360 });
      await sleep(550);
      await rec.clickAt(mysqlRow.x, mysqlRow.y, { clickCount: 2, moveMs: 220 });
      await sleep(750);
      // Close right Connection Info drawer so SQL & result grid have full unobstructed width
      const closeDetail = await rec.findByText("关闭详情");
      if (closeDetail) {
        await rec.clickAt(closeDetail.x, closeDetail.y, { moveMs: 200 });
        await sleep(300);
      }
    }
    // Double-click demo_orders database to open & expand tables
    const demoDb = await rec.findRect(`
      const els = [...document.querySelectorAll('[data-tree-row]')];
      const el = els.find(e => (e.innerText || '').includes('demo_orders'));
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left + 64, y: r.top + r.height / 2 };
    `);
    console.log("demo_orders row:", demoDb);
    if (demoDb) {
      await rec.clickAt(demoDb.x, demoDb.y, { clickCount: 2, moveMs: 340 });
      await sleep(800);
    }
    await rec.snap("05a_db_tree");
    // Double-click orders table to open data grid
    const ordersRow = await rec.findRect(`
      const els = [...document.querySelectorAll('[data-tree-row]')];
      const el = els.find(e => (e.innerText || '').trim().startsWith('orders'));
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left + 72, y: r.top + r.height / 2 };
    `);
    console.log("orders table row:", ordersRow);
    if (ordersRow) {
      await rec.clickAt(ordersRow.x, ordersRow.y, { clickCount: 2, moveMs: 360 });
      await sleep(1100);
    }
    await rec.snap("05b_db_table_data");
    // Open New Query & run SQL
    const newQueryBtn = (await rec.findByText("新建查询")) || (await rec.findByAria("新建查询")) || (await rec.findByText("New query"));
    console.log("New query button:", newQueryBtn);
    if (newQueryBtn) {
      await rec.clickAt(newQueryBtn.x, newQueryBtn.y, { moveMs: 360 });
      await sleep(650);
      const sqlEditor = await rec.findRect(`
        const cm = document.querySelector('.cm-content');
        if (!cm) return null;
        const r = cm.getBoundingClientRect();
        return { x: r.left + 80, y: r.top + 24 };
      `);
      if (sqlEditor) {
        await rec.clickAt(sqlEditor.x, sqlEditor.y, { moveMs: 280 });
        // Select all pre-filled SQL and clear it cleanly
        await rec.pressKey("a", "KeyA", 65, 2); // Ctrl+A
        await sleep(60);
        await rec.pressKey("Backspace", "Backspace", 8);
        await sleep(80);
        await rec.typeText("SELECT id, order_no, customer, region, amount_cny, status\nFROM orders\nWHERE status IN ('paid', 'pending')\nORDER BY id DESC;", 22);
        await sleep(320);
        const runBtn = (await rec.findByText("运行当前语句")) || (await rec.findByText("运行")) || (await rec.findByAria("运行"));
        console.log("SQL Run button:", runBtn);
        if (runBtn) {
          await rec.clickAt(runBtn.x, runBtn.y, { moveMs: 300 });
          await sleep(1650);
        }
      }
    }
    await rec.snap("05c_db_sql_result");
    await rec.stopScene();
    }

    // =========================================================================
    // SCENE 6: 超能模式完整功能演示（排查+计划+Diff审批+右栏文件/实时日志/终端+权限/MCP/记忆/设置+任务历史）
    // =========================================================================
    if (shouldRecord("scene6_ai_ops")) {
    // Switch back to SSH rail & staging-web-01 terminal, then open Extreme Mode
    if (sshRail) {
      await rec.clickAt(sshRail.x, sshRail.y, { moveMs: 180 });
      await sleep(350);
    }
    const termTabAgain = await rec.findRect(`
      const tabs = [...document.querySelectorAll('[role="tab"], button')].filter(e => {
        const r = e.getBoundingClientRect();
        return r.top < 110 && r.height > 20 && r.height < 48 && (e.innerText || '').includes('staging-web-01');
      });
      const t = tabs[0];
      if (!t) return null;
      const r = t.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    `);
    if (termTabAgain) {
      await rec.clickAt(termTabAgain.x, termTabAgain.y, { moveMs: 180 });
      await sleep(450);
    }
    const extremeBtn = (await rec.findByAria("超能模式")) || (await rec.findByText("超能模式"));
    console.log("Extreme mode button:", extremeBtn);
    if (extremeBtn) {
      await rec.clickAt(extremeBtn.x, extremeBtn.y, { moveMs: 240 });
      await sleep(900);
    }
    await rec.snap("06a_extreme_welcome");

    await rec.startScene("scene6_ai_ops");
    await sleep(500);

    // 1) 对话发起排查任务 -> 只读步骤 + 执行计划 + 审批确认卡
    const aiInput = await rec.findRect(`
      const els = [...document.querySelectorAll('textarea')].filter(e => {
        const r = e.getBoundingClientRect();
        return r.width > 200 && r.height > 20;
      });
      const el = els[els.length - 1];
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left + 120, y: r.top + r.height / 2, ph: el.placeholder };
    `);
    console.log("AI input:", aiInput);
    if (aiInput) {
      await rec.clickAt(aiInput.x, aiInput.y, { moveMs: 320 });
      await sleep(220);
      await rec.typeText("排查 nginx 502 并开启 gzip 压缩", 45);
      await sleep(350);
      await rec.pressKey("Enter", "Enter", 13);
      await sleep(2100);
      await rec.snap("06b_extreme_approval");

      // 2) 点击「查看变更」展示右栏逐行 Diff 与 .bls-bak 备份路径
      const viewDiffBtn = (await rec.findByText("查看变更")) || (await rec.findByText("View changes"));
      console.log("View diff button:", viewDiffBtn);
      if (viewDiffBtn) {
        await rec.clickAt(viewDiffBtn.x, viewDiffBtn.y, { moveMs: 340 });
        await sleep(1700);
        await rec.snap("06c_extreme_diff");
      }

      // 3) 点击「允许本次」审批写入 + 自动执行 nginx -t 校验重载
      const allowBtn = (await rec.findByText("允许本次")) || (await rec.findByText("允许执行")) || (await rec.findByText("Allow"));
      console.log("Approve button:", allowBtn);
      if (allowBtn) {
        await rec.clickAt(allowBtn.x, allowBtn.y, { moveMs: 320 });
        await sleep(1650);
        // 收起右上角浮动计划卡，让验证结论和聊天区清晰展示
        const planToggle = await rec.findRect(`
          const el = [...document.querySelectorAll('button')].find(b => (b.innerText || '').includes('执行计划'));
          if (!el) return null;
          const r = el.getBoundingClientRect();
          return { x: r.right - 16, y: r.top + r.height / 2 };
        `);
        if (planToggle) await rec.clickAt(planToggle.x, planToggle.y, { moveMs: 260 });
        await sleep(1100);
      }
    }
    await rec.snap("06d_extreme_verified");

    // 4) 右栏联动工作区：远程文件 -> 实时日志 -> 服务器终端（执行输出/手动终端）
    const findPaneToolbarBtn = async (label) =>
      rec.findRect(`
        const bar = document.querySelector('[role="toolbar"][aria-label*="远程工作区"]');
        const scope = bar ? [...bar.querySelectorAll('button')] : [...document.querySelectorAll('button')];
        const el = scope.find(b => {
          const r = b.getBoundingClientRect();
          const a = (b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '');
          return r.width > 0 && r.left > 750 && r.top < 110 && a.includes(${JSON.stringify(label)});
        });
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2, aria: el.getAttribute('aria-label') || el.getAttribute('title') };
      `);

    const paneFilesBtn = await findPaneToolbarBtn("远程文件");
    console.log("Right pane files btn:", paneFilesBtn);
    if (paneFilesBtn) {
      await rec.clickAt(paneFilesBtn.x, paneFilesBtn.y, { moveMs: 320 });
      await sleep(1600);
      await rec.snap("06e_extreme_files");
    }

    const paneLogsBtn = await findPaneToolbarBtn("日志");
    console.log("Right pane logs btn:", paneLogsBtn);
    if (paneLogsBtn) {
      await rec.clickAt(paneLogsBtn.x, paneLogsBtn.y, { moveMs: 300 });
      await sleep(750);
      const nginxLogItem = await rec.findRect(`
        const btn = [...document.querySelectorAll('button')].find(b => {
          const r = b.getBoundingClientRect();
          return r.left > 750 && (b.innerText || '').includes('nginx.service');
        });
        if (!btn) return null;
        const r = btn.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      `);
      console.log("Nginx log source item:", nginxLogItem);
      if (nginxLogItem) {
        await rec.clickAt(nginxLogItem.x, nginxLogItem.y, { moveMs: 280 });
        await sleep(1900);
      }
      await rec.snap("06f_extreme_logs");
    }

    const paneTermBtn = await findPaneToolbarBtn("服务器终端");
    console.log("Right pane terminal btn:", paneTermBtn);
    if (paneTermBtn) {
      await rec.clickAt(paneTermBtn.x, paneTermBtn.y, { moveMs: 300 });
      await sleep(1400);
      await rec.snap("06g_extreme_terminal");
      const manualTermTab = await rec.findRect(`
        const btn = [...document.querySelectorAll('button')].find(b => {
          const r = b.getBoundingClientRect();
          return r.left > 750 && (b.innerText || '').trim() === '真实终端';
        });
        if (!btn) return null;
        const r = btn.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      `);
      if (manualTermTab) {
        await rec.clickAt(manualTermTab.x, manualTermTab.y, { moveMs: 240 });
        await sleep(1100);
      }
    }

    // 5) 展开左侧对话栏 + 依次展示 权限 / MCP / 记忆 / 设置 四个管理页
    const expandRailBtn = await rec.findRect(`
      const btn = [...document.querySelectorAll('aside button')].find(b => {
        const lbl = b.getAttribute('aria-label') || b.getAttribute('title') || '';
        const r = b.getBoundingClientRect();
        return r.left < 60 && r.top < 120 && (lbl.includes('展开') || lbl.includes('侧栏') || r.width < 40);
      });
      if (!btn) return null;
      const r = btn.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    `);
    if (expandRailBtn) {
      await rec.clickAt(expandRailBtn.x, expandRailBtn.y, { moveMs: 280 });
      await sleep(700);
    }

    const clickRail = async (testId, waitMs, snapName) => {
      const btn = await rec.findRect(`
        const el = document.querySelector('[data-testid="${testId}"]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      `);
      console.log(`Rail ${testId}:`, btn);
      if (btn) {
        await rec.clickAt(btn.x, btn.y, { moveMs: 300 });
        await sleep(waitMs);
        await rec.snap(snapName);
      }
    };

    // 5a) 权限页：只读 / 按需确认 / 完全访问 + 备份策略 + sudo 开关
    await clickRail("rail-permissions", 2200, "06h_extreme_permissions");

    // 5b) MCP 页：我的连接（已连 docker-ops-mcp / prometheus-readonly）+ 市场
    await clickRail("rail-mcp", 1600, "06i_extreme_mcp_market");
    const myConnTab = await rec.findByText("我的连接");
    if (myConnTab) {
      await rec.clickAt(myConnTab.x, myConnTab.y, { moveMs: 280 });
      await sleep(1700);
      await rec.snap("06j_extreme_mcp_conns");
    }

    // 5c) 记忆页：长期运维记忆（展开首条记忆展示完整内容）
    await clickRail("rail-memory", 1100, "06k_extreme_memory");
    const firstMem = await rec.findRect(`
      const el = document.querySelector('details summary');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left + 120, y: r.top + r.height / 2 };
    `);
    if (firstMem) {
      await rec.clickAt(firstMem.x, firstMem.y, { moveMs: 240 });
      await sleep(1100);
    }

    // 5d) 设置页：模型提供方、上下文预算与思考强度
    await clickRail("rail-settings", 1900, "06l_extreme_settings");

    // 6) 回到当前对话 + 打开顶栏「任务历史」浮层查看跨服务器任务记录
    const currentTaskItem = await rec.findRect(`
      const el = document.querySelector('.extreme-core-task-item');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    `);
    if (currentTaskItem) {
      await rec.clickAt(currentTaskItem.x, currentTaskItem.y, { moveMs: 260 });
      await sleep(650);
    }
    const historyBtn = await rec.findRect(`
      const hdr = document.querySelector('.extreme-core-header');
      if (!hdr) return null;
      const btns = [...hdr.querySelectorAll('button')].filter(b => b.getBoundingClientRect().width > 0);
      // 优先按 aria-label/title 命中，否则取右侧工具组里倒数第 5 个按钮（在 返回 / 最小化 / 最大化 / 关闭 之前）
      const named = btns.find(b => ((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '')).includes('任务历史'));
      const target = named || btns[btns.length - 5];
      if (!target) return null;
      const r = target.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, aria: target.getAttribute('aria-label') || target.getAttribute('title') || '' };
    `);
    console.log("Task history btn:", historyBtn);
    if (historyBtn) {
      await rec.clickAt(historyBtn.x, historyBtn.y, { moveMs: 320 });
      await sleep(2200);
      await rec.snap("06m_extreme_history");
      await rec.pressKey("Escape", "Escape", 27);
      await sleep(750);
    }

    await rec.snap("06n_extreme_end");
    await rec.stopScene();
    }

    console.log(`\nALL SCENES DONE! Console errors: ${consoleErrors.length}`);
    cdp.ws.close();
  } finally {
    const killTree = (p) => {
      if (!p?.pid) return;
      try {
        spawn("taskkill", ["/PID", String(p.pid), "/T", "/F"], { stdio: "ignore" });
      } catch {}
    };
    killTree(chrome);
    killTree(vite);
    await sleep(300);
    try {
      await rm(userDir, { recursive: true, force: true });
    } catch {}
  }
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("FATAL:", err);
    process.exit(1);
  });
