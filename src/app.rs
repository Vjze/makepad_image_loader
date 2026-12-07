use makepad_widgets::*;
use std::path::PathBuf;
use std::sync::Arc;

use crate::actions::{OpenImage, ScanTotal};
use crate::scan::{ScanPhase, Shared};
use crate::state::State;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let LEFT_ARROW = crate_resource("self://resources/left_arrow.svg");
    let RIGHT_ARROW = crate_resource("self://resources/right_arrow.svg");

    let CaptionChromeToggle = ButtonFlatterIcon {
                width: 36.0
                height: 28.0
                icon_walk: Walk {width: 16.0 height: 16.0}
                draw_bg +: {
                    color: #x474747
                    color_hover: #x525252
                    color_down: #x414141
                    border_radius: 4.0
                }
                draw_icon +: {
                    svg: crate_resource("self://src/resources/icon_sidebar_toggle.svg")
                    color: #xCBCBCB
                }
            }
    // 顶部命令栏：左侧面包屑标题 + 中间搜索框 + 右侧操作按钮。
    // 参考 Windows 11 照片 / FastStone 的「工具栏」区：把原来散落的
    // 打开/计数/幻灯片收进一条统一的 bar，视觉上更像现代图片管理器。
    // 搜索框目前是纯外观占位（不接 filter_image_paths，那需要改配套函数）。
    let MenuBar = View {
        width: Fill,
        height: 52,
        flow: Right,
        align: VCenter,
        padding: Inset{ left: 18.0, right: 14.0 }
        show_bg: true,
        draw_bg +: { color: #x202126 }

        breadcrumb := Label {
            text: "图片库",
            margin: Inset{ right: 18.0 }
            draw_text +: {
                text_style +: { font_size: 14.0 }
                color: #e8e9f0
            }
        }
        search_placeholder := TextInputFlat {
            width: Fill
            height: Fit
            empty_text: "搜索图片…"
            margin: Inset{ right: 12.0 }
        }
        all := Label {
            text: "共: 0张",
            margin: Inset{ right: 10.0 }
            draw_text +: { color: #9a9db0 }
        }
        search_btn := Button {
            text: "打开文件夹",
            margin: Inset{ right: 6.0 }
        }
        slideshow_button := Button {
            text: "幻灯片"
        }
    }

    // 扫描进度条：只在扫描期间显示，由 App 在 Event::Signal 中刷新。
    // 用 Makepad 内置的 ProgressBar，三状态一一对应：
    //   Start    → value = -1.0（不确定态，扫动条，不显示百分比）
    //   Scanning → value = 已发现张数 / 总张数（确定态，自带百分比）
    //   Done     → 整个 ScanBar 隐藏
    let ScanBar = View {
        width: Fill,
        height: 40,
        flow: Right,
        align: VCenter,
        visible: false,
        show_bg: true,
        draw_bg +: { color: #x24252d }
        padding: Inset{ left: 18.0, top: 6.0, right: 14.0, bottom: 6.0 }

        scan_status := Label {
            text: "正在统计图片总数…",
            margin: Inset{ right: 8.0 }
            draw_text +: { color: #c8cbd8 }
        }
        Filler {}
        scan_progress := ProgressBar {
            width: 220,
            height: 16,
            show_percent: true,
            value: -1.0,
        }
    }

    let ImageBrowser = View {
        width: Fill,
        height: Fill,
        flow: Down,
        MenuBar {}
        scan_bar := ScanBar {}
        mod.widgets.ImageGrid {}
    }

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

    let SlideshowOverlay = View {
        height: Fill,
        width: Fill,

        navigate_left := SlideshowNavigateButton {
            draw_icon +: { svg: LEFT_ARROW }
        }
        Filler {}
        navigate_right := SlideshowNavigateButton {
            draw_icon +: { svg: RIGHT_ARROW }
        }
    }

    let Slideshow = View {
        flow: Overlay,

        image_view := mod.widgets.ZoomableView {
            image := Image {
                width: Fill,
                height: Fill,
                fit: ImageFit.Smallest,
            }
        }

        overlay := SlideshowOverlay {}
    }

    // 侧边栏外壳：标题栏 + 文件树（文件夹视图）
    let FileTreeSideBar = View {
        width: Fill, height: Fill
        flow: Down
        show_bg: true,
        draw_bg +: { color: #x1e1f25 }
        header := View {
            width: Fill, height: 44
            padding: Inset{ left: 16.0, top: 0.0, right: 12.0, bottom: 0.0 }
            flow: Right
            align: VCenter
            show_bg: true,
            draw_bg +: { color: #x202126 }
            title_label := Label {
                text: "文件夹"
                draw_text +: {
                    text_style +: { font_size: 13.0 }
                    color: #d8dae4
                }
            }
        }
        mod.widgets.FileTreePanel {}
    }

    // ContentView：主内容区（PageFlip + 底部状态栏）
    let ContentView = View {
        width: Fill, height: Fill
        flow: Down
        page_flip := PageFlip {
            width: Fill, height: Fill
            active_page: @image_browser
            image_browser := ImageBrowser {}
            slideshow := Slideshow {}
        }
        // 底部状态栏：模仿 Windows 11 照片的状态栏，显示总数与视图提示。
        status_bar := View {
            width: Fill, height: 30
            flow: Right
            align: VCenter
            padding: Inset{ left: 18.0, right: 14.0 }
            show_bg: true,
            draw_bg +: { color: #x202126 }
            status_hint := Label {
                text: "网格视图"
                draw_text +: {
                    text_style +: { font_size: 11.0 }
                    color: #8a8d9e
                }
            }
        }
    }

    // 整个应用背景：去掉花哨的渐变圆，改成干净的深色纯色（现代照片管理器风格）。
    let AppBody = View {
        width: Fill, height: Fill
        flow: Overlay
        show_bg: true,
        draw_bg +: { color: #x181920 }
        split_view := Splitter {
            width: Fill, height: Fill
            axis: SplitterAxis.Horizontal
            align: SplitterAlign.FromA(0.0)
            size: 1.0
            min_vertical: 0.0
            min_horizontal: 0.0
            draw_bg +: {
                color: #x343643
                color_hover: #x4a4d5e
                color_drag: #x5a7ac0
                border_radius: 0.5
                splitter_pad: 0.5
            }
            a: FileTreeSideBar {}
            b: ContentView {}
        }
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
                        filetree_btn := CaptionChromeToggle {}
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
                window.title: "Image_Loader"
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
        // headless 验收：设 `MAKEPAD_FOLDER` 时跳过系统对话框（脚本无法驱动 rfd），
        // 直接加载该目录，使 `MAKEPAD_HAL_SCRIPT` 能无交互复刻「加载文件夹→滚动→截图」。
        let path = if let Some(folder) = std::env::var_os("MAKEPAD_FOLDER") {
            PathBuf::from(folder)
        } else {
            let Some(p) = rfd::FileDialog::new().pick_folder() else {
                return;
            };
            p.to_path_buf()
        };

        // 换一份新的共享状态：旧后台任务握着旧 Arc，结果写进没人读的旧 Arc，
        // 天然作废 —— 不再需要 generation 计数与逐条比对。
        self.state.shared = Arc::new(Shared::default());
        self.state.image_paths.clear();
        self.state.filtered_image_idxs.clear();
        self.state.loaded_image_idxs.clear();
        self.state.thumb_textures.clear();
        self.state.thumb_order.clear();
        self.state.thumb_in_flight.clear();
        self.state.failed_image_idxs.clear();
        self.state.file_tree_data = None;
        self.state.current_image_idx = None;
        self.state.scan_total = 0;

        // 进入「开始」状态：进度条不确定态、"打开文件夹"按钮关闭。
        self.set_phase(cx, ScanPhase::Start);

        // 后台扫描：Makepad 自带 TaskPool（Background 优先级，CPU 预算自动让路给 UI）。
        // 扫描逻辑复用公共 crate（与 Xilem / gpui 版一致）。
        let shared = Arc::clone(&self.state.shared);
        if !crate::scan::spawn_scan(cx, path, shared) {
            // 任务池不可用：别留一个永远转不出来的进度条。
            self.set_phase(cx, ScanPhase::Done);
        }
        self.ui.redraw(cx);
    }

    /// 应用扫描状态：进度条形态 + "打开文件夹"按钮可用性。
    ///
    /// 按钮状态**只在这里**改：`Start`/`Scanning` 关闭，`Done` 打开。
    /// （`handle_actions` 只在有 action 时才触发，所以 `handle_signal` 里还要
    /// 再断言一次按钮状态，见下。）
    fn set_phase(&mut self, cx: &mut Cx, phase: ScanPhase) {
        self.state.phase = phase;

        // 按钮：只有扫描结束才允许再选文件夹。
        let enabled = phase.allows_open_folder();
        self.ui
            .button(cx, ids!(search_btn))
            .set_enabled(cx, enabled);

        match phase {
            ScanPhase::Start => {
                self.ui.view(cx, ids!(scan_bar)).set_visible(cx, true);
                // value < 0 = 不确定态（扫动条），此时不显示百分比。
                self.ui
                    .progress_bar(cx, ids!(scan_progress))
                    .set_value(cx, -1.0);
                self.ui
                    .label(cx, ids!(scan_status))
                    .set_text(cx, "正在统计图片总数…");
                self.ui.label(cx, ids!(all)).set_text(cx, "统计中…");
            }
            ScanPhase::Scanning => {
                self.ui.view(cx, ids!(scan_bar)).set_visible(cx, true);
                self.refresh_progress(cx);
            }
            ScanPhase::Done => {
                self.ui.view(cx, ids!(scan_bar)).set_visible(cx, false);
                let all = self.ui.label(cx, ids!(all));
                all.set_text(cx, &format!("共: {}张", self.state.image_paths.len()));
            }
        }
        self.ui.redraw(cx);
    }

    /// 刷新进度条与状态文字（`Scanning` 态）。
    fn refresh_progress(&mut self, cx: &mut Cx) {
        let found = self.state.image_paths.len();
        let total = self.state.scan_total;
        let ratio = if total == 0 {
            0.0
        } else {
            found as f64 / total as f64
        };
        self.ui
            .progress_bar(cx, ids!(scan_progress))
            .set_value(cx, ratio);

        let current = self.state.shared.scan.lock().unwrap().current.clone();
        let short: String = current.chars().take(32).collect();
        let status = self.ui.label(cx, ids!(scan_status));
        status.set_text(cx, &format!("扫描中 {}/{} · {}", found, total, short));
        let all = self.ui.label(cx, ids!(all));
        all.set_text(cx, &format!("已发现: {}张", found));
    }

    /// 扫描完成判定：已发现张数达到总数 **且** 目录树已到齐 → 进入 `Done`。
    ///
    /// 放在 `handle_signal` 与 `handle_actions` 两处都调用：总数走 action、增量走
    /// signal，两条通路到达顺序不定，任何一边都要能补上判定。
    ///
    /// 返回是否发生了状态迁移。
    fn maybe_finish(&mut self, cx: &mut Cx) -> bool {
        if self.state.phase != ScanPhase::Scanning {
            return false;
        }
        let found = self.state.image_paths.len();
        if found < self.state.scan_total {
            return false;
        }
        if self.state.file_tree_data.is_none() {
            return false; // 目录树还没到，等下一次 signal
        }
        self.set_phase(cx, ScanPhase::Done);
        // 规范化过滤索引并加载第一张（与原同步版扫描完成后的行为一致）。
        self.filter_image_paths(cx, "");
        true
    }

    /// 消费后台扫描的增量。
    ///
    /// 后台线程写完共享状态后调 `SignalToUI::set_ui_signal()` 叫醒 UI，
    /// 事件循环把控制权交回这里 —— 一次 `take_scan` 取走期间积累的全部结果。
    ///
    /// signal 是**电平触发且合并**的（一次唤醒对应一次 `Event::Signal`），
    /// 所以数据必须走队列而不是单值槽位 —— 队列保证一次唤醒能取走全部结果。
    fn handle_scan_batch(&mut self, cx: &mut Cx) {
        let batch = self.state.shared.take_scan();
        let mut changed = false;

        if !batch.items.is_empty() {
            for (idx, path) in batch.items {
                // index 由 scanner 顺序生成，必须与 image_paths 下标严格对齐。
                if idx == self.state.image_paths.len() {
                    self.state.image_paths.push(path);
                    self.state.filtered_image_idxs.push(idx);
                }
            }
            changed = true;
        }
        if let Some(tree) = batch.tree {
            self.state.file_tree_data = Some(tree);
            self.state.file_tree_open = true;
            let splitter = self.ui.splitter(cx, ids!(split_view));
            splitter.set_align(cx, SplitterAlign::FromA(200.0));
            changed = true;
        }
        if changed && self.state.phase == ScanPhase::Scanning {
            self.refresh_progress(cx);
        }
        // 「当前数量 == 总数」→ Done
        if self.maybe_finish(cx) {
            changed = true;
        }
        // 按钮状态复述：handle_actions 只在有 action 时才触发，这里再断言一次，
        // 免得任务结束后按钮还停在灰色不可点。
        self.ui
            .button(cx, ids!(search_btn))
            .set_enabled(cx, self.state.phase.allows_open_folder());
        if changed {
            self.ui.redraw(cx);
        }
    }

    pub fn filter_image_paths(&mut self, _cx: &mut Cx, query: &str) {
        self.state.filtered_image_idxs.clear();
        let needle = query.to_lowercase();
        for (image_idx, image_path) in self.state.image_paths.iter().enumerate() {
            // 非 UTF-8 路径不能 panic；大小写折叠也更符合搜索直觉。
            if image_path
                .to_string_lossy()
                .to_lowercase()
                .contains(&needle)
            {
                self.state.filtered_image_idxs.push(image_idx);
            }
        }
        // 只重建过滤索引，不在这里触发全图解码：扫描完成时通常用户根本没进幻灯片。
        self.state.current_image_idx = None;
    }
    fn open_slideshow(&mut self, cx: &mut Cx) {
        self.state.in_slideshow = true;
        // 从工具栏按钮进入幻灯片时才真正加载第一张，避免后台无谓解码。
        if self.state.current_image_idx.is_none() && !self.state.filtered_image_idxs.is_empty() {
            self.set_current_image(cx, Some(0));
        }
        self.ui
            .page_flip(cx, ids!(page_flip))
            .set_active_page(cx, live_id!(slideshow));
    }

    fn navigate_left(&mut self, cx: &mut Cx) {
        if let Some(image_idx) = self.state.current_image_idx.filter(|&idx| idx > 0) {
            self.set_current_image(cx, Some(image_idx - 1));
        }
    }

    fn navigate_right(&mut self, cx: &mut Cx) {
        if let Some(image_idx) = self
            .state
            .current_image_idx
            .filter(|image_idx| image_idx + 1 < self.state.num_images())
        {
            self.set_current_image(cx, Some(image_idx + 1));
        }
    }

    fn set_current_image(&mut self, cx: &mut Cx, image_idx: Option<usize>) {
        self.state.current_image_idx = image_idx;
        // 重置缩放/平移（缩放状态由 ZoomableView 内部管理）。
        if let Some(mut zv) = self
            .ui
            .widget(cx, ids!(slideshow.image_view))
            .borrow_mut::<crate::widgets::zoomable_view::ZoomableView>()
        {
            zv.reset_zoom(cx);
        }
        let image = self.ui.image(cx, ids!(slideshow.image_view.image));
        // 过滤结果可能在扫描/切换期间变化，用 get 链式取，避免越界 panic。
        let target = self
            .state
            .current_image_idx
            .and_then(|i| self.state.filtered_image_idxs.get(i).copied())
            .and_then(|i| self.state.image_paths.get(i));
        if let Some(image_path) = target {
            let _ = image.load_image_file_by_path_async(cx, image_path);
        } else {
            let _ = image.load_image_dep_by_path(cx, "");
        }
        self.ui.redraw(cx);
    }

    // 仅负责协调组件发来的 OpenImage 命令。
    // target_idx 是“原始图片索引”（image_paths 下标），在此转成过滤后的下标。
    fn handle_open_image(&mut self, cx: &mut Cx, target_idx: usize) {
        if target_idx >= self.state.image_paths.len() {
            return;
        }
        if let Some(pos) = self
            .state
            .filtered_image_idxs
            .iter()
            .position(|&i| i == target_idx)
        {
            self.set_current_image(cx, Some(pos));
        } else {
            // 目标图片不在当前过滤结果中：直接加载该图（current_image_idx 置空表示非过滤定位）
            self.state.current_image_idx = None;
            let image = self.ui.image(cx, ids!(slideshow.image_view.image));
            let _ = image.load_image_file_by_path_async(cx, &self.state.image_paths[target_idx]);
        }
        self.open_slideshow(cx);
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        // tweaker::link 必须在第一次 script_mod 之前调用：它只是把 tweaker_mod
        // 挂到 WindowFamilies 上，真正注册由后面的 script_mod 完成。
        #[cfg(feature = "tweaker")]
        makepad_widgets_tweaker::link(vm);
        // 必须用聚合入口 script_mod（= theme_mod + widgets_mod + desktop_style），
        // 不能只调 widgets_mod —— 前者才创建 mod.prelude / mod.theme / mod.themes，
        // 后者第 876 行就要用它们，缺了会在 DSL 编译期刷出几百条 "property not found"。
        makepad_widgets::script_mod(vm);
        crate::script_mod(vm);
        self::script_mod(vm)
    }
    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        // 首帧若 `MAKEPAD_FOLDER` 存在，自动加载该目录（绕过系统对话框），仅触发一次。
        if matches!(event, Event::Draw(_)) && !self.state.bootstrapped {
            self.state.bootstrapped = true;
            if std::env::var_os("MAKEPAD_FOLDER").is_some() {
                self.load_image_paths(cx);
            }
            // 无交互验证 tweaker 面板：MAKEPAD_TWEAKER=1 首帧直接打开。
            // 正常交互用 F9 切换（见下方 KeyCode 分支），两者都不依赖 devtools 开关。
            #[cfg(feature = "tweaker")]
            if std::env::var("MAKEPAD_TWEAKER").as_deref() == Ok("1") {
                makepad_widgets_tweaker::tweaker::set_tweak_on(cx, true);
            }
        }
        // headless 自动化：后台扫描线程的 `SignalToUI` 在 offscreen 下可能不被自动化事件循环
        // 泵到，导致扫描卡在 0%、缩略图永不出现、`wait_frame` 因等不到重绘而阻塞。这里在
        // headless 模式下每帧主动消费扫描增量，保证无交互时扫描与缩略图也能推进。
        // 正常交互模式仍走 `Event::Signal`，不受影响（此处不执行）。
        if std::env::var_os("MAKEPAD_FOLDER").is_some() && matches!(event, Event::Draw(_)) {
            self.handle_scan_batch(cx);
        }
        self.match_event(cx, event);
        // 后台任务调 SignalToUI::set_ui_signal() 后，事件循环投递 Event::Signal；
        // 由 MatchEvent::handle_signal 统一消费（见下）。
        if let Event::KeyDown(ke) = event {
            match ke.key_code {
                KeyCode::Escape => {
                    self.state.in_slideshow = false;
                    self.ui
                        .page_flip(cx, ids!(page_flip))
                        .set_active_page(cx, live_id!(image_browser));
                }
                KeyCode::ArrowLeft if self.state.in_slideshow => self.navigate_left(cx),
                KeyCode::ArrowRight if self.state.in_slideshow => self.navigate_right(cx),
                // F9 程序化切换 tweaker：官方 F12 需要 --devtools / MAKEPAD_DEVTOOLS=1，
                // 这里直接调 set_tweak_on，普通运行也能开关面板。
                #[cfg(feature = "tweaker")]
                KeyCode::F9 if !ke.is_repeat => {
                    let on = !makepad_widgets_tweaker::tweaker::tweak_is_on();
                    makepad_widgets_tweaker::tweaker::set_tweak_on(cx, on);
                }
                _ => {}
            }
        }
        // caption_bar 里的侧边栏按钮不是窗口拖动柄：命中它时把拖动查询改为
        // Client，否则按住按钮拖窗口会移动整个窗口而不是点按钮。
        if let Event::WindowDragQuery(dq) = event {
            let main_window = self.ui.window(cx, ids!(main_window));
            if Some(dq.window_id) == main_window.window_id() {
                let sidebar_rect = self.ui.button(cx, ids!(filetree_btn)).area().rect(cx);
                if sidebar_rect.contains(dq.abs) {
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
    /// 后台任务（Makepad TaskPool）写完共享状态后调 `SignalToUI::set_ui_signal()`，
    /// 事件循环把控制权交回这里：`Event::Signal` 一到就把共享状态里的增量全部取走。
    ///
    /// signal 是**电平触发且合并**的（一次唤醒对应一次 Event::Signal），
    /// 所以数据必须走队列而不是单个槽位 —— 队列保证一次唤醒能取走期间积累的全部结果。
    fn handle_signal(&mut self, cx: &mut Cx) {
        self.handle_scan_batch(cx);
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        for action in actions.iter() {
            // 后台扫描线程回传的**图片总数**：走 action 通道，产出的是裸 action，
            // 直接 downcast，不要套 `WidgetAction`。
            if let Some(total) = action.downcast_ref::<ScanTotal>() {
                self.state.scan_total = total.total;
                if total.total == 0 {
                    // 0 张：直接跳到结束状态。
                    self.set_phase(cx, ScanPhase::Done);
                } else {
                    self.set_phase(cx, ScanPhase::Scanning);
                }
                // 增量可能已经先到了（action 与 signal 是两条独立通路，顺序不定），
                // 这里补一次完成判定。
                self.maybe_finish(cx);
            }
            // 组件各自处理完自身 action 后，通过 OpenImage 命令请求 App 协调。
            // 注意：cx.widget_action 发出的顶层 action 是 WidgetAction，
            // 真正的 OpenImage 包在 WidgetAction.action 里，需要两层 downcast。
            if let Some(wa) = action.downcast_ref::<WidgetAction>()
                && let Some(open) = wa.action.downcast_ref::<OpenImage>()
            {
                self.handle_open_image(cx, open.image_index);
            }
        }
        // App 壳控件（无独立组件）直接响应
        if self.ui.button(cx, ids!(search_btn)).clicked(actions) {
            self.load_image_paths(cx);
        }
        if self.ui.button(cx, ids!(slideshow_button)).clicked(actions) {
            self.open_slideshow(cx);
        }
        if self.ui.button(cx, ids!(filetree_btn)).clicked(actions)
            && self.state.file_tree_data.is_some()
        {
            self.state.file_tree_open = !self.state.file_tree_open;
            let align = if self.state.file_tree_open {
                SplitterAlign::FromA(200.0)
            } else {
                SplitterAlign::FromA(0.0)
            };
            let splitter = self.ui.splitter(cx, ids!(split_view));
            splitter.set_align(cx, align);
            self.ui.redraw(cx);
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
