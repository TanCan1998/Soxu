//! 时间线几何常量：行高、间距与卡片高度估算的单一来源。
//!
//! 全部数值来自 `design-system/soxu/pages/03-timeline-tools-and-checkpoints.md`
//! 与 `tokens.json` 编译产物；视图层禁止再手写同类数字。

/// 单行最小高度：用户消息胶囊（`padding 12px 16px` + 正文）。
pub const USER_TURN_HEIGHT_PX: f32 = 64.0;
/// Agent 回复的身份头高度（03 §1 第 2 条：紧凑身份头 22px）。
pub const ASSISTANT_HEADER_HEIGHT_PX: f32 = 22.0;
/// 工具卡折叠态单行高度（03 §2：折叠态单行展示 34px）。
pub const TOOL_CARD_FOLDED_HEIGHT_PX: f32 = 34.0;
/// 工具卡详情区最大高度（与输出滚动区一致）。
pub const TOOL_DETAIL_MAX_HEIGHT_PX: f32 = 240.0;
/// `LiveSteps` 默认折叠的单行焦点微条高度（03 §7.2：30px 紧凑脉冲条）。
pub const LIVE_STEPS_HEIGHT_PX: f32 = 30.0;
/// 检查点锚点横条高度（03 §4：高 26px 的 `#121212` 胶囊）。
pub const CHECKPOINT_ANCHOR_HEIGHT_PX: f32 = 26.0;
/// 轮次间垂直间距（03 §1：`--soxu-space-6` = 24px）。
pub const TURN_GAP_PX: f32 = 24.0;
/// 正文行高估算（估算值，仅用于虚拟窗口，不参与排版真值）。
pub const BODY_LINE_HEIGHT_PX: f32 = 20.0;
/// 展开态详情行高估算。
pub const DETAIL_LINE_HEIGHT_PX: f32 = 18.0;
/// 审批卡折叠态高度估算（头部 + 96px 详情区 + 按钮行）。
pub const APPROVAL_CARD_HEIGHT_PX: f32 = 132.0;
/// 审批卡展开态高度估算（风险横幅、命令、元信息、按钮和拒绝指引余量）。
pub const APPROVAL_CARD_EXPANDED_HEIGHT_PX: f32 = 304.0;
/// 提问卡单选项行高（03 §5：桌面 `min-height: 36px`）。
pub const ASK_OPTION_HEIGHT_PX: f32 = 36.0;
/// 工具卡类别图标方块边长（03 §7 第 1 条：`22×22px` 圆角图标方块）。
pub const TOOL_ICON_TILE_PX: f32 = 22.0;
/// 实时折叠思考窗流式脉冲条高度（03 §1 第 3 条：单行高 `30px`）。
pub const REASONING_PULSE_HEIGHT_PX: f32 = 30.0;
/// 轮次导航轨悬停预览浮窗宽度（Wave C：轮次轨左侧 `240px` 预览浮窗）。
pub const RAIL_HOVER_PREVIEW_WIDTH_PX: f32 = 240.0;
/// 轮次导航轨悬停预览浮窗高度。
pub const RAIL_HOVER_PREVIEW_HEIGHT_PX: f32 = 126.0;
/// 悬停预览浮窗与导航轨之间的间隙。
pub const RAIL_HOVER_PREVIEW_GAP_PX: f32 = 8.0;
/// 悬停预览浮窗到画布边缘的安全边距。
pub const RAIL_HOVER_PREVIEW_MARGIN_PX: f32 = 12.0;
/// 审批/提问卡消解坍缩动效时长（03 §3：`200ms`）。
pub const RESOLVE_COLLAPSE_MS: u64 = 200;

/// `gpui::list` 上下预渲高度（px）：覆盖一屏滚动内的估误差与行高抖动。
pub const LIST_OVERDRAW_PX: f32 = 240.0;

// ---- 时间线专用字号刻度 ----
// 设计页要求 10.5 / 11 / 11.5 / 12.5 四档微字号，`tokens.json` 目前只登记到整数档；
// 在此集中声明，避免渲染文件出现裸魔术 `px(...)`。

/// 微字号：卡片右侧指标读数与元信息（`10.5px`）。
pub const TEXT_MICRO_PX: f32 = 10.5;
/// 小标字号：折叠态状态标签（`11px`）。
pub const TEXT_CAPTION_PX: f32 = 11.0;
/// 标签字号：审批命令、检查点胶囊（`11.5px`）。
pub const TEXT_LABEL_PX: f32 = 11.5;
/// 正文小字号：卡片行标题（`12.5px`）。
pub const TEXT_BODY_SM_PX: f32 = 12.5;
