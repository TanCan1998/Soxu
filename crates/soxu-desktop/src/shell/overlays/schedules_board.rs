//! 调度看板弹窗组装（从 `shell/schedules.rs` 拆出，守住单文件体量红线）。

use gpui::{Context, ParentElement, Styled, WeakEntity, Window, div, px};
use soxu_ui::components::{Button, ButtonVariant, Dialog};
use soxu_ui::sp;

use crate::i18n::MsgKey;
use crate::schedules::{SCHEDULE_HIT_TARGET_MIN_PX, ScheduleForm, view};
use crate::ui::requests::ScheduleWriteAction;

impl super::super::WorkbenchShell {
    pub(in crate::shell) fn schedules_dialog(&self, cx: &Context<Self>) -> Option<Dialog> {
        let panel = self.schedule_panel.as_ref()?;
        let shell: WeakEntity<Self> = cx.weak_entity();
        let dismiss = {
            let shell = shell.clone();
            move |window: &mut Window, app: &mut gpui::App| {
                let _ = shell.update(app, |shell, cx| shell.close_schedules(window, cx));
            }
        };
        let rows = panel.rows.clone().unwrap_or_default();
        let selected = panel.selected.clone();
        let error = panel.error.clone();
        let editing = panel.editing.clone();
        let caps = panel.caps;
        let form_preview = panel.form_open.then(|| {
            let kind = panel.kind;
            let form = ScheduleForm {
                kind,
                value: {
                    let (_, value_field, _, _) = self.overlay_host.read(cx).schedule_fields();
                    value_field.read(cx).text().trim().to_owned()
                },
                name: String::new(),
                agent_id: String::new(),
                prompt: String::new(),
                paused: false,
            };
            (kind, form.next_runs(chrono::Utc::now()))
        });
        let (name, value, agent, prompt) = self.overlay_host.read(cx).schedule_fields();
        let fields = view::BoardFields {
            name: &name,
            value: &value,
            agent: &agent,
            prompt: &prompt,
        };
        let handlers = {
            let select_shell = shell.clone();
            let pause_shell = shell.clone();
            let trigger_shell = shell.clone();
            let delete_shell = shell.clone();
            let form_shell = shell.clone();
            let kind_shell = shell.clone();
            let submit_shell = shell.clone();
            let edit_shell = shell.clone();
            let template_shell = shell.clone();
            view::BoardHandlers {
                edit: std::rc::Rc::new(move |summary, _, app| {
                    let _ =
                        edit_shell.update(app, |shell, cx| shell.begin_edit_schedule(summary, cx));
                }),
                template: std::rc::Rc::new(move |template, _, app| {
                    let _ = template_shell
                        .update(app, |shell, cx| shell.apply_schedule_template(template, cx));
                }),
                select: std::rc::Rc::new(move |id, _, app| {
                    let _ = select_shell.update(app, |shell, cx| {
                        if let Some(panel) = shell.schedule_panel.as_mut() {
                            panel.selected = Some(id);
                        }
                        cx.notify();
                    });
                }),
                toggle_pause: std::rc::Rc::new(move |summary, _, app| {
                    let _ = pause_shell.update(app, |shell, cx| {
                        shell.dispatch_schedule_action(summary, ScheduleWriteAction::Pause, cx)
                    });
                }),
                trigger: std::rc::Rc::new(move |summary, _, app| {
                    let _ = trigger_shell.update(app, |shell, cx| {
                        shell.dispatch_schedule_action(summary, ScheduleWriteAction::Trigger, cx)
                    });
                }),
                delete: std::rc::Rc::new(move |summary, _, app| {
                    let _ = delete_shell.update(app, |shell, cx| {
                        shell.dispatch_schedule_action(summary, ScheduleWriteAction::Delete, cx)
                    });
                }),
                toggle_form: std::rc::Rc::new(move |window, app| {
                    let _ =
                        form_shell.update(app, |shell, cx| shell.toggle_schedule_form(window, cx));
                }),
                set_kind: std::rc::Rc::new(move |kind, _, app| {
                    let _ = kind_shell.update(app, |shell, cx| shell.set_schedule_kind(kind, cx));
                }),
                submit: std::rc::Rc::new(move |_, app| {
                    let _ = submit_shell.update(app, |shell, cx| shell.submit_schedule(cx));
                }),
            }
        };
        let board = view::render(
            &view::BoardState {
                rows: &rows,
                selected: selected.as_deref(),
                error: error.as_deref(),
                editing: editing.as_deref(),
                form: form_preview,
                caps,
            },
            &fields,
            &handlers,
            &crate::theme::theme_state::current(cx).palette(),
        );
        Some(
            Dialog::new("schedule-list-dialog")
                // #384 G1-A：此前缺省 open=false，Dialog 直接渲染成 0×0，
                // 工具坞与命令面板的入口点了也「没有面板」。
                .open(true)
                .on_dismiss(dismiss.clone())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .gap(sp(12.0))
                        .p(sp(20.0))
                        .child(self.i18n.msg(MsgKey::SchedulesTitle))
                        .child(div().min_h(px(SCHEDULE_HIT_TARGET_MIN_PX)).child(board))
                        .child(
                            Button::new("schedule-list-close", self.i18n.msg(MsgKey::CommonCancel))
                                .variant(ButtonVariant::Ghost)
                                .on_click(dismiss),
                        ),
                ),
        )
    }
}
