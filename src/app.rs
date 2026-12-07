use makepad_widgets::*;
use std::path::PathBuf;
use std::sync::Arc;

use crate::actions::{OpenImage, ScanTotal};
use crate::scan::{ScanPhase, Shared};
use crate::state::{LibraryView, State};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let LEFT_ARROW = crate_resource("self://resources/left_arrow.svg");
    let RIGHT_ARROW = crate_resource("self://resources/right_arrow.svg");
    let ICON_PHOTO = crate_resource("self://src/resources/icon_photos.svg");
    let ICON_SEARCH = crate_resource("self://src/resources/looking_glass.svg");
    let ICON_MAP = crate_resource("self://src/resources/icon_map.svg");
    let ICON_ALBUMS = crate_resource("self://src/resources/icon_albums.svg");
    let ICON_FAVORITES = crate_resource("self://src/resources/icon_favorites.svg");
    let ICON_ARCHIVE = crate_resource("self://src/resources/icon_archive.svg");
    let ICON_UPLOAD = crate_resource("self://src/resources/icon_upload.svg");

    let CaptionChromeToggle = ButtonFlatterIcon {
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
            svg: crate_resource("self://src/resources/icon_sidebar_toggle.svg")
            color: #x9a9a9e
        }
    }

    // Immich 侧栏导航项：图标 + 文字，左侧紫色指示条表示当前选中。
    let NavIndicator = RoundedView {
        width: 3, height: 20
        margin: Inset{ left: 8.0, right: 10.0 }
        show_bg: true,
        visible: false,
        draw_bg +: { color: #x7c5cff border_radius: 1.5 }
    }

    let NavItem = ButtonFlatter {
        width: Fill, height: 38
        flow: Right
        align: VCenter
        margin: Inset{ left: 24.0 }
        padding: Inset{ left: 0.0, right: 12.0 }
        spacing: 14.0
        icon_walk: Walk{ width: 19.0 height: 19.0 }
        draw_bg +: {
            color: #x00000000
            color_hover: #x252525
            color_down: #x2d2d2d
            border_radius: 6.0
        }
        draw_text +: {
            text_style +: { font_size: 13.0 }
            color: #xadadb0
            color_hover: #xf2f2f4
        }
        draw_icon +: { color: #xa8a8ae }
    }

    // 顶部工具条：Immich 的居中长搜索框 + 右侧图标按钮。
    let Toolbar = SolidView {
        width: Fill,
        height: 64,
        flow: Right,
        align: VCenter,
        padding: Inset{ left: 24.0, right: 20.0 }
        show_bg: true,
        draw_bg +: { color: #x121212 }

        all := Label {
            text: "Photos"
            margin: Inset{ right: 12.0 }
            draw_text +: {
                text_style +: { font_size: 12.0 }
                color: #x8e8e94
            }
        }
        Filler {}
        search_placeholder := TextInputFlat {
            width: 240,
            height: 38,
            empty_text: "Search your photos"
        }
        Filler {}
        search_btn := ButtonFlatterIcon {
            width: 40, height: 40
            margin: Inset{ left: 8.0 }
            icon_walk: Walk{ width: 20.0 height: 20.0 }
            draw_icon +: { svg: ICON_UPLOAD color: #xc4c4c8 }
        }
        slideshow_button := ButtonFlatterIcon {
            width: 40, height: 40
            margin: Inset{ left: 4.0 }
            icon_walk: Walk{ width: 19.0 height: 19.0 }
            draw_icon +: { svg: ICON_PHOTO color: #xc4c4c8 }
        }
        avatar := RoundedView {
            width: 30, height: 30
            margin: Inset{ left: 12.0 }
            show_bg: true,
            draw_bg +: { color: #x7c5cff border_radius: 15.0 }
        }
    }

    // 扫描进度条：三状态对应不确定态 / 确定态 / 隐藏。
    let ScanBar = SolidView {
        width: Fill,
        height: 40,
        flow: Right,
        align: VCenter,
        visible: false,
        show_bg: true,
        draw_bg +: { color: #x1b1b1b }
        padding: Inset{ left: 24.0, top: 6.0, right: 20.0, bottom: 6.0 }

        scan_status := Label {
            text: "正在统计图片总数…"
            margin: Inset{ right: 8.0 }
            draw_text +: { color: #xc8cbd8 }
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
        Toolbar {}
        scan_bar := ScanBar {}
        mod.widgets.ImageGrid {}
    }

    // Albums 页：把本地文件夹树当作 Immich 的相册列表。
    let AlbumsView = SolidView {
        width: Fill, height: Fill
        flow: Down
        show_bg: true,
        draw_bg +: { color: #x000000 }
        albums_title := Label {
            text: "Albums"
            margin: Inset{ left: 24.0, top: 20.0, bottom: 12.0 }
            draw_text +: {
                text_style +: { font_size: 22.0 }
                color: #f0f0f2
            }
        }
        mod.widgets.FileTreePanel {}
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

    // Immich 单图视图：顶部操作条 + 大图 + 左右翻页热区。
    let Slideshow = SolidView {
        width: Fill, height: Fill
        flow: Down
        show_bg: true,
        draw_bg +: { color: #x000000 }

        photo_toolbar := SolidView {
            width: Fill, height: 56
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
            fav_button := PhotoToolButton { text: "♡" }
            archive_button := PhotoToolButton { text: "归档" }
        }

        photo_stage := View {
            width: Fill, height: Fill
            flow: Overlay
            image_view := mod.widgets.ZoomableView {
                image := Image {
                    width: Fill,
                    height: Fill,
                    fit: ImageFit.Smallest,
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
    }

    // Immich 左侧导航栏：顶部 logo + 两组导航 + 底部存储信息。
    let FileTreeSideBar = SolidView {
        width: Fill, height: Fill
        flow: Down
        show_bg: true,
        draw_bg +: { color: #x151515 }

        brand := View {
            width: Fill, height: 64
            flow: Right, align: VCenter
            padding: Inset{ left: 22.0, right: 16.0 }
            brand_mark := RoundedView {
                width: 22, height: 22
                show_bg: true,
                draw_bg +: { color: #x7c5cff border_radius: 11.0 }
                margin: Inset{ right: 12.0 }
            }
            brand_label := Label {
                text: "immich"
                draw_text +: {
                    text_style +: { font_size: 18.0 }
                    color: #xf2f2f5
                }
            }
        }

        nav_photos_row := View {
            width: Fill, height: 38
            flow: Right, align: VCenter
            indicator_photos := NavIndicator {}
            nav_photos := NavItem {
                text: "Photos"
                draw_icon +: { svg: ICON_PHOTO }
            }
        }
        nav_search_row := View {
            width: Fill, height: 38
            flow: Right, align: VCenter
            indicator_search := NavIndicator {}
            nav_search := NavItem {
                text: "Search"
                draw_icon +: { svg: ICON_SEARCH }
            }
        }
        nav_map_row := View {
            width: Fill, height: 38
            flow: Right, align: VCenter
            indicator_map := NavIndicator {}
            nav_map := NavItem {
                text: "Map"
                draw_icon +: { svg: ICON_MAP }
            }
        }

        section_library := Label {
            text: "LIBRARY"
            margin: Inset{ left: 24.0, top: 24.0, bottom: 8.0 }
            draw_text +: {
                text_style +: { font_size: 10.0 }
                color: #x6e6e74
            }
        }
        nav_albums_row := View {
            width: Fill, height: 38
            flow: Right, align: VCenter
            indicator_albums := NavIndicator {}
            nav_albums := NavItem {
                text: "Albums"
                draw_icon +: { svg: ICON_ALBUMS }
            }
        }
        nav_favorites_row := View {
            width: Fill, height: 38
            flow: Right, align: VCenter
            indicator_favorites := NavIndicator {}
            nav_favorites := NavItem {
                text: "Favorites"
                draw_icon +: { svg: ICON_FAVORITES }
            }
        }
        nav_archive_row := View {
            width: Fill, height: 38
            flow: Right, align: VCenter
            indicator_archive := NavIndicator {}
            nav_archive := NavItem {
                text: "Archive"
                draw_icon +: { svg: ICON_ARCHIVE }
            }
        }

        Filler {}

        storage := View {
            width: Fill, height: 92
            flow: Down
            padding: Inset{ left: 22.0, right: 22.0, top: 12.0 }
            storage_title := Label {
                text: "Storage"
                draw_text +: {
                    text_style +: { font_size: 12.0 }
                    color: #x9a9aa0
                }
            }
            storage_progress := ProgressBar {
                width: Fill, height: 6
                value: 0.0
                margin: Inset{ top: 10.0, bottom: 8.0 }
            }
            storage_label := Label {
                text: "0 photos · local library"
                draw_text +: {
                    text_style +: { font_size: 10.0 }
                    color: #x6e6e74
                }
            }
        }
    }

    let ContentView = View {
        width: Fill, height: Fill
        flow: Down
        page_flip := PageFlip {
            width: Fill, height: Fill
            active_page: @image_browser
            image_browser := ImageBrowser {}
            albums_view := AlbumsView {}
            slideshow := Slideshow {}
        }
    }

    // Immich 是纯黑底：去掉旧版的三团渐变光晕。
    let AppBody = SolidView {
        width: Fill, height: Fill
        flow: Overlay
        show_bg: true,
        draw_bg +: { color: #x000000 }

        split_view := Splitter {
            width: Fill, height: Fill
            axis: SplitterAxis.Horizontal
            align: SplitterAlign.FromA(0.0)
            size: 1.0
            min_vertical: 0.0
            min_horizontal: 0.0
            draw_bg +: {
                color: #x252525
                color_hover: #x3a3a3a
                color_drag: #x7c5cff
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
                window.title: "Immich"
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
        self.state.filtered_image_idxs.clear();
        self.state.grid_items.clear();
        self.state.image_dates.clear();
        self.state.loaded_image_idxs.clear();
        self.state.thumb_textures.clear();
        self.state.thumb_order.clear();
        self.state.thumb_in_flight.clear();
        self.state.failed_image_idxs.clear();
        self.state.favorites.clear();
        self.state.archived.clear();
        self.state.file_tree_data = None;
        self.state.current_image_idx = None;
        self.state.current_image_orig_idx = None;
        self.state.scan_total = 0;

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
        self.ui.button(cx, ids!(search_btn)).set_enabled(cx, enabled);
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
        let short: String = current.chars().take(32).collect();
        self.ui.label(cx, ids!(scan_status)).set_text(cx, &format!("扫描中 {}/{} · {}", found, total, short));
    }

    fn maybe_finish(&mut self, cx: &mut Cx) -> bool {
        if self.state.phase != ScanPhase::Scanning {
            return false;
        }
        if self.state.image_paths.len() < self.state.scan_total {
            return false;
        }
        if self.state.file_tree_data.is_none() {
            return false;
        }
        self.set_phase(cx, ScanPhase::Done);
        self.state.rebuild_image_dates();
        let query = self.state.search_query.clone();
        self.filter_image_paths(cx, &query);
        true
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
        if let Some(tree) = batch.tree {
            self.state.file_tree_data = Some(tree);
            self.state.file_tree_open = true;
            let splitter = self.ui.splitter(cx, ids!(split_view));
            splitter.set_align(cx, SplitterAlign::FromA(240.0));
            changed = true;
        }
        if changed && self.state.phase == ScanPhase::Scanning {
            self.refresh_progress(cx);
        }
        if self.maybe_finish(cx) {
            changed = true;
        }
        self.ui.button(cx, ids!(search_btn)).set_enabled(cx, self.state.phase.allows_open_folder());
        if changed {
            self.ui.redraw(cx);
        }
    }

    /// 搜索过滤：重建过滤索引 + 日期分组，并更新计数与存储信息。
    pub fn filter_image_paths(&mut self, cx: &mut Cx, query: &str) {
        self.state.search_query = query.to_string();
        let cols = self.state.max_images_per_row;
        self.state.rebuild_filtered(query, cols);
        self.refresh_count(cx);
        self.ui.redraw(cx);
    }

    /// 顶部计数 + 侧栏存储条。
    fn refresh_count(&mut self, cx: &mut Cx) {
        let shown = self.state.num_images();
        let total = self.state.image_paths.len();
        let query = self.state.search_query.trim();
        let text = if !query.is_empty() {
            format!("{} / {}", shown, total)
        } else {
            match self.state.view {
                LibraryView::Favorites => format!("Favorites · {}", shown),
                LibraryView::Archive => format!("Archive · {}", shown),
                LibraryView::Albums => format!("Albums · {}", shown),
                _ => format!("{} photos", total),
            }
        };
        self.ui.label(cx, ids!(all)).set_text(cx, &text);
        self.ui
            .label(cx, ids!(storage_label))
            .set_text(cx, &format!("{} photos · local library", total));
        let ratio = if total == 0 { 0.0 } else { shown as f64 / total as f64 };
        self.ui.progress_bar(cx, ids!(storage_progress)).set_value(cx, ratio);
    }

    /// 导航切换：真实内容切换 + 指示条高亮。
    fn set_view(&mut self, cx: &mut Cx, view: LibraryView) {
        self.state.view = view;
        let page = if view == LibraryView::Albums {
            live_id!(albums_view)
        } else {
            live_id!(image_browser)
        };
        self.ui.page_flip(cx, ids!(page_flip)).set_active_page(cx, page);
        let query = self.state.search_query.clone();
        let cols = self.state.max_images_per_row;
        self.state.rebuild_filtered(&query, cols);
        self.refresh_count(cx);
        self.refresh_nav(cx);
        self.ui.redraw(cx);
    }

    /// 左侧五个紫色指示条，当前视图亮起。
    fn refresh_nav(&mut self, cx: &mut Cx) {
        let v = self.state.view;
        let pairs = [
            (ids!(indicator_photos), v == LibraryView::Photos),
            (ids!(indicator_search), v == LibraryView::Search),
            (ids!(indicator_map), v == LibraryView::Search),
            (ids!(indicator_albums), v == LibraryView::Albums),
            (ids!(indicator_favorites), v == LibraryView::Favorites),
            (ids!(indicator_archive), v == LibraryView::Archive),
        ];
        for (id, on) in pairs {
            self.ui.view(cx, id).set_visible(cx, on);
        }
    }

    /// 在当前大图上切换收藏（Immich 的心形按钮）。
    fn toggle_favorite(&mut self, cx: &mut Cx) {
        let Some(image_idx) = self.state.current_image_orig_idx else {
            return;
        };
        if !self.state.favorites.remove(&image_idx) {
            self.state.favorites.insert(image_idx);
        }
        let on = self.state.favorites.contains(&image_idx);
        self.ui.button(cx, ids!(fav_button)).set_text(cx, if on { "♥" } else { "♡" });
        let query = self.state.search_query.clone();
        let cols = self.state.max_images_per_row;
        self.state.rebuild_filtered(&query, cols);
        self.refresh_count(cx);
        self.ui.redraw(cx);
    }

    /// 归档 / 取消归档：归档后从 Photos、Favorites 中隐藏，只在 Archive 出现。
    fn toggle_archive(&mut self, cx: &mut Cx) {
        let Some(image_idx) = self.state.current_image_orig_idx else {
            return;
        };
        if !self.state.archived.remove(&image_idx) {
            self.state.archived.insert(image_idx);
        }
        let on = self.state.archived.contains(&image_idx);
        self.ui.button(cx, ids!(archive_button)).set_text(cx, if on { "取归档" } else { "归档" });
        let query = self.state.search_query.clone();
        let cols = self.state.max_images_per_row;
        self.state.rebuild_filtered(&query, cols);
        self.refresh_count(cx);
        self.ui.redraw(cx);
    }

    fn open_slideshow(&mut self, cx: &mut Cx) {
        self.state.in_slideshow = true;
        if self.state.current_image_idx.is_none() && !self.state.filtered_image_idxs.is_empty() {
            self.set_current_image(cx, Some(0));
        }
        self.ui.page_flip(cx, ids!(page_flip)).set_active_page(cx, live_id!(slideshow));
        self.refresh_photo_actions(cx);
    }

    fn close_slideshow(&mut self, cx: &mut Cx) {
        self.state.in_slideshow = false;
        self.ui.page_flip(cx, ids!(page_flip)).set_active_page(cx, live_id!(image_browser));
        self.ui.redraw(cx);
    }

    fn refresh_photo_actions(&mut self, cx: &mut Cx) {
        let idx = self.state.current_image_orig_idx;
        let fav = idx.is_some_and(|i| self.state.favorites.contains(&i));
        let archived = idx.is_some_and(|i| self.state.archived.contains(&i));
        self.ui.button(cx, ids!(fav_button)).set_text(cx, if fav { "♥" } else { "♡" });
        self.ui.button(cx, ids!(archive_button)).set_text(cx, if archived { "取归档" } else { "归档" });
        let name = idx
            .and_then(|i| self.state.image_paths.get(i))
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        self.ui.label(cx, ids!(photo_title)).set_text(cx, name);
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
        self.state.current_image_orig_idx = image_idx
            .and_then(|i| self.state.filtered_image_idxs.get(i).copied());
        if let Some(mut zv) = self
            .ui
            .widget(cx, ids!(slideshow.image_view))
            .borrow_mut::<crate::widgets::zoomable_view::ZoomableView>()
        {
            zv.reset_zoom(cx);
        }
        let image = self.ui.image(cx, ids!(slideshow.image_view.image));
        let target = self
            .state
            .current_image_orig_idx
            .and_then(|i| self.state.image_paths.get(i));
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
        if let Some(pos) = self
            .state
            .filtered_image_idxs
            .iter()
            .position(|&i| i == target_idx)
        {
            self.set_current_image(cx, Some(pos));
        } else {
            self.state.current_image_idx = None;
            self.state.current_image_orig_idx = Some(target_idx);
            let image = self.ui.image(cx, ids!(slideshow.image_view.image));
            let _ = image.load_image_file_by_path_async(cx, &self.state.image_paths[target_idx]);
            self.refresh_photo_actions(cx);
        }
        self.open_slideshow(cx);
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
            // 初始视图（Photos）的选中指示条也要亮起。
            self.refresh_nav(cx);
        }
        if std::env::var_os("MAKEPAD_FOLDER").is_some() && matches!(event, Event::Draw(_)) {
            self.handle_scan_batch(cx);
        }
        self.match_event(cx, event);
        if let Event::KeyDown(ke) = event {
            match ke.key_code {
                KeyCode::Escape => self.close_slideshow(cx),
                KeyCode::ArrowLeft if self.state.in_slideshow => self.navigate_left(cx),
                KeyCode::ArrowRight if self.state.in_slideshow => self.navigate_right(cx),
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
    fn handle_signal(&mut self, cx: &mut Cx) {
        self.handle_scan_batch(cx);
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        for action in actions.iter() {
            if let Some(total) = action.downcast_ref::<ScanTotal>() {
                self.state.scan_total = total.total;
                if total.total == 0 {
                    self.set_phase(cx, ScanPhase::Done);
                } else {
                    self.set_phase(cx, ScanPhase::Scanning);
                }
                self.maybe_finish(cx);
            }
            if let Some(wa) = action.downcast_ref::<WidgetAction>()
                && let Some(open) = wa.action.downcast_ref::<OpenImage>()
            {
                self.handle_open_image(cx, open.image_index);
            }
        }

        if let Some(query) = self.ui.text_input(cx, ids!(search_placeholder)).changed(actions) {
            self.filter_image_paths(cx, &query);
        }

        if self.ui.button(cx, ids!(search_btn)).clicked(actions) {
            self.load_image_paths(cx);
        }
        if self.ui.button(cx, ids!(slideshow_button)).clicked(actions) {
            self.open_slideshow(cx);
        }

        // 左侧导航
        if self.ui.button(cx, ids!(nav_photos)).clicked(actions) {
            self.set_view(cx, LibraryView::Photos);
        }
        if self.ui.button(cx, ids!(nav_search)).clicked(actions) {
            self.set_view(cx, LibraryView::Search);
        }
        if self.ui.button(cx, ids!(nav_map)).clicked(actions) {
            // 本地图库没有 GPS 元数据，Map 视图与 Search 共用照片网格。
            self.set_view(cx, LibraryView::Search);
        }
        if self.ui.button(cx, ids!(nav_albums)).clicked(actions) {
            self.set_view(cx, LibraryView::Albums);
        }
        if self.ui.button(cx, ids!(nav_favorites)).clicked(actions) {
            self.set_view(cx, LibraryView::Favorites);
        }
        if self.ui.button(cx, ids!(nav_archive)).clicked(actions) {
            self.set_view(cx, LibraryView::Archive);
        }

        // 单图视图操作
        if self.ui.button(cx, ids!(photo_back_btn)).clicked(actions) {
            self.close_slideshow(cx);
        }
        if self.ui.button(cx, ids!(fav_button)).clicked(actions) {
            self.toggle_favorite(cx);
        }
        if self.ui.button(cx, ids!(archive_button)).clicked(actions) {
            self.toggle_archive(cx);
        }
        if self.ui.button(cx, ids!(navigate_left)).clicked(actions) {
            self.navigate_left(cx);
        }
        if self.ui.button(cx, ids!(navigate_right)).clicked(actions) {
            self.navigate_right(cx);
        }

        if self.ui.button(cx, ids!(filetree_btn)).clicked(actions)
            && self.state.file_tree_data.is_some()
        {
            self.state.file_tree_open = !self.state.file_tree_open;
            let align = if self.state.file_tree_open {
                SplitterAlign::FromA(240.0)
            } else {
                SplitterAlign::FromA(0.0)
            };
            self.ui.splitter(cx, ids!(split_view)).set_align(cx, align);
            self.ui.redraw(cx);
        }
    }
}

app_main!(App);
