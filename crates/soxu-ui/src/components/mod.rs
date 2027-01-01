//! 标准化控件：按键停靠、零布局抖动的悬停预留、真实按压态与单一焦点来源。

mod badge;
mod button;
mod card;
mod checkbox;
mod code_view;
mod collapsible;
mod common;
mod dialog;
mod dock;
mod dropdown;
mod empty_state;
mod icon_button;
mod keycap;
mod notice_banner;
mod progress_ring;
mod segmented;
mod setting_row;
mod sheet;
mod shortcut_recorder;
mod skeleton;
mod spinner;
mod switch;
#[cfg(test)]
mod tests;
mod toast;
mod tooltip;
mod tree_row;

pub use self::badge::{Badge, BadgeSize, BadgeTone, StatusDot};
pub use self::button::{Button, ButtonSize, ButtonVariant};
pub use self::card::Card;
pub use self::checkbox::Checkbox;
pub use self::code_view::{CodeRole, CodeSpan, CodeView};
pub use self::collapsible::{
    COLLAPSIBLE_CLOSE_MS, COLLAPSIBLE_OPEN_MS, Collapsible, CollapsibleState,
};
pub use self::common::{Boxed, release};
pub use self::dialog::Dialog;
pub use self::dock::HoverExpandDock;
pub use self::dropdown::Dropdown;
pub use self::empty_state::EmptyState;
pub use self::icon_button::{IconButton, THEME_ICON_MOTION_MS};
pub use self::keycap::Keycap;
pub use self::notice_banner::{NoticeBanner, NoticeTone};
pub use self::progress_ring::{ProgressRing, RING_DANGER_PERCENT, RING_WARN_PERCENT, ring_color};
pub use self::segmented::{Segmented, indicator_offset};
pub use self::setting_row::SettingRow;
pub use self::sheet::{Sheet, SheetSide, TabItem};
pub use self::shortcut_recorder::ShortcutRecorder;
pub use self::skeleton::{SKELETON_PULSE_MS, Skeleton};
pub use self::spinner::{SPINNER_PERIOD_MS, Spinner};
pub use self::switch::{Switch, should_toggle};
pub use self::toast::{TOAST_ENTER_MS, TOAST_EXIT_MS, Toast};
pub use self::tooltip::{TOOLTIP_DELAY_MS, Tooltip, TooltipExt};
pub use self::tree_row::{TreeRow, TreeRowDensity, TreeTone};
