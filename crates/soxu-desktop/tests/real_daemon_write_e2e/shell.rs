//! 链路 3 的真实 GPUI 壳层消费者：挂载 `WorkbenchShell` 连接真实守护进程并完成交互。
//!
//! 进程边界：`std::env::set_var` 在 edition 2024 下是 `unsafe`，而工作区
//! `unsafe_code = "forbid"`；按仓库既有约定（`crates/soxu-drivers/tests/native.rs`），
//! 由父测试通过 `Command::env` 在独立子进程中设置测试环境变量，再以
//! `#[gpui::test]` 运行真实壳层。子进程不触碰真实用户目录，所有环境变量只作用于该子进程。

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use gpui::{
    AnyWindowHandle, AppContext, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    PlatformInput, TestAppContext, VisualTestContext, WindowHandle,
};
use soxu_desktop::daemon::{ConnectionState, DaemonEndpoint};
use soxu_desktop::shell::WorkbenchShell;
use soxu_desktop::ui::ToastLevel;
use soxu_desktop::ui::views::WorkbenchHost;
use soxu_protocol::{
    ApprovalResolutionKind, ClientHello, ClientKind, PROTOCOL_VERSION, RpcCommand, RpcRequest,
    RpcResponse, ServerHello,
};
use tokio_tungstenite::tungstenite::Message;

use super::support::{TEST_BUDGET, must_ok};

pub const UI_APPROVAL_APPROVE_ID: &str = "appr_g3a_ui_approve";
pub const UI_APPROVAL_REJECT_ID: &str = "appr_g3a_ui_reject";
pub const UI_APPROVAL_DUP_ID: &str = "appr_g3a_ui_dup";
pub const UI_ASK_ID: &str = "ask_g3a_ui_choice";
pub const UI_REJECT_GUIDANCE: &str = "改用只读命令";

fn leaked_selector(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}

fn selector(prefix: &str, id: &str) -> &'static str {
    leaked_selector(format!("{prefix}:{id}"))
}

fn pump_frame(cx: &mut TestAppContext, visual: &mut VisualTestContext) {
    visual.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(120));
    visual.run_until_parked();
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    visual.run_until_parked();
}

fn wait_for(
    cx: &mut TestAppContext,
    visual: &mut VisualTestContext,
    label: &str,
    mut predicate: impl FnMut(&mut TestAppContext, &mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + TEST_BUDGET;
    loop {
        pump_frame(cx, visual);
        if predicate(cx, visual) {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for shell condition: {label}");
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn pending_approvals(cx: &mut TestAppContext, window: WindowHandle<WorkbenchShell>) -> usize {
    match window.update(cx, |shell, _, _| {
        shell.daemon_status().counts.pending_approvals
    }) {
        Ok(count) => count,
        Err(_) => usize::MAX,
    }
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = match visual.debug_bounds(selector) {
        Some(bounds) => bounds,
        None => panic!("expected clickable selector rendered: {selector}"),
    };
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.run_until_parked();
}

/// 在同一次窗口更新内派发 mouse down + up：避免两次 `run_until_parked` 之间到货的
/// `ApprovalResolved` 事件先把卡片消解掉，从而稳定触发「重复审批」真实 RPC 冲突路径。
fn raw_click_without_pumping(
    visual: &mut VisualTestContext,
    any_window: AnyWindowHandle,
    selector: &'static str,
) {
    let bounds = match visual.debug_bounds(selector) {
        Some(bounds) => bounds,
        None => panic!("expected clickable selector rendered before raw click: {selector}"),
    };
    let position = bounds.center();
    let result = visual.update_window(any_window, |_, window, cx| {
        let down = PlatformInput::MouseDown(MouseDownEvent {
            position,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 1,
            first_mouse: false,
        });
        let up = PlatformInput::MouseUp(MouseUpEvent {
            position,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 1,
        });
        let _ = window.dispatch_event(down, cx);
        let _ = window.dispatch_event(up, cx);
    });
    if let Err(error) = result {
        panic!("raw click dispatch failed for {selector}: {error}");
    }
}

/// 通过独立真实 WebSocket 客户端以「另一终端」身份结案某审批（验证真实重复审批冲突前置）。
fn ws_resolve_once(endpoint: DaemonEndpoint, approval_id: &str) {
    let runtime = must_ok(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build(),
        "build raw ws runtime",
    );
    runtime.block_on(async {
        match tokio::time::timeout(TEST_BUDGET, async {
            let (mut socket, _) = must_ok(
                tokio_tungstenite::connect_async(endpoint.ws_url()).await,
                "raw ws connect",
            );
            let hello = must_ok(
                serde_json::to_string(&ClientHello {
                    client_kind: ClientKind::Desktop,
                    client_version: "g3a-raw".to_owned(),
                    protocol_version: PROTOCOL_VERSION,
                    after_seq: None,
                    device_id: None,
                }),
                "serialize raw client hello",
            );
            if let Err(error) = socket.send(Message::Text(hello.into())).await {
                panic!("raw ws send hello: {error}");
            }
            let mut got_hello = false;
            while !got_hello {
                match socket.next().await {
                    Some(Ok(Message::Text(raw))) => {
                        if serde_json::from_str::<ServerHello>(raw.as_str()).is_ok() {
                            got_hello = true;
                        } else if let Ok(response) =
                            serde_json::from_str::<RpcResponse>(raw.as_str())
                            && !response.ok
                        {
                            panic!("raw ws hello rejected: {response:?}");
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(error)) => panic!("raw ws read hello: {error}"),
                    None => panic!("raw ws closed before hello"),
                }
            }
            let request = RpcRequest {
                request_id: format!("raw-resolve-{approval_id}"),
                command: RpcCommand::ResolveApproval {
                    approval_id: approval_id.to_owned(),
                    resolution: ApprovalResolutionKind::ApproveOnce,
                    guidance_note: None,
                    resolved_by: "remote-terminal".to_owned(),
                },
            };
            let raw = must_ok(serde_json::to_string(&request), "serialize raw resolve");
            if let Err(error) = socket.send(Message::Text(raw.into())).await {
                panic!("raw ws send resolve: {error}");
            }
            loop {
                match socket.next().await {
                    Some(Ok(Message::Text(raw))) => {
                        if let Ok(response) = serde_json::from_str::<RpcResponse>(raw.as_str())
                            && response.request_id == request.request_id
                        {
                            if !response.ok {
                                panic!("raw ws remote terminal resolve rejected: {response:?}");
                            }
                            break;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(error)) => panic!("raw ws read resolve: {error}"),
                    None => panic!("raw ws closed before resolve response"),
                }
            }
        })
        .await
        {
            Ok(()) => {}
            Err(_) => panic!("raw ws helper terminal resolve exceeded TEST_BUDGET"),
        }
    });
}

/// 子进程内运行的真实 `#[gpui::test]`：环境变量由父测试通过 `Command::env` 注入。
pub fn run_child_workbench_scenario(cx: &mut TestAppContext) {
    // 真实连接层的后台线程会唤醒 GPUI 任务；显式允许测试调度器接收跨线程唤醒
    // （gpui 测试调度器提供的「混合确定性/真实 I/O」入口），否则会触发非确定性断言。
    cx.executor().allow_parking();
    cx.update(|cx| {
        soxu_ui::init(cx);
    });
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    let window = cx.open_window(
        gpui::size(gpui::px(1280.0), gpui::px(1400.0)),
        WorkbenchShell::new,
    );
    let any_window: AnyWindowHandle = *window;
    let visual = VisualTestContext::from_window(*window, cx).into_mut();

    wait_for(cx, visual, "shell Online with initial snapshot", |cx, _| {
        matches!(
            window.update(cx, |shell, _, _| {
                shell.daemon_status().state == ConnectionState::Online
            }),
            Ok(true)
        )
    });

    let approve_selector = selector("approval-once", UI_APPROVAL_APPROVE_ID);
    let reject_selector = selector("approval-reject", UI_APPROVAL_REJECT_ID);
    let guidance_selector = selector("approval-guidance", UI_APPROVAL_REJECT_ID);
    let confirm_reject_selector = selector("approval-confirm-reject", UI_APPROVAL_REJECT_ID);
    let dup_once_selector = selector("approval-once", UI_APPROVAL_DUP_ID);
    let audit_approve = selector("approval-audit", UI_APPROVAL_APPROVE_ID);
    let audit_reject = selector("approval-audit", UI_APPROVAL_REJECT_ID);
    let audit_dup = selector("approval-audit", UI_APPROVAL_DUP_ID);
    let ask_option = leaked_selector(format!("ask-option:{}:0", UI_ASK_ID));
    let ask_submit = selector("ask-submit", UI_ASK_ID);
    let ask_audit = selector("ask-audit", UI_ASK_ID);

    wait_for(
        cx,
        visual,
        "initial approval and ask cards rendered",
        |_, visual| {
            visual.debug_bounds(approve_selector).is_some()
                && visual.debug_bounds(reject_selector).is_some()
                && visual.debug_bounds(dup_once_selector).is_some()
                && visual.debug_bounds(ask_submit).is_some()
        },
    );
    assert_eq!(pending_approvals(cx, window), 3);

    // 1) 真实鼠标点击「允许一次」→ 服务端批准 → 壳层收敛为审计行。
    click(visual, approve_selector);
    wait_for(
        cx,
        visual,
        "approve-once converged to audit row",
        |cx, visual| {
            pending_approvals(cx, window) == 2
                && visual.debug_bounds(audit_approve).is_some()
                && visual.debug_bounds(approve_selector).is_none()
        },
    );

    // 2) 真实鼠标 + 键盘输入：拒绝并带指导语 → 服务端 RejectWithGuidance → 审计行。
    click(visual, reject_selector);
    wait_for(cx, visual, "guidance field opened", |_, visual| {
        visual.debug_bounds(guidance_selector).is_some()
    });
    click(visual, guidance_selector);
    visual.simulate_input(UI_REJECT_GUIDANCE);
    visual.run_until_parked();
    click(visual, confirm_reject_selector);
    wait_for(
        cx,
        visual,
        "reject-with-guidance converged to audit row",
        |cx, visual| {
            pending_approvals(cx, window) == 1
                && visual.debug_bounds(audit_reject).is_some()
                && visual.debug_bounds(reject_selector).is_none()
        },
    );

    // 3) 重复审批：另一终端先结案（真实 WS），壳层仍持卡片时点击 → 真实 Conflict 错误提示。
    wait_for(
        cx,
        visual,
        "dup approval card still pending",
        |_, visual| visual.debug_bounds(dup_once_selector).is_some(),
    );
    let endpoint = must_ok(DaemonEndpoint::from_env(), "read SOXU_DAEMON_ADDR");
    ws_resolve_once(endpoint, UI_APPROVAL_DUP_ID);
    raw_click_without_pumping(visual, any_window, dup_once_selector);
    wait_for(
        cx,
        visual,
        "duplicate approval conflict surfaced and card converged",
        |cx, visual| {
            if pending_approvals(cx, window) != 0
                || visual.debug_bounds(audit_dup).is_none()
                || visual.debug_bounds(dup_once_selector).is_some()
            {
                return false;
            }
            matches!(
                window.update(cx, |shell, _, _| {
                    shell.workbench_state().toasts.iter().any(|toast| {
                        toast.level == ToastLevel::Danger
                            && toast
                                .detail
                                .as_deref()
                                .is_some_and(|detail| detail.contains("remote-terminal"))
                    })
                }),
                Ok(true)
            )
        },
    );

    // 4) 结构化提问卡：真实鼠标选择 + 提交 → 服务端 UserInputSubmitted → 审计行。
    wait_for(cx, visual, "ask card still pending", |_, visual| {
        visual.debug_bounds(ask_option).is_some()
    });
    click(visual, ask_option);
    visual.run_until_parked();
    click(visual, ask_submit);
    wait_for(
        cx,
        visual,
        "ask card converged to audit row",
        |_, visual| {
            visual.debug_bounds(ask_audit).is_some() && visual.debug_bounds(ask_submit).is_none()
        },
    );

    // 最终：连接在线、游标已推进、待审批归零。
    // 注：桌面连接层的 `status.latest_seq` 只在握手/追平页响应时刷新，实时事件阶段
    // 由 `last_applied` 单调推进；因此这里断言 `last_applied` 存在且已消费事件，
    // 不把两个不同刷新节奏的字段强行相等。
    wait_for(cx, visual, "shell status converged", |cx, _| {
        matches!(
            window.update(cx, |shell, _, _| {
                let status = shell.daemon_status();
                status.state == ConnectionState::Online
                    && status.counts.pending_approvals == 0
                    && status.last_applied.is_some()
            }),
            Ok(true)
        )
    });
}
