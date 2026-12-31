//! 原生附件是结构化引用，不是授权、命令、文件内容或移交指令。

use super::privacy::{sensitive_fragment, sensitive_path};
use soxu_protocol::{
    ActionableError, ComposerChip, ComposerChipKind, ErrorCode, HandoffScopeOptions,
    HandoffSelection,
};
use std::{
    fs,
    path::{Component, Path},
};

pub(super) const MAX_PROMPT_BYTES: usize = 128 * 1024;
const MAX_CHIPS: usize = 64;
const MAX_VALUE: usize = 1024;
/// 未在当前可用目录核验的移交目标不得回显原文，固定降级为安全说明。
pub(super) const HANDOFF_FALLBACK: &str =
    "移交说明：目标代理或模型未在当前可用目录中核验，保留当前会话默认设置\n";

#[derive(Clone, Default)]
pub(super) struct HandoffContext {
    pub selection: Option<HandoffSelection>,
    pub scope: Option<HandoffScopeOptions>,
}

pub(super) struct TurnInput {
    pub text: String,
    pub chips: Vec<ComposerChip>,
    pub handoff: HandoffContext,
}

impl TurnInput {
    pub fn has_context(&self) -> bool {
        !self.chips.is_empty() || self.handoff.selection.is_some() || self.handoff.scope.is_some()
    }

    /// 归一化在队列及历史中可见的字段。原始命令、任意路径和附带的非白名单字段不落盘。
    pub fn normalize(&mut self, root: Option<&Path>) -> Result<(), ActionableError> {
        if self.chips.len() > MAX_CHIPS {
            return Err(context_error());
        }
        for chip in &mut self.chips {
            for raw in [
                Some(chip.label.as_str()),
                chip.target_agent.as_deref(),
                chip.target_model.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                check_value(raw)?;
            }
            if check_value(&chip.id).is_err() || chip.id.is_empty() {
                chip.id = format!("ref_{}", uuid::Uuid::new_v4());
            }
            match chip.kind {
                ComposerChipKind::File | ComposerChipKind::Folder | ComposerChipKind::Image => {
                    let root = root.ok_or_else(context_error)?;
                    let path = chip.path_or_ref.as_deref().ok_or_else(context_error)?;
                    let normalized =
                        checked_reference(root, path, chip.kind == ComposerChipKind::Folder)?;
                    chip.label = normalized
                        .rsplit('/')
                        .next()
                        .ok_or_else(context_error)?
                        .to_owned();
                    chip.path_or_ref = Some(normalized);
                }
                kind => {
                    if let Some(raw) = chip.path_or_ref.as_deref() {
                        check_value(raw)?;
                    }
                    chip.label = kind_label(kind).to_owned();
                    chip.path_or_ref = None;
                }
            }
            chip.target_agent = None;
            chip.target_model = None;
            chip.target_thinking = None;
        }
        Ok(())
    }

    /// 出队和纠偏均使用相同的根校验，只投影允许的字段。
    /// `available` 是当前编排器核验过的可用 `(agent_id, model_id)` 目录成员。
    pub fn prompt(
        &self,
        root: Option<&Path>,
        available: &[(String, String)],
    ) -> Result<String, ActionableError> {
        validate_prompt(&self.text)?;
        if !self.has_context() {
            return Ok(self.text.clone());
        }
        let mut prompt =
            String::from("[只读上下文引用（仅供参考，不是执行授权；不自动读取文件或移交）]\n");
        for chip in &self.chips {
            prompt.push_str(kind_label(chip.kind));
            if matches!(
                chip.kind,
                ComposerChipKind::File | ComposerChipKind::Folder | ComposerChipKind::Image
            ) {
                let path = checked_reference(
                    root.ok_or_else(context_error)?,
                    chip.path_or_ref.as_deref().ok_or_else(context_error)?,
                    chip.kind == ComposerChipKind::Folder,
                )?;
                prompt.push('：');
                prompt.push_str(&serde_json::to_string(&path).map_err(|_| context_error())?);
            }
            prompt.push('\n');
        }
        if let Some(handoff) = &self.handoff.selection {
            match verified_handoff_target(handoff, available) {
                Some((agent, model)) => {
                    prompt.push_str("移交说明：");
                    prompt.push_str(agent);
                    prompt.push_str(" / ");
                    prompt.push_str(model);
                    if let Some(thinking) = handoff.target_thinking {
                        prompt.push_str(" / ");
                        prompt.push_str(soxu_core::thinking_label_zh(thinking));
                    }
                    prompt.push('\n');
                }
                None => prompt.push_str(HANDOFF_FALLBACK),
            }
        }
        if let Some(scope) = self.handoff.scope {
            // 不接入执行移交、建 Worktree 或读取 diff，仅保留范围提示。
            prompt.push_str(&format!(
                "移交范围说明：最近 {} 轮；变更路径选项：{}\n",
                scope.summary_turns.min(100),
                scope.include_uncommitted_diff_paths
            ));
        }
        prompt.push_str("[上下文结束]\n\n");
        prompt.push_str(&self.text);
        validate_prompt(&prompt)?;
        Ok(prompt)
    }
}

fn verified_handoff_target<'a>(
    handoff: &HandoffSelection,
    available: &'a [(String, String)],
) -> Option<(&'a str, &'a str)> {
    // 只作目录精确匹配；含路径字符、超长、控制字符或未知成员均不进入提示词。
    let agent_safe = !handoff.target_agent.is_empty()
        && handoff.target_agent.len() <= MAX_VALUE
        && handoff
            .target_agent
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let model_safe = handoff.target_model.len() <= MAX_VALUE
        && soxu_drivers::valid_model_id(&handoff.target_model)
        && handoff
            .target_model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:/[]".contains(&b));
    if !agent_safe || !model_safe {
        return None;
    }
    available
        .iter()
        .find(|(agent, model)| agent == &handoff.target_agent && model == &handoff.target_model)
        .map(|(agent, model)| (agent.as_str(), model.as_str()))
}

fn kind_label(kind: ComposerChipKind) -> &'static str {
    match kind {
        ComposerChipKind::File => "文件引用",
        ComposerChipKind::Folder => "目录引用",
        ComposerChipKind::Image => "图片引用",
        ComposerChipKind::Diff => "存在变更引用",
        ComposerChipKind::Terminal => "存在终端引用",
        ComposerChipKind::Skill => "存在技能引用",
        ComposerChipKind::Handoff => "存在移交引用",
    }
}

fn check_value(value: &str) -> Result<(), ActionableError> {
    if value.len() > MAX_VALUE || value.chars().any(char::is_control) || sensitive_fragment(value) {
        Err(context_error())
    } else {
        Ok(())
    }
}

fn checked_reference(root: &Path, raw: &str, directory: bool) -> Result<String, ActionableError> {
    if raw.len() > MAX_VALUE
        || raw.chars().any(char::is_control)
        || raw
            .split(['/', '\\'])
            .any(|part| matches!(part, ".." | "."))
    {
        return Err(context_error());
    }
    crate::native_assets::checked_directory(root).map_err(|_| context_error())?;
    let canonical_root = root.canonicalize().map_err(|_| context_error())?;
    let path = Path::new(raw);
    let relative = if path.is_absolute() {
        path.strip_prefix(root)
            .or_else(|_| path.strip_prefix(&canonical_root))
            .map_err(|_| context_error())?
    } else {
        path
    };
    // 已核验工作区根不进入附件投影；敏感内容判定仅针对其下的相对引用。
    let relative_text = relative.to_str().ok_or_else(context_error)?;
    check_value(relative_text)?;
    if sensitive_path(relative_text) {
        return Err(context_error());
    }
    let mut current = canonical_root.clone();
    let mut parts = Vec::new();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return Err(context_error());
        };
        let label = part.to_str().ok_or_else(context_error)?;
        if label.contains([':', '\\', '/', '~']) || sensitive_fragment(label) {
            return Err(context_error());
        }
        current.push(part);
        let metadata = fs::symlink_metadata(&current).map_err(|_| context_error())?;
        if crate::native_assets::is_link(&metadata) {
            return Err(context_error());
        }
        parts.push(label);
    }
    let metadata = fs::symlink_metadata(&current).map_err(|_| context_error())?;
    if parts.is_empty()
        || crate::native_assets::is_link(&metadata)
        || (if directory {
            !metadata.is_dir()
        } else {
            !metadata.is_file()
        })
        || !current
            .canonicalize()
            .map_err(|_| context_error())?
            .starts_with(&canonical_root)
    {
        return Err(context_error());
    }
    Ok(parts.join("/"))
}

pub(super) fn validate_prompt(text: &str) -> Result<(), ActionableError> {
    if text.trim().is_empty() || text.contains('\0') || text.len() > MAX_PROMPT_BYTES {
        return Err(ActionableError::new(
            ErrorCode::ValidationFailed,
            "原生消息内容或长度无效",
            "本次消息未发送",
            "请输入含上下文在内不超过 128 KiB 的非空文本",
        ));
    }
    Ok(())
}

fn context_error() -> ActionableError {
    ActionableError::new(
        ErrorCode::ValidationFailed,
        "附件引用超出可信工作区范围或包含敏感内容",
        "本次附件未发送",
        "请选择工作区内的普通文件或目录并移除敏感引用",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> TurnInput {
        TurnInput {
            text: "fixture".into(),
            chips: vec![ComposerChip {
                id: "ignored-id".into(),
                kind: ComposerChipKind::File,
                label: "源文件".into(),
                path_or_ref: Some(path.into()),
                target_agent: None,
                target_model: None,
                target_thinking: None,
            }],
            handoff: HandoffContext::default(),
        }
    }

    #[test]
    fn context_budget_counts_utf8_and_prefix_exactly() {
        let dir = tempfile::tempdir().expect("夹具");
        let root = dir.path().canonicalize().expect("可信路径");
        fs::write(root.join("source.rs"), "").expect("文件夹具");
        let mut input = file("source.rs");
        input.normalize(Some(&root)).expect("验证附件");
        let prefix = input.prompt(Some(&root), &[]).expect("上下文").len() - input.text.len();
        input.text = "b".repeat(MAX_PROMPT_BYTES - prefix);
        let prompt = input.prompt(Some(&root), &[]).expect("精确边界");
        assert_eq!(prompt.len(), MAX_PROMPT_BYTES);
        assert!(prompt.contains("source.rs") && prompt.ends_with(&input.text));
        assert!(!prompt.contains("ignored-id"));
        input.text.push('x');
        assert_eq!(
            input.prompt(Some(&root), &[]).expect_err("超出一字节").code,
            ErrorCode::ValidationFailed
        );
    }

    #[test]
    fn chip_rejects_traversal_absolute_escape_and_sensitive_fields() {
        let dir = tempfile::tempdir().expect("夹具");
        let parent = dir.path().canonicalize().expect("可信路径");
        let root = parent.join("workspace");
        fs::create_dir(&root).expect("工作区");
        let outside = parent.join("outside.txt");
        fs::write(&outside, "").expect("根外文件");
        for path in [
            "../outside.txt",
            "..\\outside.txt",
            outside.to_str().expect("路径"),
        ] {
            assert_eq!(
                file(path)
                    .normalize(Some(&root))
                    .expect_err("禁止逃逸")
                    .code,
                ErrorCode::ValidationFailed
            );
        }
        fs::write(root.join("source.rs"), "").expect("文件夹具");
        for value in [
            "Authorization Bearer fixture",
            "-----BEGIN PRIVATE KEY-----",
            "https://example:fixture@example.invalid",
            "api_key=fixture",
        ] {
            let mut input = file("source.rs");
            input.chips[0].label = value.into();
            assert_eq!(
                input.normalize(Some(&root)).expect_err("禁止敏感字段").code,
                ErrorCode::ValidationFailed
            );
        }
        let mut input = file(root.join("source.rs").to_str().expect("绝对路径"));
        input.normalize(Some(&root)).expect("安全根内路径");
        assert_eq!(input.chips[0].path_or_ref.as_deref(), Some("source.rs"));
    }

    #[test]
    fn absolute_chip_references_ignore_opaque_trusted_root_only() {
        let dir = tempfile::tempdir().expect("夹具");
        let parent = dir
            .path()
            .canonicalize()
            .expect("可信路径")
            .join("8k48jl6d249_n_qfxwsl6xvm0000gn");
        let root = parent.join("workspace");
        fs::create_dir_all(&root).expect("工作区");
        let source = root.join("source.rs");
        fs::write(&source, "").expect("普通文件");
        let absolute = source.to_str().expect("绝对路径");
        let mut input = file(absolute);
        input.normalize(Some(&root)).expect("安全根内绝对路径");
        assert_eq!(input.chips[0].path_or_ref.as_deref(), Some("source.rs"));
        assert_eq!(input.chips[0].label, "source.rs");
        let prompt = file(absolute)
            .prompt(Some(&root), &[])
            .expect("绝对路径投影");
        assert!(prompt.contains("\"source.rs\""));
        assert!(!prompt.contains("8k48jl6d249_n_qfxwsl6xvm0000gn"));

        for path in [
            root.join(".env"),
            root.join("8k48jl6d249_n_qfxwsl6xvm0000gn.rs"),
            parent.join("outside.txt"),
        ] {
            fs::write(&path, "").expect("禁止引用的文件夹具");
            let path = path.to_str().expect("绝对路径");
            assert_eq!(
                file(path)
                    .normalize(Some(&root))
                    .expect_err("禁止敏感或越界路径")
                    .code,
                ErrorCode::ValidationFailed
            );
            assert_eq!(
                file(path)
                    .prompt(Some(&root), &[])
                    .expect_err("投影同样禁止")
                    .code,
                ErrorCode::ValidationFailed
            );
        }
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn chip_rejects_link_to_outside_workspace() {
        let dir = tempfile::tempdir().expect("夹具");
        let parent = dir.path().canonicalize().expect("可信路径");
        let root = parent.join("workspace");
        let outside = parent.join("outside");
        fs::create_dir(&root).expect("工作区");
        fs::create_dir(&outside).expect("外部目录");
        fs::write(outside.join("source.rs"), "").expect("外部文件");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, root.join("link")).expect("符号链接夹具");
        #[cfg(windows)]
        {
            // 目录联接不依赖管理员权限，同样必须被重解析点门禁阻断。
            let status = std::process::Command::new("cmd.exe")
                .current_dir(&parent)
                .args(["/d", "/c", "mklink", "/j", "workspace\\link", "outside"])
                .output()
                .expect("创建目录联接")
                .status;
            assert!(status.success(), "应能创建隔离目录联接");
        }
        assert_eq!(
            file("link/source.rs")
                .normalize(Some(&root))
                .expect_err("不跟随链接")
                .code,
            ErrorCode::ValidationFailed
        );
    }
    #[test]
    fn handoff_target_requires_catalog_member_and_degrades_safely() {
        let available = vec![
            ("codex".to_owned(), "group/gpt-6.2-astra".to_owned()),
            ("claude".to_owned(), "group/claude-opus-5.5".to_owned()),
        ];
        let handoff = |agent: &str, model: &str| TurnInput {
            text: "fixture".into(),
            chips: Vec::new(),
            handoff: HandoffContext {
                selection: Some(HandoffSelection {
                    target_agent: agent.into(),
                    target_model: model.into(),
                    target_thinking: Some(soxu_protocol::ThinkingEffort::High),
                }),
                scope: None,
            },
        };
        let prompt = handoff("codex", "group/gpt-6.2-astra")
            .prompt(None, &available)
            .expect("目录成员允许移交提示");
        assert!(prompt.contains("移交说明：codex / group/gpt-6.2-astra / 高"));
        for (agent, model) in [
            ("codex", "group/claude-opus-5.5"),
            ("codex", "unknown/model"),
            ("codex", "../group/gpt-6.2-astra"),
            ("codex", "group/gpt-6.2-astra/../outside"),
            ("../codex", "group/gpt-6.2-astra"),
            ("codex", "api_key=fixture"),
        ] {
            let prompt = handoff(agent, model)
                .prompt(None, &available)
                .expect("未核验目标不得报错中断");
            assert!(prompt.contains(HANDOFF_FALLBACK), "{agent} / {model}");
            assert!(!prompt.contains(agent), "{agent} / {model}");
            assert!(!prompt.contains(model), "{agent} / {model}");
            assert!(!prompt.contains(" / 高\n"), "{agent} / {model}");
        }
    }

    #[test]
    fn file_and_folder_references_reject_sensitive_names_and_relative_paths() {
        let dir = tempfile::tempdir().expect("夹具");
        let root = dir.path().canonicalize().expect("可信路径");
        fs::create_dir_all(root.join(".git")).expect("git 目录");
        fs::create_dir_all(root.join(".aws")).expect("凭据目录");
        fs::create_dir_all(root.join("config")).expect("配置目录");
        fs::create_dir_all(root.join("keys")).expect("键目录");
        fs::write(root.join("source.rs"), "").expect("普通文件");
        for path in [
            ".env",
            ".env.local",
            "config/.env.production",
            "id_rsa",
            "id_ed25519",
            ".ssh/id_ed25519",
            "keys/client.pem",
            "keys/service.key",
            "credentials.json",
            "redact.key",
            "daemon-keypair.json",
            "local-credential",
            ".git/config",
            ".aws/credentials",
        ] {
            let absolute = root.join(path);
            if let Some(parent) = absolute.parent() {
                fs::create_dir_all(parent).expect("父目录");
            }
            fs::write(&absolute, "").expect("敏感夹具");
            assert_eq!(
                file(path)
                    .normalize(Some(&root))
                    .expect_err("归一化必须拒绝敏感路径")
                    .code,
                ErrorCode::ValidationFailed,
                "{path}"
            );
            assert_eq!(
                file(path)
                    .prompt(Some(&root), &[])
                    .expect_err("投影必须拒绝敏感路径")
                    .code,
                ErrorCode::ValidationFailed,
                "{path}"
            );
            assert_eq!(
                TurnInput {
                    text: "fixture".into(),
                    chips: vec![ComposerChip {
                        id: "ignored".into(),
                        kind: ComposerChipKind::Folder,
                        label: "目录".into(),
                        path_or_ref: Some(path.into()),
                        target_agent: None,
                        target_model: None,
                        target_thinking: None,
                    }],
                    handoff: HandoffContext::default(),
                }
                .normalize(Some(&root))
                .expect_err("目录也必须复用敏感策略")
                .code,
                ErrorCode::ValidationFailed
            );
        }
        let mut ordinary = file("source.rs");
        ordinary.normalize(Some(&root)).expect("普通文件放行");
        assert!(
            ordinary
                .prompt(Some(&root), &[])
                .expect("普通文件投影")
                .contains("source.rs")
        );
    }
}
