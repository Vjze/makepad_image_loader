use std::sync::Arc;

use makepad_widgets::*;
use makepad_widgets::makepad_platform::thread::Class;

use crate::scan::ThumbMsg;
use crate::state::{GridItemData, State};
use crate::thumb::{
    rgba8_to_argb_u32, GRID_CARD_WIDTH, GRID_SPACING, THUMB_MAX_DIM, THUMB_MAX_IN_FLIGHT,
    THUMB_MAX_TEXTURES,
};
use crate::widgets::image_card::ImageCardWidget;

// ---------------------------------------------------------------------------
// Immich 风格网格：一个外层 PortalList 混排「日期头」和「图片行」两种 item。
// PortalList 支持可变高度 item 与不同 widget 模板，因此日期分组可以直接
// 进入同一条虚拟化列表，不需要嵌套第二层 PortalList。
// ---------------------------------------------------------------------------
script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.SectionHeaderBase = #(SectionHeader::register_widget(vm))
    mod.widgets.SectionHeader = set_type_default() do mod.widgets.SectionHeaderBase{
        width: Fill,
        height: 44,
        flow: Right,
        align: VCenter,
        padding: Inset{ left: 24.0, right: 24.0 }
        section_title := Label {
            width: Fill,
            draw_text +: {
                text_style +: { font_size: 14.0 }
                color: #f0f0f2
            }
        }
    }

    mod.widgets.ImageRowBase = #(ImageRow::register_widget(vm))
    mod.widgets.ImageRow = set_type_default() do mod.widgets.ImageRowBase{
        width: Fill,
        height: 168,
        PortalList {
            width: Fill,
            height: 168,
            flow: Right,
            spacing: 4.0,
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
            SectionHeader := mod.widgets.SectionHeader {}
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
                let cols = ((grid_width + spacing) / (GRID_CARD_WIDTH + spacing))
                    .floor()
                    .max(1.0) as usize;
                // 视口宽度变化 → 列数变了 → 重建日期分组的行。
                if state.max_images_per_row != cols {
                    state.max_images_per_row = cols;
                    let query = state.search_query.clone();
                    state.rebuild_filtered(&query, cols);
                }
                list.set_item_range(cx, 0, state.grid_items.len());
                while let Some(item_idx) = list.next_visible_item(cx) {
                    let is_header = matches!(
                        state.grid_items.get(item_idx),
                        Some(GridItemData::Header(_))
                    );
                    if item_idx >= state.grid_items.len() {
                        continue;
                    }
                    let item = if is_header {
                        list.item(cx, item_idx, live_id!(SectionHeader))
                    } else {
                        list.item(cx, item_idx, live_id!(ImageRow))
                    };
                    let mut item_scope = Scope::with_data_props(state, &item_idx);
                    item.draw_all(cx, &mut item_scope);
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if let Event::Signal = event {
            self.apply_decoded_thumbs(cx, scope);
        }
        self.widget_match_event(cx, event, scope);
    }
}

impl WidgetMatchEvent for ImageGrid {
    fn handle_actions(&mut self, _cx: &mut Cx, _actions: &Actions, _scope: &mut Scope) {}
}

impl ImageGrid {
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
                    state.thumb_order.retain(|i| *i != image_idx);
                    state.thumb_order.push(image_idx);
                    state.thumb_in_flight.remove(&image_idx);
                    state.failed_image_idxs.remove(&image_idx);
                    while state.thumb_textures.len() > THUMB_MAX_TEXTURES {
                        if let Some(victim) = state.thumb_order.first().copied() {
                            state.thumb_order.remove(0);
                            state.thumb_textures.remove(&victim);
                            state.loaded_image_idxs.remove(&victim);
                        } else {
                            break;
                        }
                    }
                    touched = true;
                }
                ThumbMsg::Failed { image_idx } => {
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
// SectionHeader：日期分组头（Immich 的 "August 2, 2021"）
// ---------------------------------------------------------------------------
#[derive(Script, ScriptHook, Widget)]
pub struct SectionHeader {
    #[deref]
    view: View,
}

impl Widget for SectionHeader {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let item_idx = *scope.props.get::<usize>().unwrap();
        let title = {
            let state = scope.data.get::<State>().unwrap();
            match state.grid_items.get(item_idx) {
                Some(GridItemData::Header(title)) => title.clone(),
                _ => String::new(),
            }
        };
        self.label(cx, ids!(section_title)).set_text(cx, &title);
        self.view.draw_walk(cx, scope, walk)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope)
    }
}

// ---------------------------------------------------------------------------
// ImageRow：一行正方形缩略图
// ---------------------------------------------------------------------------
#[derive(Script, ScriptHook, Widget)]
pub struct ImageRow {
    #[deref]
    view: View,
}

impl Widget for ImageRow {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let item_idx = *scope.props.get::<usize>().unwrap();
        let (num_items, first_idx) = {
            let state = scope.data.get::<State>().unwrap();
            match state.grid_items.get(item_idx) {
                Some(GridItemData::Row { start, count }) => (*count, *start),
                _ => (0, 0),
            }
        };

        let rect = cx.peek_walk_turtle(walk);
        let spacing = GRID_SPACING;
        let row_content_width =
            num_items as f64 * GRID_CARD_WIDTH + (num_items.saturating_sub(1)) as f64 * spacing;
        let margin_left = ((rect.size.x - row_content_width) * 0.5).max(0.0);

        let row_walk = Walk {
            margin: Inset {
                left: margin_left,
                ..Default::default()
            },
            ..walk
        };

        while let Some(item) = self.view.draw_walk(cx, scope, row_walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                list.set_item_range(cx, 0, num_items);
                while let Some(row_idx) = list.next_visible_item(cx) {
                    if row_idx >= num_items {
                        continue;
                    }
                    let filtered_idx = first_idx + row_idx;
                    let (image_idx, trigger_spawn, attach_tex, spawn_path, shared) = {
                        let state = scope.data.get_mut::<State>().unwrap();
                        let shared = Arc::clone(&state.shared);
                        let image_idx = state.filtered_image_idxs[filtered_idx];
                        let already_known = state.loaded_image_idxs.contains(&image_idx)
                            || state.thumb_in_flight.contains(&image_idx)
                            || state.failed_image_idxs.contains(&image_idx);
                        let has_texture = state.thumb_textures.contains_key(&image_idx);
                        let trigger_spawn = !has_texture
                            && !already_known
                            && state.thumb_in_flight.len() < THUMB_MAX_IN_FLIGHT;
                        if trigger_spawn {
                            state.loaded_image_idxs.insert(image_idx);
                            state.thumb_in_flight.insert(image_idx);
                        }
                        let attach_tex = state.thumb_textures.get(&image_idx).cloned();
                        let spawn_path = if trigger_spawn {
                            Some(state.image_paths[image_idx].clone())
                        } else {
                            None
                        };
                        (image_idx, trigger_spawn, attach_tex, spawn_path, shared)
                    };

                    let card = list.item(cx, row_idx, live_id!(ImageCard));
                    let mut do_set_tex = false;
                    if let Some(mut c) = card.borrow_mut::<ImageCardWidget>() {
                        c.image_index = image_idx;
                        if attach_tex.is_some() {
                            if c.last_thumb_idx != Some(image_idx) {
                                c.last_thumb_idx = Some(image_idx);
                                do_set_tex = true;
                            }
                        } else if c.last_thumb_idx.is_some() {
                            c.last_thumb_idx = None;
                            do_set_tex = true;
                        }
                    }
                    if do_set_tex {
                        card.image(cx, ids!(thumb)).set_texture(cx.cx, attach_tex);
                    }
                    if trigger_spawn
                        && let Some(image_path) = spawn_path {
                            let pool = cx.task_pool();
                            let _ = pool.submit(Class::Background, move || {
                                match image_loader_core::decode::decode_rgba8_scaled(
                                    &image_path,
                                    THUMB_MAX_DIM as u32,
                                ) {
                                    Ok((w, h, rgba)) => {
                                        let data = rgba8_to_argb_u32(&rgba);
                                        shared.push_thumb(ThumbMsg::Decoded {
                                            image_idx,
                                            width: w as usize,
                                            height: h as usize,
                                            data,
                                        });
                                    }
                                    Err(_) => {
                                        shared.push_thumb(ThumbMsg::Failed { image_idx });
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
