use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use makepad_widgets::*;

use crate::scan::{ScanPhase, Shared};
use crate::tree::FileTreeData;

/// Immich 左侧导航对应的视图。每一项都有真实内容，不是摆设。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum LibraryView {
    #[default]
    Photos,
    Search,
    Albums,
    Favorites,
    Archive,
}

/// ImageGrid 的扁平列表项：日期分组头 + 图片行混排。
/// PortalList 支持不同高度的 item，也允许同一个列表用不同 widget 模板，
/// 因此头部和行可以直接放在同一个虚拟化列表里。
#[derive(Clone, Debug)]
pub(crate) enum GridItemData {
    Header(String),
    Row { start: usize, count: usize },
}

/// 应用全局状态，挂在 Scope 上供各组件（widget）读取/修改。
#[derive(Debug)]
pub struct State {
    pub(crate) image_paths: Vec<PathBuf>,
    pub(crate) filtered_image_idxs: Vec<usize>,
    pub(crate) max_images_per_row: usize,
    pub(crate) current_image_idx: Option<usize>,
    /// 大图正在查看的原始图片下标（收藏/归档需要它，过滤变化时仍有效）。
    pub(crate) current_image_orig_idx: Option<usize>,
    pub(crate) in_slideshow: bool,
    pub(crate) file_tree_data: Option<FileTreeData>,
    pub(crate) file_tree_open: bool,
    pub(crate) loaded_image_idxs: HashSet<usize>,
    pub(crate) thumb_textures: HashMap<usize, Texture>,
    pub(crate) thumb_order: Vec<usize>,
    pub(crate) thumb_in_flight: HashSet<usize>,
    /// 解码失败的索引（负缓存）。
    pub(crate) failed_image_idxs: HashSet<usize>,
    /// 扫描三状态（同时控制"打开文件夹"按钮的可用性）。
    pub(crate) phase: ScanPhase,
    pub(crate) scan_total: usize,
    pub(crate) bootstrapped: bool,
    /// 后台任务 → UI 线程的共享状态。每次扫描换一份新的 `Arc`。
    pub(crate) shared: Arc<Shared>,

    // ---- Immich 功能层 ----
    /// 当前导航视图。
    pub(crate) view: LibraryView,
    /// 搜索框当前文本（列数变化时用它重建过滤结果）。
    pub(crate) search_query: String,
    /// 收藏的图片（存原始 image_paths 下标）。
    pub(crate) favorites: HashSet<usize>,
    /// 归档的图片（存原始 image_paths 下标）。归档后从 Photos/Favorites 隐藏。
    pub(crate) archived: HashSet<usize>,
    /// 每张图片的日期分组标题，与 image_paths 一一对应。扫描完成后算一次。
    pub(crate) image_dates: Vec<String>,
    /// 网格扁平项（日期头 + 行），由 rebuild_filtered 生成。
    pub(crate) grid_items: Vec<GridItemData>,
}

impl State {
    pub(crate) fn num_images(&self) -> usize {
        self.filtered_image_idxs.len()
    }

    /// 重建过滤索引 + 日期分组。所有视图切换、搜索、收藏/归档变化都走这里。
    ///
    /// `cols` 由 ImageGrid 根据当前视口宽度算出；窗口缩放导致列数变化时重建行。
    pub(crate) fn rebuild_filtered(&mut self, query: &str, cols: usize) {
        self.filtered_image_idxs.clear();
        let needle = query.trim().to_lowercase();

        for (image_idx, image_path) in self.image_paths.iter().enumerate() {
            // 归档视图只看归档照片；其它视图一律排除归档。
            let archived = self.archived.contains(&image_idx);
            match self.view {
                LibraryView::Archive if !archived => continue,
                LibraryView::Photos | LibraryView::Search | LibraryView::Albums
                    if archived =>
                {
                    continue
                }
                LibraryView::Favorites if archived || !self.favorites.contains(&image_idx) => {
                    continue
                }
                _ => {}
            }
            if !needle.is_empty()
                && !image_path
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&needle)
            {
                continue;
            }
            self.filtered_image_idxs.push(image_idx);
        }
        self.current_image_idx = None;
        self.rebuild_grid_items(cols);
    }

    /// 按日期分组标题把过滤结果切成若干行，前面插入一个日期头。
    fn rebuild_grid_items(&mut self, cols: usize) {
        self.grid_items.clear();
        let cols = cols.max(1);
        let mut group: Option<(String, Vec<usize>)> = None;

        for (pos, &image_idx) in self.filtered_image_idxs.iter().enumerate() {
            let date = self
                .image_dates
                .get(image_idx)
                .cloned()
                .unwrap_or_else(|| "未知日期".to_string());
            let flush = |group: &mut Option<(String, Vec<usize>)>, items: &mut Vec<GridItemData>| {
                if let Some((title, positions)) = group.take() {
                    items.push(GridItemData::Header(title));
                    for chunk in positions.chunks(cols) {
                        items.push(GridItemData::Row {
                            start: chunk[0],
                            count: chunk.len(),
                        });
                    }
                }
            };
            if group.as_ref().is_some_and(|(title, _)| title != &date) {
                flush(&mut group, &mut self.grid_items);
            }
            group
                .get_or_insert_with(|| (date, Vec::new()))
                .1
                .push(pos);
        }
        if let Some((title, positions)) = group {
            self.grid_items.push(GridItemData::Header(title));
            for chunk in positions.chunks(cols) {
                self.grid_items.push(GridItemData::Row {
                    start: chunk[0],
                    count: chunk.len(),
                });
            }
        }
    }

    /// 扫描完成后一次性算好所有日期分组标题，避免搜索时反复做磁盘 IO。
    pub(crate) fn rebuild_image_dates(&mut self) {
        self.image_dates = self
            .image_paths
            .iter()
            .map(|path| format_file_date(path))
            .collect();
    }
}

/// 用文件修改时间生成 Immich 风格的分组标题（如 "August 2, 2021"）。
/// 不引 chrono：直接把 UNIX 天数换算成公历。
fn format_file_date(path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(path) else {
        return "未知日期".to_string();
    };
    let Ok(modified) = meta.modified() else {
        return "未知日期".to_string();
    };
    let Ok(duration) = modified.duration_since(UNIX_EPOCH) else {
        return "未知日期".to_string();
    };
    let (year, month, day) = civil_from_days((duration.as_secs() / 86400) as i64);
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    format!("{} {}, {}", MONTHS[(month - 1) as usize], day, year)
}

/// Howard Hinnant 的 civil_from_days：UNIX epoch 天数 → (年, 月, 日)。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)
}

impl Default for State {
    fn default() -> Self {
        Self {
            image_paths: Vec::new(),
            filtered_image_idxs: Vec::new(),
            max_images_per_row: 4,
            current_image_idx: None,
            current_image_orig_idx: None,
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
            view: LibraryView::Photos,
            search_query: String::new(),
            favorites: HashSet::new(),
            archived: HashSet::new(),
            image_dates: Vec::new(),
            grid_items: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_from_days_epoch() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(365), (1971, 1, 1));
        assert_eq!(civil_from_days(18993), (2022, 1, 1));
    }
}
