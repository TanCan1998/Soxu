//! 代码视图：保留语法令牌，交给 GPUI 按真实宽度整形与换行。

use gpui::{
    App, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, StyledText, TextRun, Window, div, font, px,
};

use crate::theme::{Palette, state, tokens};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeRole {
    Plain,
    Keyword,
    Function,
    Type,
    String,
    Number,
    Comment,
    Operator,
    Property,
    Macro,
    DiffAdd,
    DiffAddGutter,
    DiffDelete,
    DiffDeleteGutter,
}

impl CodeRole {
    fn color(self, palette: &Palette) -> Hsla {
        use tokens::color::{dark, light};
        let dark_mode = palette.is_dark;
        let token = match (self, dark_mode) {
            (Self::Plain, true) => dark::SYNTAX_PLAIN,
            (Self::Plain, false) => light::SYNTAX_PLAIN,
            (Self::Keyword, true) => dark::SYNTAX_KEYWORD,
            (Self::Keyword, false) => light::SYNTAX_KEYWORD,
            (Self::Function, true) => dark::SYNTAX_FUNCTION,
            (Self::Function, false) => light::SYNTAX_FUNCTION,
            (Self::Type, true) => dark::SYNTAX_TYPE,
            (Self::Type, false) => light::SYNTAX_TYPE,
            (Self::String, true) => dark::SYNTAX_STRING,
            (Self::String, false) => light::SYNTAX_STRING,
            (Self::Number, true) => dark::SYNTAX_NUMBER,
            (Self::Number, false) => light::SYNTAX_NUMBER,
            (Self::Comment, true) => dark::SYNTAX_COMMENT,
            (Self::Comment, false) => light::SYNTAX_COMMENT,
            (Self::Operator, true) => dark::SYNTAX_OPERATOR,
            (Self::Operator, false) => light::SYNTAX_OPERATOR,
            (Self::Property, true) => dark::SYNTAX_PROPERTY,
            (Self::Property, false) => light::SYNTAX_PROPERTY,
            (Self::Macro, true) => dark::SYNTAX_MACRO,
            (Self::Macro, false) => light::SYNTAX_MACRO,
            (Self::DiffAdd, true) => dark::SYNTAX_DIFF_ADD_BG,
            (Self::DiffAdd, false) => light::SYNTAX_DIFF_ADD_BG,
            (Self::DiffDelete, true) => dark::SYNTAX_DIFF_DEL_BG,
            (Self::DiffDelete, false) => light::SYNTAX_DIFF_DEL_BG,
            (Self::DiffAddGutter, true) => dark::SYNTAX_DIFF_ADD_GUTTER,
            (Self::DiffAddGutter, false) => light::SYNTAX_DIFF_ADD_GUTTER,
            (Self::DiffDeleteGutter, true) => dark::SYNTAX_DIFF_DEL_GUTTER,
            (Self::DiffDeleteGutter, false) => light::SYNTAX_DIFF_DEL_GUTTER,
        };
        if self.is_diff() {
            crate::theme::palette::translucent_hsla(token)
        } else {
            crate::theme::palette::solid_hsla(token)
        }
    }

    fn is_diff(self) -> bool {
        matches!(
            self,
            Self::DiffAdd | Self::DiffAddGutter | Self::DiffDelete | Self::DiffDeleteGutter
        )
    }
}

/// 一行内的着色片段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSpan {
    pub text: SharedString,
    pub role: CodeRole,
}

impl CodeSpan {
    pub fn new(text: impl Into<SharedString>, role: CodeRole) -> Self {
        Self {
            text: text.into(),
            role,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// 测试辅助：记录真实渲染路径里根节点与各 `TextRun` 实际使用的字体族。
    static RENDERED_CODE_FAMILIES: std::cell::RefCell<(Vec<SharedString>, Vec<SharedString>)> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

#[cfg(test)]
fn clear_rendered_code_families() {
    RENDERED_CODE_FAMILIES.with_borrow_mut(|(roots, runs)| {
        roots.clear();
        runs.clear();
    });
}

#[cfg(test)]
fn rendered_code_families() -> (Vec<String>, Vec<String>) {
    RENDERED_CODE_FAMILIES.with_borrow(|(roots, runs)| {
        (
            roots.iter().map(ToString::to_string).collect(),
            runs.iter().map(ToString::to_string).collect(),
        )
    })
}

fn styled_line(
    spans: &[CodeSpan],
    palette: &Palette,
    family: &SharedString,
) -> (StyledText, SharedString) {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(spans.len());
    for span in spans.iter().filter(|span| !span.text.is_empty()) {
        text.push_str(&span.text);
        let run_font = font(family.clone());
        #[cfg(test)]
        RENDERED_CODE_FAMILIES.with_borrow_mut(|(_, rendered)| {
            rendered.push(run_font.family.clone());
        });
        runs.push(TextRun {
            len: span.text.len(),
            font: run_font,
            color: if span.role.is_diff() {
                CodeRole::Plain
            } else {
                span.role
            }
            .color(palette),
            background_color: span.role.is_diff().then(|| span.role.color(palette)),
            underline: None,
            strikethrough: None,
        });
    }
    let text = SharedString::from(text);
    (StyledText::new(text.clone()).with_runs(runs), text)
}

/// 只读代码表面：`lines` 的每一行由若干着色片段组成。
#[derive(gpui::IntoElement)]
pub struct CodeView {
    id: gpui::ElementId,
    lines: Vec<Vec<CodeSpan>>,
    font_family: Option<SharedString>,
}

impl CodeView {
    /// 省略字体族时采用当前全局排版配置的有效代码字体族；未安装全局配置时回落到默认等宽字体。
    pub fn new(id: impl Into<gpui::ElementId>, lines: Vec<Vec<CodeSpan>>) -> Self {
        Self {
            id: id.into(),
            lines,
            font_family: None,
        }
    }

    /// opt-in 显式字体族：同一族同时作用于根节点与每个 `TextRun`。
    pub fn new_with_family(
        id: impl Into<gpui::ElementId>,
        lines: Vec<Vec<CodeSpan>>,
        family: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            lines,
            font_family: Some(family.into()),
        }
    }
}

impl RenderOnce for CodeView {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let CodeView {
            id,
            lines,
            font_family,
        } = self;
        let family = font_family
            .unwrap_or_else(|| crate::theme::typography::current(cx).effective_code_family());
        #[cfg(test)]
        RENDERED_CODE_FAMILIES.with_borrow_mut(|(roots, _)| roots.push(family.clone()));
        div()
            .id(id)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .font_family(family.clone())
            .text_size(px(tokens::typography::FONT_CODE_SIZE_PX))
            .line_height(px(tokens::typography::FONT_CODE_SIZE_PX * 1.55))
            .whitespace_normal()
            .children(lines.iter().enumerate().map(|(index, spans)| {
                let (line, text) = styled_line(spans, &palette, &family);
                div()
                    .id(("code-logical-line", index))
                    .role(Role::Label)
                    .aria_label(text)
                    .w_full()
                    .min_w_0()
                    .child(line)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render};
    use std::{cell::Cell, rc::Rc};

    struct Fixture(Rc<Cell<bool>>);

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let prefix = "中英混排ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".repeat(8);
            let spans = [
                CodeSpan::new(prefix.clone(), CodeRole::Plain),
                CodeSpan::new("可读末尾", CodeRole::Keyword),
            ];
            let mono = SharedString::from(tokens::typography::FONT_MONO);
            let (line, _) = styled_line(&spans, &state::current(cx).palette(), &mono);
            let layout = line.layout().clone();
            let result = self.0.clone();
            div()
                .w(px(140.0))
                .whitespace_normal()
                .text_size(px(13.0))
                .child(line)
                .child(crate::measure::PrepaintMeasure::new(move |_, _, _| {
                    if let (Some(first), Some(tail)) = (
                        layout.position_for_index(0),
                        layout.position_for_index(prefix.len()),
                    ) {
                        let bounds = layout.bounds();
                        result.set(
                            tail.y > first.y && tail.y < bounds.bottom() && tail.x < bounds.right(),
                        );
                    }
                }))
        }
    }

    #[gpui::test]
    fn mixed_code_tail_wraps_inside_the_layout(cx: &mut gpui::TestAppContext) {
        let wrapped = Rc::new(Cell::new(false));
        let (_, window) = cx.add_window_view(|_, _| Fixture(wrapped.clone()));
        window.run_until_parked();
        assert!(wrapped.get());
    }

    struct CodeHost {
        explicit_family: Option<&'static str>,
    }

    impl Render for CodeHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let lines = vec![vec![
                CodeSpan::new("默认等宽", CodeRole::Plain),
                CodeSpan::new("显式覆盖", CodeRole::Keyword),
            ]];
            let view = match self.explicit_family {
                Some(family) => CodeView::new_with_family("code-view-family", lines, family),
                None => CodeView::new("code-view-family", lines),
            };
            div().w(px(400.0)).child(view)
        }
    }

    #[gpui::test]
    fn default_code_view_uses_default_mono_without_global_typography(
        cx: &mut gpui::TestAppContext,
    ) {
        clear_rendered_code_families();
        let (_, window) = cx.add_window_view(|_, _| CodeHost {
            explicit_family: None,
        });
        window.run_until_parked();
        let (roots, runs) = rendered_code_families();
        let expected = tokens::typography::FONT_MONO;
        assert!(
            !roots.is_empty() && roots.iter().all(|family| family == expected),
            "未安装全局配置时根节点必须沿用 FONT_MONO，实际：{roots:?}"
        );
        assert!(
            !runs.is_empty() && runs.iter().all(|family| family == expected),
            "未安装全局配置时每个 TextRun 必须沿用 FONT_MONO，实际：{runs:?}"
        );
    }

    #[gpui::test]
    fn default_code_view_follows_global_code_family_and_follow_ui(cx: &mut gpui::TestAppContext) {
        use crate::theme::typography::{self, TypographyConfig};

        let mut config = TypographyConfig {
            ui_family: "IBM Plex Sans".into(),
            code_family: "Maple Mono".into(),
            code_follows_ui: false,
            ..Default::default()
        };
        for expected in ["Maple Mono", "IBM Plex Sans", "Fira Code"] {
            if expected == "IBM Plex Sans" {
                config.code_follows_ui = true;
            } else if expected == "Fira Code" {
                config.code_follows_ui = false;
                config.code_family = "Fira Code".into();
            }
            clear_rendered_code_families();
            cx.update(|cx| typography::set(config.clone(), cx));
            let (_, window) = cx.add_window_view(|_, _| CodeHost {
                explicit_family: None,
            });
            window.run_until_parked();
            let (roots, runs) = rendered_code_families();
            assert!(
                !roots.is_empty() && roots.iter().all(|family| family == expected),
                "默认 CodeView 根节点必须采用 {expected}，实际：{roots:?}"
            );
            assert!(
                !runs.is_empty() && runs.iter().all(|family| family == expected),
                "默认 CodeView 每个 TextRun 必须采用 {expected}，实际：{runs:?}"
            );
        }
    }

    #[gpui::test]
    fn explicit_code_view_family_applies_to_root_and_text_runs(cx: &mut gpui::TestAppContext) {
        clear_rendered_code_families();
        let (_, window) = cx.add_window_view(|_, _| CodeHost {
            explicit_family: Some("Maple Mono"),
        });
        window.run_until_parked();
        let (roots, runs) = rendered_code_families();
        assert!(
            !roots.is_empty() && roots.iter().all(|family| family == "Maple Mono"),
            "显式字体族必须作用于 CodeView 根节点，实际：{roots:?}"
        );
        assert!(
            runs.len() >= 2 && runs.iter().all(|family| family == "Maple Mono"),
            "显式字体族必须同时写入每个 StyledText TextRun，实际：{runs:?}"
        );
    }
}
