const std = @import("std");
const gooey = @import("gooey");

const s = @import("state.zig");
const scan = @import("scan.zig");
const thumb = @import("thumb.zig");
const ui_mod = @import("ui.zig");

const Cx = gooey.Cx;
const Effects = gooey.Effects;

pub const State = s.State;
const full_key = "gooey-full://current";

/// 自定义资源限制：图集放大到 4096²（上限），让 96px 缩略图能容纳上千个，
/// 避免滚动时几何打包图集被占满而 panic。
/// .large 的 2048² 只能放约 400 个缩略图，3000 张图滚动时会爆。
/// 资源限制：基线用 .standard，按需放大图集尺寸与条目数。
/// 注意 upload_bytes_frame_max 不能压到 1MB：AtlasUploads.reserveLocked 要求
/// 单个图集条目必须能塞进整个 staging pool，否则直接 panic。全图最长边
/// FULL_MAX_DIM=2046，加 2px 边框后 2048²×4 = 16MB，所以这里必须留 16MB。
const limits: gooey.ResourceLimits = .{
    .paint = gooey.ResourceLimits.standard.paint,
    .window = gooey.ResourceLimits.standard.window,
    .frame = gooey.ResourceLimits.standard.frame,
    .atlas = .{
        .upload_bytes_frame_max = 16 * 1024 * 1024,
        .text_size = gooey.ResourceLimits.standard.atlas.text_size,
        .svg_size = gooey.ResourceLimits.standard.atlas.svg_size,
        .image_size = 4096,
        .svg_icon_size_max = gooey.ResourceLimits.standard.atlas.svg_icon_size_max,
        .svg_path_bytes_max = gooey.ResourceLimits.standard.atlas.svg_path_bytes_max,
        .svg_path_vertex_count_max = gooey.ResourceLimits.standard.atlas.svg_path_vertex_count_max,
        .image_request_count_max = 256,
        .image_decode_bytes_max = 24 * 1024 * 1024,
        .svg_entry_count_max = gooey.ResourceLimits.standard.atlas.svg_entry_count_max,
        .svg_rasterization_count_frame_max = gooey.ResourceLimits.standard.atlas.svg_rasterization_count_frame_max,
        .image_entry_count_max = 4096,
        .image_path_bytes_max = gooey.ResourceLimits.standard.atlas.image_path_bytes_max,
    },
    .build = gooey.ResourceLimits.standard.build,
    .records = gooey.ResourceLimits.standard.records,
    // 退出幻灯片后缩略图回到顶部：Grid 在幻灯片期间不渲染，standard 的
    // retained.sweep_delay_frames = 8 会在几十帧内回收 thumb-grid 的 ScrollState，
    // 退出后 scroll 归零。槽位数不变，只把回收延迟拉长到 600 帧（约 10 秒），
    // 足够覆盖任意长度的幻灯片停留，且不会增加常驻内存。
    .retained = .{
        .slot_count_64 = gooey.ResourceLimits.standard.retained.slot_count_64,
        .slot_count_256 = gooey.ResourceLimits.standard.retained.slot_count_256,
        .slot_count_1024 = gooey.ResourceLimits.standard.retained.slot_count_1024,
        .slot_count_4096 = gooey.ResourceLimits.standard.retained.slot_count_4096,
        .sweep_delay_frames = 600,
    },
    .events = gooey.ResourceLimits.standard.events,
    .text = gooey.ResourceLimits.standard.text,
    .entities = gooey.ResourceLimits.standard.entities,
    .a11y = gooey.ResourceLimits.standard.a11y,
    .menu = gooey.ResourceLimits.standard.menu,
};

pub const App = gooey.App(State, render, .{
    .title = "图片加载器 (gooey)",
    .width = 1280,
    .height = 768,
    .limits = limits,
    .theme = &gooey.Theme.dark,
    .fonts = .{ .name = "Microsoft YaHei", .size = 14 },
    .on_init = onInit,
    .jobs = &.{ scan.ScanJob, thumb.ThumbJob, thumb.FullJob, thumb.KickJob },
});

pub const main = App.main;

fn onInit(st: *State, init: gooey.Init, effects: *Effects) void {
    st.startThumbJobs(effects);

    if (init.environ.get("GOOEY_FOLDER")) |folder| {
        st.setFolder(folder);
        st.startScanJob(effects, folder);
    }
    // 测试钩子：启动时直接进入幻灯片（便于无点击验证全图管道）。
    if (init.environ.get("GOOEY_SLIDESHOW") != null) {
        st.slideshow = true;
        st.pending_slideshow = true;
    }
    // 测试钩子：启动即展开侧栏（便于无点击验证文件树）。
    if (init.environ.get("GOOEY_SIDEBAR") != null) {
        st.sidebar_open = true;
    }
}

pub fn render(cx: *Cx) void {
    drain(cx);
    ui_mod.root(cx);
}

/// 消费后台消息：扫描批次写入 State；缩略图 RGBA 注入 gooey 图集；全图结果接管。
fn drain(cx: *Cx) void {
    const st = cx.state(State);
    const gen = st.generation;

    const msgs = st.scan_msgs.drain(st.gpa);
    defer st.gpa.free(msgs);
    for (msgs) |msg| {
        switch (msg) {
            .counted => |n| {
                st.scan_total = n;
                st.scan_phase = .scanning;
            },
            .batch => |b| {
                st.scan_visited = b.visited;
                for (b.paths[0..b.count]) |pe| {
                    const owned = st.gpa.dupe(u8, pe.bytes[0..pe.len]) catch continue;
                    st.paths.append(st.gpa, owned) catch {
                        st.gpa.free(owned);
                        continue;
                    };
                }
                st.applyFilter();
                st.syncThumbFlags();
            },
            .done => |d| {
                st.tree = d.root;
                st.scan_phase = .idle;
                st.setStatus("共 {d} 张图片", .{st.paths.items.len});
            },
        }
    }

    // 缩略图 RGBA 只存进 State，不在这里注入图集：
    // 图集是纯几何打包（无 LRU），3000 张一次性注入会直接撑爆并 panic。
    // 注入由可见卡片（ThumbCard.render）按需完成——虚拟列表只渲染可见行，
    // 因此图集里最多只有几十张。
    const tmsgs = st.thumb_msgs.drain(st.gpa);
    defer st.gpa.free(tmsgs);
    for (tmsgs) |m| {
        if (m.ok and m.rgba != null) {
            const rgba = m.rgba.?;
            if (st.thumbs.fetchPut(st.gpa, m.index, .{
                .width = m.width,
                .height = m.height,
                .rgba = rgba,
            }) catch null) |old| {
                st.gpa.free(old.value.rgba);
            }
        } else if (m.rgba) |rgba| {
            st.gpa.free(rgba);
        }
    }

    const fmsgs = st.full_msgs.drain(st.gpa);
    defer st.gpa.free(fmsgs);
    const window = gooey.internals.cx.windowOf(cx);
    for (fmsgs) |m| {
        if (m.generation != gen or m.token != st.full_token) continue;
        st.full_loading = false;
        if (m.ok and m.rgba != null) {
            const rgba = m.rgba.?;
            if (st.full_rgba) |old| st.gpa.free(old);
            st.full_rgba = rgba;
            st.full_width = m.width;
            st.full_height = m.height;
            st.full_error = false;
            const key = gooey.internals.images.keyFor(full_key);
            _ = window.resources.image_atlas.cacheRgba(key, m.width, m.height, rgba) catch {};
        } else {
            if (m.rgba) |rgba| st.gpa.free(rgba);
            st.full_error = true;
        }
    }
}

fn thumbKey(index: u32, buf: *[64]u8) []const u8 {
    return std.fmt.bufPrint(buf, "gooey-thumb://{d}", .{index}) catch "gooey-thumb://0";
}
