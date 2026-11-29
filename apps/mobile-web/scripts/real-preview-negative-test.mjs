/**
 * 真实 Daemon 预览的**负向回归**（Issue #264 返工）：验证启动/验收失败后不留残留。
 *
 * 覆盖三条失败路径，每条都断言「端口/进程无残留」：
 * 1. **配对码申请失败**：守护进程已启动、`mintPairing` 抛出 ⇒ `startStack` 必须终止守护进程
 *    并释放守护端口，不得把 daemon 留在后台；
 * 2. **预览监听失败（EADDRINUSE）**：在 `beforeListen` 钩子里抢占总监听端口 ⇒
 *    `listen` 失败后仍必须终止守护进程、释放守护端口；抢占者不受影响，释放后端口可再用；
 * 3. **CDP 不可用**：用非 CDP 服务占用调试端口 ⇒ `verify:real-preview` 必须以退出码 2
 *    降级，且**先走 finally 收敛**：浏览器已退出、预览端口与守护端口均已释放、
 *    `evidence.json` 记录 `environmentFailure`。
 *
 * 运行：`pnpm --dir apps/mobile-web run test:real-preview -- --daemon <soxu-daemon>`
 *
 * 前置：`pnpm --dir apps/mobile-web run build`（dist/）+ 可用的 soxu-daemon 产物 + Edge/Chromium。
 * 缺前置时以退出码 2 明确降级，不伪装成通过。测试自选空闲端口，可与常驻预览共存。
 */

import { spawn } from "node:child_process";
import { createServer as createHttpServer } from "node:http";
import { createServer as createTcpServer } from "node:net";
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { findBrowserExecutable, isProcessAlive } from "./cdp-client.mjs";
import {
  ensureDist,
  pwaDir,
  probePort,
  resolveDaemonBinary,
  startStack,
} from "./real-preview-stack.mjs";

const PORT_BASE = 4188;
const DAEMON_PORT_BASE = 7788;
const CDP_PORT_BASE = 9300;

const results = [];
function check(name, ok, detail) {
  results.push({ name, ok: !!ok, detail });
  console.log(`${ok ? "✓" : "✗"} ${name}${ok || !detail ? "" : ` — ${JSON.stringify(detail)}`}`);
  return ok;
}

/** 从基址向后找一个可绑定的端口（避免与常驻预览/守护进程冲突）。 */
async function pickPort(base, used) {
  for (let port = base; port < base + 200; port += 1) {
    if (used.has(port)) continue;
    const probe = await probePort("127.0.0.1", port);
    if (probe.available) {
      used.add(port);
      return port;
    }
  }
  throw new Error(`从 ${base} 起找不到可用端口`);
}

function listen(server, port) {
  return new Promise((resolveListen, rejectListen) => {
    server.once("error", rejectListen);
    server.listen(port, "127.0.0.1", () => resolveListen());
  });
}

function closeServer(server) {
  return new Promise((resolveClose) => {
    server.close(() => resolveClose());
    server.closeAllConnections?.();
    setTimeout(resolveClose, 1000).unref?.();
  });
}

/** 断言某端口可绑定（没有残留监听者）。 */
async function assertPortFree(name, port) {
  const probe = await probePort("127.0.0.1", port);
  return check(name, probe.available, { port, code: probe.code ?? null });
}

function assertDaemonPortFree(name, port) {
  return assertPortFree(name, port);
}

function runNode(script, args) {
  return new Promise((resolveRun) => {
    const child = spawn(process.execPath, [join(pwaDir, "scripts", script), ...args], {
      cwd: pwaDir,
      stdio: ["ignore", "pipe", "pipe"],
      env: { ...process.env },
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    child.on("close", (code) => resolveRun({ code, stdout, stderr }));
  });
}

async function main() {
  const argv = process.argv.slice(2);
  const daemonFlag = argv.indexOf("--daemon");
  const explicitDaemon = daemonFlag >= 0 ? argv[daemonFlag + 1] : null;

  // 前置检查：缺任何一项都以退出码 2 明确降级
  let daemonBinary;
  let distEntry;
  let browserPath;
  try {
    daemonBinary = resolveDaemonBinary(explicitDaemon);
    distEntry = ensureDist(resolve(pwaDir, "dist"));
    browserPath = findBrowserExecutable(process.env.SOXU_BROWSER_PATH ?? null);
  } catch (error) {
    console.error(`✗ 负向回归前置不足（降级，不视为通过）：\n${error?.message ?? error}`);
    process.exit(2);
  }
  if (!browserPath) {
    console.error("✗ 未找到 Edge/Chromium，负向回归第 3 项无法执行（降级，不视为通过）");
    process.exit(2);
  }

  const used = new Set();
  const outRoot = mkdtempSync(join(tmpdir(), "soxu-real-preview-negative-"));
  console.log(`daemon:  ${daemonBinary}`);
  console.log(`dist:    ${distEntry}`);
  console.log(`browser: ${browserPath}`);
  console.log(`证据:    ${outRoot}\n`);

  // ---------- 用例 1：守护进程已起、配对码申请失败 ----------
  {
    const previewPort = await pickPort(PORT_BASE, used);
    const daemonPort = await pickPort(DAEMON_PORT_BASE, used);
    let error = null;
    try {
      await startStack({
        port: previewPort,
        daemonPort,
        daemonBinary,
        workDir: join(outRoot, "case1"),
        mintPairing: async () => {
          throw new Error("注入的配对码申请失败");
        },
      });
    } catch (caught) {
      error = caught;
    }
    check("用例1 启动失败并抛出注入错误", !!error && /注入的配对码申请失败/.test(error.message), {
      message: error?.message?.split("\n")[0] ?? null,
    });
    check("用例1 收敛报告显示守护进程已终止", error?.cleanup?.daemonTerminated === true, {
      cleanup: error?.cleanup ?? null,
    });
    await assertDaemonPortFree("用例1 守护端口已释放", daemonPort);
    await assertPortFree("用例1 预览端口未被占用", previewPort);
  }

  // ---------- 用例 2：守护进程已起、预览 listen 因 EADDRINUSE 失败 ----------
  {
    const previewPort = await pickPort(PORT_BASE, used);
    const daemonPort = await pickPort(DAEMON_PORT_BASE, used);
    // 抢占者：在 beforeListen 钩子里抢占总监听端口，制造「预探测通过、listen 失败」的竞态
    const blocker = createTcpServer();
    let error = null;
    try {
      await startStack({
        port: previewPort,
        daemonPort,
        daemonBinary,
        workDir: join(outRoot, "case2"),
        beforeListen: async () => {
          await listen(blocker, previewPort);
        },
      });
    } catch (caught) {
      error = caught;
    }
    check("用例2 监听失败报端口占用", !!error && /端口已被占用/.test(error.message), {
      message: error?.message?.split("\n")[0] ?? null,
    });
    check("用例2 收敛报告显示守护进程已终止", error?.cleanup?.daemonTerminated === true, {
      cleanup: error?.cleanup ?? null,
    });
    await assertDaemonPortFree("用例2 守护端口已释放", daemonPort);
    // 抢占者仍持有端口：说明失败清理既没留下第二个监听者，也没误伤外部进程
    const whileBlocked = await probePort("127.0.0.1", previewPort);
    check("用例2 抢占者仍持有预览端口（外部监听未被误伤）", whileBlocked.available === false, {
      available: whileBlocked.available,
    });
    await closeServer(blocker);
    await assertPortFree("用例2 抢占者释放后预览端口可再绑定", previewPort);
  }

  // ---------- 用例 3：CDP 不可用 → 验收降级且不残留 ----------
  {
    const previewPort = await pickPort(PORT_BASE, used);
    const daemonPort = await pickPort(DAEMON_PORT_BASE, used);
    const cdpPort = await pickPort(CDP_PORT_BASE, used);
    const outDir = join(outRoot, "case3-evidence");
    mkdirSync(outDir, { recursive: true });

    // 非 CDP 服务：返回合法 JSON 但没有 CDP 页面列表，验收脚本应立刻判定降级
    const fakeCdp = createHttpServer((_request, response) => {
      response.writeHead(200, { "content-type": "application/json" });
      response.end('{"not":"cdp"}');
    });
    await listen(fakeCdp, cdpPort);

    const run = await runNode("real-preview-verify.mjs", [
      "--daemon",
      daemonBinary,
      "--port",
      String(previewPort),
      "--daemon-port",
      String(daemonPort),
      "--cdp-port",
      String(cdpPort),
      "--edge",
      browserPath,
      "--out",
      outDir,
    ]);
    await closeServer(fakeCdp);

    check("用例3 验收以退出码 2 降级", run.code === 2, {
      code: run.code,
      stderrTail: run.stderr.trim().split("\n").slice(-2).join(" | "),
    });
    check("用例3 降级原因指向 CDP 未就绪", /CDP 未就绪/.test(run.stderr), {
      stderrTail: run.stderr.trim().split("\n").slice(-2).join(" | "),
    });

    const evidencePath = join(outDir, "evidence.json");
    let evidence = null;
    try {
      evidence = JSON.parse(readFileSync(evidencePath, "utf8"));
    } catch {
      evidence = null;
    }
    check("用例3 降级后仍写出 evidence.json", !!evidence, { evidencePath });
    check(
      "用例3 证据记录 environmentFailure 且 pass=false",
      !!evidence?.verdict?.environmentFailure && evidence?.verdict?.pass === false,
      { verdict: evidence?.verdict ?? null },
    );
    check(
      "用例3 证据显示预览端口与守护端口均已释放",
      evidence?.teardown?.previewPortReleased === true &&
        evidence?.teardown?.daemonPortReleased === true,
      { teardown: evidence?.teardown ?? null },
    );
    check(
      "用例3 浏览器进程已退出",
      evidence?.teardown?.browserAlive === false &&
        isProcessAlive(evidence?.teardown?.browserPid) === false,
      { browserPid: evidence?.teardown?.browserPid ?? null, alive: evidence?.teardown?.browserAlive },
    );
    check(
      "用例3 守护进程 PID 已不存在",
      !isProcessAlive(evidence?.stack?.daemonPid),
      { daemonPid: evidence?.stack?.daemonPid ?? null },
    );
    await assertPortFree("用例3 预览端口已释放", previewPort);
    await assertDaemonPortFree("用例3 守护端口已释放", daemonPort);
  }

  // ---------- 汇总 ----------
  const failed = results.filter((item) => !item.ok);
  console.log(
    `\n${failed.length === 0 ? "✓" : "✗"} 负向回归：${results.length - failed.length}/${results.length} 项通过`,
  );
  if (failed.length > 0) {
    console.log(JSON.stringify(failed, null, 2));
    process.exitCode = 1;
  } else {
    // 仅在全部通过时清理临时证据；失败时保留供排查
    try {
      rmSync(outRoot, { recursive: true, force: true });
    } catch {
      /* 清理失败不影响结论 */
    }
    process.exitCode = 0;
  }
}

main().catch((error) => {
  console.error(`✗ 负向回归执行失败: ${error?.stack ?? error}`);
  process.exit(2);
});
