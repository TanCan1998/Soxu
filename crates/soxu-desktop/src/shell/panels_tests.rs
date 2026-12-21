use super::*;
use crate::daemon::WorkerRequest;
use crate::right_panel::{DiffFile, DiffLoadState, RightPanelTab};
use crate::timeline::model::{TimelineRow, TimelineRowKind, TurnSnapshot};
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use soxu_protocol::{
    DaemonEvent, DaemonFeatureSet, EventEnvelope, GitPathChange, GitPathChangeKind,
    OpenPtyResponse, PtyCommandResult, PtyEvent, PtyOutputChunk, PtySessionId, PtySessionSnapshot,
    PtySessionState, PtySize,
};

fn init(cx: &mut TestAppContext, timeline: TimelineSnapshot) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(timeline));
    });
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual
        .debug_bounds(selector)
        .expect("真实布局中存在操作目标");
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.run_until_parked();
}

mod drawer_tests;
mod focus_tests;
mod font_tests;
mod g1a_shell_tests;
mod layout_tests;
mod overlay_order_tests;
mod schedule_entry_tests;
mod terminal_tests;
mod wave_e1_tests;
