//! 周期健康探测复用原有诊断请求及连接代次守卫，不增加独立时钟。

use super::*;
use crate::shell::overlays::data::InspectorData;

fn probe_due(
    connected: bool,
    active: bool,
    data: &InspectorData,
    now: Instant,
    interval_sec: u64,
) -> bool {
    connected
        && active
        && !data.diagnostics.is_loading()
        && data.last_diagnostics_completed.is_some_and(|completed| {
            now.saturating_duration_since(completed) >= Duration::from_secs(interval_sec)
        })
}

impl WorkbenchShell {
    /// 仅在窗口激活、当前连接协商诊断能力且上一轮已结算时才投递。
    pub(super) fn tick_periodic_probe(&mut self, active: bool, cx: &mut Context<Self>) {
        if !self.periodic_probe_enabled
            || !active
            || !self.environment_diagnostics_available()
            || self.connection.is_none()
        {
            return;
        }
        let interval = u64::from(self.preferences.current().probe_interval_sec);
        let now = cx.background_executor().now();
        let generation = self.overlay_host.update(cx, |host, cx| {
            let data = host.inspector_mut();
            if !probe_due(true, active, data, now, interval) {
                return None;
            }
            data.rescan_diagnostics();
            cx.notify();
            Some(data.connection_generation)
        });
        if let Some(generation) = generation {
            self.send_request_with_context(
                PendingRequestKind::EnvironmentDiagnostics,
                RpcCommand::GetEnvironmentDiagnostics,
                Some(RequestContext::EnvironmentDiagnostics {
                    generation,
                    periodic: true,
                }),
                cx,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Load;

    #[test]
    fn due_only_when_active_online_and_settled() {
        let completed = Instant::now();
        let mut data = InspectorData {
            diagnostics: Load::Ready(soxu_protocol::EnvironmentDiagnostics::default()),
            last_diagnostics_completed: Some(completed),
            ..Default::default()
        };
        let before = completed + Duration::from_secs(14);
        let due = completed + Duration::from_secs(15);
        assert!(!probe_due(true, true, &data, before, 15));
        assert!(!probe_due(true, false, &data, due, 15));
        assert!(!probe_due(false, true, &data, due, 15));
        assert!(probe_due(true, true, &data, due, 15));
        assert!(!probe_due(true, true, &data, due, 30));
        data.rescan_diagnostics();
        assert!(!probe_due(true, true, &data, due, 15));
    }
}
