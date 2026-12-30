//! 只读 GPUI 会话夹具读取与命令行参数解析。
//!
//! 文件系统访问只发生在启动前；渲染视图只接收已验证、已应用保留策略的快照。

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use gpui::Global;

use crate::i18n::wave_f1_text as copy;
use crate::timeline::model::{DEFAULT_RETENTION_MAX_BYTES, TimelineSnapshot};

mod build;
mod schema;
#[cfg(test)]
mod tests;

use build::build_snapshot;
use schema::FixtureFile;

const FIXTURE_VERSION: u32 = 1;

/// 离线预览类型化展示目标的显式总字节上限（与共享保留预算 8 MiB 协调，取 1/8 = 1 MiB）。
///
/// 共享 [`TimelineSnapshot::estimated_bytes`] 不统计 `targets` 载荷；此处在预览解析层
/// 独立限制所有类型化工具卡与审批卡展示文本的总 UTF-8 字节数，防止超大预览目标绕过预算。
const MAX_PREVIEW_TARGET_TEXT_BYTES: usize = DEFAULT_RETENTION_MAX_BYTES / 8;

/// 离线预览类型化工具卡伪命令行与输出预览的全夹具总元素数量上限（含空字符串元素）。
///
/// 与 1 MiB UTF-8 文本字节预算独立计量，防止海量空字符串元素绕过字节预算。
const MAX_PREVIEW_TOOL_LINES: usize = 4_096;

/// 通过 GPUI 全局状态把启动时构建的快照交给现有壳层构造器。
#[derive(Clone)]
pub struct PreviewTimeline(pub TimelineSnapshot);

impl Global for PreviewTimeline {}

/// 解析 `--preview-fixture <path>`。空参数列表代表维持既有空态启动。
pub fn parse_preview_fixture_args<I, S>(args: I) -> Result<Option<PathBuf>, String>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut args = args.into_iter().map(Into::into);
    let mut fixture = None;
    while let Some(argument) = args.next() {
        if argument == "--preview-fixture" {
            if fixture.is_some() {
                return Err(copy::preview::duplicate_flag());
            }
            let Some(path) = args.next() else {
                return Err(copy::preview::missing_path());
            };
            if path.is_empty() {
                return Err(copy::preview::empty_path());
            }
            fixture = Some(PathBuf::from(path));
        } else {
            return Err(copy::preview::unknown_argument(argument));
        }
    }
    Ok(fixture)
}

/// 从文件读取、反序列化、验证并按默认保留策略构造时间线快照。
pub fn load_fixture(path: &Path) -> Result<TimelineSnapshot, String> {
    let bytes =
        fs::read(path).map_err(|error| copy::preview::read_failed(path.display(), error))?;
    let fixture: FixtureFile = serde_json::from_slice(&bytes)
        .map_err(|error| copy::preview::invalid_json(path.display(), error))?;
    build_snapshot(fixture).map_err(|error| copy::preview::build_failed(path.display(), error))
}
