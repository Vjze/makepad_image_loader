use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use makepad_widgets::*;

use crate::scan::{ScanPhase, Shared};
use crate::tree::FileTreeData;

/// 应用全局状态，挂在 Scope 上供各组件（widget）读取/修改。
/// 字段设为 `pub(crate)` 以便各 widget 模块在自身的 handle_event / WidgetMatchEvent 中访问。
#[derive(Debug)]
pub struct State {
    pub(crate) image_paths: Vec<PathBuf>,
    pub(crate) filtered_image_idxs: Vec<usize>,
    pub(crate) max_images_per_row: usize,
    pub(crate) current_image_idx: Option<usize>,
    pub(crate) in_slideshow: bool,
    pub(crate) file_tree_data: Option<FileTreeData>,
    pub(crate) file_tree_open: bool,
    pub(crate) loaded_image_idxs: HashSet<usize>,
    pub(crate) thumb_textures: HashMap<usize, Texture>,
    pub(crate) thumb_order: Vec<usize>,
    pub(crate) thumb_in_flight: HashSet<usize>,
    /// 解码失败的索引（负缓存）：避免坏图在每次 draw_walk 重建时反复触发后台解码。
    pub(crate) failed_image_idxs: HashSet<usize>,
    /// 扫描三状态（同时控制"打开文件夹"按钮的可用性）。
    pub(crate) phase: ScanPhase,
    /// 本轮扫描的图片总数（进度条分母），由后台线程用 `ScanTotal` action 回传。
    pub(crate) scan_total: usize,
    /// headless 自动加载标志：首帧若 `MAKEPAD_FOLDER` 环境变量存在则跳过系统对话框直接加载，
    /// 加载一次后置位，避免每帧重复触发。
    pub(crate) bootstrapped: bool,
    /// 后台任务 → UI 线程的共享状态。
    ///
    /// 后台线程把结果推进队列并 `SignalToUI::set_ui_signal()` 叫醒 UI 线程，
    /// UI 线程在 `Event::Signal` 里一次 `take_scan` 走全部结果。详见 `scan.rs`。
    ///
    /// **每次扫描换一份新的 `Arc`**：切换文件夹时直接 `Arc::new(Shared::default())`，
    /// 旧后台任务握着旧 Arc，结果写进没人读的旧 Arc，天然作废 ——
    /// 于是不需要 generation 计数与逐条比对。
    pub(crate) shared: Arc<Shared>,
}

impl State {
    pub(crate) fn num_images(&self) -> usize {
        self.filtered_image_idxs.len()
    }

    pub(crate) fn num_rows(&self) -> usize {
        self.num_images().div_ceil(self.max_images_per_row)
    }

    pub(crate) fn first_image_idx_for_row(&self, row_idx: usize) -> usize {
        row_idx * self.max_images_per_row
    }

    pub(crate) fn num_images_for_row(&self, row_idx: usize) -> usize {
        let first_image_idx = self.first_image_idx_for_row(row_idx);
        let num_remaining_images = self.num_images() - first_image_idx;
        self.max_images_per_row.min(num_remaining_images)
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            image_paths: Vec::new(),
            filtered_image_idxs: Vec::new(),
            max_images_per_row: 4,
            current_image_idx: None,
            in_slideshow: false,
            file_tree_data: None,
            file_tree_open: false,
            loaded_image_idxs: HashSet::new(),
            thumb_textures: HashMap::new(),
            thumb_order: Vec::new(),
            thumb_in_flight: HashSet::new(),
            failed_image_idxs: HashSet::new(),
            phase: ScanPhase::Done,
            scan_total: 0,
            bootstrapped: false,
            shared: Arc::new(Shared::default()),
        }
    }
}
