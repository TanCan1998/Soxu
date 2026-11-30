/**
 * 真实 Daemon 预览的浏览器端到端验收（Issue #264）。
 *
 * 与 `desktop-preview-verify.mjs`（Mock 单文件预览）不同，本脚本验收的是**真实链路**：
 * 真实 `soxu-daemon` → 同源代理 → 真实 PWA（`src/main.tsx`）→ 真实 WS。
 *
 * 一次运行完成：
 * 1. 启动真实守护进程（临时数据目录）与预览栈（`real-preview-stack.mjs`）；
 * 2. 系统 Edge/Chromium headless + CDP：在**配对页面上真实输入 6 位码并点击**
 *    完成真实配对（不是直接塞 localStorage）；
 * 3. 断言配对响应 `pairing_claimed`、WS 握手 101、ServerHello 快照帧全部过线；
 * 4. 从 Node 侧用已配对设备的 Bearer 调一次 `update_preferences`，断言浏览器 WS
 *    真的收到 `preferences_changed` 增量事件（真实事件，不是本地模拟）；
 * 5. 三视口（1440x900 / 1024x768 / 390x844）截图 + `overflowX` + 关键区域可见性；
 * 6. daemon / node / 浏览器工作集三次采样（附采样命令与时间点）；
 * 7. 停栈并复核两个端口均已释放；
 * 8. 全程 Network + Runtime 观测：HTTP >=400、资源加载失败、WebSocket 帧错误、
 *    控制台 error 与未捕获异常均写入 `evidence.network` 并参与 verdict；
 *    任一出现即失败，不以「主链路通了」放行。
 *
 * 前置：`pnpm --dir apps/mobile-web run build`（本脚本不代为构建，也不触发 Rust 编译）。
 * 证据（截图与 evidence.json）只写 `--out`，默认系统临时目录，绝不写入仓库。
 *
 * 环境不足（无浏览器 / 无产物 / 无守护进程二进制）一律退出码 2 明确降级，不冒充通过。
 */

import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { CdpClient, findBrowserExecutable, httpJson, isProcessAlive, sleep, waitFor } from "./cdp-client.mjs";
import {
  DEFAULT_DAEMON_PORT,
  DEFAULT_PREVIEW_PORT,
  mintPairingCode,
  probePort,
  startStack,
} from "./real-preview-stack.mjs";

const DEFAULT_VIEWPORTS = [
  { name: "1440x900", width: 1440, height: 900 },
  { name: "1024x768", width: 1024, height: 768 },
  { name: "390x844", width: 390, height: 844 },
];

/** `preview-data.ts` 里的演示标记：真实链路页面里绝不应出现。 */
const MOCK_MARKERS = ["~/projects/Soxu", "gemini-4-carbon", "主工作目录：纯黑设计系统", "Mock 设计预览"];

/**
 * 遥测与编辑器标签的旧硬编码 demo 常量：
 * `$31.49` / `94.4 tok/s` / `86.4%` 与 `crates/soxu-drivers/src/lib.rs:22-27` 文件 chip
 * 曾作为 `main.tsx` 初始 state 写死，看似真实数据但并非守护进程下发。
 * 真实模式下不得出现：遥测缺失应显 `—`，标签初始为空。
 */
const FABRICATED_TELEMETRY_MARKERS = [
  "$31.49",
  "94.4 tok/s",
  "86.4%",
  "crates/soxu-drivers/src/lib.rs:22-27",
];

/**
 * 已认证界面的判定表达式。
 *
 * 不能用空态文案「守护服务已连接，暂无会话」当唯一已认证标志：那是 `hasNoTargets` 分支独有
 * 的零会话引导态，真实数据目录里一旦存在快速对话或工作区，页面渲染的是工作台，空态文案
 * 不会出现（用 `--data-dir` 复用数据时必然命中）。
 *
 * 同样不能用笼统的「#数字」：重载后首帧先渲染空态、快照到达后才换成工作台，只等游标会把
 * 竞态当通过。因此有快照目标时必须等到目标标题真实出现，没有目标时才回到零会话引导态。
 */
function authenticatedReadyExpr(titles) {
  return `(() => {
    const text = document.body.innerText;
    if (text.includes('尚未与守护服务配对') || text.includes('验证指纹并上线')) return false;
    const titles = ${JSON.stringify(titles ?? [])};
    if (titles.length > 0) return titles.some((title) => text.includes(title));
    return text.includes('守护服务已连接，暂无会话');
  })()`;
}

/** 配对成功后配对表单消失（表单内文案均不再出现）。 */
const PAIRING_FORM_GONE_EXPR = `(() => {
  const text = document.body.innerText;
  return !text.includes('尚未与守护服务配对') && !text.includes('验证指纹并上线');
})()`;

/**
 * 环境不足（无浏览器 / CDP 不可用）的降级错误。
 *
 * 必须作为异常抛出而不是 `process.exit(2)`：`process.exit` 会**跳过 finally**，
 * 留下未关的预览栈、守护进程、浏览器与 CDP 连接，属于真实的资源泄漏。
 */
class EnvironmentFailure extends Error {
  constructor(message) {
    super(message);
    this.name = "EnvironmentFailure";
  }
}

function printUsage() {
  console.log(`用法: node scripts/real-preview-verify.mjs [选项]

对「真实 daemon + 真实 PWA」预览做端到端验收（自行启停守护进程与预览服务）。

选项:
  --out <目录>          截图与 evidence.json 输出目录，默认系统临时目录
      --edge <可执行路径> 浏览器可执行文件，默认自动探测 Edge/Chromium
      --cdp-port <端口>   CDP 调试端口，默认 9233
  -p, --port <端口>      预览端口，默认 ${DEFAULT_PREVIEW_PORT}
      --daemon-port <端口> 守护进程端口，默认 ${DEFAULT_DAEMON_PORT}
      --daemon <可执行文件> 指定 soxu-daemon（默认自动探测）
      --root <目录>      PWA 产物目录，默认 apps/mobile-web/dist
      --data-dir <目录>  复用指定守护进程数据目录（默认每次新建临时目录）
      --viewports <列表>  视口列表，默认 1440x900,1024x768,390x844
      --expect-sessions <n> 断言快照至少含 n 个可预览目标（工作区 + 快速对话），且标题在界面可见
  -h, --help             显示本帮助

环境变量: SOXU_PREVIEW_OUT SOXU_BROWSER_PATH SOXU_CDP_PORT SOXU_DAEMON_BIN SOXU_PWSH`);
}

function failUsage(message) {
  console.error(`✗ ${message}\n\n运行 \`node scripts/real-preview-verify.mjs --help\` 查看用法。`);
  process.exit(2);
}

function parseViewports(raw) {
  return raw
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean)
    .map((item) => {
      const match = /^(\d+)x(\d+)$/.exec(item);
      if (!match) failUsage(`视口格式非法: ${item}（应为 宽x高，例如 1440x900）`);
      return { name: item, width: Number(match[1]), height: Number(match[2]) };
    });
}

function parseArgs(argv) {
  const options = {
    out: process.env.SOXU_PREVIEW_OUT ?? join(tmpdir(), "soxu-real-preview-evidence"),
    edge: process.env.SOXU_BROWSER_PATH ?? null,
    cdpPort: Number(process.env.SOXU_CDP_PORT ?? 9233),
    port: Number(process.env.SOXU_PREVIEW_PORT ?? DEFAULT_PREVIEW_PORT),
    daemonPort: Number(process.env.SOXU_PREVIEW_DAEMON_PORT ?? DEFAULT_DAEMON_PORT),
    daemonBinary: process.env.SOXU_DAEMON_BIN ?? null,
    root: process.env.SOXU_PREVIEW_ROOT ?? null,
    dataDir: process.env.SOXU_PREVIEW_DATA_DIR ?? null,
    expectTargets: Number(process.env.SOXU_EXPECT_SESSIONS ?? 0),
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
    else if (arg === "--out") options.out = readValue(arg);
    else if (arg === "--edge") options.edge = readValue(arg);
    else if (arg === "--cdp-port") options.cdpPort = Number(readValue(arg));
    else if (arg === "-p" || arg === "--port") options.port = Number(readValue(arg));
    else if (arg === "--daemon-port") options.daemonPort = Number(readValue(arg));
    else if (arg === "--daemon") options.daemonBinary = readValue(arg);
    else if (arg === "--root") options.root = readValue(arg);
    else if (arg === "--data-dir") options.dataDir = readValue(arg);
    else if (arg === "--viewports") options.viewports = parseViewports(readValue(arg));
    else if (arg === "--expect-sessions") {
      const raw = readValue(arg);
      if (!/^\d+$/.test(raw)) failUsage(`--expect-sessions 需要非负整数，收到: ${raw}`);
      options.expectTargets = Number(raw);
    }
    else failUsage(`未知参数: ${arg}`);
  }
  return options;
}

function resolveBrowserPath(explicit) {
  if (explicit && !findBrowserExecutable(explicit)) {
    failUsage(`指定的浏览器不存在或不可执行: ${explicit}`);
  }
  const found = findBrowserExecutable(explicit);
  if (!found) {
    console.error(
      [
        "✗ 未找到可用的 Edge / Chromium，无法执行真实浏览器验收（降级，不视为通过）。",
        "  这不代表预览不可用，只是本机缺少可驱动浏览器；可显式指定：",
        '    node scripts/real-preview-verify.mjs --edge "<浏览器可执行文件路径>"',
      ].join("\n"),
    );
    process.exit(2);
  }
  return found;
}

/** 工作集采样：用 PowerShell 取真实进程内存，单位 MiB（附可复核的采样命令）。 */
function sampleWorkingSets(pids, label) {
  const shell = process.env.SOXU_PWSH ?? "pwsh";
  const command = `Get-Process -Id ${pids.join(",")} -ErrorAction SilentlyContinue | Select-Object Id,ProcessName,WorkingSet64,PrivateMemorySize64 | ConvertTo-Json -Compress`;
  const at = new Date().toISOString();
  let rows = [];
  try {
    const result = spawnSync(shell, ["-NoProfile", "-Command", command], { encoding: "utf8" });
    const raw = (result.stdout ?? "").trim();
    if (raw) {
      const parsed = JSON.parse(raw);
      rows = (Array.isArray(parsed) ? parsed : [parsed]).map((row) => ({
        pid: row.Id,
        process: row.ProcessName,
        workingSetMiB: Number((row.WorkingSet64 / 1024 / 1024).toFixed(1)),
        privateMiB: Number((row.PrivateMemorySize64 / 1024 / 1024).toFixed(1)),
      }));
    }
  } catch (error) {
    rows = [{ error: error?.message ?? String(error) }];
  }
  return { label, at, command, shell, rows };
}

function redactWsUrl(url) {
  try {
    const parsed = new URL(url);
    if (parsed.searchParams.has("token")) parsed.searchParams.set("token", "<redacted>");
    return parsed.toString();
  } catch {
    return url.replace(/token=[^&]*/g, "token=<redacted>");
  }
}

function snapshotCounts(snapshot) {
  if (!snapshot || typeof snapshot !== "object") return {};
  const counts = {};
  for (const [key, value] of Object.entries(snapshot)) {
    if (Array.isArray(value)) counts[key] = value.length;
  }
  return counts;
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    printUsage();
    return;
  }

  mkdirSync(options.out, { recursive: true });
  const evidence = {
    script: "real-preview-verify",
    issue: 264,
    startedAt: new Date().toISOString(),
    outDir: options.out,
    environment: {
      node: process.version,
      platform: `${process.platform}-${process.arch}`,
      powershell: process.env.SOXU_PWSH ?? "pwsh",
    },
    stack: null,
    pairing: null,
    ws: null,
    realEvent: null,
    viewports: [],
    pairingViewports: [],
    screenshots: [],
    memory: null,
    teardown: null,
    verdict: null,
  };

  const browserPath = resolveBrowserPath(options.edge);
  evidence.browser = { path: browserPath };

  // ---------- 1. 启动真实守护进程 + 预览栈 ----------
  const stack = await startStack({
    host: "127.0.0.1",
    port: options.port,
    daemonPort: options.daemonPort,
    root: options.root ?? undefined,
    daemonBinary: options.daemonBinary ?? undefined,
    dataDir: options.dataDir ?? undefined,
  });
  const daemonBinaryStat = statSync(stack.daemonBinary);
  evidence.stack = {
    url: stack.url,
    daemonEndpoint: stack.daemonEndpoint,
    daemonBinary: stack.daemonBinary,
    daemonBinaryBytes: daemonBinaryStat.size,
    daemonBinaryMtime: daemonBinaryStat.mtime.toISOString(),
    daemonPid: stack.daemonPid,
    nodePid: process.pid,
    nodeRole: "预览代理与验收脚本同进程（preview:real 时该进程即预览服务）",
    distEntry: stack.distEntry,
    distBytes: statSync(stack.distEntry).size,
    dataDir: stack.dataDir,
    logDir: stack.logDir,
  };

  const browserProfile = mkdtempSync(join(tmpdir(), "soxu-real-preview-profile-"));
  let browser = null;
  let cdp = null;
  const failures = [];
  const check = (name, ok, detail) => {
    if (!ok) failures.push({ name, detail });
    return ok;
  };

  // 任何失败（含环境降级）都走统一 catch/finally：先收敛浏览器、CDP 与预览栈，再写证据
  let thrown = null;
  let net = null;
  try {
    browser = spawn(
      browserPath,
      [
        "--headless=new",
        `--remote-debugging-port=${options.cdpPort}`,
        `--user-data-dir=${browserProfile}`,
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-gpu",
        "--force-device-scale-factor=1",
        "--hide-crash-restore-bubble",
        "about:blank",
      ],
      { stdio: "ignore" },
    );
    // 浏览器二进制损坏等场景下 spawn 会异步 emit error：吞掉并记录，交给 CDP 等待判定降级
    browser.on("error", (error) => {
      evidence.browser.spawnError = error?.message ?? String(error);
    });
    evidence.browser.pid = browser.pid;

    // ---------- 2. 连接 CDP ----------
    let target = null;
    try {
      await waitFor(
        async () => {
          try {
            const list = await httpJson(`http://127.0.0.1:${options.cdpPort}/json/list`);
            target = list.find((item) => item.type === "page") ?? null;
            return target;
          } catch {
            return null;
          }
        },
        { timeoutMs: 20000, intervalMs: 400, label: "Edge CDP 就绪" },
      );
    } catch {
      // 抛错而不是 process.exit：让 finally 关掉浏览器、预览栈与守护进程
      throw new EnvironmentFailure(
        "Edge CDP 未就绪（降级，不视为通过）：浏览器可能启动失败或调试端口被占用",
      );
    }
    const versionInfo = await httpJson(`http://127.0.0.1:${options.cdpPort}/json/version`);
    evidence.browser.version = versionInfo.Browser;
    evidence.browser.userAgent = versionInfo["User-Agent"];

    cdp = await CdpClient.attach(target.webSocketDebuggerUrl);

    // ---------- 3. 网络观测：请求/响应/WS 帧全部记录 ----------
    net = {
      requests: new Map(),
      claimResponses: [],
      wsCreated: [],
      wsHandshakes: [],
      wsFrames: [],
      responses: [],
      failed: [],
      loadFailures: [],
      consoleErrors: [],
      exceptions: [],
    };
    cdp.on((event) => {
      const params = event.params ?? {};
      switch (event.method) {
        case "Network.requestWillBeSent":
          net.requests.set(params.requestId, {
            url: params.request.url,
            method: params.request.method,
            postData: params.request.postData?.slice(0, 400) ?? null,
          });
          break;
        case "Network.responseReceived": {
          const request = net.requests.get(params.requestId);
          net.responses.push({
            url: redactWsUrl(params.response.url),
            status: params.response.status,
            mimeType: params.response.mimeType,
            resourceType: params.type ?? null,
          });
          if (request && /\/api\/rpc(\?|$)/.test(request.url) && request.method === "POST") {
            net.claimResponses.push({
              requestId: params.requestId,
              url: request.url,
              status: params.response.status,
              postData: request.postData,
            });
          }
          if (params.response.status >= 400) {
            net.failed.push({ url: redactWsUrl(params.response.url), status: params.response.status });
          }
          break;
        }
        case "Network.webSocketCreated":
          net.wsCreated.push({ url: redactWsUrl(params.url), raw: params.url });
          break;
        case "Network.webSocketHandshakeResponseReceived":
          net.wsHandshakes.push({
            status: params.response?.status,
            url: redactWsUrl(params.response?.url ?? ""),
          });
          break;        case "Network.webSocketFrameReceived": {
          const payload = params.response?.payloadData ?? "";
          net.wsFrames.push({ at: Date.now(), payload });
          break;
        }
        case "Network.webSocketFrameError":
          net.loadFailures.push({ url: redactWsUrl(params.url ?? ""), errorText: params.errorMessage ?? "WebSocket frame error", canceled: false });
          break;
        case "Network.loadingFailed":
          net.loadFailures.push({
            url: redactWsUrl(net.requests.get(params.requestId)?.url ?? ""),
            errorText: params.errorText,
            canceled: params.canceled ?? false,
          });
          break;
        case "Runtime.consoleAPICalled":
          if (params.type === "error") {
            net.consoleErrors.push({
              type: params.type,
              text: (params.args ?? []).map((arg) => arg.value ?? arg.description ?? "").join(" ").slice(0, 500),
            });
          }
          break;
        case "Runtime.exceptionThrown":
          net.exceptions.push({
            text: params.exceptionDetails?.text ?? "uncaught exception",
            description: params.exceptionDetails?.exception?.description?.slice(0, 500) ?? null,
          });
          break;
        default:
          break;
      }
    });

    await cdp.call("Network.enable", { maxPostDataSize: 65536 });
    await cdp.call("Page.enable");
    await cdp.call("Runtime.enable");

    const shot = async (name) => {
      const { data } = await cdp.call("Page.captureScreenshot", {
        format: "png",
        captureBeyondViewport: false,
      });
      const file = join(options.out, `${name}.png`);
      writeFileSync(file, Buffer.from(data, "base64"));
      const bytes = statSync(file).size;
      evidence.screenshots.push({ name, file, bytes });
      return { file, bytes };
    };

    const setViewport = (viewport) =>
      cdp.call("Emulation.setDeviceMetricsOverride", {
        width: viewport.width,
        height: viewport.height,
        deviceScaleFactor: 1,
        mobile: false,
      });

    // ---------- 4. 未配对：配对引导页（三视口） ----------
    const PAIRING_EVAL = `(() => {
      const codeInput = document.querySelector('input[inputmode="numeric"]');
      const endpointInput = document.querySelector('input[inputmode="url"]');
      const button = [...document.querySelectorAll('button')].find((b) => b.textContent.includes('验证指纹并上线'));
      const rect = (el) => {
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return {
          x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height),
          inViewport: r.top >= 0 && r.left >= 0 && r.bottom <= window.innerHeight && r.right <= window.innerWidth,
        };
      };
      const de = document.documentElement;
      return {
        url: location.href,
        title: document.title,
        bodyText: document.body.innerText.replace(/\\s+/g, ' ').slice(0, 240),
        endpointValue: endpointInput ? endpointInput.value : null,
        hasCodeInput: !!codeInput,
        buttonDisabled: button ? button.disabled : null,
        rects: { codeInput: rect(codeInput), button: rect(button) },
        overflowX: de.scrollWidth - de.clientWidth,
      };
    })()`;

    let pairingPage = null;
    for (const viewport of options.viewports) {
      await setViewport(viewport);
      await cdp.call("Page.navigate", { url: stack.url });
      await waitFor(
        () => cdp.evaluate(`!!document.querySelector('input[inputmode="numeric"]')`),
        { timeoutMs: 20000, label: `${viewport.name} 配对引导页渲染` },
      );
      await sleep(250);
      const layout = await cdp.evaluate(PAIRING_EVAL);
      const image = await shot(`viewport-${viewport.name}-pairing`);
      const pass =
        layout.overflowX === 0 &&
        !!layout.rects.codeInput?.inViewport &&
        !!layout.rects.button?.inViewport;
      evidence.pairingViewports.push({ viewport, layout, pass, screenshot: image });
      check(`${viewport.name} 配对页无水平溢出`, layout.overflowX === 0, {
        overflowX: layout.overflowX,
      });
      check(`${viewport.name} 配对控件在视口内`, pass, { rects: layout.rects });
      if (viewport.width === DEFAULT_VIEWPORTS[0].width) pairingPage = layout;
    }
    await setViewport(DEFAULT_VIEWPORTS[0]);
    check(
      "配对引导页默认同源地址",
      pairingPage?.endpointValue === stack.url.replace(/\/$/, ""),
      { endpointValue: pairingPage?.endpointValue, expected: stack.url.replace(/\/$/, "") },
    );

    // ---------- 5. 真实配对：输入 6 位码 + 真实点击 ----------
    const pairing = await mintPairingCode(stack.daemonEndpoint);
    await cdp.clickElement(`document.querySelector('input[inputmode="numeric"]')`);
    await cdp.call("Input.insertText", { text: pairing.sixDigitCode });
    await sleep(200);
    const typed = await cdp.evaluate(`(() => {
      const input = document.querySelector('input[inputmode="numeric"]');
      const button = [...document.querySelectorAll('button')].find((b) => b.textContent.includes('验证指纹并上线'));
      return { value: input.value, focused: document.activeElement === input, buttonDisabled: button ? button.disabled : null };
    })()`);

    // 配对响应必须从真实网络收取：等 CDP 观测到 /api/rpc 的 POST 响应
    const claimPromise = waitFor(
      () => net.claimResponses.find((item) => item.status === 200) ?? null,
      { timeoutMs: 15000, label: "配对 RPC 响应" },
    );
    const submitPoint = await cdp.clickElement(
      `[...document.querySelectorAll('button')].find((b) => b.textContent.includes('验证指纹并上线'))`,
    );
    const claimMeta = await claimPromise;
    const claimBody = await cdp.call("Network.getResponseBody", { requestId: claimMeta.requestId });
    let claimJson = null;
    try {
      claimJson = JSON.parse(claimBody.body);
    } catch {
      claimJson = { __raw: claimBody.body?.slice(0, 200) };
    }
    const claimObservedAt = new Date().toISOString();

    await waitFor(() => cdp.evaluate(PAIRING_FORM_GONE_EXPR), {
      timeoutMs: 20000,
      label: "配对后离开配对表单",
    });

    // localStorage 里只记录非敏感字段；Bearer 令牌绝不写入证据
    const storedPairing = await cdp.evaluate(`(() => {
      for (let i = 0; i < localStorage.length; i += 1) {
        const key = localStorage.key(i);
        const raw = localStorage.getItem(key);
        if (!raw || !raw.includes('bearer_token')) continue;
        const parsed = JSON.parse(raw);
        return {
          endpoint_url: parsed.endpoint_url,
          device_id: parsed.device_id,
          daemon_fingerprint: parsed.daemon_fingerprint,
          bearerTokenChars: parsed.bearer_token ? parsed.bearer_token.length : 0,
        };
      }
      return null;
    })()`);

    const claimResult = claimJson?.result;
    evidence.pairing = {
      mintedAt: pairing.mintedAt ?? null,
      claimObservedAt,
      codeLength: pairing.sixDigitCode.length,
      typedValueLength: typed.value.length,
      buttonWasDisabledWhileEmpty: pairingPage?.buttonDisabled,
      buttonEnabledAfterTyping: typed.buttonDisabled === false,
      submitPoint,
      request: {
        url: claimMeta.url,
        method: "POST",
        bodySummary: claimMeta.postData
          ? claimMeta.postData.replace(/"value":"\d{6}"/, '"value":"<6位码>"')
          : null,
      },
      response: {
        status: claimMeta.status,
        ok: claimJson?.ok ?? null,
        kind: claimResult?.kind ?? null,
        device_id: claimResult?.data?.device_id ?? null,
        protocol_version: claimResult?.data?.protocol_version ?? null,
        daemon_fingerprint: claimResult?.data?.daemon_fingerprint ?? null,
        bearerTokenChars: claimResult?.data?.bearer_token?.length ?? 0,
      },
      storedPairing,
    };
    check(
      "真实配对返回 pairing_claimed",
      claimJson?.ok === true && claimResult?.kind === "pairing_claimed" && !!claimResult?.data?.device_id,
      { ok: claimJson?.ok, kind: claimResult?.kind },
    );
    check(
      "配对凭据落到本机 localStorage",
      !!storedPairing?.device_id && storedPairing.device_id === claimResult?.data?.device_id,
      { stored: storedPairing?.device_id, claimed: claimResult?.data?.device_id },
    );

    // ---------- 6. WS 握手与 ServerHello ----------
    await waitFor(() => (net.wsFrames.length > 0 ? true : null), {
      timeoutMs: 15000,
      label: "WS 首帧（ServerHello）",
    });
    const helloFrame = net.wsFrames
      .map((frame) => {
        try {
          return { at: frame.at, data: JSON.parse(frame.payload) };
        } catch {
          return null;
        }
      })
      .find((frame) => frame && typeof frame.data?.protocol_version === "number");

    const hello = helloFrame?.data ?? null;
    const wsCreated = net.wsCreated[0] ?? null;
    const handshake = net.wsHandshakes[0] ?? null;
    evidence.ws = {
      created: net.wsCreated.map((item) => ({ url: item.url })),
      handshake: handshake ? { status: handshake.status } : null,
      serverHello: hello
        ? {
            daemon_version: hello.daemon_version,
            daemon_fingerprint: hello.daemon_fingerprint,
            protocol_version: hello.protocol_version,
            magpie_detected: hello.magpie_detected ?? null,
            snapshot_seq: hello.snapshot_seq ?? null,
            latest_seq: hello.latest_seq ?? null,
            snapshotCounts: snapshotCounts(hello.snapshot),
          }
        : null,
    };
    // 真实数据目录里可能已有快速对话 / 工作区：把快照里的目标标题带进 DOM 断言，
    // 确保「有会话」时验的是真实会话区域，而不是假装空态仍然成立。
    const snapshotTargets = (() => {
      const snapshot = hello?.snapshot ?? null;
      const quickChats = (snapshot?.quick_chats ?? [])
        .filter((chat) => !chat.archived)
        .map((chat) => chat.title)
        .filter(Boolean);
      const workspaces = (snapshot?.workspaces ?? [])
        .filter((workspace) => !workspace.archived)
        .map((workspace) => `${workspace.project_name} / ${workspace.branch}`)
        .filter(Boolean);
      return { quickChats, workspaces, total: quickChats.length + workspaces.length };
    })();
    evidence.snapshotTargets = snapshotTargets;
    if (options.expectTargets > 0) {
      check(
        `快照含至少 ${options.expectTargets} 个真实可预览目标`,
        snapshotTargets.total >= options.expectTargets,
        { total: snapshotTargets.total, quickChats: snapshotTargets.quickChats.length, workspaces: snapshotTargets.workspaces.length },
      );
    }

    check("WS 连接建立（/ws + 令牌参数）", !!wsCreated?.raw?.includes("/ws?token="), wsCreated?.url);
    check("WS 握手 101", handshake?.status === 101, { status: handshake?.status });
    check(
      "ServerHello 由真实守护进程下发",
      !!hello && hello.protocol_version === 1 && !!hello.daemon_fingerprint,
      { protocol_version: hello?.protocol_version, fingerprint: hello?.daemon_fingerprint },
    );

    // ---------- 7. 真实增量事件：Node 侧带 Bearer 改偏好，浏览器 WS 必须收到 ----------
    const bearerToken = await cdp.evaluate(`(() => {
      for (let i = 0; i < localStorage.length; i += 1) {
        const raw = localStorage.getItem(localStorage.key(i));
        if (!raw || !raw.includes('bearer_token')) continue;
        return JSON.parse(raw).bearer_token;
      }
      return null;
    })()`);
    const preferences = hello?.snapshot?.preferences ?? null;
    let realEvent = null;
    if (!bearerToken || !preferences) {
      realEvent = { skipped: true, reason: "缺少 Bearer 令牌或快照偏好，无法注入真实变更" };
    } else {
      const nextPreferences = {
        ...preferences,
        timestampFormat: preferences.timestampFormat === "absolute" ? "relative" : "absolute",
      };
      const framesBefore = net.wsFrames.length;
      const injectedAt = Date.now();
      const rpcResponse = await fetch(
        new URL("/api/rpc", stack.url).toString(),
        {
          method: "POST",
          headers: { "content-type": "application/json", authorization: `Bearer ${bearerToken}` },
          body: JSON.stringify({
            request_id: `verify-prefs-${Date.now().toString(36)}`,
            command: { method: "update_preferences", params: nextPreferences },
          }),
          signal: AbortSignal.timeout(8000),
        },
      );
      const rpcBody = await rpcResponse.json();
      let eventFrame = null;
      try {
        eventFrame = await waitFor(
          () => {
            for (const frame of net.wsFrames.slice(framesBefore)) {
              try {
                const parsed = JSON.parse(frame.payload);
                if (parsed?.payload?.event === "preferences_changed") return { ...frame, parsed };
              } catch {
                /* 非 JSON 帧忽略 */
              }
            }
            return null;
          },
          { timeoutMs: 10000, label: "浏览器 WS 收到 preferences_changed" },
        );
      } catch {
        eventFrame = null;
      }
      realEvent = {
        injectedCommand: "update_preferences",
        changed: {
          timestampFormat: { from: preferences.timestampFormat, to: nextPreferences.timestampFormat },
        },
        rpc: {
          status: rpcResponse.status,
          ok: rpcBody.ok ?? null,
          resultKind: rpcBody.result?.kind ?? null,
        },
        frame: eventFrame
          ? {
              event: eventFrame.parsed.payload.event,
              seq: eventFrame.parsed.seq,
              payloadKeys: Object.keys(eventFrame.parsed.payload.data ?? {}),
            }
          : null,
        latencyMs: eventFrame ? eventFrame.at - injectedAt : null,
      };
    }
    evidence.realEvent = realEvent;
    check(
      "真实增量事件经 WS 抵达浏览器",
      realEvent?.frame?.event === "preferences_changed" && realEvent?.rpc?.status === 200,
      { rpc: realEvent?.rpc, frame: realEvent?.frame },
    );

    // ---------- 8. 已认证界面：真实快照而非 Mock ----------
    // 在默认桌面视口取证：宽视口页头与空态都用「游标 #N」；配对阶段停在窄视口时页头只有「#N」。
    await setViewport(options.viewports[0]);
    await cdp.call("Page.navigate", { url: stack.url });
    await waitFor(
      () => cdp.evaluate(authenticatedReadyExpr(snapshotTargets.quickChats.concat(snapshotTargets.workspaces))),
      {
        timeoutMs: 20000,
        label: "已认证界面（默认视口）",
      },
    );
    const authenticated = await cdp.evaluate(`(() => {
      const text = document.body.innerText;
      const de = document.documentElement;
      return {
        url: location.href,
        bodyText: text.replace(/\\s+/g, ' ').slice(0, 300),
        cursorText: (text.match(/游标\\s*#\\d+/) ?? [null])[0],
        emptyStateVisible: text.includes('守护服务已连接，暂无会话'),
        sessionTitleVisible: ${JSON.stringify(snapshotTargets.quickChats.concat(snapshotTargets.workspaces))}.some((title) => text.includes(title)),
        fabricatedMarkers: ${JSON.stringify(FABRICATED_TELEMETRY_MARKERS)}.filter((marker) => text.includes(marker)),
        mockMarkers: ${JSON.stringify(MOCK_MARKERS)}.filter((marker) => text.includes(marker)),
        overflowX: de.scrollWidth - de.clientWidth,
      };
    })()`);
    evidence.authenticatedView = authenticated;
    check("真实快照无 Mock 演示数据", authenticated.mockMarkers.length === 0, {
      markers: authenticated.mockMarkers,
    });
    check(
      "页面无伪造遥测/编辑器标签常量",
      authenticated.fabricatedMarkers.length === 0,
      {
        markers: authenticated.fabricatedMarkers,
        candidates: FABRICATED_TELEMETRY_MARKERS,
        expectation: "遥测缺失应显示「—」，编辑器标签初始为空",
      },
    );
    check("已认证界面展示真实事件游标", !!authenticated.cursorText, {
      cursorText: authenticated.cursorText,
    });
    if (snapshotTargets.total > 0) {
      check("快照里的真实会话/工作区标题在界面可见", authenticated.sessionTitleVisible === true, {
        titles: snapshotTargets.quickChats.concat(snapshotTargets.workspaces).slice(0, 5),
        emptyStateVisible: authenticated.emptyStateVisible,
      });
    }

    // ---------- 9. 三视口截图 + 溢出与关键区域 ----------
    const LAYOUT_EVAL = `(() => {
      const de = document.documentElement;
      const q = (sel) => document.querySelector(sel);
      const rectOf = (el) => {
        if (!el) return null;
        const r = el.getBoundingClientRect();
        const cs = getComputedStyle(el);
        return {
          x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height),
          visible: r.width > 0 && r.height > 0 && cs.visibility !== 'hidden' && cs.display !== 'none',
          inViewport: r.right > 0 && r.bottom > 0 && r.left < window.innerWidth && r.top < window.innerHeight,
        };
      };
      const textNodes = [...document.querySelectorAll('div,span')];
      const textEl = (needle) => textNodes.find((el) => el.children.length === 0 && (el.textContent ?? '').trim().includes(needle)) ?? null;
      const emptyState = textEl('守护服务已连接，暂无会话');
      const targetTitles = ${JSON.stringify(snapshotTargets.quickChats.concat(snapshotTargets.workspaces))};
      const sessionTitle =
        targetTitles.length > 0
          ? textNodes.find(
              (el) => el.children.length === 0 && targetTitles.includes((el.textContent ?? '').trim()),
            ) ?? null
          : null;
      const cursor = [...document.querySelectorAll('div,span')].find((el) => /游标\\s*#\\d+/.test(el.textContent ?? '') && el.children.length === 0) ?? null;
      return {
        url: location.href,
        title: document.title,
        innerWidth: window.innerWidth,
        innerHeight: window.innerHeight,
        scrollWidth: de.scrollWidth,
        clientWidth: de.clientWidth,
        overflowX: de.scrollWidth - de.clientWidth,
        bodyTextLen: document.body.innerText.length,
        theme: de.dataset.theme ?? null,
        bodyBg: getComputedStyle(document.body).backgroundColor,
        hasDaemonOnlineChip: /守护服务在线|Daemon Online/.test(document.body.innerText),
        emptyStateText: emptyState ? emptyState.textContent.trim().slice(0, 40) : null,
        targetTitles,
        rects: { emptyState: rectOf(emptyState), sessionTitle: rectOf(sessionTitle), cursor: rectOf(cursor) },
        sampleText: document.body.innerText.replace(/\\s+/g, ' ').slice(0, 200),
      };
    })()`;

    for (const viewport of options.viewports) {
      await setViewport(viewport);
      await cdp.call("Page.navigate", { url: stack.url });
      await waitFor(
        () => cdp.evaluate(authenticatedReadyExpr(snapshotTargets.quickChats.concat(snapshotTargets.workspaces))),
        {
          timeoutMs: 20000,
          label: `${viewport.name} 已认证界面（重新握手）`,
        },
      );
      await sleep(400);
      const layout = await cdp.evaluate(LAYOUT_EVAL);
      const image = await shot(`viewport-${viewport.name}-real`);
      // 关键区域随真实快照形态切换：零会话看引导态，有会话看真实会话标题（列表/时间线所属目标）。
      const emptyOk = !!layout.rects.emptyState?.visible && !!layout.rects.emptyState?.inViewport;
      const sessionOk =
        !!layout.rects.sessionTitle?.visible && !!layout.rects.sessionTitle?.inViewport;
      const regionMode = layout.rects.emptyState ? "empty" : layout.rects.sessionTitle ? "session" : "none";
      const regionOk = regionMode === "empty" ? emptyOk : sessionOk;
      const pass = layout.overflowX === 0 && regionOk && regionMode !== "none";
      evidence.viewports.push({
        viewport,
        layout,
        checks: { noOverflow: layout.overflowX === 0, regionOk, regionMode },
        pass,
        screenshot: image,
      });
      check(`${viewport.name} 无水平溢出`, layout.overflowX === 0, { overflowX: layout.overflowX });
      check(
        `${viewport.name} 关键区域可见（${
          regionMode === "empty" ? "零会话引导态" : regionMode === "session" ? "真实会话标题" : "未找到"
        }）`,
        regionOk && regionMode !== "none",
        { regionMode, rects: layout.rects },
      );
    }

    // 每次导航都会重新握手：WS 建立次数应随视口数增长（真实重连，不是静态页）
    evidence.ws.reconnectCount = net.wsCreated.length;
    check("每个视口都重新建立真实 WS 连接", net.wsCreated.length >= options.viewports.length, {
      wsCreated: net.wsCreated.length,
    });

    // ---------- 10. 工作集采样（三次） ----------
    const samples = [];
    const pids = [stack.daemonPid, process.pid, browser.pid];
    samples.push(sampleWorkingSets(pids, "视口验收结束后 #1"));
    await sleep(2000);
    samples.push(sampleWorkingSets(pids, "视口验收结束后 #2"));
    await sleep(2000);
    samples.push(sampleWorkingSets(pids, "视口验收结束后 #3"));
    evidence.memory = {
      unit: "MiB",
      roles: { daemon: stack.daemonPid, nodePreview: process.pid, browser: browser.pid },
      samples,
    };
  } catch (error) {
    // 不在这里吞掉：先统一收敛（finally），收敛完成后再对外抛出/降级
    thrown = error;
  } finally {
    // ---------- 11. 停栈并复核端口释放（成功与任何失败都必须执行） ----------
    try {
      const closeResult = await stack.close();
      cdp?.close();
      browser?.kill();
      await sleep(800);
      let postStopFetchFailed = false;
      try {
        await fetch(stack.url, { signal: AbortSignal.timeout(1500) });
        postStopFetchFailed = false;
      } catch {
        postStopFetchFailed = true;
      }
      evidence.teardown = {
        ...closeResult,
        postStopFetchFailed,
        previewPort: await probePort(stack.host, stack.port),
        daemonPort: await probePort("127.0.0.1", stack.daemonPort),
        browserPid: browser?.pid ?? null,
        browserAlive: isProcessAlive(browser?.pid),
      };
      check("停止后预览端口释放", closeResult.previewPortReleased && postStopFetchFailed, {
        previewPortReleased: closeResult.previewPortReleased,
        postStopFetchFailed,
      });
      check("停止后守护进程端口释放", closeResult.daemonPortReleased, {
        daemonPortReleased: closeResult.daemonPortReleased,
      });
      check("停止后浏览器进程已退出", evidence.teardown.browserAlive === false, {
        browserAlive: evidence.teardown.browserAlive,
      });
    } catch (error) {
      evidence.teardown = { error: error?.message ?? String(error) };
      failures.push({ name: "停栈失败", detail: evidence.teardown });
    }

    net ??= { responses: [], failed: [], loadFailures: [], wsCreated: [], wsHandshakes: [], consoleErrors: [], exceptions: [] };
    evidence.network = {
      responses: net.responses,
      failedResponses: net.failed,
      loadFailures: net.loadFailures,
      webSocketCreated: net.wsCreated.map((item) => ({ url: item.url })),
      webSocketHandshakes: net.wsHandshakes.map((item) => ({ url: item.url, status: item.status })),
      consoleErrors: net.consoleErrors,
      uncaughtExceptions: net.exceptions,
      counts: {
        responses: net.responses.length,
        failedResponses: net.failed.length,
        loadFailures: net.loadFailures.length,
        consoleErrors: net.consoleErrors.length,
        uncaughtExceptions: net.exceptions.length,
      },
    };
    check("HTTP 资源与浏览器控制台无错误", net.failed.length === 0 && net.loadFailures.length === 0 && net.consoleErrors.length === 0 && net.exceptions.length === 0, evidence.network.counts);

    const viewportsPass =
      evidence.viewports.length === options.viewports.length &&
      evidence.viewports.every((item) => item.pass);
    const pairingViewportsPass =
      evidence.pairingViewports.length === options.viewports.length &&
      evidence.pairingViewports.every((item) => item.pass);
    // 环境降级（无浏览器 / CDP 不可用）单独记口：它是验收能力缺失，不是产品断言失败
    const environmentFailure =
      thrown instanceof EnvironmentFailure
        ? thrown.message
        : thrown
          ? `执行中断：${thrown.message}`
          : null;
    if (environmentFailure) failures.push({ name: "环境降级", detail: environmentFailure });
    evidence.verdict = {
      failures,
      environmentFailure,
      interrupted: !!thrown,
      viewportsPass,
      pairingViewportsPass,
      pass:
        !thrown && failures.length === 0 && viewportsPass && pairingViewportsPass,
      checks: {
        pairing: evidence.pairing?.response?.kind === "pairing_claimed",
        wsHandshake: evidence.ws?.handshake?.status === 101,
        realEvent: evidence.realEvent?.frame?.event === "preferences_changed",
        noMock: evidence.authenticatedView?.mockMarkers?.length === 0,
        viewports: viewportsPass,
        pairingViewports: pairingViewportsPass,
      },
    };
    evidence.finishedAt = new Date().toISOString();

    const outJson = join(options.out, "evidence.json");
    writeFileSync(outJson, JSON.stringify(evidence, null, 2), "utf8");
    console.log(
      JSON.stringify(
        {
          outJson,
          screenshots: evidence.screenshots.length,
          verdict: evidence.verdict,
        },
        null,
        2,
      ),
    );
    process.exitCode = environmentFailure ? 2 : evidence.verdict.pass ? 0 : 1;
  }

  // 收敛已完成（浏览器、CDP、预览栈、守护进程均已关闭），此时再对外报错/降级
  if (thrown) {
    if (thrown instanceof EnvironmentFailure) {
      console.error(`✗ ${thrown.message}`);
    } else {
      console.error(`✗ 真实链路验收执行失败: ${thrown?.stack ?? thrown}`);
    }
    process.exit(2);
  }
}

main().catch((error) => {
  console.error(`✗ 真实链路验收失败: ${error?.stack ?? error}`);
  process.exit(2);
});
