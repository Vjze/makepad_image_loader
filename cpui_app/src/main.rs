//! cpui 版图片加载器：一比一复刻 Makepad 版 `img_loader`。
//!
//! 公共逻辑（流式扫描、解码、下采样、LRU 缩略图缓存）全部复用 `image_loader_core`，
//! 只把 UI 与事件循环换成 cpui（纯 CPU 渲染、即时模式）。

mod state;
mod ui;

use cpui::{App, AppControl, Appearance, Frame, Locale, Options, Rect, Ui};

use state::State;

struct ImageApp {
    state: State,
}

impl App for ImageApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui::render(ui, &mut self.state);
    }

    fn update(&mut self, control: &mut AppControl<'_>) {
        // 首次拿到 Waker，供后台线程唤醒。
        if self.state.waker.lock().unwrap().is_none() {
            *self.state.waker.lock().unwrap() = Some(control.waker());
        }
        // 与 Makepad 版 MAKEPAD_FOLDER 对应：设 CPUI_FOLDER 时跳过对话框直接加载，
        // 便于无交互验证「加载文件夹 → 缩略图 → 幻灯片」。
        if !self.state.bootstrapped {
            self.state.bootstrapped = true;
            if let Some(folder) = std::env::var_os("CPUI_FOLDER") {
                self.state.start_scan(std::path::PathBuf::from(folder));
            }
        }
        self.state.poll();
    }

    fn paint(&mut self, tag: u32, frame: &mut Frame<'_>, rect: Rect) {
        // 幻灯片画布（tag = 1）：contain 适配 + 缩放 + 平移，直接绘制 RGBA8。
        if tag != 1 {
            return;
        }
        let Some((iw, ih, rgba)) = self.state.full_rgba.as_ref() else {
            return;
        };
        let (iw, ih) = (*iw as f32, *ih as f32);
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        // 基础 contain 缩放：整图完整放进舞台。
        let fit = (rect.w / iw).min(rect.h / ih);
        let scale = fit * self.state.zoom;
        let draw_w = iw * scale;
        let draw_h = ih * scale;
        // 舞台中心 + 用户平移。
        let x = rect.x + (rect.w - draw_w) * 0.5 + self.state.pan.0;
        let y = rect.y + (rect.h - draw_h) * 0.5 + self.state.pan.1;
        let dest = Rect::new(x, y, draw_w, draw_h);
        frame.pixels_scaled(dest, iw as u32, ih as u32, rgba, rect);
    }
}

fn main() -> Result<(), cpui::Error> {
    let options = Options::new("Image_Loader")
        .size(1280, 768)
        .min_size(640, 420)
        .appearance(Appearance::Dark)
        .locale(Locale::zh_cn());
    cpui::run(
        options,
        ImageApp {
            state: State::new(),
        },
    )
}
