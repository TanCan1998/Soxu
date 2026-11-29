/**
 * 桌面工作台静态预览的一键启服入口（Issue #242）。
 *
 * 前置：`pnpm --dir apps/mobile-web run build:preview`（产出 dist-preview/desktop.html）。
 * 运行：`pnpm --dir apps/mobile-web run preview:desktop`
 *
 * 设计约束（与 #242 任务书一致）：
 * 1. 只用 Node 内置模块，零新增依赖，Windows / macOS / Linux 同构；
 * 2. 默认绑定 127.0.0.1:4176，只服务 dist-preview/ 目录，默认入口 /desktop.html；
 * 3. 产物缺失直接以非 0 退出并给出构建指引，绝不静默构建、绝不触碰
 *    design-system/soxu/preview.html；
 * 4. 端口被占用时明确报错并退出，不自动换端口（避免用户误开旧页面）；
 * 5. 中断信号（Ctrl+C / SIGINT、SIGTERM、以及 Windows Ctrl+Break / SIGBREAK）
 *    均可优雅退出，关闭监听并断开残留连接。
 *
 * 静态预览消费 src/desktop/preview-data.ts 的 Mock 数据：不连接 Daemon，不建立
 * WebSocket，页面内一切会话、diff、审批与统计数字均为演示态。
 */

import { createReadStream, existsSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { createServer as createProbeServer } from "node:net";
import { dirname, extname, join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const DEFAULT_HOST = "127.0.0.1";
const DEFAULT_PORT = 4176;
const DEFAULT_ENTRY = "desktop.html";

// 脚本自身位于 apps/mobile-web/scripts/，预览产物在其同级 dist-preview/。
const scriptDir = dirname(fileURLToPath(import.meta.url));
const pwaDir = resolve(scriptDir, "..");
const defaultRoot = join(pwaDir, "dist-preview");

const CONTENT_TYPES = new Map([
  [".html", "text/html; charset=utf-8"],
  [".js", "text/javascript; charset=utf-8"],
  [".mjs", "text/javascript; charset=utf-8"],
  [".css", "text/css; charset=utf-8"],
  [".json", "application/json; charset=utf-8"],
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

function printUsage() {
  console.log(`用法: node scripts/preview-desktop.mjs [选项]

启动桌面工作台静态预览（无 Daemon，消费 preview-data.ts 的 Mock 数据）。

选项:
  -p, --port <端口>    监听端口，默认 ${DEFAULT_PORT}
      --host <主机>    监听地址，默认 ${DEFAULT_HOST}
      --root <目录>    预览产物目录，默认 apps/mobile-web/dist-preview
  -h, --help           显示本帮助

环境变量（优先级低于命令行参数）:
  SOXU_DESKTOP_PREVIEW_PORT   端口
  SOXU_DESKTOP_PREVIEW_HOST   监听地址
  SOXU_DESKTOP_PREVIEW_ROOT   预览产物目录

常用流程:
  pnpm --dir apps/mobile-web run build:preview
  pnpm --dir apps/mobile-web run preview:desktop
  # 打开 http://${DEFAULT_HOST}:${DEFAULT_PORT}/${DEFAULT_ENTRY}`);
}

function fail(message, code = 1) {
  console.error(message);
  process.exit(code);
}

function parseArgs(argv) {
  const options = {
    port: Number(process.env.SOXU_DESKTOP_PREVIEW_PORT ?? DEFAULT_PORT),
    host: process.env.SOXU_DESKTOP_PREVIEW_HOST ?? DEFAULT_HOST,
    root: process.env.SOXU_DESKTOP_PREVIEW_ROOT ?? defaultRoot,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const readValue = (name) => {
      const value = argv[i + 1];
      if (value === undefined || value.startsWith("-")) {
        fail(`✗ 参数 ${name} 缺少取值\n\n${usageHint()}`, 2);
      }
      i += 1;
      return value;
    };

    if (arg === "-h" || arg === "--help") {
      options.help = true;
    } else if (arg === "-p" || arg === "--port") {
      options.port = Number(readValue(arg));
    } else if (arg === "--host") {
      options.host = readValue(arg);
    } else if (arg === "--root") {
      options.root = readValue(arg);
    } else {
      fail(`✗ 未知参数: ${arg}\n\n${usageHint()}`, 2);
    }
  }

  if (!Number.isInteger(options.port) || options.port < 1 || options.port > 65535) {
    fail(`✗ 端口取值非法: ${options.port}（应为 1-65535 的整数）`, 2);
  }
  if (!options.host) {
    fail("✗ 监听地址不能为空", 2);
  }

  options.root = resolve(options.root);
  return options;
}

function usageHint() {
  return "运行 `node scripts/preview-desktop.mjs --help` 查看用法。";
}

/**
 * 在真正创建 HTTP 服务之前，先在完全相同的主机/端口上试探一次绑定。
 *
 * 参考 t3code `scripts/dev-runner.ts` 的 `checkPortAvailabilityOnHosts`「先探测再监听」思路；
 * 但只探测本服务实际绑定的主机，不额外探测 ::1——本服务只绑 127.0.0.1，
 * 探测 ::1 会把可正常绑定的情况误判为端口占用。
 */
function probePort(host, port) {
  return new Promise((resolveProbe) => {
    const probe = createProbeServer();
    probe.unref();
    probe.once("error", (error) => {
      resolveProbe({ available: false, code: error.code ?? "UNKNOWN", message: error.message });
    });
    probe.once("listening", () => {
      probe.close(() => resolveProbe({ available: true }));
    });
    probe.listen(port, host);
  });
}

function portInUseMessage(host, port, detail) {
  return [
    `✗ 端口已被占用：${host}:${port}`,
    detail ? `    原因: ${detail}` : "",
    "  本脚本不会自动切换到其他端口，以免你打开到过期的旧页面。",
    "  请先释放该端口，或显式指定其他端口，例如：",
    `    pnpm --dir apps/mobile-web run preview:desktop -- --port ${port + 1}`,
  ]
    .filter(Boolean)
    .join("\n");
}

function ensureArtifact(root) {
  const entryPath = join(root, DEFAULT_ENTRY);
  if (!existsSync(entryPath)) {
    fail(
      [
        `✗ 未找到桌面预览产物：${entryPath}`,
        "",
        "  请先构建单文件静态预览：",
        "    pnpm --dir apps/mobile-web run build:preview",
        "",
        "  注意（L-024）：build:preview 会同时重写库内受版本控制的",
        "    design-system/soxu/preview.html",
        "  构建后请还原，避免把生成物带入提交：",
        "    git restore -- design-system/soxu/preview.html",
        "",
        "  本脚本不会代为构建，也不会改写该文件。",
      ].join("\n"),
    );
  }
  if (!statSync(entryPath).isFile()) {
    fail(`✗ 预览产物路径不是普通文件：${entryPath}`);
  }
  return entryPath;
}

function resolveRequestPath(root, requestUrl) {
  const rawPath = (requestUrl ?? "/").split("?", 1)[0] || "/";
  let decoded;
  try {
    decoded = decodeURIComponent(rawPath);
  } catch {
    return { error: 400 };
  }
  // 拒绝 NUL 字节与目录穿越，确保只能读到 root 之内
  if (decoded.includes("\0")) return { error: 400 };

  const relative = decoded === "/" ? `/${DEFAULT_ENTRY}` : decoded;
  const candidate = resolve(root, `.${relative.startsWith("/") ? relative : `/${relative}`}`);
  if (candidate !== root && !candidate.startsWith(root + sep)) {
    return { error: 403 };
  }
  if (!existsSync(candidate) || !statSync(candidate).isFile()) {
    return { error: 404 };
  }
  return { path: candidate };
}

function sendText(response, status, body) {
  response.writeHead(status, {
    "content-type": "text/plain; charset=utf-8",
    "cache-control": "no-store",
    "content-length": Buffer.byteLength(body),
  });
  response.end(body);
}

function createPreviewServer(root) {
  return createServer((request, response) => {
    if (request.method !== "GET" && request.method !== "HEAD") {
      response.setHeader("allow", "GET, HEAD");
      sendText(response, 405, "Method Not Allowed");
      return;
    }

    const resolvedPath = resolveRequestPath(root, request.url);
    if (resolvedPath.error === 400) {
      sendText(response, 400, "Bad Request");
      return;
    }
    if (resolvedPath.error === 403) {
      sendText(response, 403, "Forbidden");
      return;
    }
    if (resolvedPath.error === 404) {
      sendText(response, 404, `Not Found: ${request.url ?? "/"}`);
      return;
    }

    const filePath = resolvedPath.path;
    const type = CONTENT_TYPES.get(extname(filePath).toLowerCase()) ?? "application/octet-stream";
    const size = statSync(filePath).size;
    response.writeHead(200, {
      "content-type": type,
      "content-length": size,
      // 预览必须始终读到最新构建，禁止任何缓存导致的旧页面
      "cache-control": "no-store",
      "x-soxu-preview": "desktop-mock",
    });
    if (request.method === "HEAD") {
      response.end();
      return;
    }
    const stream = createReadStream(filePath);
    stream.on("error", () => {
      if (!response.headersSent) sendText(response, 500, "Internal Server Error");
      else response.destroy();
    });
    stream.pipe(response);
  });
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    printUsage();
    return;
  }

  const entryPath = ensureArtifact(options.root);

  const availability = await probePort(options.host, options.port);
  if (!availability.available) {
    const detail =
      availability.code === "EADDRINUSE"
        ? "已有进程在监听该地址与端口"
        : `${availability.code}: ${availability.message}`;
    fail(portInUseMessage(options.host, options.port, detail));
  }

  const server = createPreviewServer(options.root);
  let shuttingDown = false;

  function shutdown(signal) {
    if (shuttingDown) return;
    shuttingDown = true;
    console.log(`\n… 收到 ${signal}，正在关闭预览服务`);
    const forceTimer = setTimeout(() => {
      // 兜底：断开所有存活连接，保证进程一定退出（不留子进程与悬挂端口）
      server.closeAllConnections?.();
      process.exit(0);
    }, 2000);
    forceTimer.unref();
    server.close(() => {
      clearTimeout(forceTimer);
      console.log("✓ 预览服务已关闭，端口已释放");
      process.exit(0);
    });
    server.closeIdleConnections?.();
  }

  server.on("error", (error) => {
    if (error.code === "EADDRINUSE") {
      fail(portInUseMessage(options.host, options.port, "已有进程在监听该地址与端口"));
    }
    fail(`✗ 预览服务启动失败: ${error.code ?? ""} ${error.message}`);
  });

  server.listen(options.port, options.host, () => {
    const url = `http://${options.host}:${options.port}/${DEFAULT_ENTRY}`;
    console.log("✓ Soxu 桌面工作台静态预览已启动");
    console.log(`  地址: ${url}`);
    console.log(`  产物: ${entryPath}`);
    console.log(`  根目录: ${options.root}`);
    console.log("  数据: preview-data.ts 的 Mock 数据（无 Daemon / 无 WebSocket，数字与对话均为演示态）");
    console.log("  退出: Ctrl+C");
  });

  process.on("SIGINT", () => shutdown("SIGINT"));
  process.on("SIGTERM", () => shutdown("SIGTERM"));
  // Windows Ctrl+Break；也是自动化里唯一能可靠投递到进程的控制台事件
  process.on("SIGBREAK", () => shutdown("SIGBREAK"));
}

main().catch((error) => {
  fail(`✗ 预览服务异常退出: ${error?.stack ?? error}`);
});
