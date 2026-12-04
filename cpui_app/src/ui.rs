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

/// 缩略图卡片边长。
const THUMB: f32 = 96.0;
/// 单张卡片最小宽度；列数按可用宽度动态计算，铺满右侧空间。
const CARD_MIN_W: f32 = 112.0;
/// 行高：缩略图 + 文件名 + 间距。
const ROW_H: f32 = THUMB + 34.0;

fn toolbar(ui: &mut Ui<'_>, state: &mut State) {
    let mut filter_changed = false;
    ui.row()
        .w_fill()
        .px(12)
        .py(8)
        .gap(10)
        .children(|ui| {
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
    ui.column().w(220).h_fill().px(10).py(8).children(|ui| {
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
    let w = ui.available_width();
    state.grid_w = w;
    // 按可用宽度铺满，而不是写死列数；留出滚动条与内边距。
    let cols = ((w - 8.0) / CARD_MIN_W).floor() as usize;
    let cols = cols.clamp(1, 16);
    let rows = state.num_images().div_ceil(cols);

    if rows == 0 {
        ui.column().fill().center().gap(8).children(|ui| {
            ui.heading("没有图片");
            ui.text("点击「打开文件夹」选择包含图片的目录").muted();
        });
        return;
    }

    let mut clicked: Option<usize> = None;
    ui.list(rows).row_height(ROW_H).fill().show(|ui, row| {
        ui.row().w_fill().gap_x(12).gap_y(8).children(|ui| {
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

                // 每张卡片是一列：图片在上，文件名在下。
                ui.column().gap(4).children(|ui| {
                    if let Some(bmp) = state.thumb_bitmaps.get(&idx).cloned() {
                        if ui.image(&bmp).size(THUMB, THUMB).clicked() {
                            clicked = Some(pos);
                        }
                    } else {
                        let t = ui.theme();
                        ui.container(
                            cpui::Style::column()
                                .w(THUMB)
                                .h(THUMB)
                                .bg(t.surface)
                                .rounded(t.radius)
                                .center(),
                        )
                        .children(|ui| {
                            ui.spinner();
                        });
                    }
                    ui.text(name).text_sm().w(THUMB);
                });
            }
        });
    });
    if let Some(pos) = clicked {
        state.open_at(pos);
    }
}

/// 幻灯片：contain 适配 + 滚轮缩放 + 拖拽平移 + 按钮复位。
fn slideshow(ui: &mut Ui<'_>, state: &mut State) {
    // 键盘导航 / 退出。
    if ui.key_pressed(Key::Escape) {
        state.slideshow = false;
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
            ui.text(format_args!("缩放 {:.0}%", state.zoom * 100.0)).muted();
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
            }
        });

        // 画布：由 App::paint(tag=1) 直接绘制 RGBA，支持缩放平移。
        // 先声明交互区，读取本帧指针/滚轮/按键后再更新状态。
        let canvas = ui.custom_area(1, cpui::Sizing::FILL, cpui::Sizing::FILL);
        let canvas = if state.full_rgba.is_some() {
            canvas.opaque()
        } else {
            canvas
        };
        let response = canvas.response();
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
        if down && let Some((start, pan_start)) = state.dragging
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
