//! 时间线文案转发层。
//!
//! Wave C（#356）按 `WAVE-C-STEER-1` 把全部中文常量与格式化函数迁入
//! [`crate::i18n::timeline_text`]（门禁白名单内的集中词典），本文件只保留
//! `pub use` 转发，保证 `crate::timeline::text::*` 既有调用点与测试零改动。

pub use crate::i18n::timeline_text::*;
