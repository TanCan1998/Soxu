const assert = require("node:assert/strict");
const readline = require("node:readline");

const args = process.argv.slice(2);
const session = "eeddccbb-1234-4234-8234-eeddccbbaa99";
const emit = (record) => process.stdout.write(`${JSON.stringify(record)}\n`);
const readOnlyArgs = [
  "--mode", "rpc", "--no-tools", "--no-extensions", "--no-mcp",
  "--no-skills", "--no-prompt-templates", "--no-context-files",
  "--no-approve", "--offline",
];
assert.deepEqual(args.slice(0, readOnlyArgs.length), readOnlyArgs);

const input = readline.createInterface({ input: process.stdin });
let currentPrompt;
const settle = () => {
  emit({ type: "message_end", message: { role: "assistant", stopReason: "stop" } });
  emit({ type: "agent_settled" });
};
input.on("line", (line) => {
  const command = JSON.parse(line);
  if (command.type === "get_state") {
    return;
  }
  if (command.type === "get_session_stats") {
    if (currentPrompt === "settled-hold") return;
    emit({ type: "response", id: command.id, success: true });
    return;
  }
  if (command.type === "steer") {
    assert.equal(currentPrompt, "hold");
    if (command.message === "no-ack") return;
    if (command.message === "exit-no-ack") process.exit(0);
    if (command.message === "late-ack") {
      settle();
      setTimeout(() => emit({ type: "response", id: command.id, success: true }), 100);
      return;
    }
    if (command.message.endsWith("\n\nsteer-negative")) {
      assert(command.message.startsWith("[只读上下文引用"));
      assert(command.message.includes('文件引用："source.rs"'));
      assert(command.message.includes("移交说明：目标代理或模型未在当前可用目录中核验，保留当前会话默认设置"));
      assert(!command.message.includes("../escape-model"));
      emit({ type: "response", id: command.id, success: true });
      settle();
      return;
    }
    if (command.message.endsWith("\n\ncontext-steer")) {
      assert(command.message.startsWith("[只读上下文引用"));
      assert(command.message.includes('文件引用："source.rs"'));
      assert(!command.message.includes("unprojected-chip-id"));
      emit({type: "response", id: command.id, success: true});
      settle();
      return;
    }
    const accepted = command.message !== "reject";
    emit({ type: "response", id: command.id, success: accepted });
    if (accepted) {
      emit({ type: "message_update", assistantMessageEvent: {
        type: "text_delta", contentIndex: 0, delta: ` Pi steer ${command.message}`,
      } });
    }
    if (command.message === "finish") settle();
    return;
  }
  assert.equal(command.type, "prompt");
  const prompt = command.message;
  currentPrompt = prompt;
  if (prompt.endsWith("\n\ncontext-queued")) {
    assert(prompt.startsWith("[只读上下文引用"));
    assert(prompt.includes('文件引用："source.rs"'));
    assert(prompt.includes("移交说明：codex / group/gpt-6.2-astra"));
    assert(!prompt.includes("unprojected-chip-id"));
  }
  if (prompt.endsWith("\n\nfirst-negative") || prompt.endsWith("\n\nfifo-negative")) {
    assert(prompt.startsWith("[只读上下文引用"));
    assert(prompt.includes('文件引用："source.rs"'));
    assert(prompt.includes("移交说明：目标代理或模型未在当前可用目录中核验，保留当前会话默认设置"));
    assert(!prompt.includes("../escape-model"));
    assert(!prompt.includes("unprojected-chip-id"));
  }
  const tail = args.slice(readOnlyArgs.length);
  if (tail[0] === "--thinking") {
    assert.match(tail[1], /^(?:low|medium|high|xhigh|max)$/);
    tail.splice(0, 2);
  }
  assert(!args.some(arg => arg.startsWith("--model=")));
  if (tail[0] === "--model") {
    assert.match(tail[1], /^[A-Za-z0-9_./:\[\]-]+$/);
    tail.splice(0, 2);
  }
  const initialPrompt = ["fresh", "invalid"].includes(prompt) || prompt.endsWith("\n\nfirst-negative");
  assert.deepEqual(tail, initialPrompt ? [] : ["--session", session]);
  emit({
    type: "response", id: "state", success: true,
    data: { sessionId: prompt === "invalid" ? "/untrusted/session.jsonl" : session },
  });
  emit({ type: "response", id: command.id, success: true });
  emit({ type: "agent_start" });
  emit({
    type: "message_update",
    assistantMessageEvent: { type: "text_delta", contentIndex: 0, delta: `Pi ${prompt}` },
  });
  if (prompt === "hold") {
    return;
  }
  if (prompt === "settled-hold") {
    settle();
    return;
  }
  emit({
    type: "message_end",
    message: { role: "assistant", stopReason: prompt === "fail" ? "error" : "stop" },
  });
  emit({ type: "agent_settled" });
});
