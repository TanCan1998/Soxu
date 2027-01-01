//! 窗口 chrome（Titlebar 三区 + 窗口控制簇 + 窗口边界）的平台度量常量。
//!
//! 数值唯一真相源是 Issue #316 的 D1–D6 规范与 `design-system/soxu/MASTER.md` §6.1；
//! 其中 `sizing.windowControl*` 已由合同 PR 生成到 [`crate::tokens::sizing`]，
//! 其余是本模块自有的组合度量（左簇预留、工具坞宽、分隔线），不重复色值与字体令牌。

/// Titlebar 图标按钮边长（MASTER §6.1「按钮统一 32×32」）。
///
/// views / 工具坞 / 左簇预留宽度的**唯一来源**，避免各处硬编码 `32.0` 后
/// 令牌变更会静默破坏 `R = D + 8 + 1 + 138` 恒等式。
pub const TITLEBAR_BUTTON_PX: f32 = 32.0;
/// Titlebar 图标按钮间距（MASTER §6.1「gap 6」）。
pub const TITLEBAR_BUTTON_GAP_PX: f32 = 6.0;
/// 左簇：17px 品牌名「Soxu」单行预留宽度（SemiBold 实测约 40–43px，留余量防换行）。
///
/// 品牌名加宽到 48px 后，Regular 档在 640–646px 区间由
/// [`super::titlebar::TitlebarLayout::for_width`] 收敛搜索宽度，继续保住 8px 最小间隙。
pub const BRAND_WIDTH_PX: f32 = 48.0;
/// 左簇：工作区胶囊上限宽度（`≥1024` 档预留 120px）。
pub const CAPSULE_MAX_WIDTH_PX: f32 = 120.0;
/// 左簇：左内边距（`≥1024` / `640–1023` 档）。
pub const LEFT_INSET_PX: f32 = 12.0;
/// 左簇：开关按钮与品牌名之间的间隙。
pub const CLUSTER_GAP_PX: f32 = TITLEBAR_BUTTON_GAP_PX;
/// 品牌名与工作区胶囊之间的间隙。
pub const BRAND_CAPSULE_GAP_PX: f32 = 10.0;
/// 左簇：仅保留开关按钮 + 内边距时的固定预留（`<640` 档：12 + 32）。
pub const LEFT_WIDTH_TOGGLE_ONLY_PX: f32 = LEFT_INSET_PX + TITLEBAR_BUTTON_PX;
/// 左簇：`640–1023` 档固定预留（12 + 32 + 6 + 48）。
pub const LEFT_WIDTH_BRAND_ONLY_PX: f32 =
    LEFT_WIDTH_TOGGLE_ONLY_PX + CLUSTER_GAP_PX + BRAND_WIDTH_PX;
/// 左簇：`≥1024` 档固定预留（12 + 32 + 6 + 48 + 10 + 120）。
pub const LEFT_WIDTH_FULL_PX: f32 =
    LEFT_WIDTH_BRAND_ONLY_PX + BRAND_CAPSULE_GAP_PX + CAPSULE_MAX_WIDTH_PX;
/// 右坞：四键工具坞宽度（4 × 32 + 3 × 6）。
pub const TOOL_DOCK_WIDTH_PX: f32 = TITLEBAR_BUTTON_PX * 4.0 + TITLEBAR_BUTTON_GAP_PX * 3.0;
/// 右坞：`<400` 档折叠为「设置 + 右栏 + 更多」三键（3 × 32 + 2 × 6）。
pub const TOOL_DOCK_COMPACT_WIDTH_PX: f32 = TITLEBAR_BUTTON_PX * 3.0 + TITLEBAR_BUTTON_GAP_PX * 2.0;
/// 右坞与窗口控制簇之间的拖拽槽（D4「簇前 8px 槽」）。
pub const DOCK_TO_CONTROLS_GAP_PX: f32 = 8.0;
/// 窗口控制簇左侧分隔线（`sizing.windowControlSeparator`，合同 PR 未单列常量时取 1px）。
pub const WINDOW_CONTROL_SEPARATOR_PX: f32 = 1.0;
/// 窗口控制簇宽度：三键相连、无间隙（3 × 46）。
pub const WINDOW_CONTROL_CLUSTER_WIDTH_PX: f32 = crate::tokens::sizing::WINDOW_CONTROL_WIDTH_PX
    * 3.0
    + crate::tokens::sizing::WINDOW_CONTROL_GAP_PX * 2.0;
/// 搜索与两侧簇之间的最小可见间隙（D5「不得重叠且 ≥ 8px」）。
pub const SEARCH_MIN_GAP_PX: f32 = 8.0;
/// 搜索触发条偏好宽度：`≥1024` 档。
pub const SEARCH_WIDTH_WIDE_PX: f32 = 320.0;
/// 搜索触发条偏好宽度：`640–1023` 档。
pub const SEARCH_WIDTH_REGULAR_PX: f32 = 240.0;
/// 搜索触发条：`<640` 档折为 32px 图标键。
pub const SEARCH_WIDTH_ICON_PX: f32 = 32.0;
/// Linux CSD 双击最大化判定阈值：指针位移必须小于该值（D4）。
pub const DRAG_CLICK_SLOP_PX: f32 = 3.0;
