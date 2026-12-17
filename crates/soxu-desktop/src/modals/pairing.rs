//! 手机端扫码配对弹窗（`pages/06-modals-onboarding-and-automation.md` §3.1）。
//!
//! 规范要点：
//! - 左半区高对比纯白底二维码矩阵 + 上方 `[局域网直连]` / `[加密中继通道]` 切换；
//! - 右半区 6 位一次性数字配对码（等宽 `24px`、`letter-spacing 0.16em`）+ 倒计时刷新环
//!   （`5 分钟`失效防泄露）+ 已配对设备在线列表与单台吊销；
//! - `#offer=` 一次性令牌与 6 位码是**两种互斥凭据**，产出只落到回调载荷
//!   [`PairingRequest`]，**绝不触网**（本阶段无网络 I/O）。
//!
//! 凭据枚举直接复用 `soxu-protocol` 的 [`PairingCredentialInput`]，保证客户端与
//! 移动端认领语义同源；传输模式复用 [`PairingTransportMode`]。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use crate::i18n::wave_f1_text as copy;
use soxu_protocol::{ClaimPairingRequest, PairingCredentialInput, PairingTransportMode};

/// 6 位一次性配对码长度。
pub const PAIRING_CODE_LEN: usize = 6;

/// 配对码有效期（`5 分钟`失效防泄露）。
pub const PAIRING_CODE_TTL_SECS: u64 = 300;

/// 桌面端局域网直连默认端口（`pages/06` §3.1 `192.168.x.x:7698`）。
pub const PAIRING_DEFAULT_PORT: u16 = 7698;

/// `#offer=` 一次性令牌在 URL 中的标记。
pub const OFFER_MARKER: &str = "#offer=";

/// 配对输入校验错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingError {
    /// 输入为空。
    Empty,
    /// `#offer=` 链接缺少有效令牌。
    MalformedOffer,
    /// 既不是有效 `#offer=` 链接，也不是 6 位数字码。
    InvalidCode,
    /// 上一笔认领仍在途。
    Busy,
}

impl PairingError {
    /// 面向用户的错误文案。
    pub const fn message(self) -> LocalizedStr {
        match self {
            Self::Empty => copy::modals::PAIRING_EMPTY,
            Self::MalformedOffer => copy::modals::PAIRING_MALFORMED,
            Self::InvalidCode => copy::modals::PAIRING_INVALID_CODE,
            Self::Busy => e2::PAIRING_CLAIM_PENDING,
        }
    }
}

/// 校验通过的配对输入。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairingInput {
    /// `#offer=` 一次性令牌。
    OfferToken(String),
    /// 6 位数字配对码。
    SixDigitCode(String),
}

impl PairingInput {
    /// 转为协议层凭据（认领请求载荷）。
    pub fn credential(&self) -> PairingCredentialInput {
        match self {
            Self::OfferToken(token) => PairingCredentialInput::OfferToken(token.clone()),
            Self::SixDigitCode(code) => PairingCredentialInput::SixDigitCode(code.clone()),
        }
    }
}

/// 该输入是否为 6 位一次性配对码（`#offer=` 令牌优先判定）。
pub fn parse_pairing_input(raw: &str) -> Result<PairingInput, PairingError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PairingError::Empty);
    }
    if let Some(position) = trimmed.find(OFFER_MARKER) {
        let token = &trimmed[position + OFFER_MARKER.len()..];
        return match sanitize_offer_token(token) {
            Some(token) => Ok(PairingInput::OfferToken(token)),
            None => Err(PairingError::MalformedOffer),
        };
    }
    match sanitize_code(trimmed) {
        Some(code) => Ok(PairingInput::SixDigitCode(code)),
        None => Err(PairingError::InvalidCode),
    }
}

/// 一次性令牌字符集收敛（`[A-Za-z0-9_-]`，长度 4..=128）。
fn sanitize_offer_token(raw: &str) -> Option<String> {
    let token = raw.trim();
    let valid = (4..=128).contains(&token.len())
        && token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'));
    valid.then(|| token.to_string())
}

/// 6 位数字码收敛：允许用户名心中/粘贴常见的空格与连字符分隔。
fn sanitize_code(raw: &str) -> Option<String> {
    if !raw
        .chars()
        .all(|ch| ch.is_ascii_digit() || matches!(ch, ' ' | '-' | '\t'))
    {
        return None;
    }
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    (digits.len() == PAIRING_CODE_LEN).then_some(digits)
}

/// 本机设备名：优先环境变量，其次通用占位（不读文件系统、不触网）。
fn local_device_name() -> String {
    ["COMPUTERNAME", "HOSTNAME"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Soxu Desktop".to_owned())
}

/// 扫码链接的词法解析结果（只做字符串解析，不发起任何请求）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferLink {
    /// 主机（IP 或域名）。
    pub host: String,
    /// 端口（缺省取 [`PAIRING_DEFAULT_PORT`]）。
    pub port: u16,
    /// 一次性令牌。
    pub token: String,
}

/// 解析 `http://<ip>:7698/#offer=<token>` 形式的扫码链接。
///
/// 失败返回 `None`：本阶段不猜测用户意图，也不回落到网络探测。
pub fn parse_offer_link(raw: &str) -> Option<OfferLink> {
    let trimmed = raw.trim();
    let marker = trimmed.find(OFFER_MARKER)?;
    let token = sanitize_offer_token(&trimmed[marker + OFFER_MARKER.len()..])?;
    let before = &trimmed[..marker];
    let authority = before
        .split_once("://")
        .map_or(before, |(_, rest)| rest)
        .trim_end_matches('/');
    if authority.is_empty() {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse::<u16>().ok()?),
        None => (authority.to_string(), PAIRING_DEFAULT_PORT),
    };
    if host.is_empty() {
        return None;
    }
    Some(OfferLink { host, port, token })
}

/// 一次性配对码快照 + 倒计时环。
///
/// 倒计时以「已流逝秒数」为输入，避免在视图模型里引入时钟依赖
/// （真实计时由 M6 的定时器驱动并重新渲染）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingCodeView {
    /// 6 位数字码。
    pub six_digit_code: String,
    /// 扫码链接（含 `#offer=`）。
    pub offer_url: String,
    /// 有效期总长（秒）。
    pub ttl_seconds: u64,
}

impl PairingCodeView {
    /// 新建快照；超长码按 6 位截断，空码返回 `None`。
    pub fn new(
        six_digit_code: &str,
        offer_url: impl Into<String>,
        ttl_seconds: u64,
    ) -> Option<Self> {
        let digits: String = six_digit_code
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        if digits.len() != PAIRING_CODE_LEN {
            return None;
        }
        Some(Self {
            six_digit_code: digits,
            offer_url: offer_url.into(),
            ttl_seconds,
        })
    }

    /// 剩余有效秒数（已流逝超出有效期时为 `0`）。
    pub fn remaining_secs(&self, elapsed_secs: u64) -> u64 {
        self.ttl_seconds.saturating_sub(elapsed_secs)
    }

    /// 是否已失效。
    pub fn is_expired(&self, elapsed_secs: u64) -> bool {
        elapsed_secs >= self.ttl_seconds
    }

    /// 倒计时环进度（`1.0` 满环 → `0.0` 空环）。
    pub fn ring_progress(&self, elapsed_secs: u64) -> f32 {
        if self.ttl_seconds == 0 {
            return 0.0;
        }
        let remaining = self.remaining_secs(elapsed_secs) as f32;
        (remaining / self.ttl_seconds as f32).clamp(0.0, 1.0)
    }

    /// 码位展示文案（等宽 + `letter-spacing 0.16em` 由渲染层负责间距）。
    pub fn spaced_code(&self) -> String {
        self.six_digit_code
            .chars()
            .map(String::from)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// 已配对设备行（在线管理 + 单台吊销）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedDevice {
    /// 设备标识。
    pub device_id: String,
    /// 设备名。
    pub device_name: String,
    /// 平台描述（如 `iOS 19`）。
    pub platform: String,
    /// 是否在线。
    pub online: bool,
}

impl PairedDevice {
    /// 在线状态文案。
    pub const fn status_label(&self) -> LocalizedStr {
        if self.online {
            copy::modals::PAIRING_ONLINE
        } else {
            copy::modals::PAIRING_OFFLINE
        }
    }
}

/// 认领回调载荷（不触网：由上层决定何时发出）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingRequest {
    /// 凭据（一次性令牌或 6 位码）。
    pub credential: PairingInput,
    /// 当前选定传输模式。
    pub transport: PairingTransportMode,
}

impl PairingRequest {
    /// 协议层凭据视图。
    pub fn protocol_credential(&self) -> PairingCredentialInput {
        self.credential.credential()
    }
}

/// 配对弹窗状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingModal {
    /// 传输模式（局域网直连 / 加密中继）。
    pub mode: PairingTransportMode,
    /// 手动输入框内容（`#offer=` 链接或 6 位码）。
    pub input: String,
    /// 最近一次校验错误。
    pub error: Option<PairingError>,
    /// 当前配对码快照（含倒计时）。
    pub code: Option<PairingCodeView>,
    /// 已配对设备列表。
    pub devices: Vec<PairedDevice>,
    /// 局域网是否存在可达的非回环地址（`false` 时高亮提示切中继）。
    pub lan_available: bool,
    /// 手输认领是否在途（在途时禁止重复提交）。
    pub claim_pending: bool,
    /// 最近一次认领的传输层失败原因（用户可见）。
    pub claim_error: Option<String>,
    /// `claim_error` 的显式 UI 结构化来源；外部文本为 `None`。
    claim_error_source: Option<crate::i18n::LocalizedSource>,
    /// 认领成功后登记的设备名（成功回执，不伪造设备列表）。
    pub claimed_device: Option<String>,
}

impl Default for PairingModal {
    fn default() -> Self {
        Self {
            mode: PairingTransportMode::default(),
            input: String::new(),
            error: None,
            code: None,
            devices: Vec::new(),
            lan_available: true,
            claim_pending: false,
            claim_error: None,
            claim_error_source: None,
            claimed_device: None,
        }
    }
}

impl PairingModal {
    /// 空态配对弹窗。
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换传输模式并清空旧错误（切换是用户纠错动作的一半）。
    pub fn set_mode(&mut self, mode: PairingTransportMode) {
        self.mode = mode;
        self.error = None;
        self.claim_error = None;
        self.claim_error_source = None;
        self.claimed_device = None;
    }

    /// 覆写输入框内容，并清空旧错误。
    pub fn set_input(&mut self, input: impl Into<String>) {
        self.input = input.into();
        self.error = None;
    }

    /// 模式切换提示：局域网不可达时明确引导用户改走中继。
    pub fn mode_hint(&self) -> Option<LocalizedStr> {
        (!self.lan_available && self.mode == PairingTransportMode::LanDirect)
            .then_some(copy::modals::PAIRING_LAN_UNREACHABLE)
    }

    /// 模式文案。
    pub const fn mode_label(&self) -> LocalizedStr {
        match self.mode {
            PairingTransportMode::LanDirect => copy::modals::TRANSPORT_LAN,
            PairingTransportMode::EncryptedRelay => copy::modals::TRANSPORT_RELAY,
        }
    }

    /// 提交当前输入：成功返回回调载荷，失败记录错误。
    pub fn submit(&mut self) -> Result<PairingRequest, PairingError> {
        match parse_pairing_input(&self.input) {
            Ok(credential) => {
                self.error = None;
                Ok(PairingRequest {
                    credential,
                    transport: self.mode,
                })
            }
            Err(error) => {
                self.error = Some(error);
                Err(error)
            }
        }
    }

    /// 提交手输凭据并构造协议认领载荷；在途、空输入或非法凭据一律拒绝。
    ///
    /// 成功时立即进入在途态，避免重复提交同一凭据（服务端会拒绝二次认领）。
    pub fn claim_request(&mut self) -> Result<ClaimPairingRequest, PairingError> {
        if self.claim_pending {
            return Err(PairingError::Busy);
        }
        match parse_pairing_input(&self.input) {
            Ok(credential) => {
                self.error = None;
                self.claim_error = None;
                self.claim_error_source = None;
                self.claimed_device = None;
                self.claim_pending = true;
                Ok(ClaimPairingRequest {
                    device_name: local_device_name(),
                    platform: std::env::consts::OS.to_owned(),
                    credential: credential.credential(),
                })
            }
            Err(error) => {
                self.error = Some(error);
                Err(error)
            }
        }
    }

    /// 认领回包（原始外部文本）：成功登记设备名并清空输入，失败保留输入供用户修正。
    pub fn claim_settled(&mut self, outcome: Result<String, String>) {
        self.claim_settled_with_source(outcome, None);
    }

    /// 认领回包（可携带 UI 结构化来源）：外部原因原样保留，UI 组合文案随语言重渲染。
    pub fn claim_settled_with_source(
        &mut self,
        outcome: Result<String, String>,
        error_source: Option<crate::i18n::LocalizedSource>,
    ) {
        self.claim_pending = false;
        match outcome {
            Ok(device_name) => {
                self.claimed_device = Some(device_name);
                self.claim_error = None;
                self.claim_error_source = None;
                self.error = None;
                self.input.clear();
            }
            Err(message) => {
                self.claim_error = Some(message);
                self.claim_error_source = error_source;
                self.claimed_device = None;
            }
        }
    }

    /// 语言切换后仅重渲染带显式 UI 来源的认领失败原因；外部文本逐字保留。
    pub fn relocalize(&mut self) {
        if let (Some(source), Some(error)) = (&self.claim_error_source, &mut self.claim_error) {
            *error = source.render();
        }
    }

    /// 报错文案优先取协议/传输层原因，其次取输入校验原因；在途时给出稳定提示。
    pub fn claim_message(&self) -> Option<String> {
        if self.claim_pending {
            return Some(e2::PAIRING_CLAIM_PENDING.text().to_owned());
        }
        if let Some(error) = &self.claim_error {
            return Some(error.clone());
        }
        self.error
            .map(|error| PairingError::message(error).text().to_owned())
    }

    /// 刷新配对码（空码或非 6 位数字视为失效，返回 `false`）。
    pub fn refresh_code(&mut self, six_digit_code: &str, offer_url: &str) -> bool {
        self.code = PairingCodeView::new(six_digit_code, offer_url, PAIRING_CODE_TTL_SECS);
        self.code.is_some()
    }

    /// 吊销某台已配对设备；未知设备返回 `false`。
    pub fn revoke_device(&mut self, device_id: &str) -> bool {
        let before = self.devices.len();
        self.devices.retain(|device| device.device_id != device_id);
        self.devices.len() != before
    }

    /// 在线设备数（状态栏「N 台设备在线」来源）。
    pub fn online_device_count(&self) -> usize {
        self.devices.iter().filter(|device| device.online).count()
    }
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod tests;
