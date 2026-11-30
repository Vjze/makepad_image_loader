//! 共享缩略图缓存（框架无关）。
//!
//! 负责：后台线程解码 + 盒式下采样、在途任务上限与排队、LRU 淘汰、失败负缓存、
//! 文件夹代际（generation）丢弃。缓存只保存 **解码后的 RGBA8 位图**，不触及任何 GPU
//! 资源；各 UI 自行把位图上传到自己的纹理 / `ImageData`。
//!
//! 典型用法：
//! - `ThumbnailCache::new(...)` 拿到 `(cache, ready_rx)`；`ready_rx` 收到
//!   [`ThumbEvent::Ready`] / [`ThumbEvent::Failed`]，调用方据此触发 UI 重绘。
//! - 切换文件夹时 `cache.clear()`（它同时递增代际，使旧文件夹的在途结果自动作废）。
//! - 渲染某卡片时：`if cache.contains(idx) { 上传 } else { cache.request(idx, path) }`。
//!   `request` 对已缓存 / 在途 / 已失败索引幂等返回；超在途上限时**排队**而不是丢弃。

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use crate::decode::decode_rgba8_scaled;
use crate::thumbnail::THUMB_MAX_DIM;

/// 一张已解码的缩略图（RGBA8）。
#[derive(Clone)]
pub struct ThumbBitmap {
    pub width: usize,
    pub height: usize,
    /// 用 `Arc<Vec<u8>>` 而不是 `Arc<[u8]>`：后者是 unsized，无法 `try_unwrap`
    /// 零拷贝取回缓冲区。deref 到 `&[u8]` 的调用方写法不变。
    pub rgba: Arc<Vec<u8>>,
}

/// 后台缩略图任务的完成通知。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbEvent {
    /// 解码成功，位图已入缓存，可以 `get` / `take_rgba`。
    Ready(usize),
    /// 解码失败。索引进入负缓存，后续 `request` 不再重试，直到换文件夹或 `invalidate`。
    Failed(usize),
}

impl ThumbEvent {
    pub fn index(&self) -> usize {
        match self {
            ThumbEvent::Ready(i) | ThumbEvent::Failed(i) => *i,
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(self, ThumbEvent::Ready(_))
    }
}

/// `request` 的结果，便于调用方区分「已缓存 / 在途 / 排队 / 失败短路」。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestOutcome {
    Cached,
    InFlight,
    AlreadyFailed,
    Started,
    Queued,
}

/// 单一锁保护的全部可变状态。
///
/// 之前拆成 5 个独立 Mutex，锁顺序靠注释维护，且「先移 in-flight 再落库」的窗口
/// 会让同一个索引被重复解码、在 `order` 里留下重复项。合并后所有状态转换原子化。
struct Inner {
    bitmaps: HashMap<usize, ThumbBitmap>,
    order: VecDeque<usize>,
    /// index -> 发起该任务时的代际。只有代际匹配的线程才能清除该标记，
    /// 避免换文件夹后旧线程误清新任务的状态。
    in_flight: HashMap<usize, u64>,
    /// 超过在途上限时的等待队列：(index, path, 发起代际)。代际过期会直接丢弃。
    pending: VecDeque<(usize, PathBuf, u64)>,
    /// 解码失败的索引（负缓存），避免坏图在每次视图重建时反复触发后台解码。
    failed: HashSet<usize>,
    generation: u64,
    notify: Option<Sender<ThumbEvent>>,
}

impl Inner {
    /// 从队列里补足在途槽位，返回需要启动的后台任务。
    fn take_ready_tasks(&mut self, max_in_flight: usize) -> Vec<(usize, PathBuf, u64)> {
        let mut tasks = Vec::new();
        while self.in_flight.len() < max_in_flight {
            let Some((index, path, task_gen)) = self.pending.pop_front() else {
                break;
            };
            // 换文件夹后旧代际的排队请求直接作废。
            if task_gen != self.generation
                || self.bitmaps.contains_key(&index)
                || self.in_flight.contains_key(&index)
                || self.failed.contains(&index)
            {
                continue;
            }
            self.in_flight.insert(index, task_gen);
            tasks.push((index, path, task_gen));
        }
        tasks
    }

    /// 落库并按 LRU 淘汰。`order` 先去重再入队，避免重复索引挤掉别的位图。
    fn insert_bitmap(&mut self, index: usize, bitmap: ThumbBitmap, max_bitmaps: usize) {
        self.failed.remove(&index);
        self.bitmaps.insert(index, bitmap);
        self.order.retain(|i| *i != index);
        self.order.push_back(index);
        while self.bitmaps.len() > max_bitmaps {
            if let Some(victim) = self.order.pop_front() {
                self.bitmaps.remove(&victim);
            } else {
                break;
            }
        }
    }
}

/// 共享缩略图缓存。
pub struct ThumbnailCache {
    max_bitmaps: usize,
    max_in_flight: usize,
    inner: Mutex<Inner>,
}

impl ThumbnailCache {
    /// 创建缓存，返回 `(cache, ready_rx)`。
    ///
    /// `ready_rx` 收到每个任务的成功 / 失败通知；调用方据此触发 UI 重绘。
    pub fn new(max_bitmaps: usize, max_in_flight: usize) -> (Arc<Self>, Receiver<ThumbEvent>) {
        let (tx, rx) = channel();
        let cache = Arc::new(Self {
            max_bitmaps,
            max_in_flight: max_in_flight.max(1),
            inner: Mutex::new(Inner {
                bitmaps: HashMap::new(),
                order: VecDeque::new(),
                in_flight: HashMap::new(),
                pending: VecDeque::new(),
                failed: HashSet::new(),
                generation: 0,
                notify: Some(tx),
            }),
        });
        (cache, rx)
    }

    /// mutex 中毒时不放弃整个缓存：取回内部数据继续工作。
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 当前代际。
    pub fn generation(&self) -> u64 {
        self.lock().generation
    }

    /// 递增代际，使旧文件夹遗留的后台结果在回传时被丢弃。
    pub fn bump_generation(&self) -> u64 {
        let mut inner = self.lock();
        inner.generation = inner.generation.wrapping_add(1);
        inner.generation
    }

    pub fn set_generation(&self, g: u64) {
        self.lock().generation = g;
    }

    /// 清空位图、在途标记、排队任务和失败记录，并**递增代际**（旧线程的结果自动作废）。
    /// 切换 / 关闭文件夹只需调用本方法，不必再手动 `bump_generation()`。
    pub fn clear(&self) {
        let mut inner = self.lock();
        inner.bitmaps.clear();
        inner.order.clear();
        inner.in_flight.clear();
        inner.pending.clear();
        inner.failed.clear();
        inner.generation = inner.generation.wrapping_add(1);
    }

    /// 是否已有该索引的位图。
    pub fn contains(&self, index: usize) -> bool {
        self.lock().bitmaps.contains_key(&index)
    }

    /// 该索引是否正在解码中。
    pub fn is_inflight(&self, index: usize) -> bool {
        self.lock().in_flight.contains_key(&index)
    }

    /// 该索引是否因解码失败进入负缓存。
    pub fn is_failed(&self, index: usize) -> bool {
        self.lock().failed.contains(&index)
    }

    /// 是否已有位图、正在解码、已排队等待或已失败——总之无需再次请求。
    pub fn is_known(&self, index: usize) -> bool {
        let inner = self.lock();
        inner.bitmaps.contains_key(&index)
            || inner.in_flight.contains_key(&index)
            || inner.failed.contains(&index)
            || inner.pending.iter().any(|(i, _, _)| *i == index)
    }

    /// 清除失败标记，允许对同一索引重新发起解码（例如用户修复了文件）。
    pub fn invalidate(&self, index: usize) {
        self.lock().failed.remove(&index);
    }

    /// 取出已解码位图（克隆，内部引用计数，开销很小）。
    pub fn get(&self, index: usize) -> Option<ThumbBitmap> {
        self.lock().bitmaps.get(&index).cloned()
    }

    /// 取出并**移除**已解码位图，尽量零拷贝地把像素转成 `Vec<u8>`。
    ///
    /// 给 Rune 这类「自己维护可见行像素」的 UI 用：它把数据交给 `Pixels` 后，
    /// 缓存里不需要再常驻第二份 RGBA。没有其他人持有这份像素时
    /// `Arc::try_unwrap` 命中，`Vec<u8>` 是零拷贝取回。
    pub fn take_rgba(&self, index: usize) -> Option<(usize, usize, Vec<u8>)> {
        let mut inner = self.lock();
        let bitmap = inner.bitmaps.remove(&index)?;
        // order 里可能还留着这个索引，顺手清掉，避免反复请求时队列无限增长。
        inner.order.retain(|i| *i != index);
        let rgba = match Arc::try_unwrap(bitmap.rgba) {
            Ok(owned) => owned,
            Err(shared) => shared.as_ref().clone(),
        };
        Some((bitmap.width, bitmap.height, rgba))
    }

    /// 把一份已解码位图放回 LRU（不触发 ready 通知，避免唤醒循环）。
    ///
    /// UI 收到 ready 时若该图已滚出视口，就把数据退回来而不是丢掉：
    /// 滚回时可以直接取用，不必重新解码，也不会出现空白卡片。
    pub fn put_rgba(&self, index: usize, width: usize, height: usize, rgba: Vec<u8>) {
        let bitmap = ThumbBitmap {
            width,
            height,
            rgba: Arc::new(rgba),
        };
        let mut inner = self.lock();
        inner.insert_bitmap(index, bitmap, self.max_bitmaps);
    }

    /// 请求解码某索引。
    ///
    /// 已缓存 / 在途 / 排队 / 已失败时幂等返回；在途槽位未满则立即启动后台任务，
    /// 否则**排队**，槽位空出后自动补发——不会因为瞬时并发而永久丢失请求。
    pub fn request(self: &Arc<Self>, index: usize, path: PathBuf) -> RequestOutcome {
        let mut inner = self.lock();
        if inner.bitmaps.contains_key(&index) {
            return RequestOutcome::Cached;
        }
        if inner.failed.contains(&index) {
            return RequestOutcome::AlreadyFailed;
        }
        if inner.in_flight.contains_key(&index) {
            return RequestOutcome::InFlight;
        }
        if inner.pending.iter().any(|(i, _, _)| *i == index) {
            return RequestOutcome::InFlight;
        }
        let generation = inner.generation;
        if inner.in_flight.len() < self.max_in_flight {
            inner.in_flight.insert(index, generation);
            Self::spawn_decode(self, index, path, generation);
            RequestOutcome::Started
        } else {
            inner.pending.push_back((index, path, generation));
            RequestOutcome::Queued
        }
    }

    fn spawn_decode(cache: &Arc<Self>, index: usize, path: PathBuf, generation: u64) {
        let cache = Arc::clone(cache);
        thread::spawn(move || cache.decode_task(index, path, generation));
    }

    fn decode_task(self: Arc<Self>, index: usize, path: PathBuf, generation: u64) {
        // 解码时就缩到 THUMB_MAX_DIM，不再先物化全尺寸 RGBA8 再下采样。
        let result = decode_rgba8_scaled(&path, THUMB_MAX_DIM as u32).ok();

        let (event, tasks) = {
            let mut inner = self.lock();
            // 只有属于本代际的在途标记才由本线程清除。换文件夹后旧线程不能误清
            // 同索引的新任务，也不能把旧位图写进新文件夹的缓存。
            if inner.in_flight.get(&index).copied() == Some(generation) {
                inner.in_flight.remove(&index);
            }
            let stale = inner.generation != generation;
            let event = if stale {
                None
            } else {
                match result {
                    Some((w, h, rgba)) => {
                        let bitmap = ThumbBitmap {
                            width: w as usize,
                            height: h as usize,
                            rgba: Arc::new(rgba),
                        };
                        inner.insert_bitmap(index, bitmap, self.max_bitmaps);
                        Some(ThumbEvent::Ready(index))
                    }
                    None => {
                        // 负缓存 + 失败通知：坏图不会再被每次视图重建反复解码。
                        inner.failed.insert(index);
                        Some(ThumbEvent::Failed(index))
                    }
                }
            };
            let tasks = inner.take_ready_tasks(self.max_in_flight);
            (event, tasks)
        };

        if let Some(event) = event {
            if let Some(tx) = self.lock().notify.as_ref() {
                let _ = tx.send(event);
            }
        }
        for (next_index, next_path, task_gen) in tasks {
            Self::spawn_decode(&self, next_index, next_path, task_gen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn seed(cache: &ThumbnailCache, index: usize, rgba: Vec<u8>) -> *const u8 {
        let bitmap = ThumbBitmap {
            width: 2,
            height: 1,
            rgba: Arc::new(rgba),
        };
        let ptr = bitmap.rgba.as_ptr();
        let mut inner = cache.lock();
        inner.bitmaps.insert(index, bitmap);
        inner.order.push_back(index);
        ptr
    }

    fn tiny_png(name: &str) -> PathBuf {
        use image::{DynamicImage, RgbaImage};
        let path = std::env::temp_dir().join(name);
        let img = DynamicImage::ImageRgba8(RgbaImage::from_fn(4, 3, |x, y| {
            image::Rgba([x as u8 * 20, y as u8 * 20, 128, 255])
        }));
        img.save(&path).expect("write temp png");
        path
    }

    #[test]
    fn take_rgba_moves_the_buffer_without_copying_when_unshared() {
        let (cache, _rx) = ThumbnailCache::new(8, 2);
        let data = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
        let ptr = seed(&cache, 7, data.clone());

        let (w, h, got) = cache.take_rgba(7).expect("bitmap should be delivered");
        assert_eq!((w, h), (2, 1));
        assert_eq!(got, data);
        assert_eq!(got.as_ptr(), ptr, "unshared bitmap must be moved, not copied");
        assert!(cache.take_rgba(7).is_none(), "delivery removes the cached copy");
        assert!(cache.lock().order.is_empty(), "LRU order is cleaned");
    }

    #[test]
    fn take_rgba_falls_back_to_a_copy_when_the_bitmap_is_shared() {
        let (cache, _rx) = ThumbnailCache::new(8, 2);
        let ptr = seed(&cache, 3, vec![9u8; 8]);
        let shared = cache.get(3).expect("seeded");
        assert!(Arc::strong_count(&shared.rgba) > 1);

        let (w, h, got) = cache.take_rgba(3).expect("bitmap should be delivered");
        assert_eq!((w, h), (2, 1));
        assert_eq!(got, vec![9u8; 8]);
        assert_ne!(got.as_ptr(), ptr, "shared bitmap has to be cloned");
    }

    #[test]
    fn failure_notifies_once_and_enters_negative_cache() {
        let (cache, rx) = ThumbnailCache::new(8, 4);
        let missing = std::env::temp_dir().join("image_loader_core_missing_thumb_9d2f.png");
        let _ = std::fs::remove_file(&missing);

        assert_eq!(
            cache.request(0, missing.clone()),
            RequestOutcome::Started
        );
        let event = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("failure notification");
        assert_eq!(event, ThumbEvent::Failed(0));
        assert_eq!(event.index(), 0);
        assert!(!event.is_ready());
        assert!(cache.is_failed(0));
        assert_eq!(cache.request(0, missing), RequestOutcome::AlreadyFailed);

        // clear() 清掉负缓存并递增代际，允许重试。
        let old_gen = cache.generation();
        cache.clear();
        assert_eq!(cache.generation(), old_gen.wrapping_add(1));
        assert!(!cache.is_failed(0));
    }

    #[test]
    fn requests_beyond_in_flight_limit_are_queued_and_finish() {
        let (cache, rx) = ThumbnailCache::new(8, 1);
        let path = tiny_png("image_loader_core_cache_queue.png");

        // 第一个任务先占住唯一的槽位；其余 5 个必须排队而不是被丢弃。
        assert_eq!(cache.request(0, path.clone()), RequestOutcome::Started);
        for i in 1..6 {
            assert_eq!(
                cache.request(i, path.clone()),
                RequestOutcome::Queued,
                "request {i} should be queued"
            );
        }
        let mut seen = HashSet::new();
        while seen.len() < 6 {
            let event = rx
                .recv_timeout(Duration::from_secs(10))
                .expect("queued thumbnails must finish");
            assert!(event.is_ready(), "unexpected failure: {event:?}");
            seen.insert(event.index());
        }
        for i in 0..6 {
            assert!(cache.contains(i), "index {i} must be cached");
            assert!(!cache.is_inflight(i));
        }
        let order = cache.lock().order.clone();
        let unique: HashSet<_> = order.iter().copied().collect();
        assert_eq!(order.len(), unique.len(), "LRU order must not contain duplicates");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn stale_generation_result_is_discarded_without_notifying() {
        let (cache, rx) = ThumbnailCache::new(8, 2);
        let path = tiny_png("image_loader_core_cache_stale.png");
        assert_eq!(cache.request(0, path.clone()), RequestOutcome::Started);
        // 模拟切换文件夹：旧线程解码完成后应静默丢弃结果。
        cache.clear();
        assert!(rx.recv_timeout(Duration::from_millis(600)).is_err());
        assert!(!cache.contains(0));
        let _ = std::fs::remove_file(&path);
    }
}
