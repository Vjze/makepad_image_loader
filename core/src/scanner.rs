//! 文件夹扫描与文件树构建（框架无关）。
//!
//! 三个公开入口（`count_entries` / `scan_directory_streaming` / `scan_directory`）
//! 共用同一个 `walk` 实现，保证计数口径、图片索引顺序、符号链接策略完全一致。

use std::collections::HashSet;
use std::fs::DirEntry;
use std::path::{Path, PathBuf};

/// 支持的图片扩展名（小写比较）。
///
/// `.tiff/.tif` 只在 `tiff` feature 启用时纳入扫描——该 feature 默认关闭，
/// 关闭时 `image` crate 不具备 TIFF 解码能力。`.avif` 同理从未在 features 中，
/// 已从列表移除，避免「扫描得到却一定解码失败」。
#[cfg(not(feature = "tiff"))]
pub const IMAGE_EXTS: &[&str] = &[
    ".png", ".jpeg", ".jpg", ".webp", ".pnm", ".ico", ".gif", ".bmp",
];

#[cfg(feature = "tiff")]
pub const IMAGE_EXTS: &[&str] = &[
    ".png", ".jpeg", ".jpg", ".webp", ".pnm", ".ico", ".gif", ".bmp", ".tiff", ".tif",
];

/// 最大递归深度。符号链接一律不跟随，这个上限只作为额外的防御。
pub const MAX_SCAN_DEPTH: usize = 64;

/// 判断文件名是否为图片（大小写不敏感）。
pub fn is_image_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    IMAGE_EXTS.iter().any(|e| lower.ends_with(e))
}

/// 文件树节点。文件夹节点的 `image_idx` 为 `None`，文件节点为 `Some(图片索引)`。
#[derive(Clone, Debug)]
pub struct FileTreeNode {
    pub path: String,
    pub name: String,
    pub image_idx: Option<usize>,
    pub children: Vec<FileTreeNode>,
}

/// 一次扫描的结果：全部图片路径（按发现顺序）+ 目录树。
#[derive(Clone, Debug)]
pub struct FileTreeData {
    pub dir_path: PathBuf,
    pub root: FileTreeNode,
}

/// `scan_directory` 的返回：图片路径列表 + 文件树。
#[derive(Clone, Debug)]
pub struct ScanResult {
    pub image_paths: Vec<PathBuf>,
    pub tree: FileTreeData,
}

/// 流式扫描过程中产生的事件（框架无关，由 UI 层转成自己的消息）。
#[derive(Clone, Debug)]
pub enum ScanEvent {
    /// 已访问的目录项数量、当前正在处理的名字（进度条分子）。
    Progress { visited: usize, current: String },
    /// 发现一张图片：`index` 即原始图片索引，与文件树节点的 `image_idx` 一致。
    Found { index: usize, path: PathBuf },
}

/// 一次遍历的全部累加状态。
struct WalkState {
    visited: usize,
    next_idx: usize,
    images: Vec<PathBuf>,
    /// canonicalize 后的目录集合，兜底防止环（符号链接已被直接跳过）。
    seen_dirs: HashSet<PathBuf>,
}

impl WalkState {
    fn new() -> Self {
        Self {
            visited: 0,
            next_idx: 0,
            images: Vec::new(),
            seen_dirs: HashSet::new(),
        }
    }
}

/// 是否应该递归进入该目录。符号链接（Windows junction 也是 symlink）一律不跟随，
/// 这是防止环 / junction 无限递归的关键：`Path::is_dir()` 会跟随链接，不能用于判断。
fn should_descend(dir: &Path, depth: usize, state: &mut WalkState) -> bool {
    if depth >= MAX_SCAN_DEPTH {
        return false;
    }
    match std::fs::canonicalize(dir) {
        Ok(canon) => state.seen_dirs.insert(canon),
        // 无法解析的目录交给 read_dir 处理（失败时自然得到空节点）。
        Err(_) => true,
    }
}

fn dir_node(dir: &Path, children: Vec<FileTreeNode>) -> FileTreeNode {
    FileTreeNode {
        path: dir.to_string_lossy().to_string(),
        name: dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "root".to_string()),
        image_idx: None,
        children,
    }
}

/// 唯一的遍历实现。`emit` 为 `None` 时只收集，不产生事件。
fn walk(
    dir: &Path,
    depth: usize,
    state: &mut WalkState,
    emit: &mut Option<&mut dyn FnMut(ScanEvent)>,
) -> FileTreeNode {
    let mut children = Vec::new();
    if !should_descend(dir, depth, state) {
        return dir_node(dir, children);
    }

    let Ok(rd) = std::fs::read_dir(dir) else {
        return dir_node(dir, children);
    };
    // 和以前一样忽略单条目录项的读取错误，但不再对符号链接调用 is_dir()/is_file()
    // （两者都会跟随链接）。
    let mut entries: Vec<(String, DirEntry)> = rd
        .filter_map(Result::ok)
        .map(|e| (e.file_name().to_string_lossy().to_string(), e))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, entry) in entries {
        state.visited += 1;
        if let Some(emit) = emit.as_deref_mut() {
            emit(ScanEvent::Progress {
                visited: state.visited,
                current: name.clone(),
            });
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        // 关键：不跟随符号链接，既不递归也不当作普通图片。
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            children.push(walk(&p, depth + 1, state, emit));
        } else if ft.is_file() && is_image_file(&name) {
            let image_idx = state.next_idx;
            state.next_idx += 1;
            if let Some(emit) = emit.as_deref_mut() {
                emit(ScanEvent::Found {
                    index: image_idx,
                    path: p.clone(),
                });
            }
            state.images.push(p.clone());
            children.push(FileTreeNode {
                path: p.to_string_lossy().to_string(),
                name,
                image_idx: Some(image_idx),
                children: Vec::new(),
            });
        }
    }
    dir_node(dir, children)
}

/// 递归统计目录项总数，用作进度条分母。只列目录、不读文件内容，
/// 因此比解码/扫描本身便宜得多；统计口径与 `scan_directory_streaming`
/// 的 `visited` 完全一致（每个目录项计 1，子目录再递归累计）。
pub fn count_entries(dir_path: &Path) -> usize {
    let mut state = WalkState::new();
    let _ = walk(dir_path, 0, &mut state, &mut None);
    state.visited
}

/// 递归统计**图片文件**总数，用作进度条分母。
///
/// 与 [`count_entries`] 走同一套 `walk`，只是口径不同：
/// - `count_entries` 数的是**目录项**（文件 + 子目录），对应「访问了多少项」；
/// - `count_images` 数的是**图片张数**，对应「一共能看到多少张图」。
///
/// UI 层要的是后者：进度条分子是「已发现的图片张数」，分母必须是图片张数，
/// 否则「已发现 == 总数」永远不成立（目录里的非图片文件会让分母偏大）。
///
/// 同样只列目录、不读文件内容，因此比解码便宜得多。
pub fn count_images(dir_path: &Path) -> usize {
    let mut state = WalkState::new();
    let _ = walk(dir_path, 0, &mut state, &mut None);
    state.next_idx
}

/// 流式递归扫描：每访问一个目录项回调一次 [`ScanEvent::Progress`]，每发现一张
/// 图片回调一次 [`ScanEvent::Found`]，最后返回构建好的目录树。
///
/// UI 层可以一边收 `Found` 一边往缩略图列表里追加（边读边写），同时用
/// `Progress` 驱动进度条，避免「一次性全量扫描完才刷新」造成的长时间无响应。
pub fn scan_directory_streaming(
    dir_path: &Path,
    emit: &mut dyn FnMut(ScanEvent),
) -> FileTreeNode {
    let mut state = WalkState::new();
    let mut emitter = Some(emit);
    walk(dir_path, 0, &mut state, &mut emitter)
}

/// 递归扫描目录，返回所有图片路径与文件树。
///
/// `image_paths` 的顺序即为「原始图片索引」(`image_idx`) 的语义，UI 层过滤/翻页都基于它。
/// 与流式版本共用同一个 `walk`，因此两者的索引顺序与树结构完全一致。
pub fn scan_directory(dir_path: &Path) -> ScanResult {
    let mut state = WalkState::new();
    let root = walk(dir_path, 0, &mut state, &mut None);
    ScanResult {
        image_paths: state.images,
        tree: FileTreeData {
            dir_path: dir_path.to_path_buf(),
            root,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_directory_and_streaming_agree_on_indices_and_tree() {
        let root = std::env::temp_dir().join("image_loader_core_scan_agreement_4f81");
        let sub = root.join("sub");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(root.join("B.png"), b"x").unwrap();
        std::fs::write(root.join("A.jpg"), b"x").unwrap();
        std::fs::write(sub.join("C.gif"), b"x").unwrap();

        let mut found = Vec::new();
        let mut progress = 0;
        let tree = scan_directory_streaming(&root, &mut |event| match event {
            ScanEvent::Found { index, path } => found.push((index, path)),
            ScanEvent::Progress { visited, .. } => progress = visited,
        });
        let full = scan_directory(&root);
        assert_eq!(full.image_paths, found.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
        assert_eq!(full.tree.root.children.len(), tree.children.len());
        assert_eq!(count_entries(&root), progress);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_directory_is_not_followed() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join("image_loader_core_scan_symlink_9c22");
        let real = root.join("real");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("loop.png"), b"x").unwrap();
        symlink(&real, root.join("alias")).unwrap();

        let scan = scan_directory(&root);
        assert_eq!(scan.image_paths.len(), 1, "symlink must not duplicate the image");
        assert_eq!(count_entries(&root), 2, "1 real dir + 1 image; alias counted but not followed");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `count_images` 必须与流式扫描发现的图片张数严格一致：
    /// 进度条分子是「已发现张数」，分母是 `count_images`，两者口径必须相同，
    /// 否则「已发现 == 总数」永远不成立。
    #[test]
    fn count_images_matches_streaming_scan() {
        let root = std::env::temp_dir().join("image_loader_core_count_images_5d3a");
        let sub = root.join("sub");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&sub).unwrap();
        for i in 0..7 {
            std::fs::write(root.join(format!("p{}.png", i)), b"x").unwrap();
        }
        for i in 0..3 {
            std::fs::write(sub.join(format!("s{}.jpg", i)), b"x").unwrap();
        }
        // 非图片文件：计入 count_entries，但不计入 count_images。
        std::fs::write(root.join("notes.txt"), b"x").unwrap();
        std::fs::write(sub.join("readme.md"), b"x").unwrap();

        let mut found = 0usize;
        let mut last_index: Option<usize> = None;
        scan_directory_streaming(&root, &mut |event| {
            if let ScanEvent::Found { index, .. } = event {
                let expected = match last_index {
                    Some(i) => i + 1,
                    None => 0,
                };
                assert_eq!(expected, index, "index 必须连续");
                last_index = Some(index);
                found += 1;
            }
        });

        assert_eq!(count_images(&root), found, "count_images 必须等于实际发现的图片数");
        assert_eq!(count_images(&root), 10);
        assert!(
            count_entries(&root) > count_images(&root),
            "目录项数应当多于图片数（存在非图片文件）"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 空目录：两张数都是 0 —— UI 侧据此直接跳到 Done 状态。
    #[test]
    fn count_images_on_empty_dir_is_zero() {
        let root = std::env::temp_dir().join("image_loader_core_count_images_empty_7b2e");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(count_images(&root), 0);
        assert_eq!(count_entries(&root), 0);
        let _ = std::fs::remove_dir_all(&root);
    }
}
