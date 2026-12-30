//! 输入舱 `#` 符号检索：能力门控、查询防抖与在途代次隔离。

use super::*;
use crate::composer::{SymbolSearchState, hash_query};
use crate::search::SymbolCatalog;

/// 查询变化防抖窗口（毫秒）。
pub(super) const SYMBOL_SEARCH_DEBOUNCE_MS: u64 = 180;

/// 符号检索运行时状态（纯内存）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SymbolSearchRuntime {
    /// 查询代次：每次输入变化、清空查询、切换工作区或重连都会推进。
    pub(super) generation: u64,
    /// 最近一次生效的工作区绑定。
    pub(super) workspace_id: Option<String>,
    /// 最近一次握手代次。
    pub(super) connection_generation: u64,
    /// 当前能力门控错误态（`None` 表示在线、有能力且已绑定工作区）。
    pub(super) error_state: Option<SymbolSearchState>,
    /// 防抖中待发出的查询。
    pub(super) pending_query: Option<String>,
    /// 已发出请求的 `(query, generation)`。
    pub(super) in_flight: Option<(String, u64)>,
}

impl WorkbenchShell {
    /// 当前 `#` 检索门控：通过时返回绑定的工作区。
    fn symbol_search_gate(&self) -> Result<String, SymbolSearchState> {
        if self.daemon.status.state != ConnectionState::Online {
            return Err(SymbolSearchState::Offline);
        }
        if !self.daemon.status.supports(DaemonFeature::WorkspaceSymbols) {
            return Err(SymbolSearchState::CapabilityMissing);
        }
        self.active_workspace_id()
            .ok_or(SymbolSearchState::WorkspaceMissing)
    }

    fn invalidate_symbol_search(&mut self) {
        self.symbol_search.generation = self.symbol_search.generation.wrapping_add(1);
        self.symbol_search.pending_query = None;
        self.symbol_search.in_flight = None;
        self.symbol_search_task = None;
        self.symbol_catalog = SymbolCatalog::empty();
    }

    /// 同步当前连接/工作区/能力门控；变化时作废旧目录与所有迟到响应。
    pub(super) fn sync_symbol_search_state(&mut self, cx: &mut Context<Self>) {
        let connection_generation = self.overlay_host.read(cx).connection_generation();
        let gate = self.symbol_search_gate();
        let next_error = gate.as_ref().err().copied();
        let next_workspace = gate.as_ref().ok().cloned();
        let connection_changed = self.symbol_search.connection_generation != connection_generation;
        let workspace_changed = self.symbol_search.workspace_id != next_workspace;
        let error_changed = self.symbol_search.error_state != next_error;
        if !connection_changed && !workspace_changed && !error_changed {
            return;
        }
        self.symbol_search.connection_generation = connection_generation;
        self.symbol_search.workspace_id = next_workspace.clone();
        self.symbol_search.error_state = next_error;
        self.invalidate_symbol_search();
        let empty = SymbolCatalog::empty();
        let state = next_error.unwrap_or(SymbolSearchState::Ready);
        self.composer.update(cx, |composer, cx| {
            composer.set_symbol_search_result(state, Some(empty), cx);
        });
        if let Some(workspace_id) = next_workspace {
            self.symbol_search.workspace_id = Some(workspace_id);
            let draft = self.composer.read(cx).draft_text(cx);
            if let Some(query) = hash_query(&draft) {
                self.on_symbol_query(Some(query), cx);
            }
        }
    }

    /// 草稿 `#` 查询变化：空查询取消在途；非空查询进入防抖。
    pub(super) fn on_symbol_query(&mut self, query: Option<String>, cx: &mut Context<Self>) {
        let connection_generation = self.overlay_host.read(cx).connection_generation();
        let Some(query) = query else {
            // 离开 `#` 查询态只取消在途/防抖并推进代次，不强制重算草稿补全，
            // 避免 Esc 关闭浮层后被状态回填重新打开。
            self.symbol_search.generation = self.symbol_search.generation.wrapping_add(1);
            self.symbol_search.pending_query = None;
            self.symbol_search.in_flight = None;
            self.symbol_search_task = None;
            return;
        };
        match self.symbol_search_gate() {
            Ok(workspace_id) => {
                let workspace_changed =
                    self.symbol_search.workspace_id.as_deref() != Some(workspace_id.as_str());
                let connection_changed =
                    self.symbol_search.connection_generation != connection_generation;
                if workspace_changed || connection_changed {
                    self.symbol_search.workspace_id = Some(workspace_id);
                    self.symbol_search.connection_generation = connection_generation;
                    self.symbol_search.error_state = None;
                    self.symbol_catalog = SymbolCatalog::empty();
                }
                self.symbol_search.generation = self.symbol_search.generation.wrapping_add(1);
                let generation = self.symbol_search.generation;
                self.symbol_search.pending_query = Some(query);
                self.symbol_search.in_flight = None;
                let empty = SymbolCatalog::empty();
                self.symbol_catalog = SymbolCatalog::empty();
                self.composer.update(cx, |composer, cx| {
                    composer.set_symbol_search_result(SymbolSearchState::Loading, Some(empty), cx);
                });
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(SYMBOL_SEARCH_DEBOUNCE_MS))
                        .await;
                    let _ = this.update(cx, |shell, cx| {
                        shell.flush_symbol_query(generation, cx);
                    });
                });
                self.symbol_search_task = Some(task);
            }
            Err(state) => {
                self.symbol_search.workspace_id = None;
                self.symbol_search.connection_generation = connection_generation;
                self.symbol_search.error_state = Some(state);
                self.invalidate_symbol_search();
                let empty = SymbolCatalog::empty();
                self.composer.update(cx, |composer, cx| {
                    composer.set_symbol_search_result(state, Some(empty), cx);
                });
            }
        }
    }

    /// 防抖到期：只有最新代次才允许发出 `ListWorkspaceSymbols`。
    fn flush_symbol_query(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.symbol_search.generation != generation {
            return;
        }
        if self.symbol_search.connection_generation
            != self.overlay_host.read(cx).connection_generation()
            || self.symbol_search.workspace_id != self.active_workspace_id()
        {
            self.sync_symbol_search_state(cx);
            return;
        }
        let Some(query) = self.symbol_search.pending_query.take() else {
            return;
        };
        let Ok(workspace_id) = self.symbol_search_gate() else {
            let state = self
                .symbol_search
                .error_state
                .unwrap_or(SymbolSearchState::Offline);
            let empty = SymbolCatalog::empty();
            self.composer.update(cx, |composer, cx| {
                composer.set_symbol_search_result(state, Some(empty), cx);
            });
            return;
        };
        self.symbol_search.in_flight = Some((query.clone(), generation));
        let request = soxu_protocol::WorkspaceSymbolsRequest {
            workspace_id: workspace_id.clone(),
            query: (!query.is_empty()).then(|| query.clone()),
            limit: Some(16),
        };
        let context = RequestContext::WorkspaceSymbols {
            workspace_id,
            query,
            generation,
        };
        self.send_request_with_context(
            PendingRequestKind::WorkspaceSymbols,
            RpcCommand::ListWorkspaceSymbols(request),
            Some(context),
            cx,
        );
    }

    /// 应用符号检索成功结果：代次、工作区与在途词全部匹配才回填真实目录。
    pub(super) fn apply_symbol_search_result(
        &mut self,
        context: Option<&RequestContext>,
        result: &RpcResultData,
        cx: &mut Context<Self>,
    ) {
        let Some(RequestContext::WorkspaceSymbols {
            workspace_id,
            query,
            generation,
        }) = context
        else {
            return;
        };
        if self.symbol_search.connection_generation
            != self.overlay_host.read(cx).connection_generation()
            || self.active_workspace_id().as_deref() != Some(workspace_id.as_str())
            || *generation != self.symbol_search.generation
            || self.symbol_search.in_flight.as_ref() != Some(&(query.clone(), *generation))
            || self.symbol_search.workspace_id.as_deref() != Some(workspace_id.as_str())
        {
            return;
        }
        self.symbol_search.in_flight = None;
        let catalog = match result {
            RpcResultData::WorkspaceSymbols(result) if result.workspace_id == *workspace_id => {
                SymbolCatalog::from_protocol(&result.symbols)
            }
            _ => {
                self.symbol_catalog = SymbolCatalog::empty();
                let empty = SymbolCatalog::empty();
                self.composer.update(cx, |composer, cx| {
                    composer.set_symbol_search_result(SymbolSearchState::Failed, Some(empty), cx);
                });
                return;
            }
        };
        self.symbol_catalog = catalog.clone();
        self.composer.update(cx, |composer, cx| {
            composer.set_symbol_search_result(SymbolSearchState::Ready, Some(catalog), cx);
        });
    }

    /// 符号检索失败：仍匹配当前代次/工作区/在途词时回落为可重试的失败态。
    pub(super) fn apply_symbol_search_failure(
        &mut self,
        context: Option<&RequestContext>,
        cx: &mut Context<Self>,
    ) {
        let Some(RequestContext::WorkspaceSymbols {
            workspace_id,
            query,
            generation,
        }) = context
        else {
            return;
        };
        if self.symbol_search.connection_generation
            != self.overlay_host.read(cx).connection_generation()
            || self.active_workspace_id().as_deref() != Some(workspace_id.as_str())
            || *generation != self.symbol_search.generation
            || self.symbol_search.in_flight.as_ref() != Some(&(query.clone(), *generation))
            || self.symbol_search.workspace_id.as_deref() != Some(workspace_id.as_str())
        {
            return;
        }
        self.symbol_search.in_flight = None;
        self.symbol_catalog = SymbolCatalog::empty();
        let empty = SymbolCatalog::empty();
        self.composer.update(cx, |composer, cx| {
            composer.set_symbol_search_result(SymbolSearchState::Failed, Some(empty), cx);
        });
    }
}
