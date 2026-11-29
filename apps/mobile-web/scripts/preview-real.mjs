/**
 * 真实 Daemon 连接的桌面工作台预览入口（Issue #264）。
 *
 * 一条命令同时拉起：真实 `soxu-daemon`（回环、临时数据目录）+ 真实 PWA 产物
 * （`apps/mobile-web/dist`）+ 同源 `/api` 与 `/ws` 反向代理。页面打开后输入脚本打印的
 * 6 位配对码即可完成真实配对，随后的连接状态、事件游标、会话与增量事件全部来自
 * 守护进程，**不是** `preview-data.ts` 的 Mock 数据。
 *
 * 用法：
 *   pnpm --dir apps/mobile-web run build
 *   pnpm --dir apps/mobile-web run preview:real
 *   # 打开 http://127.0.0.1:4177/ ，输入终端里打印的 6 位配对码
 *   # Ctrl+C 停止；停止后两个端口都会释放
 *
 * 与静态预览（`preview:desktop`，4176 端口、Mock 数据）互不干扰，可同时运行。
 *
 * 刻意设计：
 * 1. 只绑回环（127.0.0.1），不提供对外暴露开关；
 * 2. 缺产物 / 缺守护进程二进制 / 端口占用一律显式失败并给可执行指引，绝不静默构建、
 *    绝不静默换端口；
 * 3. 配对码 5 分钟过期，刷新 http://127.0.0.1:4177/__preview/pairing 可取新码；
 * 4. 数据目录与守护进程日志写在仓库外（默认系统临时目录），不污染工作树。
 */

import { startStack } from "./real-preview-stack.mjs";

const DEFAULT_PORT = 4177;
const DEFAULT_DAEMON_PORT = 7698;

function printUsage() {
  console.log(`用法: node scripts/preview-real.mjs [选项]

启动「真实守护进程 + 真实 PWA」的同源预览（默认 http://127.0.0.1:4177/）。

选项:
  -p, --port <端口>          预览端口，默认 ${DEFAULT_PORT}
      --daemon-port <端口>   守护进程端口，默认 ${DEFAULT_DAEMON_PORT}
      --host <地址>          监听地址，只允许回环，默认 127.0.0.1
      --root <目录>          PWA 产物目录，默认 apps/mobile-web/dist
      --daemon <可执行文件>  指定 soxu-daemon（默认探测 CARGO_TARGET_DIR / 仓库 target）
      --work-dir <目录>      数据与日志父目录，默认系统临时目录（仓库外）
      --data-dir <目录>      复用指定数据目录（保留已配对设备与会话，可反复预览同一份真实状态）
  -h, --help                 显示本帮助

前置:
  pnpm --dir apps/mobile-web run build     # 只构建前端，不触发 Rust 编译
  # soxu-daemon 产物需已存在（本脚本不代为编译）

环境变量（优先级低于命令行参数）:
  SOXU_PREVIEW_PORT  SOXU_PREVIEW_HOST  SOXU_PREVIEW_ROOT
  SOXU_PREVIEW_DAEMON_PORT  SOXU_DAEMON_BIN  SOXU_PREVIEW_WORK_DIR  SOXU_PREVIEW_DATA_DIR`);
}

function fail(message, code = 1) {
  console.error(message);
  process.exit(code);
}

function parseArgs(argv) {
  const options = {
    port: Number(process.env.SOXU_PREVIEW_PORT ?? DEFAULT_PORT),
    host: process.env.SOXU_PREVIEW_HOST ?? "127.0.0.1",
    daemonPort: Number(process.env.SOXU_PREVIEW_DAEMON_PORT ?? DEFAULT_DAEMON_PORT),
    root: process.env.SOXU_PREVIEW_ROOT ?? undefined,
    daemonBinary: process.env.SOXU_DAEMON_BIN ?? undefined,
    workDir: process.env.SOXU_PREVIEW_WORK_DIR ?? undefined,
    dataDir: process.env.SOXU_PREVIEW_DATA_DIR ?? undefined,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const readValue = (name) => {
      const value = argv[i + 1];
      if (value === undefined || value.startsWith("-")) {
        fail(`✗ 参数 ${name} 缺少取值\n\n运行 \`node scripts/preview-real.mjs --help\` 查看用法。`, 2);
      }
      i += 1;
      return value;
    };
    if (arg === "-h" || arg === "--help") options.help = true;
    else if (arg === "-p" || arg === "--port") options.port = Number(readValue(arg));
    else if (arg === "--daemon-port") options.daemonPort = Number(readValue(arg));
    else if (arg === "--host") options.host = readValue(arg);
    else if (arg === "--root") options.root = readValue(arg);
    else if (arg === "--daemon") options.daemonBinary = readValue(arg);
    else if (arg === "--work-dir") options.workDir = readValue(arg);
    else if (arg === "--data-dir") options.dataDir = readValue(arg);
    else fail(`✗ 未知参数: ${arg}\n\n运行 \`node scripts/preview-real.mjs --help\` 查看用法。`, 2);
  }

  for (const [label, value] of [
    ["预览端口", options.port],
    ["守护进程端口", options.daemonPort],
  ]) {
    if (!Number.isInteger(value) || value < 1 || value > 65535) {
      fail(`✗ ${label}取值非法: ${value}（应为 1-65535 的整数）`, 2);
    }
  }
  return options;
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    printUsage();
    return;
  }

  const stack = await startStack(options);
  const stats = stack.daemonStats();

  console.log("✓ Soxu 真实守护进程预览已启动");
  console.log(`  预览地址:   ${stack.url}`);
  console.log(`  守护进程:   ${stack.daemonEndpoint}（PID ${stack.daemonPid}）`);
  console.log(`  守护二进制: ${stats.path}`);
  console.log(`              ${stats.bytes} 字节，构建于 ${stats.mtime}`);
  console.log(`  PWA 产物:   ${stack.distEntry}`);
  console.log(`  数据目录:   ${stack.dataDir}（仓库外，可随时删除）`);
  console.log(`  守护日志:   ${stack.logDir}`);
  console.log("");
  console.log(`  ➜ 6 位配对码: ${stack.initialPairing.sixDigitCode}  （${stack.initialPairing.ttlSeconds}s 后过期）`);
  console.log("    打开预览地址 → 地址栏已默认填好预览源 → 输入上面的配对码 → 「验证指纹并上线」");
  console.log(`    配对码过期后刷新: ${stack.url}__preview/pairing`);
  console.log("    数据来源: 真实 daemon 快照 + WS 增量事件（无 Mock 演示数据）");
  console.log("");
  console.log("  退出: Ctrl+C（停止后释放预览与守护进程两个端口）");

  let shuttingDown = false;
  const shutdown = async (signal) => {
    if (shuttingDown) return;
    shuttingDown = true;
    console.log(`\n… 收到 ${signal}，正在关闭守护进程与预览服务`);
    try {
      const result = await stack.close();
      console.log(
        `✓ 已停止：预览端口${result.previewPortReleased ? "已释放" : "仍被占用"}，` +
          `守护进程端口${result.daemonPortReleased ? "已释放" : "仍被占用"}` +
          (result.daemonExit ? `（守护进程退出码 ${result.daemonExit.code}）` : ""),
      );
      process.exit(0);
    } catch (error) {
      console.error(`✗ 关闭失败: ${error?.message ?? error}`);
      process.exit(1);
    }
  };

  process.on("SIGINT", () => void shutdown("SIGINT"));
  process.on("SIGTERM", () => void shutdown("SIGTERM"));
  // Windows Ctrl+Break：自动化里可可靠投递的控制台事件，与 SIGINT 共用同一 shutdown
  process.on("SIGBREAK", () => void shutdown("SIGBREAK"));
}

main().catch((error) => {
  fail(`✗ 真实预览启动失败: ${error?.message ?? error}`);
});
