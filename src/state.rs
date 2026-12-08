use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use makepad_widgets::*;

use crate::scan::{ScanPhase, Shared};

/// 应用的三个页面。首页占位 → 扫描出图后切到缩略图 → 点图进幻灯片。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum AppPage {
    #[default]
    Home,
    Gallery,
    Slideshow,
}

/// 每张图的 tooltip 元数据。扫描时一次性读好，悬停时只读内存。
#[derive(Clone, Debug, Default)]
pub(crate) struct ImageMeta {
    pub(crate) size: u64,
    pub(crate) created: String,
}

/// 缩略图网格的一行：起始图片下标 + 本行张数。
#[derive(Clone, Copy, Debug)]
pub(crate) struct GridRow {
    pub(crate) start: usize,
    pub(crate) count: usize,
}

/// 应用全局状态，挂在 Scope 上供各组件（widget）读取/修改。
#[derive(Debug)]
pub struct State {
    pub(crate) image_paths: Vec<PathBuf>,
    /// 与 image_paths 一一对应的 tooltip 元数据。
    pub(crate) image_meta: Vec<ImageMeta>,
    /// 网格行（无日期分组，纯按列数切分）。
    pub(crate) rows: Vec<GridRow>,
    pub(crate) max_images_per_row: usize,
    /// 幻灯片当前图在 image_paths 中的下标。
    pub(crate) current_image_idx: Option<usize>,
    pub(crate) in_slideshow: bool,
    /// 幻灯片旋转角度（度，45 的倍数）。
    pub(crate) rotation: f64,
    pub(crate) loaded_image_idxs: HashSet<usize>,
    pub(crate) thumb_textures: HashMap<usize, Texture>,
    pub(crate) thumb_order: Vec<usize>,
    pub(crate) thumb_in_flight: HashSet<usize>,
    /// 解码失败的索引（负缓存）。
    pub(crate) failed_image_idxs: HashSet<usize>,
    /// 扫描三状态（同时控制"打开文件夹"按钮的可用性）。
    pub(crate) phase: ScanPhase,
    pub(crate) scan_total: usize,
    /// 后台是否已跑完（action 与 signal 到达顺序不定，必须持久化）。
    pub(crate) scan_finished: bool,
    pub(crate) bootstrapped: bool,
    /// 后台任务 → UI 线程的共享状态。每次扫描换一份新的 `Arc`。
    pub(crate) shared: Arc<Shared>,
    /// 当前页面。
    pub(crate) page: AppPage,
}

impl State {
    pub(crate) fn num_images(&self) -> usize {
        self.image_paths.len()
    }

    /// 按列数把图片切成若干行。
    pub(crate) fn rebuild_rows(&mut self, cols: usize) {
        self.rows.clear();
        let cols = cols.max(1);
        for chunk in (0..self.image_paths.len()).collect::<Vec<_>>().chunks(cols) {
            self.rows.push(GridRow {
                start: chunk[0],
                count: chunk.len(),
            });
        }
    }

    /// 扫描完成后一次性读好所有图片的元数据（大小 + 创建时间）。
    pub(crate) fn rebuild_image_meta(&mut self) {
        self.image_meta = self
            .image_paths
            .iter()
            .map(|path| {
                let Ok(meta) = std::fs::metadata(path) else {
                    return ImageMeta::default();
                };
                let created = meta
                    .created()
                    .or_else(|_| meta.modified())
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| format_timestamp(d.as_secs()))
                    .unwrap_or_else(|| "未知".to_string());
                ImageMeta {
                    size: meta.len(),
                    created,
                }
            })
            .collect();
    }

    /// 生成缩略图 tooltip 的四行信息。
    pub(crate) fn image_tooltip(&self, image_idx: usize) -> String {
        let Some(path) = self.image_paths.get(image_idx) else {
            return String::new();
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let full = path.to_string_lossy();
        let meta = self.image_meta.get(image_idx);
        let size = meta.map(|m| format_size(m.size)).unwrap_or_else(|| "未知".into());
        let created = meta.map(|m| m.created.as_str()).unwrap_or("未知");
        format!("{}\n{}\n{}\n创建时间: {}", name, full, size, created)
    }
}

/// 字节数转人类可读大小。
pub(crate) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[unit])
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

/// UNIX 秒 → `YYYY-MM-DD HH:MM:SS`（不引 chrono，直接做公历换算）。
fn format_timestamp(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        year,
        month,
        day,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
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
            image_meta: Vec::new(),
            rows: Vec::new(),
            max_images_per_row: 4,
            current_image_idx: None,
            in_slideshow: false,
            rotation: 0.0,
            loaded_image_idxs: HashSet::new(),
            thumb_textures: HashMap::new(),
            thumb_order: Vec::new(),
            thumb_in_flight: HashSet::new(),
            failed_image_idxs: HashSet::new(),
            phase: ScanPhase::Done,
            scan_total: 0,
            scan_finished: false,
            bootstrapped: false,
            shared: Arc::new(Shared::default()),
            page: AppPage::Home,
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

    #[test]
    fn format_size_units() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(format_size(3 * 1024 * 1024), "3.0 MB");
    }

    #[test]
    fn rebuild_rows_covers_all_images() {
        let mut state = State::default();
        state.image_paths = (0..10).map(|i| PathBuf::from(format!("p{i}.png"))).collect();
        state.rebuild_rows(4);
        assert_eq!(state.rows.len(), 3);
        assert_eq!((state.rows[0].start, state.rows[0].count), (0, 4));
        assert_eq!((state.rows[2].start, state.rows[2].count), (8, 2));
    }
}
