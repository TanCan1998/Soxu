//! 单个 PTY 会话：输出泵、分片序号、尺寸调整与幂等关闭。
//!
//! 输出泵跑在独立系统线程上（PTY 主端读是阻塞 IO），事件出口同步下发；
//! 序号只在泵线程与关闭路径之间通过原子量协调，保证从 0 起严格递增、无跳号。
//!
//! 生命周期契约（阶段 2）：会话构造与输出泵启动被拆成两步，宿主必须先登记表项
//! 再启动泵，否则极短的会话可能在表项插入之前就进入终态；进入终态（`Exited` /
//! `Closed` / `Failed`）时通过 [`TerminalHook`] 通知宿主释放容量并摘表，
//! 容量许可由 [`CapacityLease`] 持有，终态即归还，不再依赖轮询计数。
//!
//! 宿主侧终端查询（#323）：ConPTY 把光标位置报告（`ESC[6n`）交给**宿主终端**回答，
//! 宿主沉默时 conhost 的输出引擎会停在等位置回报的状态，子进程的横幅、提示符与
//! 回显一个字节都排不出来——客户端只能看到这个查询本身的 4 字节。daemon 是唯一
//! 始终在场的宿主，因此应答由输出泵就地完成（见 [`CursorTracker`]）；泵仍然逐字节
//! 转发原始输出，绝不为应答改写或吞掉任何分片。

use crate::pty::PTY_CLOSE_GRACE;
use crate::pty::{PtyChild, PtyControl, PtyEventSink};
use chrono::Utc;
use soxu_protocol::{
    ActionableError, ErrorCode, PtyCloseReason, PtyEvent, PtyExitStatus, PtyInputData,
    PtyOutputChunk, PtyOutputData, PtySessionId, PtySessionSnapshot, PtySessionState, PtySize,
};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::OwnedSemaphorePermit;

/// 退出状态轮询间隔。
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(10);
/// CSI 参数字节累积上限：异常流不得让跟踪器无界增长。
const CSI_PARAMS_MAX_LEN: usize = 16;
/// 制表位宽度（应答位置只需要一个稳定近似）。
const TAB_WIDTH: u32 = 8;
/// 关停等待输出泵时的轮询粒度。
const PUMP_JOIN_POLL_INTERVAL: Duration = Duration::from_millis(5);

/// 会话进入终态时的回调（会话保证只触发一次）。
///
/// 宿主用它在锁外摘除表项、登记墓碑并释放容量许可；回调必须不阻塞在会话自身的
/// 互斥量上，也不得重新进入 `PtySession` 的状态锁。
pub type TerminalHook = Arc<dyn Fn(&PtySession) + Send + Sync>;

/// 容量租约：会话持有一个宿主容量许可，进入终态时立即归还。
///
/// `release` 幂等：重复调用、或回调已归还后再显式归还，都不会让许可被归还两次。
pub struct CapacityLease {
    permit: Mutex<Option<OwnedSemaphorePermit>>,
}

impl CapacityLease {
    /// 用已预留的许可构造租约。
    #[must_use]
    pub fn new(permit: OwnedSemaphorePermit) -> Self {
        Self {
            permit: Mutex::new(Some(permit)),
        }
    }

    /// 不占用任何容量的租约（仅供不经宿主直接构造会话的调用方）。
    #[must_use]
    pub fn unattached() -> Self {
        Self {
            permit: Mutex::new(None),
        }
    }

    /// 立即归还许可；重复调用无副作用。
    pub fn release(&self) {
        let permit = lock(&self.permit).take();
        drop(permit);
    }
}

impl std::fmt::Debug for CapacityLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapacityLease")
            .field("held", &lock(&self.permit).is_some())
            .finish()
    }
}

/// 待启动的输出泵：在会话表项登记完成后才会真正开始读取主端字节。
pub struct PtyPump {
    reader: Box<dyn Read + Send>,
}

impl std::fmt::Debug for PtyPump {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PtyPump").finish_non_exhaustive()
    }
}

/// 一个受控 PTY 会话。
pub struct PtySession {
    id: PtySessionId,
    snapshot: Mutex<PtySessionSnapshot>,
    control: Arc<dyn PtyControl>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    sink: Arc<dyn PtyEventSink>,
    sequence: AtomicU64,
    closed: AtomicBool,
    exit_emitted: AtomicBool,
    retired: AtomicBool,
    stream_lock: Mutex<()>,
    last_activity: Mutex<Instant>,
    on_terminal: TerminalHook,
    lease: CapacityLease,
    pump: Mutex<Option<JoinHandle<()>>>,
    pump_finished: AtomicBool,
}

impl std::fmt::Debug for PtySession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PtySession")
            .field("id", &self.id.as_str())
            .field("sequence", &self.sequence.load(Ordering::Relaxed))
            .field("closed", &self.closed.load(Ordering::Relaxed))
            .field("pump_finished", &self.pump_finished.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl PtySession {
    /// 构造会话但**不启动**输出泵。
    ///
    /// 宿主必须在拿到会话后先登记表项，再调用 [`PtySession::start_pump`]，这样
    /// 极短的会话（派生后立即 EOF）也一定能在表项插入之后才进入终态。
    pub fn prepare(
        id: PtySessionId,
        workspace_id: String,
        size: PtySize,
        child: PtyChild,
        sink: Arc<dyn PtyEventSink>,
        on_terminal: TerminalHook,
        lease: CapacityLease,
    ) -> (Arc<Self>, PtyPump) {
        let PtyChild {
            reader,
            writer,
            control,
        } = child;
        let now = Utc::now();
        let snapshot = PtySessionSnapshot {
            pty_id: id.clone(),
            workspace_id,
            size,
            state: PtySessionState::Running,
            exit: None,
            created_at: now,
            updated_at: now,
        };
        let session = Arc::new(Self {
            id,
            snapshot: Mutex::new(snapshot),
            control,
            writer: Mutex::new(Some(writer)),
            sink,
            sequence: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            exit_emitted: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            stream_lock: Mutex::new(()),
            last_activity: Mutex::new(Instant::now()),
            on_terminal,
            lease,
            pump: Mutex::new(None),
            pump_finished: AtomicBool::new(false),
        });
        (session, PtyPump { reader })
    }

    /// 启动会话并拉起输出泵（不经宿主表登记的便捷入口）。
    pub fn start(
        id: PtySessionId,
        workspace_id: String,
        size: PtySize,
        child: PtyChild,
        sink: Arc<dyn PtyEventSink>,
    ) -> Arc<Self> {
        let (session, pump) = Self::prepare(
            id,
            workspace_id,
            size,
            child,
            sink,
            Arc::new(|_| {}),
            CapacityLease::unattached(),
        );
        session.start_pump(pump);
        session
    }

    /// 拉起输出泵线程；线程创建失败时立即把会话判定为 `Failed`。
    pub fn start_pump(self: &Arc<Self>, pump: PtyPump) {
        let session = Arc::clone(self);
        match std::thread::Builder::new()
            .name(format!("soxu-pty-{}", session.id.as_str()))
            .spawn(move || {
                run_pump(Arc::clone(&session), pump.reader);
                session.finish_pump();
            }) {
            Ok(handle) => *lock(&self.pump) = Some(handle),
            Err(err) => {
                tracing::error!(kind = ?err.kind(), "终端输出泵线程创建失败");
                self.finish_pump();
                self.fail();
            }
        }
    }

    /// 会话标识。
    #[must_use]
    pub fn id(&self) -> &PtySessionId {
        &self.id
    }

    /// 当前快照。
    #[must_use]
    pub fn snapshot(&self) -> PtySessionSnapshot {
        lock(&self.snapshot).clone()
    }

    /// 是否已关闭。
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// 是否已进入终态（供宿主判定表项是否需要摘除）。
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        crate::pty::is_terminal_state(lock(&self.snapshot).state)
    }

    /// 终态回调是否已执行过（宿主据此判定输出泵句柄是否可能晚到）。
    #[must_use]
    pub fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
    }

    /// 取出输出泵线程句柄（唯一所有权：取走后本会话不再持有它）。
    ///
    /// 终态通常由输出泵线程自己触发，所以这里只做非阻塞移交，调用方必须到别的线程
    /// `join`；在泵线程里 `join` 自己会自锁。
    #[must_use]
    pub fn take_pump_handle(&self) -> Option<JoinHandle<()>> {
        lock(&self.pump).take()
    }

    /// 是否已超过空闲阈值（仅运行中会话可回收）。
    #[must_use]
    pub fn is_idle(&self, now: Instant, timeout: Duration) -> bool {
        if self.is_closed() {
            return false;
        }
        if lock(&self.snapshot).state != PtySessionState::Running {
            return false;
        }
        now.duration_since(*lock(&self.last_activity)) >= timeout
    }

    /// 写入输入；会话已关闭时拒绝。
    pub fn write(&self, data: &PtyInputData) -> Result<u32, ActionableError> {
        if self.is_closed() {
            return Err(closed_session());
        }
        {
            let mut guard = lock(&self.writer);
            let Some(writer) = guard.as_mut() else {
                return Err(closed_session());
            };
            writer
                .write_all(data.as_str().as_bytes())
                .and_then(|()| writer.flush())
                .map_err(|err| {
                    ActionableError::new(
                        ErrorCode::Conflict,
                        "终端输入写入失败",
                        "本次输入未送达；会话仍然存在",
                        "请重试或重新打开终端会话",
                    )
                    .with_diagnostic(format!("write={:?}", err.kind()))
                })?;
        }
        self.touch();
        Ok(u32::try_from(data.as_str().len()).unwrap_or(0))
    }

    /// 调整栅格尺寸并下发 `Resized` 事件。
    pub fn resize(&self, size: PtySize) -> Result<PtySessionSnapshot, ActionableError> {
        if self.is_closed() {
            return Err(closed_session());
        }
        self.control.resize(size)?;
        let snapshot = {
            let mut guard = lock(&self.snapshot);
            guard.size = size;
            guard.updated_at = Utc::now();
            guard.clone()
        };
        self.touch();
        self.sink.emit(PtyEvent::Resized(snapshot.clone()));
        Ok(snapshot)
    }

    /// 关闭会话：重复关闭返回当前快照，不报错、不重复下发事件。
    pub fn close(&self, reason: PtyCloseReason) -> Result<PtySessionSnapshot, ActionableError> {
        if self.closed.swap(true, Ordering::AcqRel) {
            return Ok(self.snapshot());
        }
        // 先落终态：输出泵看到 `closed` 已置位就不会再自行写 `Exited` 或通知宿主，
        // 因此快照与墓碑不会出现「已关闭」与「已退出」互相覆盖的竞态。
        {
            let mut guard = lock(&self.snapshot);
            guard.state = PtySessionState::Closed;
            guard.updated_at = Utc::now();
        }
        let terminate_error = self.control.terminate().err();
        // 主动断开写端：ConPTY/openpty 只有在输入句柄也关闭后才会彻底收敛，
        // 否则输出泵可能一直阻塞在读取上（关停时表现为「回收未确认」）。
        drop(lock(&self.writer).take());
        if terminate_error.is_some() {
            let mut guard = lock(&self.snapshot);
            if guard.state == PtySessionState::Closed {
                guard.state = PtySessionState::Failed;
                guard.updated_at = Utc::now();
            }
        }
        self.finish_stream();
        let snapshot = self.snapshot();
        if let Some(error) = terminate_error {
            tracing::warn!(
                pty_id = self.id.as_str(),
                reason = ?reason,
                error = %error,
                "终端会话终止未确认"
            );
        }
        self.sink.emit(PtyEvent::Closed(snapshot.clone()));
        self.notify_terminal();
        Ok(snapshot)
    }

    /// 归还容量许可（宿主在终态回调中调用，幂等）。
    pub fn release_capacity(&self) {
        self.lease.release();
    }

    /// 有界等待输出泵收敛；返回 `true` 表示泵已在期限内结束。
    ///
    /// 句柄可能已被终态回调移交给回收器（终态即摘表，而摘表先于宿主等待），那时这里
    /// 只剩完成标志可等：泵线程在 `run_pump` 返回后立即置位，因此结论不变。
    #[must_use]
    pub fn wait_pump(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !self.pump_finished.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(PUMP_JOIN_POLL_INTERVAL);
        }
        if let Some(handle) = lock(&self.pump).take() {
            // 泵已置位结束标志，join 只做一次可见性同步，不会无限期阻塞。
            let _ = handle.join();
        }
        true
    }

    fn finish_pump(&self) {
        self.pump_finished.store(true, Ordering::Release);
    }

    fn touch(&self) {
        *lock(&self.last_activity) = Instant::now();
    }

    /// 回答宿主侧光标位置查询（CPR，`ESC[6n`）：写回 `ESC[{row};{col}R`（#323）。
    ///
    /// 位置按会话当前栅格钳制：跟踪器的行号只增不减，钳到高度即等价于「终端滚动后
    /// 光标贴底」，比原样回一个越界行号更接近真实终端。
    ///
    /// 写入失败只留 debug：应答是宿主职责，但一次写失败不能打断输出泵，也不能把
    /// 已经成立的会话语义改写成失败。写端在关闭时已被取走，这里自然变成空操作。
    fn reply_cursor_position(&self, position: (u32, u32)) {
        let size = lock(&self.snapshot).size;
        let row = u16::try_from(position.0)
            .unwrap_or(u16::MAX)
            .clamp(1, size.rows);
        let col = u16::try_from(position.1)
            .unwrap_or(u16::MAX)
            .clamp(1, size.columns);
        let report = format!("\u{1b}[{row};{col}R");
        let mut guard = lock(&self.writer);
        let Some(writer) = guard.as_mut() else {
            return;
        };
        if let Err(err) = writer
            .write_all(report.as_bytes())
            .and_then(|()| writer.flush())
        {
            tracing::debug!(
                pty_id = self.id.as_str(),
                kind = ?err.kind(),
                "终端光标位置回报写入失败"
            );
        }
    }

    fn emit_output(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let first = self.sequence.load(Ordering::Acquire);
        let mut chunks = PtyOutputChunk::split_output(&self.id, first, text);
        let count = u64::try_from(chunks.len()).unwrap_or(0);
        for chunk in &mut chunks {
            chunk.end_of_stream = false;
        }
        self.sequence.store(first + count, Ordering::Release);
        for chunk in chunks {
            self.sink.emit(PtyEvent::Output(chunk));
        }
    }

    /// 进入终态时通知宿主（只触发一次）：宿主据此摘表、登记墓碑并释放容量。
    fn notify_terminal(&self) {
        if self.retired.swap(true, Ordering::AcqRel) {
            return;
        }
        let hook = Arc::clone(&self.on_terminal);
        hook(self);
    }

    /// 结束输出流：补一个 `end_of_stream` 终结片并下发 `Exited`（只发一次）。
    fn finish_stream(&self) {
        let _guard = lock(&self.stream_lock);
        if self.exit_emitted.swap(true, Ordering::AcqRel) {
            return;
        }
        // `close` 拥有终态时（closed 已置位）由关闭路径写 `Closed`/`Failed` 并负责通知
        // 宿主；泵只能补终结片与 `Exited` 事件，不得把状态改回 `Exited`。
        let close_owns_terminal = self.closed.load(Ordering::Acquire);
        let last = self.sequence.load(Ordering::Acquire);
        if let Ok(data) = PtyOutputData::try_from(String::new()) {
            self.sink.emit(PtyEvent::Output(PtyOutputChunk {
                pty_id: self.id.clone(),
                sequence: last,
                data,
                end_of_stream: true,
            }));
            self.sequence.store(last + 1, Ordering::Release);
        }
        let exit = self.collect_exit();
        {
            let mut guard = lock(&self.snapshot);
            if !close_owns_terminal && !is_terminal(guard.state) {
                guard.state = PtySessionState::Exited;
            }
            guard.exit = exit;
            guard.updated_at = Utc::now();
        }
        self.sink.emit(PtyEvent::Exited {
            pty_id: self.id.clone(),
            exit: exit.unwrap_or(PtyExitStatus {
                exit_code: None,
                exit_signal: None,
            }),
            last_sequence: last,
        });
        if !close_owns_terminal {
            self.notify_terminal();
        }
    }

    fn collect_exit(&self) -> Option<PtyExitStatus> {
        let deadline = Instant::now() + PTY_CLOSE_GRACE;
        loop {
            match self.control.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {}
                Err(_) => return None,
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(EXIT_POLL_INTERVAL);
        }
    }

    fn fail(&self) {
        self.closed.store(true, Ordering::Release);
        {
            let mut guard = lock(&self.snapshot);
            guard.state = PtySessionState::Failed;
            guard.updated_at = Utc::now();
        }
        self.notify_terminal();
    }
}

/// 输出泵：阻塞读取主端字节，按 UTF-8 字符边界解码后分片下发。
///
/// 每批解码后的文本都会先过一遍 [`CursorTracker`]：认出 `ESC[6n` 就立刻回一次光标
/// 位置，然后原样下发同一批文本。**顺序固定**——应答发生在查询被识别的那一字节上，
/// 因此「先查询、后输出」的语义与逐字节处理一致。
fn run_pump(session: Arc<PtySession>, mut reader: Box<dyn Read + Send>) {
    let mut buffer = [0u8; 8192];
    let mut decoder = Utf8Stream::default();
    let mut tracker = CursorTracker::default();
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                session.touch();
                let text = decoder.push(&buffer[..read]);
                tracker.observe(&text, |position| {
                    session.reply_cursor_position(position);
                });
                session.emit_output(&text);
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let tail = decoder.finish();
    session.emit_output(&tail);
    session.finish_stream();
}

/// 增量 UTF-8 解码：只吐出完整字符，尾部不完整字节留到下一批。
///
/// PTY 输出按字节流到达，多字节字符可能被读窗口截断；直接按 `from_utf8_lossy`
/// 逐批解码会在每次截断处产生替换字符，因此必须保留尾部残字节。
#[derive(Debug, Default)]
pub struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    /// 追加一批字节并返回已可安全切片的完整文本。
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        self.drain_complete()
    }

    /// 收尾：把残留的不完整字节按替换字符吐出，避免静默丢字节。
    pub fn finish(&mut self) -> String {
        let mut output = self.drain_complete();
        if !self.pending.is_empty() {
            output.push('\u{FFFD}');
            self.pending.clear();
        }
        output
    }

    fn drain_complete(&mut self) -> String {
        let mut output = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    output.push_str(text);
                    self.pending.clear();
                    return output;
                }
                Err(err) if err.error_len().is_none() => {
                    let valid = err.valid_up_to();
                    if let Ok(text) = std::str::from_utf8(&self.pending[..valid]) {
                        output.push_str(text);
                    }
                    self.pending.drain(..valid);
                    return output;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if let Ok(text) = std::str::from_utf8(&self.pending[..valid]) {
                        output.push_str(text);
                    }
                    output.push('\u{FFFD}');
                    let skip = valid + err.error_len().unwrap_or(1);
                    let skip = skip.min(self.pending.len());
                    self.pending.drain(..skip);
                }
            }
        }
    }
}

/// ConPTY 光标位置查询（`ESC[6n`）的识别与光标位置跟踪。
///
/// 为什么需要（#323）：ConPTY 把「报告光标位置」（CPR）当成宿主终端的职责。宿主在
/// 这个查询上沉默时，conhost 的输出引擎会停在等位置回报的状态，子进程连 shell 横幅
/// 都排不出来：调用方能看到的只有这个查询自身的 4 字节分片，`open_pty` 之后与
/// `write_pty` 之后都没有更多输出（终端表现为「无回显」）。纯 HTTP 客户端与
/// GPUI/PWA 渲染器都不会回应它，所以应答必须落在 daemon 的输出泵这一层。
///
/// 跟踪范围只覆盖能影响应答位置、且在这些输出里真实出现的序列：可打印字符、
/// `CR` / `LF` / `BS` / `TAB`、CSI `H` / `f`（绝对定位）、CSI `A`~`D`（相对移动）、
/// CSI `2J` / `3J`（清屏）。
///
/// 证据边界：这不是完整 VT 解析器，宽字符按一列计、未列出序列（如 `ESC ( B`）会让
/// 位置滞后。它只服务应答，绝不改动要转发的字节，也绝不会阻塞泵线程；跨读窗口被
/// 切断的转义序列由状态机跨批次续上，不会丢查询。
#[derive(Debug)]
pub struct CursorTracker {
    /// 1-based 行号：只增不减到饱和，应答时再按会话高度钳制（等价于终端滚动后贴底）。
    row: u32,
    /// 1-based 列号。
    col: u32,
    /// 解析状态：`ESC` 与 CSI 参数可能落在两个读窗口里。
    state: ParseState,
    /// CSI 参数字节（含 `?` / `>` 私有前缀），长度上限见 [`CSI_PARAMS_MAX_LEN`]。
    params: String,
}

/// 转义序列解析状态。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum ParseState {
    /// 普通文本。
    #[default]
    Ground,
    /// 已读到 `ESC`，等待第二个字节。
    Escape,
    /// 已进入 CSI（`ESC[`），累积参数直到终结字节。
    Csi,
}

impl Default for CursorTracker {
    fn default() -> Self {
        Self {
            row: 1,
            col: 1,
            state: ParseState::Ground,
            params: String::new(),
        }
    }
}

impl CursorTracker {
    /// 当前跟踪位置（1-based 行、列）。
    #[must_use]
    pub fn position(&self) -> (u32, u32) {
        (self.row, self.col)
    }

    /// 消费一批已解码输出，每识别到一次 `ESC[6n` 就用当时的跟踪位置回调一次。
    pub fn observe(&mut self, text: &str, mut on_request: impl FnMut((u32, u32))) {
        for ch in text.chars() {
            match self.state {
                ParseState::Csi => {
                    if ch.is_ascii_digit() || matches!(ch, ';' | '?' | '>' | '<' | ':' | '=') {
                        if self.params.len() < CSI_PARAMS_MAX_LEN {
                            self.params.push(ch);
                        }
                        continue;
                    }
                    if matches!(ch, '\u{20}'..='\u{2f}') {
                        // CSI 中间字节，不改变位置也不需要应答。
                        continue;
                    }
                    self.state = ParseState::Ground;
                    if self.finish_csi(ch) {
                        on_request(self.position());
                    }
                }
                ParseState::Escape => {
                    self.state = ParseState::Ground;
                    if ch == '[' {
                        self.params.clear();
                        self.state = ParseState::Csi;
                    }
                }
                ParseState::Ground => match ch {
                    '\u{1b}' => self.state = ParseState::Escape,
                    '\r' => self.col = 1,
                    '\n' => self.row = self.row.saturating_add(1),
                    '\u{8}' => self.col = self.col.saturating_sub(1).max(1),
                    '\t' => self.col = (self.col / TAB_WIDTH + 1) * TAB_WIDTH,
                    other if !other.is_control() => self.col = self.col.saturating_add(1),
                    _ => {}
                },
            }
        }
    }

    /// 第 `index` 个数值参数（0-based）：缺省、空串与非数字一律 `None`。
    fn param(&self, index: usize) -> Option<u32> {
        self.params
            .trim_start_matches(['?', '>', '<', '=', ':'])
            .split(';')
            .nth(index)
            .and_then(|raw| raw.parse::<u32>().ok())
    }

    /// 数值参数，缺省按 1（移动类序列的缺省步长）。
    fn step(&self, index: usize) -> u32 {
        self.param(index).unwrap_or(1).max(1)
    }

    /// 处理 CSI 终结字节，返回它是否为光标位置查询。
    fn finish_csi(&mut self, final_byte: char) -> bool {
        match final_byte {
            'H' | 'f' => {
                let row = self.param(0).unwrap_or(1).max(1);
                let col = self.param(1).unwrap_or(1).max(1);
                self.row = row;
                self.col = col;
            }
            'A' => {
                let step = self.step(0);
                self.row = self.row.saturating_sub(step).max(1);
            }
            'B' => {
                let step = self.step(0);
                self.row = self.row.saturating_add(step);
            }
            'C' => {
                let step = self.step(0);
                self.col = self.col.saturating_add(step);
            }
            'D' => {
                let step = self.step(0);
                self.col = self.col.saturating_sub(step).max(1);
            }
            'J' => {
                if matches!(self.param(0), Some(2 | 3)) {
                    self.row = 1;
                    self.col = 1;
                }
            }
            'n' => return self.param(0) == Some(6),
            _ => {}
        }
        false
    }
}

/// 终态（`Exited` / `Closed` / `Failed`）。
const fn is_terminal(state: PtySessionState) -> bool {
    matches!(
        state,
        PtySessionState::Exited | PtySessionState::Closed | PtySessionState::Failed
    )
}

fn closed_session() -> ActionableError {
    ActionableError::new(
        ErrorCode::Conflict,
        "终端会话已关闭",
        "本次输入未写入任何进程",
        "请重新打开终端会话后重试",
    )
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::CursorTracker;

    /// 跑一批输出，返回本批识别到的查询位置。
    fn queries(tracker: &mut CursorTracker, text: &str) -> Vec<(u32, u32)> {
        let mut hits = Vec::new();
        tracker.observe(text, |position| hits.push(position));
        hits
    }

    #[test]
    fn cursor_query_is_recognised_with_current_position() {
        let mut tracker = CursorTracker::default();
        assert_eq!(queries(&mut tracker, "\u{1b}[6n"), vec![(1, 1)]);
        // 私有前缀（DECDSR）同样是光标位置报告。
        assert_eq!(queries(&mut tracker, "\u{1b}[?6n"), vec![(1, 1)]);
        // 其它私有序列不得误当查询。
        assert!(queries(&mut tracker, "\u{1b}[?25h\u{1b}[?1004h").is_empty());
        assert!(queries(&mut tracker, "plain text").is_empty());
    }

    #[test]
    fn cursor_query_split_across_batches_is_not_lost() {
        let mut tracker = CursorTracker::default();
        assert!(queries(&mut tracker, "\u{1b}").is_empty());
        assert!(queries(&mut tracker, "[6").is_empty());
        assert_eq!(queries(&mut tracker, "n"), vec![(1, 1)]);

        let mut tracker = CursorTracker::default();
        assert!(queries(&mut tracker, "\u{1b}[").is_empty());
        assert_eq!(queries(&mut tracker, "6n"), vec![(1, 1)]);
    }

    #[test]
    fn cursor_tracker_follows_common_moves() {
        let mut tracker = CursorTracker::default();
        // 可打印字符推进列。
        assert!(queries(&mut tracker, "abc").is_empty());
        assert_eq!(tracker.position(), (1, 4));
        // CR 回行首，LF 换行不改列。
        assert!(queries(&mut tracker, "\r\nde").is_empty());
        assert_eq!(tracker.position(), (2, 3));
        // 绝对定位与相对移动。
        assert!(queries(&mut tracker, "\u{1b}[10;20H").is_empty());
        assert_eq!(tracker.position(), (10, 20));
        assert!(queries(&mut tracker, "\u{1b}[2A\u{1b}[3C\u{1b}[1D").is_empty());
        assert_eq!(tracker.position(), (8, 22));
        assert_eq!(queries(&mut tracker, "\u{1b}[6n"), vec![(8, 22)]);
        // 清屏回到左上。
        assert!(queries(&mut tracker, "\u{1b}[2J").is_empty());
        assert_eq!(tracker.position(), (1, 1));
        // 位置不得越过左上角。
        assert!(queries(&mut tracker, "\u{1b}[9A\u{1b}[9D").is_empty());
        assert_eq!(tracker.position(), (1, 1));
    }

    #[test]
    fn cursor_tracker_counts_backspace_and_tab() {
        let mut tracker = CursorTracker::default();
        assert!(queries(&mut tracker, "ab\u{8}").is_empty());
        assert_eq!(tracker.position(), (1, 2));
        // 退格不得越过行首。
        assert!(queries(&mut tracker, "\u{8}\u{8}\u{8}").is_empty());
        assert_eq!(tracker.position(), (1, 1));
        assert!(queries(&mut tracker, "\t").is_empty());
        assert_eq!(tracker.position(), (1, 8));
    }
}
