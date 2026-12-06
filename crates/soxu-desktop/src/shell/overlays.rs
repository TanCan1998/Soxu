//! 浮层只消费当前打开的域和可见 Toast；关闭时由壳层卸载其元素。
//!
//! 数据来源（#359 E2）：打开的模态按需向守护进程请求权威数据，结局经
//! [`OverlayHost::apply_result`] 回填到 [`data`] 的纯内存状态；渲染层只读状态，
//! 所有写动作经 [`Hooks`] 回到壳层，由壳层发出带上下文的 RPC。

use gpui::{
    Context, Entity, Focusable, IntoElement, ParentElement, Render, SharedString, Styled,
    WeakEntity, Window, div, prelude::*, px,
};
use soxu_protocol::{
    DaemonFeature, DaemonFeatureSet, ListCheckpointsRequest, ListNativeHistoryRequest, RpcCommand,
    RpcResultData,
};
use soxu_ui::components::{Button, ButtonVariant, Dialog, IconButton, Keycap, Sheet, SheetSide};
use soxu_ui::text_input::TextField;
use soxu_ui::{Icon, sp};

use super::chrome::ChromeActions;
use crate::modals::{ModalKind, PairingModal};
use crate::search::{self, PaletteState};
use crate::settings::{self, SettingsDialog};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{sizing, spacing, typography};
use crate::ui::requests::{PendingRequestKind, RequestContext};
use crate::ui::state::{
    Density, Toast as ToastMessage, ToastLevel, WorkbenchAction, WorkbenchState,
};

pub(super) mod commit;
pub(super) mod data;
pub(super) mod inbox;
pub(super) mod inspector;
pub(super) mod onboarding;
pub(super) mod pairing;
pub(super) mod rewind;
mod actions;
mod requests;
mod toasts;

use data::{CommitData, InboxData, InspectorData, Load, OverlayContext, RewindData};
use pairing::PairingOffer;
use toasts::ToastHost;

/// 浮层持有的真实输入控件（由壳层构造并注入）。
pub(in crate::shell) struct OverlayFields {
    /// 命令面板输入。
    pub(crate) search: Entity<TextField>,
    /// 设置搜索输入。
    pub(crate) settings: Entity<TextField>,
    /// 配对凭据输入。
    pub(crate) pairing: Entity<TextField>,
    /// 提交简述。
    pub(crate) commit_summary: Entity<TextField>,
    /// 提交范围。
    pub(crate) commit_scope: Entity<TextField>,
    /// 调度名称。
    pub(crate) schedule_name: Entity<TextField>,
    /// 调度节奏取值。
    pub(crate) schedule_value: Entity<TextField>,
    /// 调度目标 agent。
    pub(crate) schedule_agent: Entity<TextField>,
    /// 调度触发指令。
    pub(crate) schedule_prompt: Entity<TextField>,
}

/// 渲染层可用的动作通道：既有工作台动作 + 壳层 RPC 发起。
#[derive(Clone)]
pub(in crate::shell) struct Hooks {
    chrome: ChromeActions,
    shell: WeakEntity<super::WorkbenchShell>,
}

impl Hooks {
    /// 既有工作台动作总线（主题、语言、关闭浮层等）。
    pub(super) fn chrome(&self) -> &ChromeActions {
        &self.chrome
    }

    /// 把一个壳层方法包装成点击处理器。
    pub(super) fn run<F>(&self, handler: F) -> impl Fn(&mut Window, &mut gpui::App) + 'static
    where
        F: Fn(&mut super::WorkbenchShell, &mut Window, &mut Context<super::WorkbenchShell>) + 'static,
    {
        let weak = self.shell.clone();
        move |window, cx| {
            let _ = weak.update(cx, |shell, shell_cx| handler(shell, window, shell_cx));
        }
    }
}

/// 浮层请求规划所需的壳层只读输入。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) struct RequestInputs {
    /// 守护进程是否在线。
    pub(super) connected: bool,
    /// 是否协商了环境诊断能力。
    pub(super) diagnostics: bool,
    /// 是否协商了原生历史能力。
    pub(super) native_history: bool,
    /// 当前工作区。
    pub(super) workspace_id: Option<String>,
    /// 当前会话（回退需要）。
    pub(super) session_id: Option<String>,
    /// 右栏当前可见变更（`path, additions, deletions`）。
    pub(super) commit_files: Vec<(String, u32, u32)>,
}

#[derive(PartialEq, Eq)]
enum Layer {
    Search(PaletteState),
    Settings {
        dialog: SettingsDialog,
        theme: crate::theme::theme_state::ThemeMode,
        locale: String,
        density: Density,
        reduce_motion: bool,
    },
    Modal(ModalKind, Option<PairingModal>),
    Onboarding,
    InboxTriage,
}

pub(super) struct OverlayHost {
    actions: ChromeActions,
    shell: WeakEntity<super::WorkbenchShell>,
    fields: OverlayFields,
    search: Entity<TextField>,
    settings: Entity<TextField>,
    pairing_field: Entity<TextField>,
    layers: Vec<Layer>,
    toasts: Vec<ToastMessage>,
    palette: Palette,
    context: OverlayContext,
    inspector: InspectorData,
    commit: CommitData,
    rewind: RewindData,
    inbox: InboxData,
    onboarding: onboarding::OnboardingPanel,
    pairing_offer: Load<PairingOffer>,
    /// 已发出的配对请求（避免每次重绘都重复请求）。
    pairing_requested: bool,
}

impl OverlayHost {
    pub(in crate::shell) fn new(
        actions: ChromeActions,
        shell: WeakEntity<super::WorkbenchShell>,
        fields: OverlayFields,
        onboarding_store: crate::settings::onboarding_store::OnboardingStore,
        palette: Palette,
    ) -> Self {
        Self {
            actions,
            shell,
            search: fields.search.clone(),
            settings: fields.settings.clone(),
            pairing_field: fields.pairing.clone(),
            fields,
            layers: Vec::new(),
            toasts: Vec::new(),
            palette,
            context: OverlayContext::default(),
            inspector: InspectorData::default(),
            commit: CommitData::default(),
            rewind: RewindData::default(),
            inbox: InboxData::default(),
            onboarding: onboarding::OnboardingPanel::with_store(onboarding_store),
            pairing_offer: Load::Idle,
            pairing_requested: false,
        }
    }

    /// 提交域可变入口（壳层动作使用）。
    pub(in crate::shell) fn commit_mut(&mut self) -> &mut CommitData {
        &mut self.commit
    }

    /// 回退域可变入口。
    pub(in crate::shell) fn rewind_mut(&mut self) -> &mut RewindData {
        &mut self.rewind
    }

    /// 分诊域可变入口。
    pub(in crate::shell) fn inbox_mut(&mut self) -> &mut InboxData {
        &mut self.inbox
    }

    /// 引导面板可变入口。
    pub(in crate::shell) fn onboarding_mut(&mut self) -> &mut onboarding::OnboardingPanel {
        &mut self.onboarding
    }

    /// Magpie 是否接管（诊断未就绪时为 `None`）。
    pub(in crate::shell) fn magpie_managed(&self) -> Option<bool> {
        self.inspector.diagnostics.ready().map(|diagnostics| {
            matches!(
                diagnostics.mode,
                soxu_protocol::EnvironmentMode::MagpieManaged
            )
        })
    }

    /// 已安装可用的原生 CLI 标识。
    pub(in crate::shell) fn available_clis(&self) -> Vec<String> {
        self.inspector
            .diagnostics
            .ready()
            .map(|diagnostics| {
                diagnostics
                    .native_clis
                    .iter()
                    .filter(|cli| cli.installed)
                    .map(|cli| cli.agent_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 只读上下文（工作区/会话/待处理/设备）。
    pub(in crate::shell) fn context(&self) -> &OverlayContext {
        &self.context
    }

    /// 脱敏后的环境摘要（诊断未就绪时为空）。
    pub(in crate::shell) fn environment_summary(&self) -> String {
        inspector::summary(&self.inspector)
    }

    /// 调度表单控件（名称、节奏取值、目标 agent、触发指令）。
    pub(in crate::shell) fn schedule_fields(
        &self,
    ) -> (
        Entity<TextField>,
        Entity<TextField>,
        Entity<TextField>,
        Entity<TextField>,
    ) {
        (
            self.fields.schedule_name.clone(),
            self.fields.schedule_value.clone(),
            self.fields.schedule_agent.clone(),
            self.fields.schedule_prompt.clone(),
        )
    }

    fn hooks(&self) -> Hooks {
        Hooks {
            chrome: self.actions.clone(),
            shell: self.shell.clone(),
        }
    }

    pub(in crate::shell) fn sync(&mut self, state: &WorkbenchState, palette: Palette, cx: &mut Context<Self>) {
        let mut layers = Vec::new();
        if state.overlay.palette().is_open() {
            layers.push(Layer::Search(state.overlay.palette().clone()));
        }
        if state.overlay.settings().is_open() {
            layers.push(Layer::Settings {
                dialog: state.overlay.settings().clone(),
                theme: state.theme,
                locale: state.locale.clone(),
                density: state.density,
                reduce_motion: state.reduce_motion,
            });
        }
        if let Some(kind) = state.overlay.modals().kind() {
            layers.push(Layer::Modal(
                kind,
                (kind == ModalKind::Pairing).then(|| state.pairing.clone()),
            ));
        }
        self.onboarding.observe(&self.context, state.settings().preferences());
        if self.onboarding.is_visible() {
            layers.push(Layer::Onboarding);
        }
        if state.inbox_open {
            layers.push(Layer::InboxTriage);
        }
        let toasts_changed = !self.toasts.iter().eq(state.toasts.iter());
        if self.layers != layers || toasts_changed || self.palette != palette {
            self.layers = layers;
            if toasts_changed {
                self.toasts = state.toasts.iter().cloned().collect();
            }
            self.palette = palette;
            if !self.layers.is_empty() || !self.toasts.is_empty() {
                cx.notify();
            }
        }
    }

    /// 推送由快照派生的只读上下文（工作区/会话/待处理/设备/能力）。
    pub(in crate::shell) fn sync_context(&mut self, context: OverlayContext, cx: &mut Context<Self>) {
        if self.context == context {
            return;
        }
        self.context = context;
        if !self.layers.is_empty() {
            cx.notify();
        }
    }

    /// 重新打开新手引导（设置 → 快捷键与关于）。
    pub(super) fn reopen_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding.reopen();
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn displayed_palette(&self) -> Palette {
        self.palette
    }

    pub(super) fn is_visible(&self) -> bool {
        !self.layers.is_empty() || !self.toasts.is_empty()
    }

    fn open_modal(&self) -> Option<ModalKind> {
        self.layers.iter().find_map(|layer| match layer {
            Layer::Modal(kind, _) => Some(*kind),
            _ => None,
        })
    }

    /// 规划本轮应发出的请求，并把对应域置为在途。
    #[allow(clippy::collapsible_match)] // 每个模态分支语义独立，拆开更好读
    pub(in crate::shell) fn plan_requests(
        &mut self,
        inputs: &RequestInputs,
    ) -> Vec<(PendingRequestKind, RpcCommand, RequestContext)> {
        let mut plan = Vec::new();
        if !inputs.connected {
            return plan;
        }
        match self.open_modal() {
            Some(ModalKind::Inspector) => {
                if inputs.diagnostics && self.inspector.begin_diagnostics() {
                    plan.push((
                        PendingRequestKind::EnvironmentDiagnostics,
                        RpcCommand::GetEnvironmentDiagnostics,
                        RequestContext::EnvironmentDiagnostics,
                    ));
                }
                if inputs.native_history {
                    let query = self.inspector.history_query.clone();
                    if self.inspector.begin_history(query.clone()) {
                        plan.push((
                            PendingRequestKind::NativeHistory,
                            RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
                                agent_id: None,
                                limit: Some(50),
                                query: (!query.is_empty()).then(|| query.clone()),
                            }),
                            RequestContext::NativeHistory { query },
                        ));
                    }
                }
            }
            Some(ModalKind::Commit) => {
                if let Some(workspace_id) = &inputs.workspace_id {
                    let files: Vec<(String, u32, u32)> = inputs.commit_files.clone();
                    self.commit.prepare(workspace_id, files);
                }
            }
            Some(ModalKind::Rewind) => {
                if let (Some(workspace_id), Some(session_id)) =
                    (inputs.workspace_id.clone(), inputs.session_id.clone())
                {
                    self.rewind.prepare(&workspace_id, &session_id);
                    if self.rewind.checkpoints.is_idle() {
                        self.rewind.checkpoints = Load::Loading;
                        plan.push((
                            PendingRequestKind::RewindCheckpoints,
                            RpcCommand::ListCheckpoints(ListCheckpointsRequest {
                                workspace_id: workspace_id.clone(),
                                session_id: session_id.clone(),
                            }),
                            RequestContext::RewindCheckpoints {
                                workspace_id,
                                session_id,
                            },
                        ));
                    }
                }
            }
            Some(ModalKind::Pairing) => {
                if !self.pairing_requested {
                    self.pairing_requested = true;
                    plan.push((
                        PendingRequestKind::PairingOffer,
                        RpcCommand::CreatePairingOffer {
                            transport: self.context.pairing_transport,
                        },
                        RequestContext::PairingOffer {
                            transport: self.context.pairing_transport,
                        },
                    ));
                }
            }
            None => {}
        }
        plan
    }

    /// 重新申请配对载荷（用户点击「重新生成」）。
    pub(in crate::shell) fn request_pairing_offer(&mut self) -> Option<(PendingRequestKind, RpcCommand, RequestContext)> {
        let transport = self.context.pairing_transport;
        self.pairing_requested = true;
        self.pairing_offer = Load::Loading;
        Some((
            PendingRequestKind::PairingOffer,
            RpcCommand::CreatePairingOffer { transport },
            RequestContext::PairingOffer { transport },
        ))
    }

    /// 回填请求结局；返回 `true` 表示该结局已被浮层消费。
    pub(in crate::shell) fn apply_result(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        result: &RpcResultData,
        cx: &mut Context<Self>,
    ) -> bool {
        match (kind, result) {
            (
                PendingRequestKind::EnvironmentDiagnostics,
                RpcResultData::EnvironmentDiagnostics(diagnostics),
            ) => {
                self.inspector.diagnostics = Load::Ready(diagnostics.clone());
            }
            (PendingRequestKind::NativeHistory, RpcResultData::NativeHistoryListed(listed)) => {
                let expected = match context {
                    Some(RequestContext::NativeHistory { query }) => query.as_str(),
                    _ => "",
                };
                if expected != self.inspector.history_query {
                    // 陈旧响应：只保留在途态等待最新查询的结局。
                    return true;
                }
                self.inspector.history = Load::Ready(listed.entries.clone());
            }
            (PendingRequestKind::RewindCheckpoints, RpcResultData::CheckpointsListed(listed)) => {
                let expected = match context {
                    Some(RequestContext::RewindCheckpoints {
                        workspace_id,
                        session_id,
                    }) => Some((workspace_id.as_str(), session_id.as_str())),
                    _ => None,
                };
                let current = (
                    self.rewind.workspace_id.as_deref(),
                    self.rewind.session_id.as_deref(),
                );
                if expected != Some((current.0.unwrap_or_default(), current.1.unwrap_or_default())) {
                    return true;
                }
                let rows = listed
                    .checkpoints
                    .iter()
                    .map(|row| data::CheckpointRow {
                        id: row.checkpoint_id.0.clone(),
                        turn_index: row.turn_index,
                        changed_files: row.changed_files,
                        created_at: row.created_at.to_rfc3339(),
                    })
                    .collect();
                self.rewind.checkpoints = Load::Ready(rows);
            }
            (PendingRequestKind::RewindPreview, RpcResultData::RewindPreviewed(plan)) => {
                let expected = match context {
                    Some(RequestContext::RewindPreview { checkpoint_id, .. }) => {
                        Some(checkpoint_id.as_str())
                    }
                    _ => None,
                };
                if expected != self.rewind.selected.as_deref() {
                    return true;
                }
                self.rewind.preview = Load::Ready(plan.clone());
            }
            (PendingRequestKind::RewindExecute, RpcResultData::RewindExecuted(record)) => {
                self.rewind.preview = Load::Idle;
                self.rewind.acknowledged = false;
                self.rewind.error = (!record.summary.trim().is_empty()).then(|| record.summary.clone());
                self.rewind.checkpoints = Load::Idle;
            }
            (PendingRequestKind::CommitPreview, RpcResultData::StructuredCommitPreviewed(plan)) => {
                if self.commit.preview.is_loading() {
                    self.commit.preview = Load::Ready(plan.clone());
                }
            }
            (PendingRequestKind::CommitExecute, RpcResultData::StructuredCommitExecuted(record)) => {
                self.commit.preview = Load::Idle;
                self.commit.error =
                    (!record.summary.trim().is_empty()).then(|| record.summary.clone());
            }
            (PendingRequestKind::PairingOffer, RpcResultData::PairingOfferCreated { offer, code }) => {
                self.pairing_offer = Load::Ready(PairingOffer {
                    offer: offer.clone(),
                    code: code.clone(),
                });
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// 回填失败原因；返回 `true` 表示该失败已被浮层消费。
    pub(in crate::shell) fn apply_failure(
        &mut self,
        kind: PendingRequestKind,
        message: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        match kind {
            PendingRequestKind::EnvironmentDiagnostics => {
                self.inspector.diagnostics = Load::Failed(message.to_owned());
            }
            PendingRequestKind::NativeHistory => {
                self.inspector.history = Load::Failed(message.to_owned());
            }
            PendingRequestKind::RewindCheckpoints => {
                self.rewind.checkpoints = Load::Failed(message.to_owned());
            }
            PendingRequestKind::RewindPreview => {
                self.rewind.preview = Load::Failed(message.to_owned());
            }
            PendingRequestKind::RewindExecute => {
                self.rewind.error = Some(message.to_owned());
            }
            PendingRequestKind::CommitPreview => {
                self.commit.preview = Load::Failed(message.to_owned());
            }
            PendingRequestKind::CommitExecute => {
                self.commit.error = Some(message.to_owned());
            }
            PendingRequestKind::PairingOffer => {
                self.pairing_offer = Load::Failed(message.to_owned());
                self.pairing_requested = false;
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Render for OverlayHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let hooks = self.hooks();
        let palette = self.palette;
        let mut container = div().size_full();
        for layer in &self.layers {
            container = match layer {
                Layer::Search(state) => container.child(
                    Dialog::new("workbench-palette")
                        .open(true)
                        .initial_focus(self.search.read(cx).focus_handle(cx))
                        .on_dismiss(self.actions.control(WorkbenchAction::Escape))
                        .child(render_palette(
                            state,
                            &self.search,
                            &palette,
                            &self.actions,
                        )),
                ),
                Layer::Settings {
                    dialog,
                    theme,
                    locale,
                    density,
                    reduce_motion,
                } => container.child(
                    Dialog::new("workbench-settings")
                        .open(true)
                        .initial_focus(self.settings.read(cx).focus_handle(cx))
                        .on_dismiss(self.actions.control(WorkbenchAction::CloseSettings))
                        .child(settings::render_interactive(
                            dialog,
                            (*theme, locale, *density, *reduce_motion),
                            &self.settings,
                            &palette,
                            viewport,
                            &settings::SettingsHooks {
                                chrome: self.actions.clone(),
                                shell: self.shell.clone(),
                                diagnostics: self.inspector.diagnostics.ready(),
                                devices: &self.context.devices,
                            },
                        )),
                ),
                Layer::Modal(kind, pairing) => {
                    let mut dialog = Dialog::new("workbench-modal")
                        .open(true)
                        .on_dismiss(self.actions.control(WorkbenchAction::CloseModal));
                    if pairing.is_some() {
                        dialog = dialog.initial_focus(self.pairing_field.read(cx).focus_handle(cx));
                    }
                    let body = match kind {
                        ModalKind::Inspector => {
                            inspector::render(&self.inspector, &self.context, &palette, &hooks)
                        }
                        ModalKind::Pairing => pairing::render(
                            pairing.as_ref(),
                            &self.pairing_field,
                            &self.pairing_offer,
                            &self.context,
                            &palette,
                            &hooks,
                        ),
                        ModalKind::Commit => commit::render(
                            &self.commit,
                            (&self.fields.commit_summary, &self.fields.commit_scope),
                            &palette,
                            &hooks,
                            viewport,
                        ),
                        ModalKind::Rewind => {
                            rewind::render(&self.rewind, &palette, &hooks, viewport)
                        }
                    };
                    container.child(dialog.child(render_modal_frame(
                        *kind,
                        body,
                        &palette,
                        &self.actions,
                        viewport,
                    )))
                }
                Layer::Onboarding => {
                    container.child(onboarding::render(&self.onboarding, &self.context, &palette, &hooks))
                }
                Layer::InboxTriage => container.child(
                    Sheet::new("workbench-inbox-triage")
                        .open(true)
                        .side(SheetSide::Left)
                        .width(430.0)
                        .aria_label("待处理分诊")
                        .on_dismiss(self.actions.control(WorkbenchAction::ToggleInbox))
                        .pane(inbox::render(&self.inbox, &self.context, &palette, &hooks)),
                ),
            };
        }
        container.when(!self.toasts.is_empty(), |container| {
            container.child(
                ToastHost {
                    messages: &self.toasts,
                    actions: &self.actions,
                }
                .render(),
            )
        })
    }
}

/// 模态外框：定宽 + 标题 + 关闭键。正文由各域渲染。
fn render_modal_frame(
    kind: ModalKind,
    body: gpui::Div,
    palette: &Palette,
    actions: &ChromeActions,
    viewport: gpui::Size<gpui::Pixels>,
) -> gpui::Div {
    let max_height = kind
        .max_height_vh()
        .map(|vh| viewport.height * (vh / 100.0));
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_3_PX))
        .w(px(kind.width_px()))
        .max_w_full()
        .when_some(max_height, |card, height| card.max_h(height))
        .text_color(palette.text_primary)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_none()
                .child(
                    div()
                        .text_size(px(typography::TEXT_TITLE_PX))
                        .child(kind.label()),
                )
                .child(
                    IconButton::new("modal-close", Icon::X, "关闭对话框")
                        .on_click(actions.control(WorkbenchAction::CloseModal)),
                ),
        )
        .child(body)
}

fn render_palette(
    state: &PaletteState,
    field: &Entity<TextField>,
    palette: &Palette,
    actions: &ChromeActions,
) -> impl IntoElement {
    let mut results = div()
        .id("palette-results")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll();
    for section in state.results().sections() {
        results = results.child(
            div()
                .flex()
                .items_center()
                .flex_none()
                .h(px(search::SECTION_HEADER_HEIGHT_PX))
                .px(px(spacing::SPACE_4_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(section.section().header()),
        );
        for item in section.items() {
            let selected = state.active_id() == Some(item.id());
            results = results.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .min_w_0()
                    .h(px(search::row_height(item)))
                    .px(px(spacing::SPACE_4_PX))
                    .gap(px(spacing::SPACE_2_PX))
                    .overflow_hidden()
                    .when(selected, |row| row.bg(palette.interaction_selected))
                    .child(
                        Button::new(
                            SharedString::from(format!("palette:{}", item.id())),
                            item.title().to_owned(),
                        )
                        .variant(if selected {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .on_click(
                            actions
                                .control(WorkbenchAction::RunSearchAction(item.action().clone())),
                        ),
                    )
                    .children(item.subtitle().map(|text| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(palette.text_tertiary)
                            .child(text.to_owned())
                    })),
            );
        }
    }
    if state.results().is_empty() {
        results = results.child(
            div()
                .p(px(spacing::SPACE_4_PX))
                .text_color(palette.text_tertiary)
                .child("没有匹配结果"),
        );
    }
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .w(px(search::PALETTE_WIDTH_PX))
        .max_w_full()
        .max_h(px(search::PALETTE_MAX_HEIGHT_PX))
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .flex_none()
                .h(px(search::PALETTE_INPUT_HEIGHT_PX))
                .gap(px(spacing::SPACE_2_PX))
                .px(px(spacing::SPACE_4_PX))
                .border_b_1()
                .border_color(palette.border_hairline)
                .child(Icon::Search.render(sizing::ICON_MD_PX, palette.text_tertiary))
                .child({
                    let actions = actions.clone();
                    let input = field.downgrade();
                    div()
                        .flex_1()
                        .min_w_0()
                        .on_key_down(move |event, window, cx| {
                            let key = &event.keystroke;
                            if key.key != "tab"
                                || (gpui::Modifiers {
                                    shift: false,
                                    ..key.modifiers
                                })
                                .modified()
                            {
                                return;
                            }
                            let Some(input) = input.upgrade() else {
                                return;
                            };
                            let input = input.read(cx);
                            if !input.focus_handle(cx).is_focused(window) {
                                return;
                            }
                            if let Some(action) =
                                crate::ui::keyboard::palette_action(key, true, input.is_composing())
                            {
                                actions.send(action, window, cx);
                            }
                            cx.stop_propagation();
                        })
                        .child(field.clone())
                }),
        )
        .child(results)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(spacing::SPACE_4_PX))
                .p(px(spacing::SPACE_2_PX))
                .children(search::FOOTER_HINTS.map(Keycap::new)),
        )
}

/// 二级说明文案（小号弱化）。
pub(super) fn note_line(text: impl Into<SharedString>, palette: &Palette) -> gpui::Div {
    div()
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_tertiary)
        .child(text.into())
}

/// 统一样式的空态/占位提示。
pub(super) fn empty_line(text: impl Into<SharedString>, palette: &Palette) -> gpui::Div {
    div()
        .p(sp(8.0))
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(palette.text_tertiary)
        .child(text.into())
}

/// 能力位判定：环境诊断。
pub(super) fn diagnostics_supported(features: Option<&DaemonFeatureSet>) -> bool {
    features.is_some_and(|set| set.is_enabled(DaemonFeature::EnvironmentDiagnostics))
}

/// 能力位判定：原生历史。
pub(super) fn native_history_supported(features: Option<&DaemonFeatureSet>) -> bool {
    features.is_some_and(|set| set.is_enabled(DaemonFeature::NativeHistoryListing))
}


