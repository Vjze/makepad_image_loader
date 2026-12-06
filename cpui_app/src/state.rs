//! cpui 版应用状态与后台管道。
//!
//! 与 Makepad / Rune 版一一对应：流式扫描 + 后台缩略图缓存 + 全图解码，
//! 全部复用 `image_loader_core`；后台线程通过 cpui 的 `Waker` 唤醒 UI。

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpui::Waker;
use image_loader_core::cache::{ThumbEvent, ThumbnailCache};
use image_loader_core::scanner::{
    FileTreeData, ScanEvent, count_entries, scan_directory_streaming,
};
use image_loader_core::thumbnail::{THUMB_MAX_BITMAPS, THUMB_MAX_IN_FLIGHT};

/// 全图查看时的最长边上限，与其他前端保持一致。
pub const FULL_MAX_DIM: u32 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanPhase {
    Idle,
    Counting,
    Scanning,
}

#[derive(Debug)]
pub enum ScanMsg {
    Started {
        generation: u64,
    },
    Counted {
        generation: u64,
        total: usize,
    },
    Batch {
        generation: u64,
        visited: usize,
        current: String,
        found: Vec<(usize, PathBuf)>,
    },
    Done {
        generation: u64,
        visited: usize,
        tree: FileTreeData,
    },
}

impl ScanMsg {
    pub fn generation(&self) -> u64 {
        match self {
            ScanMsg::Started { generation }
            | ScanMsg::Counted { generation, .. }
            | ScanMsg::Batch { generation, .. }
            | ScanMsg::Done { generation, .. } => *generation,
        }
    }
}

#[derive(Debug)]
pub enum FullMsg {
    Done {
        generation: u64,
        token: u64,
        result: Result<(u32, u32, Vec<u8>), String>,
    },
}

/// 共享的消息队列：后台线程写，`App::update`（在主线程）读。
type Queue<T> = Arc<Mutex<Vec<T>>>;

pub struct State {
    // ---- 图片数据与文件树 ----
    pub image_paths: Vec<PathBuf>,
    pub filtered: Vec<usize>,
    pub tree: Option<FileTreeData>,
    pub expanded: HashSet<String>,
    pub filter: String,
    /// 上一帧的过滤词，用于检测输入框变化。
    pub last_filter: String,

    // ---- 后台扫描 ----
    pub scan_msgs: Queue<ScanMsg>,
    pub scan_active: bool,
    pub scan_total: usize,
    pub scan_visited: usize,
    pub scan_current: String,
    pub scan_phase: ScanPhase,
    /// 文件夹代际：切换文件夹时递增，旧 worker 的消息与解码结果一律丢弃。
    pub generation: u64,

    // ---- 缩略图 ----
    pub thumb_cache: Arc<ThumbnailCache>,
    /// 每个已解码缩略图的 cpui 位图（RGBA8 直接喂给 `Bitmap::from_rgba`）。
    pub thumb_bitmaps: HashMap<usize, cpui::Bitmap>,
    pub thumb_events: Queue<ThumbEvent>,
    /// 已请求过的索引，避免即时模式每帧重复 request。
    pub thumb_requested: HashSet<usize>,
    pub thumb_live: HashSet<usize>,
    pub thumb_recent: VecDeque<usize>,

    // ---- 全图 ----
    pub full_msgs: Queue<FullMsg>,
    /// 全图 RGBA8 像素，供 `App::paint` 做缩放平移绘制。
    pub full_rgba: Option<(u32, u32, Arc<[u8]>)>,
    /// 幻灯片缩放倍数（1.0 = contain 适配原始大小）。
    pub zoom: f32,
    /// 幻灯片平移偏移（逻辑像素）。
    pub pan: (f32, f32),
    /// 拖拽状态：(起点, 起始平移)。
    pub dragging: Option<((f32, f32), (f32, f32))>,
    pub full_token: u64,
    pub full_active_token: Arc<AtomicU64>,
    pub full_loading: bool,
    pub full_error: bool,

    // ---- 界面状态 ----
    pub sidebar_open: bool,
    pub slideshow: bool,
    pub current: Option<usize>,
    /// 缩略图网格当前可见的首行。cpui 的 scroll 状态每帧 retain（不声明即删除），
    /// 幻灯片期间 grid 不渲染会丢滚动位置；这里保存首行，退出时 scroll_to_row 恢复。
    pub grid_scroll_row: usize,
    /// 退出幻灯片后需要恢复滚动位置。
    pub grid_restore_pending: bool,
    /// 恢复分两段：先滚到底让 offset 变大，再滚回目标行才能对齐到顶部。
    /// cpui 的 scroll_to_row 在目标行处于视口下方时对齐底部、上方时对齐顶部；
    /// 退出后 offset=0，直接滚目标会对齐底部，导致顶部偏上 N-1 行。
    pub grid_restore_to_end: bool,
    pub grid_w: f32,
    pub status: String,
    pub waker: Arc<Mutex<Option<Waker>>>,
    /// 首帧自动加载标志（CPUI_FOLDER），只触发一次。
    pub bootstrapped: bool,
}

impl State {
    pub fn new() -> Self {
        let (thumb_cache, thumb_rx) = ThumbnailCache::new(THUMB_MAX_BITMAPS, THUMB_MAX_IN_FLIGHT);
        let thumb_events: Queue<ThumbEvent> = Arc::new(Mutex::new(Vec::new()));
        let waker: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        // 桥接线程：core 的缩略图通知不认识 cpui 的 Waker，这里阻塞收事件并唤醒 UI。
        {
            let queue = thumb_events.clone();
            let wake = waker.clone();
            std::thread::spawn(move || {
                for event in thumb_rx {
                    queue.lock().unwrap().push(event);
                    if let Some(w) = wake.lock().unwrap().as_ref() {
                        w.wake();
                    }
                }
            });
        }
        Self {
            image_paths: Vec::new(),
            filtered: Vec::new(),
            tree: None,
            expanded: HashSet::new(),
            filter: String::new(),
            last_filter: String::new(),
            scan_msgs: Arc::new(Mutex::new(Vec::new())),
            scan_active: false,
            scan_total: 0,
            scan_visited: 0,
            scan_current: String::new(),
            scan_phase: ScanPhase::Idle,
            generation: 0,
            thumb_cache,
            thumb_bitmaps: HashMap::new(),
            thumb_events,
            thumb_requested: HashSet::new(),
            thumb_live: HashSet::new(),
            thumb_recent: VecDeque::new(),
            full_msgs: Arc::new(Mutex::new(Vec::new())),
            full_rgba: None,
            zoom: 1.0,
            pan: (0.0, 0.0),
            dragging: None,
            full_token: 0,
            full_active_token: Arc::new(AtomicU64::new(0)),
            full_loading: false,
            full_error: false,
            sidebar_open: false,
            slideshow: false,
            current: None,
            grid_scroll_row: 0,
            grid_restore_pending: false,
            grid_restore_to_end: false,
            grid_w: 0.0,
            status: "选择文件夹以开始浏览图片".into(),
            waker,
            bootstrapped: false,
        }
    }

    /// 重新计算过滤结果。过滤口径与 Makepad 版一致：路径小写包含查询词。
    pub fn apply_filter(&mut self) {
        let query = self.filter.trim().to_lowercase();
        self.filtered.clear();
        for (idx, path) in self.image_paths.iter().enumerate() {
            let text = path.to_string_lossy().to_lowercase();
            if query.is_empty() || text.contains(&query) {
                self.filtered.push(idx);
            }
        }
        // 当前选中若被过滤掉，退回第一张。
        if let Some(cur) = self.current
            && !self.filtered.contains(&cur)
        {
            self.current = self.filtered.first().copied();
        }
    }

    pub fn num_images(&self) -> usize {
        self.filtered.len()
    }

    /// 当前图片在 `filtered` 中的位置 -> 原始图片索引。
    pub fn current_image_idx(&self) -> Option<usize> {
        self.current.and_then(|c| self.filtered.get(c).copied())
    }

    pub fn navigate(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            self.current = None;
            return;
        }
        let len = self.filtered.len() as isize;
        let next = match self.current {
            Some(c) => (c as isize + delta).rem_euclid(len) as usize,
            None => 0,
        };
        self.current = Some(next);
        self.start_full_load();
    }

    /// 打开过滤结果中的某张图（进入幻灯片）。
    pub fn open_at(&mut self, pos: usize) {
        if pos < self.filtered.len() {
            self.current = Some(pos);
            self.slideshow = true;
            self.start_full_load();
        }
    }

    /// 直接按原始索引打开（文件树点击）。
    pub fn open_image_idx(&mut self, idx: usize) {
        if idx >= self.image_paths.len() {
            return;
        }
        self.current = self.filtered.iter().position(|&i| i == idx);
        if self.current.is_none() {
            // 该图片被过滤掉了：临时清空过滤以显示它。
            self.filter.clear();
            self.apply_filter();
            self.current = self.filtered.iter().position(|&i| i == idx);
        }
        self.slideshow = true;
        self.start_full_load();
    }

    /// 后台解码当前全图；token 防止迟到的旧结果覆盖新图。
    pub fn start_full_load(&mut self) {
        let Some(wake) = self.waker.lock().unwrap().clone() else {
            return;
        };
        let Some(idx) = self.current_image_idx() else {
            self.full_rgba = None;
            self.full_loading = false;
            return;
        };
        // 换图时复位缩放/平移。
        self.zoom = 1.0;
        self.pan = (0.0, 0.0);
        self.dragging = None;
        let path = self.image_paths[idx].clone();
        let generation = self.generation;
        let token = self.full_token.wrapping_add(1);
        self.full_token = token;
        self.full_active_token.store(token, Ordering::SeqCst);
        self.full_loading = true;
        self.full_error = false;
        self.full_rgba = None;

        let msgs = self.full_msgs.clone();
        std::thread::spawn(move || {
            let result = image_loader_core::decode::decode_rgba8_scaled(&path, FULL_MAX_DIM)
                .map(|(w, h, rgba)| (w, h, rgba))
                .map_err(|e| e.to_string());
            msgs.lock().unwrap().push(FullMsg::Done {
                generation,
                token,
                result,
            });
            wake.wake();
        });
    }

    /// 请求一张缩略图（若尚未缓存/在途）。
    pub fn request_thumb(&mut self, idx: usize) {
        if self.thumb_bitmaps.contains_key(&idx) || !self.thumb_requested.insert(idx) {
            return;
        }
        let path = self.image_paths[idx].clone();
        self.thumb_cache.request(idx, path);
    }

    /// 在主线程消费后台消息。即时模式下一帧可能调用 `ui` 两次，
    /// 但 `update` 每次唤醒只跑一次，适合在这里 drain 队列。
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let generation = self.generation;

        // 扫描消息
        let msgs: Vec<ScanMsg> = {
            let mut q = self.scan_msgs.lock().unwrap();
            std::mem::take(&mut *q)
        };
        for msg in msgs {
            if msg.generation() != generation {
                continue;
            }
            changed = true;
            match msg {
                ScanMsg::Started { .. } => {}
                ScanMsg::Counted { total, .. } => {
                    self.scan_total = total;
                    self.scan_phase = ScanPhase::Scanning;
                }
                ScanMsg::Batch {
                    visited,
                    current,
                    found,
                    ..
                } => {
                    self.scan_visited = visited;
                    self.scan_current = current;
                    for (idx, path) in found {
                        if idx == self.image_paths.len() {
                            self.image_paths.push(path);
                        }
                    }
                    self.apply_filter();
                }
                ScanMsg::Done { visited, tree, .. } => {
                    self.scan_visited = visited;
                    self.tree = Some(tree);
                    self.scan_active = false;
                    self.scan_phase = ScanPhase::Idle;
                    self.status = format!("共 {} 张图片", self.image_paths.len());
                }
            }
        }

        // 缩略图完成通知
        let events: Vec<ThumbEvent> = {
            let mut q = self.thumb_events.lock().unwrap();
            std::mem::take(&mut *q)
        };
        for event in events {
            let idx = event.index();
            if event.is_ready()
                && let Some(bitmap) = self.thumb_cache.get(idx)
            {
                let rgba: Arc<[u8]> = bitmap.rgba.as_slice().into();
                if let Some(bmp) =
                    cpui::Bitmap::from_rgba(bitmap.width as u32, bitmap.height as u32, rgba)
                {
                    self.thumb_bitmaps.insert(idx, bmp);
                    changed = true;
                }
            }
        }

        // 全图解码结果
        let fulls: Vec<FullMsg> = {
            let mut q = self.full_msgs.lock().unwrap();
            std::mem::take(&mut *q)
        };
        for msg in fulls {
            let FullMsg::Done {
                generation: g,
                token,
                result,
            } = msg;
            if g != generation || token != self.full_token {
                continue;
            }
            self.full_loading = false;
            match result {
                Ok((w, h, rgba)) => {
                    let rgba: Arc<[u8]> = rgba.into();
                    self.full_rgba = Some((w, h, rgba));
                    self.full_error = false;
                }
                Err(_) => {
                    self.full_rgba = None;
                    self.full_error = true;
                }
            }
            changed = true;
        }
        changed
    }

    /// 关闭文件夹 / 重新选择时清空状态。
    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.image_paths.clear();
        self.filtered.clear();
        self.tree = None;
        self.expanded.clear();
        self.filter.clear();
        self.last_filter.clear();
        self.current = None;
        self.slideshow = false;
        self.sidebar_open = false;
        self.thumb_bitmaps.clear();
        self.thumb_requested.clear();
        self.thumb_live.clear();
        self.thumb_recent.clear();
        self.thumb_cache.clear();
        self.full_rgba = None;
        self.zoom = 1.0;
        self.pan = (0.0, 0.0);
        self.dragging = None;
        self.full_loading = false;
        self.full_error = false;
        self.full_token = self.full_token.wrapping_add(1);
        self.full_active_token
            .store(self.full_token, Ordering::SeqCst);
        self.scan_msgs.lock().unwrap().clear();
        self.full_msgs.lock().unwrap().clear();
    }

    /// 启动后台扫描文件夹。
    pub fn start_scan(&mut self, path: PathBuf) {
        let Some(wake) = self.waker.lock().unwrap().clone() else {
            return;
        };
        self.reset();
        self.scan_active = true;
        self.scan_phase = ScanPhase::Counting;
        self.scan_total = 0;
        self.scan_visited = 0;
        self.scan_current.clear();
        self.status = "正在统计文件数…".into();
        let generation = self.generation;
        let msgs = self.scan_msgs.clone();
        self.scan_msgs
            .lock()
            .unwrap()
            .push(ScanMsg::Started { generation });
        wake.wake();

        std::thread::spawn(move || {
            let total = count_entries(&path);
            msgs.lock()
                .unwrap()
                .push(ScanMsg::Counted { generation, total });
            wake.wake();

            const FLUSH_ENTRIES: usize = 64;
            const FLUSH_INTERVAL: Duration = Duration::from_millis(40);
            let mut found = Vec::new();
            let mut last_flush = Instant::now();
            let mut visited = 0usize;
            let mut current = String::new();
            let flush = |found: &mut Vec<(usize, PathBuf)>,
                         visited: usize,
                         current: &String,
                         msgs: &Queue<ScanMsg>| {
                if found.is_empty() {
                    return;
                }
                msgs.lock().unwrap().push(ScanMsg::Batch {
                    generation,
                    visited,
                    current: current.clone(),
                    found: std::mem::take(found),
                });
                wake.wake();
            };
            let root = scan_directory_streaming(&path, &mut |event| match event {
                ScanEvent::Progress {
                    visited: v,
                    current: c,
                } => {
                    visited = v;
                    current = c;
                    if found.len() >= FLUSH_ENTRIES || last_flush.elapsed() >= FLUSH_INTERVAL {
                        flush(&mut found, visited, &current, &msgs);
                        last_flush = Instant::now();
                    }
                }
                ScanEvent::Found { index, path } => {
                    found.push((index, path));
                    if found.len() >= FLUSH_ENTRIES || last_flush.elapsed() >= FLUSH_INTERVAL {
                        flush(&mut found, visited, &current, &msgs);
                        last_flush = Instant::now();
                    }
                }
            });
            flush(&mut found, visited, &current, &msgs);
            let tree = FileTreeData {
                dir_path: path.clone(),
                root,
            };
            msgs.lock().unwrap().push(ScanMsg::Done {
                generation,
                visited,
                tree,
            });
            wake.wake();
        });
    }
}
