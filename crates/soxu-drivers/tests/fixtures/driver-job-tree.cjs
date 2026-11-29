// 驱动域 Job 回归夹具（`#240` P2c）：派生一个长命孙进程后立即正常退出。
//
// 判据设计：父进程**正常结束**，孙进程仍在运行。
// - Job 路径（Windows 默认）：回合结束后容器句柄释放，`KILL_ON_JOB_CLOSE` 由内核终止
//   遗留成员，孙进程必须变得不可观测；
// - `SOXU_TREE_JOB=off` 路径：没有容器，孙进程必然存活。
// 因此「父进程正常结束」就能区分两条路径，不依赖 `taskkill` 的退出码（那是 E0，不证明
// 任何成员消失）。
//
// `check` 子命令把「仍存活的个数」作为退出码，0 表示给到的 PID 全部不可观测。
//
// `SOXU_FIXTURE_MODE=hold`：发完事件后**继续存活**，供 `TurnControl::cancel()` 的终止路径
// 用例取消一个仍在进行的回合。
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const readline = require("node:readline");

const session = "aabbccdd-1234-4234-8234-aabbccddeeff";
const emit = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);

if (process.argv[2] === "check") {
  let alive = 0;
  for (const pid of process.argv.slice(3).map(Number)) {
    try {
      process.kill(pid, 0);
      alive += 1;
    } catch (error) {
      if (error.code !== "ESRCH") throw error;
    }
  }
  process.exitCode = alive;
} else {
  const kind = process.env.SOXU_FIXTURE_KIND;
  const prompt = process.env.SOXU_FIXTURE_PROMPT;
  const hold = process.env.SOXU_FIXTURE_MODE === "hold";
  // `hold` 模式下回合不收尾：驱动只能靠取消 / 终止来结束本轮。
  const keepAlive = () => {
    if (hold) setInterval(() => {}, 1000);
  };

  // 孙进程：独立存活。回调里写 PID 后才 `unref()`，否则句柄一旦不持引用，父进程
  // 可能在 `spawn` 回调前就退出，留下空证据。
  function leaveDescendant() {
    const grandchild = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"], {
      stdio: "ignore",
      windowsHide: true,
      // `detached` 让孙进程不随夹具进程退出而被运行时自身回收（实测：非 detached 的
      // 孙进程会在父进程退出时被 Node 一并清理，那样就无法区分「有无容器」）。
      detached: true,
    });
    grandchild.once("spawn", () => {
      const text = `${process.pid} ${grandchild.pid}`;
      const target = process.env.SOXU_TEST_TREE_PIDS;
      if (target) fs.writeFileSync(target, text);
      grandchild.unref();
    });
  }

  function reportAnswer() {
    emit({ type: "item.completed", item: { type: "agent_message", text: prompt } });
  }

  if (kind === "pi") {
    // Pi 走 stdin 上的 JSON-RPC：握手 → 提示 → 正常收尾（`stopReason: stop`）。
    const reader = readline.createInterface({ input: process.stdin });
    reader.on("line", (line) => {
      const request = JSON.parse(line);
      const { id, type } = request;
      if (type === "get_state") {
        emit({ id, type: "response", command: type, success: true, data: { sessionId: session } });
      } else if (type === "get_session_stats") {
        emit({ id, type: "response", command: type, success: true, data: { contextUsage: { tokens: 1 } } });
      } else if (type === "prompt") {
        emit({ id, type: "response", command: type, success: true, data: { disposition: "started" } });
        emit({ type: "agent_start" });
        leaveDescendant();
        keepAlive();
        if (hold) return;
        emit({
          type: "message_end",
          message: { role: "assistant", stopReason: "stop", content: [{ type: "text", text: prompt }] },
        });
        emit({ type: "agent_settled", aborted: false });
      }
    });
  } else if (kind === "agy") {
    leaveDescendant();
    keepAlive();
    if (hold) return;
    emit({
      event: "result",
      result: { conversation_id: session, status: "SUCCESS", response: prompt },
    });
  } else {
    // 其余类别用 stdin 传递提示词：读完即与驱动侧写入对齐。
    fs.readFileSync(0, "utf8");
    switch (kind) {
      case "codex":
        emit({ type: "thread.started", thread_id: session });
        emit({ type: "turn.started" });
        leaveDescendant();
        keepAlive();
        if (hold) break;
        reportAnswer();
        emit({ type: "turn.completed", usage: { input_tokens: 1, output_tokens: 1 } });
        break;
      case "claude":
      case "qwen":
        emit({ type: "system", subtype: "init", session_id: session });
        leaveDescendant();
        keepAlive();
        if (hold) break;
        emit({ type: "assistant", message: { content: [{ type: "text", text: prompt }] } });
        emit({ type: "result", subtype: "success" });
        break;
      case "copilot":
        emit({ type: "session.start", data: { sessionId: session } });
        leaveDescendant();
        keepAlive();
        if (hold) break;
        emit({ type: "assistant.message", data: { messageId: "message-0", content: prompt } });
        emit({ type: "assistant.turn_end", data: { turnId: "0" } });
        break;
      case "opencode":
        emit({ type: "step_start", sessionID: session, part: { type: "step-start" } });
        leaveDescendant();
        keepAlive();
        if (hold) break;
        emit({ type: "text", sessionID: session, part: { type: "text", text: prompt } });
        emit({ type: "step_finish", sessionID: session, part: { type: "step-finish", reason: "stop" } });
        break;
      default:
        throw new Error("未知夹具类别: " + kind);
    }
  }
}
