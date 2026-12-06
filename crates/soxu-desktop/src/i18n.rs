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
