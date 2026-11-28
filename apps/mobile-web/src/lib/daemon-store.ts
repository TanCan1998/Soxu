/**
 * Daemon 快照与事件流到既有前端视图模型（`types.ts`）的映射层。
 *
 * 设计边界：真实数据优先；daemon 未提供的字段（如受管脚本、定时任务）
 * 保留空集占位而非伪造数据，等对应协议能力接入后自然补齐。
 */

import type {
  ApprovalAuditRecord,
  ApprovalItemSnapshot,
  DaemonEvent,
  EventEnvelope,
  PendingUserInputRequest,
  QuickChatSummary,
  SessionSummary,
  StateSnapshot,
  TurnMessageSnapshot,
  WorkspaceSummary,
} from "./daemon-protocol";
import type {
  ApprovalItem,
  AskQuestionState,
  QuickChatItem,
  TurnMessage,
  WorkspaceBucket,
  WorkspaceItem,
} from "@/types";

const BUCKET_ORDER: Record<WorkspaceBucket, number> = {
  needs_input: 0,
  failed: 1,
  running: 2,
  attention: 3,
  done: 4,
};

/** 顺序参考 soxu-core sort_workspaces_by_attention（注意力优先置顶）。 */
export function bucketRank(bucket: WorkspaceBucket): number {
  return BUCKET_ORDER[bucket] ?? 4;
}

function relativeTime(iso: string): string {
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return "";
  const diffMs = Date.now() - then;
  const min = Math.floor(diffMs / 60_000);
  if (min < 1) return "刚刚";
  if (min < 60) return `${min} 分钟前`;
  const hour = Math.floor(min / 60);
  if (hour < 24) return `${hour} 小时前`;
  return `${Math.floor(hour / 24)} 天前`;
}

export function mapWorkspace(w: WorkspaceSummary): WorkspaceItem {
  return {
    id: w.workspace_id,
    project: w.project_name,
    projectPath: w.display_path,
    branch: w.branch,
    isolation: w.isolation.kind === "worktree" ? "worktree" : "local",
    agent: w.agent_id,
    model: w.model_id,
    bucket: w.bucket,
    summary: w.summary,
    diffStat: w.diff_stat,
    label: w.label ?? undefined,
    archived: w.archived,
  };
}

export function mapQuickChat(q: QuickChatSummary): QuickChatItem {
  return {
    id: q.chat_id,
    title: q.title,
    agent: q.agent_id,
    model: q.model_id,
    bucket: q.bucket,
    updatedAt: relativeTime(q.updated_at),
    archived: q.archived,
    messages: [],
  };
}

export function mapApproval(a: ApprovalItemSnapshot): ApprovalItem {
  return {
    id: a.approval_id,
    workspaceId: sessionWorkspaceId(a),
    branch: a.branch_label,
    agent: a.agent_id,
    toolKind: a.tool_kind,
    command: a.command_or_target,
    riskNote: a.risk_note,
    highRisk: a.high_risk,
    diffPreview: a.diff_preview,
    resolution:
      a.audit?.resolution === "approve_once"
        ? "approved"
        : a.audit?.resolution === "allow_session"
          ? "session"
          : a.audit?.resolution === "reject_with_guidance"
            ? "rejected"
            : undefined,
    note: a.audit?.guidance_note ?? undefined,
  };
}

function sessionWorkspaceId(a: ApprovalItemSnapshot): string {
  return a.target.kind === "workspace" ? a.target.workspace_id : "";
}

/** Daemon 待确认提问卡 → 前端结构化提问状态（单卡展示，多题时取第一题）。 */
export function mapPendingInput(req: PendingUserInputRequest | null): AskQuestionState {
  if (!req) {
    return {
      id: "",
      prompt: "当前会话暂无待确认的结构化提问",
      options: [],
      selectedId: "",
      customNote: "",
      submitted: false,
    };
  }
  const q = req.questions[0];
  return {
    id: req.request_id,
    prompt: req.questions.length > 1 ? `${req.title}（共 ${req.questions.length} 题，先答第一题）` : (q?.prompt ?? req.title),
    options: q?.options.map((o) => ({ id: o.option_id, label: o.label, recommended: o.recommended })) ?? [],
    selectedId: "",
    customNote: "",
    submitted: false,
  };
}

/** 快照 → 全套视图初始状态。 */
export function mapSnapshot(snap: StateSnapshot): {
  workspaces: WorkspaceItem[];
  quickChats: QuickChatItem[];
  approvals: ApprovalItem[];
  askQuestion: AskQuestionState;
} {
  const workspaces = [...snap.workspaces]
    .sort((a, b) => bucketRank(a.bucket) - bucketRank(b.bucket))
    .map(mapWorkspace);
  return {
    workspaces,
    quickChats: snap.quick_chats.map(mapQuickChat),
    approvals: snap.pending_approvals.map(mapApproval),
    askQuestion: mapPendingInput(snap.pending_inputs[0] ?? null),
  };
}

export function mapTurnMessage(m: TurnMessageSnapshot): TurnMessage {
  return {
    id: m.message_id,
    role: m.role === "assistant" ? "assistant" : "user",
    author: m.author,
    text: m.text,
    badge: m.steer_badge ?? undefined,
    reasoningSteps: m.reasoning_steps.length > 0 ? m.reasoning_steps : undefined,
    reasoningSec: m.reasoning_duration_sec !== null ? `${m.reasoning_duration_sec.toFixed(1)} 秒` : undefined,
  };
}

/** 会话消息聚合：把 upsert 事件合并进会话的回合列表。 */
export function mergeTurnMessage(
  turns: TurnMessage[],
  message: TurnMessageSnapshot,
): TurnMessage[] {
  const mapped = mapTurnMessage(message);
  const idx = turns.findIndex((t) => t.id === mapped.id);
  if (idx >= 0) {
    const next = [...turns];
    next[idx] = mapped;
    return next;
  }
  return [...turns, mapped];
}

/**
 * 单个事件影响的视图切片更新器集合。
 *
 * 关键不变量：事件只产出它真正影响的切片；未受影响的列表（如 `approvals`、
 * `askQuestion`、其它工作区/快速对话）保持为原来的数组引用，绝不会被清空或替换为单项。
 */
export interface ViewUpdaters {
  workspaces?: (current: WorkspaceItem[]) => WorkspaceItem[];
  quickChats?: (current: QuickChatItem[]) => QuickChatItem[];
  approvals?: (current: ApprovalItem[]) => ApprovalItem[];
  askQuestion?: (current: AskQuestionState) => AskQuestionState;
  /** 新消息归属的会话 id（供调用方定位当前会话是否受影响）。 */
  sessionMessage?: { session_id: string; message: TurnMessage };
}

/** 可清空的完整视图状态（快照初始化后的四个切片）。 */
export interface ViewState {
  workspaces: WorkspaceItem[];
  quickChats: QuickChatItem[];
  approvals: ApprovalItem[];
  askQuestion: AskQuestionState;
}

/** 空视图（未连接或未收到快照时的初值）。 */
export function emptyViewState(): ViewState {
  return { workspaces: [], quickChats: [], approvals: [], askQuestion: mapPendingInput(null) };
}

/** 按 id 替换工作区项；保持其余项与其顺序不变（不重排、不清空）。 */
export function upsertWorkspaceItem(
  list: WorkspaceItem[],
  workspace: WorkspaceSummary,
): WorkspaceItem[] {
  const next = mapWorkspace(workspace);
  const index = list.findIndex((item) => item.id === next.id);
  if (index < 0) return [next, ...list];
  const copy = [...list];
  copy[index] = next;
  return copy;
}

/** 按 id 替换快速对话项；其余项与顺序保持不变。 */
export function upsertQuickChatItem(
  list: QuickChatItem[],
  chat: QuickChatSummary,
): QuickChatItem[] {
  const next = mapQuickChat(chat);
  const index = list.findIndex((item) => item.id === next.id);
  if (index < 0) return [next, ...list];
  const copy = [...list];
  copy[index] = next;
  return copy;
}

/** 新增/替换待审批卡；其余待审批卡保持不变。 */
export function upsertApprovalItem(
  list: ApprovalItem[],
  approval: ApprovalItemSnapshot,
): ApprovalItem[] {
  const next = mapApproval(approval);
  const index = list.findIndex((item) => item.id === next.id);
  if (index < 0) return [next, ...list];
  const copy = [...list];
  copy[index] = next;
  return copy;
}

/** 就地解析某张审批卡；无关审批卡保持不变。 */
export function resolveApprovalItem(
  list: ApprovalItem[],
  approvalId: string,
  audit: ApprovalAuditRecord,
): ApprovalItem[] {
  let changed = false;
  const next = list.map((item) => {
    if (item.id !== approvalId) return item;
    changed = true;
    return {
      ...item,
      resolution:
        audit.resolution === "approve_once"
          ? ("approved" as const)
          : audit.resolution === "allow_session"
            ? ("session" as const)
            : ("rejected" as const),
      note: audit.guidance_note ?? undefined,
    };
  });
  return changed ? next : list;
}

/** 把单条事件翻译为只需要更新的视图切片。 */
export function eventToViewUpdaters(env: EventEnvelope): ViewUpdaters {
  const payload: DaemonEvent = env.payload;
  switch (payload.event) {
    case "workspace_updated":
      return { workspaces: (current) => upsertWorkspaceItem(current, payload.data) };
    case "quick_chat_updated":
      return { quickChats: (current) => upsertQuickChatItem(current, payload.data) };
    case "approval_requested":
      return { approvals: (current) => upsertApprovalItem(current, payload.data) };
    case "approval_resolved":
      return {
        approvals: (current) => resolveApprovalItem(current, payload.data.approval_id, payload.data.audit),
      };
    case "user_input_requested":
      return { askQuestion: () => mapPendingInput(payload.data) };
    case "user_input_submitted":
      // 只把对应提问卡标记为已提交，不重建整张卡，也不影响其它视图切片
      return {
        askQuestion: (current) =>
          current.id === payload.data.request_id ? { ...current, submitted: true } : current,
      };
    case "turn_message_upserted":
      return {
        sessionMessage: {
          session_id: payload.data.session_id,
          message: mapTurnMessage(payload.data),
        },
      };
    default:
      return {};
  }
}

/** 纯函数：把单条事件应用到完整视图状态（供批量回放与单元测试使用）。 */
export function applyEventToView(view: ViewState, env: EventEnvelope): ViewState {
  const updaters = eventToViewUpdaters(env);
  const next: ViewState = { ...view };
  if (updaters.workspaces) next.workspaces = updaters.workspaces(view.workspaces);
  if (updaters.quickChats) next.quickChats = updaters.quickChats(view.quickChats);
  if (updaters.approvals) next.approvals = updaters.approvals(view.approvals);
  if (updaters.askQuestion) next.askQuestion = updaters.askQuestion(view.askQuestion);
  return next;
}

/** 会话消息聚合：把已映射的回合消息按 id upsert 进回合列表。 */
export function upsertMappedTurn(turns: TurnMessage[], message: TurnMessage): TurnMessage[] {
  const idx = turns.findIndex((t) => t.id === message.id);
  if (idx >= 0) {
    const next = [...turns];
    next[idx] = message;
    return next;
  }
  return [...turns, message];
}

// ---------- UI 模型保留上限（Issue #169；resource-lifecycle §3 P1-2 / §5 阶段 4） ----------
//
// 裁剪只发生在 UI 模型层：服务端事件仍然完整，历史回填需求由后续分页能力承担。

/** 默认条数上限（最近 500 条）。 */
export const TURN_RETENTION_MAX_TURNS = 500;
/** 默认字节预算（8 MiB）。 */
export const TURN_RETENTION_MAX_BYTES = 8 * 1024 * 1024;

/** 保留上限：条数与字节预算，两者取更严格者。 */
export interface TurnRetentionLimits {
  maxTurns: number;
  maxBytes: number;
}

/** 默认保留上限。 */
export const DEFAULT_TURN_RETENTION: TurnRetentionLimits = {
  maxTurns: TURN_RETENTION_MAX_TURNS,
  maxBytes: TURN_RETENTION_MAX_BYTES,
};

/** 保留诊断（仅调试面板与测试使用，不进协议）。 */
export interface TurnRetentionStats {
  /** 实际保留的条数。 */
  retained: number;
  /** 被丢弃的条数。 */
  dropped: number;
  /** 保留模型的估算字节数。 */
  estimatedBytes: number;
}

/** UTF-8 字节数估算（非 ASCII 一律按 3 字节保守计，宁高勿低）。 */
function utf8Bytes(value: string): number {
  let bytes = 0;
  for (const ch of value) {
    bytes += (ch.codePointAt(0) ?? 0) > 0x7f ? 3 : 1;
  }
  return bytes;
}

/** 单条回合消息的估算字节数（正文、推理步骤与工具卡一并计入）。 */
export function estimateTurnBytes(turn: TurnMessage): number {
  let bytes = 64 + utf8Bytes(turn.id) + utf8Bytes(turn.author) + utf8Bytes(turn.text);
  bytes += utf8Bytes(turn.badge ?? "");
  bytes += utf8Bytes(turn.reasoningSec ?? "");
  for (const step of turn.reasoningSteps ?? []) bytes += 8 + utf8Bytes(step);
  for (const tool of turn.tools ?? []) {
    bytes += 48 + utf8Bytes(tool.title) + utf8Bytes(tool.status);
    for (const line of tool.lines) bytes += 4 + utf8Bytes(line);
  }
  return bytes;
}

/**
 * 尾部「进行中回合组」的起始下标：最后一条 user 消息及其之后的消息都不参与裁剪。
 *
 * 参考 Padu `session_is_reapable`：释放/裁剪前必须同时满足多个守卫，
 * 单看条数或字节预算不足以构成丢弃正在推进的回合的理由。
 */
function inFlightFrom(turns: TurnMessage[]): number {
  for (let i = turns.length - 1; i >= 0; i -= 1) {
    if (turns[i].role === "user") return i;
  }
  return Math.max(0, turns.length - 1);
}

/**
 * 丢弃最旧的「已完成」回合消息，直到同时满足条数与字节预算。
 *
 * - 尾部进行中的回合组与最后一条消息永不裁剪；
 * - `askQuestion` / 待审批属于独立切片，本函数不触碰；
 * - 未触发裁剪时原样返回入参（保持引用稳定，避免无意义重渲染）。
 */
export function retainTurnMessages(
  turns: TurnMessage[],
  limits: TurnRetentionLimits = DEFAULT_TURN_RETENTION,
): { turns: TurnMessage[]; stats: TurnRetentionStats } {
  const maxTurns = Math.max(1, limits.maxTurns);
  let estimatedBytes = turns.reduce((sum, turn) => sum + estimateTurnBytes(turn), 0);
  const total = turns.length;
  if (total <= maxTurns && estimatedBytes <= limits.maxBytes) {
    return { turns, stats: { retained: total, dropped: 0, estimatedBytes } };
  }

  const pinnedFrom = inFlightFrom(turns);
  let start = 0;
  while (start < pinnedFrom && (total - start > maxTurns || estimatedBytes > limits.maxBytes)) {
    estimatedBytes -= estimateTurnBytes(turns[start]);
    start += 1;
  }
  if (start === 0) {
    return { turns, stats: { retained: total, dropped: 0, estimatedBytes } };
  }
  const kept = turns.slice(start);
  return {
    turns: kept,
    stats: { retained: kept.length, dropped: start, estimatedBytes },
  };
}

/** 事件入口：按 id upsert 后立即施加保留上限。 */
export function appendRetainedTurn(turns: TurnMessage[], message: TurnMessage): TurnMessage[] {
  return retainTurnMessages(upsertMappedTurn(turns, message)).turns;
}

/**
 * 会话模型归属键：工作区与快速对话共用同一命名空间，避免 id 相撞。
 *
 * 切换会话时调用方据此释放上一会话的回合模型（参考 t3code
 * `apps/web/src/components/chat/threadOverlayRetention.ts`：会话级 UI 状态不得越过它所属的会话存活）。
 */
export function sessionModelKey(target: { kind: string; id: string }): string {
  return `${target.kind}:${target.id}`;
}

/** 从快照里挑默认会话：优先绑定工作区、按注意力排序的第一个活跃会话。 */
export function pickDefaultSession(sessions: SessionSummary[]): SessionSummary | null {
  const active = sessions
    .filter((s) => !s.archived)
    .sort((a, b) => bucketRank(a.bucket) - bucketRank(b.bucket));
  return active[0] ?? null;
}

/** 从快照里按目标定位会话（工作区 id 或快速对话 id）。 */
export function findSessionForTarget(
  sessions: SessionSummary[],
  target: { kind: string; id: string },
): SessionSummary | null {
  return (
    sessions.find((s) => {
      if (s.archived) return false;
      if (s.target.kind === "workspace") return s.target.workspace_id === target.id && target.kind === "workspace";
      if (s.target.kind === "quick_chat") return s.target.chat_id === target.id && target.kind === "quick";
      return false;
    }) ?? null
  );
}
