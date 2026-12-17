//! 配对弹窗纯逻辑回归（从 `pairing.rs` 拆出，守住单文件体量红线）。

use super::*;

/// 扫码链接：解析主机、端口与令牌。
#[test]
fn parses_offer_link_lexically() {
    let link = parse_offer_link("http://192.168.1.20:7698/#offer=abc123XY")
        .expect("标准扫码链接应解析成功");
    assert_eq!(link.host, "192.168.1.20");
    assert_eq!(link.port, PAIRING_DEFAULT_PORT);
    assert_eq!(link.token, "abc123XY");

    // 缺省端口回落默认端口。
    let no_port = parse_offer_link("http://soxu.lan/#offer=token-1").expect("无端口也应解析");
    assert_eq!(no_port.port, PAIRING_DEFAULT_PORT);
    assert_eq!(no_port.host, "soxu.lan");

    assert!(parse_offer_link("http://192.168.1.20:7698/").is_none());
    assert!(parse_offer_link("http://:7698/#offer=abcd").is_none());
    assert!(parse_offer_link("http://192.168.1.20:abc/#offer=abcd").is_none());
}

/// 输入校验矩阵：令牌、6 位码（含分隔符）、非法输入。
#[test]
fn validates_pairing_input() {
    assert_eq!(parse_pairing_input("   "), Err(PairingError::Empty));
    assert_eq!(
        parse_pairing_input("#offer="),
        Err(PairingError::MalformedOffer)
    );
    assert_eq!(
        parse_pairing_input("#offer=ab"),
        Err(PairingError::MalformedOffer),
        "令牌过短应判定为缺失而非无效码"
    );

    assert_eq!(
        parse_pairing_input("http://192.168.1.20:7698/#offer=abc123XY"),
        Ok(PairingInput::OfferToken("abc123XY".to_string()))
    );

    assert_eq!(
        parse_pairing_input("123456"),
        Ok(PairingInput::SixDigitCode("123456".to_string()))
    );
    assert_eq!(
        parse_pairing_input(" 123 456 "),
        Ok(PairingInput::SixDigitCode("123456".to_string())),
        "允许粘贴带分隔空格的码"
    );
    assert_eq!(
        parse_pairing_input("123-456"),
        Ok(PairingInput::SixDigitCode("123456".to_string()))
    );

    for invalid in ["12345", "1234567", "abcdef", "12a456", "1234567890"] {
        assert_eq!(
            parse_pairing_input(invalid),
            Err(PairingError::InvalidCode),
            "{invalid} 应判定为非法配对码"
        );
    }
}

/// 提交成功/失败的状态迁移与回调载荷（不触网）。
#[test]
fn submit_returns_callback_payload_only() {
    let mut modal = PairingModal::new();
    assert_eq!(modal.mode, PairingTransportMode::LanDirect);
    modal.set_input("123");
    let error = modal.submit().expect_err("非法输入应失败");
    assert_eq!(error, PairingError::InvalidCode);
    assert_eq!(modal.error, Some(PairingError::InvalidCode));
    assert_eq!(error.message(), "配对码应为 6 位数字");

    // 继续编辑即清空旧错误。
    modal.set_input("123456");
    assert!(modal.error.is_none());
    let request = modal.submit().expect("合法码应产出回调");
    assert_eq!(
        request.protocol_credential(),
        PairingCredentialInput::SixDigitCode("123456".to_string())
    );

    modal.set_mode(PairingTransportMode::EncryptedRelay);
    assert_eq!(modal.mode_label(), "加密中继通道");
    let relayed = modal.submit().expect("切换模式后仍可提交");
    assert_eq!(relayed.transport, PairingTransportMode::EncryptedRelay);
}

/// 倒计时环：剩余秒数递减、过期为 0、进度落在 0..=1。
#[test]
fn countdown_ring_and_expiry() {
    let code = PairingCodeView::new(
        "654321",
        "http://192.168.1.20:7698/#offer=x1",
        PAIRING_CODE_TTL_SECS,
    )
    .expect("6 位码应构建成功");
    assert_eq!(code.ttl_seconds, 300);
    assert_eq!(code.remaining_secs(0), 300);
    assert_eq!(code.remaining_secs(299), 1);
    assert_eq!(code.remaining_secs(300), 0);
    assert!(code.is_expired(300));
    assert!(!code.is_expired(299));
    assert_eq!(code.ring_progress(0), 1.0);
    assert_eq!(code.ring_progress(300), 0.0);
    let mid = code.ring_progress(150);
    assert!((mid - 0.5).abs() < 1e-6);
    assert_eq!(code.spaced_code(), "6 5 4 3 2 1");

    // 非 6 位数字码无法构建快照。
    assert!(PairingCodeView::new("12345", "u", 300).is_none());
    assert!(PairingCodeView::new("abcdef", "u", 300).is_none());
}

/// 局域网不可达时提示切中继；切换到中继后提示消失。
#[test]
fn hints_relay_when_lan_unavailable() {
    let mut modal = PairingModal::new();
    modal.lan_available = false;
    assert_eq!(
        modal.mode_hint().map(|hint| hint.text()),
        Some("未找到可达的局域网地址，请切换到加密中继通道")
    );
    modal.set_mode(PairingTransportMode::EncryptedRelay);
    assert!(modal.mode_hint().is_none());
}

/// 设备列表：在线计数与单台吊销。
#[test]
fn device_list_revoke() {
    let mut modal = PairingModal::new();
    modal.devices = vec![
        PairedDevice {
            device_id: "dev-1".to_string(),
            device_name: "Pixel".to_string(),
            platform: "Android 16".to_string(),
            online: true,
        },
        PairedDevice {
            device_id: "dev-2".to_string(),
            device_name: "iPad".to_string(),
            platform: "iPadOS 20".to_string(),
            online: false,
        },
    ];
    assert_eq!(modal.online_device_count(), 1);
    assert_eq!(modal.devices[0].status_label(), "在线");
    assert_eq!(modal.devices[1].status_label(), "离线");

    assert!(modal.revoke_device("dev-1"));
    assert_eq!(modal.devices.len(), 1);
    assert!(!modal.revoke_device("dev-1"), "重复吊销应返回 false");
}

/// 刷新配对码：有效码写入快照，非法码清空。
#[test]
fn refresh_code_writes_snapshot() {
    let mut modal = PairingModal::new();
    assert!(modal.refresh_code("112233", "http://192.168.1.20:7698/#offer=z9"));
    assert_eq!(
        modal.code.as_ref().map(|code| code.six_digit_code.as_str()),
        Some("112233")
    );
    assert!(!modal.refresh_code("1122", "http://192.168.1.20:7698/#offer=z9"));
    assert!(modal.code.is_none());
}

/// 手输认领：合法凭据才进入在途、在途拒绝二次提交、结局决定输入保留与否。
#[test]
fn claim_gates_and_settles() {
    let mut modal = PairingModal::new();
    assert_eq!(
        modal.claim_request().expect_err("空输入不得发请求"),
        PairingError::Empty
    );
    modal.set_input("123456");
    let request = modal.claim_request().expect("合法码应构造认领请求");
    assert_eq!(
        request.credential,
        PairingCredentialInput::SixDigitCode("123456".to_owned())
    );
    assert_eq!(request.platform, std::env::consts::OS);
    assert!(modal.claim_pending, "发出后必须处于在途态");
    assert_eq!(
        modal.claim_request().expect_err("在途必须拒绝"),
        PairingError::Busy
    );
    assert_eq!(modal.claim_message(), Some("正在认领配对…".to_owned()));

    // 失败：保留输入，允许用户直接重试。
    modal.claim_settled(Err("守护进程拒绝认领".to_owned()));
    assert!(!modal.claim_pending);
    assert_eq!(modal.input, "123456");
    assert_eq!(modal.claim_message(), Some("守护进程拒绝认领".to_owned()));

    // 成功：登记设备并清空输入，避免同一凭据复用。
    assert!(modal.claim_request().is_ok());
    modal.claim_settled(Ok("dev-7".to_owned()));
    assert_eq!(modal.claimed_device.as_deref(), Some("dev-7"));
    assert!(modal.input.is_empty());
    assert!(modal.claim_message().is_none());

    // 切换传输模式清空旧回执与错误，避免两种模式的凭据混淆。
    modal.set_mode(PairingTransportMode::EncryptedRelay);
    assert!(modal.claimed_device.is_none());
    assert!(modal.claim_error.is_none());
}
