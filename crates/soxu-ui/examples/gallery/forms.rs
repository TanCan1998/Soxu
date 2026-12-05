use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Pixels, SharedString,
    Styled as _, Window,
};
use soxu_ui::{
    components::{
        Button, ButtonVariant, Checkbox, Dropdown, Segmented, SettingRow, ShortcutRecorder, Switch,
    },
    px,
    text_editor::{TextEditor, TextEditorState},
    text_input::TextField,
    theme::{
        state,
        tokens::{radius, spacing, typography},
    },
};

use super::{
    Gallery, LONG_LABEL, action, caption, change, column, example, hover_tip, panel, row,
    sample_label, secondary_k, section,
};

pub(super) struct Forms {
    pub(super) switch_on: bool,
    pub(super) toggles: usize,
    pub(super) checked: bool,
    pub(super) segment: usize,
    pub(super) dropdown_open: bool,
    pub(super) dropdown_index: usize,
    pub(super) recording: bool,
    pub(super) keys: SharedString,
    pub(super) field: Entity<TextField>,
    pub(super) editor: Entity<TextEditorState>,
}

impl Forms {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Gallery>) -> Self {
        let editor = cx.new(|cx| {
            TextEditorState::new(window, cx)
                .placeholder("输入多行文字")
                .auto_grow(2, 5)
        });
        editor.update(cx, |editor, cx| {
            editor.set_value(
                "中文与 Emoji 🧪\n段落会随输入增高，右键可打开编辑菜单。",
                window,
                cx,
            )
        });
        Self {
            switch_on: false,
            toggles: 0,
            checked: true,
            segment: 0,
            dropdown_open: false,
            dropdown_index: 0,
            recording: false,
            keys: secondary_k().into(),
            field: cx.new(|cx| TextField::new("输入中文或 Emoji", cx)),
            editor,
        }
    }
}

impl Gallery {
    pub(super) fn render_forms(
        &self,
        width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let checkbox_width = width.min(px(480.0));
        let checkbox_label = sample_label(
            window,
            (checkbox_width - px(24.0)).max(Pixels::ZERO),
            typography::TEXT_BODY_PX,
        );
        let forms = &self.forms;
        let toggles = column(spacing::SPACE_2_PX)
            .child(
                SettingRow::new("live-switch-row", "可交互开关")
                    .description(format!(
                        "已切换 {} 次 · 当前{}",
                        forms.toggles,
                        if forms.switch_on { "开启" } else { "关闭" }
                    ))
                    .control(example(
                        "gallery-switch",
                        Switch::new("switch-live", "开关", forms.switch_on).on_toggle(change(
                            cx,
                            |this, value, _| {
                                this.forms.switch_on = value;
                                this.forms.toggles += 1;
                            },
                        )),
                    )),
            )
            .child(
                SettingRow::new("disabled-switch-row", "禁用的开关").control(example(
                    "gallery-switch-disabled",
                    Switch::new("switch-disabled", "禁用的开关", !forms.switch_on)
                        .on_toggle(change(cx, |this, value: bool, _| {
                            this.forms.switch_on = !value;
                            this.forms.toggles += 1;
                        }))
                        .disabled(true),
                )),
            )
            .child(example(
                "gallery-checkbox",
                Checkbox::new("checkbox-live", "接收通知", forms.checked)
                    .on_change(change(cx, |this, value, _| this.forms.checked = value)),
            ))
            .child(example(
                "gallery-checkbox-disabled",
                Checkbox::new("checkbox-disabled", "禁用的复选框", forms.checked)
                    .on_change(change(cx, |this, value, _| this.forms.checked = value))
                    .disabled(true),
            ))
            .child(
                example(
                    "long-checkbox",
                    hover_tip(
                        "checkbox-long-full",
                        LONG_LABEL,
                        Checkbox::new("checkbox-long", checkbox_label, !forms.checked).on_change(
                            change(cx, |this, value: bool, _| this.forms.checked = !value),
                        ),
                    ),
                )
                .w(checkbox_width)
                .truncate(),
            );
        let segment_width = px(216.0);
        let selection = column(spacing::SPACE_2_PX)
            .child(hover_tip(
                "segment-tip",
                "方向键切换选项，Tab 移动焦点，均跳过禁用项",
                example(
                    "gallery-segments",
                    Segmented::new(
                        "form-segments",
                        ["队列", "禁用", "调整"],
                        forms.segment,
                        segment_width,
                    )
                    .disabled(1)
                    .on_change(change(cx, |this, index, _| this.forms.segment = index)),
                )
                .w(segment_width),
            ))
            .child(
                row()
                    .child(example(
                        "gallery-dropdown",
                        Dropdown::new("dropdown-live", "排序方式", ["按名称", "按时间", "按状态"])
                            .open(forms.dropdown_open)
                            .selected(forms.dropdown_index)
                            .on_toggle(change(cx, |this, open, _| this.forms.dropdown_open = open))
                            .on_select(change(cx, |this, index, _| {
                                this.forms.dropdown_index = index
                            })),
                    ))
                    .child(
                        example(
                            "gallery-dropdown-disabled",
                            Dropdown::new(
                                "dropdown-disabled",
                                "下拉框（禁用）",
                                ["按名称", "按时间"],
                            ),
                        )
                        .opacity(0.55),
                    ),
            )
            .child(caption(palette, "下拉菜单支持方向键、Esc 和点外关闭"));
        let shortcut = row()
            .child(
                ShortcutRecorder::new("shortcut-recorder", forms.keys.clone())
                    .recording(forms.recording)
                    .on_start(action(cx, |this, _, _| this.forms.recording = true))
                    .on_record(change(cx, |this, key: Option<gpui::Keystroke>, cx| {
                        this.forms.recording = false;
                        if let Some(key) = key {
                            this.forms.keys = key.display(cx.platform_info().os).to_string().into();
                        }
                    })),
            )
            .child(example(
                "shortcut-reset",
                Button::new("shortcut-reset", "恢复默认")
                    .variant(ButtonVariant::Ghost)
                    .on_click(action(cx, |this, _, _| {
                        this.forms.keys = secondary_k().into();
                        this.forms.recording = false;
                    })),
            ));
        let text = column(spacing::SPACE_2_PX)
            .child(caption(palette, "单行 · 可横向滚动"))
            .child(
                example("gallery-text-field", forms.field.clone())
                    .w_full()
                    .max_w(px(192.0))
                    .min_w_0()
                    .overflow_hidden()
                    .bg(palette.surface_inset)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .rounded(px(radius::RADIUS_MD_PX))
                    .p(px(spacing::SPACE_2_PX)),
            )
            .child(caption(palette, "多行 · 自动增高，右键打开编辑菜单"))
            .child(
                example(
                    "gallery-text-editor",
                    TextEditor::new("gallery-editor", &forms.editor),
                )
                .w_full()
                .min_h_0()
                .max_h(px(176.0))
                .bg(palette.surface_inset)
                .border_1()
                .border_color(palette.border_subtle)
                .rounded(px(radius::RADIUS_MD_PX)),
            );
        section(
            "gallery-forms",
            "表单与输入",
            column(spacing::SPACE_3_PX)
                .child(panel("toggle-panel", "Switch / Checkbox", toggles))
                .child(panel("selection-panel", "Segmented / Dropdown", selection))
                .child(panel("shortcut-panel", "ShortcutRecorder", shortcut))
                .child(panel("text-panel", "TextField / TextEditor", text)),
        )
    }
}
