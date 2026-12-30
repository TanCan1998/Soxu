//! 工作台壳层状态与 reducer（Soxu #306）。
//!
//! 分层与不变量：
//! - [`WorkbenchState`] 只保存内存快照：面板显隐/宽度、树展开集合、页签、主题、密度、
//!   减弱动效、当前覆盖层、Toast 队列。**不保存** `StateSnapshot` 本体，避免每帧深拷贝；
//! - [`WorkbenchAction`] 是壳层全部动作的封闭枚举，鼠标与键盘最终都归一到这里；
//! - [`ActionBus::dispatch`] 是唯一的迁移入口：`action + 上下文 → 状态迁移 + 副作用`，
//!   纯逻辑、无 I/O、无时钟读取（`now_ms` 由调用方注入），因此可完整单测；
//! - 副作用 [`Effect`] 显式返回给壳层执行（发请求、还焦、同步全局主题），reducer 自己
//!   绝不直接触碰 `DaemonConnection` 或 `Window`。
//!
//! 「不得静默无反应」的实现方式：任何尚未开放的入口都必须产出
//! [`ToastLevel::Warning`] / [`ToastLevel::Danger`] 且带 `remediation` 文案的 Toast。

use std::collections::{BTreeSet, VecDeque};

use soxu_protocol::{DensityMode, RpcCommand, StateSnapshot};

use crate::modals::ModalKind;
use crate::right_panel::{
    DiffLoadState, FilterFocus, ParsedDiff, PatchState, PtyState, RightPanelState, RightPanelTab,
    ScriptsLoadState, StartDecision,
};
use crate::search::{SearchAction, SearchCatalog, SearchSection};
use crate::settings::{SettingsDialog, SettingsSection};
use crate::theme::theme_state::ThemeMode;
use crate::tokens::{layout, sizing};

use crate::ui::overlay::{EscOutcome, FocusReturn, OverlayHost, OverlayKind, OverlayOpen};
use crate::ui::requests::{PendingRequestKind, RequestContext};
use crate::ui::tabs::{SessionTab, SessionTabs};

mod actions;
mod bus;
mod close_warning;
mod dispatch;
mod helpers;
mod inspector;
mod model;
mod navigation;
mod overlays;
mod panels;
mod preferences;
mod registry;
mod toast;
mod workspace;

pub use actions::{ActionContext, Effect, FocusTarget, WorkbenchAction};
pub use bus::ActionBus;
pub use helpers::theme_label;
use helpers::{focus_effect, now_dt, theme_mode_to_protocol};
pub use model::WorkbenchState;
pub use panels::{Density, PanelId, PanelState};
pub(crate) use registry::forget_workspace_reason;
use registry::workspace_registry_available;
pub use toast::{Toast, ToastLevel, ToastQueue};

mod inspector_data;
#[cfg(test)]
mod tests;
