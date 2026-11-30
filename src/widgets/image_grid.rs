use makepad_widgets::*;
use crate::actions::{ThumbDecoded, ThumbFailed};
use crate::state::State;
use crate::thumb::{
    rgba8_to_argb_u32, THUMB_MAX_DIM, THUMB_MAX_IN_FLIGHT, THUMB_MAX_TEXTURES,
};
use crate::widgets::image_card::ImageCardWidget;

// ---------------------------------------------------------------------------
// ImageGrid：外层 PortalList（flow: Down），每行一个 ImageRow
//   负责处理 ThumbDecoded（缩略图纹理更新与 LRU）—— 这是它触发的资源
// ---------------------------------------------------------------------------
script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.ImageRowBase = #(ImageRow::register_widget(vm))
    mod.widgets.ImageRow = set_type_default() do mod.widgets.ImageRowBase{
        width: Fill,
        height: 330,
        PortalList {
            height: 330,
            flow: Right,
            spacing: 12.0,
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
                let spacing = 12.0;
                let card_width = 260.0;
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
        // 必须显式调用 widget_match_event，否则 handle_actions（ThumbDecoded 纹理更新）不会触发
        self.widget_match_event(cx, event, scope);
    }
}

impl WidgetMatchEvent for ImageGrid {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions, scope: &mut Scope) {
        // 缩略图解码完成 → 更新纹理并维护 LRU（由 ImageGrid 负责其触发的资源）
        for action in actions.iter() {
            let state = scope.data.get_mut::<State>().unwrap();
            if let Some(t) = action.downcast_ref::<ThumbDecoded>() {
                // 丢弃过期代际的解码结果（来自之前文件夹的后台线程）。
                if t.generation != state.generation {
                    continue;
                }
                let mut ib = ImageBuffer::default();
                ib.width = t.width;
                ib.height = t.height;
                ib.data = t.data.clone();
                let tex = ib.into_new_texture(cx);
                state.thumb_textures.insert(t.image_idx, tex);
                // 先去重再入队：重复 push 会让 LRU 淘汰掉仍在显示的位图。
                state.thumb_order.retain(|i| *i != t.image_idx);
                state.thumb_order.push(t.image_idx);
                state.thumb_in_flight.remove(&t.image_idx);
                state.failed_image_idxs.remove(&t.image_idx);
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
                self.redraw(cx);
            } else if let Some(f) = action.downcast_ref::<ThumbFailed>() {
                if f.generation != state.generation {
                    continue;
                }
                // 失败也要释放配额：否则 8 张坏图就能卡死全部缩略图。
                state.thumb_in_flight.remove(&f.image_idx);
                state.loaded_image_idxs.remove(&f.image_idx);
                state.failed_image_idxs.insert(f.image_idx);
                self.redraw(cx);
            }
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
        let card_width = 260.0_f64;
        let spacing = 12.0_f64;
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

                    let (filtered_image_idx, trigger_spawn, attach_tex, spawn_path, file_name, generation) = {
                        let state = scope.data.get_mut::<State>().unwrap();
                        let generation = state.generation;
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
                        (filtered_image_idx, trigger_spawn, attach_tex, spawn_path, file_name, generation)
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
                            std::thread::spawn(move || {
                                match image_loader_core::decode::decode_rgba8_scaled(
                                    &image_path,
                                    THUMB_MAX_DIM as u32,
                                ) {
                                    Ok((w, h, rgba)) => {
                                        let data = rgba8_to_argb_u32(&rgba);
                                        Cx::post_action(ThumbDecoded {
                                            image_idx: filtered_image_idx,
                                            width: w as usize,
                                            height: h as usize,
                                            data,
                                            generation,
                                        });
                                    }
                                    Err(_) => {
                                        // 失败必须回传，否则 in-flight / loaded 永久占用配额。
                                        Cx::post_action(ThumbFailed {
                                            image_idx: filtered_image_idx,
                                            generation,
                                        });
                                    }
                                }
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
