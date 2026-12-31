const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const args = process.argv.slice(2);
const session = "aabbccdd-1234-4234-8234-aabbccddeeff";
const prompt = fs.readFileSync(0, "utf8");
const emit = (record) => process.stdout.write(`${JSON.stringify(record)}\n`);

assert.deepEqual(args.slice(0, 5), [
  "--ask-for-approval", "never", "-c", 'sandbox_mode="read-only"', "exec",
]);
// 模型控制可以随目录协商变化，但不允许额外的权限或沙箱参数。
const tail = args.slice(5);
const fresh = ["hold", "directory", "fresh-tools", "hold-tools"].includes(prompt);
if (!fresh) assert.equal(tail.shift(), "resume");
assert.deepEqual(tail.splice(0, 2), ["--json", "--skip-git-repo-check"]);
if (tail[0] === "--effort") {
  assert.match(tail[1], /^(?:low|medium|high|xhigh|max)$/);
  tail.splice(0, 2);
}
if (fresh) assert.deepEqual(tail.splice(0, 2), ["--sandbox", "read-only"]);
assert(!args.some(arg => arg.startsWith("--model=")));
if (tail[0] === "--model") {
  assert.match(tail[1], /^[A-Za-z0-9_./:\[\]-]+$/);
  tail.splice(0, 2);
}
assert.deepEqual(tail, fresh ? ["-"] : [session, "-"]);
if (prompt === "directory") {
  assert.equal(path.basename(process.cwd()), "project-fixture");
} else {
  assert.match(path.basename(process.cwd()), /^qc_[0-9a-f]{32}$/);
  assert.equal(path.basename(path.dirname(process.cwd())), "quick-chats");
}

emit({ type: "thread.started", thread_id: session });
emit({ type: "turn.started" });
if (prompt.endsWith("-tools")) {
  const complete = { type: "command_execution", id: "fixture-completed", exit_code: 0 };
  emit({ type: "item.completed", item: complete });
  emit({ type: "item.started", item: { type: "command_execution", id: "fixture-pending" } });
  switch (prompt) {
    case "hold-tools": setInterval(() => {}, 1000); break;
    case "native-fail-tools": emit({ type: "turn.failed" }); break;
    case "process-fail-tools": process.exitCode = 7; break;
    case "eof-tools": break;
    default: emit({ type: "turn.completed", usage: { output_tokens: 3 } });
  }
} else if (prompt === "fail") {
  process.stderr.write("private diagnostic\n");
  emit({ type: "turn.failed", error: { message: "private diagnostic" } });
  process.exitCode = 7;
} else {
  emit({ type: "item.completed", item: { type: "agent_message", text: `回复 ${prompt}` } });
  if (prompt === "hold") {
    setInterval(() => {}, 1000);
  } else {
    emit({ type: "turn.completed", usage: { input_tokens: 10, output_tokens: 3 } });
  }
}
