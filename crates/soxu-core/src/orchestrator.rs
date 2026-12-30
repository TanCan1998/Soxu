//! Soxu 领域编排器聚合入口，统一协调能力协商、安全红线、排队提级与草稿代次。

use crate::buckets::{
    project_aggregated_bucket, sort_quick_chats_by_attention, sort_workspaces_by_attention,
};
use crate::capabilities::{
    ReconcileOutcome, ReconcileRequest, default_agent_catalog, default_model_catalog,
    reconcile_capabilities,
};
use crate::drafts::{DraftSaveOutcome, DraftStore};
use crate::queue::{QueuePromotion, TurnQueueManager};
use crate::redline::{RedlineAssessment, assess_command_safety, validate_approval_resolution};
use soxu_protocol::{
    ActionableError, ActiveTurnBehavior, AgentCapabilityDescriptor, ApprovalItemSnapshot,
    ApprovalResolutionKind, DraftSnapshot, ModelDescriptor, QueuedMessageItem, QuickChatSummary,
    WorkspaceBucket, WorkspaceSummary,
};

/// 已核验的「驱动 × 协同模型」路由归属。只由同时核验了适配器网关参数透传能力
/// 与模型归属的入口构造，编排器不再按驱动种类无差别放行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedGatewayRoute {
    pub agent_id: String,
    pub model_id: String,
}

impl VerifiedGatewayRoute {
    #[must_use]
    pub fn new(agent_id: impl Into<String>, model_id: impl Into<String>) -> Self {
        Self {
            agent_id: agent_id.into(),
            model_id: model_id.into(),
        }
    }
}

/// 核心领域编排器（纯内存状态机，零磁盘与终端 I/O）。
#[derive(Debug, Clone)]
pub struct CoreOrchestrator {
    agents: Vec<AgentCapabilityDescriptor>,
    models: Vec<ModelDescriptor>,
    gateway_catalog_verified: bool,
    drafts: DraftStore,
    queues: TurnQueueManager,
}

impl Default for CoreOrchestrator {
    fn default() -> Self {
        Self::new()
    }
}

impl CoreOrchestrator {
    #[must_use]
    pub fn new() -> Self {
        Self {
            agents: default_agent_catalog(),
            models: default_model_catalog(),
            gateway_catalog_verified: false,
            drafts: DraftStore::new(),
            queues: TurnQueueManager::new(),
        }
    }

    #[must_use]
    pub fn agents(&self) -> &[AgentCapabilityDescriptor] {
        &self.agents
    }

    #[must_use]
    pub fn models(&self) -> &[ModelDescriptor] {
        &self.models
    }

    pub fn set_agent_catalog(&mut self, agents: Vec<AgentCapabilityDescriptor>) {
        self.agents = agents;
    }

    pub fn set_model_catalog(&mut self, models: Vec<ModelDescriptor>) {
        self.models = models;
        self.gateway_catalog_verified = false;
    }

    /// 网关目录覆盖路由模型；原生直连模型继续保留。回退时恢复内建目录。
    ///
    /// `verified_routes` 是外部核验后的驱动网关路由能力与模型归属证据；
    /// 协同模型只分配给明确核验过的 `(agent_id, model_id)` 对，直连模型只归其归属驱动。
    pub fn sync_gateway_catalog(
        &mut self,
        gateway: Option<Vec<ModelDescriptor>>,
        verified_routes: &[VerifiedGatewayRoute],
    ) -> bool {
        let defaults = default_model_catalog();
        let profiles = default_agent_catalog();
        let active = gateway.filter(|models| !models.is_empty());
        let dynamic = active.is_some();
        let mut models = active.unwrap_or_else(|| defaults.clone());
        if dynamic {
            for model in defaults
                .into_iter()
                .filter(|m| m.native_direct_only_agent.is_some())
            {
                models.retain(|m| m.model_id != model.model_id);
                models.push(model);
            }
        }
        let mut changed = self.gateway_catalog_verified != dynamic || self.models != models;
        for agent in &mut self.agents {
            let supported = if dynamic {
                models
                    .iter()
                    .filter(|model| match model.native_direct_only_agent.as_deref() {
                        Some(owner) => agent.agent_id == owner,
                        None => {
                            model.note == "协同路由"
                                && verified_routes.iter().any(|route| {
                                    route.agent_id == agent.agent_id
                                        && route.model_id == model.model_id
                                })
                        }
                    })
                    .map(|m| m.model_id.clone())
                    .collect()
            } else {
                profiles
                    .iter()
                    .find(|p| p.agent_id == agent.agent_id)
                    .map(|p| p.supported_models.clone())
                    .unwrap_or_default()
            };
            changed |= agent.supported_models != supported;
            agent.supported_models = supported;
        }
        self.set_model_catalog(models);
        self.gateway_catalog_verified = dynamic;
        changed
    }

    /// 内建目录仅供展示，不证明协同模型可执行。
    #[must_use]
    pub fn gateway_catalog_verified(&self) -> bool {
        self.gateway_catalog_verified
    }

    #[must_use]
    pub fn reconcile(&self, req: ReconcileRequest) -> ReconcileOutcome {
        reconcile_capabilities(&self.agents, &self.models, req)
    }

    #[must_use]
    pub fn assess_safety(&self, tool_kind: &str, command_or_target: &str) -> RedlineAssessment {
        assess_command_safety(tool_kind, command_or_target)
    }

    pub fn validate_approval(
        &self,
        approval: &ApprovalItemSnapshot,
        resolution: ApprovalResolutionKind,
    ) -> Result<(), ActionableError> {
        validate_approval_resolution(approval, resolution)
    }

    pub fn save_draft(&mut self, draft: DraftSnapshot) -> DraftSaveOutcome {
        self.drafts.save(draft)
    }

    #[must_use]
    pub fn draft_for(&self, session_id: &str) -> Option<&DraftSnapshot> {
        self.drafts.get(session_id)
    }

    pub fn clear_draft(&mut self, session_id: &str) -> Option<DraftSnapshot> {
        self.drafts.clear(session_id)
    }

    #[must_use]
    pub fn all_drafts(&self) -> Vec<DraftSnapshot> {
        self.drafts.all()
    }

    pub fn enqueue_turn(&mut self, item: QueuedMessageItem) -> Vec<QueuedMessageItem> {
        self.queues.enqueue(item)
    }

    pub fn promote_queued_turn(
        &mut self,
        session_id: &str,
        queue_id: &str,
        target_behavior: ActiveTurnBehavior,
    ) -> Result<QueuePromotion, ActionableError> {
        self.queues.promote(session_id, queue_id, target_behavior)
    }

    pub fn cancel_queued_turn(
        &mut self,
        session_id: &str,
        queue_id: &str,
    ) -> Result<Vec<QueuedMessageItem>, ActionableError> {
        self.queues.cancel(session_id, queue_id)
    }

    pub fn pop_queued_turn(&mut self, session_id: &str) -> Option<QueuedMessageItem> {
        self.queues.pop_next(session_id)
    }

    #[must_use]
    pub fn queued_turns(&self, session_id: &str) -> Vec<QueuedMessageItem> {
        self.queues.snapshot(session_id)
    }

    pub fn sort_workspaces(&self, workspaces: &mut [WorkspaceSummary]) {
        sort_workspaces_by_attention(workspaces);
    }

    pub fn sort_quick_chats(&self, chats: &mut [QuickChatSummary]) {
        sort_quick_chats_by_attention(chats);
    }

    #[must_use]
    pub fn project_bucket(
        &self,
        workspaces: &[WorkspaceSummary],
        project_id: &str,
    ) -> WorkspaceBucket {
        project_aggregated_bucket(workspaces, project_id)
    }
}

#[cfg(test)]
mod routing_tests {
    use super::*;

    #[test]
    fn gateway_models_require_verified_driver_route_and_respect_owner() {
        let mut orch = CoreOrchestrator::new();
        let mut shared = default_model_catalog().remove(0);
        shared.model_id = "group/shared-route".into();
        shared.native_direct_only_agent = None;
        shared.note = "协同路由".into();
        let mut direct = default_model_catalog()
            .into_iter()
            .find(|model| model.native_direct_only_agent.is_some())
            .expect("原生直连夹具");
        direct.native_direct_only_agent = Some("agy".into());
        let routes = [VerifiedGatewayRoute::new("codex", "group/shared-route")];
        assert!(orch.sync_gateway_catalog(Some(vec![shared, direct.clone()]), &routes));
        let models = |agent: &str| {
            orch.agents()
                .iter()
                .find(|item| item.agent_id == agent)
                .map(|item| item.supported_models.clone())
                .unwrap_or_default()
        };
        assert_eq!(models("codex"), ["group/shared-route"]);
        assert!(models("claude").is_empty(), "未核验的网关驱动不得放行");
        assert!(models("pi").is_empty(), "未核验的网关驱动不得放行");
        assert_eq!(models("agy"), [direct.model_id]);
        assert!(
            routes
                .iter()
                .all(|route| route.model_id == "group/shared-route")
        );
    }
}
