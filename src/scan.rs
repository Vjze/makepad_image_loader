//! 扫描流程：三状态机 + 框架原生的跨线程回传。
//!
//! # 为什么不使用 channel
//!
//! Makepad 自己提供两条跨线程通路，本模块只用它们：
//!
//! | 通路 | 后台入口 | UI 落点 | 语义 | 用途 |
//! |---|---|---|---|---|
//! | action | [`Cx::post_action`] | `MatchEvent::handle_actions` | **带数据**、不会丢 | 回传**总数**（只发一次） |
//! | signal | [`SignalToUI::set_ui_signal`] | `MatchEvent::handle_signal` | **只是闹钟**、不带数据、会合并 | 叫醒 UI 去取**增量** |
//!
//! 两条通路互不相通：action 走 `Event::Actions`，signal 走 `Event::Signal`，
//! 在 `platform/src/event/hal_intake.rs` 里是两处独立消费。
//!
//! [`Cx::post_action`] 是**静态**方法（没有 `&self`），任意线程可调；它产出的是
//! **裸 action**（不是 `WidgetAction`），UI 侧直接 `action.downcast_ref::<ScanTotal>()`。
//!
//! # signal 为什么必须「排队」而不是「单槽」
//!
//! `set_ui_signal()` 内部是 `SIGNALS.raise(UI)` → `swap(true)`：**已经置位时再调
//! 不会产生新的唤醒**（电平触发 + 合并）。所以数据必须放在共享状态里**排队**，
//! 不能写单值槽位 —— 实测单槽覆盖写投递 5000 条只剩最后 1 条，队列则是 5000/5000。
//!
//! # 切文件夹如何丢弃旧结果
//!
//! **每次扫描换一份新的 `Arc<Shared>`**：旧后台任务握着旧 Arc，结果写进没人读的
//! 旧 Arc，天然作废。于是 `generation` 计数与「逐条比对代际」全部不需要了。

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use makepad_widgets::makepad_platform::thread::{Class, SignalToUI};
use makepad_widgets::Cx;

use crate::actions::ScanTotal;
use crate::tree::FileTreeData;

// ---------------------------------------------------------------------------
// 三状态
// ---------------------------------------------------------------------------

/// 扫描三状态。
///
/// - `Start` —— 正在统计图片总数（进度条分母未知，走**不确定态**）
/// - `Scanning` —— 正在逐条扫描（进度条 = 已发现张数 / 总张数）
/// - `Done` —— 扫描结束（"打开文件夹"按钮只在此状态可点）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScanPhase {
    Start,
    Scanning,
    Done,
}

impl ScanPhase {
    /// "打开文件夹"按钮是否可用：只有扫描结束才允许再选下一个文件夹。
    pub fn allows_open_folder(self) -> bool {
        matches!(self, ScanPhase::Done)
    }
}

// ---------------------------------------------------------------------------
// 共享状态
// ---------------------------------------------------------------------------

/// 扫描增量（后台写、UI 读）。
#[derive(Debug, Default)]
pub struct ScanData {
    /// 本轮新发现的图片：原始图片索引 → 路径。UI 侧按顺序追加。
    pub items: Vec<(usize, PathBuf)>,
    /// 已访问的目录项数（次要指标，进度条副标题用）。
    pub visited: usize,
    /// 当前正在处理的目录项名。
    pub current: String,
    /// 扫描结束时的完整目录树（侧栏用）。
    pub tree: Option<FileTreeData>,
}

/// UI 一次取走的扫描增量。
#[derive(Debug, Default)]
pub struct ScanBatch {
    pub items: Vec<(usize, PathBuf)>,
    pub visited: usize,
    pub current: String,
    pub tree: Option<FileTreeData>,
}

/// 缩略图解码结果。
#[derive(Debug)]
pub enum ThumbMsg {
    /// 解码成功：`data` 是 Makepad 纹理要的 ARGB u32 像素。
    Decoded {
        image_idx: usize,
        width: usize,
        height: usize,
        data: Vec<u32>,
    },
    /// 解码失败。必须回传，否则 `thumb_in_flight` / `loaded_image_idxs`
    /// 会永久残留该索引，坏图一多就再也无法加载任何缩略图。
    Failed {
        image_idx: usize,
    },
}

impl ThumbMsg {
    pub fn image_idx(&self) -> usize {
        match self {
            ThumbMsg::Decoded { image_idx, .. } | ThumbMsg::Failed { image_idx, .. } => *image_idx,
        }
    }
}

/// 后台 ↔ UI 的共享状态。
///
/// 锁只保护「推入 / 取走」两个短操作，不跨任何耗时工作。
#[derive(Debug, Default)]
pub struct Shared {
    /// 待 UI 消费的扫描增量。
    pub scan: Mutex<ScanData>,
    /// 待 UI 消费的缩略图解码结果。
    pub thumb: Mutex<VecDeque<ThumbMsg>>,
}

impl Shared {
    /// 推入一张新发现的图片，并叫醒 UI。
    ///
    /// 增量靠 signal 通知：signal 只负责叫醒，数据本身在这里排队。
    pub fn push_item(&self, index: usize, path: PathBuf) {
        self.scan.lock().unwrap().items.push((index, path));
        notify_ui();
    }

    /// 更新进度副标题。**不叫醒 UI**：它每访问一个目录项就会触发一次，
    /// 十万项就是十万次唤醒（＝十万次重绘），太浪费。
    /// UI 被别的原因叫醒时读到的值一定是最新的，字幕照样实时。
    pub fn note_progress(&self, visited: usize, current: &str) {
        let mut data = self.scan.lock().unwrap();
        data.visited = visited;
        data.current = current.to_string();
    }

    /// 扫描结束：写入目录树并叫醒 UI。
    pub fn finish(&self, tree: FileTreeData) {
        self.scan.lock().unwrap().tree = Some(tree);
        notify_ui();
    }

    /// 推入一条缩略图解码结果并叫醒 UI。
    pub fn push_thumb(&self, msg: ThumbMsg) {
        self.thumb.lock().unwrap().push_back(msg);
        notify_ui();
    }

    /// UI 侧取走本轮全部扫描增量。
    pub fn take_scan(&self) -> ScanBatch {
        let mut data = self.scan.lock().unwrap();
        ScanBatch {
            items: std::mem::take(&mut data.items),
            visited: data.visited,
            current: data.current.clone(),
            tree: data.tree.take(),
        }
    }

    /// UI 侧取走全部缩略图解码结果。
    pub fn drain_thumb(&self) -> Vec<ThumbMsg> {
        self.thumb.lock().unwrap().drain(..).collect()
    }
}

/// 唤醒 UI 线程。
///
/// 必须在**写入共享状态之后**调用：signal 是电平触发且合并的，
/// 先 signal 后写会让 UI 醒来时读到空队列。
///
/// 合并本身不是问题 —— UI 醒来后一次 `take_scan` 能取走期间积累的全部结果。
pub fn notify_ui() {
    SignalToUI::set_ui_signal();
}

// ---------------------------------------------------------------------------
// 后台任务
// ---------------------------------------------------------------------------

/// 启动一次扫描。返回 `false` 表示任务池不可用（此时 UI 不应停在"扫描中"）。
///
/// 跑在 Makepad 自带的后台线程池上（`Class::Background`）：CPU 预算会让
/// Background 任务主动给 Interactive/Visible 的活儿让路，所以 UI 不会被阻塞。
pub fn spawn_scan(cx: &Cx, path: PathBuf, shared: Arc<Shared>) -> bool {
    let pool = cx.task_pool();
    match pool.submit(Class::Background, move || run_scan(path, shared)) {
        Ok(handle) => {
            // 结果走共享状态，不需要句柄；主动 detach 让任务继续跑完。
            handle.detach();
            true
        }
        Err(_) => false,
    }
}

/// 扫描主体，跑在后台线程池上。
fn run_scan(path: PathBuf, shared: Arc<Shared>) {
    // ── 阶段一：统计图片总数 ──
    let total = image_loader_core::scanner::count_images(&path);

    // 回传总数：action 通道带数据、不会丢。UI 在 handle_actions 里收到，
    // 负责「Start → Scanning(total>0) / Done(total==0)」的状态迁移。
    Cx::post_action(ScanTotal { total });

    // ── 阶段二：逐条扫描 ──
    // 注意：total == 0 时这里照样跑完，把目录树写回去 —— 侧栏行为与有图时一致。
    let root = image_loader_core::scanner::scan_directory_streaming(&path, &mut |event| {
        match event {
            image_loader_core::scanner::ScanEvent::Found { index, path } => {
                // 逐条写入共享状态 + signal 叫醒 UI（signal 只负责叫醒，数据在这里）
                shared.push_item(index, path);
            }
            image_loader_core::scanner::ScanEvent::Progress { visited, current } => {
                shared.note_progress(visited, &current);
            }
        }
    });

    // 目录树（侧栏用）
    shared.finish(FileTreeData {
        dir_path: path,
        root,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!(
            "mp_scan_{}_{}_{}",
            tag,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    /// 队列语义：逐条写入后一次 `take_scan` 全部取走，中间结果不丢。
    /// 这是单值槽位（覆盖写）做不到的 —— 实测 5000 条只剩最后 1 条。
    #[test]
    fn take_scan_returns_every_queued_item() {
        let shared = Shared::default();
        for i in 0..5000usize {
            shared.push_item(i, PathBuf::from(format!("p{}.png", i)));
        }
        let batch = shared.take_scan();
        assert_eq!(batch.items.len(), 5000);
        for (i, (idx, _)) in batch.items.iter().enumerate() {
            assert_eq!(*idx, i, "顺序必须保持");
        }
        assert!(shared.take_scan().items.is_empty(), "取走后应为空");
    }

    /// 缩略图队列独立于扫描队列，互不干扰。
    #[test]
    fn thumb_queue_is_independent_from_scan_queue() {
        let shared = Shared::default();
        shared.push_item(0, PathBuf::from("a.png"));
        shared.push_thumb(ThumbMsg::Failed { image_idx: 3 });
        assert_eq!(shared.drain_thumb().len(), 1);
        assert_eq!(shared.take_scan().items.len(), 1);
    }

    /// 扫描主体跑完：图片数与 `count_images` 一致，索引连续，目录树到齐。
    ///
    /// 这里直接调 `run_scan` 而不是走 TaskPool —— 单测里不需要线程池，
    /// 也避免依赖 UI 侧的 action 通道。
    #[test]
    fn run_scan_finds_all_images_with_contiguous_indices() {
        let root = temp_dir("run_scan");
        fs::create_dir_all(root.join("sub")).unwrap();
        for i in 0..12 {
            fs::write(root.join(format!("p{}.png", i)), b"x").unwrap();
        }
        for i in 0..5 {
            fs::write(root.join("sub").join(format!("s{}.jpg", i)), b"x").unwrap();
        }
        fs::write(root.join("notes.txt"), b"x").unwrap();

        let shared = Arc::new(Shared::default());
        run_scan(root.clone(), Arc::clone(&shared));

        let batch = shared.take_scan();
        assert_eq!(batch.items.len(), 17);
        for (i, (idx, _)) in batch.items.iter().enumerate() {
            assert_eq!(*idx, i, "index 必须连续，UI 侧靠它直接追加");
        }
        let tree = batch.tree.expect("目录树必须写回共享状态");
        assert_eq!(tree.dir_path, root);
        assert_eq!(
            image_loader_core::scanner::count_images(&root),
            17,
            "count_images 必须与实际发现数一致"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    /// 空目录：没有图片，但目录树照样写回（侧栏保持一致）。
    #[test]
    fn run_scan_on_empty_dir_still_produces_tree() {
        let root = temp_dir("run_scan_empty");
        let shared = Arc::new(Shared::default());
        run_scan(root.clone(), Arc::clone(&shared));

        let batch = shared.take_scan();
        assert!(batch.items.is_empty());
        assert!(batch.tree.is_some(), "0 张也要有目录树");
        assert_eq!(image_loader_core::scanner::count_images(&root), 0);

        fs::remove_dir_all(&root).unwrap();
    }
}
