/**
 * 事件流按页追平的用例（Issue #214；父 #210）。
 *
 * 运行方式（不新增任何依赖，Node 原生类型剥离直接执行 TS）：
 *
 * ```powershell
 * node --test apps/mobile-web/src/lib/catch-up.test.ts
 * ```
 *
 * 说明：本仓未引入 `@types/node`，因此 node 内建模块沿用 `turn-retention.test.ts`
 * 的「计算得到的模块名 + 最小类型声明」写法，避免为测试新增依赖；`tsc --noEmit`
 * 仍会检查本文件。
 */

import type { EventEnvelope } from "./daemon-protocol.ts";
import { DEFAULT_CATCH_UP_MAX_PAGES, DEFAULT_CATCH_UP_PAGE_SIZE, catchUpToHead, type CatchUpPage } from "./catch-up.ts";

type TestFn = (name: string, fn: () => void | Promise<void>) => void;

interface AssertStrict {
  equal(actual: unknown, expected: unknown, message?: string): void;
  notEqual(actual: unknown, expected: unknown, message?: string): void;
  ok(value: unknown, message?: string): void;
  deepEqual(actual: unknown, expected: unknown, message?: string): void;
  rejects(block: Promise<unknown>, expected?: RegExp): Promise<void>;
}

// 计算得到的模块名避免 TS 静态解析 node 内建类型（本仓无 @types/node）。
const testSpecifier = "node:" + "test";
const assertSpecifier = "node:" + "assert/strict";
const { test } = (await import(testSpecifier)) as { test: TestFn };
const assert = ((await import(assertSpecifier)) as { default: AssertStrict }).default;

/** 构造最小可用事件信封；追平只关心 `seq`。 */
function env(seq: number): EventEnvelope {
  return {
    protocol_version: 1,
    seq,
    timestamp: "2026-11-29T00:00:00.000Z",
    payload: { event: "catch_up_completed", data: { from_seq: seq - 1, to_seq: seq, count: 1 } },
  };
}

/** 连续的 `count` 条事件，序号从 `from` 开始。 */
function events(from: number, count: number): EventEnvelope[] {
  return Array.from({ length: count }, (_, i) => env(from + i));
}

interface FetchCall {
  afterSeq: number;
  limit: number;
}

/**
 * 按 `after_seq` 语义切页的假服务端：返回 `seq > afterSeq` 的前 `limit` 条，
 * 头部序号固定为 `latestSeq`。
 */
function pagedFetcher(
  source: EventEnvelope[],
  latestSeq: number,
  calls: FetchCall[],
): (afterSeq: number, limit: number) => Promise<CatchUpPage> {
  return async (afterSeq, limit) => {
    calls.push({ afterSeq, limit });
    return {
      events: source.filter((e) => e.seq > afterSeq).slice(0, limit),
      latest_seq: latestSeq,
    };
  };
}

test("零事件：单页为空且已在头部时不报错", async () => {
  const calls: FetchCall[] = [];
  const appliedSeqs: number[] = [];
  const result = await catchUpToHead({
    afterSeq: 7,
    fetchPage: pagedFetcher([], 7, calls),
    apply: (e) => appliedSeqs.push(e.seq),
  });

  assert.deepEqual(result, { applied: 0, lastSeq: 7 });
  assert.equal(appliedSeqs.length, 0);
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0], { afterSeq: 7, limit: DEFAULT_CATCH_UP_PAGE_SIZE });
});

test("正好一页：500 条覆盖到头部时只请求一次", async () => {
  const calls: FetchCall[] = [];
  const appliedSeqs: number[] = [];
  const result = await catchUpToHead({
    afterSeq: 100,
    fetchPage: pagedFetcher(events(101, 500), 600, calls),
    apply: (e) => appliedSeqs.push(e.seq),
  });

  assert.deepEqual(result, { applied: 500, lastSeq: 600 });
  assert.equal(appliedSeqs.length, 500);
  assert.equal(appliedSeqs[0], 101);
  assert.equal(appliedSeqs[appliedSeqs.length - 1], 600);
  assert.equal(calls.length, 1);
});

test("超过一页：501 条分两页续读，第二页 after_seq 为首页末序号", async () => {
  const calls: FetchCall[] = [];
  const appliedSeqs: number[] = [];
  const result = await catchUpToHead({
    afterSeq: 0,
    fetchPage: pagedFetcher(events(1, 501), 501, calls),
    apply: (e) => appliedSeqs.push(e.seq),
  });

  assert.deepEqual(result, { applied: 501, lastSeq: 501 });
  assert.equal(appliedSeqs.length, 501);
  assert.equal(calls.length, 2);
  assert.equal(calls[1].afterSeq, appliedSeqs[500 - 1]);
  assert.equal(calls[1].afterSeq, 500);
});

test("1200 条分三页全部应用，无重复无遗漏", async () => {
  const calls: FetchCall[] = [];
  const appliedSeqs: number[] = [];
  const result = await catchUpToHead({
    afterSeq: 0,
    fetchPage: pagedFetcher(events(1, 1_200), 1_200, calls),
    apply: (e) => appliedSeqs.push(e.seq),
  });

  assert.deepEqual(result, { applied: 1_200, lastSeq: 1_200 });
  assert.equal(calls.length, 3);
  assert.deepEqual(
    calls.map((c) => c.afterSeq),
    [0, 500, 1_000],
  );
  assert.equal(appliedSeqs.length, 1_200);
  assert.equal(new Set(appliedSeqs).size, 1_200);
  // 严格升序即等价于「不重复、不遗漏」
  assert.deepEqual(appliedSeqs, Array.from({ length: 1_200 }, (_, i) => i + 1));
});

test("页内重复边界：下一页首条 seq 等于已应用末序号时跳过", async () => {
  const calls: FetchCall[] = [];
  const appliedSeqs: number[] = [];
  const result = await catchUpToHead({
    afterSeq: 0,
    fetchPage: async (afterSeq, limit) => {
      calls.push({ afterSeq, limit });
      if (afterSeq === 0) return { events: events(1, 500), latest_seq: 501 };
      // 防御服务端边界：再次回放已应用的末条
      return { events: [env(500), env(501)], latest_seq: 501 };
    },
    apply: (e) => appliedSeqs.push(e.seq),
  });

  assert.deepEqual(result, { applied: 501, lastSeq: 501 });
  assert.equal(calls.length, 2);
  assert.equal(appliedSeqs.length, 501);
  assert.equal(appliedSeqs.filter((s) => s === 500).length, 1);
  assert.equal(appliedSeqs[appliedSeqs.length - 1], 501);
});

test("空页但对不上头部：抛错且不假装完成", async () => {
  const calls: FetchCall[] = [];
  let applied = 0;
  const promise = catchUpToHead({
    afterSeq: 0,
    fetchPage: async (afterSeq, limit) => {
      calls.push({ afterSeq, limit });
      return { events: [], latest_seq: 900 };
    },
    apply: () => {
      applied += 1;
    },
  });

  await assert.rejects(promise, /空页/);
  assert.equal(applied, 0);
  assert.equal(calls.length, 1);
});

test("第二页失败：向上抛出，已应用条数保留且调用方游标不越界", async () => {
  const calls: FetchCall[] = [];
  const appliedSeqs: number[] = [];
  let callerCursor = 0;
  const promise = catchUpToHead({
    afterSeq: 0,
    fetchPage: async (afterSeq, limit) => {
      calls.push({ afterSeq, limit });
      if (afterSeq === 0) return { events: events(1, 500), latest_seq: 1_200 };
      throw new Error("RPC 超时");
    },
    apply: (e) => {
      appliedSeqs.push(e.seq);
      callerCursor = e.seq;
    },
  });

  await assert.rejects(promise, /RPC 超时/);
  assert.equal(appliedSeqs.length, 500);
  assert.equal(callerCursor, 500);
  assert.ok(callerCursor < 1_200);
  assert.equal(calls.length, 2);
});

test("maxPages 耗尽：抛错且信息带上已应用序号与头部序号", async () => {
  const calls: FetchCall[] = [];
  const appliedSeqs: number[] = [];
  const promise = catchUpToHead({
    afterSeq: 0,
    pageSize: 100,
    maxPages: 2,
    fetchPage: pagedFetcher(events(1, 1_000), 1_000, calls),
    apply: (e) => appliedSeqs.push(e.seq),
  });

  await assert.rejects(promise, /#200.*#1000/);
  assert.equal(calls.length, 2);
  assert.equal(appliedSeqs.length, 200);
  assert.equal(appliedSeqs[appliedSeqs.length - 1], 200);
});

test("默认上限与服务端 limit 约束保持一致", () => {
  assert.equal(DEFAULT_CATCH_UP_PAGE_SIZE, 500);
  assert.equal(DEFAULT_CATCH_UP_MAX_PAGES, 64);
});
