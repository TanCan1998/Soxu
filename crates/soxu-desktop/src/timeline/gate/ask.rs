//! 结构化提问卡（`PendingUserInput`）：单选题、多选题、数字快选与提交前置校验。

use crate::timeline::gate::TOUCH_TARGET_MIN_PX;
use crate::timeline::model::{RowId, RowTone, TimelineRow, TimelineRowKind};
use crate::timeline::text;

/// 提问卡单个选项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskOption {
    /// 选项文案。
    pub label: String,
    /// 是否为首行推荐项（翠绿微标 `[推荐]`）。
    pub recommended: bool,
}

impl AskOption {
    /// 构造选项。
    pub fn new(label: impl Into<String>, recommended: bool) -> Self {
        Self {
            label: label.into(),
            recommended,
        }
    }
}

/// 提问卡单个问题。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskQuestion {
    /// 问题标题（进度头右侧）。
    pub title: String,
    /// 提问正文。
    pub prompt: String,
    /// 选项列表。
    pub options: Vec<AskOption>,
    /// 是否多选。
    pub multi: bool,
}

impl AskQuestion {
    /// 构造单选题。
    pub fn single(
        title: impl Into<String>,
        prompt: impl Into<String>,
        options: Vec<AskOption>,
    ) -> Self {
        Self {
            title: title.into(),
            prompt: prompt.into(),
            options,
            multi: false,
        }
    }

    /// 构造多选题。
    pub fn multiple(
        title: impl Into<String>,
        prompt: impl Into<String>,
        options: Vec<AskOption>,
    ) -> Self {
        Self {
            title: title.into(),
            prompt: prompt.into(),
            options,
            multi: true,
        }
    }

    /// 该选项的键盘数字快选微标（`1-9`；超过 9 项无快选）。
    pub fn digit_shortcut(index: usize) -> Option<char> {
        match index {
            0..=8 => char::from_digit(index as u32 + 1, 10),
            _ => None,
        }
    }
}

/// 结构化提问卡（`PendingUserInput`）状态。
#[derive(Clone, Debug)]
pub struct AskCard {
    /// 全部问题。
    pub questions: Vec<AskQuestion>,
    /// 当前问题下标。
    current: usize,
    /// 每题已选选项下标（多选可有多个）。
    selections: Vec<Vec<usize>>,
    /// 每题的自由补充输入。
    free_text: Vec<String>,
}

impl AskCard {
    /// 构造提问卡（全部题目初始未答）。
    pub fn new(questions: Vec<AskQuestion>) -> Self {
        let count = questions.len();
        Self {
            questions,
            current: 0,
            selections: vec![Vec::new(); count],
            free_text: vec![String::new(); count],
        }
    }

    /// 当前问题下标。
    pub fn current(&self) -> usize {
        self.current
    }

    /// 问题总数。
    pub fn total(&self) -> usize {
        self.questions.len()
    }

    /// 进度头文案：`问题 1 / 2 · 需你确认架构选型`。
    pub fn progress_label(&self) -> String {
        match self.questions.get(self.current) {
            Some(question) => text::ask_progress(self.current, self.total(), &question.title),
            None => text::ask_progress(0, self.total(), ""),
        }
    }

    /// 当前问题。
    pub fn current_question(&self) -> Option<&AskQuestion> {
        self.questions.get(self.current)
    }

    /// 当前题的已选下标。
    pub fn selection(&self) -> &[usize] {
        self.selections
            .get(self.current)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// 当前题的自由补充输入。
    pub fn free_text(&self) -> &str {
        self.free_text
            .get(self.current)
            .map(String::as_str)
            .unwrap_or("")
    }

    /// 写入当前题的自由补充输入。
    pub fn set_free_text(&mut self, value: impl Into<String>) {
        if let Some(slot) = self.free_text.get_mut(self.current) {
            *slot = value.into();
        }
    }

    /// 选择当前题的第 `index` 个选项。
    ///
    /// 单选替换原选择；多选切换；越界忽略。
    pub fn select(&mut self, index: usize) -> bool {
        let Some(question) = self.questions.get(self.current) else {
            return false;
        };
        if index >= question.options.len() {
            return false;
        }
        let multi = question.multi;
        let Some(slot) = self.selections.get_mut(self.current) else {
            return false;
        };
        if multi {
            match slot.iter().position(|selected| *selected == index) {
                Some(pos) => {
                    slot.remove(pos);
                }
                None => slot.push(index),
            }
        } else {
            slot.clear();
            slot.push(index);
        }
        true
    }

    /// 数字快选：`'1'..='9'` 映射到选项下标。
    pub fn select_digit(&mut self, digit: char) -> bool {
        match digit.to_digit(10) {
            Some(value) if (1..=9).contains(&value) => self.select(value as usize - 1),
            _ => false,
        }
    }

    /// 切到下一题；已是末题返回 `false`。
    pub fn next_question(&mut self) -> bool {
        if self.current + 1 >= self.questions.len() {
            return false;
        }
        self.current += 1;
        true
    }

    /// 切到上一题；已是首题返回 `false`。
    pub fn prev_question(&mut self) -> bool {
        if self.current == 0 {
            return false;
        }
        self.current -= 1;
        true
    }

    /// 某题是否已作答（选中至少一项，或填写了自由补充）。
    pub fn is_answered(&self, index: usize) -> bool {
        let has_choice = self
            .selections
            .get(index)
            .map(|slot| !slot.is_empty())
            .unwrap_or(false);
        let has_text = self
            .free_text
            .get(index)
            .map(|text| !text.trim().is_empty())
            .unwrap_or(false);
        has_choice || has_text
    }

    /// 是否全部题目已作答（决定「确认提交全部回答」是否可用）。
    pub fn can_submit(&self) -> bool {
        (0..self.questions.len()).all(|index| self.is_answered(index))
    }

    /// 汇总全部回答：`(问题下标, 选中文本, 自由补充)`。
    pub fn answers(&self) -> Vec<(usize, Vec<String>, String)> {
        self.questions
            .iter()
            .enumerate()
            .map(|(index, question)| {
                let picked = self
                    .selections
                    .get(index)
                    .map(|slot| {
                        slot.iter()
                            .filter_map(|option_index| {
                                question.options.get(*option_index).map(|o| o.label.clone())
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let free = self.free_text.get(index).cloned().unwrap_or_default();
                (index, picked, free)
            })
            .collect()
    }

    /// 触控/鼠标下限高度（44px 热区纪律）。
    pub fn option_min_height_px() -> f32 {
        TOUCH_TARGET_MIN_PX
    }

    /// 转为对话流行（标题即进度头，正文行数 = 当前题选项数）。
    pub fn row(&self, id: RowId) -> TimelineRow {
        let options = self
            .current_question()
            .map(|question| question.options.len())
            .unwrap_or(0);
        TimelineRow::new(
            id,
            TimelineRowKind::AskQuestion,
            self.progress_label(),
            options,
        )
        .expanded(true)
        .with_tone(RowTone::NeedsInput)
    }
}
