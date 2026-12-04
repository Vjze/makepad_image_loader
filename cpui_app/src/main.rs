//! cpui 版图片加载器：一比一复刻 Makepad 版 `img_loader`。
//!
//! 公共逻辑（流式扫描、解码、下采样、LRU 缩略图缓存）全部复用 `image_loader_core`，
//! 只把 UI 与事件循环换成 cpui（纯 CPU 渲染、即时模式）。

mod state;
mod ui;

use cpui::{App, AppControl, Appearance, Locale, Options, Ui};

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
}

fn main() -> Result<(), cpui::Error> {
    let options = Options::new("Image_Loader")
        .size(1280, 768)
        .min_size(640, 420)
        .appearance(Appearance::Dark)
        .locale(Locale::zh_cn());
    cpui::run(options, ImageApp { state: State::new() })
}
