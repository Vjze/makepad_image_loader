use makepad_widgets::*;

use crate::actions::OpenImage;

// ---------------------------------------------------------------------------
// ImageCardWidget：卡片包裹的缩略图。
//   - 外层用内建 Card（Outlined 描边卡片）包裹图片，网格按间距排布；
//   - 悬停时由本组件自己发 TipAction::HoverInWith（内建 Tip 依赖它包裹的
//     子控件 claim 指针，而这里子控件是 Image —— Image 不 claim，
//     于是内建 Tip 永远收不到悬停，改为卡片自己 raise 气泡）；
//   - TipLayer 收到后按 anchor 位置绘制 文件名/路径/大小/创建时间；
//   - 点击整张卡片进入大图视图。
// ---------------------------------------------------------------------------
script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.ImageCardWidgetBase = #(ImageCardWidget::register_widget(vm))
    mod.widgets.ImageCardWidget = set_type_default() do mod.widgets.ImageCardWidgetBase{
        ..mod.widgets.RoundedView {
            width: 168,
            height: 168,
            flow: Down,

            animator: Animator {
                hover: {
                    default: @off
                    off: AnimatorState {
                        redraw: true
                        from: {all: Snap}
                        apply: { width: 168, height: 168 }
                    }
                    on: AnimatorState {
                        cursor: MouseCursor.Hand
                        redraw: true
                        from: {all: Forward {duration: 0.1}}
                        apply: { width: 174, height: 174 }
                    }
                }
            }

            card := mod.widgets.Card {
                width: Fill,
                height: Fill,
                appearance: Outlined,
                radius: 8.0,
                palette: mod.widgets.CardPalette {
                    outline: #x2f2f36
                }
                media: View {
                    width: Fill,
                    height: Fill,
                    padding: Inset{ left: 6.0 top: 6.0 right: 6.0 bottom: 6.0 }
                    thumb := Image {
                        width: Fill,
                        height: Fill,
                        fit: ImageFit.CropToFill,
                        draw_bg +: { border_radius: 4.0 }
                    }
                }
            }
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct ImageCardWidget {
    #[deref]
    view: View,
    #[rust]
    pub image_index: usize,
    #[rust]
    pub is_hovering: bool,
    #[rust]
    pub last_thumb_idx: Option<usize>,
    /// 悬停气泡的文本（文件名/路径/大小/创建时间），由网格每帧写入。
    #[rust]
    pub tooltip_text: String,
}

impl Widget for ImageCardWidget {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        // 用当前帧实时 area 做命中判断（缓存 Area 会在 redraw 后失效）。
        let area = self.view.area();
        let hit = event.hits(cx, area);

        match hit {
            Hit::FingerHoverIn(_) => {
                if !self.is_hovering {
                    self.is_hovering = true;
                    self.view.animator_play(cx, ids!(hover.on));
                    self.raise_tip(cx);
                    self.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) => {
                if self.is_hovering {
                    self.is_hovering = false;
                    self.view.animator_play(cx, ids!(hover.off));
                    self.drop_tip(cx);
                    self.redraw(cx);
                }
            }
            Hit::FingerUp(fe)
                if fe.is_over && fe.was_tap() && fe.is_primary_hit() =>
            {
                cx.widget_action(
                    self.widget_uid(),
                    OpenImage {
                        image_index: self.image_index,
                    },
                );
            }
            _ => {}
        }
        self.view.handle_event(cx, event, scope);
    }
}

impl ImageCardWidget {
    /// 悬停气泡：直接发 TipAction，TipLayer 会按 anchor 定位绘制。
    fn raise_tip(&mut self, cx: &mut Cx) {
        if self.tooltip_text.is_empty() {
            return;
        }
        let anchor = self.view.area().rect(cx);
        let request = makepad_widgets::tip::TipRequest {
            text: self.tooltip_text.clone(),
            anchor,
            place: makepad_widgets::tip::TipPlace::Bottom,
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

    /// 离开时收起气泡（TipLayer 按 widget_uid 匹配 owner）。
    fn drop_tip(&mut self, cx: &mut Cx) {
        cx.widget_action(self.widget_uid(), makepad_widgets::tip::TipAction::HoverOut);
    }
}

impl WidgetMatchEvent for ImageCardWidget {
    fn handle_actions(&mut self, _cx: &mut Cx, _actions: &Actions, _scope: &mut Scope) {}
}
