//! 行级批注键与草稿生命周期。

use super::model::{DiffBase, DiffState};
use super::parse::{DiffLine, DiffSide};
use crate::i18n::right_panel_text as copy;

/// 一条批注的完整定位键。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationKey {
    /// 仓库相对路径。
    pub path: String,
    /// 补丁侧别。
    pub side: DiffSide,
    /// 对应该侧的实际行号。
    pub line: u32,
    /// 批注时的 Diff 基准。
    pub base: DiffBase,
}

impl AnnotationKey {
    pub(crate) fn for_line(
        path: &str,
        base: &DiffBase,
        line: &DiffLine,
        side: DiffSide,
    ) -> Option<Self> {
        Some(Self {
            path: path.to_owned(),
            side,
            line: line.line_on(side)?,
            base: base.clone(),
        })
    }

    /// 带侧别的批注位置。
    pub fn anchor(&self) -> String {
        let side = match self.side {
            DiffSide::Old => copy::DIFF_SPLIT_OLD.text(),
            DiffSide::New => copy::DIFF_SPLIT_NEW.text(),
        };
        copy::ann_attached(&self.path, self.line, side)
    }
}

/// 已附着的行级批注。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    /// 批注定位键。
    pub key: AnnotationKey,
    /// 批注内容。
    pub text: String,
}

/// 内联批注输入条的当前目标。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationTarget {
    /// 实际补丁行下标。
    pub line_index: usize,
    /// 批注定位键。
    pub key: AnnotationKey,
}

impl DiffState {
    /// 打开或收起有效目标的草稿。
    pub fn toggle_annotation_target(&mut self, target: AnnotationTarget) {
        if self.annotation_target.as_ref() == Some(&target) {
            self.cancel_annotation();
        } else if self.matches_annotation_target(&target) {
            self.annotation_target = Some(target);
        }
    }

    fn matches_annotation_target(&self, target: &AnnotationTarget) -> bool {
        self.base == target.key.base
            && self.selected_path() == Some(target.key.path.as_str())
            && self
                .parsed
                .lines
                .get(target.line_index)
                .and_then(|line| line.line_on(target.key.side))
                == Some(target.key.line)
    }

    /// 关闭批注草稿。
    pub fn cancel_annotation(&mut self) {
        self.annotation_target = None;
    }

    /// 保存有效批注，同一完整定位键只保留最新内容。
    pub fn commit_annotation(&mut self, text: &str) -> Option<Annotation> {
        let target = self.annotation_target.take()?;
        let text = text.trim();
        if text.is_empty() || !self.matches_annotation_target(&target) {
            return None;
        }
        let annotation = Annotation {
            key: target.key,
            text: text.to_owned(),
        };
        self.remove_annotation(&annotation.key);
        self.annotations.push(annotation.clone());
        Some(annotation)
    }

    /// 删除指定定位键的批注。
    pub fn remove_annotation(&mut self, key: &AnnotationKey) -> bool {
        let before = self.annotations.len();
        self.annotations.retain(|annotation| &annotation.key != key);
        self.annotations.len() != before
    }
}
