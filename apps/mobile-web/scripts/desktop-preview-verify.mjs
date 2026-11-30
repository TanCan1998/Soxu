/**
 * Soxu 桌面工作台静态预览 —— 真实浏览器（Edge / Chromium）+ CDP 渲染与交互验收。
 *
 * 复用同目录 `viewport-matrix.mjs` 的 Edge headless 探测与手写最小 WebSocket CDP
 * 客户端（Node 内置 net/crypto，零新增依赖），扩展为：
 * 1. 目标桌面静态预览（无 Daemon）；
 * 2. 任意视口（默认 1440x900 / 1024x768 / 390x844）；
 * 3. Page.captureScreenshot 真实像素截图；
 * 4. 主题切换、设置弹窗、Diff 页签、输入舱发送 四类真实点击/键盘交互；
 * 5. 全程 Network + Runtime 观测：HTTP >=400、资源加载失败、控制台 error
 *    与未捕获异常都写进 `evidence.network` 并参与 `verdict.networkPass`；
 *    任一出现即判定失败，不以「布局看起来对」放行。
 *
 * 选择器一律用 aria-label / role / 文本，不依赖 data-testid。
 *
 * 前置：另开一个终端跑 `pnpm --dir apps/mobile-web run preview:desktop`。
 * 本脚本不自动启服，也不被 `preview:desktop` 依赖：无浏览器环境下 preview 仍可用。
 *
 * 零硬编码本机路径：浏览器路径、输出目录与目标地址均可通过参数或环境变量覆盖。
 */

import { spawn } from "node:child_process";
import { accessSync, mkdirSync, mkdtempSync, statSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { get as httpGet } from "node:http";

const EDGE_CANDIDATES = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
  "/usr/bin/microsoft-edge",
  "/usr/bin/microsoft-edge-stable",
  "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
];

const CHROMIUM_CANDIDATES = [
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Chromium.app/Contents/MacOS/Chromium",
];

const DEFAULT_URL = "http://127.0.0.1:4176/desktop.html";
const DEFAULT_CDP_PORT = 9232;

const DEFAULT_VIEWPORTS = [
  { name: "1440x900", width: 1440, height: 900 },
  { name: "1024x768", width: 1024, height: 768 },
  { name: "390x844", width: 390, height: 844 },
];

function printUsage() {
  console.log(`用法: node scripts/desktop-preview-verify.mjs [选项]

对已启动的桌面工作台静态预览做真实浏览器渲染与交互验收。

选项:
      --url <URL>          预览地址，默认 ${DEFAULT_URL}
      --out <目录>         截图与 evidence.json 输出目录，默认系统临时目录
      --edge <可执行路径>  浏览器可执行文件，默认自动探测 Edge / Chromium
      --cdp-port <端口>    CDP 调试端口，默认 ${DEFAULT_CDP_PORT}
      --viewports <列表>   视口列表，形如 1440x900,1024x768（默认三档）
  -h, --help               显示本帮助

环境变量（优先级低于命令行参数）:
  SOXU_PREVIEW_URL  SOXU_PREVIEW_OUT  SOXU_BROWSER_PATH  SOXU_CDP_PORT

前置: pnpm --dir apps/mobile-web run preview:desktop`);
}

function failUsage(message) {
  console.error(`✗ ${message}\n\n运行 \`node scripts/desktop-preview-verify.mjs --help\` 查看用法。`);
  process.exit(2);
}

function parseViewports(raw) {
  const viewports = raw
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean)
    .map((item) => {
      const match = /^(\d+)x(\d+)$/.exec(item);
      if (!match) failUsage(`视口格式非法: ${item}（应为 宽x高，例如 1440x900）`);
      return { name: item, width: Number(match[1]), height: Number(match[2]) };
    });
  if (viewports.length === 0) failUsage("视口列表为空");
  return viewports;
}

function parseArgs(argv) {
  const options = {
    url: process.env.SOXU_PREVIEW_URL ?? DEFAULT_URL,
    out: process.env.SOXU_PREVIEW_OUT ?? join(tmpdir(), "soxu-desktop-preview-evidence"),
    edge: process.env.SOXU_BROWSER_PATH ?? null,
    cdpPort: Number(process.env.SOXU_CDP_PORT ?? DEFAULT_CDP_PORT),
    viewports: DEFAULT_VIEWPORTS,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const readValue = (name) => {
      const value = argv[i + 1];
      if (value === undefined || value.startsWith("--")) failUsage(`参数 ${name} 缺少取值`);
      i += 1;
      return value;
    };
    if (arg === "-h" || arg === "--help") options.help = true;
    else if (arg === "--url") options.url = readValue(arg);
    else if (arg === "--out") options.out = readValue(arg);
    else if (arg === "--edge") options.edge = readValue(arg);
    else if (arg === "--cdp-port") options.cdpPort = Number(readValue(arg));
    else if (arg === "--viewports") options.viewports = parseViewports(readValue(arg));
    else failUsage(`未知参数: ${arg}`);
  }

  if (!Number.isInteger(options.cdpPort) || options.cdpPort < 1 || options.cdpPort > 65535) {
    failUsage(`CDP 端口取值非法: ${options.cdpPort}`);
  }
  return options;
}

function resolveBrowserPath(explicit) {
  const isExecutable = (p) => {
    try {
      accessSync(p);
      return true;
    } catch {
      return false;
    }
  };
  if (explicit) {
    if (!isExecutable(explicit)) failUsage(`指定的浏览器不存在或不可执行: ${explicit}`);
    return explicit;
  }
  const found = [...EDGE_CANDIDATES, ...CHROMIUM_CANDIDATES].find(isExecutable);
  if (!found) {
    console.error(
      [
        "✗ 未找到可用的 Edge / Chromium，无法执行真实浏览器渲染断言。",
        "  这不代表预览本身不可用，只是本验收脚本缺少浏览器。",
        "  可显式指定路径重试：",
        "    node scripts/desktop-preview-verify.mjs --edge \"<浏览器可执行文件路径>\"",
      ].join("\n"),
    );
    process.exit(2);
  }
  return found;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function httpJson(url, timeoutMs = 3000) {
  return new Promise((res, rej) => {
    const req = httpGet(url, { timeout: timeoutMs, family: 0 }, (resp) => {
      let body = "";
      resp.on("data", (c) => (body += c));
      resp.on("end", () => {
        try {
          res(JSON.parse(body));
        } catch {
          res({ __raw: body.slice(0, 40) });
        }
      });
    });
    req.on("timeout", () => req.destroy(new Error("timeout")));
    req.on("error", rej);
  });
}

/** 最小 WebSocket 客户端（客户端帧必须 MASK；CDP 只发文本帧）。共 88 行，与仓库既有实现一致。 */
class MinimalWs {
  constructor(socket) {
    this.socket = socket;
    this.buffer = Buffer.alloc(0);
    this.waiters = [];
    socket.on("data", (chunk) => {
      this.buffer = Buffer.concat([this.buffer, chunk]);
      this.drain();
    });
  }

  drain() {
    while (this.waiters.length > 0) {
      const frame = this.readFrame();
      if (!frame) return;
      this.waiters.shift()(frame);
    }
  }

  readFrame() {
    const buf = this.buffer;
    if (buf.length < 2) return null;
    const opcode = buf[0] & 0x0f;
    let len = buf[1] & 0x7f;
    let offset = 2;
    if (len === 126) {
      if (buf.length < 4) return null;
      len = buf.readUInt16BE(2);
      offset = 4;
    } else if (len === 127) {
      if (buf.length < 10) return null;
      len = Number(buf.readBigUInt64BE(2));
      offset = 10;
    }
    if (buf.length < offset + len) return null;
    const payload = buf.subarray(offset, offset + len);
    this.buffer = buf.subarray(offset + len);
    if (opcode === 0x8) return { opcode, text: null };
    if (opcode === 0x9) {
      this.sendRaw(Buffer.from(payload), 0x8a);
      return this.readFrame();
    }
    return { opcode, text: payload.toString("utf8") };
  }

  sendRaw(payload, firstByte = 0x81) {
    const mask = randomBytes(4);
    const len = payload.length;
    let header;
    if (len < 126) {
      header = Buffer.from([firstByte, 0x80 | len]);
    } else if (len < 65536) {
      header = Buffer.alloc(4);
      header[0] = firstByte;
      header[1] = 0x80 | 126;
      header.writeUInt16BE(len, 2);
    } else {
      header = Buffer.alloc(10);
      header[0] = firstByte;
      header[1] = 0x80 | 127;
      header.writeBigUInt64BE(BigInt(len), 2);
    }
    const masked = Buffer.from(payload);
    for (let i = 0; i < masked.length; i += 1) masked[i] ^= mask[i % 4];
    this.socket.write(Buffer.concat([header, mask, masked]));
  }

  sendText(text) {
    this.sendRaw(Buffer.from(text, "utf8"));
  }

  nextMessage() {
    return new Promise((resolve) => {
      this.waiters.push(resolve);
      this.drain();
    });
  }
}

async function openWs(wsUrl) {
  const url = new URL(wsUrl);
  const socket = connect({ host: url.hostname, port: Number(url.port) }, () => {
    const key = randomBytes(16).toString("base64");
    socket.write(
      `GET ${url.pathname}${url.search} HTTP/1.1\r\n` +
        `Host: ${url.hostname}:${url.port}\r\n` +
        `Upgrade: websocket\r\nConnection: Upgrade\r\n` +
        `Sec-WebSocket-Key: ${key}\r\nSec-WebSocket-Version: 13\r\n\r\n`,
    );
  });
  let ws = null;
  await new Promise((resolve, reject) => {
    let header = Buffer.alloc(0);
    const onData = (chunk) => {
      header = Buffer.concat([header, chunk]);
      if (header.includes("\r\n\r\n")) {
        socket.off("data", onData);
        if (!header.toString("latin1").startsWith("HTTP/1.1 101")) {
          reject(new Error("WebSocket 握手失败"));
          return;
        }
        const rest = header.subarray(header.indexOf("\r\n\r\n") + 4);
        ws = new MinimalWs(socket);
        if (rest.length > 0) ws.buffer = Buffer.from(rest);
        resolve(ws);
      }
    };
    socket.on("data", onData);
    socket.on("error", reject);
  });
  return ws;
}

function makeCdp(ws, onEvent = () => {}) {
  let id = 0;
  return async function call(method, params = {}) {
    id += 1;
    ws.sendText(JSON.stringify({ id, method, params }));
    for (;;) {
      const msg = await ws.nextMessage();
      if (msg.text === null) throw new Error("CDP 连接关闭");
      const parsed = JSON.parse(msg.text);
      if (parsed.method) onEvent(parsed);
      if (parsed.id === id) {
        if (parsed.error) throw new Error(`${method}: ${parsed.error.message}`);
        return parsed.result ?? {};
      }
    }
  };
}

/** 逐视口布局与关键区域探针。 */
const MOCK_TELEMETRY_MARKERS = ["$31.49", "94.4 tok/s", "86.4%"];
const EVAL_LAYOUT = `(() => {
  const q = (sel) => document.querySelector(sel);
  const rectOf = (el) => {
    if (!el) return null;
    const r = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    return {
      x: Math.round(r.x), y: Math.round(r.y),
      w: Math.round(r.width), h: Math.round(r.height),
      visible:
        r.width > 0 && r.height > 0 &&
        cs.visibility !== "hidden" && cs.display !== "none" && Number(cs.opacity) > 0.05,
      inViewport: r.right > 0 && r.bottom > 0 && r.left < window.innerWidth && r.top < window.innerHeight,
    };
  };
  const de = document.documentElement;
  const left = q('aside[aria-label="快速对话与项目工作树"]');
  const right = q('aside[aria-label="上下文与代码审阅栏"]');
  const main = q("main");
  const ta = q("textarea");
  const composer = ta ? ta.closest("form") ?? ta.parentElement : null;
  return {
    url: location.href,
    title: document.title,
    theme: de.dataset.theme ?? null,
    bodyBg: getComputedStyle(document.body).backgroundColor,
    innerWidth: window.innerWidth,
    innerHeight: window.innerHeight,
    scrollWidth: de.scrollWidth,
    clientWidth: de.clientWidth,
    scrollHeight: de.scrollHeight,
    clientHeight: de.clientHeight,
    overflowX: de.scrollWidth - de.clientWidth,
    textLength: document.body.innerText.length,
    present: {
      leftSidebar: !!left,
      main: !!main,
      rightInspector: !!right,
      composerTextarea: !!ta,
      turnAnchors: document.querySelectorAll('[id^="turn-"]').length,
      themeButton: !!q('button[aria-label="切换至日光浅色主题"], button[aria-label="切换至 Pure Black 纯黑主题"]'),
      settingsButton: !!q('button[aria-label="系统设置"]'),
      sendButton: !!q('button[aria-label="发送指令"]'),
      mockBanner: !!q('[role="status"][aria-label="Mock 设计预览，非真实 Daemon"]'),
    },
    mockIdentity: {
      bannerText: (q('[role="status"][aria-label="Mock 设计预览，非真实 Daemon"]')?.textContent ?? "").trim(),
      // Mock 设计预览不得出现可被误读为真实计费/性能的数值
      fabricatedMarkers: ${JSON.stringify(MOCK_TELEMETRY_MARKERS)}.filter((m) => document.body.innerText.includes(m)),
      hasNeutralTelemetry: document.body.innerText.includes("上下文 —") && document.body.innerText.includes("费用 — 速度 —"),
    },
    rects: {
      leftSidebar: rectOf(left),
      timeline: rectOf(main),
      composer: rectOf(composer),
      rightInspector: rectOf(right),
    },
    tabs: [...document.querySelectorAll('[role="tab"]')].map((t) => ({
      text: t.textContent.trim(),
      selected: t.getAttribute("aria-selected"),
    })),
    sampleText: document.body.innerText.replace(/\\s+/g, " ").slice(0, 200),
  };
})()`;

async function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    printUsage();
    return;
  }
  const TARGET_URL = options.url;
  const OUT_DIR = options.out;
  const CDP_PORT = options.cdpPort;
  const VIEWPORTS = options.viewports;

  mkdirSync(OUT_DIR, { recursive: true });
  const evidence = {
    script: "desktop-preview-verify",
    issue: 242,
    startedAt: new Date().toISOString(),
    targetUrl: TARGET_URL,
    outDir: OUT_DIR,
    edgePath: null,
    viewports: [],
    interactions: [],
    screenshots: [],
    network: null,
    verdict: null,
  };

  const edge = resolveBrowserPath(options.edge);
  evidence.edgePath = edge;

  // 预览服务需由 `pnpm --dir apps/mobile-web run preview:desktop` 单独启动，本脚本不自启。
  // 取不到页面时给出可执行指引，而不是抛出裸 `TypeError: fetch failed`。
  let probe;
  try {
    probe = await (await fetch(TARGET_URL)).text();
  } catch (error) {
    console.error(
      [
        `✗ 无法访问预览地址：${TARGET_URL}`,
        `    原因: ${error?.cause?.code ?? error?.message ?? error}`,
        "  本脚本不自动启服，请先在另一个终端启动静态预览：",
        "    pnpm --dir apps/mobile-web run preview:desktop",
        "  若预览已在其他端口运行，显式指定地址：",
        "    node scripts/desktop-preview-verify.mjs --url http://127.0.0.1:<端口>/desktop.html",
      ].join("\n"),
    );
    process.exit(2);
  }
  // 证据里的字节数必须是真实 UTF-8 字节：String#length 是 UTF-16 码元数，
  // 中文页面会低报（实测 743023 码元 vs 759931 字节），不可当作字节数上报。
  evidence.servedHtmlBytes = Buffer.byteLength(probe, "utf8");
  evidence.servedHtmlChars = probe.length;
  evidence.servedHasAppRoot = /id="?app"?/.test(probe);

  const browser = spawn(
    edge,
    [
      "--headless=new",
      `--remote-debugging-port=${CDP_PORT}`,
      `--user-data-dir=${mkdtempSync(join(tmpdir(), "soxu-preview-verify-"))}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-gpu",
      "--force-device-scale-factor=1",
      "--hide-crash-restore-bubble",
      "about:blank",
    ],
    { stdio: "ignore" },
  );

  let cdp;
  try {
    let target = null;
    for (let i = 0; i < 40; i += 1) {
      try {
        const list = await httpJson(`http://127.0.0.1:${CDP_PORT}/json/list`);
        target = list.find((t) => t.type === "page") ?? null;
        if (target) break;
      } catch {
        /* 等待 CDP 就绪 */
      }
      await sleep(500);
    }
    if (!target) {
      console.error("✗ Edge CDP 未就绪（降级，不视为通过）");
      process.exit(2);
    }
    const versionInfo = await httpJson(`http://127.0.0.1:${CDP_PORT}/json/version`);
    evidence.browser = versionInfo.Browser;
    evidence.userAgent = versionInfo["User-Agent"];

    const ws = await openWs(target.webSocketDebuggerUrl);
    const network = {
      requests: new Map(),
      responses: [],
      failedResponses: [],
      loadFailures: [],
      webSocketCreated: [],
      webSocketHandshakes: [],
      consoleErrors: [],
      uncaughtExceptions: [],
    };
    cdp = makeCdp(ws, (event) => {
      const params = event.params ?? {};
      switch (event.method) {
        case "Network.requestWillBeSent":
          network.requests.set(params.requestId, params.request.url);
          break;
        case "Network.responseReceived": {
          const response = {
            url: params.response.url,
            status: params.response.status,
            mimeType: params.response.mimeType,
            resourceType: params.type ?? null,
          };
          network.responses.push(response);
          if (response.status >= 400) network.failedResponses.push(response);
          break;
        }
        case "Network.loadingFailed":
          network.loadFailures.push({
            url: network.requests.get(params.requestId) ?? "",
            errorText: params.errorText,
            canceled: params.canceled ?? false,
          });
          break;
        case "Network.webSocketCreated":
          network.webSocketCreated.push({ url: params.url });
          break;
        case "Network.webSocketHandshakeResponseReceived":
          network.webSocketHandshakes.push({
            url: params.response?.url ?? "",
            status: params.response?.status ?? null,
          });
          break;
        case "Network.webSocketFrameError":
          network.loadFailures.push({
            url: params.url ?? "",
            errorText: params.errorMessage ?? "WebSocket frame error",
            canceled: false,
          });
          break;
        case "Runtime.consoleAPICalled":
          if (params.type === "error") {
            network.consoleErrors.push({
              type: params.type,
              text: (params.args ?? [])
                .map((arg) => arg.value ?? arg.description ?? "")
                .join(" ")
                .slice(0, 500),
            });
          }
          break;
        case "Runtime.exceptionThrown":
          network.uncaughtExceptions.push({
            text: params.exceptionDetails?.text ?? "uncaught exception",
            description: params.exceptionDetails?.exception?.description?.slice(0, 500) ?? null,
          });
          break;
        default:
          break;
      }
    });
    await cdp("Page.enable");
    await cdp("Runtime.enable");
    await cdp("Network.enable");

    const evaluate = async (expression) => {
      const { result, exceptionDetails } = await cdp("Runtime.evaluate", {
        expression,
        returnByValue: true,
        awaitPromise: true,
        userGesture: true,
      });
      if (exceptionDetails) {
        throw new Error(`页面脚本异常: ${exceptionDetails.text} ${exceptionDetails.exception?.description ?? ""}`);
      }
      return result.value;
    };

    const shot = async (name) => {
      const { data } = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
      const file = join(OUT_DIR, `${name}.png`);
      writeFileSync(file, Buffer.from(data, "base64"));
      const bytes = statSync(file).size;
      evidence.screenshots.push({ name, file, bytes });
      return { file, bytes };
    };

    /** 取表达式选中元素的可点击中心点（元素必须可见且命中测试通过）。 */
    const centerOf = async (expression) => {
      const point = await evaluate(`(() => {
        const el = ${expression};
        if (!el) throw new Error('目标元素不存在');
        const r = el.getBoundingClientRect();
        if (r.width === 0 || r.height === 0) throw new Error('目标元素尺寸为零');
        const x = Math.round(r.x + r.width / 2);
        const y = Math.round(r.y + r.height / 2);
        const hit = document.elementFromPoint(x, y);
        return { x, y, hit: hit ? (hit === el || el.contains(hit) || hit.contains(el)) : false, tag: el.tagName, text: (el.textContent || '').trim().slice(0, 24) };
      })()`);
      return point;
    };

    /** CDP 真实鼠标左键点击（产生 pointerdown/mousedown/focus/click 完整序列）。 */
    const realClick = async (expression) => {
      const p = await centerOf(expression);
      const base = { x: p.x, y: p.y, button: "left", buttons: 1, clickCount: 1, pointerType: "mouse" };
      await cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y, button: "none", buttons: 0, pointerType: "mouse" });
      await cdp("Input.dispatchMouseEvent", { type: "mousePressed", ...base });
      await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", ...base, buttons: 0 });
      return p;
    };

    const mount = async () => {
      for (let i = 0; i < 60; i += 1) {
        const ok = await evaluate(
          `!!document.querySelector('main') && document.body.innerText.length > 400 && !!document.querySelector('textarea')`,
        );
        if (ok) return true;
        await sleep(150);
      }
      return false;
    };

    // ---------- 1. 三视口渲染断言 ----------
    for (const vp of VIEWPORTS) {
      await cdp("Emulation.setDeviceMetricsOverride", {
        width: vp.width,
        height: vp.height,
        deviceScaleFactor: 1,
        mobile: false,
      });
      await cdp("Page.navigate", { url: TARGET_URL });
      await sleep(900);
      const mounted = await mount();
      await sleep(600);
      const layout = await evaluate(EVAL_LAYOUT);
      const image = await shot(`viewport-${vp.name}`);
      const noOverflow = layout.scrollWidth <= layout.clientWidth;
      const regions = layout.rects;
      // 关键区域可见性：该视口下应当展示的区必须真实有像素且在视口内
      const leftExpected = vp.width >= 900;
      const rightExpected = vp.width >= 1120;
      const leftOk = leftExpected ? !!regions.leftSidebar?.visible && !!regions.leftSidebar?.inViewport : true;
      const rightOk = rightExpected ? !!regions.rightInspector?.visible && !!regions.rightInspector?.inViewport : true;
      const timelineOk = !!regions.timeline?.visible && !!regions.timeline?.inViewport;
      const composerOk = !!regions.composer?.visible && !!regions.composer?.inViewport;
      // Mock 身份：页顶常驻 Mock 标识可见，且无伪造计费/性能数值
      const mockIdentityOk =
        !!layout.present.mockBanner &&
        layout.mockIdentity.bannerText.includes("Mock") &&
        layout.mockIdentity.bannerText.includes("非真实 Daemon") &&
        layout.mockIdentity.fabricatedMarkers.length === 0;
      evidence.viewports.push({
        viewport: vp,
        mounted,
        layout,
        checks: { noOverflow, leftOk, rightOk, timelineOk, composerOk, leftExpected, rightExpected, mockIdentityOk },
        pass: mounted && noOverflow && leftOk && rightOk && timelineOk && composerOk && mockIdentityOk,
        screenshot: image,
      });
    }

    // ---------- 2. 交互验收（1440x900 基准）----------
    await cdp("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await cdp("Page.navigate", { url: TARGET_URL });
    await sleep(900);
    await mount();
    await sleep(600);

    const THEME_SEL = 'button[aria-label="切换至日光浅色主题"], button[aria-label="切换至 Pure Black 纯黑主题"]';

    // 2.1 主题切换
    const themeBefore = await evaluate(
      `({ theme: document.documentElement.dataset.theme, bg: getComputedStyle(document.body).backgroundColor, label: document.querySelector('${THEME_SEL}').getAttribute('aria-label') })`,
    );
    const themeClick = await realClick(`document.querySelector('${THEME_SEL}')`);
    await sleep(1100);
    const themeAfter = await evaluate(
      `({ theme: document.documentElement.dataset.theme, bg: getComputedStyle(document.body).backgroundColor, label: document.querySelector('${THEME_SEL}').getAttribute('aria-label') })`,
    );
    const themeImage = await shot("interaction-theme-toggle");
    evidence.interactions.push({
      name: "主题切换",
      clickPoint: themeClick,
      before: themeBefore,
      after: themeAfter,
      pass: themeBefore.theme !== themeAfter.theme && themeBefore.bg !== themeAfter.bg,
      screenshot: themeImage,
    });
    // 切回纯黑，保持后续证据基线一致
    await realClick(`document.querySelector('${THEME_SEL}')`);
    await sleep(1100);
    evidence.interactions.push({
      name: "主题切回纯黑",
      theme: await evaluate(`document.documentElement.dataset.theme`),
      pass: (await evaluate(`document.documentElement.dataset.theme`)) === "dark",
    });

    // 2.2 设置弹窗（点击 + Esc 键盘关闭）
    const dialogsBefore = await evaluate(`document.querySelectorAll('[role="dialog"]').length`);
    const settingsClick = await realClick(`document.querySelector('button[aria-label="系统设置"]')`);
    await sleep(800);
    const settingsOpen = await evaluate(`(() => {
      const d = document.querySelector('[role="dialog"]');
      return {
        count: document.querySelectorAll('[role="dialog"]').length,
        heading: d ? d.innerText.replace(/\\s+/g, ' ').slice(0, 120) : null,
        rect: d ? (r => ({ w: Math.round(r.width), h: Math.round(r.height) }))(d.getBoundingClientRect()) : null,
      };
    })()`);
    const settingsImage = await shot("interaction-settings-dialog");
    await cdp("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await cdp("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await sleep(700);
    const dialogsAfterEsc = await evaluate(`document.querySelectorAll('[role="dialog"]').length`);
    evidence.interactions.push({
      name: "设置弹窗（点击打开 / Esc 关闭）",
      clickPoint: settingsClick,
      dialogsBefore,
      opened: settingsOpen,
      dialogsAfterEsc,
      pass: settingsOpen.count > dialogsBefore && dialogsAfterEsc === 0,
      screenshot: settingsImage,
    });

    // 2.3 Diff 页签切换（Inspector 默认即「变更对比」，故做 产物 → 变更对比 真往返切换）
    // Radix Tabs 的 Trigger 靠 onMouseDown 激活，必须发真实鼠标事件
    const tabEl = (label) =>
      `[...document.querySelectorAll('[role="tab"]')].find(t => t.textContent.trim() === '${label}')`;
    const inspectorState = `(() => {
      const aside = document.querySelector('aside[aria-label="上下文与代码审阅栏"]');
      const tabs = [...document.querySelectorAll('[role="tab"]')].filter(t => aside && aside.contains(t));
      const body = aside ? aside.innerText.replace(/\\s+/g, ' ') : '';
      return {
        activeTab: (tabs.find(t => t.getAttribute('aria-selected') === 'true') || {}).textContent ?? null,
        diffRows: document.querySelectorAll('.soxu-mono, [class*="font-mono"]').length,
        hasDiffPaths: body.includes('crates/soxu-drivers/src/lib.rs'),
        hasArtifact: body.includes('原生驱动热纠偏降级与沙箱隔离实施方案'),
        bodyLen: body.length,
        head: body.slice(0, 200),
      };
    })()`;
    const tabsBefore = await evaluate(
      `[...document.querySelectorAll('[role="tab"]')].map(t => ({ text: t.textContent.trim(), selected: t.getAttribute('aria-selected') }))`,
    );
    const diffBaseline = await evaluate(inspectorState);
    // 切到「产物」
    const artifactClick = await realClick(tabEl("产物"));
    await sleep(700);
    const artifactState = await evaluate(inspectorState);
    const artifactImage = await shot("interaction-inspector-artifact");
    // 切回「变更对比」
    const diffClick = await realClick(tabEl("变更对比"));
    await sleep(700);
    const diffReturn = await evaluate(inspectorState);
    const diffImage = await shot("interaction-diff-tab");
    evidence.interactions.push({
      name: "Diff 页签往返切换（变更对比 → 产物 → 变更对比）",
      tabsBefore,
      diffBaseline,
      clickPoints: { artifact: artifactClick, diff: diffClick },
      artifactState,
      diffReturn,
      pass:
        diffBaseline.activeTab === "变更对比" &&
        artifactState.activeTab === "产物" &&
        artifactState.hasArtifact &&
        diffReturn.activeTab === "变更对比" &&
        diffReturn.hasDiffPaths,
      screenshots: [artifactImage, diffImage],
    });

    // 2.4 输入舱发送
    const beforeSend = await evaluate(
      `({ textLen: document.body.innerText.length, turnAnchors: document.querySelectorAll('[id^="turn-"]').length })`,
    );
    // 真实聚焦 + 真实键入（Input.insertText 会产生可信 input 事件，React 受控组件会真正更新）
    const TA_SEL = `(document.querySelector('main textarea') ?? document.querySelector('textarea'))`;
    const taClick = await realClick(TA_SEL);
    await sleep(250);
    await cdp("Input.insertText", { text: "视口验收指令：请汇报三视口渲染结果与水平溢出情况" });
    await sleep(400);
    const typed = await evaluate(`(() => {
      const ta = ${TA_SEL};
      if (!ta) throw new Error('未找到输入舱 textarea');
      return { valueLen: ta.value.length, focused: document.activeElement === ta, value: ta.value };
    })()`);
    await sleep(250);
    const sendClick = await realClick(`document.querySelector('button[aria-label="发送指令"]')`);
    const sendClicked = await evaluate(`(() => {
      const btn = document.querySelector('button[aria-label="发送指令"]');
      const composer = document.querySelector('main textarea');
      const footer = composer ? composer.closest('div') : null;
      return {
        sendButtonStillPresent: !!btn,
        composerActionLabels: footer
          ? [...footer.querySelectorAll('button')].map(b => b.getAttribute('aria-label')).filter(Boolean)
          : [],
      };
    })()`);
    await sleep(1200);
    const afterSend = await evaluate(`(() => {
      const text = document.body.innerText;
      const ta = document.querySelector('main textarea') ?? document.querySelector('textarea');
      return {
        textLen: text.length,
        turnAnchors: document.querySelectorAll('[id^="turn-"]').length,
        echoed: text.includes('视口验收指令'),
        composerValueLen: ta ? ta.value.length : -1,
        pointerEvents: ta ? getComputedStyle(ta).pointerEvents : null,
      };
    })()`);
    const sendImage = await shot("interaction-composer-send");
    evidence.interactions.push({
      name: "输入舱发送",
      inputClick: taClick,
      sendClick,
      typed,
      sendClicked,
      before: beforeSend,
      after: afterSend,
      pass: afterSend.echoed && afterSend.composerValueLen === 0,
      screenshot: sendImage,
    });

    evidence.network = {
      responses: network.responses,
      failedResponses: network.failedResponses,
      loadFailures: network.loadFailures,
      webSocketCreated: network.webSocketCreated,
      webSocketHandshakes: network.webSocketHandshakes,
      consoleErrors: network.consoleErrors,
      uncaughtExceptions: network.uncaughtExceptions,
      counts: {
        responses: network.responses.length,
        failedResponses: network.failedResponses.length,
        loadFailures: network.loadFailures.length,
        webSocketCreated: network.webSocketCreated.length,
        webSocketHandshakes: network.webSocketHandshakes.length,
        consoleErrors: network.consoleErrors.length,
        uncaughtExceptions: network.uncaughtExceptions.length,
      },
    };
    const allVpPass = evidence.viewports.every((v) => v.pass);
    const allInteractPass = evidence.interactions.filter((i) => "pass" in i).every((i) => i.pass);
    const networkPass =
      network.failedResponses.length === 0 &&
      network.loadFailures.length === 0 &&
      network.consoleErrors.length === 0 &&
      network.uncaughtExceptions.length === 0;
    evidence.verdict = {
      viewportsPass: allVpPass,
      interactionsPass: allInteractPass,
      networkPass,
      pass: allVpPass && allInteractPass && networkPass,
    };
    evidence.finishedAt = new Date().toISOString();

    const outJson = join(OUT_DIR, "evidence.json");
    writeFileSync(outJson, JSON.stringify(evidence, null, 2), "utf8");
    console.log(JSON.stringify({ outJson, verdict: evidence.verdict, screenshots: evidence.screenshots.length }));
    process.exitCode = evidence.verdict.pass ? 0 : 1;
  } finally {
    browser.kill();
  }
}

main().catch((err) => {
  console.error("✗ 断言执行失败:", err?.stack ?? err);
  process.exit(2);
});
