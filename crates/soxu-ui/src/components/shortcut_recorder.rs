//! 快捷键录制器：展示态与录制态分离。

use super::common::*;

/// 快捷键录制器：展示态与录制态分离，录制中吞掉按键交给宿主。
/// 录制按钮高度。
const RECORDER_HEIGHT_PX: f32 = 28.0;

#[derive(gpui::IntoElement)]
pub struct ShortcutRecorder {
    id: ElementId,
    keys: SharedString,
    recording: bool,
    start: Option<ClickHandler>,
    capture: Option<RecordHandler>,
}

impl ShortcutRecorder {
    /// 创建快捷键录制器并展示已有按键组合。
    pub fn new(id: impl Into<ElementId>, keys: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            keys: keys.into(),
            recording: false,
            start: None,
            capture: None,
        }
    }

    /// 点击或按 Enter / Space 时开始录制；录制态由宿主维护。
    pub fn on_start(mut self, start: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.start = Some(Rc::new(start));
        self
    }

    /// 把录制到的按键交给宿主。Escape 用 `None` 表示取消。
    pub fn on_record(
        mut self,
        record: impl Fn(Option<gpui::Keystroke>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.capture = Some(Rc::new(record));
        self
    }

    /// 按宿主状态启用录制。
    pub fn recording(mut self, recording: bool) -> Self {
        self.recording = recording;
        self
    }
}

impl RenderOnce for ShortcutRecorder {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let state = control_state(&self.id, window, cx);
        let focus = state.read(cx).focus.clone();
        let capture = self.capture;
        let selector = self.id.to_string();
        let recording = self.recording;
        let labels = crate::labels::current(cx);
        let button = div()
            .debug_selector(move || selector)
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(96.0))
            .h(px(RECORDER_HEIGHT_PX))
            .px(px(8.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(if self.recording {
                palette.border_focus_ring
            } else {
                palette.border_subtle
            })
            .bg(palette.surface_inset)
            .track_focus(&focus)
            .a11y_button(if recording {
                labels.shortcut_recording.clone()
            } else {
                self.keys.clone()
            })
            .child(
                div()
                    .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                    .text_color(if self.recording {
                        palette.semantic_accent
                    } else {
                        palette.text_secondary
                    })
                    .child(if recording {
                        labels.shortcut_press_new.clone()
                    } else {
                        self.keys
                    }),
            );
        let button = pressable(button, &state, palette.border_focus_ring, false);
        if recording {
            button.on_key_down(move |event, window, cx| {
                if !event.is_held
                    && let Some(record) = &capture
                {
                    let key = (event.keystroke.key != "escape").then(|| event.keystroke.clone());
                    record(key, window, cx);
                }
                cx.stop_propagation();
            })
        } else if let Some(start) = self.start {
            button.on_activate(move |window, cx| start(window, cx))
        } else {
            button
        }
    }
}
