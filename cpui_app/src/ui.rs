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
/// 网格列数（与 Makepad 版一致）。
const COLS: usize = 4;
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
    let cols = COLS.max(1);
    let rows = state.num_images().div_ceil(cols);
    let w = ui.available_width();
    state.grid_w = w;

    if rows == 0 {
        ui.column().fill().center().gap(8).children(|ui| {
            ui.heading("没有图片");
            ui.text("点击「打开文件夹」选择包含图片的目录").muted();
        });
        return;
    }

    let mut clicked: Option<usize> = None;
    ui.list(rows).row_height(ROW_H).fill().show(|ui, row| {
        ui.row().w_fill().gap(10).children(|ui| {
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

/// 幻灯片：contain 适配 + 左右导航 + 左右方向键 / Esc。
fn slideshow(ui: &mut Ui<'_>, state: &mut State) {
    // 键盘快捷键（在 ui 中读取，由 App::ui 出口统一处理）
    if ui.key_pressed(Key::Escape) {
        state.slideshow = false;
    }
    // cpui 的按键是 Left / Right
    if ui.key_pressed(Key::Left) {
        state.navigate(-1);
    }
    if ui.key_pressed(Key::Right) {
        state.navigate(1);
    }

    let (win_w, win_h) = ui.window_size();
    // 预留工具栏 + 进度条的高度
    let stage_w = win_w - 24.0;
    let stage_h = (win_h - 96.0).max(120.0);

    ui.column().fill().children(|ui| {
        ui.row().w_fill().gap(8).children(|ui| {
            ui.spacer();
            let label = match state.current {
                Some(pos) => format_args!("第 {} / {} 张", pos + 1, state.filtered.len()),
                None => format_args!("共 {} 张", state.filtered.len()),
            };
            ui.text(label).muted();
            ui.spacer();
            if ui.button("退出").clicked() {
                state.slideshow = false;
            }
        });

        ui.row().w_fill().gap(8).children(|ui| {
            let prev = ui.button("‹").large();
            if prev.clicked() {
                state.navigate(-1);
            }
            ui.spacer();

            if state.full_loading {
                ui.spinner();
            } else if state.full_error {
                ui.text("图片加载失败").muted();
            } else if let Some(bmp) = &state.full_bitmap {
                let (iw, ih) = bmp.size();
                let scale = (stage_w / iw as f32).min(stage_h / ih as f32);
                let dw = iw as f32 * scale;
                let dh = ih as f32 * scale;
                ui.image(bmp).size(dw, dh);
            } else {
                ui.text("没有可显示的图片").muted();
            }

            ui.spacer();
            let next = ui.button("›").large();
            if next.clicked() {
                state.navigate(1);
            }
        });
    });
}
