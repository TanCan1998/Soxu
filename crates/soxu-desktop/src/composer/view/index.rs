//! 补全索引桥接：工作区文件、符号目录与已发现技能注入输入舱。

use std::cell::Cell;
use std::rc::Rc;

use gpui::Context;
use soxu_protocol::{ComposerChip, ComposerChipKind};

use super::{CacheSlot, ComposerView};
use crate::composer::autocomplete::{
    self as autocomplete_model, Autocomplete, AutocompleteIndex, AutocompleteTarget,
    SymbolSearchState,
};
use crate::composer::spec;
use crate::composer::view::ComposerEvent;
use crate::search::SymbolCatalog;

/// 补全目标 → 引用芯片（文件/符号共用工坊文件芯片类型）。
pub(super) fn chip_from_target(target: &AutocompleteTarget) -> Option<ComposerChip> {
    match target {
        AutocompleteTarget::File { path } => Some(ComposerChip {
            id: format!("autocomplete:file:{path}"),
            kind: ComposerChipKind::File,
            label: path.clone(),
            path_or_ref: Some(path.clone()),
            target_agent: None,
            target_model: None,
            target_thinking: None,
        }),
        AutocompleteTarget::Symbol {
            name,
            kind: _,
            path,
            line,
        } => {
            let location = if *line > 0 {
                format!("{path}:{line}")
            } else {
                path.clone()
            };
            Some(ComposerChip {
                id: format!("autocomplete:symbol:{name}@{location}"),
                kind: ComposerChipKind::File,
                label: format!("{name} ({location})"),
                path_or_ref: Some(path.clone()),
                target_agent: None,
                target_model: None,
                target_thinking: None,
            })
        }
        _ => None,
    }
}

impl ComposerView {
    /// 绑定壳层的缓存占位；真实高度在预绘制阶段测得。
    pub(crate) fn with_cache_slot(mut self, shell: gpui::EntityId) -> Self {
        self.cache_slot = Some(CacheSlot {
            shell,
            height: Rc::new(Cell::new(gpui::px(spec::EDITOR_MAX_HEIGHT_PX / 2.0))),
            bounds: Rc::new(Cell::new(None)),
        });
        self
    }

    pub(crate) fn cached_height(&self) -> gpui::Pixels {
        self.cache_slot.as_ref().map_or_else(
            || gpui::px(spec::EDITOR_MAX_HEIGHT_PX / 2.0),
            |slot| slot.height.get(),
        )
    }

    pub(crate) fn cache_slot_ref(&self) -> Option<CacheSlot> {
        self.cache_slot.clone()
    }

    /// 更新当前工作区文件列表与只读符号索引；变化时重算当前草稿补全。
    pub fn set_workspace_index(
        &mut self,
        files: Vec<String>,
        symbols: SymbolCatalog,
        cx: &mut Context<Self>,
    ) {
        if self.index.files == files && self.index.symbols == symbols {
            return;
        }
        self.index.files = files;
        self.index.symbols = symbols;
        self.refresh_autocomplete(cx);
    }

    /// 注入已发现技能项（`(命令名, 说明)`）；变化时重算当前草稿补全。
    pub fn set_discovered_skills(&mut self, skills: Vec<(String, String)>, cx: &mut Context<Self>) {
        if self.index.skills == skills {
            return;
        }
        self.index.skills = skills;
        self.refresh_autocomplete(cx);
    }

    /// 更新 `#` 符号检索可用性状态；变化时重算当前补全。
    pub fn set_symbol_search_state(&mut self, state: SymbolSearchState, cx: &mut Context<Self>) {
        if self.index.symbol_state == state {
            return;
        }
        self.index.symbol_state = state;
        self.refresh_autocomplete(cx);
    }

    /// 一次写入符号结果与检索状态，避免中间态触发重复重算。
    pub fn set_symbol_search_result(
        &mut self,
        state: SymbolSearchState,
        symbols: Option<SymbolCatalog>,
        cx: &mut Context<Self>,
    ) {
        let next_symbols = symbols.unwrap_or_else(|| self.index.symbols.clone());
        if self.index.symbol_state == state && self.index.symbols == next_symbols {
            return;
        }
        self.index.symbol_state = state;
        self.index.symbols = next_symbols;
        self.refresh_autocomplete(cx);
    }

    /// 把当前草稿末尾的 `#` 查询变化通知壳层；非 `#` 文本不产生事件。
    pub(crate) fn emit_symbol_query(&mut self, text: &str, cx: &mut Context<Self>) {
        let query = autocomplete_model::hash_query(text);
        if query.is_some() || self.symbol_query_active {
            self.symbol_query_active = query.is_some();
            cx.emit(ComposerEvent::SymbolQuery { query });
        }
    }

    /// 离开 `#` 查询态时只发一次取消事件（避免普通输入污染事件流）。
    pub(crate) fn clear_symbol_query(&mut self, cx: &mut Context<Self>) {
        if self.symbol_query_active {
            self.symbol_query_active = false;
            cx.emit(ComposerEvent::SymbolQuery { query: None });
        }
    }

    /// 全局快捷键 `Ctrl/Cmd+Shift+A`：打开并聚焦代理选择器。
    pub fn focus_agent_picker(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.focus_picker(true, window, cx);
    }

    /// 全局快捷键 `Ctrl/Cmd+Shift+M`：打开并聚焦模型选择器。
    pub fn focus_model_picker(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.focus_picker(false, window, cx);
    }

    fn focus_picker(&mut self, agent: bool, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(session) = self.current_session() else {
            let source =
                crate::i18n::LocalizedSource::from_localized(super::support::status_no_session());
            self.set_inline_status_source(false, source, cx);
            return;
        };
        let (agent_id, model_id) = (session.agent_id.clone(), session.model_id.clone());
        let agent_known = self
            .agents
            .iter()
            .any(|candidate| candidate.installed && candidate.agent_id == agent_id);
        let model_known = self
            .agents
            .iter()
            .find(|candidate| candidate.agent_id == agent_id)
            .is_some_and(|candidate| candidate.supported_models.contains(&model_id));
        let row_available = if agent { agent_known } else { model_known };
        let target = if row_available {
            let key = if agent {
                format!("picker-agent:{agent_id}")
            } else {
                format!("picker-model:{model_id}")
            };
            self.focus_for(key, cx)
        } else {
            self.focus_for(super::ComposerMenu::PICKER_TRIGGER, cx)
        };
        self.menu = super::ComposerMenu::Picker;
        self.autocomplete = None;
        cx.notify();
        soxu_ui::popup::focus_after_layout(target, window);
    }

    /// 一体化选择器浮层当前是否打开（壳层快捷键测试与诊断用）。
    pub fn picker_menu_open(&self) -> bool {
        self.menu == super::ComposerMenu::Picker && self.autocomplete.is_none()
    }

    /// 当前补全索引（测试与诊断用）。
    pub fn autocomplete_index(&self) -> &AutocompleteIndex {
        &self.index
    }

    pub(super) fn autocomplete_for(&self, text: &str) -> Option<Autocomplete> {
        autocomplete_model::compute_with_index(text, &self.agents, &self.index)
    }

    fn refresh_autocomplete(&mut self, cx: &mut Context<Self>) {
        let text = self.editor_entity().read(cx).value().to_string();
        let next = autocomplete_model::compute_with_index(&text, &self.agents, &self.index);
        if next != self.autocomplete {
            self.autocomplete = next;
            cx.notify();
        }
    }

    /// 把引用芯片加入当前草稿（会话内或空态会话外共用）。
    pub(crate) fn push_reference_chips(&mut self, chips: Vec<ComposerChip>) {
        if chips.is_empty() {
            return;
        }
        if self.can_submit_quick_chat() {
            for chip in chips {
                self.sessionless_chips.push(chip);
            }
            return;
        }
        if let Some(session) = self.current_session_mut() {
            for chip in chips {
                session.state.chips.push(chip);
            }
        }
    }
}
