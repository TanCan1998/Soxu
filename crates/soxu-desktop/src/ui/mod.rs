//! 工作台壳层的可测试状态层（Soxu #306）。
//!
//! 分层：
//! - [`tabs`]：会话页签模型（选中/关闭/横向滚动/空态）；
//! - [`tree`]：由 Daemon `StateSnapshot` 构造的左栏「快速对话 / 项目 → 工作区 / 已归档」树；
//! - [`overlay`]：覆盖层宿主与单一 Esc 裁决者；
//! - [`commands`]：已校验 UI 动作 → 协议 v1 写命令的唯一构造点；
//! - [`requests`]：UI → 后台请求的在途登记与结局分派；
//! - [`session_runtime`]：Daemon 快照/事件到时间线与会话运行态的纯内存投影；
//! - [`state`]：`WorkbenchState` / `WorkbenchAction` / reducer / `ActionBus`；
//! - [`status`]：状态桶 → 语义色/色档映射（只做映射，不复制组件）；
//! - [`easing`]：壳层纯数学缓动曲线（与令牌一一对应）；
//! - [`keyboard`]：真实按键/输入框事件 → [`state::WorkbenchAction`] 的唯一映射点
//!   （列表导航挂在面板层，`enter`/`escape` 留在输入框事件链）；
//! - [`views`]：壳层各区域的渲染函数（只读状态，不做 I/O）；
//! - [`window_controls`]：OS 窗口 chrome 三键（最小化 / 最大化·还原 / 关闭）与拖拽槽
//!   （Issue #316 D1–D4）。
//!
//! 铁律：本模块的纯逻辑部分（`state` / `tabs` / `tree` / `overlay` / `requests` / `status` /
//! `easing`）**不依赖 GPU 上下文**，可在无窗口环境完整单测；输入与组件原语一律来自
//! `soxu_ui`，本目录不再保留第二套。

pub mod commands;
pub mod easing;
pub(crate) mod input_refresh;
pub mod interrupt;
pub mod keyboard;
pub mod overlay;
pub mod requests;
pub mod session_runtime;
pub mod state;
pub mod status;
pub(crate) mod tab_strip;
pub mod tabs;
pub mod tree;
pub mod views;
pub mod window_controls;

pub use interrupt::{INTERRUPT_IDLE_TIMEOUT_MS, InterruptCoordinator, InterruptRequest};
pub use overlay::{EscOutcome, FocusReturn, OverlayHost, OverlayKind, OverlayOpen};
pub use requests::{PendingRequestKind, RequestContext, RequestResolution, RequestTracker};
pub use session_runtime::SessionRuntime;
pub use state::{
    ActionBus, Density, Effect, PanelId, Toast, ToastLevel, ToastQueue, WorkbenchAction,
    WorkbenchState,
};
pub use tabs::{SessionTab, SessionTabs, TabStatus};
pub use tree::{SidebarRow, SidebarRowKind, SidebarTree, TreeStatus};
pub use window_controls::{
    ButtonVisual, ChromePlatform, PointerState, WindowButton, WindowButtonAvailability,
    WindowChromePlan, WindowControls, WindowGlyph, current_platform, glyph_for, visual_for,
};
