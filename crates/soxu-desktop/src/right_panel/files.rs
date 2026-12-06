//! `Files` 页签文件树（`pages/01` §4 `Files`）。
//!
//! 路径归一化严守**纯词法**纪律（借鉴 Padu `apps/desktop/src/app/right_panel/links.rs`
//! 的路由思路，按本仓令牌与边界重写）：不探测文件系统、不解析符号链接，只做字符串级
//! 归一化与越界拒绝。

pub mod index;
pub mod tree;
pub mod view;

pub use index::{FileIndex, MAX_LISTED_FILES, normalize_link_path, strip_location_suffix};
pub use tree::{
    DirectoryListing, FileRow, FileRowKind, FileTree, ListingState, ListingTotals,
    ROOT_LISTING_ENTRY_BUDGET, SERVER_TREE_BYTE_CAP, SERVER_TREE_DEPTH_CAP, SERVER_TREE_ENTRY_CAP,
};
