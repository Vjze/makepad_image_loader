use std::sync::Arc;

use makepad_widgets::*;
use makepad_widgets::makepad_platform::thread::Class;

use crate::actions::FilmStripPick;
use crate::scan::ThumbMsg;
use crate::state::State;
use crate::thumb::{
    rgba8_to_argb_u32, THUMB_MAX_DIM, THUMB_MAX_IN_FLIGHT, THUMB_MAX_TEXTURES,
};

/// 缩略图卡片描边：常规态暗灰，选中态亮紫。
const IDLE_OUTLINE: Vec4f = Vec4f { x: 0.20, y: 0.20, z: 0.23, w: 1.0 };
const SELECT_OUTLINE: Vec4f = Vec4f { x: 0.65, y: 0.55, z: 0.98, w: 1.0 };

// ---------------------------------------------------------------------------
// 幻灯片底部的缩略图胶片条：横向 PortalList 原生支持鼠标拖动平移；
// 每个缩略图用 Card 包裹（描边卡片，选中态高亮描边），
// 点击缩略图发 FilmStripPick action，App 据此切换当前图。
// ---------------------------------------------------------------------------
script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.FilmThumbBase = #(FilmThumb::register_widget(vm))
    mod.widgets.FilmThumb = set_type_default() do mod.widgets.FilmThumbBase{
        width: 72
        height: 72
        flow: Down
        card := mod.widgets.Card {
            width: Fill
            height: Fill
            appearance: Outlined
            radius: 6.0
            palette: mod.widgets.CardPalette {
                outline: #x33333a
            }
            media: View {
                width: Fill
                height: Fill
                padding: Inset{ left: 3.0 top: 3.0 right: 3.0 bottom: 3.0 }
                thumb := Image {
                    width: Fill
                    height: Fill
                    fit: ImageFit.CropToFill
                    draw_bg +: { border_radius: 3.0 }
                }
            }
        }
    }

    mod.widgets.FilmStripBase = #(FilmStrip::register_widget(vm))
    mod.widgets.FilmStrip = set_type_default() do mod.widgets.FilmStripBase{
        width: Fill,
        height: 84,
        show_bg: true,
        draw_bg +: { color: #x0a0a0a }
        PortalList {
            width: Fill,
            height: 84,
            flow: Right,
            spacing: 6.0,
            padding: Inset{ left: 12.0 right: 12.0 }
            FilmThumbItem := mod.widgets.FilmThumb {}
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FilmStrip {
    #[deref]
    view: View,
}

impl Widget for FilmStrip {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let current = scope.data.get::<State>().map(|s| s.current_image_idx).unwrap_or(None);
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            let state = scope.data.get_mut::<State>().unwrap();
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                let num = state.image_paths.len();
                list.set_item_range(cx, 0, num);
                while let Some(row_idx) = list.next_visible_item(cx) {
                    if row_idx >= num {
                        continue;
                    }
                    let (trigger_spawn, attach_tex, spawn_path, shared, tooltip) = {
                        let shared = Arc::clone(&state.shared);
                        let already_known = state.loaded_image_idxs.contains(&row_idx)
                            || state.thumb_in_flight.contains(&row_idx)
                            || state.failed_image_idxs.contains(&row_idx);
                        let has_texture = state.thumb_textures.contains_key(&row_idx);
                        let trigger_spawn = !has_texture
                            && !already_known
                            && state.thumb_in_flight.len() < THUMB_MAX_IN_FLIGHT;
                        if trigger_spawn {
                            state.loaded_image_idxs.insert(row_idx);
                            state.thumb_in_flight.insert(row_idx);
                        }
                        let attach_tex = state.thumb_textures.get(&row_idx).cloned();
                        let spawn_path = if trigger_spawn {
                            Some(state.image_paths[row_idx].clone())
                        } else {
                            None
                        };
                        let tooltip = state.image_tooltip(row_idx);
                        (trigger_spawn, attach_tex, spawn_path, shared, tooltip)
                    };

                    let thumb = list.item(cx, row_idx, live_id!(FilmThumbItem));
                    let selected = Some(row_idx) == current;
                    // 选中态直接改 Card 的描边色（Outlined 外观每次 draw
                    // 都从 palette 读 outline，改完下一帧生效）。
                    if let Some(mut card) = thumb.widget(cx, ids!(card)).borrow_mut::<Card>() {
                        card.palette.outline = if selected {
                            SELECT_OUTLINE
                        } else {
                            IDLE_OUTLINE
                        };
                    }
                    let mut do_set_tex = false;
                    if let Some(mut t) = thumb.borrow_mut::<FilmThumb>() {
                        t.image_index = row_idx;
                        t.selected = selected;
                        t.tooltip_text = tooltip;
                        if attach_tex.is_some() {
                            if t.last_thumb_idx != Some(row_idx) {
                                t.last_thumb_idx = Some(row_idx);
                                do_set_tex = true;
                            }
                        } else if t.last_thumb_idx.is_some() {
                            t.last_thumb_idx = None;
                            do_set_tex = true;
                        }
                    }
                    if do_set_tex {
                        thumb.image(cx, ids!(thumb)).set_texture(cx.cx, attach_tex);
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
                                            image_idx: row_idx,
                                            width: w as usize,
                                            height: h as usize,
                                            data,
                                        });
                                    }
                                    Err(_) => {
                                        shared.push_thumb(ThumbMsg::Failed { image_idx: row_idx });
                                    }
                                }
                            });
                        }
                    thumb.draw_all(cx, &mut Scope::empty());
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        // Ctrl+滚轮是大图缩放的全局快捷键：胶片条不消费，
        // 避免按住 Ctrl 滚动时缩放与大图滚动同时发生。
        if let Event::Scroll(se) = event
            && se.modifiers.control
        {
            return;
        }
        self.view.handle_event(cx, event, scope);
        if let Event::Signal = event {
            self.apply_decoded_thumbs(cx, scope);
        }
    }
}

impl FilmStrip {
    fn apply_decoded_thumbs(&mut self, cx: &mut Cx, scope: &mut Scope) {
        let results = {
            let state = scope.data.get::<State>().unwrap();
            if state.page != crate::state::AppPage::Slideshow {
                return; // 网格页在消费缩略图，胶片条不重复取。
            }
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

#[derive(Script, ScriptHook, Widget)]
pub struct FilmThumb {
    #[deref]
    view: View,
    #[rust]
    pub image_index: usize,
    #[rust]
    pub selected: bool,
    #[rust]
    pub last_thumb_idx: Option<usize>,
    /// 当前是否悬停在本卡片上。
    #[rust]
    pub hovering: bool,
    /// 悬停气泡文本（文件名/路径/大小/创建时间）。
    #[rust]
    pub tooltip_text: String,
}

impl Widget for FilmThumb {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let area = self.view.area();
        match event.hits(cx, area) {
            Hit::FingerHoverIn(_) => {
                if !self.hovering {
                    self.hovering = true;
                    self.raise_tip(cx);
                    self.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) => {
                if self.hovering {
                    self.hovering = false;
                    self.drop_tip(cx);
                    self.redraw(cx);
                }
            }
            Hit::FingerUp(fe) if fe.is_over && fe.was_tap() && fe.is_primary_hit() => {
                cx.widget_action(
                    self.widget_uid(),
                    FilmStripPick {
                        image_index: self.image_index,
                    },
                );
            }
            _ => {}
        }
        self.view.handle_event(cx, event, scope);
    }
}

impl FilmThumb {
    /// 悬停气泡：直接发 TipAction，TipLayer 按 anchor 定位绘制。
    fn raise_tip(&mut self, cx: &mut Cx) {
        if self.tooltip_text.is_empty() {
            return;
        }
        let anchor = self.view.area().rect(cx);
        let request = makepad_widgets::tip::TipRequest {
            text: self.tooltip_text.clone(),
            anchor,
            place: makepad_widgets::tip::TipPlace::Top,
            arrow: false,
            wrap_width: 380.0,
            delay_secs: 0.25,
            intent: makepad_widgets::badge::BadgeIntent::Neutral,
        };
        cx.widget_action(
            self.widget_uid(),
            makepad_widgets::tip::TipAction::HoverInWith(request),
        );
    }

    fn drop_tip(&mut self, cx: &mut Cx) {
        cx.widget_action(self.widget_uid(), makepad_widgets::tip::TipAction::HoverOut);
    }
}
