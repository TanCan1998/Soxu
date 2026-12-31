//! M5-D 三态悬浮输入舱（Composer）视图模型与落图。
//!
//! 规范来源（唯一语义来源 `design-system/soxu/**`）：
//! - `pages/02-composer-and-handoff.md`：三态输入舱几何、一体化 `Agent · 模型 · 思考`
//!   选择器、常驻权限按钮、`@` 移交、挂耳 `MultiQueueBar`、三色 `ProgressRing` 与
//!   `SessionStatsPopover`、`lost-controls` 回退微提示、`@`/`/`/`#` 补全与 `SaveDraft`；
//! - `MASTER.md` §2 表面海拔、§3.2 圆角与阅读行宽、§3.3 图标纪律、§4.1 渲染零阻塞。
//!
//! 架构分层（Issue #357 拆解，单文件 ≤ 500 行）：
//! - [`state`]：输入舱纯视图模型（权限/移交/芯片/遥测/变更/回合态）；
//! - [`draft`]：`250ms` 防抖与单调 `generation` 的草稿落盘状态机；
//! - [`picker`]：一体化代理/模型/思考选择器的能力协商与 `lost-controls` 提示；
//! - [`queue`]：挂耳队列条的动作集合、标题与预览裁剪；
//! - [`autocomplete`]：`@` / `/` / `#` 补全的纯内存模型；
//! - [`stats`]：三色圆环、11 项遥测与 `SessionStatsPopover` 呈现；
//! - [`view`]：可交互 GPUI 实体（编辑器订阅、按键裁决、浮层与渲染）。
//!
//! 渲染线程只读内存快照：不读文件系统、不查 SQLite、不起子进程。

pub mod autocomplete;
pub mod changes;
pub mod chips;
pub mod draft;
pub mod handoff;
pub mod keys;
pub mod metrics;
pub mod permission;
pub mod picker;
pub mod queue;
pub mod state;
pub mod stats;
pub mod text;
pub mod view;

use gpui::Hsla;
use soxu_protocol::{ContextUsageBand, PermissionTone};

use crate::theme::gpui_colors::Palette;

pub use autocomplete::{
    Autocomplete, AutocompleteIndex, AutocompleteKind, AutocompleteTarget, SymbolSearchState,
    compute, compute_with_index, hash_query,
};
pub use changes::{ActionSink, ChangeSummary, ComposerAction};
pub use chips::AUTOCOMPLETE_MAX_ROWS;
pub use chips::{
    ChipSet, PlusMenuAction, PlusMenuSection, PlusUnavailableReason, SlashCommand, SlashKind,
    code_chip, filter_slash_commands,
};
pub use draft::{DRAFT_DEBOUNCE, DRAFT_DEBOUNCE_MS, DraftDebounce};
pub use handoff::{HandoffScopeToggle, HandoffState};
pub use keys::{
    ComposerKey, KeyOutcome, KeyStroke, SubmitIntent, resolve as resolve_key,
    resolve_with_behavior as resolve_key_with_behavior,
};
pub use metrics::{CANVAS_GUTTER_PX, ComposerGeometry, SYNC_CONTENT_MAX_WIDTH_PX};
pub use permission::{
    CycleDirection, PERMISSION_CATALOG, PermissionMeta, PermissionSelection, PermissionState,
};
pub use picker::{LostControlsHint, brand_for, reconcile};
pub use queue::{QUEUE_INSET_PX, QueueAction, QueueActionKind};
pub use state::ComposerState;
pub use stats::{
    EMPTY_TELEMETRY_LABEL, FooterReadout, RING_RADIUS_PX, RING_STROKE_PX, TelemetryGroup,
    TelemetryRow, TelemetryView, UsageRing, progress_ring, ring_arc, telemetry_view,
};
pub use text::{placeholder, placeholder_quick};
pub use view::{ComposerEvent, ComposerView, init_autocomplete_keys};

/// 非令牌像素几何：集中登记输入舱局部尺寸，避免渲染层出现魔术 `px(N)`。
///
/// 只放「令牌源尚未登记、但设计规范已明列」的组件内部尺寸；能取到
/// `tokens::spacing/radius/sizing/layout` 的一律取令牌。
pub mod spec {
    /// 主操控行与队列控制钮的可点高度。
    pub const CONTROL_HEIGHT_PX: f32 = 28.0;
    /// 主操控行图标尺寸（`16px`）。
    pub const CONTROL_ICON_PX: f32 = 16.0;
    /// 胶囊内联图标尺寸（`14px`）。
    pub const INLINE_ICON_PX: f32 = 14.0;
    /// 发送/停止圆钮直径。
    pub const SEND_SIZE_PX: f32 = 28.0;
    /// 投递模式分段项宽度。
    pub const MODE_ITEM_WIDTH_PX: f32 = 24.0;
    /// 投递模式分段项高度。
    pub const MODE_ITEM_HEIGHT_PX: f32 = 22.0;
    /// 上下文芯片高度（`pages/02` §5.1）。
    pub const CHIP_HEIGHT_PX: f32 = 26.0;
    /// 芯片移除键热区。
    pub const CHIP_REMOVE_PX: f32 = 16.0;
    /// 多行编辑区最小高度。
    pub const EDITOR_MIN_HEIGHT_PX: f32 = 44.0;
    /// 多行编辑区最大高度（自动增高上限）。
    pub const EDITOR_MAX_HEIGHT_PX: f32 = 220.0;
    /// 浮层内单行高度（菜单/补全/选项）。
    pub const MENU_ROW_HEIGHT_PX: f32 = 30.0;
    /// 补全浮层单行高度（`pages/02` §4 的 `34px` 行高）。
    pub const AUTOCOMPLETE_ROW_HEIGHT_PX: f32 = 34.0;
    /// 浮层最大可见高度。
    pub const MENU_MAX_HEIGHT_PX: f32 = 300.0;
    /// 选择器浮层宽度（`pages/02` §4 的 `320px`）。
    pub const POPOVER_WIDTH_PX: f32 = 320.0;
    /// 选择器浮层估算高度（用于四边翻转）。
    pub const POPOVER_HEIGHT_PX: f32 = 420.0;
    /// 浮层与输入舱之间间距（`pages/02` §4 的 `8px`）。
    pub const POPOVER_GAP_PX: f32 = 8.0;
    /// `lost-controls` 与离线微条高度。
    pub const HINT_HEIGHT_PX: f32 = 24.0;
    /// 微条/浮层表面圆角外的内容内缩。
    pub const INSET_PX: f32 = 12.0;
}

/// 携带 alpha 的颜色副本（用于柔和底色，避免新增令牌）。
pub(crate) fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla { a: alpha, ..color }
}

/// 完全透明背景（GPUI 无 `transparent` 常量，统一在此构造）。
///
/// **兼容性红线**：并行分支仍引用该函数，禁止删除或改签名。
pub(crate) fn hsla_transparent() -> Hsla {
    Hsla {
        h: 0.0,
        s: 0.0,
        l: 0.0,
        a: 0.0,
    }
}

/// 权限档位语义色调 → GPUI 颜色。
pub(crate) fn tone_color(tone: PermissionTone, palette: &Palette) -> Hsla {
    match tone {
        PermissionTone::Neutral => palette.text_secondary,
        PermissionTone::Accent => palette.semantic_accent,
        PermissionTone::Warning => palette.semantic_warning,
        PermissionTone::Danger => palette.semantic_danger,
    }
}

/// 三色圆环档位 → GPUI 颜色（绿 / 琥珀 / 绯红）。
pub(crate) fn band_color(band: ContextUsageBand, palette: &Palette) -> Hsla {
    match band {
        ContextUsageBand::SafeGreen => palette.semantic_success,
        ContextUsageBand::WarningAmber => palette.semantic_warning,
        ContextUsageBand::DangerRed => palette.semantic_danger,
    }
}

#[cfg(test)]
mod tests;
