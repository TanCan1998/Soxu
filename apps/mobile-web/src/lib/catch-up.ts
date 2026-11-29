/**
 * 事件流按页追平的纯函数（Issue #214；父 #210）。
 *
 * `catch_up_events` 单次返回量受服务端 `limit` 上限约束（500），离线期间事件超过
 * 一页时必须继续按 `after_seq` 续读；否则会把「只补了 500 条」误当作已经追平到
 * 头部，剩余事件永不补读。本模块只负责分页与游标推进，不依赖 React/DOM，
 * 便于用 `node --test` 直接验证（参考 `turn-retention.ts` 的纯函数拆分方式）。
 */

import type { EventEnvelope } from "./daemon-protocol";

export type CatchUpPage = { events: EventEnvelope[]; latest_seq: number };

export type CatchUpResult = {
  /** 本次真正应用到视图的事件条数（跳过重复项后计数）。 */
  applied: number;
  /** 追平结束后已应用到的最大序号。 */
  lastSeq: number;
};

export interface CatchUpOptions {
  /** 起始游标：本地最后一条已应用事件的序号。 */
  afterSeq: number;
  /** 单页请求条数，默认 500（服务端允许的上限）。 */
  pageSize?: number;
  /** 最多请求页数，默认 64，防止服务端反复返回不可推进的页导致死循环。 */
  maxPages?: number;
  fetchPage: (afterSeq: number, limit: number) => Promise<CatchUpPage>;
  /** 逐条应用事件；调用方负责推进自身游标。 */
  apply: (event: EventEnvelope) => void;
}

export const DEFAULT_CATCH_UP_PAGE_SIZE = 500;
export const DEFAULT_CATCH_UP_MAX_PAGES = 64;

/**
 * 从 `afterSeq` 开始逐页续读，直到追平 `latest_seq`。
 *
 * 语义（与 Issue #214 一致）：
 * - 每页按返回顺序应用，`lastSeq` 取最大值，下一页用 `lastSeq` 作为 `after_seq`；
 * - 页内 `seq <= lastSeq` 的条目视为服务端边界重复，跳过不重复应用；
 * - `lastSeq >= latest_seq` 视为追平完成，返回实际应用条数与末序号；
 * - 返回空页但未到头部 → 抛错（不能假装追平完成）；
 * - 单页请求失败 → 原样向上抛，调用方保留原游标；
 * - 超过 `maxPages` → 抛错，错误信息带 `lastSeq/latest_seq` 便于诊断。
 */
export async function catchUpToHead(options: CatchUpOptions): Promise<CatchUpResult> {
  const pageSize = options.pageSize ?? DEFAULT_CATCH_UP_PAGE_SIZE;
  const maxPages = options.maxPages ?? DEFAULT_CATCH_UP_MAX_PAGES;

  let lastSeq = options.afterSeq;
  /** 已知头部：请求前未知，按 `afterSeq` 起步，只单调上移。 */
  let latestSeq = options.afterSeq;
  let applied = 0;
  let pages = 0;

  while (pages < maxPages) {
    const page = await options.fetchPage(lastSeq, pageSize);
    pages += 1;
    if (page.latest_seq > latestSeq) latestSeq = page.latest_seq;

    for (const env of page.events) {
      // 防御服务端边界：`after_seq` 语义之外的重复回放不得重复应用
      if (env.seq <= lastSeq) continue;
      options.apply(env);
      applied += 1;
      lastSeq = env.seq;
    }

    if (lastSeq >= latestSeq) return { applied, lastSeq };
    if (page.events.length === 0) {
      throw new Error(`追平中断：已应用至 #${lastSeq}，守护进程头部 #${latestSeq}，返回空页`);
    }
  }

  throw new Error(
    `追平未完成：已应用至 #${lastSeq}，守护进程头部 #${latestSeq}（超过 ${maxPages} 页上限）`,
  );
}
