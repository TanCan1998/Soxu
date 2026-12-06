//! `Scripts` 页签（Soxu #308）：受管脚本清单、运行态与风险确认。

pub mod model;
pub mod state;
pub mod view;

pub use model::{
    ScriptConfirm, ScriptDetail, ScriptEntryView, ScriptRunView, ScriptsLoadState, ScriptsState,
    StartDecision, StopDecision,
};
pub use state::{format_duration, phase_of};
