//! 按宿主选择逐帧记录毫秒级时间线；记录线程不阻塞界面线程。

use std::cell::RefCell;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use gpui::{AnyElement, IntoElement, Styled, canvas, deferred, px};

/// 帧采样的输出位置。
#[derive(Debug, PartialEq, Eq)]
pub enum Destination {
    /// 在标准错误流输出 TSV，便于宿主重定向。
    Stderr,
    /// 创建新的 TSV 文件；已有文件不会被覆盖。
    File(PathBuf),
}

struct Probe {
    tx: SyncSender<Sample>,
    origin: Instant,
    started: Option<Instant>,
    previous: Option<Instant>,
    cpu: std::collections::VecDeque<Duration>,
}

thread_local! {
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
struct Sample {
    time: Duration,
    interval: Duration,
    cpu: Duration,
}

/// 在 UI 线程启动可选探针。不设置输出时不创建线程、队列或时钟。
pub fn init(destination: Option<Destination>) {
    let Some(destination) = destination else {
        return;
    };
    if PROBE.with_borrow(Option::is_some) {
        return;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(256);
    let spawned = std::thread::Builder::new()
        .name("soxu-frame-log".into())
        .spawn(move || {
            let out: Box<dyn Write> = match destination {
                Destination::Stderr => Box::new(std::io::stderr()),
                Destination::File(path) => match std::fs::File::create_new(path) {
                    Ok(file) => Box::new(std::io::BufWriter::new(file)),
                    Err(error) => {
                        eprintln!("{}{error}", crate::labels::FRAME_LOG_CREATE_FAILED);
                        return;
                    }
                },
            };
            let _ = write_samples(out, rx);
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

fn write_samples(
    mut out: impl Write,
    samples: impl IntoIterator<Item = Sample>,
) -> std::io::Result<()> {
    writeln!(out, "t_ms\tinterval_ms\tcpu_ms")?;
    for sample in samples {
        writeln!(
            out,
            "{:.2}\t{:.2}\t{:.2}",
            sample.time.as_secs_f64() * 1000.0,
            sample.interval.as_secs_f64() * 1000.0,
            sample.cpu.as_secs_f64() * 1000.0,
        )?;
        out.flush()?;
    }
    out.flush()
}

/// 根视图渲染的第一行调用；未启用时不读取时钟。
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
        let interval = probe
            .previous
            .replace(started)
            .map_or(Duration::ZERO, |previous| started.duration_since(previous));
        let cpu = now.duration_since(started);
        if probe.cpu.len() == 8 {
            probe.cpu.pop_front();
        }
        probe.cpu.push_back(cpu);
        // 写端跟不上时丢弃采样，绝不阻塞 UI 或无限累积。
        let _ = probe.tx.try_send(Sample {
            time: started.duration_since(probe.origin),
            interval,
            cpu,
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_probe_has_no_marker_or_sample() {
        init(None);
        frame_started();
        assert!(marker().is_none());
        assert!(cpu_average().is_none());
    }

    #[test]
    fn frame_samples_use_stable_millisecond_columns() -> std::io::Result<()> {
        let mut output = Vec::new();
        write_samples(
            &mut output,
            [Sample {
                time: Duration::from_micros(19_250),
                interval: Duration::from_micros(8_310),
                cpu: Duration::from_micros(2_500),
            }],
        )?;
        assert_eq!(output, b"t_ms\tinterval_ms\tcpu_ms\n19.25\t8.31\t2.50\n");
        Ok(())
    }
}
