/**
 * UI 模型保留上限的纯函数用例（Issue #169；resource-lifecycle §3 P1-2 / §5 阶段 4）。
 *
 * 运行方式（不新增任何依赖，Node 原生类型剥离直接执行 TS）：
 *
 * ```powershell
 * node --test apps/mobile-web/src/lib/turn-retention.test.ts
 * ```
 *
 * 说明：本仓未引入 `@types/node`，因此 node 内建模块走「计算得到的模块名 + 最小类型声明」，
 * 避免为测试新增依赖或第三方类型包；`tsc --noEmit` 仍会检查本文件。
 */

import type { TurnMessage } from "@/types";
import {
  DEFAULT_TURN_RETENTION,
  TURN_RETENTION_MAX_BYTES,
  TURN_RETENTION_MAX_TURNS,
  appendRetainedTurn,
  estimateTurnBytes,
  retainTurnMessages,
  sessionModelKey,
} from "./daemon-store.ts";

type TestFn = (name: string, fn: () => void) => void;

interface AssertStrict {
  equal(actual: unknown, expected: unknown, message?: string): void;
  notEqual(actual: unknown, expected: unknown, message?: string): void;
  ok(value: unknown, message?: string): void;
  deepEqual(actual: unknown, expected: unknown, message?: string): void;
}

// 计算得到的模块名避免 TS 静态解析 node 内建类型（本仓无 @types/node）。
const testSpecifier = "node:" + "test";
const assertSpecifier = "node:" + "assert/strict";
const { test } = (await import(testSpecifier)) as { test: TestFn };
const assert = ((await import(assertSpecifier)) as { default: AssertStrict }).default;

function turn(
  id: string,
  role: "user" | "assistant",
  text = "内容",
): TurnMessage {
  return { id, role, author: role === "user" ? "你" : "codex · gpt-6.2", text };
}

test("默认上限为最近 500 条与 8 MiB", () => {
  assert.equal(TURN_RETENTION_MAX_TURNS, 500);
  assert.equal(TURN_RETENTION_MAX_BYTES, 8 * 1024 * 1024);
  assert.deepEqual(DEFAULT_TURN_RETENTION, { maxTurns: 500, maxBytes: 8 * 1024 * 1024 });
});

test("一万条回合按条数上限裁剪且丢弃最旧", () => {
  const turns: TurnMessage[] = [];
  for (let i = 0; i < 10_000; i += 1) {
    turns.push(turn(`m-${i}`, i % 2 === 0 ? "user" : "assistant", `第 ${i} 条`));
  }
  const { turns: kept, stats } = retainTurnMessages(turns);

  assert.equal(stats.retained, 500);
  assert.equal(stats.dropped, 9_500);
  assert.equal(kept.length, 500);
  assert.equal(kept[0].id, "m-9500");
  assert.equal(kept[kept.length - 1].id, "m-9999");
  assert.ok(stats.estimatedBytes <= TURN_RETENTION_MAX_BYTES);
  // 诊断字段与实际数组自洽。
  assert.equal(stats.estimatedBytes, kept.reduce((sum, t) => sum + estimateTurnBytes(t), 0));
});

test("字节预算先于条数上限触底", () => {
  const turns: TurnMessage[] = [];
  const heavy = "字".repeat(8 * 1024); // 约 24 KiB/条
  for (let i = 0; i < 2_000; i += 1) {
    turns.push(turn(`big-${i}`, "assistant", `${i}:${heavy}`));
  }
  const { turns: kept, stats } = retainTurnMessages(turns);

  assert.ok(stats.retained < TURN_RETENTION_MAX_TURNS, `实际保留 ${stats.retained}`);
  assert.ok(stats.retained > 0);
  assert.ok(stats.estimatedBytes <= TURN_RETENTION_MAX_BYTES);
  assert.equal(stats.dropped, 2_000 - kept.length);
  assert.equal(kept[kept.length - 1].id, "big-1999");
});

test("尾部进行中回合组与最后一条消息永不被裁剪", () => {
  const turns: TurnMessage[] = [];
  for (let i = 0; i < 600; i += 1) {
    turns.push(turn(`done-${i}`, "assistant", `完成 ${i}`));
  }
  turns.push(turn("live-user", "user", "进行中的指令"));
  turns.push(turn("live-reply", "assistant", "正在流式回复"));

  const { turns: kept, stats } = retainTurnMessages(turns);
  assert.equal(kept.length, 500);
  assert.equal(stats.dropped, 102);
  assert.equal(kept[kept.length - 2].id, "live-user");
  assert.equal(kept[kept.length - 1].id, "live-reply");

  // 预算被压到 0 也不丢最后一条（否则时间线会变空）。
  const only = retainTurnMessages([turn("a", "user"), turn("b", "assistant")], {
    maxTurns: 0,
    maxBytes: 0,
  });
  assert.deepEqual(
    only.turns.map((t) => t.id),
    ["a", "b"],
  );
});

test("未触发裁剪时保持原数组引用与零丢弃", () => {
  const turns = [turn("x", "user"), turn("y", "assistant")];
  const result = retainTurnMessages(turns);
  assert.equal(result.turns, turns);
  assert.equal(result.stats.dropped, 0);
  assert.equal(result.stats.retained, 2);
});

test("提问与待审批属于独立切片，不参与回合裁剪", () => {
  const turns = [turn("u1", "user"), turn("a1", "assistant")];
  const appended = appendRetainedTurn(turns, { ...turns[1], text: "更新后的回复" });

  // upsert 语义：同 id 原地替换，不新增条数。
  assert.equal(appended.length, 2);
  assert.equal(appended[1].text, "更新后的回复");
  assert.equal(appended[0], turns[0]);
  // 估算字节为单调上界：内容越长越大。
  assert.ok(estimateTurnBytes(appended[1]) > estimateTurnBytes(turns[1]));
});

test("工具卡内容计入估算字节", () => {
  const bare = turn("t1", "assistant", "同一段正文");
  const withTool: TurnMessage = {
    ...bare,
    tools: [
      {
        id: "tool-1",
        kind: "bash",
        title: "运行 cargo test -p soxu-desktop",
        status: "running",
        lines: ["正在编译 soxu-desktop"],
      },
    ],
  };
  assert.ok(estimateTurnBytes(withTool) > estimateTurnBytes(bare));
});

test("会话模型键区分工作区与快聊，避免切换时串号", () => {
  const workspace = sessionModelKey({ kind: "workspace", id: "target-1" });
  const quick = sessionModelKey({ kind: "quick", id: "target-1" });
  assert.equal(workspace, "workspace:target-1");
  assert.equal(quick, "quick:target-1");
  assert.notEqual(workspace, quick);
});
