use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::{DriverError, NativeCliKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlSupport {
    Native,
    Process,
    DeferredToCaller,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub stream: bool,
    pub ephemeral: bool,
    pub queue: ControlSupport,
    pub steer: ControlSupport,
    pub interrupt: ControlSupport,
    pub discover_history: bool,
    pub resume: bool,
    pub fork: bool,
    /// 适配器是否已核验可把松散的网关路由组标识透传给原生 CLI。
    /// 只有在该驱动确实支持网关模型参数时才能声明协同模型。
    pub gateway_model_routing: bool,
}

impl NativeCliKind {
    /// 表示适配器实现的接口。CLI 是否已安装、其版本及登录状态由部署环境决定。
    pub const fn capabilities(self) -> Capabilities {
        use ControlSupport::{DeferredToCaller, Native, Process, Unavailable};

        let pi = matches!(self, Self::Pi);
        Capabilities {
            stream: true,
            ephemeral: matches!(
                self,
                Self::Codex | Self::Pi | Self::ClaudeCode | Self::QwenCode
            ),
            queue: if pi { Native } else { DeferredToCaller },
            steer: if pi { Native } else { Unavailable },
            interrupt: if pi { Native } else { Process },
            discover_history: !matches!(self, Self::OpenCode | Self::Antigravity),
            resume: true,
            fork: matches!(
                self,
                Self::ClaudeCode | Self::Codex | Self::Pi | Self::OpenCode | Self::QwenCode
            ),
            gateway_model_routing: matches!(self, Self::ClaudeCode | Self::Codex | Self::Pi),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Persistence {
    Native,
    Ephemeral,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunTarget {
    /// Daemon 提供其创建并管理的独立目录。
    QuickChat(PathBuf),
    Directory(PathBuf),
}

impl RunTarget {
    pub fn directory(&self) -> &Path {
        match self {
            Self::QuickChat(path) | Self::Directory(path) => path,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionMode {
    New,
    /// Pi 接受绝对会话文件路径或原生 ID，其他 CLI 接受原生 ID。
    Resume(OsString),
    Fork(OsString),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RunPermission {
    #[default]
    ReadOnly,
    Plan,
    Ask,
    AutoEdit,
    FullAccess,
}

impl NativeCliKind {
    /// 仅声明当前无交互适配器可兑现的权限。其他档位必须在启动前拒绝。
    pub const fn supports_permission(self, permission: RunPermission) -> bool {
        matches!(
            (self, permission),
            (_, RunPermission::ReadOnly)
                | (Self::Codex | Self::ClaudeCode, RunPermission::AutoEdit)
                | (Self::ClaudeCode, RunPermission::Plan)
        )
    }

    pub const fn supports_thinking(self) -> bool {
        matches!(self, Self::Codex | Self::ClaudeCode | Self::Pi)
    }
}

pub struct RunRequest {
    pub target: RunTarget,
    pub prompt: String,
    pub model: Option<String>,
    pub permission: RunPermission,
    pub thinking: Option<String>,
    pub persistence: Persistence,
    pub session: SessionMode,
}

impl RunRequest {
    pub fn new(target: RunTarget, prompt: impl Into<String>) -> Self {
        Self {
            target,
            prompt: prompt.into(),
            model: None,
            permission: RunPermission::ReadOnly,
            thinking: None,
            persistence: Persistence::Native,
            session: SessionMode::New,
        }
    }
}

pub(crate) enum Input {
    Text,
    Rpc,
    Argument,
}

/// CLI 模型值必须是单个受限参数，不能解释为选项。
pub fn valid_model_id(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 256
        && !model.starts_with('-')
        && !model
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
}

pub(crate) fn invocation(
    kind: NativeCliKind,
    request: &RunRequest,
) -> Result<(Vec<OsString>, Input), DriverError> {
    use NativeCliKind::{Antigravity, ClaudeCode, Codex, Copilot, OpenCode, Pi, QwenCode};

    let capabilities = kind.capabilities();
    let ephemeral = request.persistence == Persistence::Ephemeral;
    let session = match &request.session {
        SessionMode::New => None,
        SessionMode::Resume(id) => Some((false, id)),
        SessionMode::Fork(id) if capabilities.fork => Some((true, id)),
        SessionMode::Fork(_) => return Err(DriverError::Unsupported("fork")),
    };
    if ephemeral && !capabilities.ephemeral {
        return Err(DriverError::Unsupported("ephemeral"));
    }
    if ephemeral && session.is_some() {
        return Err(DriverError::InvalidRequest("ephemeral resume/fork"));
    }
    if request.prompt.trim().is_empty() || request.prompt.contains('\0') {
        return Err(DriverError::InvalidRequest("prompt"));
    }
    if let Some((_, id)) = session {
        let valid = id.to_str().is_some_and(|id| {
            (!id.is_empty()
                && !id.starts_with('-')
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte)))
                || (kind == Pi && Path::new(id).is_absolute())
        });
        if !valid {
            return Err(DriverError::InvalidRequest("session id"));
        }
    }

    if !kind.supports_permission(request.permission)
        || (matches!(request.target, RunTarget::QuickChat(_))
            && request.permission != RunPermission::ReadOnly)
    {
        return Err(DriverError::Unsupported("permission"));
    }
    let (base, input): (&[&str], _) = match kind {
        Codex if request.permission == RunPermission::AutoEdit => (
            &[
                "--ask-for-approval",
                "never",
                "-c",
                "sandbox_mode=\"workspace-write\"",
                "exec",
            ],
            Input::Text,
        ),
        ClaudeCode if request.permission != RunPermission::ReadOnly => (
            &[
                "--print",
                "--verbose",
                "--output-format",
                "stream-json",
                "--include-partial-messages",
                "--setting-sources",
                "user",
                "--strict-mcp-config",
                "--mcp-config",
                "{\"mcpServers\":{}}",
                "--disable-slash-commands",
            ],
            Input::Text,
        ),
        Codex => (
            &[
                "--ask-for-approval",
                "never",
                "-c",
                "sandbox_mode=\"read-only\"",
                "exec",
            ],
            Input::Text,
        ),
        ClaudeCode => (
            &[
                "--print",
                "--verbose",
                "--output-format",
                "stream-json",
                "--include-partial-messages",
                "--tools",
                "",
                "--strict-mcp-config",
                "--mcp-config",
                "{\"mcpServers\":{}}",
                "--safe-mode",
                "--restricted",
                "--disable-slash-commands",
            ],
            Input::Text,
        ),
        Pi => (
            &[
                "--mode",
                "rpc",
                "--no-tools",
                "--no-extensions",
                "--no-mcp",
                "--no-skills",
                "--no-prompt-templates",
                "--no-context-files",
                "--no-approve",
                "--offline",
            ],
            Input::Rpc,
        ),
        OpenCode => (&["run", "--format", "json"], Input::Text),
        Antigravity => (
            &[
                "--output-format",
                "stream-json",
                "--sandbox",
                "--disable-slash-commands",
                "--settings",
                r#"{"modelProvider":"gemini","toolPermission":"strict","allowNonWorkspaceAccess":false,"permissions":{"deny":["read_file(*)","write_file(*)","command(*)","read_url(*)","execute_url(*)","mcp(*)"]}}"#,
            ],
            Input::Argument,
        ),
        Copilot => (
            &[
                "--output-format",
                "json",
                "--no-ask-user",
                "--disable-builtin-mcps",
                "--no-auto-update",
                "--no-custom-instructions",
                "--disable-client-telemetry",
                "--available-tools=soxu_no_native_tools",
                "--stream",
                "on",
            ],
            Input::Text,
        ),
        QwenCode => (
            &[
                "--output-format",
                "stream-json",
                "--include-partial-messages",
                "--bare",
                "--safe-mode",
                "--approval-mode",
                "plan",
                "--max-tool-calls",
                "0",
                "--exclude-tools",
                "edit",
                "get_goal",
                "notebook_edit",
                "read_file",
                "run_shell_command",
                "update_goal",
            ],
            Input::Text,
        ),
    };
    let mut args: Vec<OsString> = base.iter().map(OsString::from).collect();
    if let Some(thinking) = &request.thinking {
        if !matches!(
            thinking.as_str(),
            "low" | "medium" | "high" | "xhigh" | "max"
        ) {
            return Err(DriverError::InvalidRequest("thinking"));
        }
        match kind {
            // Codex 的 --effort 属于 exec/resume 子命令，在确定子命令后再添加。
            Codex => {}
            ClaudeCode => args.extend(["--effort".into(), thinking.into()]),
            Pi => args.extend(["--thinking".into(), thinking.into()]),
            _ => {}
        }
    }
    if kind == ClaudeCode && request.permission != RunPermission::ReadOnly {
        if request.permission == RunPermission::Plan {
            args.extend(["--tools", "Read,Grep,Glob"].map(OsString::from));
        }
        args.extend(
            [
                "--permission-mode",
                if request.permission == RunPermission::Plan {
                    "plan"
                } else {
                    "acceptEdits"
                },
            ]
            .map(OsString::from),
        );
    }
    if kind == Codex {
        args.extend(session.map(|(fork, _)| OsString::from(if fork { "fork" } else { "resume" })));
        args.extend(["--json", "--skip-git-repo-check"].map(OsString::from));
        if let Some(thinking) = &request.thinking {
            args.extend(["--effort".into(), thinking.into()]);
        }
        if session.is_none() {
            args.extend(
                [
                    "--sandbox",
                    if request.permission == RunPermission::AutoEdit {
                        "workspace-write"
                    } else {
                        "read-only"
                    },
                ]
                .map(OsString::from),
            );
        }
    }
    if ephemeral {
        args.extend(
            match kind {
                Codex => &["--ephemeral"][..],
                ClaudeCode => &["--no-session-persistence"],
                Pi => &["--no-session"],
                QwenCode => &["--chat-recording=false"],
                _ => return Err(DriverError::Unsupported("ephemeral")),
            }
            .iter()
            .map(OsString::from),
        );
    }
    if let Some(model) = &request.model {
        if !valid_model_id(model) {
            return Err(DriverError::InvalidRequest("model"));
        }
        if matches!(kind, Codex | ClaudeCode | Pi) {
            args.extend(["--model".into(), model.into()]);
        } else {
            args.push(format!("--model={model}").into());
        }
    }
    if let Some((fork, id)) = session {
        let flag = match kind {
            Codex => None,
            ClaudeCode | QwenCode => Some("--resume"),
            Pi if fork => Some("--fork"),
            Pi | OpenCode => Some("--session"),
            Antigravity => Some("--conversation"),
            Copilot => None,
        };
        if fork && matches!(kind, ClaudeCode | QwenCode | OpenCode) {
            args.push(
                if kind == OpenCode {
                    "--fork"
                } else {
                    "--fork-session"
                }
                .into(),
            );
        }
        if kind == Copilot {
            let mut argument = OsString::from("--resume=");
            argument.push(id);
            args.push(argument);
        } else {
            args.extend(flag.map(OsString::from));
            args.push(id.clone());
        }
    }
    match kind {
        Codex => args.push("-".into()),
        Antigravity => args.push(format!("--print={}", request.prompt).into()),
        _ => {}
    }
    Ok((args, input))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_permission_matrix_matches_arguments_and_fails_closed() {
        for kind in NativeCliKind::ALL {
            for permission in [
                RunPermission::ReadOnly,
                RunPermission::Plan,
                RunPermission::Ask,
                RunPermission::AutoEdit,
                RunPermission::FullAccess,
            ] {
                let mut request =
                    RunRequest::new(RunTarget::Directory(PathBuf::from("project")), "fixture");
                assert_eq!(request.permission, RunPermission::ReadOnly);
                assert!(request.thinking.is_none());
                request.permission = permission;
                let result = invocation(kind, &request);
                let supported = matches!(
                    (kind, permission),
                    (_, RunPermission::ReadOnly)
                        | (
                            NativeCliKind::Codex | NativeCliKind::ClaudeCode,
                            RunPermission::AutoEdit
                        )
                        | (NativeCliKind::ClaudeCode, RunPermission::Plan)
                );
                assert_eq!(result.is_ok(), supported, "{kind:?}/{permission:?}");
                if let Ok((args, _)) = result {
                    match (kind, permission) {
                        (NativeCliKind::Codex, RunPermission::AutoEdit) => {
                            assert_eq!(
                                &args[..5],
                                [
                                    "--ask-for-approval",
                                    "never",
                                    "-c",
                                    "sandbox_mode=\"workspace-write\"",
                                    "exec"
                                ]
                            );
                            assert!(
                                args.windows(2)
                                    .any(|pair| pair == ["--sandbox", "workspace-write"])
                            );
                        }
                        (
                            NativeCliKind::ClaudeCode,
                            RunPermission::Plan | RunPermission::AutoEdit,
                        ) => {
                            let mode = if permission == RunPermission::Plan {
                                "plan"
                            } else {
                                "acceptEdits"
                            };
                            assert!(
                                args.windows(2)
                                    .any(|pair| pair == ["--permission-mode", mode])
                            );
                            assert!(
                                !args
                                    .iter()
                                    .any(|arg| arg == "--dangerously-skip-permissions")
                            );
                            if permission == RunPermission::Plan {
                                assert!(
                                    args.windows(2)
                                        .any(|pair| pair == ["--tools", "Read,Grep,Glob"])
                                );
                            } else {
                                assert!(!args.iter().any(|arg| arg == "--tools"));
                            }
                        }
                        _ => {}
                    }
                }
                request.target = RunTarget::QuickChat(PathBuf::from("quick"));
                assert_eq!(
                    invocation(kind, &request).is_ok(),
                    permission == RunPermission::ReadOnly
                );
            }
        }
    }

    #[test]
    fn model_and_reasoning_are_independent_arguments() {
        for kind in [
            NativeCliKind::Codex,
            NativeCliKind::ClaudeCode,
            NativeCliKind::Pi,
        ] {
            let mut request =
                RunRequest::new(RunTarget::Directory(PathBuf::from("project")), "fixture");
            request.model = Some("group/fixture".to_owned());
            request.thinking = Some("high".to_owned());
            let (args, _) = invocation(kind, &request).expect("有效参数");
            assert!(
                args.windows(2)
                    .any(|pair| pair == ["--model", "group/fixture"])
            );
            assert!(
                !args
                    .iter()
                    .any(|arg| arg.to_string_lossy().starts_with("--model="))
            );
            assert!(match kind {
                NativeCliKind::Codex => args.windows(2).any(|pair| pair == ["--effort", "high"]),
                NativeCliKind::ClaudeCode =>
                    args.windows(2).any(|pair| pair == ["--effort", "high"]),
                NativeCliKind::Pi => args.windows(2).any(|pair| pair == ["--thinking", "high"]),
                _ => false,
            });
            if kind == NativeCliKind::Codex {
                request.session = SessionMode::Resume("fixture-session".into());
                let (resume, _) = invocation(kind, &request).expect("续接参数");
                assert_eq!(
                    &resume[5..],
                    [
                        "resume",
                        "--json",
                        "--skip-git-repo-check",
                        "--effort",
                        "high",
                        "--model",
                        "group/fixture",
                        "fixture-session",
                        "-"
                    ]
                );
            }
            for invalid in ["", "-flag", "with space", "with\nnewline", "nul\0", "tab\t"] {
                request.model = Some(invalid.into());
                assert!(matches!(
                    invocation(kind, &request),
                    Err(DriverError::InvalidRequest("model"))
                ));
            }
            request.model = Some("a".repeat(257));
            assert!(matches!(
                invocation(kind, &request),
                Err(DriverError::InvalidRequest("model"))
            ));
            request.model = Some("group/fixture".into());
            request.thinking = Some("high\";invalid".to_owned());
            assert!(matches!(
                invocation(kind, &request),
                Err(DriverError::InvalidRequest("thinking"))
            ));
        }
    }
}
