//! 只在设置 `SOXU_FRAME_LOG` 时逐帧记录毫秒级时间线；记录线程不阻塞界面线程。

use std::cell::RefCell;
use std::io::Write as _;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use gpui::{AnyElement, IntoElement, Styled, canvas, deferred, px};

struct Probe {
    tx: Sender<String>,
    origin: Instant,
    started: Option<Instant>,
    previous: Option<Instant>,
    cpu: std::collections::VecDeque<Duration>,
}

thread_local! {
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
}

pub fn init() {
    if PROBE.with_borrow(Option::is_some) {
        return;
    }
    let Some(path) = std::env::var_os("SOXU_FRAME_LOG") else {
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let spawned = std::thread::Builder::new()
        .name("soxu-frame-log".into())
        .spawn(move || {
            let Ok(file) = std::fs::File::create(&path) else {
                return;
            };
            let mut out = std::io::BufWriter::new(file);
            let _ = writeln!(out, "t_ms\tinterval_ms\tcpu_ms");
            while let Ok(line) = rx.recv() {
                let _ = writeln!(out, "{line}");
                let _ = out.flush();
            }
        });
    if spawned.is_ok() {
        PROBE.set(Some(Probe {
            tx,
            origin: Instant::now(),
            started: None,
            previous: None,
            cpu: std::collections::VecDeque::with_capacity(8),
        }));
    }
}

/// 根视图渲染的第一行调用；未启用时只读一个线程局部标志。
pub fn frame_started() {
    PROBE.with_borrow_mut(|probe| {
        if let Some(probe) = probe {
            probe.started = Some(Instant::now());
        }
    });
}

fn frame_painted() {
    PROBE.with_borrow_mut(|probe| {
        let Some(probe) = probe else { return };
        let Some(started) = probe.started.take() else {
            return;
        };
        let now = Instant::now();
        let interval = probe.previous.replace(started).map_or(0.0, |previous| {
            started.duration_since(previous).as_secs_f64() * 1000.0
        });
        let cpu = now.duration_since(started);
        if probe.cpu.len() == 8 {
            probe.cpu.pop_front();
        }
        probe.cpu.push_back(cpu);
        let _ = probe.tx.send(format!(
            "{:.2}\t{interval:.2}\t{:.2}",
            started.duration_since(probe.origin).as_secs_f64() * 1000.0,
            cpu.as_secs_f64() * 1000.0
        ));
    });
}

/// 探针取得连续 8 帧后的平均 CPU 耗时。探针关闭时从不采样。
pub fn cpu_average() -> Option<Duration> {
    PROBE.with_borrow(|probe| {
        probe
            .as_ref()
            .filter(|probe| probe.cpu.len() == 8)
            .map(|probe| probe.cpu.iter().copied().sum::<Duration>() / 8)
    })
}

/// 放在根视图最后：延迟到最高优先级，标记绘画结束。
pub fn marker() -> Option<AnyElement> {
    PROBE.with_borrow(Option::is_some).then(|| {
        deferred(
            canvas(|_, _, _| (), |_, (), _, _| frame_painted())
                .w(px(0.0))
                .h(px(0.0)),
        )
        .with_priority(usize::MAX)
        .into_any_element()
    })
}
