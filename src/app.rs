use makepad_widgets::*;
use std::path::PathBuf;
use std::sync::Arc;

use crate::actions::{FilmStripPick, OpenImage, ScanTotal};
use crate::scan::{ScanPhase, Shared};
use crate::state::{AppPage, State};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let LEFT_ARROW = crate_resource("self://src/resources/left_arrow.svg");
    let RIGHT_ARROW = crate_resource("self://src/resources/right_arrow.svg");
    let ICON_FOLDER = crate_resource("self://src/resources/icon_folder.svg");

    let CaptionOpenFolder = ButtonFlatterIcon {
        width: 36.0
        height: 28.0
        icon_walk: Walk {width: 16.0 height: 16.0}
        draw_bg +: {
            color: #x1c1c1c
            color_hover: #x2c2c2c
            color_down: #x242424
            border_radius: 4.0
        }
        draw_icon +: {
            svg: ICON_FOLDER
            color: #x9a9a9e
        }
    }

    // ── 首页：居中占位文字 ──────────────────────────────────────────────
    let HomePage = SolidView {
        width: Fill, height: Fill
        flow: Down
        align: Align{x: 0.5 y: 0.0}
        show_bg: true,
        draw_bg +: { color: #x000000 }
        Filler {}
        home_title := Label {
            text: "图片库"
            draw_text +: {
                text_style +: { font_size: 36.0 }
                color: #xf0f0f4
            }
        }
        home_hint := Label {
            text: "点击左上角「打开文件夹」开始浏览"
            margin: Inset{ top: 16.0 }
            draw_text +: {
                text_style +: { font_size: 14.0 }
                color: #x77777e
            }
        }
        Filler {}
    }

    // ── 缩略图页：轻量工具条 + 扫描状态栏 + 网格 ────────────────────────
    let GalleryToolbar = SolidView {
        width: Fill,
        height: 48,
        flow: Right,
        align: VCenter,
        padding: Inset{ left: 20.0, right: 16.0 }
        show_bg: true,
        draw_bg +: { color: #x121212 }

        gallery_title := Label {
            text: "图片库"
            draw_text +: {
                text_style +: { font_size: 14.0 }
                color: #xe8e8ec
            }
        }
        all := Label {
            text: "0 张"
            margin: Inset{ left: 12.0 }
            draw_text +: {
                text_style +: { font_size: 12.0 }
                color: #x8e8e94
            }
        }
        Filler {}
        slideshow_button := ButtonFlatterIcon {
            width: 36, height: 36
            icon_walk: Walk{ width: 18.0 height: 18.0 }
            draw_icon +: { svg: crate_resource("self://src/resources/icon_photos.svg") color: #xc4c4c8 }
        }
    }

    // 扫描进度状态栏：扫描中显示，完成后隐藏。
    let ScanBar = SolidView {
        width: Fill,
        height: 34,
        flow: Right,
        align: VCenter,
        visible: false,
        show_bg: true,
        draw_bg +: { color: #x1b1b1b }
        padding: Inset{ left: 20.0, right: 16.0 }

        scan_status := Label {
            text: "正在统计图片总数…"
            margin: Inset{ right: 12.0 }
            draw_text +: { color: #xc8cbd8 }
        }
        Filler {}
        scan_progress := ProgressBar {
            width: 220,
            height: 14,
            show_percent: true,
            value: -1.0,
        }
    }

    let Gallery = View {
        width: Fill, height: Fill
        flow: Down
        GalleryToolbar {}
        scan_bar := ScanBar {}
        mod.widgets.ImageGrid {}
    }

    // ── 幻灯片：顶部操作条 + 大图 + 底部胶片条 ──────────────────────────
    let SlideshowNavigateButton = Button {
        width: 50,
        height: Fill,
        draw_bg +: {
            color: #fff0,
            color_down: #fff2,
        }
        icon_walk +: { width: 9 },
        text: "",
        grab_key_focus: false,
    }

    let PhotoToolButton = ButtonFlatter {
        width: 40, height: 40
        draw_bg +: {
            color: #x00000000
            color_hover: #x2a2a2a
            border_radius: 6.0
        }
        draw_text +: {
            text_style +: { font_size: 20.0 }
            color: #xf0f0f2
        }
    }

    let Slideshow = SolidView {
        width: Fill, height: Fill
        flow: Down
        show_bg: true,
        draw_bg +: { color: #x000000 }

        photo_toolbar := SolidView {
            width: Fill, height: 48
            flow: Right, align: VCenter
            padding: Inset{ left: 16.0, right: 16.0 }
            show_bg: true,
            draw_bg +: { color: #x0d0d0d }
            photo_back_btn := PhotoToolButton { text: "←" }
            photo_title := Label {
                margin: Inset{ left: 12.0 }
                draw_text +: {
                    text_style +: { font_size: 13.0 }
                    color: #xe8e8ec
                }
            }
            Filler {}
            rotate_hint := Label {
                text: "Ctrl+滚轮缩放 · Ctrl+←/→ 旋转 · 双击缩放 · 拖动平移"
                draw_text +: {
                    text_style +: { font_size: 10.0 }
                    color: #x6e6e74
                }
            }
        }

        photo_stage := View {
            width: Fill, height: Fill
            flow: Overlay
            image_view := mod.widgets.ZoomableView {
                image := Image {
                    width: Fill,
                    height: Fill,
                    fit: ImageFit.Stretch,
                }
            }
            overlay := View {
                height: Fill,
                width: Fill,
                flow: Right,
                navigate_left := SlideshowNavigateButton {
                    draw_icon +: { svg: LEFT_ARROW }
                }
                Filler {}
                navigate_right := SlideshowNavigateButton {
                    draw_icon +: { svg: RIGHT_ARROW }
                }
            }
        }

        film_hint := Label {
            height: 20,
            text: "缩略图 · 左右拖动浏览 · 点击跳转",
            draw_text +: {
                text_style +: { font_size: 10.0 }
                color: #x77777e
            }
            margin: Inset{ left: 16.0 }
        }
        mod.widgets.FilmStrip {}
    }

    let ContentView = View {
        width: Fill, height: Fill
        flow: Down
        page_flip := PageFlip {
            width: Fill, height: Fill
            active_page: @home_page
            home_page := HomePage {}
            gallery := Gallery {}
            slideshow := Slideshow {}
        }
    }

    let AppBody = SolidView {
        width: Fill, height: Fill
        flow: Overlay
        show_bg: true,
        draw_bg +: { color: #x000000 }
        ContentView {}
        // Tooltip 层必须是窗口最后一个 child，浮在所有内容之上。
        tips := TipLayer {}
    }

    let MolyDesktopButton = DesktopButton {
        draw_bg +: {
            color: uniform(#000)
            color_hover: uniform(#0004)
            color_down: uniform(#0006)
        }
    }
    startup() do #(App::script_component(vm)){
        ui: Root {
            main_window := Window {
                caption_bar := SolidView {
                    width: Fill
                    height: Fit
                    flow: Right
                    left_controls := View {
                        width: Fit
                        height: Fit
                        flow: Right
                        align: Align {x: 0.0 y: 0.5}
                        margin: Inset {left: 8.0 top: 0.0}
                        open_folder_btn := CaptionOpenFolder {}
                    }
                    caption_label := View {
                        width: Fill
                        height: Fill
                        align: VCenter
                    }
                    windows_buttons := View {
                        width: Fit height: Fit
                        min := MolyDesktopButton {
                            draw_bg +: {button_type: DesktopButtonType.WindowsMin}
                        }
                        max := MolyDesktopButton {
                            draw_bg +: {button_type: DesktopButtonType.WindowsMax}
                        }
                        close := MolyDesktopButton {
                            draw_bg +: {button_type: DesktopButtonType.WindowsClose}
                        }
                    }
                }
                window.inner_size: vec2(1280, 768)
                window.title: "图片库"
                body: AppBody {}
            }
        }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    #[rust]
    state: State,
}

impl App {
    fn load_image_paths(&mut self, cx: &mut Cx) {
        let path = if let Some(folder) = std::env::var_os("MAKEPAD_FOLDER") {
            PathBuf::from(folder)
        } else {
            let Some(p) = rfd::FileDialog::new().pick_folder() else {
                return;
            };
            p.to_path_buf()
        };

        self.state.shared = Arc::new(Shared::default());
        self.state.image_paths.clear();
        self.state.image_meta.clear();
        self.state.rows.clear();
        self.state.loaded_image_idxs.clear();
        self.state.thumb_textures.clear();
        self.state.thumb_order.clear();
        self.state.thumb_in_flight.clear();
        self.state.failed_image_idxs.clear();
        self.state.current_image_idx = None;
        self.state.scan_total = 0;
        self.state.scan_finished = false;

        self.set_phase(cx, ScanPhase::Start);

        let shared = Arc::clone(&self.state.shared);
        if !crate::scan::spawn_scan(cx, path, shared) {
            self.set_phase(cx, ScanPhase::Done);
        }
        self.ui.redraw(cx);
    }

    fn set_phase(&mut self, cx: &mut Cx, phase: ScanPhase) {
        self.state.phase = phase;
        let enabled = phase.allows_open_folder();
        self.ui.button(cx, ids!(open_folder_btn)).set_enabled(cx, enabled);
        match phase {
            ScanPhase::Start => {
                self.ui.view(cx, ids!(scan_bar)).set_visible(cx, true);
                self.ui.progress_bar(cx, ids!(scan_progress)).set_value(cx, -1.0);
                self.ui.label(cx, ids!(scan_status)).set_text(cx, "正在统计图片总数…");
            }
            ScanPhase::Scanning => {
                self.ui.view(cx, ids!(scan_bar)).set_visible(cx, true);
                self.refresh_progress(cx);
            }
            ScanPhase::Done => {
                self.ui.view(cx, ids!(scan_bar)).set_visible(cx, false);
                self.refresh_count(cx);
            }
        }
        self.ui.redraw(cx);
    }

    fn refresh_progress(&mut self, cx: &mut Cx) {
        let found = self.state.image_paths.len();
        let total = self.state.scan_total;
        let ratio = if total == 0 { 0.0 } else { found as f64 / total as f64 };
        self.ui.progress_bar(cx, ids!(scan_progress)).set_value(cx, ratio);
        let current = self.state.shared.scan.lock().unwrap().current.clone();
        let short: String = current.chars().take(24).collect();
        self.ui
            .label(cx, ids!(scan_status))
            .set_text(cx, &format!("正在加载 {}/{} · {}", found, total, short));
    }

    fn maybe_finish(&mut self, cx: &mut Cx) -> bool {
        if self.state.phase != ScanPhase::Scanning {
            return false;
        }
        if !self.state.scan_finished {
            return false;
        }
        if self.state.image_paths.len() < self.state.scan_total {
            return false;
        }
        self.finish_to_gallery(cx);
        true
    }

    /// 扫描收尾：关掉状态栏 + 一次性读元数据 + 关闭首页 + 显示缩略图页。
    fn finish_to_gallery(&mut self, cx: &mut Cx) {
        self.set_phase(cx, ScanPhase::Done);
        self.state.rebuild_image_meta();
        let cols = self.state.max_images_per_row;
        self.state.rebuild_rows(cols);
        self.refresh_count(cx);
        self.set_page(cx, AppPage::Gallery);
    }

    fn handle_scan_batch(&mut self, cx: &mut Cx) {
        let batch = self.state.shared.take_scan();
        let mut changed = false;
        if !batch.items.is_empty() {
            for (idx, path) in batch.items {
                if idx == self.state.image_paths.len() {
                    self.state.image_paths.push(path);
                }
            }
            changed = true;
        }
        // 完成标志持久化：action 与 signal 到达顺序不定，先到的先存。
        if batch.finished {
            self.state.scan_finished = true;
            changed = true;
        }
        if changed && self.state.phase == ScanPhase::Scanning {
            self.refresh_progress(cx);
        }
        if self.maybe_finish(cx) {
            changed = true;
        }
        self.ui
            .button(cx, ids!(open_folder_btn))
            .set_enabled(cx, self.state.phase.allows_open_folder());
        if changed {
            self.ui.redraw(cx);
        }
    }

    fn refresh_count(&mut self, cx: &mut Cx) {
        let total = self.state.image_paths.len();
        self.ui.label(cx, ids!(all)).set_text(cx, &format!("{} 张", total));
    }

    fn set_page(&mut self, cx: &mut Cx, page: AppPage) {
        self.state.page = page;
        let page_id = match page {
            AppPage::Home => live_id!(home_page),
            AppPage::Gallery => live_id!(gallery),
            AppPage::Slideshow => live_id!(slideshow),
        };
        self.ui.page_flip(cx, ids!(page_flip)).set_active_page(cx, page_id);
        self.state.in_slideshow = page == AppPage::Slideshow;
        self.ui.redraw(cx);
    }

    fn open_slideshow(&mut self, cx: &mut Cx) {
        if self.state.image_paths.is_empty() {
            return;
        }
        if self.state.current_image_idx.is_none() {
            self.set_current_image(cx, Some(0));
        }
        self.set_page(cx, AppPage::Slideshow);
        self.refresh_photo_actions(cx);
    }

    fn close_slideshow(&mut self, cx: &mut Cx) {
        self.set_page(cx, AppPage::Gallery);
    }

    fn refresh_photo_actions(&mut self, cx: &mut Cx) {
        let name = self
            .state
            .current_image_idx
            .and_then(|i| self.state.image_paths.get(i))
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        self.ui.label(cx, ids!(photo_title)).set_text(cx, name);
    }

    fn navigate_left(&mut self, cx: &mut Cx) {
        if let Some(idx) = self.state.current_image_idx.filter(|&i| i > 0) {
            self.set_current_image(cx, Some(idx - 1));
        }
    }

    fn navigate_right(&mut self, cx: &mut Cx) {
        if let Some(idx) = self
            .state
            .current_image_idx
            .filter(|&i| i + 1 < self.state.num_images())
        {
            self.set_current_image(cx, Some(idx + 1));
        }
    }

    fn set_current_image(&mut self, cx: &mut Cx, image_idx: Option<usize>) {
        self.state.current_image_idx = image_idx;
        self.state.rotation = 0.0;
        if let Some(mut zv) = self
            .ui
            .widget(cx, ids!(slideshow.image_view))
            .borrow_mut::<crate::widgets::zoomable_view::ZoomableView>()
        {
            zv.reset_zoom(cx);
        }
        let image = self.ui.image(cx, ids!(slideshow.image_view.image));
        let target = image_idx.and_then(|i| self.state.image_paths.get(i));
        if let Some(image_path) = target {
            let _ = image.load_image_file_by_path_async(cx, image_path);
        } else {
            let _ = image.load_image_dep_by_path(cx, "");
        }
        self.refresh_photo_actions(cx);
        self.ui.redraw(cx);
    }

    fn handle_open_image(&mut self, cx: &mut Cx, target_idx: usize) {
        if target_idx >= self.state.image_paths.len() {
            return;
        }
        self.set_current_image(cx, Some(target_idx));
        self.set_page(cx, AppPage::Slideshow);
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        #[cfg(feature = "tweaker")]
        makepad_widgets_tweaker::link(vm);
        makepad_widgets::script_mod(vm);
        crate::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if matches!(event, Event::Draw(_)) && !self.state.bootstrapped {
            self.state.bootstrapped = true;
            if std::env::var_os("MAKEPAD_FOLDER").is_some() {
                self.load_image_paths(cx);
            }
            #[cfg(feature = "tweaker")]
            if std::env::var("MAKEPAD_TWEAKER").as_deref() == Ok("1") {
                makepad_widgets_tweaker::tweaker::set_tweak_on(cx, true);
            }
        }
        if std::env::var_os("MAKEPAD_FOLDER").is_some() && matches!(event, Event::Draw(_)) {
            self.handle_scan_batch(cx);
        }
        self.match_event(cx, event);
        if let Event::KeyDown(ke) = event {
            match ke.key_code {
                KeyCode::Escape if self.state.in_slideshow => self.close_slideshow(cx),
                // 裸方向键翻页；Ctrl+方向键交给 ZoomableView 旋转。
                KeyCode::ArrowLeft if self.state.in_slideshow && !ke.modifiers.control => {
                    self.navigate_left(cx)
                }
                KeyCode::ArrowRight if self.state.in_slideshow && !ke.modifiers.control => {
                    self.navigate_right(cx)
                }
                #[cfg(feature = "tweaker")]
                KeyCode::F9 if !ke.is_repeat => {
                    let on = !makepad_widgets_tweaker::tweaker::tweak_is_on();
                    makepad_widgets_tweaker::tweaker::set_tweak_on(cx, on);
                }
                _ => {}
            }
        }
        if let Event::WindowDragQuery(dq) = event {
            let main_window = self.ui.window(cx, ids!(main_window));
            if Some(dq.window_id) == main_window.window_id() {
                let btn_rect = self.ui.button(cx, ids!(open_folder_btn)).area().rect(cx);
                if btn_rect.contains(dq.abs) {
                    dq.response.set(WindowDragQueryResponse::Client);
                    cx.set_cursor(MouseCursor::Default);
                }
            }
        }
        let mut scope = Scope::with_data(&mut self.state);
        self.ui.handle_event(cx, event, &mut scope);
    }
}

impl MatchEvent for App {
    fn handle_signal(&mut self, cx: &mut Cx) {
        self.handle_scan_batch(cx);
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        for action in actions.iter() {
            if let Some(total) = action.downcast_ref::<ScanTotal>() {
                self.state.scan_total = total.total;
                if total.total == 0 {
                    self.finish_to_gallery(cx);
                } else {
                    self.set_phase(cx, ScanPhase::Scanning);
                    self.maybe_finish(cx);
                }
            }
            if let Some(wa) = action.downcast_ref::<WidgetAction>() {
                if let Some(open) = wa.action.downcast_ref::<OpenImage>() {
                    self.handle_open_image(cx, open.image_index);
                }
                if let Some(pick) = wa.action.downcast_ref::<FilmStripPick>() {
                    self.set_current_image(cx, Some(pick.image_index));
                }
            }
        }

        if self.ui.button(cx, ids!(open_folder_btn)).clicked(actions) {
            self.load_image_paths(cx);
        }
        if self.ui.button(cx, ids!(slideshow_button)).clicked(actions) {
            self.open_slideshow(cx);
        }

        // 单图视图操作
        if self.ui.button(cx, ids!(photo_back_btn)).clicked(actions) {
            self.close_slideshow(cx);
        }
        if self.ui.button(cx, ids!(navigate_left)).clicked(actions) {
            self.navigate_left(cx);
        }
        if self.ui.button(cx, ids!(navigate_right)).clicked(actions) {
            self.navigate_right(cx);
        }
    }
}

app_main!(App);
