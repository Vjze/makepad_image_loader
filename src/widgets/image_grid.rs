use std::sync::Arc;

use makepad_widgets::*;
use makepad_widgets::makepad_platform::thread::Class;

use crate::scan::ThumbMsg;
use crate::state::State;
use crate::thumb::{
    rgba8_to_argb_u32, GRID_CARD_WIDTH, GRID_SPACING, THUMB_MAX_DIM, THUMB_MAX_IN_FLIGHT,
    THUMB_MAX_TEXTURES,
};
use crate::widgets::image_card::ImageCardWidget;

// ---------------------------------------------------------------------------
// ImageGrid：外层 PortalList（flow: Down），每行一个 ImageRow
//   负责处理后台解码好的缩略图（纹理更新与 LRU）—— 这是它触发的资源。
//   解码结果经共享状态队列回传（见 scan.rs），在 Event::Signal 里一次性取走。
// ---------------------------------------------------------------------------
script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.ImageRowBase = #(ImageRow::register_widget(vm))
    mod.widgets.ImageRow = set_type_default() do mod.widgets.ImageRowBase{
        width: Fill,
        height: 250,
        PortalList {
            height: 250,
            flow: Right,
            spacing: 14.0,
            ImageCard := mod.widgets.ImageCardWidget {}
        }
    }

    mod.widgets.ImageGridBase = #(ImageGrid::register_widget(vm))
    mod.widgets.ImageGrid = set_type_default() do mod.widgets.ImageGridBase{
        width: Fill,
        height: Fill,
        PortalList {
            flow: Down,
            spacing: 0.0,
            ImageRow := mod.widgets.ImageRow {}
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct ImageGrid {
    #[deref]
    view: View,
}

impl Widget for ImageGrid {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            let state = scope.data.get_mut::<State>().unwrap();
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                let grid_width = cx.peek_walk_turtle(walk).size.x.max(1.0);
                let spacing = GRID_SPACING;
                let card_width = GRID_CARD_WIDTH;
                let cols = ((grid_width + spacing) / (card_width + spacing))
                    .floor()
                    .max(1.0) as usize;
                state.max_images_per_row = cols;
                list.set_item_range(cx, 0, state.num_rows());
                while let Some(row_idx) = list.next_visible_item(cx) {
                    if row_idx >= state.num_rows() {
                        continue;
                    }
                    let row = list.item(cx, row_idx, live_id!(ImageRow));
                    let mut row_scope = Scope::with_data_props(state, &row_idx);
                    row.draw_all(cx, &mut row_scope);
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        // 后台解码完成会调 SignalToUI::set_ui_signal()，事件循环投递 Event::Signal。
        // 在这里一次性取走共享状态里的全部解码结果（队列语义，不丢中间结果）。
        if let Event::Signal = event {
            self.apply_decoded_thumbs(cx, scope);
        }
        self.widget_match_event(cx, event, scope);
    }
}

impl WidgetMatchEvent for ImageGrid {
    /// 缩略图结果不再走 action 通道：后台解码完成后写入共享状态队列，
    /// 由 `Event::Signal` 触发 `apply_decoded_thumbs` 消费。
    fn handle_actions(&mut self, _cx: &mut Cx, _actions: &Actions, _scope: &mut Scope) {}
}

impl ImageGrid {
    /// 消费后台解码好的缩略图：更新纹理并维护 LRU（由 ImageGrid 负责其触发的资源）。
    fn apply_decoded_thumbs(&mut self, cx: &mut Cx, scope: &mut Scope) {
        let results = {
            let state = scope.data.get::<State>().unwrap();
            state.shared.drain_thumb()
        };
        if results.is_empty() {
            return;
        }
        let state = scope.data.get_mut::<State>().unwrap();
        let mut touched = false;
        for msg in results {
            // 过期结果不需要在这里比对代际：切换文件夹时整个 `Arc<Shared>` 被换掉，
            // 旧任务的结果落在旧 Arc 里，压根不会被 drain 到。
            match msg {
                ThumbMsg::Decoded {
                    image_idx,
                    width,
                    height,
                    data,
                } => {
                    let mut ib = ImageBuffer::default();
                    ib.width = width;
                    ib.height = height;
                    ib.data = data;
                    let tex = ib.into_new_texture(cx);
                    state.thumb_textures.insert(image_idx, tex);
                    // 先去重再入队：重复 push 会让 LRU 淘汰掉仍在显示的位图。
                    state.thumb_order.retain(|i| *i != image_idx);
                    state.thumb_order.push(image_idx);
                    state.thumb_in_flight.remove(&image_idx);
                    state.failed_image_idxs.remove(&image_idx);
                    while state.thumb_textures.len() > THUMB_MAX_TEXTURES {
                        if let Some(victim) = state.thumb_order.first().copied() {
                            state.thumb_order.remove(0);
                            state.thumb_textures.remove(&victim);
                            // 关键：被淘汰的索引必须允许重新解码，否则卡片会永久空白。
                            state.loaded_image_idxs.remove(&victim);
                        } else {
                            break;
                        }
                    }
                    touched = true;
                }
                ThumbMsg::Failed { image_idx } => {
                    // 失败也要释放配额：否则 8 张坏图就能卡死全部缩略图。
                    state.thumb_in_flight.remove(&image_idx);
                    state.loaded_image_idxs.remove(&image_idx);
                    state.failed_image_idxs.insert(image_idx);
                    touched = true;
                }
            }
        }
        if touched {
            self.redraw(cx);
        }
    }
}

// ---------------------------------------------------------------------------
// ImageRow：内层 PortalList（flow: Right），每项是 ImageCardWidget
// ---------------------------------------------------------------------------
#[derive(Script, ScriptHook, Widget)]
pub struct ImageRow {
    #[deref]
    view: View,
}

impl Widget for ImageRow {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let (num_items, first_idx) = {
            let state = scope.data.get_mut::<State>().unwrap();
            let row_idx = *scope.props.get::<usize>().unwrap();
            (
                state.num_images_for_row(row_idx),
                state.first_image_idx_for_row(row_idx),
            )
        };

        let rect = cx.peek_walk_turtle(walk);
        let card_width = GRID_CARD_WIDTH;
        let spacing = GRID_SPACING;
        let row_content_width =
            num_items as f64 * card_width + (num_items.saturating_sub(1)) as f64 * spacing;
        let margin_left = ((rect.size.x - row_content_width) * 0.5).max(0.0);

        let row_walk = Walk {
            margin: Inset {
                left: margin_left,
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
            },
            ..walk
        };

        while let Some(item) = self.view.draw_walk(cx, scope, row_walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                list.set_item_range(cx, 0, num_items);
                while let Some(item_idx) = list.next_visible_item(cx) {
                    if item_idx >= num_items {
                        continue;
                    }
                    let image_idx = first_idx + item_idx;

                    let (filtered_image_idx, trigger_spawn, attach_tex, spawn_path, file_name, shared) = {
                        let state = scope.data.get_mut::<State>().unwrap();
                        let shared = Arc::clone(&state.shared);
                        let filtered_image_idx = state.filtered_image_idxs[image_idx];
                        // 已加载 / 在途 / 失败（负缓存）都不重复发任务。超在途上限时
                        // 本次只是跳过，下一帧 draw_walk 会再试，不会像以前那样
                        // 把 loaded 标记永久留在集合里导致该图再也不加载。
                        let already_known = state.loaded_image_idxs.contains(&filtered_image_idx)
                            || state.thumb_in_flight.contains(&filtered_image_idx)
                            || state.failed_image_idxs.contains(&filtered_image_idx);
                        let has_texture = state.thumb_textures.contains_key(&filtered_image_idx);
                        let trigger_spawn = !has_texture
                            && !already_known
                            && state.thumb_in_flight.len() < THUMB_MAX_IN_FLIGHT;
                        if trigger_spawn {
                            state.loaded_image_idxs.insert(filtered_image_idx);
                            state.thumb_in_flight.insert(filtered_image_idx);
                        }
                        let attach_tex = state.thumb_textures.get(&filtered_image_idx).cloned();
                        let spawn_path = if trigger_spawn {
                            Some(state.image_paths[filtered_image_idx].clone())
                        } else {
                            None
                        };
                        let file_name = state.image_paths[filtered_image_idx]
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or_default()
                            .to_string();
                        (
                            filtered_image_idx,
                            trigger_spawn,
                            attach_tex,
                            spawn_path,
                            file_name,
                            shared,
                        )
                    };

                    let card = list.item(cx, item_idx, live_id!(ImageCard));
                    let mut do_set_tex = false;
                    if let Some(mut c) = card.borrow_mut::<ImageCardWidget>() {
                        // image_index 统一存“原始图片索引”（image_paths 下标），
                        // 与文件树点击、App::handle_open_image 的语义一致。
                        c.image_index = filtered_image_idx;
                        // last_thumb_idx 只能在「纹理真正就绪」时标记：若在纹理尚未
                        // 解码时就提前标记，ThumbDecoded 回来那一帧会因 idx 相同而跳过
                        // set_texture，缩略图要等卡片被 PortalList 复用才碰巧刷出，
                        // 表现为「选完文件夹十几秒才慢慢出图」。
                        if attach_tex.is_some() {
                            if c.last_thumb_idx != Some(filtered_image_idx) {
                                c.last_thumb_idx = Some(filtered_image_idx);
                                do_set_tex = true;
                            }
                        } else if c.last_thumb_idx.is_some() {
                            // 纹理尚未解码、或已被 LRU 淘汰，但卡片此前显示过别的图：
                            // 清掉残留纹理防串图；同时清标记，让解码完成那帧能重新设上。
                            c.last_thumb_idx = None;
                            do_set_tex = true;
                        }
                    }
                    if do_set_tex {
                        // PortalList 会复用卡片：纹理被 LRU 淘汰 / 尚未解码时必须显式
                        // 传 None 清掉上一张图的纹理，否则会串图。
                        card.image(cx, ids!(thumb)).set_texture(cx.cx, attach_tex);
                    }
                    card.label(cx, ids!(img_name)).set_text(cx, &file_name);
                    if trigger_spawn
                        && let Some(image_path) = spawn_path {
                            // 复用公共 crate：解码时直接缩到 THUMB_MAX_DIM（不物化全尺寸
                            // RGBA8），再转 Makepad 纹理需要的 ARGB u32。
                            //
                            // 解码跑在 Makepad 自带的后台线程池上（`Class::Background`）：
                            // CPU 预算会让它主动给 UI 的活儿让路，所以不会卡住界面。
                            // 结果经共享状态队列回传 UI 线程：signal 只负责叫醒，
                            // 数据本身在队列里 —— 一次唤醒就能取走期间积累的全部结果。
                            let pool = cx.task_pool();
                            let _ = pool.submit(Class::Background, move || {
                                match image_loader_core::decode::decode_rgba8_scaled(
                                    &image_path,
                                    THUMB_MAX_DIM as u32,
                                ) {
                                    Ok((w, h, rgba)) => {
                                        let data = rgba8_to_argb_u32(&rgba);
                                        shared.push_thumb(ThumbMsg::Decoded {
                                            image_idx: filtered_image_idx,
                                            width: w as usize,
                                            height: h as usize,
                                            data,
                                        });
                                    }
                                    Err(_) => {
                                        // 失败必须回传，否则 in-flight / loaded 永久占用配额。
                                        shared.push_thumb(ThumbMsg::Failed {
                                            image_idx: filtered_image_idx,
                                        });
                                    }
                                }
                                // push_thumb 内部已在写入之后唤醒 UI：
                                // signal 会合并，先 signal 后写会让 UI 读到空队列。
                            });
                        }
                    card.draw_all(cx, &mut Scope::empty());
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope)
    }
}
