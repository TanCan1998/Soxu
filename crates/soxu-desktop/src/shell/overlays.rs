//! 浮层只消费当前打开的域和可见 Toast；关闭时由壳层卸载其元素。
//!
//! 数据来源（#359 E2）：打开的模态按需向守护进程请求权威数据，结局经
//! [`OverlayHost::apply_result`] 回填到 [`data`] 的纯内存状态；渲染层只读状态，
//! 所有写动作经 [`Hooks`] 回到壳层，由壳层发出带上下文的 RPC。

use gpui::{Context, Entity, ParentElement, SharedString, Styled, WeakEntity, Window, div, px};
use soxu_protocol::{DaemonFeature, DaemonFeatureSet};
use soxu_ui::sp;
use soxu_ui::{text_editor::TextEditorState, text_input::TextField};

use super::chrome::ChromeActions;
use crate::modals::{ModalKind, PairingModal};
use crate::search::PaletteState;
use crate::settings::{self, SettingsDialog};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{spacing, typography};
use crate::ui::state::{
    Density, Toast as ToastMessage, ToastLevel, WorkbenchAction, WorkbenchState,
};

mod actions;
pub(super) mod commit;
pub(super) mod data;
pub(super) mod inbox;
pub(super) mod inspector;
mod inspector_env;
pub(crate) mod inspector_summary;
pub(super) mod onboarding;
mod onboarding_actions;
pub(super) mod pairing;
mod pairing_lifecycle;
mod render;
mod requests;
mod results;
pub(super) mod rewind;
mod schedules_board;
mod toasts;

use data::{CommitData, InboxData, InspectorData, OverlayContext, RewindData};
use pairing::PairingOffer;
pub(in crate::shell) use results::GitExecuteOutcome;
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
    /// 提交正文。
    pub(crate) commit_body: Entity<TextEditorState>,
    /// 回退引用的安全快照。
    pub(crate) rewind_safety: Entity<TextField>,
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
        F: Fn(&mut super::WorkbenchShell, &mut Window, &mut Context<super::WorkbenchShell>)
            + 'static,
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
    /// 已核对工作区归属的活动会话（回退需要）。
    pub(super) rewind_target: Option<(String, String)>,
    /// 右栏已取得的变更清单与行统计。
    pub(super) commit_files: Vec<crate::modals::CommitFile>,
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
    leaving: Vec<Layer>,
    exit_task: Option<gpui::Task<()>>,
    toasts: Vec<ToastMessage>,
    palette: Palette,
    context: OverlayContext,
    inspector: InspectorData,
    commit: CommitData,
    rewind: RewindData,
    inbox: InboxData,
    onboarding: onboarding::OnboardingPanel,
    pairing: data::PairingData,
    /// 配对倒计时定时器：关闭或失效即丢弃。
    pairing_countdown: Option<gpui::Task<()>>,
    /// 焦点范围用于把 Tab 循环限制在引导内部。
    onboarding_focus: gpui::FocusHandle,
    onboarding_return_focus: Option<gpui::FocusHandle>,
    _input_observers: Vec<gpui::Subscription>,
}

#[cfg(test)]
std::thread_local! {
    static TEST_FIRST_RUN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
struct FirstRunFixture(bool, std::marker::PhantomData<std::rc::Rc<()>>);

#[cfg(test)]
impl FirstRunFixture {
    fn enable() -> Self {
        Self(TEST_FIRST_RUN.replace(true), std::marker::PhantomData)
    }
}

#[cfg(test)]
impl Drop for FirstRunFixture {
    fn drop(&mut self) {
        TEST_FIRST_RUN.set(self.0);
    }
}

impl OverlayHost {
    pub(in crate::shell) fn new(
        actions: ChromeActions,
        shell: WeakEntity<super::WorkbenchShell>,
        fields: OverlayFields,
        onboarding_store: crate::settings::onboarding_store::OnboardingStore,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(test)]
        let onboarding_store = {
            let mut store = onboarding_store;
            if !TEST_FIRST_RUN.get() {
                // 普通窗口夹具从引导已完成的状态开始。
                store = crate::settings::onboarding_store::OnboardingStore::in_memory();
                let _ = store.mark_completed();
            }
            store
        };
        let input_observers = vec![
            cx.observe(&fields.commit_summary, |host, _, cx| {
                host.sync_commit_fields(cx)
            }),
            cx.observe(&fields.commit_scope, |host, _, cx| {
                host.sync_commit_fields(cx)
            }),
            cx.observe(&fields.commit_body, |host, _, cx| {
                host.sync_commit_fields(cx)
            }),
            cx.observe(&fields.rewind_safety, |host, _, cx| {
                let safety_id = host.fields.rewind_safety.read(cx).text().trim();
                if host.rewind.set_safety_id(safety_id) {
                    cx.notify();
                }
            }),
        ];
        Self {
            actions,
            shell,
            search: fields.search.clone(),
            settings: fields.settings.clone(),
            pairing_field: fields.pairing.clone(),
            fields,
            layers: Vec::new(),
            leaving: Vec::new(),
            exit_task: None,
            toasts: Vec::new(),
            palette,
            context: OverlayContext::default(),
            inspector: InspectorData::default(),
            commit: CommitData::default(),
            rewind: RewindData::default(),
            inbox: InboxData::default(),
            onboarding: onboarding::OnboardingPanel::with_store(onboarding_store),
            pairing: data::PairingData::default(),
            pairing_countdown: None,
            onboarding_focus: cx.focus_handle(),
            onboarding_return_focus: None,
            _input_observers: input_observers,
        }
    }

    fn sync_commit_fields(&mut self, cx: &mut Context<Self>) {
        if self.commit.sync_text(
            self.fields.commit_summary.read(cx).text(),
            self.fields.commit_scope.read(cx).text(),
            self.fields.commit_body.read(cx).value(),
        ) {
            cx.notify();
        }
    }

    /// 诊断域可变入口。
    pub(in crate::shell) fn inspector_mut(&mut self) -> &mut InspectorData {
        &mut self.inspector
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

    /// 配对域可变入口（在途吊销门控）。
    pub(in crate::shell) fn pairing_mut(&mut self) -> &mut data::PairingData {
        &mut self.pairing
    }

    /// 引导面板可变入口。
    pub(in crate::shell) fn onboarding_mut(&mut self) -> &mut onboarding::OnboardingPanel {
        &mut self.onboarding
    }

    pub(in crate::shell) fn onboarding_visible(&self) -> bool {
        self.onboarding.is_visible()
    }

    pub(in crate::shell) fn onboarding_focus(&self) -> &gpui::FocusHandle {
        &self.onboarding_focus
    }

    /// 新握手快照应用前先撤销上一连接的诊断结果。
    pub(in crate::shell) fn begin_connection(&mut self, cx: &mut Context<Self>) {
        self.inspector.connection_generation = self.inspector.connection_generation.wrapping_add(1);
        self.commit.execution = None;
        self.rewind.execution = None;
        self.commit.invalidate();
        self.rewind.invalidate();
        self.rewind.checkpoints = data::Load::Idle;
        self.rewind.target_generation = self.rewind.target_generation.wrapping_add(1);
        self.inspector.diagnostics = data::Load::Idle;
        self.inspector.last_diagnostics_completed = None;
        self.inspector.history_action = None;
        self.inspector.history_action_error = None;
        self.inspector.history_action_error_source = None;
        self.pairing.reset_offer();
        cx.notify();
    }

    /// 当前握手代次：写操作与只读浮层请求共用同一单调守卫。
    pub(in crate::shell) fn connection_generation(&self) -> u64 {
        self.inspector.connection_generation
    }

    pub(in crate::shell) fn current_diagnostics(
        &self,
        context: Option<&crate::ui::requests::RequestContext>,
    ) -> bool {
        matches!(context, Some(crate::ui::requests::RequestContext::EnvironmentDiagnostics { generation, .. })
            if *generation == self.inspector.connection_generation)
    }

    /// Magpie 是否接管（诊断未就绪时为 `None`）。
    pub(in crate::shell) fn magpie_managed(&self) -> Option<bool> {
        self.inspector
            .diagnostics
            .ready()
            .and_then(|diagnostics| match diagnostics.mode {
                soxu_protocol::EnvironmentMode::MagpieManaged => Some(true),
                soxu_protocol::EnvironmentMode::StandaloneNative => Some(false),
                soxu_protocol::EnvironmentMode::Unknown => None,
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
    pub(in crate::shell) fn environment_summary(&self, redact_home: bool) -> String {
        inspector_summary::summary(&self.inspector, redact_home)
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

    pub(in crate::shell) fn sync(
        &mut self,
        state: &WorkbenchState,
        palette: Palette,
        cx: &mut Context<Self>,
    ) {
        if self
            .commit
            .sync_emoji_prefix(state.settings().preferences().commit_emoji_prefix)
        {
            cx.notify();
        }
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
        let modal = state.overlay.modals().kind();
        match self.open_modal().filter(|old| Some(*old) != modal) {
            Some(ModalKind::Commit) => self.commit.invalidate(),
            Some(ModalKind::Rewind) => {
                self.rewind.set_target(None);
            }
            _ => {}
        }
        if let Some(kind) = modal {
            layers.push(Layer::Modal(
                kind,
                (kind == ModalKind::Pairing).then(|| state.pairing.clone()),
            ));
        }
        self.onboarding
            .observe(&self.context, state.settings().preferences());
        if self.onboarding_visible() {
            layers.clear();
            layers.push(Layer::Onboarding);
        } else if state.inbox_open {
            layers.push(Layer::InboxTriage);
        }
        let toasts_changed = !self.toasts.iter().eq(state.toasts.iter());
        if self.layers != layers
            || toasts_changed
            || self.palette != palette
            || (cx.reduce_motion() && self.is_leaving())
        {
            if !layers.is_empty() || cx.reduce_motion() || state.reduce_motion {
                // 重新打开或切层时取消旧的卸载回调，不能清掉新层。
                self.exit_task = None;
                self.leaving.clear();
            } else if !self.layers.is_empty() {
                self.leaving = std::mem::take(&mut self.layers);
                self.leaving
                    .retain(|layer| !matches!(layer, Layer::Onboarding));
                if !self.leaving.is_empty() {
                    self.exit_task = Some(cx.spawn(async move |host, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(
                                crate::tokens::motion::EXIT_DURATION_MS,
                            ))
                            .await;
                        let _ = host.update(cx, |host, cx| {
                            host.leaving.clear();
                            cx.notify();
                            let _ = host.shell.update(cx, |_, cx| cx.notify());
                        });
                    }));
                }
            }
            self.layers = layers;
            if toasts_changed {
                self.toasts = state.toasts.iter().cloned().collect();
            }
            self.palette = palette;
            cx.notify();
        }
        self.tick_pairing_countdown(cx);
    }

    /// 推送由快照派生的只读上下文（工作区/会话/待处理/设备/能力）。
    /// 语言切换后就地重渲染浮层已存储的错误与提示文案（保留层、表单与焦点）。
    pub(in crate::shell) fn relocalize(&mut self, cx: &mut Context<Self>) {
        if let (Some(source), Some(error)) = (&self.commit.error_source, &mut self.commit.error) {
            *error = source.render();
        }
        self.commit.preview.relocalize();
        if let (Some(source), Some(error)) = (&self.rewind.error_source, &mut self.rewind.error) {
            *error = source.render();
        }
        self.rewind.checkpoints.relocalize();
        self.rewind.preview.relocalize();
        self.inspector.diagnostics.relocalize();
        self.inspector.history.relocalize();
        if let (Some(source), Some(error)) = (
            &self.inspector.history_action_error_source,
            &mut self.inspector.history_action_error,
        ) {
            *error = source.render();
        }
        self.pairing.offer.relocalize();
        self.onboarding.relocalize();
        for layer in &mut self.layers {
            if let Layer::Modal(_, Some(pairing)) = layer {
                pairing.relocalize();
            }
        }
        cx.notify();
    }

    pub(in crate::shell) fn sync_context(
        &mut self,
        context: OverlayContext,
        cx: &mut Context<Self>,
    ) {
        if self.context == context {
            return;
        }
        if self.context.connected && !context.connected {
            self.pairing.reset_offer();
            self.commit.invalidate();
            self.rewind.invalidate();
        } else if context.connected && self.context.pairing_transport != context.pairing_transport {
            self.pairing.select_transport(context.pairing_transport);
        }
        self.context = context;
        if !self.layers.is_empty() {
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(in crate::shell) fn displayed_diagnostics_error(&self) -> Option<&str> {
        self.inspector.diagnostics.error()
    }

    #[cfg(test)]
    pub(in crate::shell) fn displayed_toasts(&self) -> &[ToastMessage] {
        &self.toasts
    }

    #[cfg(test)]
    pub(super) fn displayed_palette(&self) -> Palette {
        self.palette
    }

    pub(super) fn is_leaving(&self) -> bool {
        !self.leaving.is_empty()
    }

    /// 是否需要挂载整窗 deferred 浮层宿主。
    ///
    /// Toast 由主画布直接渲染并借 `deferred(TOAST)` 绘制在最上层，不依赖本宿主；
    /// 因此仅剩 Toast 时不得挂载全窗空浮层层。
    pub(super) fn is_visible(&self) -> bool {
        self.is_leaving() || !self.layers.is_empty()
    }

    fn open_modal(&self) -> Option<ModalKind> {
        self.layers.iter().find_map(|layer| match layer {
            Layer::Modal(kind, _) => Some(*kind),
            _ => None,
        })
    }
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

#[cfg(test)]
mod diagnostics_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod phase2b_tests;
#[cfg(test)]
mod phase_b_tests;
