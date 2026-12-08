use makepad_widgets::*;
use crate::actions::OpenImage;

// ---------------------------------------------------------------------------
// ImageCardWidget：正方形缩略图，无边框无文件名。
// 用 Tip 包裹缩略图：悬停时由窗口的 TipLayer 显示文件名/路径/大小/时间。
// 点击整张卡片进入大图视图。
// ---------------------------------------------------------------------------
script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.ImageCardWidgetBase = #(ImageCardWidget::register_widget(vm))
    mod.widgets.ImageCardWidget = set_type_default() do mod.widgets.ImageCardWidgetBase{
        ..mod.widgets.RoundedView {
            width: 168,
            height: 168,
            flow: Overlay,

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

            card_tip := Tip {
                place: Bottom
                wrap_width: 420.0
                delay_secs: 0.3
                thumb := Image {
                    width: Fill,
                    height: Fill,
                    fit: ImageFit.CropToFill,
                    draw_bg +: {
                        border_radius: 2.0
                        pixel: fn() {
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, self.border_radius)
                            let color = self.get_color()
                            let mask = 1.0 - smoothstep(0.0, 1.0, sdf.shape)
                            return Pal.premul(vec4(color.xyz, color.w * self.opacity * mask))
                        }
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
                    self.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) => {
                if self.is_hovering {
                    self.is_hovering = false;
                    self.view.animator_play(cx, ids!(hover.off));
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

impl WidgetMatchEvent for ImageCardWidget {
    fn handle_actions(&mut self, _cx: &mut Cx, _actions: &Actions, _scope: &mut Scope) {}
}
