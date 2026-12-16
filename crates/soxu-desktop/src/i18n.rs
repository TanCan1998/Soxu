//! 最小可扩展 i18n 骨架：强类型 `MsgKey` + 语言注册表，中文（zh-CN）默认。
//!
//! 设计约束（任务书 #124 / `pages/07-settings-fonts-and-motion.md` §2.2 分区 1）：
//! - **不引入 i18n 框架依赖**：静态表 + 运行时注册足够 M4 骨架使用；
//! - **三语同源**：`zh-CN` / `zh-TW` / `en-US` 由
//!   `design-system/soxu/i18n/*.json` 经 `node scripts/sync-i18n.mjs --write` 编译为
//!   [`generated`] 子模块，禁止手工编辑生成文件；
//! - **可扩展**：新 locale 通过 [`I18n::register_locale`] 热注册（对齐偏好 Schema 的
//!   `registerLocalePack` 语义），key 缺失时逐级回落 zh-CN；
//! - 默认语言 `zh-CN`（偏好 Schema `locale` 默认值）。
//!
//! 后续接 `preferences.json` 持久化时，仅需把 [`LOCALE_DEFAULT`] 换成用户偏好读取。

#[path = "i18n_generated.rs"]
mod generated;

pub use generated::MsgKey;

use std::collections::HashMap;

use gpui::SharedString;

/// 默认语言（中文）。
pub const LOCALE_DEFAULT: &str = "zh-CN";

/// 尚未进入 i18n 真相源的壳层短语（Wave B 临时收口）。
///
/// 全部用户可见文案集中在本文件；渲染文件只引用常量，不写裸字符串，
/// 等到 i18n 表解冻后这些常量可直接迁入 `design-system/soxu/i18n/*.json`。
pub mod text {
    /// 归档状态更新被离线阻断。
    pub const ARCHIVE_OFFLINE: &str = "无法更新归档状态";
    /// 移除工作区被离线阻断。
    pub const FORGET_OFFLINE: &str = "无法移除工作区";
    /// 子代理独立被离线阻断。
    pub const DETACH_OFFLINE: &str = "无法独立子代理";
    /// 离线统一修复建议。
    pub const OFFLINE_HINT: &str = "守护进程未连接：恢复连接后重试，本次未产生任何改动";
    /// 会话已不在快照。
    pub const SESSION_MISSING: &str = "该会话已不在当前快照中";
    /// 会话缺失时的修复建议。
    pub const SESSION_MISSING_HINT: &str = "刷新工作台状态后再试；本次未发送任何请求";
    /// 子代理轨道标题。
    pub const SUBAGENT_RAIL: &str = "子代理轨";
    /// 子代理独立成页签。
    pub const DETACH_LABEL: &str = "独立成页签";
    /// 新建快速对话（页签条固定 `+` 按钮）。
    pub const NEW_QUICK_CHAT: &str = "新建快速对话";
    /// 本地历史导入空态（Wave E 接入真实数据前的显式空列表）。
    pub const IMPORT_EMPTY: &str = "尚未发现可导入的本地历史；连接守护进程后在此列出可导入项";
    /// 偏好已保存。
    pub const PREF_SAVED: &str = "偏好已保存";
    /// 归档状态已更新。
    pub const ARCHIVE_UPDATED: &str = "归档状态已更新";
    /// 工作区已移除。
    pub const FORGET_DONE: &str = "工作区已移除";
    /// 子代理已独立成页签。
    pub const DETACH_DONE: &str = "子代理已独立成页签";
    /// 保存偏好失败。
    pub const PREF_SAVE_FAILED: &str = "保存偏好失败";
    /// 更新归档状态失败。
    pub const ARCHIVE_FAILED: &str = "更新归档状态失败";
    /// 移除工作区失败。
    pub const FORGET_FAILED: &str = "移除工作区失败";
    /// 独立子代理失败。
    pub const DETACH_FAILED: &str = "独立子代理失败";

    /// 工作台提示与错误文案。
    pub(crate) mod shell {
        pub(crate) const INBOX_LABEL: &str = "收件箱";
        pub(crate) const SCHEDULES_UNAVAILABLE: &str = "当前守护进程未开启调度能力";
        pub(crate) const SCHEDULES_LOADED: &str = "调度列表已加载";
        pub(crate) const SCHEDULES_LOAD_FAILED: &str = "加载调度列表失败";
        pub(crate) fn first_message_expired() -> String {
            "快速对话已创建，但未在预期时间内拿到会话，首条消息未发送".to_owned()
        }

        pub(crate) const FIRST_MESSAGE_EXPIRED_HINT: &str =
            "已自动归档这个空对话；草稿已保留，可重试或从左侧快速对话中继续";

        pub(crate) const DISMISS_TOAST: &str = "关闭提示";
        pub(crate) const PREF_PERSIST_FAILED: &str = "偏好未保存到本机";
        pub(crate) const PREF_PERSIST_FAILED_HINT: &str =
            "检查应用数据目录权限与磁盘空间后重试；本次修改仅在当前会话生效";
        pub(crate) const SIDEBAR_TITLE: &str = "快速对话与项目树";
        pub(crate) const SIDEBAR_OPEN_WORKSPACE: &str = "打开工作区…";
        pub(crate) const IMPORT_HISTORY: &str = "导入本地历史";
        pub(crate) const ARCHIVE_LABEL: &str = "归档";
        pub(crate) const REFRESH: &str = "刷新";
        pub(crate) const RECONNECT: &str = "重试连接";

        pub(crate) fn status_counts(counts: crate::daemon::SnapshotCounts) -> String {
            format!(
                "项目 {} / 工作区 {} / 会话 {} / 待审批 {}",
                counts.projects, counts.workspaces, counts.sessions, counts.pending_approvals
            )
        }

        pub(crate) fn event_sequence(seq: u64) -> String {
            format!("事件 {seq}")
        }

        pub(crate) fn pending_requests(count: usize) -> String {
            format!("在途请求 {count}")
        }

        pub(crate) const STOP_WAITING: &str = "正在等待当前回合退出，不重复发送停止请求";
        pub(crate) const DIFF_DRAWER_ONLY: &str = "当前窄视口不并排右栏";
        pub(crate) const DIFF_DRAWER_HINT: &str = "已切到变更对比页签。打开右侧抽屉即可查看变更";
        pub(crate) const APPROVAL_ALREADY_HANDLED: &str =
            "该审批已被其它端处理，当前状态已保留先到结果";
        pub(crate) const QUESTION_ALREADY_HANDLED: &str = "该结构化提问已被处理；未重复提交答案";
        pub(crate) const QUESTION_ANSWER_REQUIRED: &str = "每道题至少选择一个选项或填写自定义补充";
        pub(crate) fn checkpoint_rewind(checkpoint_id: impl std::fmt::Display) -> String {
            format!("打开检查点 {checkpoint_id} 的回退预览")
        }
        pub(crate) const REWIND_PREVIEW_ONLY: &str =
            "仅预览，不执行任何写操作；执行能力仍受 M3 授权边界约束";
        pub(crate) const TOOL_CONTENT_COPIED: &str = "已复制工具卡内容";
        pub(crate) fn session_error_detail(
            session_id: impl std::fmt::Display,
            detail_1: impl std::fmt::Display,
        ) -> String {
            format!("会话 {session_id}：{}", detail_1)
        }
        pub(crate) const RECONNECT_REQUESTED: &str = "已请求重连守护进程";
        pub(crate) const RECONNECT_PENDING_HINT: &str =
            "状态栏会显示新的连接状态；在途请求不会被当成已完成";
        pub(crate) const UNEXPECTED_RPC_RESULT: &str = "守护进程返回了与请求不匹配的结果";
        pub(crate) const UNEXPECTED_RPC_HINT: &str =
            "重试一次；若持续失败请查看守护进程日志中的 request_id";
        pub(crate) const APPROVAL_SESSION_BLOCKED: &str =
            "高危审批禁止会话级放行；请选择「允许一次」或「拒绝并指导修改」";
        pub(crate) const APPROVAL_GUIDANCE_REQUIRED: &str = "拒绝审批必须填写非空指导意见";
        pub(crate) const DIFF_UNAVAILABLE: &str = "守护进程未协商工作区 Diff 能力";
        pub(crate) const DIFF_UNAVAILABLE_LEGACY_HINT: &str =
            "请在宿主配置中声明 workspace_diff 能力位后重启守护进程；旧版守护进程不支持该能力";
        pub(crate) const NO_WORKSPACE: &str = "尚未选中工作区";
        pub(crate) const DIFF_WORKSPACE_REQUIRED: &str =
            "在左栏选中工作区后重试；快速对话没有工作树";
        pub(crate) const CHECKPOINT_SESSION_REQUIRED: &str = "Checkpoint 基准必须绑定会话";
        pub(crate) const DIFF_CHECKPOINT_HINT: &str =
            "切回「未提交」或「基准引用」可按工作区查看；Checkpoint 请在会话内查看";
        pub(crate) const DIFF_UNAVAILABLE_HINT: &str =
            "请在宿主配置中声明 workspace_diff 能力位后重启守护进程";
        pub(crate) const SELECT_WORKSPACE: &str = "在左栏选中工作区后重试";
        pub(crate) const PATCH_CHECKPOINT_HINT: &str =
            "切回「未提交」或「基准引用」可按工作区查看补丁；Checkpoint 请在会话内查看";
        pub(crate) const FILE_TREE_UNAVAILABLE: &str = "守护进程未协商工作区文件清单能力";
        pub(crate) const FILE_TREE_UNAVAILABLE_HINT: &str =
            "请在宿主配置中声明 workspace_file_tree 能力位后重启守护进程";
        pub(crate) const FILE_TREE_WORKSPACE_REQUIRED: &str =
            "在左栏选中一个工作区后重试；快速对话没有工作区";
        pub(crate) const PICK_WORKSPACE_DIRECTORY: &str = "选择工作区目录";
        pub(crate) fn workspace_picker_failed(error: impl std::fmt::Display) -> String {
            format!("目录选择器打开失败：{error}")
        }
        pub(crate) const WORKSPACE_PICKER_HINT: &str =
            "确认桌面端可访问系统文件对话框后重试；也可用 `soxu` CLI 直接提交打开工作区请求";
        pub(crate) fn workspace_picker_lost(error: impl std::fmt::Display) -> String {
            format!("目录选择结果丢失：{error}")
        }
        pub(crate) const WORKSPACE_PICKER_RETRY: &str = "重试一次；本次没有提交任何打开工作区请求";
        pub(crate) const DAEMON_THREAD_MISSING: &str = "守护进程连接线程未启动";
        pub(crate) const DAEMON_THREAD_HINT: &str =
            "确认本机守护进程可访问；预览模式（--preview-fixture）不连接守护进程";
        pub(crate) const SCRIPT_ACTION_FAILED: &str = "脚本操作失败";
        pub(crate) const PTY_RESIZE_FAILED: &str = "终端尺寸同步失败";
        pub(crate) fn pty_resize_retry(detail_1: impl std::fmt::Display) -> String {
            format!("{}；输入仍可用，下一次布局变化会重试", detail_1)
        }
        pub(crate) const SCRIPTS_UNAVAILABLE: &str = "守护进程未协商受管脚本能力";
        pub(crate) const SCRIPTS_UNAVAILABLE_HINT: &str =
            "请在宿主配置中声明 managed_scripts 能力位后重启守护进程";
        pub(crate) const SCRIPTS_WORKSPACE_REQUIRED: &str =
            "在左栏选中工作区后重试；脚本按工作区隔离";
        pub(crate) const SCRIPT_WORKSPACE_MISSING: &str = "尚未选中工作区，无法启动脚本";
        pub(crate) const INVALID_SCRIPT_ID: &str = "脚本标识不合法，无法启动";
        pub(crate) const SEARCH_PLACEHOLDER: &str = "搜索会话 / 文件 / 命令...";
        pub(crate) const SETTINGS_SEARCH_PLACEHOLDER: &str = "搜索设置分区与配置项";
        pub(crate) const PAIRING_PLACEHOLDER: &str = "6 位配对码或 #offer= 链接";
        pub(crate) const DIFF_FILTER_PLACEHOLDER: &str = "过滤变更文件路径";
        pub(crate) const FILE_FILTER_PLACEHOLDER: &str = "过滤工作区文件路径";
        pub(crate) const SCRIPT_FILTER_PLACEHOLDER: &str = "过滤脚本名称或标识";
        pub(crate) const LEFT_DRAWER: &str = "左侧抽屉";
        pub(crate) const WORKBENCH_LABEL: &str = "Soxu 工作台";
        pub(crate) fn interrupt_prepare_failed(message: impl std::fmt::Display) -> String {
            format!("打断准备失败，草稿保留：{message}")
        }
        pub(crate) const QUEUE_REFILL: &str = "回填";
        pub(crate) const QUEUE_CANCEL: &str = "取消";
        pub(crate) fn queue_action_failed(
            action: impl std::fmt::Display,
            message: impl std::fmt::Display,
        ) -> String {
            format!("{action}待发任务失败，已按服务端快照恢复队列：{message}")
        }
        pub(crate) fn queue_promotion_failed(message: impl std::fmt::Display) -> String {
            format!("提级待发任务失败，已恢复队列：{message}")
        }
        pub(crate) const TURN_ACK_MISSING: &str = "守护进程未返回回合提交确认，草稿保持不变";
        pub(crate) const TURN_ACK_HINT: &str =
            "检查守护进程版本与 RpcResultData::TurnSubmitted 兼容性后重试";
        pub(crate) const STOP_ACK_MISSING: &str = "守护进程未返回停止确认，打断未继续";
        pub(crate) const STOP_ACK_HINT: &str = "草稿保持不变；请等待会话空闲或恢复连接后重试";
        pub(crate) const INTERRUPT_WAIT_IDLE: &str = "已请求停止当前回合，等待会话空闲后自动发送";
        pub(crate) const USER_INPUT_ACK: &str =
            "回答已送达守护进程，等待 UserInputSubmitted 事件确认";
        pub(crate) fn workspace_opened(project: impl std::fmt::Display) -> String {
            format!("已打开工作区「{project}」")
        }
        pub(crate) fn workspace_opened_detail(
            display: impl std::fmt::Display,
            branch: impl std::fmt::Display,
            path: impl std::fmt::Display,
        ) -> String {
            format!("{display} · 分支 {branch} · {path}")
        }
        pub(crate) const RECONNECT_HINT: &str = "请尝试重新连接守护进程";
        pub(crate) const INTERRUPT_DUPLICATE_HINT: &str =
            "该会话已有打断请求在等待；未重复发送，也未覆盖原草稿";
        pub(crate) const INTERRUPT_DUPLICATE: &str = "打断请求已在等待";
        pub(crate) const INTERRUPT_STOPPING: &str =
            "正在停止当前回合；确认并收到空闲事件后将自动发送";
        pub(crate) const INTERRUPT_SENDING: &str = "当前回合已停止，正在发送新指令";
        pub(crate) fn interrupt_idle_timeout(detail_1: impl std::fmt::Display) -> String {
            format!(
                "等待会话 {} 空闲超时，打断未自动发送；原草稿已保留",
                detail_1
            )
        }
        pub(crate) const INTERRUPT_FAILED: &str = "打断未完成";
        pub(crate) const SELECTED_WORKSPACE_REMOVED: &str = "选中的工作区已移除";
        pub(crate) const SELECTED_WORKSPACE_REMOVED_HINT: &str =
            "已在左栏清除选中并失效右栏数据；需要时可以重新打开该目录";
        pub(crate) const INTERRUPT_DISCONNECTED: &str =
            "连接中断，打断未完成；原草稿已保留，恢复连接后可重试";
        pub(crate) fn interrupt_cancelled(detail_1: impl std::fmt::Display) -> String {
            format!("会话 {} 的打断已取消", detail_1)
        }
        pub(crate) const INVALID_PTY_SIZE: &str = "终端尺寸不合法，无法打开会话";
        pub(crate) const PTY_RETRY_HINT: &str = "重试一次；若持续失败请查看守护进程日志";
        pub(crate) const PTY_CLOSE_MISSING: &str = "还没有可关闭的终端会话";
        pub(crate) const PTY_OPEN_HINT: &str = "先点「重连」打开一个终端";
        pub(crate) const PTY_BUFFER_EMPTY: &str = "终端缓冲为空，没有可复制的内容";
        pub(crate) const PTY_BUFFER_COPIED: &str = "已复制终端缓冲";
        pub(crate) const CLIPBOARD_EMPTY: &str = "剪贴板没有可粘贴的文本";
        pub(crate) const CLIPBOARD_PASTE_HINT: &str = "先复制一段文本，再按 Ctrl+V";
        pub(crate) const PTY_INPUT_UNAVAILABLE: &str = "终端当前不接受输入";
        pub(crate) const PTY_INPUT_UNAVAILABLE_HINT: &str = "会话未运行：点「重连」重新打开终端";
    }

    /// 工作台动作和状态反馈。
    pub(crate) mod state {
        pub(crate) const OFFLINE: &str = "守护进程未连接";
        pub(crate) const CONNECT_HINT: &str = "请先启动守护进程或点击状态栏重连";
        pub(crate) const THEME_DARK: &str = "纯黑深色";
        pub(crate) const THEME_LIGHT: &str = "纯净浅色";
        pub(crate) const THEME_SYSTEM: &str = "跟随系统";
        pub(crate) const SCRIPT_ALREADY_RUNNING: &str = "该脚本已在运行";
        pub(crate) const SCRIPT_ALREADY_RUNNING_HINT: &str = "先停止当前运行，再重新启动";
        pub(crate) const SCRIPT_MISSING: &str = "脚本条目已不存在";
        pub(crate) const SCRIPT_MISSING_HINT: &str = "清单可能已更新，先点刷新";
        pub(crate) const NO_SCRIPT_FORCE_STOP: &str = "没有可强制停止的运行";
        pub(crate) const NO_SCRIPT_RUNNING: &str = "该脚本当前不在运行状态";
        pub(crate) const NO_SCRIPT_STOP: &str = "没有可停止的运行";
        pub(crate) const SCRIPT_WAIT_FOR_START: &str = "等待服务端确认启动后再停止";
        pub(crate) const FILE_NOT_IN_DIFF: &str = "该文件不在当前变更清单中";
        pub(crate) const FILE_NOT_IN_DIFF_HINT: &str =
            "它可能没有差异，或已被过滤词隐藏；换基准或清空过滤后重试";
        pub(crate) const DIFF_FILTER_CLEARED: &str = "已清空过滤词以定位目标文件";
        pub(crate) const CHECKPOINT_BASE_SELECTED: &str = "已切到检查点基准";
        pub(crate) const CHECKPOINT_BASE_HINT: &str =
            "此入口只读取当前链接的检查点，候选列表未加载";
        pub(crate) const PTY_INPUT_UNAVAILABLE: &str = "终端当前不接受输入";
        pub(crate) const PTY_INPUT_UNAVAILABLE_HINT: &str = "会话未运行：点「重连」重新打开终端";
        pub(crate) fn file_has_no_changes(path: impl std::fmt::Display) -> String {
            format!("该文件没有变更：{path}")
        }
        pub(crate) const FILE_HAS_NO_CHANGES_HINT: &str =
            "当前基准下该路径与工作树一致，无法在变更对比中打开；可在编辑器查看";
        pub(crate) fn file_open_failed(path: impl std::fmt::Display) -> String {
            format!("无法打开 {path}")
        }
        pub(crate) const RIGHT_DRAWER: &str = "右栏抽屉";
        pub(crate) const LEFT_DRAWER: &str = "左栏抽屉";
        pub(crate) const SEARCH_PANEL: &str = "搜索面板";
        pub(crate) const SEARCH_NO_ACTION: &str = "没有可执行的结果";
        pub(crate) const SEARCH_NO_ACTION_HINT: &str = "用方向键选择一行，或先输入关键词缩小范围";
        pub(crate) const SETTINGS: &str = "设置";
        pub(crate) const PAIRING_OFFLINE: &str = "配对请求未发出";
        pub(crate) const PAIRING_OFFLINE_HINT: &str =
            "守护进程未连接：等待状态栏回到「守护进程已连接」后再提交，输入内容已保留";
        pub(crate) const PAIRING_REQUEST_SENT: &str = "配对请求已提交";
        pub(crate) fn pairing_wait(transport: impl std::fmt::Debug) -> String {
            format!("传输模式：{transport:?}，等待守护进程返回配对结果")
        }
        pub(crate) const PAIRING_INVALID: &str = "配对输入无效";
        pub(crate) fn modal_unavailable(what: impl std::fmt::Display) -> String {
            format!("{what}暂不可打开")
        }
        pub(crate) const MODAL_UNAVAILABLE_HINT: &str =
            "先关闭当前弹窗（Esc）再打开；同一时刻只允许一个模态";
        pub(crate) fn read_only_modal(detail_1: impl std::fmt::Display) -> String {
            format!("{}尚未开放写操作", detail_1)
        }
        pub(crate) const READ_ONLY_MODAL_HINT: &str =
            "当前仅显示预览和门禁状态。请从受授权的 Git 写入入口执行操作";
        pub(crate) fn file_revealed(path: impl std::fmt::Display) -> String {
            format!("已在右栏定位 {path}")
        }
        pub(crate) const FILE_REVEALED_HINT: &str = "在右侧检视器中查看所选文件";
        pub(crate) fn symbol_missing(name: impl std::fmt::Display) -> String {
            format!("符号 {name} 尚未可插入")
        }
        pub(crate) fn symbol_missing_hint(path: impl std::fmt::Display) -> String {
            format!("可在工作区编辑器查找此符号。文件位置：{path}")
        }
        pub(crate) fn theme_changed(detail_1: impl std::fmt::Display) -> String {
            format!("主题已切换为「{}」", detail_1)
        }
        pub(crate) fn command_unavailable(other: impl std::fmt::Display) -> String {
            format!("命令「{other}」尚未实现")
        }
        pub(crate) const COMMAND_UNAVAILABLE_HINT: &str = "可从命令面板选择当前可用的操作";
        pub(crate) const DENSITY_COMPACT: &str = "紧凑";
        pub(crate) const DENSITY_COMFORTABLE: &str = "舒适";
        pub(crate) const THEME_CHANGED_HINT: &str =
            "按钮保持选中态表示已显式指定主题；再点一次继续循环";
        pub(crate) const TOAST_SUCCESS: &str = "成功";
        pub(crate) const TOAST_WARNING: &str = "警告";
        pub(crate) const TOAST_ERROR: &str = "错误";
        pub(crate) const TOAST_INFO: &str = "提示";
        pub(crate) fn session_unopened(session_id: impl std::fmt::Display) -> String {
            format!("会话 {session_id} 尚未打开")
        }
        pub(crate) const SESSION_UNOPENED_HINT: &str =
            "先连接守护进程刷新工作台状态，再从命令面板重新打开";
        pub(crate) const QUICK_CHAT_OFFLINE: &str = "无法新建快速对话";
        pub(crate) const WORKSPACE_OFFLINE_HINT: &str =
            "守护进程未连接：等待状态栏回到「守护进程已连接」后重试，或点击重连";
        pub(crate) const OPEN_WORKSPACE_OFFLINE: &str = "无法打开工作区";
        pub(crate) const WORKSPACE_REGISTRY_DISABLED: &str = "守护进程未开启工作区注册";
        pub(crate) const WORKSPACE_REGISTRY_HINT: &str = "本次没有打开目录选择器，也没有发出请求：请在宿主配置中声明 workspace_registry 能力位并重启守护进程（旧版守护进程不支持该能力）";
    }
}

/// 单语言文案表：key → 文案。
pub type Messages = HashMap<&'static str, &'static str>;

/// 由同源生成模块装配内置三语表（zh-CN / zh-TW / en-US）。
fn builtin_locales() -> HashMap<String, Messages> {
    let mut locales = HashMap::new();
    for code in generated::LOCALES {
        if let Some(table) = generated::messages(code) {
            let messages: Messages = table.iter().copied().collect();
            locales.insert(code.to_string(), messages);
        }
    }
    locales
}

/// 语言注册表：locale code → 文案表。
///
/// zh-CN 恒在且不可被覆盖注册（默认语言稳定性红线）。
#[derive(Clone, Debug)]
pub struct I18n {
    locales: HashMap<String, Messages>,
    active: String,
}

impl I18n {
    /// 以三语内置表（zh-CN 为默认）初始化，激活 zh-CN。
    pub fn new() -> Self {
        Self {
            locales: builtin_locales(),
            active: LOCALE_DEFAULT.to_string(),
        }
    }

    /// 当前激活语言。
    pub fn active_locale(&self) -> &str {
        &self.active
    }

    /// 已注册语言列表（排序后返回，供设置页语言切换入口）。
    pub fn available_locales(&self) -> Vec<&str> {
        let mut codes: Vec<&str> = self.locales.keys().map(String::as_str).collect();
        codes.sort_unstable();
        codes
    }

    /// 热注册一个语言包；返回是否注册成功。
    ///
    /// 拒绝覆盖 zh-CN（默认语言不可被运行时注册篡改）。
    pub fn register_locale(&mut self, code: &str, messages: Messages) -> bool {
        if code == LOCALE_DEFAULT {
            return false;
        }
        self.locales.insert(code.to_string(), messages);
        true
    }

    /// 切换激活语言；未注册的语言返回 `false` 且不改变当前语言。
    pub fn set_locale(&mut self, code: &str) -> bool {
        if self.locales.contains_key(code) {
            self.active = code.to_string();
            true
        } else {
            false
        }
    }

    /// 翻译：激活语言 → （缺失时回落 zh-CN）→（仍缺失时返回 key 本身，保证 UI 不出现空文案）。
    ///
    /// 字符串 key 入口保留给插件与历史调用方；新代码优先使用强类型 [`I18n::msg`]。
    pub fn t(&self, key: &str) -> SharedString {
        self.locales
            .get(&self.active)
            .and_then(|m| m.get(key))
            .or_else(|| self.locales.get(LOCALE_DEFAULT).and_then(|m| m.get(key)))
            .map_or_else(
                || SharedString::from(key.to_string()),
                |s| SharedString::from(*s),
            )
    }

    /// 强类型翻译：编译期保证 key 来自三语真相源。
    pub fn msg(&self, key: MsgKey) -> SharedString {
        self.t(key.as_str())
    }

    /// 强类型插值：安全替换 `{name}` 占位符，未知占位符原样保留，**绝不 panic**。
    pub fn tf(&self, key: MsgKey, args: &[(&str, &str)]) -> SharedString {
        let template = self.msg(key);
        if args.is_empty() {
            return template;
        }
        let source = template.as_ref();
        let mut rendered = String::with_capacity(source.len());
        let mut rest = source;
        while let Some(open) = rest.find('{') {
            rendered.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            match after.find('}') {
                Some(close) => {
                    let token = &after[..close];
                    if let Some(entry) = args.iter().find(|entry| entry.0 == token) {
                        rendered.push_str(entry.1);
                    } else {
                        rendered.push('{');
                        rendered.push_str(token);
                        rendered.push('}');
                    }
                    rest = &after[close + 1..];
                }
                None => {
                    rendered.push('{');
                    rest = after;
                }
            }
        }
        rendered.push_str(rest);
        SharedString::from(rendered)
    }
}

impl Default for I18n {
    fn default() -> Self {
        Self::new()
    }
}

/// 组装组件库的可访问文案。组件标签不参与窗口几何和内容字号计算。
pub(crate) fn ui_labels(i18n: &I18n) -> soxu_ui::UiLabels {
    let labels = match i18n.active_locale() {
        "en-US" => [
            "Cut",
            "Copy",
            "Paste",
            "Select all",
            "Undo",
            "Redo",
            "Enter a prompt",
            "Dialog",
            "Segmented control",
            "Recording a shortcut",
            "Press a new shortcut…",
            "Close",
            "Key {}",
        ],
        "zh-TW" => [
            "剪下",
            "複製",
            "貼上",
            "全選",
            "復原",
            "重做",
            "輸入指令",
            "對話框",
            "分段選擇",
            "正在錄製快速鍵",
            "按下新組合…",
            "關閉",
            "按鍵 {}",
        ],
        _ => return soxu_ui::UiLabels::zh_cn(),
    };
    let [
        cut,
        copy,
        paste,
        select_all,
        undo,
        redo,
        editor,
        dialog,
        segmented,
        recording,
        press_new,
        close,
        keycap,
    ] = labels;
    soxu_ui::UiLabels {
        cut: cut.into(),
        copy: copy.into(),
        paste: paste.into(),
        select_all: select_all.into(),
        undo: undo.into(),
        redo: redo.into(),
        editor_aria_label: editor.into(),
        dialog_aria_label: dialog.into(),
        segmented_aria_label: segmented.into(),
        shortcut_recording: recording.into(),
        shortcut_press_new: press_new.into(),
        close: close.into(),
        keycap_label: keycap.into(),
    }
}

/// 只读查词（不经过 [`I18n`] 实例）：强类型 key 在指定 locale 命中时返回静态文案。
pub fn lookup(locale: &str, key: MsgKey) -> Option<&'static str> {
    generated::lookup(locale, key)
}

/// 只读查词（动态 key）：供插件注册表与历史调用方使用。
pub fn lookup_str(locale: &str, key: &str) -> Option<&'static str> {
    generated::lookup_str(locale, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_locale_is_zh_cn() {
        let i18n = I18n::new();
        assert_eq!(i18n.active_locale(), "zh-CN");
        assert_eq!(i18n.t("app.name"), "Soxu");
        assert_eq!(i18n.t("shell.panel.canvas_empty"), "要做点什么？");
    }

    #[test]
    fn locale_switch_changes_text() {
        let mut i18n = I18n::new();
        assert!(i18n.set_locale("en-US"));
        assert_eq!(i18n.active_locale(), "en-US");
        assert_eq!(
            i18n.t("shell.panel.canvas_empty"),
            "What do you want to do?"
        );
    }

    #[test]
    fn unknown_key_falls_back_to_key_itself() {
        let i18n = I18n::new();
        assert_eq!(i18n.t("nonexistent.key"), "nonexistent.key");
    }

    #[test]
    fn missing_key_in_active_falls_back_to_zh_cn() {
        let mut i18n = I18n::new();
        // 注册一个只含部分 key 的语言并激活。
        let partial = Messages::from([("custom.only", "仅此一条")]);
        assert!(i18n.register_locale("xx-XX", partial));
        assert!(i18n.set_locale("xx-XX"));

        // 激活语言缺失的 key 回落 zh-CN。
        assert_eq!(i18n.t("app.name"), "Soxu");
        assert_eq!(i18n.t("custom.only"), "仅此一条");
    }

    #[test]
    fn switch_to_unknown_locale_is_rejected() {
        let mut i18n = I18n::new();
        assert!(!i18n.set_locale("fr-FR"));
        assert_eq!(i18n.active_locale(), "zh-CN");
    }

    #[test]
    fn zh_cn_cannot_be_overridden() {
        let mut i18n = I18n::new();
        let hostile = Messages::from([("app.name", "篡改")]);
        assert!(!i18n.register_locale("zh-CN", hostile));
        assert_eq!(i18n.t("app.name"), "Soxu");
    }

    #[test]
    fn hot_registration_is_listed_and_switchable() {
        let mut i18n = I18n::new();
        let ja = Messages::from([
            ("app.name", "Soxu"),
            ("shell.panel.canvas_empty", "何をする？"),
        ]);
        assert!(i18n.register_locale("ja-JP", ja));

        let codes = i18n.available_locales();
        assert!(codes.contains(&"ja-JP"));
        // 排序确定性。
        assert_eq!(codes.first(), Some(&"en-US"));

        assert!(i18n.set_locale("ja-JP"));
        assert_eq!(i18n.t("shell.panel.canvas_empty"), "何をする？");
    }

    /// 主题模式标签 key 与 `ThemeMode::label_key()` 零漂移守卫。
    #[test]
    fn theme_mode_label_keys_exist() {
        let i18n = I18n::new();
        for mode in crate::theme::theme_state::ThemeMode::ALL {
            let key = mode.label_key();
            // 翻译结果不得等于 key 本身（即 key 必须存在于文案表）。
            assert_ne!(i18n.t(key), key, "key {key} 缺少 zh-CN 文案");
        }
    }

    /// zh-TW 必须作为内置语言随 `new()` 装配，且强类型入口可直读繁体文案。
    #[test]
    fn zh_tw_is_builtin_and_translates() {
        let mut i18n = I18n::new();
        assert!(i18n.available_locales().contains(&"zh-TW"));
        assert!(i18n.set_locale("zh-TW"));
        assert_eq!(i18n.msg(MsgKey::ShellPanelCanvasEmpty), "要做點什麼？");
        assert_eq!(i18n.msg(MsgKey::SettingsThemeDark), "純黑深色");
    }

    /// 强类型插值：已知占位符替换，未知占位符原样保留且不 panic。
    #[test]
    fn tf_interpolates_known_tokens_and_keeps_unknown() {
        let i18n = I18n::new();
        assert_eq!(
            i18n.tf(MsgKey::ShellComposerQueueCount, &[("count", "3")]),
            "3 条待发"
        );
        assert_eq!(
            i18n.tf(MsgKey::ShellComposerPermission, &[("label", "允许一次")]),
            "权限：允许一次"
        );
        // 未知占位符不替换、不 panic。
        assert_eq!(
            i18n.tf(MsgKey::ShellComposerPermission, &[("other", "x")]),
            "权限：{label}"
        );
        // 无需插值时原样返回文案。
        assert_eq!(
            i18n.tf(MsgKey::AppName, &[("unused", "x")]),
            i18n.msg(MsgKey::AppName)
        );
    }

    /// 三语完备性：每个强类型 key 在三语表中都存在，且动态 key 入口与强类型入口一致。
    #[test]
    fn every_generated_key_exists_in_all_locales() {
        for key in MsgKey::ALL {
            for locale in generated::LOCALES {
                assert!(
                    generated::lookup(locale, key).is_some(),
                    "{locale} 缺少文案 key: {}",
                    key.as_str()
                );
            }
            assert_eq!(
                generated::lookup_str(LOCALE_DEFAULT, key.as_str()),
                generated::lookup(LOCALE_DEFAULT, key)
            );
            assert_eq!(MsgKey::from_key(key.as_str()), Some(key));
        }
        assert_eq!(MsgKey::from_key("nonexistent.key"), None);
    }

    /// 模块级只读入口：未知 locale 返回 `None`，三语命中与实例翻译一致。
    #[test]
    fn module_level_lookup_matches_generated_tables() {
        assert_eq!(lookup("zh-CN", MsgKey::AppName), Some("Soxu"));
        assert_eq!(lookup("zh-TW", MsgKey::SettingsThemeDark), Some("純黑深色"));
        assert_eq!(
            lookup_str("en-US", "settings.theme.dark"),
            Some("Pure Black Dark")
        );
        assert_eq!(lookup_str("fr-FR", "app.name"), None);
        assert_eq!(lookup("fr-FR", MsgKey::AppName), None);
    }

    #[test]
    fn handwritten_timeline_action_labels_have_no_structural_icons() {
        // 与 scripts/verify-gui-hygiene.ps1 的 ForbiddenGlyphs 保持一致。
        const FORBIDDEN_GLYPHS: &str = "\u{25B8}\u{25BE}\u{25CF}\u{25CB}\u{23F3}\u{26A1}\
            \u{1F6E1}\u{1F50D}\u{270F}\u{276F}\u{1F50C}\u{1F916}\u{22B6}\u{21BA}\u{2715}\
            \u{25A1}\u{2014}\u{25E7}\u{25E8}\u{229E}\u{25D0}\u{2699}\u{21B3}\u{21B5}\u{2191}\
            \u{25A0}\u{23F9}\u{22EF}";
        for label in [
            timeline_text::APPROVAL_REJECT,
            timeline_text::APPROVAL_ALLOW_SESSION,
            timeline_text::APPROVAL_ALLOW_ONCE,
            timeline_text::CHECKPOINT_VIEW_DIFF,
            timeline_text::CHECKPOINT_REWIND,
        ] {
            assert!(
                !label.contains(|ch: char| FORBIDDEN_GLYPHS.contains(ch)),
                "手写时间线文案含禁用结构图标：{label}"
            );
        }
    }

    /// 生成的排序表必须与 `binary_search_by` 使用的字节序一致（漂移即查找失效）。
    #[test]
    fn generated_locale_tables_are_byte_sorted() {
        for locale in generated::LOCALES {
            let table = generated::messages(locale).expect("内置 locale 必须有文案表");
            let mut sorted = table.to_vec();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            assert_eq!(
                table,
                sorted.as_slice(),
                "{locale} 文案表必须按 key 字节序排序"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Wave C（#356）时间线文案集中词典。
//
// 按 `WAVE-C-STEER-1` 纠偏：时间线全部中文文案收敛到本模块（`i18n.rs` 位于
// `verify-gui-hygiene.ps1` 的 `$skipFilePaths` 白名单），`timeline/text.rs` 只做
// `pub use` 转发，`timeline/cards|gate|view/*` 零裸中文。
// ---------------------------------------------------------------------------
pub mod timeline_text {
    //! 时间线模块专属文案（Wave C 迁入 `i18n.rs` 的集中词典）。
    //!
    //! 按 `WAVE-C-STEER-1` 纠偏：`timeline/text.rs` 的全部中文常量与格式化函数迁入
    //! `crate::i18n::timeline_text`（门禁 `$skipFilePaths` 白名单内的集中词典），
    //! 使 `timeline/text.rs` 仅保留 `pub use` 转发、渲染文件零裸中文。
    //! 语义唯一来源仍是 `design-system/soxu/pages/03-timeline-tools-and-checkpoints.md`。
    //!
    //! 本模块只做字符串拼装（纯函数），不持有任何状态。

    /// 折叠态行数读数：`6 行`（Oryn 工具卡右侧精简指标）。
    pub fn preview_line_count(lines: usize) -> String {
        format!("{lines} 行")
    }

    /// 折叠摘要行文案：`已折叠 9500 轮（#0–#9499）`。
    pub fn retention_summary_label(dropped: usize, first: usize, last: usize) -> String {
        format!("已折叠 {dropped} 轮（#{first}–#{last}）")
    }

    /// Oryn 工具卡类别标题（紧凑类型标题，避免「输入/输出」冗余文本）。
    pub fn tool_kind_title(kind: crate::timeline::model::ToolKind) -> String {
        use crate::timeline::model::ToolKind;
        let title = match kind {
            ToolKind::ReadGroup => "只读探索",
            ToolKind::FileEdit => "文件编辑",
            ToolKind::Terminal => "终端命令",
            ToolKind::Mcp => "MCP 工具",
            ToolKind::Subagent => "子代理委派",
        };
        title.to_owned()
    }

    /// 工具调用状态标签（语义色必须配文字）。
    pub fn tool_status_label(status: soxu_protocol::ToolCallStatus) -> String {
        use soxu_protocol::ToolCallStatus;
        let label = match status {
            ToolCallStatus::Running => "运行中",
            ToolCallStatus::Succeeded => "成功",
            ToolCallStatus::Failed => "失败",
            ToolCallStatus::PendingApproval => "待审批",
            ToolCallStatus::Cancelled => "已取消",
        };
        label.to_owned()
    }

    /// 终端退出码读数：`退出码 0`。
    pub fn tool_exit_code(code: i32) -> String {
        format!("退出码 {code}")
    }

    /// 时长格式：毫秒 → 一位小数秒（`400` → `0.4s`）。
    pub fn duration(ms: u64) -> String {
        format!("{:.1}s", ms as f64 / 1000.0)
    }

    /// 只读探索聚合组折叠态摘要。
    ///
    /// 设计基准：`已检索并读取 6 个文件 (aoci.code.txt, lib.rs...) · 0.4s`（03 §2 第 1 行）。
    pub fn read_group_summary(file_count: usize, preview: &[String], duration_ms: u64) -> String {
        let head = format!("已检索并读取 {file_count} 个文件");
        if preview.is_empty() {
            format!("{head} · {}", duration(duration_ms))
        } else {
            format!(
                "{head} ({}) · {}",
                preview.join(", "),
                duration(duration_ms)
            )
        }
    }

    /// 文件编辑卡折叠态摘要：`修改 crates/soxu-magpie/src/lib.rs (+24 -5)`。
    pub fn file_edit_summary(path: &str, additions: u32, deletions: u32) -> String {
        format!("修改 {path} (+{additions} -{deletions})")
    }

    /// 终端命令卡折叠态摘要：`cargo test --workspace · ✓ 退出码 0 · 2.1s`。
    ///
    /// 退出码缺失（仍在运行）时用 `⟳ 运行中` 代替退出码段。
    pub fn terminal_summary(command: &str, exit_code: Option<i32>, duration_ms: u64) -> String {
        match exit_code {
            Some(code) => format!(
                "{command} · {} 退出码 {code} · {}",
                if code == 0 { "✓" } else { "✗" },
                duration(duration_ms)
            ),
            None => format!("{command} · ⟳ 运行中 · {}", duration(duration_ms)),
        }
    }

    /// MCP 工具卡折叠态摘要：`aoci · aoci_maintain [Direct 工作区] · ✓ 0.3s`。
    pub fn mcp_summary(server: &str, tool: &str, route: &str, duration_ms: u64) -> String {
        format!("{server} · {tool} [{route}] · ✓ {}", duration(duration_ms))
    }

    /// 子代理委派卡折叠态摘要：`委派 pi (deepseek-v4.1-flash) · 巡检文档链接 · ⟳ 运行中`。
    pub fn subagent_summary(agent: &str, model: &str, intent: &str, running: bool) -> String {
        let tail = if running {
            "⟳ 运行中"
        } else {
            "✓ 已完成"
        };
        format!("委派 {agent} ({model}) · {intent} · {tail}")
    }

    /// Diff 截断提示：`展开剩余 128 行隐藏差异`（03 §6 第 3 行）。
    pub fn diff_expand_label(hidden_lines: usize) -> String {
        format!("展开剩余 {hidden_lines} 行隐藏差异")
    }

    /// Diff 收起提示：`隐藏剩余 128 行`（03 §6 第 3 行降级交互）。
    pub fn diff_collapse_label(hidden_lines: usize) -> String {
        format!("隐藏剩余 {hidden_lines} 行")
    }

    /// 只读活动组超限提示：`展开其余 N 条探索动作`。
    pub fn activity_more_label(hidden_count: usize) -> String {
        format!("展开其余 {hidden_count} 条探索动作")
    }

    /// 本轮变更文件列表超限提示：`在右侧 Diff 栏查看全部 N 个文件`。
    pub fn changed_files_more_label(total: usize) -> String {
        format!("在右侧 Diff 栏查看全部 {total} 个文件")
    }

    /// 终端运行中快捷操作：`终止命令`。
    pub const TERMINAL_STOP: &str = "终止命令";

    /// 审批卡标题：`需要人工授权 · Bash 命令执行`。
    pub fn approval_title(tool_label: &str) -> String {
        format!("需要人工授权 · {tool_label}")
    }

    /// 审批卡工作区徽标：`工作区: feat/m2-cli`。
    pub fn approval_workspace(branch: &str) -> String {
        format!("工作区: {branch}")
    }

    /// 高危红线审批卡风险横幅（绯红描边卡的必需文案，MASTER 铁律：语义色必须配文字）。
    pub const REDLINE_BANNER: &str =
        "命中高危破坏性红线：该操作可能删除或覆写不可恢复的数据，请先确认影响范围与回退方式";

    /// 审批卡三按钮文案（顺序即呈现顺序，03 §3）。
    pub const APPROVAL_REJECT: &str = "拒绝并指导修改";
    /// 常规「本会话允许」按钮文案。
    pub const APPROVAL_ALLOW_SESSION: &str = "本会话允许同类只读/测试";
    /// 主 CTA「允许一次」按钮文案（带 Enter 提示）。
    pub const APPROVAL_ALLOW_ONCE: &str = "允许一次 (Enter)";

    /// 拒绝并指导的输入条占位符。
    pub const APPROVAL_GUIDANCE_PLACEHOLDER: &str =
        "输入拒绝原因与修改建议，Agent 将在同一轮内自我修正";

    /// 跨设备幂等消解后的单行审计记录：`已批准执行 (由 iPhone 遥控端 确认 · 22:41:08)`。
    pub fn approval_audit(action_label: &str, device: &str, clock: &str) -> String {
        format!("{action_label} (由 {device} 确认 · {clock})")
    }

    /// 审计动作：允许一次。
    pub const APPROVAL_AUDIT_ALLOW_ONCE: &str = "已批准执行";
    /// 审计动作：本会话允许同类操作。
    pub const APPROVAL_AUDIT_ALLOW_SESSION: &str = "已允许本会话同类操作";
    /// 审计动作：拒绝并提交修改指引。
    pub const APPROVAL_AUDIT_REJECT: &str = "已拒绝并提交修改指引";
    /// 本机决议来源的设备描述。
    pub const DEVICE_LOCAL: &str = "桌面端";

    /// MCP 路由来源：Magpie 全局共享 Router。
    pub const MCP_ROUTE_SHARED: &str = "Magpie Shared";
    /// MCP 路由来源：当前 Worktree 专属 `direct` MCP。
    pub const MCP_ROUTE_DIRECT: &str = "Direct 工作区";
    /// MCP 路由来源：原生直连 MCP。
    pub const MCP_ROUTE_NATIVE: &str = "Native Direct";

    /// 提问卡进度头：`问题 1 / 2 · 需你确认架构选型`。
    pub fn ask_progress(index: usize, total: usize, title: &str) -> String {
        format!("问题 {} / {total} · {title}", index + 1)
    }

    /// 提问卡推荐项徽标。
    pub const ASK_RECOMMENDED: &str = "[推荐]";
    /// 提问卡自由输入占位符。
    pub const ASK_OTHER_PLACEHOLDER: &str = "或补充其他说明...";
    /// 提问卡上一个按钮。
    pub const ASK_PREV: &str = "上一题";
    /// 提问卡下一个按钮。
    pub const ASK_NEXT: &str = "下一题 →";
    /// 提问卡最终提交按钮。
    pub const ASK_SUBMIT: &str = "确认提交全部回答";

    /// 检查点锚点横条：`检查点 #04 · commit 7c4e91a · 变更 4 个文件 (+86 -14)`。
    pub fn checkpoint_label(
        ordinal: u32,
        short_commit: &str,
        files: u32,
        additions: u32,
        deletions: u32,
    ) -> String {
        format!(
            "检查点 #{ordinal:02} · commit {short_commit} · 变更 {files} 个文件 (+{additions} -{deletions})"
        )
    }

    /// 检查点锚点操作按钮。
    pub const CHECKPOINT_VIEW_DIFF: &str = "查看本轮 Diff";
    /// 检查点回退按钮。
    pub const CHECKPOINT_REWIND: &str = "回退至此轮";

    /// 回退三选一确认框标题（绝不静默覆写工作树，03 §4）。
    pub const REWIND_CONFIRM_TITLE: &str = "选择回退方式（不会静默覆写工作树）";

    /// `LiveSteps` 默认折叠的单行焦点微条：`实时步骤焦点 · 2/4 · 等待人工确认安全门禁`。
    pub fn live_steps_label(done: usize, total: usize, current: &str) -> String {
        if total == 0 {
            return "实时步骤焦点 · 0/0 · 暂无步骤".to_string();
        }
        if current.is_empty() {
            format!("实时步骤焦点 · {done}/{total}")
        } else {
            format!("实时步骤焦点 · {done}/{total} · {current}")
        }
    }

    /// 导航轨悬停气泡的轮次标题：`第 4 轮`。
    pub fn rail_turn_label(index: usize) -> String {
        format!("第 {} 轮", index + 1)
    }

    /// 中栏空态文案（与 `crate::i18n` 的 `shell.panel.canvas_empty` 同义）。
    ///
    /// 帧内不构造 [`crate::i18n::I18n`]（每次都会建两张 HashMap），因此在此以静态常量
    /// 提供同一文案；`i18n.rs` 解冻后改用 `I18n::t("shell.panel.canvas_empty")` 即可。
    pub const CANVAS_EMPTY: &str = "要做点什么？";

    /// 折叠态详情行数占位：`{n} 行详情`。
    pub fn detail_line_count(lines: usize) -> String {
        format!("{lines} 行详情")
    }

    /// 工具卡复制摘要按钮。
    pub const COPY_SUMMARY: &str = "复制摘要";
    /// 工具卡复制输出按钮。
    pub const COPY_OUTPUT: &str = "复制输出";

    /// 工具输出预览小标题（失败态强调为尾部错误）。
    pub fn tool_preview_heading(target: &crate::timeline::model::ToolTarget) -> String {
        if matches!(target.status, soxu_protocol::ToolCallStatus::Failed) {
            "失败输出尾部（协议预览）".to_owned()
        } else {
            "输出预览".to_owned()
        }
    }

    /// 协议未下发行的说明：`另有 N 行未由协议下发；当前仅展示真实预览，不补造输出`。
    pub fn tool_hidden_lines(hidden: u32) -> String {
        format!("另有 {hidden} 行未由协议下发；当前仅展示真实预览，不补造输出")
    }

    /// 协议未提供任何工具载荷时的显式空态。
    pub fn tool_no_payload() -> String {
        "协议未提供摘要或输出预览".to_owned()
    }

    /// `Artifact` 产出卡类型标签。
    pub const ARTIFACT_LABEL: &str = "产物";

    /// `Artifact` 审阅状态行。
    pub fn artifact_review_pending(artifact_id: &str) -> String {
        format!("待审阅 · {artifact_id}")
    }

    /// 提问卡缺数据时的显式空态（绝不伪造选项）。
    pub const ASK_EMPTY: &str = "提问数据为空，未伪造选项";

    /// 选项的无障碍标签：`选项 3：xxx`。
    pub fn ask_option_label(index: usize, label: &str) -> String {
        format!("选项 {}：{label}", index + 1)
    }

    /// 提问卡提交中的按钮文案。
    pub const ASK_SUBMIT_PENDING: &str = "提交中…";

    /// 提问卡未作答错误。
    pub const ASK_ANSWER_REQUIRED: &str = "每道题至少选择一个选项或填写自定义补充";

    /// 提问卡已提交审计：`{title} · 已提交 {at}`。
    pub fn ask_submitted(title: &str, submitted_at: &str) -> String {
        format!("{title} · 已提交 {submitted_at}")
    }

    /// `LiveSteps` 展开后无步骤明细时的提示。
    pub fn live_steps_no_detail() -> String {
        "本轮暂无步骤明细".to_owned()
    }

    /// 审批卡「拒绝并指导」提交中。
    pub const APPROVAL_REJECT_PENDING: &str = "拒绝 · 提交中…";
    /// 审批卡「收起拒绝指引」。
    pub const APPROVAL_REJECT_FOLD: &str = "收起拒绝指引";
    /// 审批卡「本会话」提交中。
    pub const APPROVAL_SESSION_PENDING: &str = "本会话 · 提交中…";
    /// 审批卡「允许一次」提交中。
    pub const APPROVAL_ONCE_PENDING: &str = "允许一次 · 提交中…";
    /// 审批卡「确认拒绝」提交中。
    pub const APPROVAL_CONFIRM_REJECT_PENDING: &str = "确认拒绝 · 提交中…";
    /// 审批卡「确认拒绝」。
    pub const APPROVAL_CONFIRM_REJECT: &str = "确认拒绝";
    /// 空指导意见错误。
    pub const APPROVAL_GUIDANCE_REQUIRED: &str = "拒绝审批必须填写非空指导意见";

    /// 审批卡来源行：`来源: xxx`。
    pub fn approval_source(source: &str) -> String {
        format!("来源: {source}")
    }

    /// 导航轨悬停气泡的待确认标记。
    pub const RAIL_NEEDS_INPUT: &str = "待人工确认";

    /// 导航轨悬停气泡的检查点标记：`检查点 #04`。
    pub fn checkpoint_short(ordinal: u32) -> String {
        format!("检查点 #{ordinal:02}")
    }

    /// 选区浮层「引用回复」。
    pub const QUOTE_ACTION: &str = "引用回复";
    /// 选区浮层「复制回答」。
    pub const QUOTE_COPY: &str = "复制回答";
    /// 选区已写入输入舱的 Toast。
    pub const QUOTE_INSERTED: &str = "已引用到输入舱";

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn duration_formats_one_decimal_second() {
            assert_eq!(duration(0), "0.0s");
            assert_eq!(duration(400), "0.4s");
            assert_eq!(duration(2100), "2.1s");
        }

        #[test]
        fn read_group_summary_matches_design_wording() {
            let preview = vec!["aoci.code.txt".to_string(), "lib.rs".to_string()];
            assert_eq!(
                read_group_summary(6, &preview, 400),
                "已检索并读取 6 个文件 (aoci.code.txt, lib.rs) · 0.4s"
            );
            // 无预览路径时不渲染空括号。
            assert_eq!(
                read_group_summary(0, &[], 120),
                "已检索并读取 0 个文件 · 0.1s"
            );
        }

        #[test]
        fn terminal_summary_covers_three_states() {
            assert_eq!(
                terminal_summary("cargo test --workspace", Some(0), 2100),
                "cargo test --workspace · ✓ 退出码 0 · 2.1s"
            );
            assert_eq!(
                terminal_summary("cargo clippy", Some(101), 900),
                "cargo clippy · ✗ 退出码 101 · 0.9s"
            );
            assert_eq!(
                terminal_summary("pnpm build", None, 300),
                "pnpm build · ⟳ 运行中 · 0.3s"
            );
        }

        #[test]
        fn truncation_labels_use_design_wording() {
            assert_eq!(diff_expand_label(128), "展开剩余 128 行隐藏差异");
            assert_eq!(diff_collapse_label(128), "隐藏剩余 128 行");
            assert_eq!(activity_more_label(2), "展开其余 2 条探索动作");
            assert_eq!(
                changed_files_more_label(12),
                "在右侧 Diff 栏查看全部 12 个文件"
            );
        }

        #[test]
        fn checkpoint_label_zero_pads_ordinal() {
            assert_eq!(
                checkpoint_label(4, "7c4e91a", 4, 86, 14),
                "检查点 #04 · commit 7c4e91a · 变更 4 个文件 (+86 -14)"
            );
        }

        #[test]
        fn live_steps_label_handles_empty_and_blocked() {
            assert_eq!(live_steps_label(0, 0, ""), "实时步骤焦点 · 0/0 · 暂无步骤");
            assert_eq!(live_steps_label(2, 4, ""), "实时步骤焦点 · 2/4");
            assert_eq!(
                live_steps_label(2, 4, "等待人工确认安全门禁"),
                "实时步骤焦点 · 2/4 · 等待人工确认安全门禁"
            );
        }

        #[test]
        fn approval_and_ask_labels_are_stable() {
            assert_eq!(
                approval_title("Bash 命令执行"),
                "需要人工授权 · Bash 命令执行"
            );
            assert_eq!(approval_workspace("feat/m2-cli"), "工作区: feat/m2-cli");
            assert_eq!(
                approval_audit("已批准执行", "iPhone 遥控端", "22:41:08"),
                "已批准执行 (由 iPhone 遥控端 确认 · 22:41:08)"
            );
            assert_eq!(
                ask_progress(0, 2, "需你确认架构选型"),
                "问题 1 / 2 · 需你确认架构选型"
            );
            assert_eq!(rail_turn_label(3), "第 4 轮");
        }
    }
}

/// Wave D 输入舱文案（Issue #357）。
///
/// 这些短语尚未进入 `design-system/soxu/i18n/*.json` 三语真相源（该目录由设计系统
/// 独占维护），按本文件既有「集中词典」约定先集中在此：渲染文件只引用常量，
/// 不写裸字符串；待真相源解冻后整体迁入并删除本模块。
pub mod composer_text {
    // ---- 待发队列（MultiQueueBar） ----
    /// 队列条标题前缀。
    pub const QUEUE_TITLE: &str = "待发指令队列";
    /// 尚未收到 `QueueUpdated` 事件时的显式空态。
    pub const QUEUE_WAITING: &str = "等待当前会话的队列事件";
    /// 队列能力说明（协议 v1 未提供重排与暂停时保持禁用）。
    pub const QUEUE_PROTOCOL_NOTE: &str = "队列重排与暂停由守护进程维护；协议未提供时按钮保持禁用";
    /// 上移优先级。
    pub const QUEUE_MOVE_UP: &str = "上移";
    /// 下移优先级。
    pub const QUEUE_MOVE_DOWN: &str = "下移";
    /// 暂停队列。
    pub const QUEUE_PAUSE: &str = "暂停";
    /// 回填到编辑器。
    pub const QUEUE_REFILL: &str = "回填";
    /// 提级为热纠偏。
    pub const QUEUE_PROMOTE: &str = "提级纠偏";
    /// 撤回排队项。
    pub const QUEUE_WITHDRAW: &str = "撤回排队";

    /// 页脚左侧快捷投递提示。
    pub const FOOTER_HINT: &str = "Enter 发送 · Shift+Enter 换行";
    /// 回合投递方式分段组的无障碍标签。
    pub const FOOTER_MODE_ARIA: &str = "回合投递方式";

    // ---- 连接与状态微条 ----
    /// 离线重连微条标题。
    pub const OFFLINE_TITLE: &str = "正在重连守护进程";
    /// 离线重连微条说明。
    pub const OFFLINE_HINT: &str = "草稿与本轮队列已保留；恢复连接后可重试，诊断入口在底栏";

    // ---- 一体化 Agent · 模型 · 思考选择器 ----
    /// 选择器代理区标题。
    pub const PICKER_AGENT_SECTION: &str = "原生驱动";
    /// 选择器模型区标题。
    pub const PICKER_MODEL_SECTION: &str = "模型";
    /// 选择器思考区标题。
    pub const PICKER_THINKING_SECTION: &str = "思考强度";
    /// 不支持独立思考档位时的默认项。
    pub const PICKER_DEFAULT_THINKING: &str = "默认";
    /// 触发器无障碍标签。
    pub const PICKER_TRIGGER_ARIA: &str = "选择代理、模型与思考强度";
    /// 代理未声明可用模型。
    pub const PICKER_NO_MODELS: &str = "该代理未声明可用模型";
    /// 没有已安装的原生代理。
    pub const PICKER_NO_AGENTS: &str = "未检测到已安装的原生代理";

    /// 思考档位：低。
    pub const THINKING_LOW: &str = "低";
    /// 思考档位：中。
    pub const THINKING_MEDIUM: &str = "中";
    /// 思考档位：高。
    pub const THINKING_HIGH: &str = "高";
    /// 思考档位：极高。
    pub const THINKING_XHIGH: &str = "极高";
    /// 思考档位：最高。
    pub const THINKING_MAX: &str = "最高";

    // ---- 常驻权限与移交面板 ----
    /// 权限面板标题。
    pub const PERMISSION_MENU_TITLE: &str = "执行权限";
    /// 移交面板标题。
    pub const HANDOFF_MENU_TITLE: &str = "移交目标：代理 · 模型 · 思考强度";
    /// 无可用移交目标。
    pub const HANDOFF_NO_AGENT: &str = "没有检测到可用的原生代理";
    /// 移交目标未声明模型。
    pub const HANDOFF_NO_MODEL: &str = "未声明可用模型";
    /// 移交范围默认思考档位。
    pub const HANDOFF_DEFAULT_THINKING: &str = "默认";

    // ---- `+` 菜单 ----
    /// `+` 菜单标题。
    pub const PLUS_MENU_TITLE: &str = "添加上下文";
    /// 协议未提供该动作。
    pub const PLUS_PROTOCOL_MISSING: &str = "协议未提供";

    // ---- 补全弹层 ----
    /// `#` 补全空态标题。
    pub const AUTOCOMPLETE_HASH_UNAVAILABLE: &str = "文件索引尚未接通";
    /// `#` 补全空态说明。
    pub const AUTOCOMPLETE_HASH_HINT: &str =
        "右栏文件树接线后在此列出文件与符号；当前不伪造文件补全";
    /// 补全行的无障碍标签前缀。
    pub const AUTOCOMPLETE_ARIA: &str = "补全";
    /// `/` 补全浮层标题。
    pub const AUTOCOMPLETE_SLASH_TITLE: &str = "技能与命令";
    /// `@` 补全浮层标题。
    pub const AUTOCOMPLETE_AGENT_TITLE: &str = "跨代理移交";

    // ---- 底部遥测与会话统计浮层 ----
    /// 统计浮层标题。
    pub const STATS_TITLE: &str = "上下文与会话统计";
    /// 遥测空态读数。
    pub const STATS_EMPTY: &str = "暂无遥测数据";
    /// 遥测空态说明。
    pub const STATS_EMPTY_HINT: &str = "守护进程尚未下发遥测，显示为空态而非伪造数值";
    /// 展开「更多统计」。
    pub const STATS_MORE: &str = "更多统计";
    /// 收起「更多统计」。
    pub const STATS_LESS: &str = "收起更多统计";
    /// 统计浮层触发器无障碍标签。
    pub const STATS_ARIA: &str = "打开上下文与会话统计";
    /// 遥测行：轮次 / 步数。
    pub const ROW_TURNS_STEPS: &str = "轮次 / 步数";
    /// 遥测行：累计 Token。
    pub const ROW_TOTAL_TOKENS: &str = "累计 Token";
    /// 遥测行：API 参考费用。
    pub const ROW_API_COST: &str = "API 参考费用";
    /// 遥测行：平均速度。
    pub const ROW_AVG_SPEED: &str = "平均速度";
    /// 遥测行：峰值速度。
    pub const ROW_PEAK_SPEED: &str = "峰值速度";
    /// 遥测行：最近速度。
    pub const ROW_RECENT_SPEED: &str = "最近速度";
    /// 遥测行：缓存命中。
    pub const ROW_CACHE_HIT: &str = "缓存命中";
    /// 遥测行：缓存观察。
    pub const ROW_CACHE_NOTE: &str = "缓存观察";
    /// 遥测行：模型用时。
    pub const ROW_MODEL_TIME: &str = "模型用时";
    /// 遥测行：工具用时。
    pub const ROW_TOOL_TIME: &str = "工具用时";
    /// 遥测行：首 Token 延迟。
    pub const ROW_TTFT: &str = "首 Token 延迟";

    // ---- 内联状态与提示 ----
    /// 已发送。
    pub const STATUS_SENT: &str = "已发送";
    /// 等待守护进程确认。
    pub const STATUS_WAITING_ACK: &str = "请求已发送，等待守护进程确认";
    /// 空草稿不发送。
    pub const STATUS_EMPTY: &str = "输入为空，未发送";
    /// 无会话时不能发送。
    pub const STATUS_NO_SESSION: &str = "请先打开一个会话，再发送指令";
    /// 无会话时不能发送或停止。
    pub const STATUS_NO_SESSION_STOP: &str = "请先打开一个会话，再发送或停止";
    /// 无会话时不能切换权限。
    pub const STATUS_NO_SESSION_PERMISSION: &str = "请先打开一个会话，再切换权限";
    /// 准备期禁止重复提交。
    pub const STATUS_PREPARING: &str = "运行环境准备中，暂不能提交";
    /// 离线下发送被阻断。
    pub const STATUS_OFFLINE_SEND: &str = "守护进程未连接，指令未发出；草稿已保留";
    /// 离线下停止被阻断。
    pub const STATUS_OFFLINE_STOP: &str = "守护进程未连接，停止请求未发出";
    /// 离线下权限切换被阻断。
    pub const STATUS_OFFLINE_PERMISSION: &str = "守护进程未连接，权限未切换";
    /// 队列项回填完成。
    pub const STATUS_QUEUE_REFILLED: &str = "已回填待发任务";
    /// 队列项撤回请求已提交。
    pub const STATUS_WITHDRAW_REQUESTED: &str = "撤回排队请求已提交";
    /// 无可用 Git Diff 引用。
    pub const STATUS_NO_DIFF: &str = "当前会话没有可引用的 Git Diff";
    /// 已引用当前 Git Diff。
    pub const STATUS_DIFF_REFERENCED: &str = "已引用当前 Git Diff";
    /// 打开文件选择器失败前缀。
    pub const STATUS_PATH_PROMPT_FAILED: &str = "文件选择器打开失败：";
    /// 文件选择结果丢失前缀。
    pub const STATUS_PATH_RESULT_LOST: &str = "文件选择结果丢失：";
    /// 权限切换成功前缀。
    pub const STATUS_PERMISSION_CHANGED: &str = "权限已切换为 ";
    /// 权限切换失败前缀。
    pub const STATUS_PERMISSION_ROLLED_BACK: &str = "权限切换失败，已回滚为 ";
    /// 原档位缺失时的回滚文案。
    pub const STATUS_PERMISSION_PREVIOUS: &str = "原档位";
    /// 移交目标缺少可用模型前缀。
    pub const STATUS_HANDOFF_NO_MODEL: &str = "未声明可用模型，无法创建移交：";
    /// 移交目标缺少可接线动作前缀。
    pub const STATUS_PLUS_UNAVAILABLE: &str = "尚无可接线协议：";

    /// 无工作区绑定时的会话标签。
    pub const QUICK_CHAT_LABEL: &str = "快速对话";
    /// 文件选择器标题（文件）。
    pub const PICKER_PROMPT_FILES: &str = "选择上下文文件";
    /// 文件选择器标题（目录）。
    pub const PICKER_PROMPT_DIRS: &str = "选择工作区目录";
    /// 上下文标签移除的无障碍前缀。
    pub const CHIP_REMOVE_ARIA: &str = "移除上下文标签 ";
    /// 移交胶囊的无障碍标签。
    pub const CHIP_HANDOFF_ARIA: &str = "取消移交";
    /// 添加上下文按钮的无障碍标签。
    pub const PLUS_ARIA: &str = "添加上下文";
    /// 选择移交代理的无障碍标签。
    pub const HANDOFF_ARIA: &str = "选择移交代理";

    /// 已加入 `count` 个上下文标签。
    pub fn chips_added(count: usize) -> String {
        format!("已加入 {count} 个上下文标签")
    }

    /// 队列条标题（携带条数）。
    pub fn queue_title(count: usize) -> String {
        format!("{QUEUE_TITLE} ({count})")
    }

    /// 移交范围微开关的无障碍标签。
    pub fn handoff_scope_aria(label: &str, enabled: bool) -> String {
        format!(
            "移交范围：{label}，当前{}",
            if enabled { "已开启" } else { "已关闭" }
        )
    }

    /// 时长格式：`1分34秒`。
    pub fn duration_minutes_seconds(minutes: u64, seconds: u64) -> String {
        format!("{minutes}分{seconds}秒")
    }

    /// 时长格式：`34秒`。
    pub fn duration_seconds(seconds: u64) -> String {
        format!("{seconds}秒")
    }

    /// `lost-controls` 回退微提示（因切换代理或模型自动降级）。
    pub fn lost_controls(notice: &str) -> String {
        format!("已按新目标能力自动校准：{notice}")
    }
}

/// Wave E2 设置、弹窗与自动化文案。
pub mod wave_e2_text {
    pub(crate) const COMMIT_SUMMARY_PLACEHOLDER: &str = "提交简述（4~72 字）";
    pub(crate) const COMMIT_SCOPE_PLACEHOLDER: &str = "范围，例如 desktop";
    pub(crate) const SCHEDULE_NAME_PLACEHOLDER: &str = "调度名称";
    pub(crate) const SCHEDULE_VALUE_PLACEHOLDER: &str = "节奏取值";
    pub(crate) const SCHEDULE_AGENT_PLACEHOLDER: &str = "目标 agent";
    pub(crate) const SCHEDULE_PROMPT_PLACEHOLDER: &str = "触发指令";
    pub(crate) const GIT_WRITE_PROTOCOL_UNAVAILABLE: &str = "当前协议未声明 Git 写入能力。";

    pub(crate) const COMMIT_SCOPE_NONE: &str = "无范围";
    pub(crate) const SCHEDULE_INTERVAL: &str = "固定周期";
    pub(crate) const SCHEDULE_HEARTBEAT: &str = "空闲心跳";
    pub(crate) const SCHEDULE_INTERVAL_SECONDS: &str = "间隔秒数（60 ~ 2592000）";
    pub(crate) const SCHEDULE_CRON_EXAMPLE: &str = "cron 表达式，例如 0 3 * * *";
    pub(crate) const SCHEDULE_HEARTBEAT_SECONDS: &str = "心跳间隔秒数（30 ~ 2592000）";
    pub(crate) const SCHEDULE_CADENCE_REQUIRED: &str = "请填写调度节奏取值";
    pub(crate) const SCHEDULE_INTEGER_REQUIRED: &str = "间隔必须是整数秒";
    pub(crate) fn schedule_interval_invalid(error: impl std::fmt::Display) -> String {
        format!("间隔不在协议允许区间：{error}")
    }
    pub(crate) fn schedule_cron_invalid(error: impl std::fmt::Display) -> String {
        format!("cron 表达式非法：{error}")
    }
    pub(crate) fn schedule_name_invalid(error: impl std::fmt::Display) -> String {
        format!("名称非法：{error}")
    }
    pub(crate) fn schedule_total(first: impl std::fmt::Display) -> String {
        format!("共 {} 条调度定义", first)
    }
    pub(crate) const SCHEDULE_CREATE: &str = "新建调度";
    pub(crate) const SCHEDULE_EMPTY: &str = "当前工作区还没有调度定义";
    pub(crate) const SCHEDULE_ACTIVE: &str = "运行中";
    pub(crate) const SCHEDULE_DISABLED: &str = "已停用";
    pub(crate) const SCHEDULE_EXPIRED: &str = "已过期";
    pub(crate) fn schedule_timing(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
        third: impl std::fmt::Display,
    ) -> String {
        format!("{} · 下次 {}{}", first, second, third)
    }
    pub(crate) const SCHEDULE_UNPLANNED: &str = "未排期";
    pub(crate) fn schedule_last_run(first: impl std::fmt::Display) -> String {
        format!(" · 上次 {}", first)
    }
    pub(crate) const SCHEDULE_DISABLE: &str = "停用";
    pub(crate) const SCHEDULE_RESUME: &str = "恢复";
    pub(crate) const SCHEDULE_RUN_NOW: &str = "立即运行";
    pub(crate) const SCHEDULE_DELETE: &str = "删除";
    pub(crate) const SCHEDULE_CRON_TIMING: &str = "cron 的下三次运行时间由守护进程在创建后返回";
    pub(crate) fn schedule_expected_run(at: impl std::fmt::Display) -> String {
        format!("预计运行：{at}")
    }
    pub(crate) const SCHEDULE_SUBMIT: &str = "提交调度";
    pub(crate) fn schedule_every_seconds(every_seconds: impl std::fmt::Display) -> String {
        format!("每 {every_seconds} 秒")
    }
    pub(crate) fn schedule_heartbeat_seconds(every_seconds: impl std::fmt::Display) -> String {
        format!("心跳 {every_seconds} 秒")
    }
    pub(crate) const SECTION_APPEARANCE: &str = "外观与主题";
    pub(crate) const SECTION_FONTS: &str = "字体与排版";
    pub(crate) const SECTION_AGENTS: &str = "代理与路由器";
    pub(crate) const SECTION_WORKSPACE: &str = "工作区与 Git";
    pub(crate) const SECTION_SECURITY: &str = "安全与审批红线";
    pub(crate) const SECTION_REMOTE: &str = "移动遥控与配对";
    pub(crate) const SECTION_SHORTCUTS: &str = "快捷键与关于";
    pub(crate) const SETTING_THEME: &str = "主题模式";
    pub(crate) const SETTING_LOCALE: &str = "界面语言";
    pub(crate) const SETTING_ACCENT: &str = "主题强调色";
    pub(crate) const SETTING_DENSITY: &str = "界面密度";
    pub(crate) const SETTING_LINE_HEIGHT: &str = "正文行距";
    pub(crate) const SETTING_TIMESTAMPS: &str = "时间戳显示风格";
    pub(crate) const SETTING_PANEL_WIDTH: &str = "侧栏宽度重置";
    pub(crate) const SETTING_REDUCE_MOTION: &str = "减弱动效";
    pub(crate) const SETTING_UI_FONT: &str = "界面字体";
    pub(crate) const SETTING_UI_FONT_SIZE: &str = "UI 字号";
    pub(crate) const SETTING_CODE_FOLLOW: &str = "代码字体跟随界面字体";
    pub(crate) const SETTING_CODE_FONT: &str = "代码字体";
    pub(crate) const SETTING_CODE_FONT_SIZE: &str = "代码字号";
    pub(crate) const SETTING_TAB_SIZE: &str = "制表符宽度";
    pub(crate) const SETTING_LINE_NUMBERS: &str = "显示代码行号";
    pub(crate) const SETTING_WRAP: &str = "自动换行";
    pub(crate) const SETTING_LIGATURES: &str = "连字";
    pub(crate) const SETTING_ENVIRONMENT: &str = "协同与原生直连检测";
    pub(crate) const SETTING_PROBE_INTERVAL: &str = "后台健康探测间隔";
    pub(crate) const SETTING_COMPRESSION: &str = "上下文压缩建议阈值";
    pub(crate) const SETTING_CLI_HEALTH: &str = "原生代理健康清单";
    pub(crate) const SETTING_DEFAULT_BRANCH: &str = "默认基准分支";
    pub(crate) const SETTING_WORKTREE_LOCATION: &str = "隔离工作树创建目录规则";
    pub(crate) const SETTING_SHARED_CARGO: &str = "跨工作树共享 Rust 编译缓存";
    pub(crate) const SETTING_CLOSE_WARNING: &str = "关闭前未提交提醒";
    pub(crate) const SETTING_AUTO_CHECKPOINT: &str = "自动保存检查点";
    pub(crate) const SETTING_COMMIT_EMOJI: &str = "提交表情前缀";
    pub(crate) const SETTING_PERMISSION: &str = "默认权限档位";
    pub(crate) const SETTING_COMMAND_TIMEOUT: &str = "命令执行超时限制";
    pub(crate) const SETTING_REDACT_HOME: &str = "界面主目录脱敏折叠";
    pub(crate) const SETTING_REDLINE: &str = "高危破坏性命令只读锁";
    pub(crate) const SETTING_LAN: &str = "局域网直连服务";
    pub(crate) const SETTING_IDLE_LOCK: &str = "空闲自动锁定超时";
    pub(crate) const SETTING_PAIRING: &str = "二维码与 6 位动态配对码";
    pub(crate) const SETTING_DEVICES: &str = "已授权手机在线列表";
    pub(crate) const SETTING_SHORTCUTS: &str = "分类快捷键对照表";
    pub(crate) const SETTING_VERSIONS: &str = "版本与协议信息";
    pub(crate) const SETTING_ONBOARDING: &str = "重开新手三步引导";
    pub(crate) const SETTING_PALETTE: &str = "7 级色彩令牌自检表";
    pub(crate) const SETTING_RESET_ALL: &str = "恢复全部默认设置";
    pub(crate) const THEME_DARK: &str = "纯黑深色";
    pub(crate) const THEME_LIGHT: &str = "纯净浅色";
    pub(crate) const THEME_SYSTEM: &str = "跟随系统";
    pub(crate) const ACCENT_JADE: &str = "翡翠";
    pub(crate) const ACCENT_OCEAN: &str = "海洋";
    pub(crate) const ACCENT_VIOLET: &str = "紫罗兰";
    pub(crate) const ACCENT_AMBER: &str = "琥珀";
    pub(crate) const ACCENT_ROSE: &str = "玫瑰";
    pub(crate) const ACCENT_CYAN: &str = "青蓝";
    pub(crate) const ACCENT_CUSTOM: &str = "自定义";
    pub(crate) const DENSITY_COMPACT: &str = "紧凑";
    pub(crate) const DENSITY_COMFORTABLE: &str = "舒适";
    pub(crate) const DENSITY_STANDARD: &str = "标准";
    pub(crate) const DENSITY_RELAXED: &str = "宽松";
    pub(crate) const TIME_RELATIVE: &str = "相对时间";
    pub(crate) const TIME_ABSOLUTE: &str = "绝对时间";
    pub(crate) const WORKTREE_SIBLING: &str = "同级目录";
    pub(crate) const WORKTREE_CENTRAL: &str = "集中管理";
    pub(crate) const PERMISSION_PLAN: &str = "计划";
    pub(crate) const PERMISSION_READ: &str = "只读";
    pub(crate) const PERMISSION_ASK: &str = "询问";
    pub(crate) const PERMISSION_EDIT: &str = "自动编辑";
    pub(crate) const PERMISSION_FULL: &str = "完全访问";
    pub(crate) const SECONDS_15: &str = "15 秒";
    pub(crate) const SECONDS_30: &str = "30 秒";
    pub(crate) const SECONDS_60: &str = "60 秒";
    pub(crate) const ENVIRONMENT_MAGPIE_SHARED: &str = "Magpie 托管（共享路由）";
    pub(crate) const ENVIRONMENT_STANDALONE: &str = "原生独立直连";
    pub(crate) const ENVIRONMENT_UNKNOWN: &str = "场景未知";
    pub(crate) const DIAGNOSTICS_UNPROBED: &str = "尚未探测";
    pub(crate) const ENVIRONMENT_MODE_HINT: &str =
        "Magpie 已安装时走共享网关；缺失时无缝降级为原生目录扫描";
    pub(crate) const DIAGNOSTICS_RESCAN: &str = "重新探测";
    pub(crate) const PERSISTENCE_ONLY: &str = "仅配置持久化（待运行态接入）";
    pub(crate) const FONT_PREVIEW_ONLY: &str = "预览即时更新，其余界面待运行态接入";
    pub(crate) const COMPRESSION_HINT: &str = "当前协议没有压缩建议阈值的设置字段";
    pub(crate) const COMPRESSION_READ_ONLY: &str = "只读：暂无持久化字段";
    pub(crate) const DIAGNOSTICS_RESCAN_HINT: &str = "尚未探测：点击上方「重新探测」";
    pub(crate) const DIAGNOSTICS_CLI_EMPTY: &str = "未探测到任何原生 CLI";
    pub(crate) const VERSION_UNKNOWN: &str = "版本未知";
    pub(crate) const CLI_INSTALLED: &str = "已安装";
    pub(crate) const CLI_NOT_INSTALLED: &str = "未安装";
    pub(crate) const THEME_MODE_HINT: &str = "纯黑深色 / 纯净浅色 / 跟随系统";
    pub(crate) const LOCALE_HINT: &str = "可扩展语言注册表；点击切换并随偏好持久化";
    pub(crate) const ACCENT_CUSTOM_HINT: &str = "当前使用自定义强调色";
    pub(crate) const ACCENT_HEX_HINT: &str = "输入 #RRGGBB 后应用自定义强调色";
    pub(crate) const ACCENT_HEX_FORMAT: &str = "#RRGGBB";
    pub(crate) const ACCENT_HEX_INVALID: &str = "请输入 # 开头的 6 位十六进制色值";
    pub(crate) const ACCENT_HEX_APPLY: &str = "应用色值";
    pub(crate) const ACCENT_PRESET_HINT: &str = "6 款预设与 Web/移动端同源";
    pub(crate) const DENSITY_HINT: &str = "紧凑适合小屏与长列表";
    pub(crate) const PANEL_WIDTH_HINT: &str = "恢复设计令牌默认宽度";
    pub(crate) const RESET: &str = "重置";
    pub(crate) const REDUCE_MOTION_HINT: &str = "关闭主题过渡与位移动效，仅保留即时状态变化";
    pub(crate) const FONT_LXGW: &str = "霞鹜文楷";
    pub(crate) const FONT_SYSTEM_SANS: &str = "系统无衬线";
    pub(crate) const TAB_TWO_SPACES: &str = "2 空格";
    pub(crate) const TAB_FOUR_SPACES: &str = "4 空格";
    pub(crate) const UI_FONT_HINT: &str = "字体族改变会立即刷新全局排版配置";
    pub(crate) const UI_FONT_SIZE_HINT: &str = "12~17px，改动同时刷新窗口 rem 基准";
    pub(crate) const CODE_FOLLOWS_UI: &str = "代码样张使用界面字体族，代码字号仍可单独调节";
    pub(crate) const CODE_INDEPENDENT: &str = "独立选择代码字体，预览即时更新";
    pub(crate) const FOLLOW: &str = "跟随";
    pub(crate) const CODE_FOLLOW_DISABLED_HINT: &str = "当前已跟随界面字体";
    pub(crate) const FONT_PREVIEW_UI: &str = "界面样张  Soxu 工作台 Aa 0123";
    pub(crate) const FONT_PREVIEW_CODE: &str =
        "let message = \"你好，Soxu\";\nprintln!(\"{message}\");";
    pub(crate) const MINUTES_5: &str = "5 分钟";
    pub(crate) const MINUTES_15: &str = "15 分钟";
    pub(crate) const MINUTES_30: &str = "30 分钟";
    pub(crate) const IDLE_LOCK_HINT: &str = "移动端无操作超过该时长后自动锁定并重新验证";
    pub(crate) const PAIRING_SETTING_HINT: &str =
        "在配对弹窗中生成一次性载荷、查看倒计时并吊销设备";
    pub(crate) const OPEN_PAIRING: &str = "打开配对弹窗";
    pub(crate) const DEVICES_EMPTY: &str = "还没有已授权设备";
    pub(crate) const DEVICE_REVOKED: &str = "已吊销";
    pub(crate) const ONLINE: &str = "在线";
    pub(crate) const OFFLINE: &str = "离线";
    pub(crate) fn authorized_phone_list(
        online: impl std::fmt::Display,
        first: impl std::fmt::Display,
    ) -> String {
        format!("已授权手机在线列表（{online} / {} 在线）", first)
    }
    pub(crate) const SECONDS_120: &str = "120 秒";
    pub(crate) const SECONDS_300: &str = "300 秒";
    pub(crate) const TIME_UNLIMITED: &str = "无限制";
    pub(crate) const REDLINE_LOCKED: &str = "高危破坏性命令只读锁（不可关闭）";
    pub(crate) const REDLINE_HINT: &str =
        "删除、格式化、重置未合并提交等动作固定走审批票据与 Safety 快照，不提供偏好开关";
    pub(crate) const RESET_DEFAULTS: &str = "恢复默认";
    pub(crate) const SHORTCUT_RECORD_HINT: &str = "请选择未占用的主修饰键 + Shift + 字母";
    pub(crate) const SURFACE_INSET: &str = "最底层画布内嵌";
    pub(crate) const SURFACE_CANVAS: &str = "主画布";
    pub(crate) const SURFACE_SIDEBAR: &str = "侧栏/导航轨";
    pub(crate) const SURFACE_CARD: &str = "卡片与面板";
    pub(crate) const SURFACE_RAISED: &str = "浮起表面";
    pub(crate) const SURFACE_FLOATING: &str = "浮层与对话框";
    pub(crate) const SURFACE_TERMINAL: &str = "终端与命令输出";
    pub(crate) const SHORTCUT_GROUP_SEARCH: &str = "全局搜索";
    pub(crate) const SHORTCUT_GROUP_NAVIGATION: &str = "布局与导航";
    pub(crate) const SHORTCUT_GROUP_COMPOSER: &str = "输入舱与审阅";
    pub(crate) const SHORTCUT_SEARCH: &str = "打开全局搜索";
    pub(crate) const SHORTCUT_RESULT_MOVE: &str = "移动搜索结果选中项";
    pub(crate) const SHORTCUT_RESULT_GROUP: &str = "跳到相邻搜索分组";
    pub(crate) const SHORTCUT_TOGGLE_SIDEBAR: &str = "切换左侧栏";
    pub(crate) const SHORTCUT_TOGGLE_INSPECTOR: &str = "切换右侧检视器";
    pub(crate) const SHORTCUT_CYCLE_TABS: &str = "切换会话页签";
    pub(crate) const SHORTCUT_CLOSE_TAB: &str = "关闭当前会话页签";
    pub(crate) const SHORTCUT_SEND: &str = "发送或按当前模式投递";
    pub(crate) const SHORTCUT_NEWLINE: &str = "插入换行";
    pub(crate) const SHORTCUT_QUEUE: &str = "运行中将消息入队";
    pub(crate) const SHORTCUT_STEER: &str = "运行中纠偏";
    pub(crate) const SHORTCUT_INTERRUPT: &str = "运行中中断并投递";
    pub(crate) const SHORTCUT_REVIEW_TAB: &str = "切换检视器页签";
    pub(crate) const SHORTCUT_REVIEW_FILTER: &str = "聚焦检视器过滤框";
    pub(crate) const SHORTCUT_EXTRA_HINT: &str =
        "全局搜索默认快捷键始终可用；录制的附加键仅本次启动有效";
    pub(crate) const VERSIONS_HINT: &str = "桌面端与守护进程协议版本必须一致，否则握手会失败";
    pub(crate) fn desktop_version(first: impl std::fmt::Display) -> String {
        format!("桌面端 {}", first)
    }
    pub(crate) fn protocol_version(first: impl std::fmt::Display) -> String {
        format!("协议 v{}", first)
    }
    pub(crate) const ONBOARDING_REOPEN_HINT: &str = "清除本机完成标记后立即重新展示引导卡片";
    pub(crate) const ONBOARDING_REOPEN: &str = "重新引导";
    pub(crate) const PALETTE_SELF_CHECK_HINT: &str = "显示纯黑主题七级表面的令牌值";
    pub(crate) const PALETTE_EXPAND: &str = "展开色彩令牌";
    pub(crate) const PALETTE_COLLAPSE: &str = "收起色彩令牌";
    pub(crate) const RESET_ALL_HINT: &str = "保留当前界面语言，其余偏好回到设计默认值";
    pub(crate) const WORKSPACE_WRITE_HINT: &str =
        "以上开关只改偏好；实际写入仍需经过审批红线与票据校验";
    pub(crate) const SETTINGS_NO_MATCH: &str = "没有匹配的分区";
    pub(crate) const SETTINGS_TITLE: &str = "设置";
    pub(crate) const SETTINGS_CLOSE: &str = "关闭设置";
    pub(crate) const DIAGNOSTICS_COPY_EMPTY: &str = "暂无可复制的诊断";
    pub(crate) const DIAGNOSTICS_COPY_HINT: &str = "请先点击「重新探测」";
    pub(crate) const DIAGNOSTICS_COPIED: &str = "环境摘要已复制";
    pub(crate) const COMMIT_GATE_FAILED: &str = "提交门禁未通过";
    pub(crate) const COMMIT_GATE_HINT: &str = "请补齐简述、勾选文件并确保范围只含 [a-z0-9_/-]";
    pub(crate) const COMMIT_PLAN_STALE: &str = "提交计划已失效";
    pub(crate) const GIT_REPREVIEW_HINT: &str = "请重新生成预演后再执行";
    pub(crate) const REWIND_SELECT_FIRST: &str = "请先选择回退目标";
    pub(crate) const REWIND_PLAN_UNAVAILABLE: &str = "回退计划不可用";
    pub(crate) const REWIND_REPREVIEW_HINT: &str = "请重新生成回退计划";
    pub(crate) fn commit_first_line(first: impl std::fmt::Display) -> String {
        format!("首行：{}", first)
    }
    pub(crate) fn commit_file_count(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        format!("变更文件（{} / {} 已勾选）", first, second)
    }
    pub(crate) const COMMIT_FILES_EMPTY: &str =
        "右栏暂无可见变更：先在右栏 Diff 页签选择基准或刷新清单";
    pub(crate) const COMMIT_FIRST_LINE_GATE: &str = "首行格式";
    pub(crate) const COMMIT_SCOPE_GATE: &str = "范围合法";
    pub(crate) const COMMIT_PATH_GATE: &str = "无个人路径";
    pub(crate) const COMMIT_SECRET_GATE: &str = "密钥扫描";
    pub(crate) const COMMIT_FORMAT_HINT: &str = "范围仅允许 [a-z0-9_/-]；首行 4~72 字";
    pub(crate) const COMMIT_PLAN_IDLE: &str = "尚未生成提交计划：门禁通过后可预演";
    pub(crate) const COMMIT_PLAN_LOADING: &str = "正在生成提交计划…";
    pub(crate) fn commit_plan_identity(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
        third: impl std::fmt::Display,
    ) -> String {
        format!("计划 {} · 分支 {} · 父提交 {}", first, second, third)
    }
    pub(crate) fn plan_blocker(first: impl std::fmt::Display) -> String {
        format!("阻断：{}", first)
    }
    pub(crate) fn commit_plan_requirements(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        format!("提交校验：{} 个钩子 · 签名要求 {}", first, second)
    }
    pub(crate) const YES: &str = "是";
    pub(crate) const NO: &str = "否";
    pub(crate) fn commit_plan_expiry(first: impl std::fmt::Display) -> String {
        format!("计划有效期至 {}，过期需重新预演", first)
    }
    pub(crate) const COMMIT_PREVIEW_GATE_HINT: &str =
        "执行前必须先预演：预演会固化本计划的文件集合与提交消息摘要";
    pub(crate) const COMMIT_SELECTION_HINT: &str = "提交只影响勾选路径，未勾选的暂存变更保持原样";
    pub(crate) const COMMIT_PREVIEW: &str = "生成预演";
    pub(crate) const COMMIT_EXECUTE: &str = "立即提交";
    pub(crate) const DIAGNOSTICS_UNAVAILABLE: &str = "当前守护进程未提供环境诊断能力";
    pub(crate) const HISTORY_UNAVAILABLE: &str = "当前守护进程未提供原生历史能力";
    pub(crate) const CAPABILITY_HINT: &str =
        "请升级守护进程或等待连接恢复后重试；界面不会把未协商能力当作可用";
    pub(crate) const PAIRING_CLAIMED: &str = "配对已认领";
    pub(crate) const PAIRING_CLAIM_FAILED: &str = "认领配对失败";
    pub(crate) const HISTORY_UNGROUPED: &str = "未分组";
    pub(crate) const HISTORY_TURNS_UNAVAILABLE: &str = "协议未提供轮次数";
    pub(crate) const DIAGNOSTICS_METRICS: &str = "四项指标";
    pub(crate) const DIAGNOSTICS_MODE: &str = "环境模式";
    pub(crate) const DIAGNOSTICS_GATEWAY: &str = "网关探测";
    pub(crate) const DIAGNOSTICS_MCP: &str = "MCP 路由";
    pub(crate) const DIAGNOSTICS_SKILLS: &str = "Skill 路由";
    pub(crate) const CLI_HEALTH_MATRIX: &str = "双列健康矩阵";
    pub(crate) const ENV_PRESENCE: &str = "启动环境变量透视（仅显示是否设置）";
    pub(crate) const ENV_PRESENT: &str = "已设置";
    pub(crate) const ENV_ABSENT: &str = "未设置";
    pub(crate) const GIT_STATUS_LOADED: &str = "已读取 Git 操作状态";
    pub(crate) const GIT_STATUS_FAILED: &str = "读取 Git 操作状态失败";
    pub(crate) const GIT_TARGET_MISMATCH: &str = "守护进程返回的计划目标不匹配。请重新预演。";
    pub(crate) const COMMIT_STATS_UNKNOWN: &str = "行数未提供";
    pub(crate) const COMMIT_BODY_PLACEHOLDER: &str = "提交正文（可选）";
    pub(crate) const REWIND_SCOPE_CHECKPOINT: &str = "从检查点恢复工作树";
    pub(crate) const REWIND_SCOPE_SAFETY_TREE: &str = "从安全快照恢复工作树";
    pub(crate) const REWIND_SCOPE_SAFETY_INDEX: &str = "从安全快照恢复暂存区";
    pub(crate) const REWIND_SAFETY_ID: &str = "输入已有安全快照标识";
    pub(crate) fn commit_toggle_file(path: &str) -> String {
        format!("切换提交文件选择：{path}")
    }
    pub(crate) const INBOX_APPROVAL_PENDING: &str = "待审批";
    pub(crate) const INBOX_ANSWER_PENDING: &str = "待回答";
    pub(crate) const ALL: &str = "全部";
    pub(crate) const INBOX_APPROVAL: &str = "审批";
    pub(crate) const INBOX_QUESTION: &str = "提问";
    pub(crate) fn rewind_checkpoint_label(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        format!("Turn {} · {} 个文件", first, second)
    }
    pub(crate) const INBOX_TITLE: &str = "待处理分诊";
    pub(crate) fn unread_count(first: impl std::fmt::Display) -> String {
        format!("未读 {}", first)
    }
    pub(crate) const INBOX_EMPTY: &str = "当前过滤下没有待处理条目";
    pub(crate) const READ: &str = "已读";
    pub(crate) const UNREAD: &str = "未读";
    pub(crate) fn inbox_project_session(
        project: impl std::fmt::Display,
        session_id: impl std::fmt::Display,
    ) -> String {
        format!("{project} · 会话 {session_id}")
    }
    pub(crate) fn inbox_session(session_id: impl std::fmt::Display) -> String {
        format!("会话 {session_id}")
    }
    pub(crate) const INBOX_JUMP: &str = "跳转会话";
    pub(crate) const INBOX_MARK_READ: &str = "标为已读";
    pub(crate) const LAN_ADDRESS_REDACTED: &str = "内网地址已折叠";
    pub(crate) const ENVIRONMENT_MAGPIE: &str = "Magpie 托管";
    pub(crate) const PROBE_AVAILABLE: &str = "可用";
    pub(crate) const PROBE_MISSING: &str = "缺失";
    pub(crate) const PROBE_UNREADABLE: &str = "不可读";
    pub(crate) const PROBE_INVALID: &str = "格式非法";
    pub(crate) const PROBE_UNCHECKED: &str = "未检测";
    pub(crate) const DIAGNOSTICS_PRIVACY: &str = "只读 · 敏感键已脱敏 · 内网地址已折叠";
    pub(crate) const DIAGNOSTICS_TITLE: &str = "本机启动环境与路由";
    pub(crate) const DIAGNOSTICS_COPY: &str = "复制摘要";
    pub(crate) const DIAGNOSTICS_IDLE: &str = "尚未请求诊断";
    pub(crate) const DIAGNOSTICS_LOADING: &str = "正在探测本机环境…";
    pub(crate) fn gateway_reachable_latency(latency: impl std::fmt::Display) -> String {
        format!("网关可达 {latency}ms")
    }
    pub(crate) const GATEWAY_REACHABLE: &str = "网关可达";
    pub(crate) const GATEWAY_UNREACHABLE: &str = "网关不可达";
    pub(crate) const GATEWAY_UNCHECKED: &str = "网关未探测";
    pub(crate) fn mcp_counts(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        format!("MCP 共享 {} / 直连 {}", first, second)
    }
    pub(crate) fn skill_counts(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        format!("Skill 路由 {} / 直连 {}", first, second)
    }
    pub(crate) fn inspector_mcp_entries(mcp_label: impl std::fmt::Display) -> String {
        format!("MCP 服务清单：{mcp_label}")
    }
    pub(crate) fn inspector_skill_entries(label: impl std::fmt::Display) -> String {
        format!("Skill 路由表：{label}")
    }
    pub(crate) const THINKING_SUPPORT: &str = "思考档";
    pub(crate) const STEER_SUPPORT: &str = "热纠偏";
    pub(crate) const HISTORY_SUPPORT: &str = "历史可读";
    pub(crate) const HISTORY_TITLE: &str = "本机原生历史（只读）";
    pub(crate) const HISTORY_FETCH: &str = "读取最近 50 条";
    pub(crate) const CLI_CAPABILITY_MISSING: &str = "旧端未声明该能力";
    pub(crate) const HISTORY_IDLE: &str = "尚未读取原生历史";
    pub(crate) const HISTORY_LOADING: &str = "正在读取…";
    pub(crate) const HISTORY_EMPTY: &str = "没有可读的原生历史条目";
    pub(crate) fn environment_summary(first: impl std::fmt::Display) -> String {
        format!("环境：{}", first)
    }
    pub(crate) fn gateway_summary(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        format!("网关：{} / 延迟 {}ms", first, second)
    }
    pub(crate) const REACHABLE: &str = "可达";
    pub(crate) const UNREACHABLE: &str = "不可达";
    pub(crate) fn mcp_summary(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
        third: impl std::fmt::Display,
    ) -> String {
        format!("MCP：共享 {} / 直连 {} / 未知 {}", first, second, third)
    }
    pub(crate) fn skill_summary(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
        third: impl std::fmt::Display,
    ) -> String {
        format!("Skill：路由 {} / 直连 {} / 未知 {}", first, second, third)
    }
    pub(crate) const ONBOARDING_SKIP: &str = "跳过引导";
    pub(crate) const ONBOARDING_PREVIOUS: &str = "上一步";
    pub(crate) const ONBOARDING_MAGPIE: &str = "Magpie 已接管";
    pub(crate) const ONBOARDING_STANDALONE: &str = "未安装 Magpie · 原生直连";
    pub(crate) const ONBOARDING_CLI_EMPTY: &str =
        "未探测到已安装的原生 CLI（可稍后在设置第 3 分区重新探测）";
    pub(crate) const PAIRING_CODE: &str = "一次性配对码";
    pub(crate) const PAIRING_LOADING: &str = "正在申请配对载荷…";
    pub(crate) const PAIRING_QR_HINT: &str =
        "二维码图形待 Wave F 补齐；可输入 6 位码或粘贴 #offer= 链接";
    pub(crate) const PAIRING_REFRESH: &str = "重新生成";
    pub(crate) const PAIRING_LAN: &str = "局域网直连";
    pub(crate) const PAIRING_RELAY: &str = "加密中继";
    pub(crate) const PAIRING_LAN_HINT: &str = "同一局域网内直连，延迟最低；跨网段时请改用加密中继";
    pub(crate) const PAIRING_RELAY_HINT: &str =
        "经中继转发并端到端加密；首次握手会校验守护进程指纹";
    pub(crate) const PAIRING_SUBMIT: &str = "提交配对请求";
    pub(crate) const PAIRING_INPUT_HINT: &str = "输入 6 位码或粘贴 #offer= 链接后提交";
    pub(crate) fn paired_device_count(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        format!("已授权设备 {} 台 · 在线 {} 台", first, second)
    }
    pub(crate) const DEVICE_REVOKE: &str = "吊销";
    pub(crate) const MODAL_CLOSE: &str = "关闭对话框";
    pub(crate) const SEARCH_EMPTY: &str = "没有匹配结果";
    pub(crate) const REWIND_SAFETY_HINT: &str =
        "回退前服务端会先创建 Safety 快照；未阅读影响范围不得执行";
    pub(crate) const REWIND_SELECT: &str = "选择回退目标检查点";
    pub(crate) const REWIND_CHECKPOINT_IDLE: &str = "尚未加载检查点";
    pub(crate) const REWIND_CHECKPOINT_LOADING: &str = "正在加载检查点…";
    pub(crate) const REWIND_CHECKPOINT_EMPTY: &str = "本次会话还没有可用检查点";
    pub(crate) const REWIND_PLAN_IDLE: &str = "尚未预演：选择检查点后生成影响范围";
    pub(crate) const REWIND_PLAN_LOADING: &str = "正在生成回退计划…";
    pub(crate) fn rewind_worktree_count(first: impl std::fmt::Display) -> String {
        format!("工作树 {} 个文件", first)
    }
    pub(crate) fn rewind_index_count(first: impl std::fmt::Display) -> String {
        format!("暂存区 {} 个文件", first)
    }
    pub(crate) fn rewind_safety_size(first: impl std::fmt::Display) -> String {
        format!("安全快照 {} 字节", first)
    }
    pub(crate) fn rewind_plan_expiry(first: impl std::fmt::Display) -> String {
        format!("计划有效期至 {}", first)
    }
    pub(crate) const REWIND_ACKNOWLEDGED: &str = "已阅读影响范围";
    pub(crate) const REWIND_ACKNOWLEDGE: &str = "我已阅读影响范围";
    pub(crate) const REWIND_PREVIEW: &str = "生成回退计划";
    pub(crate) const REWIND_EXECUTE: &str = "执行回退";
    pub(crate) const REWIND_EXECUTION_HINT: &str =
        "执行采用预演返回的审批票据；失败会保留 Safety 快照供恢复";
    pub(crate) const SCHEDULE_FIELDS_REQUIRED: &str = "请填写名称、目标 agent 与触发指令";
    pub(crate) const QUICK_CHAT_CREATED: &str = "已新建快速对话";
    pub(crate) const SESSION_CREATED: &str = "已新建会话";
    pub(crate) const WORKBENCH_REFRESHED: &str = "已刷新工作台状态";
    pub(crate) const TURN_SUBMITTED: &str = "指令已交给守护进程";
    pub(crate) const TURN_STOP_REQUESTED: &str = "已请求停止当前回合";
    pub(crate) const SESSION_CAPABILITIES_CHANGED: &str = "会话能力已切换";
    pub(crate) const QUEUED_MESSAGE_CANCELLED: &str = "已取消待发任务";
    pub(crate) const QUEUED_MESSAGE_PROMOTED: &str = "待发任务已提级";
    pub(crate) const APPROVAL_SUBMITTED: &str = "审批决议已提交";
    pub(crate) const USER_INPUT_SUBMITTED: &str = "结构化回答已提交";
    pub(crate) const DIFF_LIST_REFRESHED: &str = "变更清单已刷新";
    pub(crate) const DIFF_PATCH_LOADED: &str = "文件补丁已读取";
    pub(crate) const FILES_LOADED: &str = "文件清单已加载";
    pub(crate) const SCRIPTS_REFRESHED: &str = "脚本清单已刷新";
    pub(crate) const SCRIPT_RUN_REQUESTED: &str = "脚本启动请求已提交";
    pub(crate) const SCRIPT_STOP_REQUESTED: &str = "脚本停止请求已提交";
    pub(crate) const TERMINAL_OPENED: &str = "终端会话已建立";
    pub(crate) const SCRIPT_STATUS_LOADED: &str = "脚本详情已读取";
    pub(crate) const TERMINAL_RESIZED: &str = "终端尺寸已同步";
    pub(crate) const TERMINAL_INPUT_SENT: &str = "终端输入已投递";
    pub(crate) const WORKSPACE_OPENED: &str = "工作区已打开";
    pub(crate) const DIAGNOSTICS_REFRESHED: &str = "启动环境诊断已刷新";
    pub(crate) const HISTORY_LOADED: &str = "原生历史已读取";
    pub(crate) const CHECKPOINTS_LOADED: &str = "检查点清单已加载";
    pub(crate) const REWIND_PLAN_CREATED: &str = "回退计划已生成";
    pub(crate) const REWIND_EXECUTED: &str = "回退已执行";
    pub(crate) const COMMIT_PLAN_CREATED: &str = "提交计划已生成";
    pub(crate) const COMMIT_EXECUTED: &str = "提交已执行";
    pub(crate) const PAIRING_OFFER_CREATED: &str = "配对载荷已生成";
    pub(crate) const DEVICE_REVOKE_DONE: &str = "设备已吊销";
    pub(crate) const SCHEDULE_CREATED: &str = "调度已创建";
    pub(crate) const SCHEDULE_UPDATED: &str = "调度已更新";
    pub(crate) const RPC_COMPLETED: &str = "请求已完成";
    pub(crate) const QUICK_CHAT_CREATE_FAILED: &str = "新建快速对话失败";
    pub(crate) const SESSION_CREATE_FAILED: &str = "新建会话失败";
    pub(crate) const WORKBENCH_REFRESH_FAILED: &str = "刷新工作台状态失败";
    pub(crate) const TURN_SUBMIT_FAILED: &str = "指令提交失败";
    pub(crate) const TURN_STOP_FAILED: &str = "停止回合失败";
    pub(crate) const SESSION_CAPABILITIES_FAILED: &str = "切换会话能力失败";
    pub(crate) const QUEUED_MESSAGE_CANCEL_FAILED: &str = "取消待发任务失败";
    pub(crate) const QUEUED_MESSAGE_PROMOTE_FAILED: &str = "提级待发任务失败";
    pub(crate) const APPROVAL_SUBMIT_FAILED: &str = "提交审批决议失败";
    pub(crate) const USER_INPUT_SUBMIT_FAILED: &str = "提交结构化回答失败";
    pub(crate) const DIFF_LIST_REFRESH_FAILED: &str = "刷新变更清单失败";
    pub(crate) const DIFF_PATCH_LOAD_FAILED: &str = "读取文件补丁失败";
    pub(crate) const FILES_LOAD_FAILED: &str = "加载文件清单失败";
    pub(crate) const SCRIPTS_REFRESH_FAILED: &str = "读取脚本清单失败";
    pub(crate) const SCRIPT_RUN_FAILED: &str = "启动脚本失败";
    pub(crate) const SCRIPT_STOP_FAILED: &str = "停止脚本失败";
    pub(crate) const TERMINAL_OPEN_FAILED: &str = "打开终端失败";
    pub(crate) const SCRIPT_STATUS_LOAD_FAILED: &str = "读取脚本详情失败";
    pub(crate) const TERMINAL_RESIZE_FAILED: &str = "调整终端尺寸失败";
    pub(crate) const TERMINAL_OPERATION_FAILED: &str = "终端操作失败";
    pub(crate) const WORKSPACE_OPEN_FAILED: &str = "打开工作区失败";
    pub(crate) const DIAGNOSTICS_REFRESH_FAILED: &str = "读取启动环境诊断失败";
    pub(crate) const HISTORY_LOAD_FAILED: &str = "读取原生历史失败";
    pub(crate) const CHECKPOINTS_LOAD_FAILED: &str = "加载检查点失败";
    pub(crate) const REWIND_PLAN_FAILED: &str = "生成回退计划失败";
    pub(crate) const REWIND_EXECUTE_FAILED: &str = "执行回退失败";
    pub(crate) const COMMIT_PLAN_FAILED: &str = "生成提交计划失败";
    pub(crate) const COMMIT_EXECUTE_FAILED: &str = "执行提交失败";
    pub(crate) const PAIRING_OFFER_FAILED: &str = "生成配对载荷失败";
    pub(crate) const DEVICE_REVOKE_FAILED: &str = "吊销设备失败";
    pub(crate) const SCHEDULE_CREATE_FAILED: &str = "创建调度失败";
    pub(crate) const SCHEDULE_UPDATE_FAILED: &str = "更新调度失败";
    pub(crate) const RPC_FAILED: &str = "请求失败";
    pub(crate) fn requests_interrupted(reason: impl std::fmt::Display) -> String {
        format!("在途请求已中止：{reason}")
    }
    pub(crate) const RPC_INTERRUPTED_HINT: &str =
        "等待连接恢复后重试；界面不会把这些请求显示为已完成";

    // ── R1b：配对二维码示意区、认领门控与引导持久化反馈 ──
    pub(crate) const PAIRING_QR_TITLE: &str = "扫码配对";
    pub(crate) const PAIRING_QR_MATRIX_HINT: &str =
        "同源矢量示意码；手机输入下方一次性载荷或 6 位码即可认领";
    pub(crate) const PAIRING_OFFER_PAYLOAD: &str = "一次性载荷";
    pub(crate) const PAIRING_CLAIM_PENDING: &str = "正在认领配对…";
    pub(crate) const PAIRING_CLAIM_PENDING_HINT: &str =
        "上一笔认领仍在处理中，等回包后再提交，避免重复登记同一凭据";
    pub(crate) const PAIRING_CLAIM_OFFLINE_HINT: &str = "离线状态无法认领配对，请先连接守护进程";
    pub(crate) fn pairing_claimed_device(name: impl std::fmt::Display) -> String {
        format!("配对已认领，登记设备：{name}")
    }
    pub(crate) const PAIRING_CLAIM_ACK_MISSING: &str =
        "认领回包不是 `PairingClaimed`，无法确认是否已登记设备；请刷新设备列表后重试";
    pub(crate) const DEVICE_REVOKE_OFFLINE_HINT: &str = "离线状态无法吊销设备";
    pub(crate) const DEVICE_REVOKE_BUSY_HINT: &str = "该设备正在吊销，完成后会刷新列表";
    pub(crate) const ONBOARDING_PERSIST_FAILED: &str =
        "引导完成标记写入失败，下次启动会再次提示；可稍后在设置里重开引导";
    pub(crate) const ONBOARDING_RESET_FAILED: &str =
        "清除引导完成标记失败，重开引导仅在本次进程生效";
    pub(crate) const ONBOARDING_PROJECT_HINT: &str = "选择一种方式把 Git 项目接入 Soxu";
    pub(crate) const ONBOARDING_PROJECT_PICK: &str = "选择本地目录";
    pub(crate) const ONBOARDING_PROJECT_CLONE: &str = "克隆 GitHub 仓库";
    pub(crate) const ONBOARDING_PROJECT_INIT: &str = "新建并初始化 Git 仓库";
    pub(crate) const ONBOARDING_PROJECT_UNAVAILABLE: &str = "离线或未协商工作区能力时不可用";
    pub(crate) const ONBOARDING_PAIRING_HINT: &str =
        "在配对弹窗生成二维码与 6 位码后，手机扫码即可遥控本机会话";
    pub(crate) const ONBOARDING_PAIRING_CODE_EMPTY: &str = "尚未生成配对码；打开配对弹窗即可生成";
    pub(crate) fn onboarding_pairing_code(code: impl std::fmt::Display) -> String {
        format!("当前配对码：{code}")
    }

    // ── R1b：原生历史只读边界与诊断降级提示 ──
    pub(crate) const HISTORY_RESUME: &str = "原位续接";
    pub(crate) const HISTORY_FORK: &str = "分叉为新会话";
    pub(crate) const HISTORY_WRITE_UNAVAILABLE: &str =
        "当前协议未提供原生历史写入（续接/分叉）能力，此处只读展示";
    pub(crate) const HISTORY_READ_ONLY: &str = "只读";

    // ── R1b：调度第 6 个 RPC、能力门控与模板 ──
    pub(crate) const SCHEDULE_EDIT: &str = "编辑";
    pub(crate) const SCHEDULE_SECTION_TIMED: &str = "定时调度";
    pub(crate) const SCHEDULE_SECTION_HEARTBEAT: &str = "空闲心跳";
    pub(crate) const SCHEDULE_TEMPLATE_TITLE: &str = "从模板开始";
    pub(crate) const SCHEDULE_TEMPLATE_NIGHTLY: &str = "每日夜间整理";
    pub(crate) const SCHEDULE_TEMPLATE_WEEKLY: &str = "每周依赖巡检";
    pub(crate) const SCHEDULE_TEMPLATE_IDLE: &str = "空闲心跳自检";
    pub(crate) const SCHEDULE_TEMPLATE_NIGHTLY_PROMPT: &str = "整理昨日变更并输出待办清单";
    pub(crate) const SCHEDULE_TEMPLATE_WEEKLY_PROMPT: &str = "巡检依赖更新与安全公告";
    pub(crate) const SCHEDULE_TEMPLATE_IDLE_PROMPT: &str = "空闲时自检构建与测试状态";
    pub(crate) const SCHEDULE_CAPABILITY_MISSING: &str = "旧端未声明调度能力，新建与提交已禁用";
    pub(crate) const SCHEDULE_HEARTBEAT_MISSING: &str = "旧端未声明心跳能力，空闲心跳栏不可新建";
    pub(crate) const SCHEDULE_RUN_LOG_UNAVAILABLE: &str =
        "协议未提供运行历史与未读失败计数，此处只展示最近一次时间";
    pub(crate) const SCHEDULE_UPDATE_HINT: &str = "正在修改已有调度，保存后立即生效";

    // ── R1b：分诊分组与批量已读 ──
    pub(crate) const INBOX_ALL_READ: &str = "全部标为已读";
    pub(crate) const INBOX_ATTENTION_UNAVAILABLE: &str =
        "协议未提供失败/需关注聚合字段，此处只列待审批与待回答";
    pub(crate) const INBOX_UNGROUPED: &str = "未归组";
}

/// 右栏检视器（Wave E1 `#359`）用户可见文案的唯一来源。
///
/// 渲染文件与状态机只引用本模块常量/函数，不写裸中文字面量：
/// `scripts/verify-gui-hygiene.ps1` 会把渲染文件里的裸中文、Unicode 占位图标与
/// `text_ghost` 业务文案判为违例，本模块是唯一豁免点（与 [`text`] 同一策略）。
/// 待 `design-system/soxu/i18n/*.json` 解冻后再整体迁入生成物。
pub mod right_panel_text {
    // ---- 页签与面板 ----
    /// 页签：变更对比。
    pub const TAB_DIFF: &str = "变更对比";
    /// 页签：产物。
    pub const TAB_ARTIFACT: &str = "产物";
    /// 页签：工作区文件。
    pub const TAB_FILES: &str = "工作区文件";
    /// 页签：脚本。
    pub const TAB_SCRIPTS: &str = "脚本";
    /// 页签：终端。
    pub const TAB_TERMINAL: &str = "终端";
    /// 页签头无障碍角色名。
    pub const TAB_LIST_ARIA: &str = "检视器页签";
    /// 右栏根区域无障碍名。
    pub const PANEL_ARIA: &str = "工作区检视器";
    /// 行的陈旧提示（清单刚更新）。
    pub const ROW_STALE: &str = "该行已不在当前清单中（清单刚更新）";

    // ---- 通用控件 ----
    /// 重试。
    pub const COMMON_RETRY: &str = "重试";
    /// 刷新。
    pub const COMMON_REFRESH: &str = "刷新";
    /// 关闭。
    pub const COMMON_CLOSE: &str = "关闭";
    /// 确认。
    pub const COMMON_CONFIRM: &str = "确认";
    /// 取消。
    pub const COMMON_CANCEL: &str = "取消";
    /// 复制。
    pub const COMMON_COPY: &str = "复制";
    /// 提交（打开提交模态）。
    pub const COMMIT_ACTION: &str = "提交";
    /// 条目计数徽标：`N 项`。
    pub fn item_count(count: usize) -> String {
        format!("{count} 项")
    }

    // ---- Diff 基准与视图形态 ----
    /// 基准：未提交改动。
    pub const DIFF_BASE_UNCOMMITTED: &str = "未提交改动";
    /// 基准：对比某个引用。
    pub fn diff_base_ref(reference: &str) -> String {
        format!("对比 {reference}")
    }
    /// 基准：对比某个检查点。
    pub fn diff_base_checkpoint(id: &str) -> String {
        format!("对比检查点 {id}")
    }
    /// 基准下拉的无障碍名。
    pub const DIFF_BASE_ARIA: &str = "Diff 基准选择";
    /// 基准下拉的标签。
    pub const DIFF_BASE_LABEL: &str = "对比基准";
    /// 检查点候选的分组标题。
    pub const DIFF_BASE_GROUP_CHECKPOINTS: &str = "检查点";
    /// 检查点清单尚未读取。
    pub const CKPT_IDLE: &str = "尚未读取检查点";
    /// 检查点清单读取中。
    pub const CKPT_LOADING: &str = "正在读取检查点";
    /// 检查点清单不可用。
    pub const CKPT_UNAVAILABLE: &str = "检查点清单不可用";
    /// 会话还没有检查点。
    pub const CKPT_EMPTY: &str = "该会话还没有检查点";
    /// 检查点候选标签：`#4 · 86 文件`。
    pub fn ckpt_item(turn: u32, files: u32) -> String {
        format!("#{turn} · {files} 文件")
    }
    /// 检查点对比概览标题。
    pub const CKPT_COMPARE_TITLE: &str = "检查点对比";
    /// 检查点对比摘要：`86 文件 +120 -32`。
    pub fn ckpt_compare_summary(files: usize, added: u32, deleted: u32) -> String {
        format!("{files} 文件 +{added} -{deleted}")
    }
    /// 检查点对比覆盖不完整。
    pub const CKPT_COMPARE_INCOMPLETE: &str = "对比覆盖不完整，仅展示已覆盖范围";
    /// 检查点对比未展开（只统计已覆盖文件）。
    pub const CKPT_COMPARE_IDLE: &str = "选定检查点后展示与最新检查点的差异概览";

    /// 视图形态：单栏。
    pub const DIFF_MODE_UNIFIED: &str = "单栏";
    /// 视图形态：双栏。
    pub const DIFF_MODE_SPLIT: &str = "双栏";
    /// 窄面板强制回落单栏的提示。
    pub const DIFF_SPLIT_NARROW: &str = "面板宽度不足 480px，已自动切回单栏";
    /// 双栏左右两侧的列标题。
    pub const DIFF_SPLIT_OLD: &str = "旧";
    /// 双栏右侧列标题。
    pub const DIFF_SPLIT_NEW: &str = "新";

    /// 差异过长截断提示。
    pub fn diff_truncated(lines: usize) -> String {
        format!("差异过长，仅显示前 {lines} 行")
    }

    // ---- Diff 文件行与空态 ----
    /// 空态：尚未读取变更。
    pub const DIFF_IDLE_TITLE: &str = "尚未读取变更";
    /// 空态说明。
    pub const DIFF_IDLE_DESC: &str = "进入右栏或点刷新后会向守护进程请求工作树差异";
    /// 空态修复建议。
    pub const DIFF_IDLE_HINT: &str = "确认已选中工作区会话后点刷新";
    /// 加载态标题。
    pub const DIFF_LOADING_TITLE: &str = "正在读取变更";
    /// 加载态说明。
    pub const DIFF_LOADING_DESC: &str = "工作树差异在后台线程读取，界面保持可交互";
    /// 失败态标题。
    pub const DIFF_FAILED_TITLE: &str = "变更不可用";
    /// 能力缺失态标题。
    pub const DIFF_UNAVAILABLE_TITLE: &str = "守护进程未开启变更读取";
    /// 无变更态标题。
    pub const DIFF_EMPTY_TITLE: &str = "暂无变更";
    /// 无变更态说明。
    pub const DIFF_EMPTY_DESC: &str = "工作树与所选基准一致";
    /// 失败态修复建议。
    pub const DIFF_FAIL_HINT: &str = "重试一次；若持续失败请查看守护进程日志中的 request_id";
    /// 过滤无结果标题。
    pub const DIFF_FILTERED_TITLE: &str = "没有匹配的文件";
    /// 过滤无结果说明。
    pub const DIFF_FILTERED_DESC: &str = "调整 / 过滤词，或清空后查看全部变更";
    /// 行统计：二进制。
    pub const DIFF_STAT_BINARY: &str = "二进制";
    /// 行统计：服务端未给出。
    pub const DIFF_STAT_UNAVAILABLE: &str = "统计不可用";

    // ---- 单文件补丁态 ----
    /// 空态：选择文件。
    pub const PATCH_IDLE_TITLE: &str = "选择一个文件查看补丁";
    /// 空态说明。
    pub const PATCH_IDLE_DESC: &str = "上方清单里的文件行可用鼠标点击或用方向键选择";
    /// 加载态标题。
    pub const PATCH_LOADING_TITLE: &str = "正在读取补丁";
    /// 加载态说明。
    pub const PATCH_LOADING_DESC: &str = "单文件统一 patch 在后台读取，界面保持可交互";
    /// 失败态标题。
    pub const PATCH_FAILED_TITLE: &str = "补丁不可用";
    /// 能力缺失态标题。
    pub const PATCH_UNAVAILABLE_TITLE: &str = "守护进程未开启补丁读取";
    /// 就绪态标题（仅调试断言路径使用）。
    pub const PATCH_READY_TITLE: &str = "补丁已就绪";
    /// 就绪态不应进入空态卡片的调试断言。
    pub const PATCH_READY_DEBUG: &str = "Ready 不应走空态卡片";

    /// 跳过原因：预算。
    pub const SKIP_BUDGET_TITLE: &str = "补丁超出单文件预算";
    /// 跳过原因说明：预算。
    pub const SKIP_BUDGET_DESC: &str =
        "服务端不会返回半份补丁：请在编辑器或终端中查看该文件的完整差异";
    /// 跳过原因：二进制。
    pub const SKIP_BINARY_TITLE: &str = "二进制文件";
    /// 跳过原因说明：二进制。
    pub const SKIP_BINARY_DESC: &str = "Git 判定为二进制，行文本没有意义；请在外部工具中比较";
    /// 跳过原因：无差异。
    pub const SKIP_UNCHANGED_TITLE: &str = "该文件没有差异";
    /// 跳过原因说明：无差异。
    pub const SKIP_UNCHANGED_DESC: &str =
        "该路径在当前基准与工作树之间完全一致；换个基准或选中其他文件";
    /// 跳过原因：编码。
    pub const SKIP_ENCODING_TITLE: &str = "补丁含非 UTF-8 字节";
    /// 跳过原因说明：编码。
    pub const SKIP_ENCODING_DESC: &str =
        "无法作为行文本安全搬运：请用支持原始字节差异的工具打开该文件";

    // ---- Files 页签 ----
    /// 符号链接不可打开。
    pub const FILE_BLOCKED_SYMLINK: &str = "符号链接只标记，不跟随、不展开";
    /// 子模块不可打开。
    pub const FILE_BLOCKED_SUBMODULE: &str = "子模块（gitlink）只标记，不递归";
    /// 目录需要展开。
    pub const FILE_BLOCKED_DIR: &str = "目录需要展开而不是打开";
    /// 被忽略徽标。
    pub const FILE_IGNORED_BADGE: &str = "忽略";
    /// 截断原因：条目预算。
    pub const FILE_INCOMPLETE_ENTRY: &str = "条目数达上限";
    /// 截断原因：深度预算。
    pub const FILE_INCOMPLETE_DEPTH: &str = "深度达上限";
    /// 截断原因：字节预算。
    pub const FILE_INCOMPLETE_BYTES: &str = "路径字节达上限";
    /// 截断原因：路径不可表示。
    pub const FILE_INCOMPLETE_PATH: &str = "存在无法表示为目标平台路径的条目";
    /// 截断提示标题。
    pub const FILES_TRUNCATED_TITLE: &str = "文件清单已截断";
    /// 截断提示说明。
    pub fn files_truncated_desc(reasons: &str, entries: u32, mib: u64, depth: u32) -> String {
        format!("{reasons}（服务端上限 {entries} 条 / {mib} MiB / 深度 {depth}）")
    }
    /// 截断提示修复建议。
    pub const FILES_TRUNCATED_HINT: &str = "展开具体目录按前缀重新加载，或清理未跟踪文件后刷新";
    /// 空态：尚未载入。
    pub const FILES_IDLE_TITLE: &str = "尚未载入文件树";
    /// 空态说明。
    pub const FILES_IDLE_DESC: &str = "工作区文件清单由守护进程按 Git 索引枚举，尚未发起请求";
    /// 空态修复建议。
    pub const FILES_IDLE_HINT: &str = "切到「工作区文件」页签会立即请求一次；也可点刷新";
    /// 能力缺失标题。
    pub const FILES_UNAVAILABLE_TITLE: &str = "守护进程未开启文件清单";
    /// 失败标题。
    pub const FILES_FAILED_TITLE: &str = "文件清单不可用";
    /// 加载态标题。
    pub const FILES_LOADING_TITLE: &str = "正在读取文件树";
    /// 加载态说明。
    pub const FILES_LOADING_DESC: &str = "按 Git 索引枚举工作区文件，界面保持可交互";
    /// 过滤无结果标题。
    pub const FILES_FILTERED_TITLE: &str = "没有匹配的文件";
    /// 过滤无结果说明。
    pub const FILES_FILTERED_DESC: &str = "调整 / 过滤词后重试";
    /// 空工作区标题。
    pub const FILES_EMPTY_TITLE: &str = "工作区没有可枚举文件";
    /// 空工作区说明。
    pub const FILES_EMPTY_DESC: &str = "Git 索引与未跟踪清单均为空；被忽略项默认不列出";

    // ---- Scripts 页签 ----
    /// 运行态：排队中。
    pub const SCRIPT_QUEUED: &str = "排队中";
    /// 运行态：运行中。
    pub const SCRIPT_RUNNING: &str = "运行中";
    /// 运行态：停止中。
    pub const SCRIPT_STOPPING: &str = "停止中";
    /// 运行态：已退出。
    pub const SCRIPT_EXITED: &str = "已退出";
    /// 运行态：失败。
    pub const SCRIPT_FAILED: &str = "失败";
    /// 运行态：已取消。
    pub const SCRIPT_CANCELLED: &str = "已取消";
    /// 运行态：尚未运行。
    pub const SCRIPT_NOT_RUNNING: &str = "未运行";
    /// 运行态：等待服务端确认。
    pub const SCRIPT_PENDING_ACK: &str = "等待服务端确认";
    /// 风险：低。
    pub const RISK_LOW: &str = "低";
    /// 风险：中。
    pub const RISK_MEDIUM: &str = "中";
    /// 风险：高。
    pub const RISK_HIGH: &str = "高";
    /// 风险：严重。
    pub const RISK_CRITICAL: &str = "严重";
    /// 风险徽标：`风险 高`。
    pub fn risk_badge(label: &str) -> String {
        format!("风险 {label}")
    }
    /// 风险等级：`高 级`。
    pub fn risk_level(label: &str) -> String {
        format!("{label} 级")
    }
    /// 工作目录：工作区根。
    pub const SCRIPT_WORKDIR_ROOT: &str = "工作区根目录";
    /// 工作目录：子目录。
    pub fn script_workdir_sub(relative: &str) -> String {
        format!("子目录 {relative}")
    }
    /// 生命周期相位与快照状态不一致的调试断言。
    pub const SCRIPT_PHASE_MISMATCH: &str = "生命周期相位与快照状态必须一致";
    /// 启动确认标题。
    pub fn script_confirm_start(name: &str) -> String {
        format!("确认启动「{name}」？")
    }
    /// 启动确认正文。
    pub fn script_confirm_start_detail(risk: &str, workdir: &str, command: &str) -> String {
        format!(
            "风险等级：{risk}；工作目录：{workdir}；命令：{command}。高风险脚本会真实执行本地程序，可能修改文件或占用端口，请确认脚本内容可信。"
        )
    }
    /// 强制停止确认标题。
    pub fn script_confirm_force(name: &str) -> String {
        format!("强制停止「{name}」？")
    }
    /// 强制停止确认正文。
    pub const SCRIPT_CONFIRM_FORCE_DETAIL: &str = "强制停止会立即终止整个进程树，不再等待温和退出；未落盘的输出与临时文件可能丢失，服务端口会立刻断开。";
    /// 空态：尚未读取清单。
    pub const SCRIPT_EMPTY_IDLE_TITLE: &str = "尚未读取脚本清单";
    /// 空态说明。
    pub const SCRIPT_EMPTY_IDLE_DESC: &str = "切到「脚本」页签会自动读取工作区的 paseo.json";
    /// 空态修复建议。
    pub const SCRIPT_EMPTY_IDLE_HINT: &str = "选中工作区后点刷新";
    /// 加载态标题。
    pub const SCRIPT_EMPTY_LOADING_TITLE: &str = "正在读取脚本清单";
    /// 加载态说明。
    pub const SCRIPT_EMPTY_LOADING_DESC: &str = "清单在后台读取，界面保持可交互";
    /// 失败标题。
    pub const SCRIPT_EMPTY_FAILED_TITLE: &str = "脚本清单不可用";
    /// 能力缺失标题。
    pub const SCRIPT_EMPTY_UNAVAILABLE_TITLE: &str = "守护进程未开启脚本能力";
    /// 权限不足标题。
    pub const SCRIPT_EMPTY_DENIED_TITLE: &str = "当前权限不足以运行脚本";
    /// 清单为空标题。
    pub const SCRIPT_EMPTY_NONE_TITLE: &str = "该工作区没有受管脚本";
    /// 未找到清单标题。
    pub const SCRIPT_EMPTY_NO_MANIFEST_TITLE: &str = "未找到 paseo.json";
    /// 清单里没有可运行脚本。
    pub fn script_manifest_empty(manifest: &str) -> String {
        format!("{manifest} 里没有声明可运行的脚本")
    }
    /// 未找到清单的修复建议。
    pub const SCRIPT_EMPTY_NO_MANIFEST_HINT: &str =
        "在工作区根目录的 paseo.json 中声明 scripts（程序 + 固定参数 + 风险等级），保存后点刷新";
    /// 退出码徽标。
    pub fn script_exit_code(code: i32) -> String {
        format!("退出码 {code}")
    }
    /// 退出码未知。
    pub const SCRIPT_EXIT_UNKNOWN: &str = "退出码未知";
    /// 耗时徽标。
    pub fn script_duration(text: &str) -> String {
        format!("耗时 {text}")
    }
    /// 耗时未知。
    pub const SCRIPT_DURATION_UNKNOWN: &str = "耗时未知";
    /// 时长：`34秒`。
    pub fn duration_seconds(seconds: u64) -> String {
        format!("{seconds}秒")
    }
    /// 时长：`1分34秒`。
    pub fn duration_minutes_seconds(minutes: u64, seconds: u64) -> String {
        format!("{minutes}分{seconds}秒")
    }
    /// 时长：`850毫秒`。
    pub fn duration_millis(millis: u64) -> String {
        format!("{millis}毫秒")
    }
    /// 脚本详情标题。
    pub const SCRIPT_DETAIL_TITLE: &str = "脚本详情（只读）";
    /// 详情字段：脚本。
    pub const SCRIPT_FIELD_NAME: &str = "脚本";
    /// 详情字段：命令。
    pub const SCRIPT_FIELD_COMMAND: &str = "命令";
    /// 详情字段：风险。
    pub const SCRIPT_FIELD_RISK: &str = "风险";
    /// 详情字段：工作目录。
    pub const SCRIPT_FIELD_WORKDIR: &str = "工作目录";
    /// 详情字段：类型。
    pub const SCRIPT_FIELD_KIND: &str = "类型";
    /// 详情：常驻服务。
    pub const SCRIPT_KIND_SERVICE: &str = "常驻服务";
    /// 详情：一次性。
    pub const SCRIPT_KIND_ONESHOT: &str = "一次性";
    /// 详情字段：超时。
    pub const SCRIPT_FIELD_TIMEOUT: &str = "超时";
    /// 常驻脚本没有超时。
    pub const SCRIPT_TIMEOUT_NONE: &str = "无（常驻）";
    /// 超时秒数。
    pub fn script_timeout_seconds(seconds: u64) -> String {
        format!("{seconds} 秒")
    }
    /// 详情字段：运行 ID。
    pub const SCRIPT_FIELD_RUN_ID: &str = "运行 ID";
    /// 详情字段：状态。
    pub const SCRIPT_FIELD_STATE: &str = "状态";
    /// 详情字段：退出码。
    pub const SCRIPT_FIELD_EXIT_CODE: &str = "退出码";
    /// 退出码未知（详情）。
    pub const SCRIPT_EXIT_CODE_UNKNOWN: &str = "未知（未退出或未上报）";
    /// 耗时未知（详情）。
    pub const SCRIPT_DURATION_UNKNOWN_DETAIL: &str = "未知（未结束）";
    /// 详情字段：耗时。
    pub const SCRIPT_FIELD_DURATION: &str = "耗时";
    /// 详情字段：运行。
    pub const SCRIPT_FIELD_RUN: &str = "运行";
    /// 详情：尚未运行。
    pub const SCRIPT_RUN_NONE: &str = "尚未运行";
    /// 详情读取失败。
    pub const SCRIPT_DETAIL_ERROR: &str = "详情读取失败";
    /// 详情行无障碍名。
    pub fn script_detail_aria(name: &str) -> String {
        format!("查看脚本{name}详情")
    }
    /// 动作：详情。
    pub const SCRIPT_ACTION_DETAIL: &str = "详情";
    /// 动作：温和停止。
    pub const SCRIPT_ACTION_STOP: &str = "温和停止";
    /// 动作：强制停止。
    pub const SCRIPT_ACTION_FORCE_STOP: &str = "强制停止";
    /// 动作：启动。
    pub const SCRIPT_ACTION_RUN: &str = "启动";
    /// 过滤无结果标题。
    pub const SCRIPT_FILTERED_TITLE: &str = "没有匹配的脚本";
    /// 过滤无结果说明。
    pub const SCRIPT_FILTERED_DESC: &str = "按名称或标识过滤。清空后可查看全部脚本。";

    // ---- Terminal 页签 ----
    /// 状态：未连接。
    pub const TERM_STATUS_IDLE: &str = "未连接";
    /// 状态：正在打开。
    pub const TERM_STATUS_OPENING: &str = "正在打开";
    /// 状态：运行中。
    pub const TERM_STATUS_RUNNING: &str = "运行中";
    /// 状态：进程已退出。
    pub const TERM_STATUS_EXITED: &str = "进程已退出";
    /// 状态：会话已关闭。
    pub const TERM_STATUS_CLOSED: &str = "会话已关闭";
    /// 状态：连接失败。
    pub const TERM_STATUS_FAILED: &str = "连接失败";
    /// 状态：能力未开启。
    pub const TERM_STATUS_CAPABILITY: &str = "能力未开启";
    /// 状态：权限不足。
    pub const TERM_STATUS_DENIED: &str = "权限不足";
    /// 未运行时的重连提示。
    pub const TERM_HINT_RECONNECT: &str = "点「重连」可重新打开一个终端会话";
    /// 退出态说明。
    pub const TERM_EXITED_SUMMARY: &str = "进程已退出，会话不再接受输入";
    /// 退出态修复建议。
    pub const TERM_EXITED_HINT: &str = "点「重连」打开新的终端会话；退出前的输出仍保留在本地缓冲";
    /// 重连分界线。
    pub const TERM_REOPENED_NOTICE: &str =
        "已重新打开终端会话；断开前的输出只存在于本地缓冲，服务端不提供历史回放。";
    /// 服务端关闭说明。
    pub const TERM_CLOSED_BY_SERVER: &str = "服务端已关闭该会话";
    /// 失败摘要。
    pub const TERM_FAILED_SUMMARY: &str = "服务端报告终端会话失败";
    /// 失败修复建议。
    pub const TERM_FAILED_HINT: &str = "点「重连」重新打开；若持续失败请查看守护进程日志";
    /// 序号缺口说明。
    pub fn term_sequence_gap(last_sequence: u64, seen: u64) -> String {
        format!("进程退出前最后一片序号为 {last_sequence}，本地只收到 {seen}：中间输出已缺失")
    }
    /// 软退出说明。
    pub const TERM_EXITED_SOFT: &str = "进程已退出；本地缓冲保留退出前的输出";
    /// 本地关闭标题。
    pub const TERM_CLOSED_LOCAL: &str = "会话已关闭";
    /// 本地关闭说明。
    pub const TERM_CLOSED_LOCAL_HINT: &str = "会话已关闭；缓冲内容仅为本地的历史输出";
    /// 用户主动关闭。
    pub const TERM_CLOSED_BY_USER: &str = "已按你的请求关闭";
    /// 尺寸同步失败。
    pub const TERM_RESIZE_FAILED: &str = "终端尺寸同步失败；输入仍可用，下一次布局变化会重试";
    /// 本地清屏提示。
    pub const TERM_CLEARED: &str = "已清屏（仅清空本地显示缓冲，进程仍在运行）";
    /// 关闭原因：客户端请求。
    pub const TERM_CLOSE_CLIENT: &str = "客户端请求关闭";
    /// 关闭原因：空闲超时。
    pub const TERM_CLOSE_IDLE: &str = "空闲超时关闭";
    /// 关闭原因：守护进程。
    pub const TERM_CLOSE_DAEMON: &str = "守护进程关闭";
    /// 关闭原因：错误。
    pub const TERM_CLOSE_ERROR: &str = "错误导致关闭";
    /// 输出缓冲截断提示。
    pub fn term_buffer_truncated(dropped: u64) -> String {
        format!("输出超出本地缓冲上限，已丢弃最早的 {dropped} 字节")
    }
    /// 工具栏：重连。
    pub const TERM_ACTION_RECONNECT: &str = "重连";
    /// 工具栏：清屏。
    pub const TERM_ACTION_CLEAR: &str = "清屏";
    /// 工具栏：粘贴。
    pub const TERM_ACTION_PASTE: &str = "粘贴";
    /// 快捷键提示。
    pub const TERM_HINT_KEYS: &str = "Tab 补全 · Esc 返回检视器";
    /// 终端输出区无障碍名。
    pub const TERM_OUTPUT_ARIA: &str = "受控终端。Tab 补全，Esc 返回检视器";
    /// 空态标题。
    pub const TERM_EMPTY_TITLE: &str = "尚未选择会话";
    /// 空态说明。
    pub const TERM_EMPTY_DESC: &str = "终端按会话隔离：先在中栏打开一个会话，再回到这里";
    /// 空态修复建议。
    pub const TERM_EMPTY_HINT: &str = "选中会话后会自动打开一个终端会话";
    /// 门控标题。
    pub const TERM_GATE_TITLE: &str = "暂不能打开终端";
    /// 门控：无工作区。
    pub const TERM_GATE_WORKSPACE: &str = "尚未选中工作区，当前没有可输入的终端。";
    /// 门控修复：无工作区。
    pub const TERM_GATE_WORKSPACE_HINT: &str = "请在左栏选中工作区。";
    /// 门控：未连接。
    pub const TERM_GATE_CONNECTION: &str = "守护进程未连接，暂时不能打开受控终端。";
    /// 门控修复：未连接。
    pub const TERM_GATE_CONNECTION_HINT: &str = "请在状态栏重连守护进程。";
    /// 门控：能力缺失。
    pub const TERM_GATE_CAPABILITY: &str = "守护进程未协商 controlled_pty 能力。";
    /// 门控修复：能力缺失。
    pub const TERM_GATE_CAPABILITY_HINT: &str = "请在宿主启用受控终端能力并重启守护进程。";

    // ---- 产物（Artifact）页签 ----
    /// 空态标题。
    pub const ART_EMPTY_TITLE: &str = "暂无产物";
    /// 空态说明。
    pub const ART_EMPTY_DESC: &str = "计划、审阅与摘要类产物会在这里列出";
    /// 空态修复建议。
    pub const ART_EMPTY_HINT: &str = "在时间线中打开一次计划或审阅报告后再回到这里";
    /// 列表标题。
    pub const ART_LIST_TITLE: &str = "产物列表";
    /// 详情标题。
    pub const ART_DETAIL_TITLE: &str = "产物详情";
    /// 复制动作。
    pub const ART_COPY: &str = "复制";
    /// 复制禁用原因。
    pub const ART_COPY_DISABLED: &str = "没有选中可复制的产物正文";
    /// 复制成功。
    pub const ART_COPIED: &str = "产物已复制到剪贴板";
    /// 审阅态：待审阅。
    pub const ART_PENDING: &str = "待审阅";
    /// 审阅态：已批准。
    pub const ART_APPROVED: &str = "已批准";
    /// 审阅态：已标注。
    pub const ART_NOTED: &str = "已标注";
    /// 只读边界说明。
    pub const ART_READONLY_HINT: &str = "只读预览：批准执行留在时间线卡片中完成";
    /// 联动边界说明（渲染在列表底部）。
    pub const ART_SOURCE_HINT: &str = "产物来自本会话时间线，右栏只做只读预览与复制";

    // ---- 检查点清单与对比 ----
    /// 检查点清单：能力缺失。
    pub const CHECKPOINTS_UNAVAILABLE: &str = "守护进程未开启检查点读取";
    /// 检查点清单：能力缺失修复建议。
    pub const CHECKPOINTS_UNAVAILABLE_HINT: &str = "请启用 workspace_diff 能力后重启守护进程";
    /// 检查点清单：需要先选中工作区。
    pub const CHECKPOINTS_WORKSPACE_REQUIRED: &str = "选中工作区后可按会话读取检查点";
    /// 检查点对比：无工作区会话。
    pub const CP_MISSING_WORKSPACE: &str = "没有可比较的工作区会话";
    /// 检查点对比：会话缺失。
    pub const CP_MISSING_SESSION: &str = "检查点对比必须绑定会话";
    /// 检查点失败后的重试。
    pub const CKPT_RETRY: &str = "重试";
    /// 基准下拉中的检查点对比重试项。
    pub const CKPT_COMPARE_RETRY: &str = "重试检查点对比";
    /// 当前对比端点对：`#4 -> #1`。
    pub fn ckpt_endpoints(from: &str, to: &str) -> String {
        format!("对比 {from} -> {to}")
    }

    /// 终端输出缺口的行内标记。
    pub fn term_output_gap(missing: u64) -> String {
        format!("[输出缺口：缺少 {missing} 片输出，已无法补齐]")
    }

    /// 请求结局：检查点清单刷新成功。
    pub const CHECKPOINTS_LISTED: &str = "检查点清单已刷新";
    /// 请求结局：检查点对比读取成功。
    pub const CHECKPOINTS_COMPARED: &str = "检查点对比已读取";
    /// 请求结局：检查点清单读取失败。
    pub const CHECKPOINTS_LIST_FAILED: &str = "读取检查点清单失败";
    /// 请求结局：检查点对比读取失败。
    pub const CHECKPOINTS_COMPARE_FAILED: &str = "读取检查点对比失败";

    // ---- 行级内联批注 ----
    /// 输入条占位。
    pub const ANN_PLACEHOLDER: &str = "写下对这一行的评审意见";
    /// 确认附着。
    pub const ANN_CONFIRM: &str = "附着到输入舱";
    /// 取消。
    pub const ANN_CANCEL: &str = "取消";
    /// 附着成功的可见反馈。
    pub const ANN_CONFIRMED: &str = "评审意见已写入输入舱草稿";
    /// 复制意见。
    pub const ANN_COPY: &str = "复制意见";
    /// 行批注无障碍名。
    pub fn ann_row_aria(line: u32) -> String {
        format!("第 {line} 行批注")
    }
    /// 批注计数徽标。
    pub fn ann_count(count: usize) -> String {
        format!("{count} 条批注")
    }
    /// 批注已附着提示（含文件与行）。
    pub fn ann_attached(path: &str, line: u32, side: &str) -> String {
        format!("{path}:{line} ({side})")
    }
    /// 删除批注的无障碍名称。
    pub fn ann_remove(anchor: &str) -> String {
        format!("删除批注 {anchor}")
    }

    /// 分隔条无障碍名称。
    pub const SPLITTER_SIDEBAR: &str = "调整左栏宽度";
    /// 分隔条无障碍名称。
    pub const SPLITTER_INSPECTOR: &str = "调整右栏宽度";
    /// 分隔条当前宽度的无障碍读数。
    pub fn splitter_width(width: f32) -> String {
        format!("{width:.0} 像素")
    }

    // ---- 全宽审阅 ----
    /// 全宽审阅按钮文案。
    pub const REVIEW_FULL_WIDTH_ON: &str = "全宽审阅";
    /// 还原按钮文案。
    pub const REVIEW_FULL_WIDTH_OFF: &str = "还原宽度";
    /// 全宽审阅无障碍名。
    pub const REVIEW_FULL_WIDTH_ARIA: &str = "切换全宽审阅模式（Esc 还原）";
    /// 抽屉态下全宽审阅的禁用原因（同时作为可见提示）。
    pub const REVIEW_FULL_WIDTH_DRAWER_DISABLED: &str = "仅宽屏并排模式支持全宽审阅";
}

// Wave F1 视觉卫生：渲染层中文文案的集中词典（`raw-cjk` 检查的唯一豁免点）。
//
// 本模块只收纳「无需运行期切换语言」的稳定文案、诊断说明与无障碍名称；需要三语切换的
// 交互文案仍走 `design-system/soxu/i18n/*.json` 生成的 [`crate::i18n::MsgKey`]，不得在此重复。

/// 渲染层文案分组词典。
pub mod wave_f1_text {
    use std::fmt::Display;

    /// 输入舱（`composer`）文案。
    pub mod composer {
        use super::Display;

        /// 快捷指令芯片：规划。
        pub const CHIP_PLAN: &str = "规划";
        /// 快捷指令芯片说明：规划。
        pub const CHIP_PLAN_DESC: &str = "先产出完整执行方案，暂不改动代码";
        /// 快捷指令芯片：审阅。
        pub const CHIP_REVIEW: &str = "审阅";
        /// 快捷指令芯片说明：审阅。
        pub const CHIP_REVIEW_DESC: &str = "让代理审阅当前工作树改动并给出结论";
        /// 快捷指令芯片：全仓门禁。
        pub const CHIP_GATE: &str = "全仓门禁";
        /// 快捷指令芯片说明：全仓门禁。
        pub const CHIP_GATE_DESC: &str = "运行仓库统一门禁检查并汇总结果";
        /// 快捷指令芯片：压缩上下文。
        pub const CHIP_COMPACT: &str = "压缩上下文";
        /// 快捷指令芯片说明：压缩上下文。
        pub const CHIP_COMPACT_DESC: &str = "压缩冗余对话上下文，释放窗口占用";
        /// 快捷指令芯片：检查点。
        pub const CHIP_CHECKPOINT: &str = "检查点";
        /// 快捷指令芯片说明：检查点。
        pub const CHIP_CHECKPOINT_DESC: &str = "为当前工作树创建可回滚检查点";
        /// 快捷指令芯片：移交。
        pub const CHIP_HANDOFF: &str = "移交";
        /// 快捷指令芯片说明：移交。
        pub const CHIP_HANDOFF_DESC: &str = "把上下文移交给另一个代理继续推进";

        /// `+` 菜单：源码片段。
        pub const MENU_SNIPPET: &str = "源码片段";
        /// `+` 菜单：目录。
        pub const MENU_FOLDER: &str = "目录";
        /// `+` 菜单：最近终端输出。
        pub const MENU_TERMINAL: &str = "最近终端输出";
        /// `+` 菜单：图片或本地文件。
        pub const MENU_IMAGE: &str = "图片或本地文件";

        /// 变更药丸文案：`3 个文件已更改 +47 -4`。
        pub fn changes_pill(
            files: impl Display,
            additions: impl Display,
            deletions: impl Display,
        ) -> String {
            format!("{files} 个文件已更改 +{additions} -{deletions}")
        }

        /// 变更药丸无障碍文案：`查看 3 个变更文件的 Diff`。
        pub fn changes_aria(files: impl Display) -> String {
            format!("查看 {files} 个变更文件的 Diff")
        }

        /// 内容列与输入舱上限一致性的编译期守卫说明。
        pub const WIDTH_TOKEN_GUARD: &str = "输入舱与对话流的最大宽度令牌必须保持同值";

        /// 权限按钮无障碍文案：`执行权限：询问确认（Alt+P 循环）`。
        pub fn permission_aria(label: &str) -> String {
            format!("执行权限：{label}（Alt+P 循环）")
        }

        /// 权限按钮悬停说明：中文标签 + 完整语义 + 循环快捷键。
        pub fn permission_hint(label: &str, description: &str) -> String {
            format!("{label}：{description}（Alt+P 循环切换）")
        }

        /// 权限档位：只读规划。
        pub const PERMISSION_PLAN: &str = "只读规划";
        /// 权限档位说明：只读规划。
        pub const PERMISSION_PLAN_DESC: &str = "只读取和制定方案，不执行磁盘写入";
        /// 权限档位：只读分析。
        pub const PERMISSION_ANALYZE: &str = "只读分析";
        /// 权限档位说明：只读分析。
        pub const PERMISSION_ANALYZE_DESC: &str = "禁止写入任何工作区文件或执行改动命令";
        /// 权限档位：询问确认。
        pub const PERMISSION_ASK: &str = "询问确认";
        /// 权限档位说明：询问确认。
        pub const PERMISSION_ASK_DESC: &str = "文件写入或命令执行前请求人工确认";
        /// 权限档位：自动编辑。
        pub const PERMISSION_EDIT: &str = "自动编辑";
        /// 权限档位说明：自动编辑。
        pub const PERMISSION_EDIT_DESC: &str = "工作区内修改自动写入，危险命令仍确认";
        /// 权限档位：完全授权。
        pub const PERMISSION_FULL: &str = "完全授权";
        /// 权限档位说明：完全授权。
        pub const PERMISSION_FULL_DESC: &str = "当前工作树全权自主运行（受红线保护）";
        /// 权限档位：自主运行。
        pub const PERMISSION_AUTO: &str = "自主运行";
        /// 权限档位说明：自主运行。
        pub const PERMISSION_AUTO_DESC: &str = "隔离工作树内自动推进，仅高危拦截";

        /// 移交范围开关：摘要轮次。
        pub const SCOPE_SUMMARY_TURNS: &str = "附带最近 3 轮结论摘要";
        /// 移交范围开关：未提交 Diff 路径。
        pub const SCOPE_DIFF_PATHS: &str = "附带当前工作树未提交 Diff 路径";
        /// 移交范围开关：新建独立 Worktree。
        pub const SCOPE_SPAWN_WORKTREE: &str = "在新建独立 Worktree 中启动";
        /// 未指定思考强度时的默认值。
        pub const THINKING_DEFAULT: &str = "默认";
        /// 移交范围开关：已开启状态词。
        pub const TOGGLE_ON: &str = "已开启";
        /// 移交范围开关：未开启状态词。
        pub const TOGGLE_OFF: &str = "未开启";
        /// 思考强度：低。
        pub const EFFORT_LOW: &str = "低";
        /// 思考强度：中。
        pub const EFFORT_MEDIUM: &str = "中";
        /// 思考强度：高。
        pub const EFFORT_HIGH: &str = "高";
        /// 思考强度：极高。
        pub const EFFORT_XHIGH: &str = "极高";
        /// 思考强度：最高。
        pub const EFFORT_MAX: &str = "最高";
    }

    /// 守护进程连接（`daemon`）文案。
    pub mod daemon {
        use super::Display;

        /// 端点解析失败提示（`{addr}` 为原始输入，`{example}` 为合法示例）。
        pub fn endpoint_parse_failed(addr: impl std::fmt::Debug, example: &str) -> String {
            format!("无法解析守护进程地址 {addr:?}：应为 host:port（例如 {example}）")
        }

        /// 未跟踪/忽略路径未纳入比较的提示。
        pub fn untracked_paths_note(count: impl Display) -> String {
            format!("{count} 个未跟踪/忽略路径未纳入比较")
        }

        /// 清单不完整：端点覆盖。
        pub const INCOMPLETE_ENDPOINT: &str = "端点覆盖不完整";
        /// 清单不完整：Diff 预算。
        pub const INCOMPLETE_DIFF_BUDGET: &str = "Diff 预算已触顶";
        /// 清单不完整：端点覆盖与 Diff 预算同时触顶。
        pub const INCOMPLETE_BOTH: &str = "端点覆盖与 Diff 预算同时不完整";
        /// 清单不完整：条目数达客户端上限。
        pub const INCOMPLETE_ENTRY_BUDGET: &str = "条目数达客户端请求上限";
        /// 清单不完整：深度达服务端上限。
        pub const INCOMPLETE_DEPTH_BUDGET: &str = "深度达服务端上限";
        /// 清单不完整：路径总字节达服务端上限。
        pub const INCOMPLETE_BYTE_BUDGET: &str = "路径总字节达服务端上限";
        /// 清单不完整：存在无法表示为目标平台路径的条目。
        pub const INCOMPLETE_PATH_UNREPRESENTABLE: &str = "存在无法表示为目标平台路径的条目";
        /// 清单不完整标题。
        pub const MANIFEST_INCOMPLETE_TITLE: &str = "清单不完整";
        /// 清单不完整处置建议。
        pub const MANIFEST_INCOMPLETE_REMEDIATION: &str =
            "缩小对比范围、清理未跟踪文件或提高预算后重试";
        /// 文件清单已截断标题。
        pub const MANIFEST_TRUNCATED_TITLE: &str = "文件清单已截断";
        /// 文件清单已截断处置建议。
        pub const MANIFEST_TRUNCATED_REMEDIATION: &str =
            "展开具体目录按前缀重新加载，或清理未跟踪文件后刷新";
        /// 补丁缺失摘要。
        pub const PATCH_MISSING_SUMMARY: &str = "服务端未返回补丁，也未给出跳过原因";
        /// 补丁缺失处置建议。
        pub const PATCH_MISSING_REMEDIATION: &str =
            "重试一次；若持续失败请查看守护进程日志中的 request_id";
        /// 通用重试建议（多处复用）。
        pub const RETRY_WITH_REQUEST_ID: &str =
            "重试一次；若持续失败请查看守护进程日志中的 request_id";

        /// 请求失败：服务端拒绝但未给原因。
        pub const REJECTED_WITHOUT_REASON: &str = "守护进程拒绝了该请求但未给出原因";
        /// 请求失败：本次操作未生效。
        pub const NOT_APPLIED: &str = "本次操作未生效";
        /// 请求失败：界面不会把未生效请求当作已完成。
        pub const NOT_APPLIED_DETAIL: &str = "该请求未生效，界面不会把它当作已完成";
        /// 请求失败：成功响应缺少结果载荷。
        pub const MISSING_PAYLOAD: &str = "守护进程返回成功但缺少结果载荷";
        /// 请求失败：未连接。
        pub const NOT_CONNECTED: &str = "守护进程未连接，请求未发出";
        /// 请求失败处置：未连接。
        pub const NOT_CONNECTED_REMEDIATION: &str =
            "等待状态栏回到「守护进程已连接」后重试，或点击状态栏的重连入口";
        /// 请求失败：连接中断。
        pub fn transport_interrupted(reason: impl Display) -> String {
            format!("与守护进程的连接中断：{reason}")
        }
        /// 请求失败处置：连接中断。
        pub const TRANSPORT_REMEDIATION: &str =
            "等待自动重连完成后重试；剪贴板内容与草稿不会被清空";
        /// 请求失败：超时。
        pub const TIMEOUT_SUMMARY: &str = "守护进程在限定时间内未响应";
        /// 请求失败处置：超时。
        pub const TIMEOUT_REMEDIATION: &str = "稍后重试；若持续超时请确认守护进程未被系统挂起";
        /// 请求失败：连接仍在追平。
        pub const CATCH_UP_BUSY: &str = "连接正在追平断开期间积压的事件，本次请求未发出";
        /// 请求失败处置：连接仍在追平。
        pub const CATCH_UP_BUSY_REMEDIATION: &str =
            "等状态栏计数稳定后重试；本次操作未生效，不会重复执行";
        /// 请求未能送达后台（`{message}` 为底层原因）。
        pub fn busy_unreachable(message: impl Display) -> String {
            format!("请求未能送达后台：{message}")
        }
        /// 请求失败处置：未能送达后台。
        pub const BUSY_REMEDIATION: &str = "等待连接恢复后重试";

        /// 握手总预算耗尽（`{stage}` 为阶段名）。
        pub fn handshake_budget_exhausted(stage: &str) -> String {
            format!("握手总预算耗尽（阶段 {stage}）")
        }
        /// 握手阶段超出截止时间（`{stage}` 为阶段名）。
        pub fn handshake_stage_timeout(stage: &str) -> String {
            format!("握手阶段 {stage} 超出截止时间")
        }
        /// 守护进程要求配对（`{code}` 为 HTTP 状态码）。
        pub fn pairing_required(code: impl Display) -> String {
            format!("守护进程要求配对（HTTP {code}）")
        }
        /// 守护进程握手返回非 2xx 状态码。
        pub fn handshake_http_error(code: impl Display) -> String {
            format!("守护进程握手返回 HTTP {code}")
        }
        /// 无法连接守护进程。
        pub fn connect_failed(error: impl Display) -> String {
            format!("无法连接守护进程：{error}")
        }
        /// 握手帧序列化失败。
        pub fn hello_serialize_failed(error: impl Display) -> String {
            format!("握手帧序列化失败：{error}")
        }
        /// 发送握手帧失败。
        pub fn hello_send_failed(error: impl Display) -> String {
            format!("发送握手帧失败：{error}")
        }
        /// 握手读取失败。
        pub fn handshake_read_failed(error: impl Display) -> String {
            format!("握手读取失败：{error}")
        }
        /// 协议版本不一致（`{daemon}` / `{client}` 为双方版本）。
        pub fn protocol_mismatch(daemon: impl Display, client: impl Display) -> String {
            format!("守护进程协议版本 v{daemon} 与客户端 v{client} 不一致")
        }
        /// 无法构造刷新握手。
        pub const REFRESH_HELLO_BUILD_FAILED: &str = "无法构造刷新握手";
        /// 副连接协议版本与客户端不一致。
        pub const REFRESH_PROTOCOL_MISMATCH: &str = "副连接协议版本与客户端不一致";
        /// 守护进程拒绝副连接握手。
        pub const REFRESH_HELLO_REJECTED: &str = "守护进程拒绝副连接握手";
        /// 副连接握手期间连接关闭。
        pub const REFRESH_CLOSED: &str = "守护进程在副连接握手期间关闭连接";
        /// 副连接刷新握手超时。
        pub const REFRESH_TIMEOUT: &str = "等待副连接刷新握手超时";
        /// 握手阶段连接关闭。
        pub const HANDSHAKE_CLOSED: &str = "守护进程在握手阶段关闭连接";
        /// 守护进程拒绝握手。
        pub const HANDSHAKE_REJECTED: &str = "守护进程拒绝握手";

        /// 快照刷新失败：保持主连接。
        pub const SNAPSHOT_KEEP_CONNECTION: &str = "保持主连接，等待状态稳定后重新刷新";
        /// 快照刷新失败：重同步期间到达的快照未应用。
        pub const SNAPSHOT_DROPPED_WHILE_RESYNC: &str = "连接正在重同步，本次刷新快照未应用";
        /// 快照刷新处置建议。
        pub const SNAPSHOT_RETRY_LATER: &str = "等待工作台状态更新后重新刷新";

        /// 请求序列化失败。
        pub fn request_serialize_failed(error: impl Display) -> String {
            format!("请求序列化失败：{error}")
        }
        /// 本地错误提示。
        pub const LOCAL_ERROR_HINT: &str = "这是客户端本地错误，请把该 request_id 报告给开发者";
        /// 请求发送失败。
        pub fn request_send_failed(error: impl Display) -> String {
            format!("请求发送失败：{error}")
        }
        /// 请求发送超时。
        pub const REQUEST_SEND_TIMEOUT: &str = "请求发送超时";
        /// 已有刷新正在进行。
        pub const SNAPSHOT_REFRESH_BUSY: &str = "已有刷新正在进行";
        /// 副连接与主连接不是同一守护进程。
        pub const SNAPSHOT_DAEMON_MISMATCH: &str = "副连接与主连接不是同一守护进程";
        /// 主连接已收到更新内容，本次快照未应用。
        pub const SNAPSHOT_STALE: &str = "主连接已收到更新的事件或快照，本次快照未应用";

        /// 请求写入失败，连接已重建。
        pub const WRITE_FAILED_RECONNECTED: &str = "请求写入失败，连接已重建";
        /// 事件缓冲溢出，已重新握手取快照。
        pub const BUFFER_OVERFLOW_RESYNC: &str = "事件缓冲溢出或游标缺口，已重新握手取快照";
        /// 守护进程关闭了连接。
        pub const DAEMON_CLOSED: &str = "守护进程关闭了连接";
        /// 连接读取失败。
        pub fn read_failed(error: impl Display) -> String {
            format!("连接读取失败：{error}")
        }
        /// 追平请求序列化失败。
        pub fn catch_up_serialize_failed(error: impl Display) -> String {
            format!("追平请求序列化失败：{error}")
        }
        /// 追平请求发送失败。
        pub fn catch_up_send_failed(error: impl Display) -> String {
            format!("追平请求发送失败：{error}")
        }
        /// 等待追平响应超时。
        pub const CATCH_UP_TIMEOUT: &str = "等待追平响应超时";
        /// 守护进程拒绝追平请求。
        pub const CATCH_UP_REJECTED: &str = "守护进程拒绝追平请求";
        /// 追平响应缺少事件页。
        pub const CATCH_UP_NO_PAGE: &str = "追平响应缺少事件页";
        /// 事件日志已裁剪。
        pub const CATCH_UP_LOG_TRIMMED: &str = "事件日志已裁剪，需重新取快照";
        /// 追平期间已应用事件缓冲溢出。
        pub const CATCH_UP_APPLIED_OVERFLOW: &str = "追平期间已应用事件缓冲溢出";
        /// 追平页内出现缺口。
        pub const CATCH_UP_PAGE_GAP: &str = "追平页内出现缺口";
        /// 追平未推进游标。
        pub const CATCH_UP_NO_PROGRESS: &str = "追平未推进游标";
        /// 追平后已应用事件缓冲溢出。
        pub const CATCH_UP_TRAILING_OVERFLOW: &str = "追平后已应用事件缓冲溢出";
        /// 追平后仍有缺口。
        pub const CATCH_UP_TRAILING_GAP: &str = "追平后仍有缺口";
        /// 已请求重连。
        pub const RECONNECT_REQUESTED: &str = "已请求重连";
        /// 追平期间事件积压溢出。
        pub const CATCH_UP_INBOX_OVERFLOW: &str = "追平期间事件积压溢出";
        /// 追平期间连接关闭。
        pub const CATCH_UP_CLOSED: &str = "追平期间连接关闭";
        /// 追平期间读取失败。
        pub fn catch_up_read_failed(error: impl Display) -> String {
            format!("追平期间读取失败：{error}")
        }
    }

    /// 模态框与设置面板（`modals`）文案。
    pub mod modals {
        /// 设置/透视：Magpie 协同模式。
        pub const MAGPIE_MANAGED: &str = "Magpie 协同";
        /// 设置/透视：独立原生模式。
        pub const STANDALONE_NATIVE: &str = "独立原生模式 · Standalone Native";
        /// 已脱敏标记。
        pub const MASKED: &str = "已脱敏";
        /// 共享构建缓存命中。
        pub const CACHE_HIT: &str = "共享构建缓存命中";
        /// 索引根说明。
        pub const INDEX_ROOT_HINT: &str = "按当前工作树绑定索引根";
        /// 未启用扩展宿主时的说明。
        pub const NATIVE_CREDENTIALS: &str = "未启用，使用 CLI 原生凭据";
        /// 预留扩展点未激活。
        pub const NOOP_EXTENSION_HOST: &str = "NoopExtensionHost · 预留扩展点未激活";

        /// 模态标题：结构化提交。
        pub const TITLE_COMMIT: &str = "结构化提交";
        /// 模态标题：手机遥控配对。
        pub const TITLE_PAIRING: &str = "手机遥控配对";
        /// 模态标题：回退到检查点。
        pub const TITLE_REWIND: &str = "回退到检查点";
        /// 模态标题：启动环境透视。
        pub const TITLE_INSPECTOR: &str = "启动环境透视";

        /// 配对：输入为空。
        pub const PAIRING_EMPTY: &str = "请输入配对码或扫码链接";
        /// 配对：链接缺少令牌。
        pub const PAIRING_MALFORMED: &str = "扫码链接缺少有效的一次性令牌";
        /// 配对：配对码格式无效。
        pub const PAIRING_INVALID_CODE: &str = "配对码应为 6 位数字";
        /// 配对状态：在线。
        pub const PAIRING_ONLINE: &str = "在线";
        /// 配对状态：离线。
        pub const PAIRING_OFFLINE: &str = "离线";
        /// 无可用局域网地址。
        pub const PAIRING_LAN_UNREACHABLE: &str = "未找到可达的局域网地址，请切换到加密中继通道";
        /// 传输模式：局域网直连。
        pub const TRANSPORT_LAN: &str = "局域网直连";
        /// 传输模式：加密中继通道。
        pub const TRANSPORT_RELAY: &str = "加密中继通道";

        /// 回退方式：仅分叉对话。
        pub const REWIND_FORK_ONLY: &str = "仅分叉对话";
        /// 回退方式：对话与工作树一并回退。
        pub const REWIND_CONVERSATION_AND_WORKTREE: &str = "对话与工作树一并回退";
        /// 回退：取消。
        pub const REWIND_CANCEL: &str = "取消";
        /// 回退错误：未选择方式。
        pub const REWIND_NO_CHOICE: &str = "请先选择一种回退方式";
        /// 回退错误：已取消。
        pub const REWIND_CANCELLED: &str = "已取消回退，未改动任何文件";
        /// 回退错误：需要勾选确认。
        pub const REWIND_NEEDS_CONFIRMATION: &str = "工作树回退需要勾选确认后才能执行";
        /// 回退错误：存在冲突文件。
        pub const REWIND_CONFLICTS: &str = "存在冲突文件，已阻止工作树回退";
        /// 冲突处置指引（`{preview}` 为冲突文件预览）。
        pub fn rewind_conflict_guidance(preview: impl super::Display) -> String {
            format!("先运行 `git status` 处理冲突文件（{preview}），安全快照已保留，可随时恢复")
        }
    }

    /// 引导页（`onboarding`）文案。
    pub mod onboarding {
        /// 生态只读说明。
        pub const ECOSYSTEM_READ_ONLY: &str =
            "Soxu 只读读取已有配置与历史，绝不篡改 ~/.claude / ~/.codex / ~/.pi / ~/.config/magpie";
        /// 共享编译缓存说明。
        pub const SHARED_CACHE: &str =
            "已启用共享编译缓存：CARGO_TARGET_DIR 跨 Worktree 共享，免重复编全量 Rust";
        /// 项目来源：选择本地目录。
        pub const SOURCE_LOCAL: &str = "选择本地目录";
        /// 项目来源：克隆 GitHub 仓库。
        pub const SOURCE_CLONE: &str = "克隆 GitHub 仓库";
        /// 项目来源：新建并初始化 Git 仓库。
        pub const SOURCE_INIT: &str = "新建并初始化 Git 仓库";
        /// 快捷键说明：命令面板。
        pub const SHORTCUT_PALETTE: &str = "命令面板";
        /// 快捷键说明：折叠左栏。
        pub const SHORTCUT_TOGGLE_SIDEBAR: &str = "折叠左栏";
        /// 快捷键说明：显隐右栏。
        pub const SHORTCUT_TOGGLE_INSPECTOR: &str = "显隐右栏";
        /// 快捷键说明：发送。
        pub const SHORTCUT_SEND: &str = "发送";
        /// 快捷键说明：清空/关闭。
        pub const SHORTCUT_ESCAPE: &str = "清空/关闭";
        /// Magpie 已接管。
        pub const MAGPIE_MANAGED: &str = "Magpie 已接管：模型网关与 MCP/Skill 路由生效";
        /// 未安装 Magpie。
        pub const MAGPIE_STANDALONE: &str = "未安装 Magpie：直接驱动本机原生 CLI";
        /// 步骤标题：生态自检。
        pub const STEP_ECOSYSTEM_TITLE: &str = "本机生态零破坏自检";
        /// 步骤标题：绑定项目。
        pub const STEP_PROJECT_TITLE: &str = "绑定首个 Git 项目与 Worktree 隔离";
        /// 步骤标题：手机遥控与快捷键。
        pub const STEP_PAIRING_TITLE: &str = "手机遥控与快捷键速览";
        /// 步骤说明：生态自检。
        pub const STEP_ECOSYSTEM_DESC: &str = "自动展示本机 Magpie 与原生 CLI 探测结果，只读不写";
        /// 步骤说明：绑定项目。
        pub const STEP_PROJECT_DESC: &str =
            "选择本地目录、克隆仓库或初始化新仓库，并行开发走独立 Worktree";
        /// 步骤说明：手机遥控与快捷键。
        pub const STEP_PAIRING_DESC: &str = "扫码用手机遥控；五个最常用快捷键先熟悉一遍";
        /// 下一步按钮。
        pub const NEXT: &str = "下一步";
        /// 开始使用按钮。
        pub const START: &str = "开始使用 Soxu";
        /// 跳过引导。
        pub const SKIP: &str = "跳过引导";
        /// 未探测到原生 CLI。
        pub const EMPTY_CLI: &str = "未探测到已安装的原生 CLI（可稍后在设置中重新探测）";
        /// 上一步按钮。
        pub const BACK: &str = "上一步";
    }

    /// 预览夹具解析（`preview`）文案。
    pub mod preview {
        use super::Display;

        /// 命令行用法。
        pub const USAGE: &str = "用法：soxu-desktop [--preview-fixture <path>]";
        /// `--preview-fixture` 重复指定。
        pub fn duplicate_flag() -> String {
            format!("--preview-fixture 只能指定一次。{}", USAGE)
        }
        /// `--preview-fixture` 缺少路径。
        pub fn missing_path() -> String {
            format!("--preview-fixture 缺少路径。{}", USAGE)
        }
        /// `--preview-fixture` 路径为空。
        pub fn empty_path() -> String {
            format!("--preview-fixture 路径不能为空。{}", USAGE)
        }
        /// 不支持的参数。
        pub fn unknown_argument(argument: impl std::fmt::Debug) -> String {
            format!("不支持的参数 {argument:?}。{USAGE}")
        }
        /// 夹具读取失败。
        pub fn read_failed(path: impl Display, error: impl Display) -> String {
            format!("无法读取夹具文件 '{path}': {error}。请确认路径存在且当前用户有读取权限。")
        }
        /// 夹具 JSON 无效。
        pub fn invalid_json(path: impl Display, error: impl Display) -> String {
            format!(
                "夹具文件 '{path}' 不是有效的版本化 JSON：{error}。请检查字段名称、类型和 JSON 语法。"
            )
        }
        /// 夹具构建失败。
        pub fn build_failed(path: impl Display, error: impl Display) -> String {
            format!("夹具文件 '{path}': {error}")
        }
        /// 不支持的夹具版本。
        pub fn unsupported_version(version: impl Display) -> String {
            format!("不支持夹具版本 {version}；当前支持版本 1。")
        }
        /// 轮次 id 重复。
        pub fn duplicate_turn(id: impl Display) -> String {
            format!("轮次 id {id} 重复。")
        }
        /// 轮次 first_row 越界。
        pub fn turn_out_of_range(
            id: impl Display,
            first_row: impl Display,
            rows: impl Display,
        ) -> String {
            format!("轮次 {id} 的 first_row={first_row} 超出 {rows} 行范围。")
        }
        /// turns 未按 first_row 递增。
        pub const TURNS_NOT_ASCENDING: &str = "turns 必须按 first_row 严格递增排列。";
        /// pins 指向不存在的轮次。
        pub fn pin_target_missing(label: impl Display) -> String {
            format!("pins.{label} 指向不存在的轮次。")
        }
        /// 行 id 重复。
        pub fn duplicate_row(id: impl Display) -> String {
            format!("行 id {id} 重复。")
        }
    }

    /// 命令面板（`search`）文案。
    pub mod search {
        use super::Display;

        /// 键位提示：打开面板。
        pub const HINT_TOGGLE: &str = "⌘K 打开";
        /// 键位提示：清空/关闭。
        pub const HINT_ESCAPE: &str = "Esc 清空/关闭";
        /// 键位提示：上下选择。
        pub const HINT_MOVE: &str = "上下键 选择";
        /// 键位提示：分区跳转。
        pub const HINT_SECTION: &str = "Tab 分区跳转";
        /// 键位提示：执行。
        pub const HINT_CONFIRM: &str = "回车 执行";
        /// 底部键位提示栏顺序（选择 / 执行 / 分区 / 关闭）。
        pub const FOOTER_HINTS: [&str; 4] = [HINT_MOVE, HINT_CONFIRM, HINT_SECTION, HINT_ESCAPE];
        /// 面板触发器占位文案。
        pub const TRIGGER_PLACEHOLDER: &str = "搜索会话 / 文件 / 命令...";

        /// 分区名：推荐动作。
        pub const SECTION_SUGGESTED: &str = "推荐动作";
        /// 分区名：活跃工作区与会话。
        pub const SECTION_SESSIONS: &str = "活跃工作区与会话";
        /// 分区名：工作区文件与代码符号。
        pub const SECTION_FILES: &str = "工作区文件与代码符号";
        /// 分区名：原生 CLI 历史。
        pub const SECTION_HISTORY: &str = "原生 CLI 历史";
        /// 分区名：设置与命令。
        pub const SECTION_COMMANDS: &str = "设置与命令";

        /// 命令：新建会话。
        pub const CMD_NEW_SESSION: &str = "新建会话";
        /// 命令说明：新建会话。
        pub const CMD_NEW_SESSION_DESC: &str = "在当前工作区开一个干净会话";
        /// 命令：打开或克隆项目。
        pub const CMD_OPEN_PROJECT: &str = "打开或克隆项目";
        /// 命令说明：打开或克隆项目。
        pub const CMD_OPEN_PROJECT_DESC: &str = "三合一：打开目录 / 克隆 / 初始化";
        /// 命令：打开设置。
        pub const CMD_SETTINGS: &str = "打开设置";
        /// 命令说明：打开设置。
        pub const CMD_SETTINGS_DESC: &str = "7 分区设置弹窗";
        /// 命令：切换明暗主题。
        pub const CMD_TOGGLE_THEME: &str = "切换明暗主题";
        /// 命令说明：切换明暗主题。
        pub const CMD_TOGGLE_THEME_DESC: &str = "跟随系统或强制明暗";
        /// 命令：新建隔离 Worktree。
        pub const CMD_NEW_WORKTREE: &str = "新建隔离 Worktree";
        /// 命令说明：新建隔离 Worktree。
        pub const CMD_NEW_WORKTREE_DESC: &str = "并行开发互不干扰";
        /// 命令：运行全仓门禁。
        pub const CMD_CHECK_ALL: &str = "运行全仓门禁";

        /// 命令面板检索别名。
        pub const ALIASES_SETTINGS: &[&str] = &["settings", "preferences", "设置", "設定", "命令"];
        /// 命令面板检索别名。
        pub const ALIASES_THEME: &[&str] = &["theme", "appearance", "主题", "主題"];
        /// 命令面板检索别名。
        pub const ALIASES_PAIR: &[&str] = &["pair", "pairing", "配对", "配對"];
        /// 命令面板检索别名。
        pub const ALIASES_SCHEDULE: &[&str] = &["schedule", "automation", "调度", "排程"];

        /// 建议：审阅当前变更。
        pub const SUG_REVIEW_DIFF: &str = "审阅当前变更";
        /// 建议说明：审阅当前变更。
        pub const SUG_REVIEW_DIFF_DESC: &str = "右栏 Diff 与行号槽";
        /// 建议：手机扫码配对。
        pub const SUG_PAIR_MOBILE: &str = "手机扫码配对";
        /// 建议说明：手机扫码配对。
        pub const SUG_PAIR_MOBILE_DESC: &str = "局域网直连或加密中继";
        /// 建议：打开自动化调度中心。
        pub const SUG_SCHEDULES: &str = "打开自动化调度中心";
        /// 建议说明：打开自动化调度中心。
        pub const SUG_SCHEDULES_DESC: &str = "Schedules 与 Heartbeats";

        /// 空态：无匹配结果。
        pub const EMPTY_NO_MATCH: &str = "没有匹配结果";
        /// 空态提示：修正关键词或新建会话。
        pub const EMPTY_HINT: &str = "修正关键词，或按回车新建会话";

        /// 会话计数（`{agent}` 为代理名）。
        pub fn session_count(agent: impl Display) -> String {
            format!("{agent} 会话")
        }
    }

    /// 时间线（`timeline`）文案。
    pub mod timeline {
        /// 回退范围：仅分叉对话。
        pub const FORK_ONLY: &str = "仅分叉对话（保留当前磁盘代码不变）";
        /// 回退范围：仅回退工作树代码。
        pub const FILES_ONLY: &str = "仅回退工作树代码至该快照（保留后续对话记录）";
        /// 回退范围：代码与对话同步回退。
        pub const BOTH: &str = "代码与对话同步回退";
    }

    /// 壳层与通用控件（`ui`）文案。
    pub mod ui {
        use super::Display;

        /// 设置搜索不支持 Enter 提交的边界标题。
        pub const SETTINGS_SUBMIT_BOUNDARY_TITLE: &str = "设置搜索不支持 Enter 提交";
        /// 设置搜索的键盘说明。
        pub const SETTINGS_FILTER_HINT: &str =
            "分区过滤随输入即时生效；上下键切换分区，Tab 遍历控件，Esc 关闭设置";

        /// 轮次标签（`{index}` 为 1 基轮次号）。
        pub fn turn_label(index: impl Display) -> String {
            format!("第 {index} 轮")
        }
        /// 系统消息作者名。
        pub const SYSTEM_AUTHOR: &str = "系统";
        /// 已提交审计行（`{at}` 为提交时间）。
        pub fn submitted_audit(at: impl Display) -> String {
            format!("已提交 · {at}")
        }
        /// 已回答提问的标题（`{title}` 为原题）。
        pub fn answered_title(title: &str) -> String {
            format!("已回答 · {title}")
        }
        /// 审批结论：已允许一次。
        pub const APPROVE_ONCE: &str = "已允许一次";
        /// 审批结论：已允许本会话。
        pub const ALLOW_SESSION: &str = "已允许本会话";
        /// 审批结论：已拒绝并提交指引。
        pub const REJECT_WITH_GUIDANCE: &str = "已拒绝并提交指引";

        /// 会话状态：运行中。
        pub const STATUS_RUNNING: &str = "运行中";
        /// 会话状态：待确认。
        pub const STATUS_NEEDS_INPUT: &str = "待确认";
        /// 会话状态：失败。
        pub const STATUS_FAILED: &str = "失败";
        /// 会话状态：新完成。
        pub const STATUS_ATTENTION: &str = "新完成";
        /// 会话状态：空闲。
        pub const STATUS_IDLE: &str = "空闲";

        /// 树空态：未连接守护进程。
        pub const NO_DAEMON: &str = "尚未连接守护进程";
        /// 树空态：还没有项目。
        pub const NO_PROJECTS: &str = "还没有项目";
        /// 快速对话分组。
        pub const QUICK_CHAT: &str = "快速对话";
        /// 已归档分组。
        pub const ARCHIVED: &str = "已归档";

        /// 窗口控制：最小化。
        pub const WINDOW_MINIMIZE: &str = "最小化";
        /// 窗口控制：还原。
        pub const WINDOW_RESTORE: &str = "还原";
        /// 窗口控制：最大化。
        pub const WINDOW_MAXIMIZE: &str = "最大化";
        /// 窗口控制：关闭。
        pub const WINDOW_CLOSE: &str = "关闭";
    }

    /// 桌面进程入口（`main`）与启动守卫文案。
    pub mod shell {
        /// 启动日志标题。
        pub const STARTUP: &str = "Soxu 桌面工作台启动";
        /// 主窗口创建失败。
        pub const WINDOW_CREATE_FAILED: &str = "Soxu 主窗口创建失败";
        /// 焦点栈守卫。
        pub const FOCUS_STACK_GUARD: &str = "焦点栈必须保持 7 层";
        /// 最窄视口守卫。
        pub const NARROW_VIEWPORT_GUARD: &str = "不得低于规范支持的最窄 320px 视口";
    }
}
