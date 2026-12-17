//! 权限审批卡：风险分级、默认焦点、禁用态与跨设备幂等消解（纯逻辑）。
//!
//! 设计基准：`pages/03-timeline-tools-and-checkpoints.md` §3（权限审批）、
//! §6 第 4/5 行（常规 vs 高危红线对比矩阵）。
//!
//! 不可违反的三条硬规则：
//! 1. **禁止左侧加宽色条**：审批卡与提问卡一律四边等宽 `1px` 细描边（本模块只产出
//!    描边令牌，不产出「左侧色带」任何几何）；
//! 2. **高危红线自动禁用「本会话允许」**，且默认键盘焦点停在「拒绝并指导修改」上，
//!    确认键不直接批准；
//! 3. **跨设备幂等**：桌面端与手机 PWA 共享同一 `approval_id` 状态，先到的一票生效，
//!    后续决议一律幂等忽略（防止两端重复点击冲突）。

mod ask;

#[cfg(test)]
mod tests;

pub use self::ask::{AskCard, AskOption, AskQuestion};

use crate::theme::tokens::color::dark;
use crate::theme::tokens::color::light;
use crate::theme::tokens::layout;
use crate::timeline::geometry::RESOLVE_COLLAPSE_MS;
use crate::timeline::model::{RowId, RowTone, TimelineRow, TimelineRowKind};
use crate::timeline::text;

/// 审批卡详情区最大高度（px）：`sizing.permissionDetailMaxHeight = 96`。
pub const DETAIL_MAX_HEIGHT_PX: f32 = crate::tokens::sizing::PERMISSION_DETAIL_MAX_HEIGHT_PX;

/// 触控下限（px）：44px 热区纪律。
pub const TOUCH_TARGET_MIN_PX: f32 = layout::TOUCH_TARGET_MIN_PX;

/// 审批风险等级。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalRisk {
    /// 常规写外围 / 网络 / 普通命令审批（琥珀等宽描边）。
    Routine,
    /// 命中高危破坏性红线（绯红等宽描边 + 禁用「本会话允许」）。
    DestructiveRedline,
}

impl ApprovalRisk {
    /// 卡片描边令牌（深色模式）：四边等宽 `1px`。
    pub fn dark_border_token(self) -> u32 {
        match self {
            Self::Routine => dark::SEMANTIC_WARNING_BORDER,
            Self::DestructiveRedline => dark::SEMANTIC_DANGER_BORDER,
        }
    }

    /// 卡片描边令牌（浅色模式）。
    pub fn light_border_token(self) -> u32 {
        match self {
            Self::Routine => light::SEMANTIC_WARNING_BORDER,
            Self::DestructiveRedline => light::SEMANTIC_DANGER_BORDER,
        }
    }

    /// 是否为高危红线。
    pub fn is_redline(self) -> bool {
        matches!(self, Self::DestructiveRedline)
    }

    /// 风险横幅文案（`None` 表示常规审批无横幅）。
    pub fn banner(self) -> Option<crate::i18n::LocalizedStr> {
        self.is_redline().then_some(text::REDLINE_BANNER)
    }
}

/// 审批动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalAction {
    /// 拒绝并指导修改（展开单行输入条）。
    RejectWithGuidance,
    /// 本会话允许同类只读/测试（高危红线禁用）。
    AllowSession,
    /// 允许一次（纯白主 CTA）。
    AllowOnce,
}

impl ApprovalAction {
    /// 全部动作（顺序即呈现顺序）。
    pub const ALL: [Self; 3] = [
        Self::RejectWithGuidance,
        Self::AllowSession,
        Self::AllowOnce,
    ];

    /// 按钮文案。
    pub const fn label(self) -> crate::i18n::LocalizedStr {
        match self {
            Self::RejectWithGuidance => text::APPROVAL_REJECT,
            Self::AllowSession => text::APPROVAL_ALLOW_SESSION,
            Self::AllowOnce => text::APPROVAL_ALLOW_ONCE,
        }
    }

    /// 是否为纯白主 CTA。
    pub const fn is_primary(self) -> bool {
        matches!(self, Self::AllowOnce)
    }

    /// 审计记录的通用动作描述。
    pub const fn audit_label(self) -> crate::i18n::LocalizedStr {
        match self {
            Self::AllowOnce => text::APPROVAL_AUDIT_ALLOW_ONCE,
            Self::AllowSession => text::APPROVAL_AUDIT_ALLOW_SESSION,
            Self::RejectWithGuidance => text::APPROVAL_AUDIT_REJECT,
        }
    }
}

/// 决议来源（区分本机点击与手机遥控端点击）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApprovalSource {
    /// 桌面端本机。
    Local,
    /// 已配对手机遥控端（携带设备名）。
    Remote(String),
}

impl ApprovalSource {
    /// 审计记录里的设备描述。
    pub fn device_label(&self) -> String {
        match self {
            Self::Local => text::DEVICE_LOCAL.text().to_owned(),
            Self::Remote(device) => device.clone(),
        }
    }
}

/// 一次决议的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolveOutcome {
    /// 本次决议被采纳。
    Applied,
    /// 已被其它端决议过：幂等忽略，不改变状态。
    AlreadyResolved,
    /// 该动作在当前风险等级下被禁用（高危红线的「本会话允许」）。
    Disabled,
    /// 拒绝必须附带指导意见才能生效。
    GuidanceRequired,
}

/// 已生效的决议。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolution {
    /// 采纳的动作。
    pub action: ApprovalAction,
    /// 决议来源。
    pub source: ApprovalSource,
}

/// `200ms` 消解坍缩的缓动进度（`ease_in_out`，03 §4 T4 动效矩阵）。
///
/// `elapsed_ms = 0` → `0.0`（刚消解），`>= RESOLVE_COLLAPSE_MS` → `1.0`。
/// 视图层在 `cx.reduce_motion()` 时直接取 `1.0` 首帧切换。
pub fn collapse_progress(elapsed_ms: u64) -> f32 {
    if RESOLVE_COLLAPSE_MS == 0 {
        return 1.0;
    }
    let t = (elapsed_ms.min(RESOLVE_COLLAPSE_MS) as f32) / RESOLVE_COLLAPSE_MS as f32;
    // cubic ease-in-out：与设计「200ms ease_in_out」一致。
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// 权限审批卡状态。
#[derive(Clone, Debug)]
pub struct PermissionGate {
    /// 审批 ID（桌面端与所有配对端共享同一标识）。
    pub approval_id: String,
    /// 风险等级。
    pub risk: ApprovalRisk,
    /// 工具标签（如 `Bash 命令执行`）。
    pub tool_label: String,
    /// 目标工作区分支。
    pub branch: String,
    /// 待执行命令/操作原文。
    pub command: String,
    /// 风险解释行（命中规则与影响范围）。
    pub warning: String,
    /// 已生效决议（`None` 表示待决）。
    resolved: Option<Resolution>,
    /// 「拒绝并指导」输入区是否展开。
    guidance_open: bool,
    /// 输入的指导意见。
    guidance: String,
}

impl PermissionGate {
    /// 构造待决审批卡。
    pub fn new(
        approval_id: impl Into<String>,
        risk: ApprovalRisk,
        tool_label: impl Into<String>,
        branch: impl Into<String>,
        command: impl Into<String>,
        warning: impl Into<String>,
    ) -> Self {
        Self {
            approval_id: approval_id.into(),
            risk,
            tool_label: tool_label.into(),
            branch: branch.into(),
            command: command.into(),
            warning: warning.into(),
            resolved: None,
            guidance_open: false,
            guidance: String::new(),
        }
    }

    /// 标题：`需要人工授权 · Bash 命令执行`。
    pub fn title(&self) -> String {
        text::approval_title(&self.tool_label)
    }

    /// 工作区徽标：`工作区: feat/m2-cli`。
    pub fn workspace_badge(&self) -> String {
        text::approval_workspace(&self.branch)
    }

    /// 当前可点击的动作（高危红线剔除「本会话允许」，其余保持设计顺序）。
    pub fn actions(&self) -> &'static [ApprovalAction] {
        if self.risk.is_redline() {
            &[
                ApprovalAction::RejectWithGuidance,
                ApprovalAction::AllowOnce,
            ]
        } else {
            &ApprovalAction::ALL
        }
    }

    /// 「本会话允许」是否可用（高危红线恒为 `false`）。
    pub fn session_allow_enabled(&self) -> bool {
        !self.risk.is_redline()
    }

    /// 默认键盘焦点：
    /// - 常规审批 → 「允许一次」（设计：Enter 直接确认主 CTA）；
    /// - 高危红线 → 「拒绝并指导修改」（强制人工审慎确认）。
    pub fn default_focus(&self) -> ApprovalAction {
        if self.risk.is_redline() {
            ApprovalAction::RejectWithGuidance
        } else {
            ApprovalAction::AllowOnce
        }
    }

    /// 当前焦点动作（未决时取默认焦点，已决时锁定到已采纳动作）。
    pub fn focused_action(&self) -> ApprovalAction {
        match &self.resolved {
            Some(resolution) => resolution.action,
            None => self.default_focus(),
        }
    }

    /// Enter / 确认键落到的动作。
    ///
    /// 高危红线**不得**让确认键直接产出批准：此处返回「拒绝并指导修改」，
    /// 与设计「确认键改为绯红警告按钮」一致。
    pub fn enter_action(&self) -> ApprovalAction {
        self.default_focus()
    }

    /// 卡片描边令牌（按明暗模式解析）。
    pub fn border_token(&self, is_dark: bool) -> u32 {
        if is_dark {
            self.risk.dark_border_token()
        } else {
            self.risk.light_border_token()
        }
    }

    /// 风险横幅。
    pub fn banner(&self) -> Option<crate::i18n::LocalizedStr> {
        self.risk.banner()
    }

    /// 是否已决议。
    pub fn is_resolved(&self) -> bool {
        self.resolved.is_some()
    }

    /// 已生效决议。
    pub fn resolution(&self) -> Option<&Resolution> {
        self.resolved.as_ref()
    }

    /// 「拒绝并指导」输入区是否展开。
    pub fn guidance_open(&self) -> bool {
        self.guidance_open
    }

    /// 当前指导意见。
    pub fn guidance(&self) -> &str {
        &self.guidance
    }

    /// 写入指导意见。
    pub fn set_guidance(&mut self, guidance: impl Into<String>) {
        self.guidance = guidance.into();
    }

    /// 提交一条决议。
    ///
    /// - 已决议 → [`ResolveOutcome::AlreadyResolved`]（跨设备幂等，先到先得）；
    /// - 高危红线 + 本会话允许 → [`ResolveOutcome::Disabled`]（按钮已禁用，服务端同样拒绝）；
    /// - 拒绝但指导意见为空 → [`ResolveOutcome::GuidanceRequired`] 并展开输入条；
    /// - 其余 → 采纳并冻结状态。
    pub fn resolve(&mut self, action: ApprovalAction, source: ApprovalSource) -> ResolveOutcome {
        if self.is_resolved() {
            return ResolveOutcome::AlreadyResolved;
        }
        if action == ApprovalAction::AllowSession && !self.session_allow_enabled() {
            return ResolveOutcome::Disabled;
        }
        if action == ApprovalAction::RejectWithGuidance && self.guidance.trim().is_empty() {
            self.guidance_open = true;
            return ResolveOutcome::GuidanceRequired;
        }
        self.resolved = Some(Resolution { action, source });
        self.guidance_open = false;
        ResolveOutcome::Applied
    }

    /// 决议后的单行审计记录（卡片收拢为一行，03 §3 第 3 条）。
    pub fn audit_line(&self, clock: &str) -> Option<String> {
        let resolution = self.resolved.as_ref()?;
        let device = resolution.source.device_label();
        Some(text::approval_audit(
            resolution.action.audit_label().text(),
            device.as_str(),
            clock,
        ))
    }

    /// 转为对话流行：高危红线 → 绯红，常规审批 → 琥珀；未决时默认展开。
    pub fn row(&self, id: RowId) -> TimelineRow {
        let tone = if self.risk.is_redline() {
            RowTone::Danger
        } else {
            RowTone::NeedsInput
        };
        TimelineRow::new(id, TimelineRowKind::ApprovalGate, self.title(), 0)
            .with_subtitle(self.command.clone())
            .expanded(!self.is_resolved())
            .with_tone(tone)
    }
}
