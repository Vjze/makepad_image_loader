//! cpui 版界面：一比一复刻 Makepad 版图片加载器。
//!
//! 布局：工具栏（打开文件夹 / 共 N 张 / 幻灯片模式 / 侧栏开关）+ 扫描进度条 +
//! 左侧文件树 + 右侧缩略图网格；幻灯片模式覆盖主内容区。

use cpui::{FileDialog, IconName, Key, Ui};

use crate::state::{ScanPhase, State};

/// 主渲染入口：工具栏 + 进度条 + 主体（侧栏 + 网格 / 幻灯片）。
pub fn render(ui: &mut Ui<'_>, state: &mut State) {
    toolbar(ui, state);
    scan_bar(ui, state);
    if state.slideshow {
        ui.column().fill().children(|ui| slideshow(ui, state));
    } else {
        ui.row().fill().children(|ui| {
            sidebar(ui, state);
            ui.column().fill().children(|ui| grid(ui, state));
        });
    }
}

/// 左侧文件树宽度。
const SIDEBAR_W: f32 = 220.0;
/// 缩略图卡片边长。
const THUMB: f32 = 96.0;
/// 卡片的目标宽度（含 card 内边距）；仅用于推算列数，实际宽度按可用宽度均分。
/// 取 168 而非 176：加上左右 padding 后，侧栏展开的窄主区仍能放下 3 列。
const CARD_W: f32 = 168.0;
/// 卡片之间的水平间距（与 row 的 gap_x 保持一致）。
const CARD_GAP: f32 = 12.0;
/// 网格左右内边距：让左右留白对称，而不是把余量全堆在右侧。
const GRID_PAD: f32 = 12.0;
/// 卡片最小宽度：card padding(16×2) + 缩略图 + 一点余量，再窄图片就放不下了。
const MIN_CARD_W: f32 = THUMB + 40.0;
/// 行高：card 上下内边距(16×2) + 缩略图 + gap(12) + 文件名(18) + 行间距。
const ROW_H: f32 = THUMB + 16.0 * 2.0 + 12.0 + 22.0 + 8.0;

fn toolbar(ui: &mut Ui<'_>, state: &mut State) {
    let mut filter_changed = false;
    ui.row().w_fill().px(12).py(8).gap(10).children(|ui| {
        // 侧栏开关（仅当有文件树时可用）
        let toggle = ui
            .button("☰")
            .small()
            .tooltip("显示/隐藏文件列表")
            .disabled(state.tree.is_none());
        if toggle.clicked() {
            state.sidebar_open = !state.sidebar_open;
        }

        if ui.button("打开文件夹").primary().clicked() {
            ui.show_file_dialog("folder", FileDialog::open_folder());
        }
        if ui.button("关闭文件夹").clicked() {
            state.reset();
        }

        let count = state.image_paths.len();
        ui.text(format_args!("共: {count}张")).muted();
        if state.filtered.len() != count {
            ui.text(format_args!("显示 {} 张", state.filtered.len()))
                .muted();
        }
        // 过滤输入框：与 Makepad 版 filter_image_paths 行为一致。
        filter_changed = ui
            .text_input(&mut state.filter)
            .placeholder("过滤文件名…")
            .w(200)
            .changed();

        ui.spacer();
        if state.slideshow {
            if ui.button("退出幻灯片").clicked() {
                state.slideshow = false;
                state.grid_restore_pending = true;
                state.grid_restore_to_end = true;
            }
        } else if ui.button("幻灯片模式").clicked() {
            state.slideshow = true;
            if state.current.is_none() && !state.filtered.is_empty() {
                state.current = Some(0);
            }
            state.start_full_load();
        }
    });

    if filter_changed {
        state.apply_filter();
    }

    // 文件对话框结果
    if let Some(paths) = ui.file_dialog_result("folder")
        && let Some(path) = paths.first()
    {
        let path = path.clone();
        state.start_scan(path);
    }
}

/// 扫描进度条：扫描期间显示。
fn scan_bar(ui: &mut Ui<'_>, state: &State) {
    if !state.scan_active {
        return;
    }
    ui.row().w_fill().px(14).py(6).gap(8).children(|ui| {
        ui.spinner();
        let label = match state.scan_phase {
            ScanPhase::Counting => "正在统计文件数…".to_string(),
            ScanPhase::Scanning => format!("正在扫描: {}", state.scan_current),
            ScanPhase::Idle => String::new(),
        };
        ui.text(label).muted();
        ui.spacer();
        if state.scan_total > 0 {
            let pct = state.scan_visited * 100 / state.scan_total;
            ui.progress(pct as f64 / 100.0).w(180);
            ui.text(format_args!("{pct}%")).muted().w(44);
        } else {
            ui.text("统计中…").muted();
        }
    });
}

/// 文件树侧栏。
fn sidebar(ui: &mut Ui<'_>, state: &mut State) {
    if !state.sidebar_open {
        return;
    }
    let Some(tree) = state.tree.clone() else {
        return;
    };
    ui.column()
        .w(SIDEBAR_W)
        .h_fill()
        .px(10)
        .py(8)
        .children(|ui| {
            ui.heading("文件列表");
            ui.scroll().fill().children(|ui| {
                let mut selected: Option<String> = None;
                let mut picked: Option<usize> = None;
                ui.tree(&mut selected).children(|tree_ui| {
                    draw_node(tree_ui, &tree.root, &mut picked);
                });
                if let Some(idx) = picked {
                    state.open_image_idx(idx);
                }
            });
        });
}

fn draw_node(
    tree: &mut cpui::TreeUi<'_, '_, String>,
    node: &image_loader_core::scanner::FileTreeNode,
    picked: &mut Option<usize>,
) {
    let label = node.name.clone();
    if let Some(idx) = node.image_idx {
        if tree
            .item(node.path.clone(), label)
            .icon(IconName::Image)
            .show()
            .clicked()
        {
            *picked = Some(idx);
        }
    } else {
        tree.item(node.path.clone(), label)
            .icon(IconName::Folder)
            .children(|tree| {
                for child in &node.children {
                    draw_node(tree, child, picked);
                }
            });
    }
}

/// 缩略图网格：虚拟列表，只构建可见行。
fn grid(ui: &mut Ui<'_>, state: &mut State) {
    // 不能用 available_width()：侧栏展开那一帧它返回的还是旧测量值（未扣侧栏），
    // 会按过宽的列数布局导致右侧溢出。window_size() 是当前帧的确定值，
    // 直接减去侧栏宽度即可得到主内容区的真实宽度。
    let (window_w, _) = ui.window_size();
    let sidebar_w = if state.sidebar_open && state.tree.is_some() {
        SIDEBAR_W
    } else {
        0.0
    };
    let w = (window_w - sidebar_w).max(MIN_CARD_W);
    state.grid_w = w;
    // 与 cpui `Style::grid(column_min)` 的布局口径一致：
    //   cols = floor((inner + gap) / (column_min + gap))
    // 不能再像以前那样只减 8px——那既没算卡片间距，也没算右侧滚动条，
    // 导致窗口一窄列数偏多，最右一整列被裁掉。
    // 先扣掉左右对称的 padding，剩下的才是卡片实际可占用的宽度。
    let inner = (w - GRID_PAD * 2.0).max(MIN_CARD_W);
    let cols = ((inner + CARD_GAP) / (CARD_W + CARD_GAP)).floor() as usize;
    let cols = cols.clamp(1, 12);
    // 实际列宽按可用宽度均分，窗口变窄时卡片跟着缩，永远铺满但不溢出。
    // 用上一帧的可用宽度即可，即时模式下一帧就会收敛。
    let card_w = ((inner - CARD_GAP * (cols - 1) as f32) / cols as f32).max(MIN_CARD_W);
    let rows = state.num_images().div_ceil(cols);

    if rows == 0 {
        ui.column().fill().center().gap(8).children(|ui| {
            ui.heading("没有图片");
            ui.text("点击「打开文件夹」选择包含图片的目录").muted();
        });
        return;
    }

    let mut clicked: Option<usize> = None;
    // 捕获当前可见的首行，供退出幻灯片后恢复。恢复帧不能覆盖待恢复值。
    let mut first_visible: Option<usize> = None;
    let restoring = state.grid_restore_pending;
    let list = ui.list(rows).row_height(ROW_H).fill().show(|ui, row| {
        if first_visible.is_none() {
            first_visible = Some(row);
        }
        ui.row()
            .w_fill()
            .px(GRID_PAD)
            .gap_x(CARD_GAP)
            .gap_y(8)
            .children(|ui| {
                for col in 0..cols {
                    let pos = row * cols + col;
                    if pos >= state.filtered.len() {
                        break;
                    }
                    let idx = state.filtered[pos];
                    // 请求缩略图（幂等）
                    state.request_thumb(idx);

                    let name = state
                        .image_paths
                        .get(idx)
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();

                    // 用 card 包裹：图片在上、文件名在下，两者在卡片内水平居中。
                    ui.card().w(card_w).gap(8).children(|ui| {
                        ui.column().w_fill().items_center().gap(8).children(|ui| {
                            ui.container(cpui::Style::column().w(THUMB).h(THUMB).center())
                                .children(|ui| {
                                    if let Some(bmp) = state.thumb_bitmaps.get(&idx).cloned() {
                                        if ui.image(&bmp).size(THUMB, THUMB).clicked() {
                                            clicked = Some(pos);
                                        }
                                    } else {
                                        ui.spinner();
                                    }
                                });
                            ui.text(name).text_sm();
                        });
                    });
                }
            });
    });
    if let Some(row) = first_visible
        && !restoring
    {
        state.grid_scroll_row = row;
    }
    if restoring {
        // scroll_to_row 的语义是"刚好露出该行"：目标在视口下方时对齐到底部，
        // 在上方时才对齐到顶部。退出后 offset=0，直接滚目标行会对齐底部，
        // 顶部就比记录值偏上 N-1 行。所以分两段：先把 offset 推到最后
        // （此时目标行位于视口上方），下一帧再滚回目标即精确对齐顶部。
        if state.grid_restore_to_end {
            ui.scroll_to_row(&list, rows.saturating_sub(1));
            state.grid_restore_to_end = false;
        } else {
            ui.scroll_to_row(&list, state.grid_scroll_row);
            state.grid_restore_pending = false;
        }
    }
    if let Some(pos) = clicked {
        state.open_at(pos);
    }
}

/// 幻灯片：contain 适配 + 滚轮缩放 + 拖拽平移 + 按钮复位。
fn slideshow(ui: &mut Ui<'_>, state: &mut State) {
    // 键盘导航 / 退出。
    if ui.key_pressed(Key::Escape) {
        state.slideshow = false;
        state.grid_restore_pending = true;
        state.grid_restore_to_end = true;
    }
    if ui.key_pressed(Key::Left) {
        state.navigate(-1);
    }
    if ui.key_pressed(Key::Right) {
        state.navigate(1);
    }

    ui.column().fill().children(|ui| {
        ui.row().w_fill().gap(8).children(|ui| {
            if ui.button("‹").clicked() {
                state.navigate(-1);
            }
            ui.spacer();
            let label = match state.current {
                Some(pos) => format_args!("第 {} / {} 张", pos + 1, state.filtered.len()),
                None => format_args!("共 {} 张", state.filtered.len()),
            };
            ui.text(label).muted();
            ui.text(format_args!("缩放 {:.0}%", state.zoom * 100.0))
                .muted();
            ui.spacer();
            if ui.button("缩小").small().clicked() {
                state.zoom = (state.zoom / 1.25).max(0.1);
            }
            if ui.button("复位").small().clicked() {
                state.zoom = 1.0;
                state.pan = (0.0, 0.0);
            }
            if ui.button("放大").small().clicked() {
                state.zoom = (state.zoom * 1.25).min(20.0);
            }
            if ui.button("退出").clicked() {
                state.slideshow = false;
                state.grid_restore_pending = true;
                state.grid_restore_to_end = true;
            }
        });

        // 画布：由 App::paint(tag=1) 直接绘制 RGBA，支持缩放平移。
        // 注意：不要标 opaque()——paint 只画图片覆盖的矩形，图片之外的区域
        // 必须让框架照常填背景，否则缩放/平移后旧位置会残留上一帧像素而变糊。
        let response = ui
            .custom_area(1, cpui::Sizing::FILL, cpui::Sizing::FILL)
            .response();
        let rect = response.rect();

        let input = ui.input();
        let pointer = input.pointer;
        let scroll = input.scroll;
        let down = input.down;
        let pressed = input.pressed;
        let released = input.released;

        let inside = pointer.is_some_and(|(x, y)| rect.contains(x, y));

        // 滚轮缩放：以指针位置为锚点，保持光标下的图像点不动。
        if scroll != 0.0 && inside && state.full_rgba.is_some() {
            let old = state.zoom;
            let factor = if scroll > 0.0 { 1.0 / 1.12 } else { 1.12 };
            let new = (old * factor).clamp(0.1, 20.0);
            if (new - old).abs() > 1e-4 {
                let (px, py) = pointer.unwrap();
                let cx = rect.x + rect.w * 0.5;
                let cy = rect.y + rect.h * 0.5;
                let k = new / old;
                // pan 是相对舞台中心的偏移：锚点不动 => pan' = anchor - center - k*(anchor-center-pan)
                state.pan.0 = (px - cx) - k * ((px - cx) - state.pan.0);
                state.pan.1 = (py - cy) - k * ((py - cy) - state.pan.1);
                state.zoom = new;
            }
        }

        // 拖拽平移。
        if pressed && inside && state.full_rgba.is_some() {
            state.dragging = Some((pointer.unwrap(), state.pan));
        }
        if down
            && let Some((start, pan_start)) = state.dragging
            && let Some((x, y)) = pointer
        {
            state.pan = (pan_start.0 + (x - start.0), pan_start.1 + (y - start.1));
        }
        if released {
            state.dragging = None;
        }

        // 覆盖提示文字（仅加载中/失败/空时）。
        if state.full_loading {
            ui.text("加载中…").muted();
        } else if state.full_error {
            ui.text("图片加载失败").muted();
        } else if state.full_rgba.is_none() {
            ui.text("没有可显示的图片").muted();
        }
    });
}
