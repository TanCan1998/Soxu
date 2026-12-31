//! 已检出 Worktree 的宿主登记与 direct MCP 上下文准备。
//! 首轮、续接与 FIFO 出队共用原生启动门禁。

use super::{
    DaemonState, assert_event_order_lock_not_held, internal_err, lock_err,
    worktrees_manifest::CheckedWorktree,
};
use anyhow::{Result, anyhow, ensure};
use soxu_git::{
    CheckoutStatus, GitProbe, LocalProject, RegistrationOutcome, WorktreeHead,
    WorktreeLifecycleError, WorktreeRegistrationCoordinator, WorktreeRegistrationRequest,
};
use soxu_magpie::{
    EnvironmentMode, WorktreeContext, WorktreeContextError, WorktreeDirectory,
    prepare_worktree_context,
};
use soxu_protocol::{
    ActionableError, ErrorCode, SoxuPreferences, StateSnapshot, WorkspaceIsolation,
    WorkspaceSummary,
};
use std::path::{Path, PathBuf};
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard},
};

/// 宿主授权的一次接入请求。路径和协调域由本机可信调用方指定。
pub struct WorktreeAdmissionRequest<'a> {
    pub state_root: &'a Path,
    pub request_id: &'a str,
    pub target: &'a Path,
    pub environment_mode: EnvironmentMode,
    pub magpie_config_dir: Option<&'a Path>,
}

/// 宿主授权的一次生产 Worktree 创建请求。
///
/// 默认基准提交与目标容器分别由 `default_branch` 与 `worktree_location`
/// 偏好解析；调用方只给出稳定的请求标识、目标名与待创建分支引用。
pub struct WorktreeCreationRequest<'a> {
    pub state_root: &'a Path,
    pub request_id: &'a str,
    pub project_id: &'a str,
    pub target_name: &'a str,
    pub branch_ref: &'a str,
    pub environment_mode: EnvironmentMode,
    pub magpie_config_dir: Option<&'a Path>,
}

/// Git 检出复核通过后的宿主登记结果。
#[derive(Debug)]
pub enum WorktreeAdmission {
    Ready {
        workspace: WorkspaceSummary,
        context: WorktreeContext,
    },
    ContextFailed {
        workspace: WorkspaceSummary,
        error: WorktreeContextError,
    },
}

pub(super) enum WorktreeLifecycle {
    Preparing,
    Ready(Box<CheckedWorktree>),
    NeedsRecovery,
    Starting,
}

/// 事务前采集的只读视图。持有门禁使复核代次在快照发布之前保持稳定。
pub(super) struct WorktreeSnapshot<'a> {
    _lifecycle: MutexGuard<'a, BTreeMap<String, WorktreeLifecycle>>,
    ready: BTreeMap<String, PathBuf>,
}

impl WorktreeSnapshot<'_> {
    pub(super) fn apply(&self, snapshot: &mut StateSnapshot) {
        for workspace in &mut snapshot.workspaces {
            if matches!(workspace.isolation, WorkspaceIsolation::Worktree { .. })
                && !workspace.needs_recovery
                && self
                    .ready
                    .get(&workspace.workspace_id)
                    .map(PathBuf::as_path)
                    != Some(Path::new(&workspace.display_path))
            {
                workspace.needs_recovery = true;
                workspace.recovery_reason = Some("Worktree 需要重新通过宿主接入复核".to_owned());
            }
        }
    }
}

struct Preparation<'a> {
    states: &'a Mutex<BTreeMap<String, WorktreeLifecycle>>,
    id: String,
}

impl Drop for Preparation<'_> {
    fn drop(&mut self) {
        assert_event_order_lock_not_held("Worktree 准备收尾");
        if let Ok(mut states) = self.states.lock()
            && matches!(states.get(&self.id), Some(WorktreeLifecycle::Preparing))
        {
            states.insert(self.id.clone(), WorktreeLifecycle::NeedsRecovery);
        }
    }
}

fn damaged(summary: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::WorkspaceDamaged,
        summary,
        "无法启动该工作区下的原生对话",
        "请重新核验工作区并重试上下文准备",
    )
}

impl DaemonState {
    /// 当前偏好声明的默认基准分支（经安全 ref 校验与回退）。
    pub fn default_branch_preference(
        &self,
        project_default: Option<&str>,
    ) -> Result<String, super::ActionableError> {
        let preferences = self.store.load_preferences().map_err(super::internal_err)?;
        Ok(super::preferences::default_branch(
            &preferences,
            project_default,
        ))
    }

    /// 按偏好解析默认基准分支对应的完整提交 OID（偏好 → 项目分支 → HEAD 回退）。
    pub async fn resolve_default_branch_oid(
        &self,
        git: &GitProbe,
        source_root: &Path,
        project_default: Option<&str>,
    ) -> Result<String, super::ActionableError> {
        let preferences = self.store.load_preferences().map_err(super::internal_err)?;
        Self::resolve_default_branch_from_snapshot(git, source_root, project_default, &preferences)
            .await
    }

    async fn resolve_default_branch_from_snapshot(
        git: &GitProbe,
        source_root: &Path,
        project_default: Option<&str>,
        preferences: &SoxuPreferences,
    ) -> Result<String, ActionableError> {
        let candidates =
            super::preferences::default_branch_candidates(preferences, project_default);
        for candidate in &candidates {
            match git.resolve_commit_ref(source_root, candidate).await {
                Ok(Some(oid)) => return Ok(oid),
                Ok(None) => continue,
                Err(error) => {
                    return Err(super::ActionableError::new(
                        super::ErrorCode::WorkspaceDamaged,
                        "默认基准分支解析失败",
                        "本次未创建或修改任何 Worktree、ref 或工作树",
                        "请核对仓库配置与默认基准分支设置后重试",
                    )
                    .with_diagnostic(error.to_string()));
                }
            }
        }
        Err(super::ActionableError::new(
            super::ErrorCode::NotFound,
            "找不到可用的默认基准提交",
            "本次未创建或修改任何 Worktree、ref 或工作树",
            "请先在仓库中创建提交，或在偏好中设置有效的默认基准分支后重试",
        ))
    }

    /// 按 `worktree_location` 偏好解析 Worktree 默认创建容器目录。
    ///
    /// `Sibling` 使用源仓库父目录；`Central` 使用宿主数据目录下的 `worktrees/`。
    pub fn worktree_container_root(
        &self,
        source_root: &Path,
    ) -> Result<PathBuf, super::ActionableError> {
        let preferences = self.store.load_preferences().map_err(super::internal_err)?;
        self.worktree_container_from_snapshot(source_root, &preferences)
    }

    fn worktree_container_from_snapshot(
        &self,
        source_root: &Path,
        preferences: &SoxuPreferences,
    ) -> Result<PathBuf, ActionableError> {
        let central = self.data_dir.as_ref().map(|dir| dir.join("worktrees"));
        super::preferences::worktree_workspace_root(preferences, source_root, central.as_deref())
            .map_err(|reason| {
                super::ActionableError::new(
                    super::ErrorCode::ValidationFailed,
                    "Worktree 默认目录策略不可用",
                    "本次未创建任何 Worktree 目录或分支",
                    "请检查 worktreeLocation 偏好与受控目录设置后重试",
                )
                .with_diagnostic(reason.to_owned())
            })
    }

    /// 解析并校验 Worktree 默认创建目标路径（容器由偏好决定，目标名不得逃逸）。
    pub fn resolve_worktree_target(
        &self,
        source_root: &Path,
        target_name: &str,
    ) -> Result<PathBuf, super::ActionableError> {
        let container = self.worktree_container_root(source_root)?;
        Self::target_in_container(&container, target_name)
    }

    fn target_in_container(
        container: &Path,
        target_name: &str,
    ) -> Result<PathBuf, ActionableError> {
        super::preferences::worktree_target_path(container, target_name).map_err(|reason| {
            super::ActionableError::new(
                super::ErrorCode::ValidationFailed,
                "Worktree 目标目录名不合法",
                "本次未创建任何 Worktree 目录或分支",
                "请使用小写字母、数字、连字符或下划线组成的单段目录名后重试",
            )
            .with_diagnostic(reason.to_owned())
        })
    }

    /// 生产 Worktree 创建入口：解析偏好、校验目标、调用受控注册与检出，再走接入复核。
    pub async fn create_worktree(
        &self,
        git: &GitProbe,
        request: &WorktreeCreationRequest<'_>,
        workspace: WorkspaceSummary,
    ) -> Result<WorktreeAdmission, ActionableError> {
        let _guard = self.worktree_admission_lock.lock().await;
        validate_creation_request_id(request.request_id)?;
        let workspace_id = format!("worktree:{}", request.request_id);
        if workspace.project_id != request.project_id
            || workspace.archived
            || (!workspace.workspace_id.is_empty() && workspace.workspace_id != workspace_id)
            || self
                .store
                .get_workspace(&workspace_id)
                .map_err(internal_err)?
                .is_some()
        {
            return Err(worktree_policy_error(
                ErrorCode::ValidationFailed,
                "Worktree 项目、归档状态或请求身份不匹配",
                "请使用未登记的创建请求与所属项目的未归档工作区后重试",
            ));
        }
        let preferences = self.store.load_preferences().map_err(internal_err)?;
        let project = self
            .store
            .get_project(request.project_id)
            .map_err(internal_err)?
            .ok_or_else(|| {
                worktree_policy_error(
                    ErrorCode::NotFound,
                    "找不到要创建 Worktree 的项目",
                    "请先登记项目并确认项目标识后重试",
                )
            })?;
        let branch = validate_creation_branch_ref(request.branch_ref)?;
        let source_root = Path::new(&project.root_path);
        let container = self.worktree_container_from_snapshot(source_root, &preferences)?;
        let target = Self::target_in_container(&container, request.target_name)?;
        let base_oid = Self::resolve_default_branch_from_snapshot(
            git,
            source_root,
            project.default_branch.as_deref(),
            &preferences,
        )
        .await?;
        reject_link_or_reparse_target(&target)?;
        match std::fs::symlink_metadata(&target) {
            Ok(_) => {
                return Err(worktree_policy_error(
                    ErrorCode::ValidationFailed,
                    "Worktree 目标目录已存在",
                    "请更换目标目录名后重试",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                return Err(worktree_policy_error(
                    ErrorCode::ValidationFailed,
                    "无法检查 Worktree 目标目录",
                    "请确认目标容器可读取后重试",
                ));
            }
        }
        let source = match git.open_local_project(source_root).await {
            Ok(LocalProject::GitWorktree(source)) => source,
            Ok(_) => {
                return Err(worktree_policy_error(
                    ErrorCode::WorkspaceDamaged,
                    "源目录不是可用的 Git 工作树",
                    "请确认项目根目录处于有效 Git 仓库后重试",
                ));
            }
            Err(_) => {
                return Err(worktree_policy_error(
                    ErrorCode::WorkspaceDamaged,
                    "无法打开源 Git 工作树",
                    "请确认项目根目录处于有效 Git 仓库后重试",
                ));
            }
        };
        ensure_worktree_container(&container)?;
        let coordinator = WorktreeRegistrationCoordinator::open(request.state_root, &[])
            .map_err(|error| worktree_creation_error(&error))?;
        let outcome = git
            .register_new_worktree(
                &coordinator,
                WorktreeRegistrationRequest {
                    request_id: request.request_id,
                    source: &source,
                    workspace_root: &container,
                    target_name: request.target_name,
                    branch_ref: request.branch_ref,
                    base_oid: &base_oid,
                },
            )
            .await
            .map_err(|error| worktree_creation_error(&error))?;
        let registration = match outcome {
            RegistrationOutcome::Verified(registration)
            | RegistrationOutcome::ExistingIntent(registration) => registration,
            RegistrationOutcome::PartialFootprint { .. }
            | RegistrationOutcome::UnknownOutcome { .. } => {
                return Err(worktree_policy_error(
                    ErrorCode::WorkspaceDamaged,
                    "Worktree 注册未完成并保留了恢复记录",
                    "请按注册请求标识复核后再决定是否重试",
                ));
            }
        };
        let checkout = git
            .checkout_registered_worktree(&coordinator, &registration)
            .await
            .map_err(|error| {
                worktree_policy_error(
                    ErrorCode::WorkspaceDamaged,
                    "Worktree 受控检出未完成",
                    "已保留注册与检出留痕，请复核后决定后续处理",
                )
                .with_diagnostic(checkout_error_kind(&error))
            })?;
        if checkout != CheckoutStatus::Verified {
            return Err(worktree_policy_error(
                ErrorCode::WorkspaceDamaged,
                "Worktree 检出未通过复核",
                "已保留注册与检出留痕，请复核后决定后续处理",
            ));
        }
        let mut workspace = workspace;
        workspace.branch = branch;
        let admission = self
            .admit_worktree_inner(
                git,
                &WorktreeAdmissionRequest {
                    state_root: request.state_root,
                    request_id: request.request_id,
                    target: &target,
                    environment_mode: request.environment_mode.clone(),
                    magpie_config_dir: request.magpie_config_dir,
                },
                workspace,
                workspace_id,
                None,
            )
            .await
            .map_err(|_| {
                worktree_policy_error(
                    ErrorCode::WorkspaceDamaged,
                    "Worktree 接入复核未通过",
                    "已保留检出与注册留痕，请按恢复入口重新复核",
                )
            })?;
        Ok(admission)
    }

    /// 重验 Git 注册与检出后登记工作区。Git 结果与路由准备各自留痕。
    pub async fn admit_worktree(
        &self,
        git: &GitProbe,
        request: &WorktreeAdmissionRequest<'_>,
        workspace: WorkspaceSummary,
    ) -> Result<WorktreeAdmission> {
        let _guard = self.worktree_admission_lock.lock().await;
        let workspace_id = format!("worktree:{}", request.request_id);
        let old = self.store.get_workspace(&workspace_id)?;
        if let Some(old) = &old {
            ensure!(
                old.project_id == workspace.project_id,
                "工作区请求的项目已绑定"
            );
            ensure!(
                !old.needs_recovery,
                "待恢复 Worktree 只能通过 retry_worktree_context 复核"
            );
        }
        let workspace = old.clone().unwrap_or(workspace);
        self.admit_worktree_inner(git, request, workspace, workspace_id, old)
            .await
    }

    /// 从上次已登记的摘要重试上下文准备，每次都重新复核 Git。
    pub async fn retry_worktree_context(
        &self,
        git: &GitProbe,
        request: &WorktreeAdmissionRequest<'_>,
    ) -> Result<WorktreeAdmission> {
        let _guard = self.worktree_admission_lock.lock().await;
        let workspace_id = format!("worktree:{}", request.request_id);
        let old = self
            .store
            .get_workspace(&workspace_id)?
            .ok_or_else(|| anyhow!("工作区尚未经过宿主登记"))?;
        self.admit_worktree_inner(git, request, old.clone(), workspace_id, Some(old))
            .await
    }

    async fn admit_worktree_inner(
        &self,
        git: &GitProbe,
        request: &WorktreeAdmissionRequest<'_>,
        mut workspace: WorkspaceSummary,
        workspace_id: String,
        old: Option<WorkspaceSummary>,
    ) -> Result<WorktreeAdmission> {
        let target = request
            .target
            .to_str()
            .ok_or_else(|| anyhow!("工作区路径无法公开表示"))?;
        ensure!(!workspace.archived, "工作区已归档");
        if let Some(old) = &old {
            ensure!(
                matches!(old.isolation, WorkspaceIsolation::Worktree { .. })
                    && old.display_path == target,
                "工作区请求的目标已绑定"
            );
        }
        let project = self
            .store
            .get_project(&workspace.project_id)?
            .ok_or_else(|| anyhow!("工作区项目尚未登记"))?;
        let source_root = Path::new(&project.root_path);
        reject_link_or_reparse_target(request.target)?;
        let _preparation = self.begin_worktree_preparation(&workspace_id)?;
        let verification = verify_worktree(git, request, source_root).await;
        let (root, branch, base_ref) = match verification {
            Ok(verified) => verified,
            Err(error) => {
                if let Some(mut old) = old {
                    old.needs_recovery = true;
                    old.recovery_reason = Some("工作区 Git 注册或检出重验未通过".to_owned());
                    self.persist_workspace(old)?;
                }
                return Err(error);
            }
        };
        if let Some(old) = &old {
            ensure!(
                old.isolation
                    == (WorkspaceIsolation::Worktree {
                        branch: branch.clone(),
                        base_ref: base_ref.clone()
                    }),
                "工作区请求的分支或固定提交已绑定"
            );
        }
        workspace.workspace_id = workspace_id;
        workspace.project_name = project.name;
        workspace.display_path = target.to_owned();
        workspace.branch.clone_from(&branch);
        workspace.isolation = WorkspaceIsolation::Worktree { branch, base_ref };
        self.prepare_admitted_worktree(
            root,
            workspace,
            request.environment_mode.clone(),
            request.magpie_config_dir,
        )
    }

    fn begin_worktree_preparation(
        &self,
        workspace_id: &str,
    ) -> Result<Preparation<'_>, ActionableError> {
        assert_event_order_lock_not_held("Worktree 开始复核");
        self.worktree_lifecycle
            .lock()
            .map_err(|_| lock_err("worktree lifecycle"))?
            .insert(workspace_id.to_owned(), WorktreeLifecycle::Preparing);
        Ok(Preparation {
            states: &self.worktree_lifecycle,
            id: workspace_id.to_owned(),
        })
    }

    fn prepare_admitted_worktree(
        &self,
        root: WorktreeDirectory,
        mut workspace: WorkspaceSummary,
        mode: EnvironmentMode,
        magpie_config_dir: Option<&Path>,
    ) -> Result<WorktreeAdmission> {
        // 环境模式保留宿主显式选择；缺省配置目录时复用运行时环境发现结果。
        let discovered_dir = if magpie_config_dir.is_none() {
            self.discovery.worktree_context_source().1
        } else {
            None
        };
        let preparation =
            prepare_worktree_context(&root, mode, magpie_config_dir.or(discovered_dir.as_deref()))
                .and_then(|context| {
                    CheckedWorktree::capture(root, &context).map(|checked| (context, checked))
                });
        if let Err(error) = &preparation {
            tracing::warn!(%error, "Worktree 上下文准备失败，保留检出及工作区登记，等待复核");
        }
        workspace.needs_recovery = preparation.is_err();
        workspace.recovery_reason = preparation.as_ref().err().map(ToString::to_string);
        workspace.updated_at = chrono::Utc::now();
        assert_event_order_lock_not_held("Worktree 登记复核结果");
        let mut lifecycle = self
            .worktree_lifecycle
            .lock()
            .map_err(|_| lock_err("worktree lifecycle"))?;
        self.persist_workspace(workspace.clone())?;
        let id = workspace.workspace_id.clone();
        match preparation {
            Ok((context, checked)) => {
                lifecycle.insert(id, WorktreeLifecycle::Ready(Box::new(checked)));
                Ok(WorktreeAdmission::Ready { workspace, context })
            }
            Err(error) => {
                lifecycle.insert(id, WorktreeLifecycle::NeedsRecovery);
                Ok(WorktreeAdmission::ContextFailed { workspace, error })
            }
        }
    }

    pub(super) fn require_workspace_for_session(
        &self,
        workspace_id: &str,
    ) -> Result<(), ActionableError> {
        let workspace = self
            .store
            .get_workspace(workspace_id)
            .map_err(internal_err)?
            .ok_or_else(|| {
                ActionableError::new(
                    ErrorCode::NotFound,
                    "指定的工作区不存在",
                    "无法创建该工作区下的会话",
                    "请先刷新工作区列表或重新绑定项目目录",
                )
            })?;
        if matches!(workspace.isolation, WorkspaceIsolation::Worktree { .. })
            && (workspace.archived
                || workspace.needs_recovery
                || !self.worktree_directory_ready(workspace_id)?)
        {
            return Err(ActionableError::new(
                ErrorCode::WorkspaceDamaged,
                "Worktree 尚未通过宿主接入复核",
                "无法创建该工作区下的会话",
                "请重新核验工作区并重试上下文准备",
            ));
        }
        Ok(())
    }

    pub(super) fn resolve_ready_worktree_dir(
        &self,
        workspace_id: &str,
        expected_display_path: &str,
    ) -> Result<PathBuf, ActionableError> {
        self.with_verified_worktree(workspace_id, expected_display_path, |directory| {
            Ok(directory.path().to_path_buf())
        })
    }

    /// 锁序：原生 active → Worktree 生命周期 → 存储/事件。接入复核从不申请 active；
    /// 本闭包只负责校验、派生，不得重入工作树/编排器或启动事件回调。
    pub(super) fn with_verified_worktree<T>(
        &self,
        workspace_id: &str,
        expected_display_path: &str,
        launch: impl FnOnce(&WorktreeDirectory) -> Result<T, ActionableError>,
    ) -> Result<T, ActionableError> {
        assert_event_order_lock_not_held("Worktree 启动");
        let mut lifecycle = self
            .worktree_lifecycle
            .lock()
            .map_err(|_| lock_err("worktree lifecycle"))?;
        let Some(slot @ WorktreeLifecycle::Ready(_)) = lifecycle.get_mut(workspace_id) else {
            return Err(damaged("Worktree 尚未通过宿主接入复核"));
        };
        let WorktreeLifecycle::Ready(checked) =
            std::mem::replace(slot, WorktreeLifecycle::Starting)
        else {
            return Err(damaged("Worktree 尚未通过宿主接入复核"));
        };
        let workspace = self.store.get_workspace(workspace_id).map_err(internal_err);
        // 复核失败与启动使用同一生命周期门禁。
        let valid_workspace = workspace.as_ref().is_ok_and(|workspace| {
            workspace.as_ref().is_some_and(|workspace| {
                !workspace.archived
                    && !workspace.needs_recovery
                    && workspace.display_path == expected_display_path
            })
        });
        if valid_workspace
            && checked.directory.path() == Path::new(expected_display_path)
            && let Ok(_manifest) = checked.recheck()
        {
            let result = launch(&checked.directory);
            *slot = WorktreeLifecycle::Ready(checked);
            return result;
        }
        *slot = WorktreeLifecycle::NeedsRecovery;
        let reason = "Worktree 目录或直连清单不再匹配接入复核快照";
        if let Some(mut workspace) = workspace?
            && !workspace.archived
            && !workspace.needs_recovery
        {
            workspace.needs_recovery = true;
            workspace.recovery_reason = Some(reason.to_owned());
            workspace.updated_at = chrono::Utc::now();
            self.persist_workspace(workspace)?;
        }
        Err(damaged(reason))
    }

    pub(super) fn worktree_snapshot(&self) -> Result<WorktreeSnapshot<'_>, ActionableError> {
        assert_event_order_lock_not_held("Worktree 快照采集");
        let lifecycle = self
            .worktree_lifecycle
            .lock()
            .map_err(|_| lock_err("worktree lifecycle"))?;
        let ready = lifecycle
            .iter()
            .filter_map(|(id, state)| match state {
                WorktreeLifecycle::Ready(checked) if checked.recheck().is_ok() => {
                    Some((id.clone(), checked.directory.path().to_path_buf()))
                }
                _ => None,
            })
            .collect();
        Ok(WorktreeSnapshot {
            _lifecycle: lifecycle,
            ready,
        })
    }

    pub(super) fn worktree_directory_ready(
        &self,
        workspace_id: &str,
    ) -> Result<bool, ActionableError> {
        assert_event_order_lock_not_held("Worktree 目录复核");
        let lifecycle = self
            .worktree_lifecycle
            .lock()
            .map_err(|_| lock_err("worktree lifecycle"))?;
        Ok(
            matches!(lifecycle.get(workspace_id), Some(WorktreeLifecycle::Ready(checked)) if checked.recheck().is_ok()),
        )
    }
}

fn worktree_policy_error(code: ErrorCode, summary: &str, remediation: &str) -> ActionableError {
    ActionableError::new(
        code,
        summary,
        "本次未创建或修改任何 Worktree、分支、索引或工作区登记",
        remediation,
    )
}

fn validate_creation_request_id(request_id: &str) -> Result<(), ActionableError> {
    let valid = !request_id.is_empty()
        && request_id.len() <= 128
        && request_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
        && !request_id.starts_with('.');
    if valid {
        Ok(())
    } else {
        Err(worktree_policy_error(
            ErrorCode::ValidationFailed,
            "Worktree 请求标识不合法",
            "请使用不含路径分隔符的稳定请求标识后重试",
        ))
    }
}

fn validate_creation_branch_ref(branch_ref: &str) -> Result<String, ActionableError> {
    let Some(branch) = branch_ref.strip_prefix("refs/heads/") else {
        return Err(worktree_policy_error(
            ErrorCode::ValidationFailed,
            "Worktree 分支引用必须位于 refs/heads/ 下",
            "请提供完整的 refs/heads/<分支名> 引用后重试",
        ));
    };
    let Some(safe) = super::preferences::safe_git_ref(branch) else {
        return Err(worktree_policy_error(
            ErrorCode::ValidationFailed,
            "Worktree 分支引用未通过安全校验",
            "请修正分支名并重试",
        ));
    };
    Ok(safe)
}

fn reject_link_or_reparse_target(target: &Path) -> Result<(), ActionableError> {
    match std::fs::symlink_metadata(target) {
        Ok(metadata) if super::preferences::is_link(&metadata) => Err(worktree_policy_error(
            ErrorCode::ValidationFailed,
            "Worktree 目标目录是符号链接或重解析点",
            "请移除该链接目标并改用受控普通目录后重试",
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(worktree_policy_error(
            ErrorCode::ValidationFailed,
            "无法检查 Worktree 目标目录类型",
            "请确认目标容器可读取后重试",
        )),
    }
}

fn ensure_worktree_container(container: &Path) -> Result<(), ActionableError> {
    match std::fs::symlink_metadata(container) {
        Ok(metadata) => {
            if metadata.is_dir() && !super::preferences::is_link(&metadata) {
                return Ok(());
            }
            return Err(worktree_policy_error(
                ErrorCode::ValidationFailed,
                "Worktree 容器目录不是受控普通目录",
                "请检查工作区位置偏好对应的容器目录后重试",
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => {
            return Err(worktree_policy_error(
                ErrorCode::ValidationFailed,
                "无法检查 Worktree 容器目录",
                "请确认容器父目录可访问后重试",
            ));
        }
    }
    for ancestor in container.ancestors().skip(1) {
        match std::fs::symlink_metadata(ancestor) {
            Ok(metadata) if !metadata.is_dir() || super::preferences::is_link(&metadata) => {
                return Err(worktree_policy_error(
                    ErrorCode::ValidationFailed,
                    "Worktree 容器祖先目录含链接或非目录对象",
                    "请改用受控普通目录作为 Worktree 容器后重试",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                return Err(worktree_policy_error(
                    ErrorCode::ValidationFailed,
                    "无法检查 Worktree 容器祖先目录",
                    "请确认目录权限后重试",
                ));
            }
        }
    }
    match std::fs::create_dir(container) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => {
            return Err(worktree_policy_error(
                ErrorCode::ValidationFailed,
                "无法创建 Worktree 容器目录",
                "请确认父目录权限后重试",
            ));
        }
    }
    match std::fs::symlink_metadata(container) {
        Ok(metadata) if metadata.is_dir() && !super::preferences::is_link(&metadata) => Ok(()),
        _ => Err(worktree_policy_error(
            ErrorCode::ValidationFailed,
            "Worktree 容器目录创建后不是受控普通目录",
            "请检查容器目录状态后重试",
        )),
    }
}

fn worktree_creation_error(error: &WorktreeLifecycleError) -> ActionableError {
    let (code, summary) = match error {
        WorktreeLifecycleError::InvalidInput(_) => {
            (ErrorCode::ValidationFailed, "Worktree 创建参数未通过校验")
        }
        WorktreeLifecycleError::Unauthorized(_) => {
            (ErrorCode::PolicyDenied, "Worktree 路径未通过授权边界检查")
        }
        WorktreeLifecycleError::TargetExists
        | WorktreeLifecycleError::RefExists
        | WorktreeLifecycleError::TargetReserved { .. }
        | WorktreeLifecycleError::RefReserved { .. }
        | WorktreeLifecycleError::RequestConflict => {
            (ErrorCode::ValidationFailed, "Worktree 目标或分支已被占用")
        }
        WorktreeLifecycleError::StateBusy
        | WorktreeLifecycleError::IdentityChanged
        | WorktreeLifecycleError::ExecutionStillUnknown
        | WorktreeLifecycleError::LegacyStateRequiresReview => {
            (ErrorCode::WorkspaceDamaged, "Worktree 注册状态需要复核")
        }
        WorktreeLifecycleError::UnsupportedConfiguration(_)
        | WorktreeLifecycleError::UnsupportedFilesystem(_)
        | WorktreeLifecycleError::UnsupportedObjectSource(_)
        | WorktreeLifecycleError::UnsupportedBase(_) => (
            ErrorCode::Unsupported,
            "当前平台或仓库配置不支持 Worktree 创建",
        ),
        WorktreeLifecycleError::AmbiguousRegisteredPath
        | WorktreeLifecycleError::Io(_)
        | WorktreeLifecycleError::Git(_)
        | WorktreeLifecycleError::Project(_)
        | WorktreeLifecycleError::WorktreeInventory(_) => {
            (ErrorCode::WorkspaceDamaged, "Worktree 注册过程未能完成")
        }
    };
    ActionableError::new(
        code,
        summary,
        "本次创建未完成，持久注册记录按原语义保留",
        "请核对项目、默认分支与工作区位置偏好后重试，或按恢复记录复核",
    )
}

fn checkout_error_kind(error: &soxu_git::CheckoutError) -> String {
    match error {
        soxu_git::CheckoutError::Registration(_) => "registration".to_owned(),
        soxu_git::CheckoutError::Io(_) => "io".to_owned(),
        soxu_git::CheckoutError::Git(_) => "git".to_owned(),
        soxu_git::CheckoutError::Unsafe(_) => "unsafe".to_owned(),
        soxu_git::CheckoutError::AlreadyAttempted(_) => "already-attempted".to_owned(),
        soxu_git::CheckoutError::Cancelled => "cancelled".to_owned(),
        soxu_git::CheckoutError::StopUnconfirmed(_) => "stop-unconfirmed".to_owned(),
        soxu_git::CheckoutError::OwnerLost => "owner-lost".to_owned(),
        soxu_git::CheckoutError::RecordFailure { .. } => "record-failure".to_owned(),
    }
}

async fn verify_worktree(
    git: &GitProbe,
    request: &WorktreeAdmissionRequest<'_>,
    source: &Path,
) -> Result<(WorktreeDirectory, String, String)> {
    let coordinator = WorktreeRegistrationCoordinator::open(request.state_root, &[])?;
    let status = git.checkout_status(&coordinator, request.request_id)?;
    ensure!(
        status == CheckoutStatus::Verified,
        "Worktree 检出尚未通过核验（{status:?}）"
    );
    let target = WorktreeDirectory::open(request.target)?;
    let observed = git
        .diagnose_registration_with_target(
            request.state_root,
            request.request_id,
            source,
            request.target,
        )
        .await?
        .ok_or_else(|| anyhow!("持久注册请求不存在"))?;
    ensure!(
        observed.target_matches && observed.locked.is_none() && observed.prunable.is_none(),
        "Worktree 持久注册与当前 Git 身份不一致"
    );
    let identity = observed
        .target_identity
        .ok_or_else(|| anyhow!("缺少已核验目标身份"))?;
    ensure!(
        identity.root == target.path(),
        "Worktree 目录与 Git 身份不一致"
    );
    let entry = observed
        .inventory
        .entries
        .iter()
        .find(|entry| entry.path.to_path_buf().as_deref() == Ok(identity.root.as_path()))
        .ok_or_else(|| anyhow!("Git 清单缺少目标 Worktree"))?;
    let WorktreeHead::Attached { oid, branch } = &entry.head else {
        return Err(anyhow!("已登记 Worktree 缺少绑定分支"));
    };
    let branch = std::str::from_utf8(branch)?
        .strip_prefix("refs/heads/")
        .ok_or_else(|| anyhow!("Worktree 分支引用不合法"))?
        .to_owned();
    verify_checkout(git, request, &target, &identity.git_dir, oid).await?;
    let current = git
        .diagnose_registration_with_target(
            request.state_root,
            request.request_id,
            source,
            request.target,
        )
        .await?
        .ok_or_else(|| anyhow!("持久注册请求不存在"))?;
    ensure!(
        current.target_matches
            && current.target_identity.as_ref() == Some(&identity)
            && current.inventory == observed.inventory
            && current.ref_oid == observed.ref_oid
            && git.checkout_status(&coordinator, request.request_id)? == CheckoutStatus::Verified,
        "复核期间 Worktree 注册或检出状态发生变化"
    );
    target.recheck()?;
    Ok((target, branch, oid.clone()))
}

#[cfg(not(target_os = "linux"))]
async fn verify_checkout(
    _git: &GitProbe,
    _request: &WorktreeAdmissionRequest<'_>,
    _target: &WorktreeDirectory,
    _git_dir: &Path,
    _oid: &str,
) -> Result<()> {
    Err(soxu_git::WorktreeLifecycleError::UnsupportedFilesystem(
        "缺少受控检出复核所需的目录句柄路径",
    )
    .into())
}

#[cfg(target_os = "linux")]
async fn verify_checkout(
    git: &GitProbe,
    request: &WorktreeAdmissionRequest<'_>,
    target: &WorktreeDirectory,
    git_dir: &Path,
    oid: &str,
) -> Result<()> {
    // #51 的私有暂存保留了已验证的 index 与 checkout-index 产物。
    // 字节比较保留 text/eol 等检出语义，同时避免在目标仓库中执行 Git 转换。
    let stage = request
        .state_root
        .join(format!("checkout-{}.stage", request.request_id));
    let admin = WorktreeDirectory::open(&stage.join("admin"))?;
    let staged = WorktreeDirectory::open(&stage.join("work"))?;
    let live_admin = WorktreeDirectory::open(git_dir)?;
    compare_file(&admin, &live_admin, Path::new("index"), false)?;

    let tree = read_checkout_git(git, &admin, &["ls-tree", "-r", "-z", "--full-tree", oid]).await?;
    let index = read_checkout_git(git, &admin, &["ls-files", "--stage", "-z"]).await?;
    ensure!(
        tree.is_empty() || tree.ends_with(b"\0"),
        "固定提交树的条目格式无效"
    );
    let mut expected = Vec::new();
    for entry in tree.split_inclusive(|byte| *byte == 0) {
        let entry = std::str::from_utf8(&entry[..entry.len() - 1])?;
        let (info, path) = entry
            .split_once('\t')
            .ok_or_else(|| anyhow!("固定提交树条目缺少路径"))?;
        let (mode, oid) = info
            .split_once(" blob ")
            .ok_or_else(|| anyhow!("固定提交树含不支持的条目"))?;
        ensure!(
            matches!(mode, "100644" | "100755"),
            "固定提交树文件模式不受支持"
        );
        let relative = Path::new(path);
        ensure!(
            !path.is_empty()
                && relative
                    .components()
                    .all(|component| matches!(component, std::path::Component::Normal(_))),
            "固定提交树文件路径不受支持"
        );
        expected.extend_from_slice(format!("{mode} {oid} 0	{path}\0").as_bytes());
        compare_file(&staged, target, relative, mode == "100755")?;
    }
    ensure!(index == expected, "Worktree index 与固定提交树不一致");
    compare_file(&admin, &live_admin, Path::new("index"), false)?;
    admin.recheck()?;
    staged.recheck()?;
    live_admin.recheck()?;
    Ok(())
}

#[cfg(target_os = "linux")]
async fn read_checkout_git(
    git: &GitProbe,
    admin: &WorktreeDirectory,
    args: &[&str],
) -> Result<Vec<u8>> {
    let anchor = admin.anchored_path();
    let fd = anchor
        .file_name()
        .ok_or_else(|| anyhow!("无法定位检出暂存目录句柄"))?;
    let child_anchor =
        std::path::PathBuf::from(format!("/proc/{}/fd", std::process::id())).join(fd);
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        tokio::process::Command::new(git.program())
            .current_dir("/")
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_DIR", child_anchor)
            .env("GIT_WORK_TREE", "/")
            .kill_on_drop(true)
            .args(args)
            .output(),
    )
    .await??;
    ensure!(
        output.status.success() && output.stderr.is_empty(),
        "Git 无法只读复核检出暂存"
    );
    Ok(output.stdout)
}

#[cfg(target_os = "linux")]
fn compare_file(
    first: &WorktreeDirectory,
    second: &WorktreeDirectory,
    relative: &Path,
    executable: bool,
) -> Result<()> {
    use std::fs::{File, Metadata, OpenOptions};
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    fn open_file(
        root: &WorktreeDirectory,
        relative: &Path,
    ) -> Result<(File, WorktreeDirectory, Metadata)> {
        let parent = WorktreeDirectory::open(
            &root
                .path()
                .join(relative.parent().expect("相对文件路径有父目录")),
        )?;
        let name = relative
            .file_name()
            .ok_or_else(|| anyhow!("检出文件路径无效"))?;
        let path = parent.anchored_path().join(name);
        let before = path.symlink_metadata()?;
        ensure!(before.is_file(), "检出目标含非普通文件");
        // Linux O_NONBLOCK 避免被替换成 FIFO 时阻塞，后续通过打开的文件句柄确认身份。
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(0o4000)
            .open(&path)?;
        let opened = file.metadata()?;
        ensure!(same_file(&before, &opened), "检出文件身份发生变化");
        root.recheck()?;
        Ok((file, parent, opened))
    }

    fn same_file(a: &Metadata, b: &Metadata) -> bool {
        a.is_file()
            && b.is_file()
            && a.dev() == b.dev()
            && a.ino() == b.ino()
            && a.len() == b.len()
            && a.ctime() == b.ctime()
            && a.ctime_nsec() == b.ctime_nsec()
    }

    let (a, a_parent, a_meta) = open_file(first, relative)?;
    let (b, b_parent, b_meta) = open_file(second, relative)?;
    ensure!(
        a_meta.len() == b_meta.len() && (b_meta.mode() & 0o100 != 0) == executable,
        "Worktree 检出大小或文件模式已变化"
    );
    let mut a = BufReader::new(a);
    let mut b = BufReader::new(b);
    loop {
        let left = a.fill_buf()?;
        let right = b.fill_buf()?;
        let n = left.len().min(right.len());
        ensure!(
            left[..n] == right[..n] && (left.is_empty() == right.is_empty()),
            "Worktree 检出内容已变化"
        );
        if n == 0 {
            break;
        }
        a.consume(n);
        b.consume(n);
    }
    let name = relative.file_name().expect("已验证文件名");
    ensure!(
        same_file(
            &a_meta,
            &a_parent.anchored_path().join(name).symlink_metadata()?
        ) && same_file(
            &b_meta,
            &b_parent.anchored_path().join(name).symlink_metadata()?
        ),
        "复核期间检出文件身份发生变化"
    );
    a_parent.recheck()?;
    b_parent.recheck()?;
    first.recheck()?;
    second.recheck()?;
    Ok(())
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use soxu_magpie::WORKTREE_CONTEXT_FILE;
    use soxu_protocol::WorkspaceBucket;
    use std::fs;

    fn worktree_fixture() -> (
        tempfile::TempDir,
        DaemonState,
        PathBuf,
        PathBuf,
        WorkspaceSummary,
    ) {
        let fixture = tempfile::tempdir().expect("夹具操作应成功");
        // `WorktreeDirectory::open` 会拒绝含链接的祖先，Unix 上的夹具根须取自真实路径。
        #[cfg(unix)]
        let fixture_root = fixture.path().canonicalize().expect("夹具操作应成功");
        #[cfg(windows)]
        let fixture_root = fixture.path().to_path_buf();
        let target = fixture_root.join("worktree");
        let magpie = fixture_root.join("magpie");
        fs::create_dir(&target).expect("夹具操作应成功");
        fs::create_dir(&magpie).expect("夹具操作应成功");
        fs::write(target.join(".git"), b"gitdir: fixture").expect("夹具操作应成功");
        fs::write(
            magpie.join("library.json"),
            br#"{"mcpHub":false,"mcp":[{"name":"aoci"}]}"#,
        )
        .expect("夹具操作应成功");
        let workspace_id = "worktree:fixture";
        let state = DaemonState::open_with_environment(
            None,
            "http://localhost",
            false,
            EnvironmentMode::MagpieManaged,
        )
        .expect("夹具操作应成功")
        .with_readonly_discovery_environment(Some(magpie.clone()), |_| None);
        let workspace = WorkspaceSummary {
            workspace_id: workspace_id.to_owned(),
            project_id: "fixture".to_owned(),
            project_name: "测试项目".to_owned(),
            display_path: target.to_str().expect("夹具操作应成功").to_owned(),
            branch: "test".to_owned(),
            isolation: WorkspaceIsolation::Worktree {
                branch: "test".to_owned(),
                base_ref: "base".to_owned(),
            },
            agent_id: "codex".to_owned(),
            model_id: String::new(),
            bucket: WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: chrono::Utc::now(),
        };
        (fixture, state, target, magpie, workspace)
    }

    fn prepare_fixture(state: &DaemonState, target: &Path, workspace: WorkspaceSummary) {
        let _preparation = state
            .begin_worktree_preparation(&workspace.workspace_id)
            .expect("开始复核");
        assert!(matches!(
            state
                .prepare_admitted_worktree(
                    WorktreeDirectory::open(target).expect("可信根"),
                    workspace,
                    EnvironmentMode::MagpieManaged,
                    None
                )
                .expect("复核"),
            WorktreeAdmission::Ready { .. }
        ));
    }

    #[test]
    fn creation_snapshot_survives_concurrent_preference_update() {
        use soxu_protocol::{RpcCommand, RpcRequest, WorktreeLocationMode};
        let (fixture, state, source, _, _) = worktree_fixture();
        let mut state = state;
        state.data_dir = Some(fixture.path().join("data"));
        let mut prefs = state.store.load_preferences().expect("读取偏好");
        prefs.worktree_location = WorktreeLocationMode::Central;
        prefs.default_branch = "old-branch".to_owned();
        let update = |prefs| {
            assert!(
                state
                    .handle_rpc(RpcRequest {
                        request_id: "snapshot-update".to_owned(),
                        command: RpcCommand::UpdatePreferences(prefs),
                    })
                    .ok
            )
        };
        update(prefs.clone());
        let snapshot = state.store.load_preferences().expect("固定偏好");
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    prefs.worktree_location = WorktreeLocationMode::Sibling;
                    prefs.default_branch = "new-branch".to_owned();
                    update(prefs);
                })
                .join()
                .expect("并发更新");
        });
        let container = state
            .worktree_container_from_snapshot(&source, &snapshot)
            .expect("固定容器");
        assert_eq!(container, fixture.path().join("data/worktrees"));
        assert_eq!(
            DaemonState::target_in_container(&container, "target").expect("固定目标"),
            container.join("target")
        );
        assert_eq!(
            super::super::preferences::default_branch(&snapshot, None),
            "old-branch"
        );
        assert_eq!(
            state.default_branch_preference(None).expect("新偏好"),
            "new-branch"
        );
        assert_ne!(
            state.worktree_container_root(&source).expect("新容器"),
            container
        );
    }

    #[test]
    fn replaced_or_missing_manifest_moves_worktree_to_recovery() {
        for replace in [false, true] {
            let (_fixture, state, target, _magpie, workspace) = worktree_fixture();
            prepare_fixture(&state, &target, workspace.clone());
            let manifest = target.join(WORKTREE_CONTEXT_FILE);
            fs::remove_file(&manifest).expect("移除清单夹具");
            if replace {
                fs::write(&manifest, b"ordinary replacement").expect("普通文件替换");
            }
            let error = state
                .with_verified_worktree(
                    &workspace.workspace_id,
                    &workspace.display_path,
                    |_| -> Result<(), ActionableError> {
                        panic!("漂移后不得执行启动闭包")
                    },
                )
                .expect_err("复核必须拒绝");
            assert_eq!(error.code, ErrorCode::WorkspaceDamaged);
            assert!(
                state
                    .store
                    .get_workspace(&workspace.workspace_id)
                    .expect("持久摘要")
                    .expect("工作区")
                    .needs_recovery
            );
        }
    }

    #[test]
    fn preparation_and_spawn_are_serialized_by_the_same_gate() {
        use std::sync::{Arc, mpsc};
        use std::time::Duration;
        let (_fixture, state, target, _magpie, workspace) = worktree_fixture();
        prepare_fixture(&state, &target, workspace.clone());
        let state = Arc::new(state);
        let copy = Arc::clone(&state);
        let id = workspace.workspace_id.clone();
        let path = workspace.display_path.clone();
        let (launching, launched) = mpsc::channel();
        let (done, release) = mpsc::channel();
        let launcher = std::thread::spawn(move || {
            copy.with_verified_worktree(&id, &path, |_| {
                launching.send(()).expect("进入派生");
                release
                    .recv_timeout(Duration::from_secs(5))
                    .expect("有界派生许可");
                Ok(())
            })
        });
        launched
            .recv_timeout(Duration::from_secs(5))
            .expect("准备派生");
        assert!(
            matches!(
                state.worktree_lifecycle.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ),
            "派生期间不得释放门禁给并发复核"
        );
        done.send(()).expect("允许运行");
        launcher.join().expect("等待派生完成").expect("通过门禁");
        let preparation = state
            .begin_worktree_preparation(&workspace.workspace_id)
            .expect("开始再次复核");
        assert_eq!(
            state
                .with_verified_worktree(
                    &workspace.workspace_id,
                    &workspace.display_path,
                    |_| Ok(())
                )
                .expect_err("准备中拒绝启动")
                .code,
            ErrorCode::WorkspaceDamaged
        );
        drop(preparation);
        assert!(
            !state
                .worktree_directory_ready(&workspace.workspace_id)
                .expect("已取消复核不可启动")
        );
    }

    #[test]
    fn forget_workspace_and_worktree_launch_and_preparation_finish_without_deadlock() {
        use crate::scripts::FeatureGate;
        use soxu_protocol::DaemonFeature;
        use std::sync::{Arc, mpsc};
        use std::time::{Duration, Instant};

        let (_fixture, state, target, _magpie, workspace) = worktree_fixture();
        prepare_fixture(&state, &target, workspace.clone());
        let state = state
            .with_feature_gate(FeatureGate::from_features([
                DaemonFeature::WorkspaceRegistry,
            ]))
            .expect("能力门控");
        let mut local = workspace.clone();
        local.workspace_id = "local:forget-concurrent".to_owned();
        local.project_id = "local-project".to_owned();
        local.project_name = "普通工作区".to_owned();
        local.display_path = target.to_string_lossy().into_owned();
        local.isolation = WorkspaceIsolation::Local;
        state
            .store
            .upsert_workspace(&local)
            .expect("登记普通工作区");
        let state = Arc::new(state);

        let (entered, entering) = mpsc::channel::<()>();
        let (release, released) = mpsc::channel::<()>();
        let launcher_state = Arc::clone(&state);
        let launcher_workspace = workspace.clone();
        let worktree_id = workspace.workspace_id.clone();
        let worktree_path = workspace.display_path.clone();
        let launcher = std::thread::spawn(move || {
            launcher_state.with_verified_worktree(&worktree_id, &worktree_path, |_| {
                entered.send(()).expect("进入派生");
                released
                    .recv_timeout(Duration::from_secs(5))
                    .expect("有界派生许可");
                // 原生进程派生期间仍持有 Worktree lifecycle；此处落库并发事件
                // 正是旧实现与 ForgetWorkspace 写事务互锁的路径。
                launcher_state.persist_workspace(launcher_workspace)
            })
        });
        entering
            .recv_timeout(Duration::from_secs(5))
            .expect("派生已进入");

        let forget_state = Arc::clone(&state);
        let local_id = local.workspace_id.clone();
        let (forget_done, forgotten) = mpsc::channel();
        let forgetter = std::thread::spawn(move || {
            let result = forget_state.forget_workspace(&local_id);
            let _ = forget_done.send(result);
        });
        // 等 ForgetWorkspace 先持有 workspace_lifecycle，再阻塞于 Worktree 复核门禁。
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if matches!(
                state.workspace_lifecycle.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            matches!(
                state.workspace_lifecycle.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ),
            "ForgetWorkspace 应已进入串行边界"
        );
        let preparing = {
            let prepare_state = Arc::clone(&state);
            let prepare_id = workspace.workspace_id.clone();
            let (prepared_tx, prepared_rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _guard = prepare_state.begin_worktree_preparation(&prepare_id);
                let _ = prepared_tx.send(());
                // 保持准备态，直到本阶段结束。
                std::thread::sleep(Duration::from_millis(220));
            });
            prepared_rx
        };

        release.send(()).expect("放行派生");
        launcher
            .join()
            .expect("回收发动线程")
            .expect("并发派生落库不得被 ForgetWorkspace 阻塞");
        forgotten
            .recv_timeout(Duration::from_secs(5))
            .expect("ForgetWorkspace 必须在五秒内完成且不得死锁")
            .expect("移除已登记普通工作区");
        forgetter.join().expect("回收事务线程");
        preparing
            .recv_timeout(Duration::from_secs(5))
            .expect("并发准备必须完成");
        assert!(
            state
                .store
                .get_workspace(&local.workspace_id)
                .expect("读取持久摘要")
                .is_none(),
            "事务提交后普通工作区应已移除"
        );
    }

    #[test]
    fn verified_directory_fixture_only_becomes_ready_after_context_preparation() {
        let (fixture, state, target, magpie, workspace) = worktree_fixture();
        let fixture_root = fixture.path().canonicalize().expect("可信夹具根");
        let manifest = target.join(WORKTREE_CONTEXT_FILE);
        fs::write(&manifest, b"user file").expect("冲突夹具");
        let workspace_id = workspace.workspace_id.clone();
        let WorktreeAdmission::ContextFailed {
            workspace,
            error: WorktreeContextError::Conflict,
        } = state
            .prepare_admitted_worktree(
                WorktreeDirectory::open(&target).expect("夹具操作应成功"),
                workspace,
                EnvironmentMode::MagpieManaged,
                Some(&magpie),
            )
            .expect("夹具操作应成功")
        else {
            panic!("路由失败应保留可观察的工作区摘要");
        };
        assert!(workspace.needs_recovery);
        assert_eq!(
            state
                .require_workspace_for_session(&workspace_id)
                .expect_err("工作区会话应被拒绝")
                .code,
            ErrorCode::WorkspaceDamaged
        );
        assert_eq!(fs::read(&manifest).expect("夹具操作应成功"), b"user file");

        fs::remove_file(&manifest).expect("夹具操作应成功");
        let root = WorktreeDirectory::open(&target).expect("夹具操作应成功");
        assert!(matches!(
            state
                .prepare_admitted_worktree(
                    root,
                    workspace.clone(),
                    EnvironmentMode::MagpieManaged,
                    None
                )
                .expect("夹具操作应成功"),
            WorktreeAdmission::Ready {
                context: WorktreeContext::Prepared { .. },
                ..
            }
        ));
        assert_eq!(
            state.snapshot().expect("夹具操作应成功").workspaces.len(),
            1
        );
        assert!(state.require_workspace_for_session(&workspace_id).is_ok());
        assert!(manifest.is_file(), "自动发现的 direct MCP 应生成清单");

        let standalone_root = fixture_root.join("standalone");
        fs::create_dir(&standalone_root).expect("创建独立模式夹具");
        fs::write(standalone_root.join(".git"), b"gitdir: fixture").expect("创建 Git 标记");
        let standalone = DaemonState::open_with_environment(
            None,
            "http://localhost",
            false,
            EnvironmentMode::StandaloneNative,
        )
        .expect("打开独立模式")
        .with_readonly_discovery_environment(None, |_| None);
        let mut workspace = workspace;
        workspace.display_path = standalone_root.to_string_lossy().into_owned();
        assert!(matches!(
            standalone
                .prepare_admitted_worktree(
                    WorktreeDirectory::open(&standalone_root).expect("可信目录"),
                    workspace,
                    EnvironmentMode::StandaloneNative,
                    None
                )
                .expect("独立模式接入"),
            WorktreeAdmission::Ready {
                context: WorktreeContext::StandaloneNative,
                ..
            }
        ));
        assert!(!standalone_root.join(WORKTREE_CONTEXT_FILE).exists());
    }
}
