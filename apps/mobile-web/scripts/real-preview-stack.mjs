/**
 * Soxu 真实 Daemon 预览栈（Issue #264）：静态产物伺服 + `/api`、`/ws` 同源反向代理 + 一次性配对码。
 *
 * 与 `preview-desktop.mjs`（纯 Mock 单文件预览）的区别：
 * - 本模块伺服 `apps/mobile-web/dist`（真实 PWA：`src/main.tsx` 的 Daemon 链路），
 *   并把 `/api/*` 与 `/ws` 原样转发给真实 `soxu-daemon`，页面里的一切会话、事件、
 *   连接状态都来自守护进程，不是 `preview-data.ts` 的演示数据；
 * - 页面源（`127.0.0.1:4177`）与守护进程源（`127.0.0.1:7698`）不同，因此必须由本代理
 *   做同源转发：守护进程的 `local_origin_allowed` 要求 `Host` 与 `Origin` 一致回环，
 *   浏览器直连跨源会被拒（并且 `/api/rpc` 不带 CORS 响应头）。
 *   转发时**保留原始 `Host` 与 `Origin`**，让守护进程看到的正是浏览器实际来源。
 * - 代理只是为了把 UI 与 Daemon 拼到同一源，不解析、不注入、不改写任何协议报文；
 *   配对令牌与 Bearer 凭据只存在于浏览器与守护进程之间。
 *
 * 设计参考（复用参考项目既有认知，不重建其索引）：
 * - paseo `docs/ad-hoc-daemon-testing.md`：临时 home + 回环监听 + 显式 close/清理的
 *   ad-hoc 守护进程实验形态；其 "listen: 127.0.0.1:0 让系统选端口" 适用于自动化测试，
 *   本模块是**给人反复打开的预览入口**，必须有稳定 URL，故改为固定默认端口 +
 *   启动前探测、占用即显式失败、绝不静默换端口（与 #242 预览脚本同一取向）。
 * - paseo `SECURITY.md` / `docs/architecture.md`：默认只监听回环，本机可达进程即可控；
 *   预览因此始终绑 127.0.0.1，不提供任何对外暴露开关。
 *
 * 零新增依赖：只用 Node 内置 http/net/fs/child_process。
 */

import { spawn } from "node:child_process";
import { createReadStream, existsSync, mkdirSync, openSync, readFileSync, statSync } from "node:fs";
import { createServer, request as httpRequest } from "node:http";
import { createServer as createProbeServer } from "node:net";
import { connect as netConnect } from "node:net";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
/** `apps/mobile-web` 根目录。 */
export const pwaDir = resolve(scriptDir, "..");
/** 仓库根目录（`apps/mobile-web` 的上两级）。 */
export const repoRoot = resolve(pwaDir, "..", "..");

export const DEFAULT_HOST = "127.0.0.1";
export const DEFAULT_PREVIEW_PORT = 4177;
export const DEFAULT_DAEMON_PORT = 7698;

const DAEMON_EXE = process.platform === "win32" ? "soxu-daemon.exe" : "soxu-daemon";

const CONTENT_TYPES = new Map([
  [".html", "text/html; charset=utf-8"],
  [".js", "text/javascript; charset=utf-8"],
  [".mjs", "text/javascript; charset=utf-8"],
  [".css", "text/css; charset=utf-8"],
  [".json", "application/json; charset=utf-8"],
  [".webmanifest", "application/manifest+json; charset=utf-8"],
  [".map", "application/json; charset=utf-8"],
  [".svg", "image/svg+xml"],
  [".png", "image/png"],
  [".jpg", "image/jpeg"],
  [".jpeg", "image/jpeg"],
  [".webp", "image/webp"],
  [".ico", "image/x-icon"],
  [".woff", "font/woff"],
  [".woff2", "font/woff2"],
  [".txt", "text/plain; charset=utf-8"],
]);

/** 这些请求头只对单跳有意义，转发前剔除；`Host` 与 `Origin` 必须原样保留。 */
const HOP_BY_HOP = new Set([
  "connection",
  "keep-alive",
  "proxy-authenticate",
  "proxy-authorization",
  "te",
  "trailer",
  "transfer-encoding",
  "upgrade",
]);

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** 守护进程二进制解析：显式参数 → 环境变量 → CARGO_TARGET_DIR → 仓库内 target。 */
export function resolveDaemonBinary(explicit) {
  const candidates = [];
  if (explicit) candidates.push(resolve(explicit));
  if (process.env.SOXU_DAEMON_BIN) candidates.push(resolve(process.env.SOXU_DAEMON_BIN));
  if (process.env.CARGO_TARGET_DIR) {
    const base = resolve(process.env.CARGO_TARGET_DIR);
    candidates.push(join(base, "debug", DAEMON_EXE), join(base, "release", DAEMON_EXE));
  }
  candidates.push(
    join(repoRoot, "target", "debug", DAEMON_EXE),
    join(repoRoot, "target", "release", DAEMON_EXE),
  );
  const unique = [...new Set(candidates)];
  const found = unique.find((candidate) => existsSync(candidate));
  if (!found) {
    throw new Error(
      [
        "✗ 未找到 soxu-daemon 可执行产物，真实预览无法建立连接。",
        `  已查找: ${unique.join(" / ")}`,
        "  本脚本刻意不代为编译（默认禁止触发 Rust 全量编译）：",
        "    cargo build -p soxu-daemon --bin soxu-daemon   # 需先获得主控/用户批准",
        "  或显式指定已有产物：",
        "    pnpm --dir apps/mobile-web run preview:real -- --daemon <soxu-daemon 可执行文件>",
      ].join("\n"),
    );
  }
  return found;
}

/** 真实 PWA 产物检查：缺失时给出 `pnpm run build` 指引，绝不静默构建。 */
export function ensureDist(root) {
  const entry = join(root, "index.html");
  if (!existsSync(entry) || !statSync(entry).isFile()) {
    throw new Error(
      [
        `✗ 未找到真实 PWA 产物：${entry}`,
        "  请先构建前端（不触发 Rust 编译）：",
        "    pnpm --dir apps/mobile-web run build",
      ].join("\n"),
    );
  }
  return entry;
}

/** 先探测再监听，避免占用检测与实际监听出现竞态。 */
export function probePort(host, port) {
  return new Promise((resolveProbe) => {
    const probe = createProbeServer();
    probe.unref();
    probe.once("error", (error) =>
      resolveProbe({ available: false, code: error.code ?? "UNKNOWN", message: error.message }),
    );
    probe.once("listening", () => probe.close(() => resolveProbe({ available: true })));
    probe.listen(port, host);
  });
}

export function portInUseMessage(label, host, port, hint) {
  return [
    `✗ ${label}端口已被占用：${host}:${port}`,
    "  本脚本不会自动换端口，以免你打开到过期的旧页面或连到别的守护进程。",
    hint ? `  ${hint}` : "",
  ]
    .filter(Boolean)
    .join("\n");
}

async function fetchJson(url, init = {}, timeoutMs = 5000) {
  const resp = await fetch(url, { ...init, signal: AbortSignal.timeout(timeoutMs) });
  const text = await resp.text();
  let body;
  try {
    body = JSON.parse(text);
  } catch {
    throw new Error(`响应不是 JSON（HTTP ${resp.status}）：${text.slice(0, 120)}`);
  }
  return { status: resp.status, body };
}

/** 守护进程存活等待：`/api/health` 200 才算真的可用。 */
export async function waitForHealth(endpoint, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  let lastError = "超时";
  while (Date.now() < deadline) {
    try {
      const resp = await fetch(new URL("/api/health", endpoint), {
        signal: AbortSignal.timeout(2000),
      });
      if (resp.ok) return await resp.json();
      lastError = `HTTP ${resp.status}`;
    } catch (error) {
      lastError = error?.cause?.code ?? error?.message ?? String(error);
    }
    await sleep(250);
  }
  throw new Error(`守护进程未在 ${timeoutMs}ms 内响应 /api/health（最后错误：${lastError}）`);
}

/**
 * 用本机回环匿名 RPC 申请一次 6 位配对码。
 *
 * 守护进程只对回环来源放开匿名 `create_pairing_offer`（`server.rs` 的
 * `authorize_request(..., allow_unauthenticated_local=true)`），因此这一步不能、
 * 也不需要携带任何长期凭据；码 5 分钟过期、认领一次即作废。
 */
export async function mintPairingCode(daemonEndpoint) {
  const { status, body } = await fetchJson(
    new URL("/api/rpc", daemonEndpoint),
    {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        request_id: `preview-pair-${Date.now().toString(36)}`,
        command: { method: "create_pairing_offer", params: { transport: "lan_direct" } },
      }),
    },
    8000,
  );
  if (status !== 200 || !body?.ok || body?.result?.kind !== "pairing_offer_created") {
    const summary = body?.error?.summary_zh ?? `HTTP ${status}`;
    throw new Error(
      `申请配对码失败：${summary}\n  ${JSON.stringify(body).slice(0, 300)}`,
    );
  }
  const code = body.result.data.code;
  return {
    mintedAt: new Date().toISOString(),
    sixDigitCode: code.six_digit_code,
    codeId: code.code_id,
    expiresAt: code.expires_at,
    ttlSeconds: code.ttl_seconds,
    // 注意：`offer_url` 指向守护进程自身源，跨源打开无法完成认领（无 CORS）。
    daemonOfferUrl: code.offer_url,
    daemonEndpoint,
  };
}

function sendText(response, status, body) {
  response.writeHead(status, {
    "content-type": "text/plain; charset=utf-8",
    "cache-control": "no-store",
    "content-length": Buffer.byteLength(body),
  });
  response.end(body);
}

function resolveRequestPath(root, requestUrl) {
  const rawPath = (requestUrl ?? "/").split("?", 1)[0] || "/";
  let decoded;
  try {
    decoded = decodeURIComponent(rawPath);
  } catch {
    return { error: 400 };
  }
  if (decoded.includes("\0")) return { error: 400 };

  const candidate = resolve(root, `.${decoded.startsWith("/") ? decoded : `/${decoded}`}`);
  if (candidate !== root && !candidate.startsWith(root + sep)) return { error: 403 };
  if (existsSync(candidate) && statSync(candidate).isFile()) return { path: candidate };
  // SPA 回退：无扩展名的前端路由回到 index.html，带扩展名的未知资产明确 404。
  const hasExtension = extname(candidate) !== "";
  if (hasExtension) return { error: 404 };
  return { path: join(root, "index.html") };
}

function proxyHttp(request, response, daemon) {
  const headers = {};
  for (const [key, value] of Object.entries(request.headers)) {
    if (HOP_BY_HOP.has(key.toLowerCase())) continue;
    // Host 与 Origin 原样保留：守护进程的 local_origin_allowed 依赖两者一致回环
    if (typeof value === "string") headers[key] = value;
    else if (Array.isArray(value)) headers[key] = value.join(", ");
  }
  headers.connection = "close";

  const upstream = httpRequest(
    { host: daemon.host, port: daemon.port, method: request.method, path: request.url, headers },
    (upstreamResponse) => {
      const responseHeaders = {};
      for (const [key, value] of Object.entries(upstreamResponse.headers)) {
        if (HOP_BY_HOP.has(key.toLowerCase())) continue;
        if (value !== undefined) responseHeaders[key] = value;
      }
      response.writeHead(upstreamResponse.statusCode ?? 502, responseHeaders);
      upstreamResponse.pipe(response);
    },
  );
  upstream.setTimeout(30000, () => upstream.destroy(new Error("upstream timeout")));
  upstream.on("error", (error) => {
    if (!response.headersSent) {
      sendText(response, 502, `守护进程代理失败: ${error.message}`);
    } else {
      response.destroy();
    }
  });
  request.pipe(upstream);
}

function proxyWsUpgrade(request, socket, head, daemon) {
  const upstream = netConnect(daemon.port, daemon.host, () => {
    const lines = [`${request.method} ${request.url} HTTP/1.1`];
    for (const [key, value] of Object.entries(request.headers)) {
      if (typeof value === "string") lines.push(`${key}: ${value}`);
      else if (Array.isArray(value)) lines.push(`${key}: ${value.join(", ")}`);
    }
    upstream.write(`${lines.join("\r\n")}\r\n\r\n`);
    if (head?.length) upstream.write(head);
    upstream.pipe(socket);
    socket.pipe(upstream);
  });
  const destroy = () => {
    upstream.destroy();
    socket.destroy();
  };
  upstream.on("error", destroy);
  socket.on("error", destroy);
}

/**
 * 启动预览栈：守护进程 + 静态/代理同源服务。
 *
 * @param {object} options
 * @param {string} [options.host] 监听地址，恒为回环
 * @param {number} [options.port] 预览端口
 * @param {number} [options.daemonPort] 守护进程端口
 * @param {string} [options.root] PWA 产物目录
 * @param {string} [options.daemonBinary] 守护进程可执行文件
 * @param {string} [options.workDir] 数据目录与日志目录的父目录（默认系统临时目录，仓库外）
 * @param {string} [options.dataDir] 直接复用指定数据目录（保留已配对设备与历史事件）
 */
export async function startStack(options = {}) {
  const host = options.host ?? DEFAULT_HOST;
  if (host !== "127.0.0.1" && host !== "localhost" && host !== "::1") {
    throw new Error(`✗ 预览只允许绑定回环地址，收到: ${host}`);
  }
  const port = options.port ?? DEFAULT_PREVIEW_PORT;
  const daemonPort = options.daemonPort ?? DEFAULT_DAEMON_PORT;
  if (port === daemonPort) {
    throw new Error("✗ 预览端口与守护进程端口不能相同（代理需要两个独立端口）");
  }
  const root = resolve(options.root ?? join(pwaDir, "dist"));

  const distEntry = ensureDist(root);
  const daemonBinary = resolveDaemonBinary(options.daemonBinary);

  const workDir =
    options.workDir ?? join(tmpdir(), `soxu-real-preview-${process.pid}-${Date.now().toString(36)}`);
  // 显式 --data-dir 时可跨多次启动复用同一份真实状态（已配对设备、已建会话、事件序号）
  const dataDir = options.dataDir ? resolve(options.dataDir) : join(workDir, "data");
  const logDir = join(workDir, "logs");
  mkdirSync(dataDir, { recursive: true });
  mkdirSync(logDir, { recursive: true });

  // 启动前先探测两个端口：占用即显式失败，绝不静默换端口
  const previewProbe = await probePort(host, port);
  if (!previewProbe.available) {
    throw new Error(
      portInUseMessage("预览", host, port, `请先释放，或显式换端口：--port ${port + 1}`),
    );
  }
  const daemonProbe = await probePort("127.0.0.1", daemonPort);
  if (!daemonProbe.available) {
    throw new Error(
      portInUseMessage(
        "守护进程",
        "127.0.0.1",
        daemonPort,
        `可能已有常驻守护进程；请释放，或显式换端口：--daemon-port ${daemonPort + 1}`,
      ),
    );
  }

  const daemonEndpoint = `http://127.0.0.1:${daemonPort}`;
  const daemonOut = openSync(join(logDir, "daemon.stdout.log"), "a");
  const daemonErr = openSync(join(logDir, "daemon.stderr.log"), "a");
  const daemon = spawn(daemonBinary, [], {
    cwd: repoRoot,
    stdio: ["ignore", daemonOut, daemonErr],
    env: {
      ...process.env,
      SOXU_LISTEN: `127.0.0.1:${daemonPort}`,
      SOXU_DATA_DIR: dataDir,
      // 预览只需要事件流：关掉周期留存治理与调度 tick，避免无关后台活动干扰采样
      SOXU_EVENT_RETENTION: "off",
      SOXU_SCHEDULE_TICK: "off",
      RUST_LOG: process.env.RUST_LOG ?? "info",
    },
  });

  const daemonLogTail = (lines = 20) => {
    const out = [];
    for (const name of ["daemon.stderr.log", "daemon.stdout.log"]) {
      const path = join(logDir, name);
      if (!existsSync(path)) continue;
      try {
        const content = readFileSync(path, "utf8");
        if (content.trim()) out.push(`--- ${name} ---\n${content.trim().split("\n").slice(-lines).join("\n")}`);
      } catch {
        /* 日志读取失败不影响主流程 */
      }
    }
    return out.join("\n");
  };

  const daemonState = { exited: null };
  daemon.once("exit", (code, signal) => {
    daemonState.exited = { code, signal };
  });

  // 配对码申请可注入（负向回归用它制造「守护进程已起、配对失败」），默认走真实 RPC
  const mintPairing = options.mintPairing ?? mintPairingCode;
  let server = null;
  let initialPairing = null;
  let closed = false;

  /**
   * 统一收敛：关监听 → 终止守护进程 → 复核两个端口。
   *
   * 正常 `close()` 与**启动失败**共用同一路径，保证任何一步失败都不会遗留守护进程、
   * 悬挂端口或未关闭的监听（否则用户下次启动会撞端口，进程列表里也会多一个 daemon）。
   */
  const teardown = async () => {
    if (closed) {
      return {
        previewPortReleased: true,
        daemonPortReleased: true,
        daemonExit: daemonState.exited,
        daemonTerminated: daemonState.exited !== null,
        alreadyClosed: true,
      };
    }
    closed = true;

    if (server) {
      const target = server;
      server = null;
      await new Promise((resolveClose) => {
        let settled = false;
        const finish = () => {
          if (settled) return;
          settled = true;
          resolveClose();
        };
        // 监听失败（EADDRINUSE）时 close 回调仍会触发；这里一并兜住
        target.close(finish);
        target.closeIdleConnections?.();
        // 存活连接（keep-alive / WS 隧道）兜底断开，保证端口一定释放
        setTimeout(() => {
          target.closeAllConnections?.();
          finish();
        }, 1500).unref?.();
      });
    }

    if (daemonState.exited === null) daemon.kill();
    const deadline = Date.now() + 8000;
    while (daemonState.exited === null && Date.now() < deadline) await sleep(100);

    return {
      previewPortReleased: (await probePort(host, port)).available,
      daemonPortReleased: (await probePort("127.0.0.1", daemonPort)).available,
      daemonExit: daemonState.exited,
      daemonTerminated: daemonState.exited !== null,
    };
  };

  try {
    await waitForHealth(daemonEndpoint);
    initialPairing = await mintPairing(daemonEndpoint);

    // 负向回归钩子：在 listen 之前插入动作（用于制造 EADDRINUSE 竞态）。生产路径不传。
    if (typeof options.beforeListen === "function") {
      await options.beforeListen({
        daemonEndpoint,
        previewUrl: `http://${host}:${port}/`,
        daemonPid: daemon.pid,
      });
    }

    server = createPreviewHttpServer({
      root,
      host,
      port,
      daemonPort,
      daemonEndpoint,
      daemonBinary,
      dataDir,
      mintPairing,
    });
    await listenOn(server, host, port);
  } catch (error) {
    // 失败即收敛：先关监听与守护进程，再复核端口，最后把收敛结果连同原始错误抛出
    if (server) {
      // 监听已失败的 server 若再触发 error 事件，没有监听器会变成未捕获异常
      server.on("error", () => {});
    }
    let cleanup;
    try {
      cleanup = await teardown();
    } catch (cleanupError) {
      cleanup = { cleanupError: cleanupError?.message ?? String(cleanupError) };
    }
    const summary = [
      `✗ 预览栈启动失败：${error?.message ?? error}`,
      `  收敛结果：守护进程${cleanup.daemonTerminated ? "已终止" : "未确认终止"}` +
        `（exit=${JSON.stringify(cleanup.daemonExit ?? null)}），` +
        `守护端口${cleanup.daemonPortReleased ? "已释放" : "仍被占用"}，` +
        `预览端口${cleanup.previewPortReleased ? "已释放" : "仍被占用"}`,
      cleanup.cleanupError ? `  收敛异常：${cleanup.cleanupError}` : "",
      daemonLogTail(10),
    ]
      .filter(Boolean)
      .join("\n");
    const wrapped = new Error(summary);
    wrapped.cause = error;
    wrapped.cleanup = cleanup;
    throw wrapped;
  }

  return {
    url: `http://${host}:${port}/`,
    host,
    port,
    daemonPort,
    daemonEndpoint,
    daemonBinary,
    daemonPid: daemon.pid,
    nodePid: process.pid,
    root,
    distEntry,
    dataDir,
    logDir,
    initialPairing,
    daemonStats: () => {
      const stat = statSync(daemonBinary);
      return { path: daemonBinary, bytes: stat.size, mtime: stat.mtime.toISOString() };
    },
    daemonLogTail,
    close: teardown,
  };
}

/** 预览 HTTP 服务：静态产物 + `/api`、`/ws` 代理 + 两个只读辅助端点。 */
function createPreviewHttpServer({
  root,
  host,
  port,
  daemonPort,
  daemonEndpoint,
  daemonBinary,
  dataDir,
  mintPairing,
}) {
  const server = createServer((request, response) => {
    const url = request.url ?? "/";
    // 预览自身的辅助端点（不进入守护进程，不返回任何长期凭据）
    if (url === "/__preview/pairing" || url.startsWith("/__preview/pairing?")) {
      mintPairing(daemonEndpoint)
        .then((pairing) => {
          const payload = JSON.stringify(pairing, null, 2);
          response.writeHead(200, {
            "content-type": "application/json; charset=utf-8",
            "cache-control": "no-store",
            "content-length": Buffer.byteLength(payload),
          });
          response.end(payload);
        })
        .catch((error) => sendText(response, 502, `申请配对码失败: ${error.message}`));
      return;
    }
    if (url === "/__preview/status") {
      fetchJson(new URL("/api/health", daemonEndpoint))
        .then(({ status, body }) => {
          const payload = JSON.stringify(
            {
              previewUrl: `http://${host}:${port}/`,
              daemonEndpoint,
              daemonBinary,
              daemonPort,
              dataDir,
              health: { status, body },
            },
            null,
            2,
          );
          response.writeHead(200, {
            "content-type": "application/json; charset=utf-8",
            "cache-control": "no-store",
            "content-length": Buffer.byteLength(payload),
          });
          response.end(payload);
        })
        .catch((error) => sendText(response, 502, `守护进程不可用: ${error.message}`));
      return;
    }

    if (url.startsWith("/api/") || url === "/api" || url.startsWith("/ws")) {
      proxyHttp(request, response, { host: "127.0.0.1", port: daemonPort });
      return;
    }

    if (request.method !== "GET" && request.method !== "HEAD") {
      response.setHeader("allow", "GET, HEAD");
      sendText(response, 405, "Method Not Allowed");
      return;
    }

    const resolved = resolveRequestPath(root, url);
    if (resolved.error === 400) return sendText(response, 400, "Bad Request");
    if (resolved.error === 403) return sendText(response, 403, "Forbidden");
    if (resolved.error === 404) return sendText(response, 404, `Not Found: ${url}`);

    const filePath = resolved.path;
    const type = CONTENT_TYPES.get(extname(filePath).toLowerCase()) ?? "application/octet-stream";
    response.writeHead(200, {
      "content-type": type,
      "content-length": statSync(filePath).size,
      "cache-control": "no-store",
      "x-soxu-preview": "real-daemon",
    });
    if (request.method === "HEAD") {
      response.end();
      return;
    }
    createReadStream(filePath).pipe(response);
  });

  server.on("upgrade", (request, socket, head) => {
    if (!(request.url ?? "").startsWith("/ws")) {
      socket.destroy();
      return;
    }
    proxyWsUpgrade(request, socket, head, { host: "127.0.0.1", port: daemonPort });
  });

  return server;
}

function listenOn(server, host, port) {
  return new Promise((resolveListen, rejectListen) => {
    server.once("error", (error) => {
      if (error.code === "EADDRINUSE") {
        rejectListen(new Error(portInUseMessage("预览", host, port, error.message)));
      } else {
        rejectListen(error);
      }
    });
    server.listen(port, host, resolveListen);
  });
}
