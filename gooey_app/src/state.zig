//! gooey 版状态与后台管道。
//! 复用与 cpui/Rune 版相同的模型：流式扫描 + 后台缩略图解码 + 代际隔离。

const std = @import("std");
const gooey = @import("gooey");

pub const Allocator = std.mem.Allocator;

/// 缩略图边长（正方形）。
pub const THUMB_SIZE: u32 = 96;
/// 全图最长边。图集边长 2048，cacheRgba 断言 width <= size - 2，故取 2046。
pub const FULL_MAX_DIM: u32 = 2046;
/// 文件夹路径最大字节数（job Input 用固定数组）。
pub const PATH_MAX: usize = 1024;
/// 文件名最大字节数。
pub const NAME_MAX: usize = 256;
/// 扫描/缩略图消息最大数量。
pub const QUEUE_MAX: usize = 4096;

/// 简单自旋锁（Zig 0.17 的 std.atomic.Mutex 只有 tryLock，这里补一个阻塞 lock）。
const Mutex = struct {
    inner: std.atomic.Mutex = .unlocked,

    pub fn lock(self: *Mutex) void {
        while (!self.inner.tryLock()) std.Thread.yield() catch {};
    }
    pub fn unlock(self: *Mutex) void {
        self.inner.unlock();
    }
};

pub const ScanPhase = enum { idle, counting, scanning };

pub const ScanMsg = union(enum) {
    counted: u32,
    batch: Batch,
    done: Done,

    pub const Batch = struct {
        count: u16,
        visited: u32 = 0,
        paths: [16]PathEntry,
    };
    pub const Done = struct {
        root: Node,
    };
};

pub const PathEntry = struct {
    len: u16,
    bytes: [PATH_MAX]u8,
};

pub const Node = struct {
    name_len: u16,
    name: [NAME_MAX]u8,
    path_len: u16,
    path: [PATH_MAX]u8,
    image_idx: ?u32 = null,
    children: std.ArrayListUnmanaged(Node) = .empty,

    pub fn nameSlice(self: *const Node) []const u8 {
        return self.name[0..self.name_len];
    }
};

pub const ThumbMsg = struct {
    index: u32,
    ok: bool,
    width: u32 = 0,
    height: u32 = 0,
    /// 成功时由后台线程独占分配，主线程接管并 free（或移入 thumbs）。
    rgba: ?[]u8 = null,
};

pub const FullMsg = struct {
    generation: u64,
    token: u64,
    ok: bool,
    width: u32 = 0,
    height: u32 = 0,
    rgba: ?[]u8 = null,
};

pub const Thumb = struct {
    width: u32,
    height: u32,
    rgba: []u8,
};

/// 共享的后台消息队列（线程安全）。
pub fn MsgQueue(comptime T: type) type {
    return struct {
        const Self = @This();
        lock: Mutex = .{},
        items: std.ArrayListUnmanaged(T) = .empty,
        generation: u64 = 0,

        pub fn push(self: *Self, gpa: Allocator, item: T) void {
            self.lock.lock();
            defer self.lock.unlock();
            if (self.items.items.len < QUEUE_MAX) {
                self.items.append(gpa, item) catch return;
            }
        }

        pub fn drain(self: *Self, gpa: Allocator) []T {
            self.lock.lock();
            defer self.lock.unlock();
            // 过滤掉旧代际：扫描消息不带 generation，靠 reset 时清空队列。
            const all = self.items.items;
            const out = gpa.alloc(T, all.len) catch return &[_]T{};
            @memcpy(out, all);
            self.items.clearRetainingCapacity();
            return out;
        }

        pub fn clear(self: *Self) void {
            self.lock.lock();
            defer self.lock.unlock();
            self.items.clearRetainingCapacity();
        }
    };
}

/// 缩略图请求队列（后台线程消费）。
pub const ThumbRequest = struct {
    index: u32,
    path_len: u16,
    path: [PATH_MAX]u8,
};

pub const RequestQueue = struct {
    lock: Mutex = .{},
    items: std.ArrayListUnmanaged(ThumbRequest) = .empty,
    generation: u64 = 0,

    pub fn push(self: *RequestQueue, gpa: Allocator, req: ThumbRequest) void {
        self.lock.lock();
        defer self.lock.unlock();
        if (self.items.items.len < QUEUE_MAX) {
            self.items.append(gpa, req) catch return;
        }
    }

    pub fn pop(self: *RequestQueue) ?ThumbRequest {
        self.lock.lock();
        defer self.lock.unlock();
        if (self.items.items.len == 0) return null;
        return self.items.orderedRemove(0);
    }

    pub fn clear(self: *RequestQueue) void {
        self.lock.lock();
        defer self.lock.unlock();
        self.items.clearRetainingCapacity();
    }
};

pub const State = struct {
    gpa: Allocator = std.heap.page_allocator,
    full_loaded_idx: ?u32 = null,

    // ---- 图片数据 ----
    paths: std.ArrayListUnmanaged([]const u8) = .empty,
    filtered: std.ArrayListUnmanaged(u32) = .empty,
    filter_buf: [256]u8 = @splat(0),
    filter_len: usize = 0,
    /// TextInput 绑定的稳定切片视图（指向 filter_buf）。
    filter_view: []const u8 = "",
    /// 缩略图索引占位（供 paint 的数据指针使用；值即索引）。
    thumb_flags: []u32 = &[_]u32{},
    /// 当前网格列宽（UI 计算后写入，供行内卡片读取）。
    grid_cols: u32 = 1,
    grid_card_w: f32 = 168.0,
    tree: ?Node = null,
    sidebar_open: bool = false,
    /// 上一帧的侧栏状态。cx.scroll 返回的 viewport 滞后一帧，
    /// 侧栏刚展开/收起时需要用它判断 viewport 是否已包含侧栏宽度。
    sidebar_prev: bool = false,
    slideshow: bool = false,
    current: ?u32 = null,

    // ---- 扫描 ----
    scan_phase: ScanPhase = .idle,
    scan_total: u32 = 0,
    scan_visited: u32 = 0,
    folder_buf: [PATH_MAX]u8 = @splat(0),
    folder_len: usize = 0,
    generation: u64 = 1,

    // ---- 消息 ----
    scan_msgs: MsgQueue(ScanMsg) = .{},
    thumb_msgs: MsgQueue(ThumbMsg) = .{},
    full_msgs: MsgQueue(FullMsg) = .{},
    thumb_reqs: RequestQueue = .{},

    // ---- 缩略图 / 全图 ----
    thumbs: std.AutoHashMapUnmanaged(u32, Thumb) = .empty,
    requested: std.AutoHashMapUnmanaged(u32, void) = .empty,
    full_rgba: ?[]u8 = null,
    full_width: u32 = 0,
    full_height: u32 = 0,
    full_token: u64 = 0,
    full_loading: bool = false,
    full_error: bool = false,

    // ---- 幻灯片 ----
    zoom: f32 = 1.0,
    pan_x: f32 = 0.0,
    pan_y: f32 = 0.0,
    drag_start_x: f32 = 0.0,
    drag_start_y: f32 = 0.0,
    drag_pan_x: f32 = 0.0,
    drag_pan_y: f32 = 0.0,

    // ---- 后台线程 ----
    thumb_thread: ?std.Thread = null,
    thumb_stop: std.atomic.Value(bool) = std.atomic.Value(bool).init(false),
    bootstrapped: bool = false,
    pending_bootstrap: bool = false,
    pending_slideshow: bool = false,
    status_buf: [256]u8 = @splat(0),
    status_len: usize = 0,

    pub fn init(gpa: Allocator) State {
        return .{ .gpa = gpa };
    }

    /// 启动扫描 Job（主线程调用，effects 来自 handler/on_init）。
    pub fn startScanJob(self: *State, effects: *gooey.Effects, path: []const u8) void {
        const scan = @import("scan.zig");
        var input: scan.ScanJob.Input = .{
            .state_addr = @intFromPtr(self),
            .generation = self.generation,
            .path_len = 0,
            .path = @splat(0),
        };
        const n = @min(path.len, input.path.len);
        @memcpy(input.path[0..n], path[0..n]);
        input.path_len = @intCast(n);
        _ = effects.spawn(scan.ScanJob, &input, .{
            .on_result = effects.handler(State.onScanResult),
            .on_done = effects.handler(State.onScanDone),
        }) catch return;
        self.scan_phase = .counting;
    }

    pub fn onScanDone(self: *State, effects: *gooey.Effects) void {
        if (self.scan_phase == .counting) self.scan_phase = .idle;
        // 扫描完成，开始解码缩略图。
        self.startThumbJobs(effects);
    }

    /// ScanJob 的 on_result：扫描线程已结束，完成事件到达主线程。
    /// 此时批次消息已在之前的帧里 drain 进 State，可以安全启动全图解码。
    pub fn onScanResult(self: *State, effects: *gooey.Effects) void {
        if (!self.pending_slideshow) return;
        if (self.numImages() == 0) return;
        self.pending_slideshow = false;
        self.current = 0;
        self.startFullLoad(effects);
    }

    // ---- UI handlers ----
    pub fn toggleSidebar(self: *State) void {
        if (self.tree != null) self.sidebar_open = !self.sidebar_open;
    }

    pub fn openFolder(_: *State, effects: *gooey.Effects) void {
        effects.openFileDialog(.{
            .kind = .{ .open = .{ .files = false, .directories = true, .multiple = false } },
            .on_complete = effects.handler(State.onFolderPicked),
        }) catch {};
    }

    pub fn onFolderPicked(self: *State, effects: *gooey.Effects) void {
        const c = effects.completionEvent() orelse return;
        switch (c.outcome) {
            .file_selected => |paths| {
                self.reset();
                const p = paths.first();
                self.setFolder(p);
                self.startScanJob(effects, p);
            },
            else => {},
        }
    }

    pub fn closeFolder(self: *State) void {
        self.reset();
        self.setStatus("选择文件夹以开始浏览图片", .{});
    }

    /// 启动全图解码（异步 Job）。结果经 full_msgs 队列回到主线程。
    pub fn startFullLoad(self: *State, effects: *gooey.Effects) void {
        const thumb_mod = @import("thumb.zig");
        const idx = self.current_image_idx() orelse return;
        if (idx >= self.paths.items.len) return;
        const token = self.full_token +% 1;
        self.full_token = token;
        self.full_loading = true;
        self.full_error = false;
        self.full_loaded_idx = null;
        var input: thumb_mod.FullJob.Input = .{
            .state_addr = @intFromPtr(self),
            .generation = self.generation,
            .token = token,
            .path_len = 0,
            .path = @splat(0),
        };
        const path = self.paths.items[idx];
        const n = @min(path.len, input.path.len);
        @memcpy(input.path[0..n], path[0..n]);
        input.path_len = @intCast(n);
        _ = effects.spawn(thumb_mod.FullJob, &input, .{
            .on_result = effects.handler(State.onFullResult),
            .on_done = effects.handler(State.onFullDone),
        }) catch {};
    }

    /// FullJob 完成回调：routeJob 会置 render_requested，从而触发新一帧渲染。
    pub fn onFullResult(_: *State, _: *gooey.Effects) void {
        // 结果由 render 侧的 drain 消费；这里仅确保完成事件已处理。
    }

    pub fn onFullDone(_: *State, _: *gooey.Effects) void {}

    pub fn current_image_idx(self: *const State) ?u32 {
        const cur = self.current orelse return null;
        if (cur >= self.filtered.items.len) return null;
        return self.filtered.items[cur];
    }

    pub fn toggleSlideshow(self: *State, effects: *gooey.Effects) void {
        self.slideshow = !self.slideshow;
        if (self.slideshow and self.current == null and self.numImages() > 0) {
            self.current = 0;
        }
        if (self.slideshow) self.startFullLoad(effects);
    }

    pub fn openThumb(self: *State, pos: u32, effects: *gooey.Effects) void {
        if (pos >= self.numImages()) return;
        self.current = pos;
        self.slideshow = true;
        self.startFullLoad(effects);
    }

    pub fn prev(self: *State, effects: *gooey.Effects) void {
        if (self.numImages() == 0) return;
        const cur = self.current orelse 0;
        self.current = if (cur == 0) @intCast(self.numImages() - 1) else cur - 1;
        self.startFullLoad(effects);
    }

    pub fn next(self: *State, effects: *gooey.Effects) void {
        if (self.numImages() == 0) return;
        const cur = self.current orelse 0;
        self.current = (cur + 1) % @as(u32, @intCast(self.numImages()));
        self.startFullLoad(effects);
    }

    pub fn zoomIn(self: *State) void {
        self.zoom = @min(self.zoom * 1.25, 20.0);
    }

    pub fn zoomOut(self: *State) void {
        self.zoom = @max(self.zoom / 1.25, 0.1);
    }

    pub fn zoomReset(self: *State) void {
        self.zoom = 1.0;
        self.pan_x = 0;
        self.pan_y = 0;
    }

    pub fn gesture(self: *State, effects: *gooey.Effects) void {
        const g = effects.gestureStep() orelse return;
        self.zoom = @max(0.1, @min(20.0, self.zoom * g.scale));
    }

    pub fn drag(self: *State, effects: *gooey.Effects) void {
        const d = effects.pointerDrag() orelse return;
        switch (d.phase) {
            .begin => {
                self.drag_start_x = d.x;
                self.drag_start_y = d.y;
                self.drag_pan_x = self.pan_x;
                self.drag_pan_y = self.pan_y;
            },
            .move => {
                self.pan_x = self.drag_pan_x + (d.x - self.drag_start_x);
                self.pan_y = self.drag_pan_y + (d.y - self.drag_start_y);
            },
            else => {},
        }
    }

    /// ThumbJob 的 on_result：收到结果即表示完成事件已投递，主线程会重绘。
    /// 同时借这个带 effects 的时机安排 KickJob，用于在扫描结果就绪后启动全图解码。
    pub fn onThumbResult(self: *State, effects: *gooey.Effects) void {
        if (!self.pending_slideshow) return;
        self.scheduleKick(effects);
    }

    /// KickJob 的 on_result：一次性触发器完成。此处若处于待启动幻灯片状态，
    /// 且扫描结果已进 State，则启动全图解码。
    pub fn onKickResult(self: *State, effects: *gooey.Effects) void {
        if (!self.pending_slideshow) return;
        if (self.numImages() == 0) {
            // 扫描结果还没进 State，稍后重试。
            self.scheduleKick(effects);
            return;
        }
        self.pending_slideshow = false;
        self.current = 0;
        self.startFullLoad(effects);
    }

    /// 安排一次 KickJob（用于把渲染阶段的动作推迟到带 effects 的回调里）。
    pub fn scheduleKick(self: *State, effects: *gooey.Effects) void {
        const thumb_mod = @import("thumb.zig");
        _ = effects.spawn(thumb_mod.KickJob, &.{
            .state_addr = @intFromPtr(self),
        }, .{
            .on_result = effects.handler(State.onKickResult),
            .on_done = effects.handler(State.onKickDone),
        }) catch {};
    }

    pub fn onKickDone(_: *State, _: *gooey.Effects) void {}

    /// 启动常驻缩略图解码 Job（一次启动，持续消费请求队列）。
    pub fn startThumbJobs(self: *State, effects: *gooey.Effects) void {
        const thumb_mod = @import("thumb.zig");
        _ = effects.spawn(thumb_mod.ThumbJob, &.{
            .state_addr = @intFromPtr(self),
        }, .{
            .on_result = effects.handler(State.onThumbResult),
            .on_done = effects.handler(State.onThumbDone),
        }) catch {};
    }

    /// 常驻 Job 退出时的回调（正常情况下不触发，除非被取消）。
    pub fn onThumbDone(self: *State, effects: *gooey.Effects) void {
        _ = self;
        _ = effects;
    }

    pub fn deinit(self: *State) void {
        self.thumb_stop.store(true, .release);
        if (self.thumb_thread) |t| t.join();
        self.clearImages();
        for (self.paths.items) |p| self.gpa.free(p);
        self.paths.deinit(self.gpa);
        self.filtered.deinit(self.gpa);
        if (self.full_rgba) |p| self.gpa.free(p);
    }

    pub fn setFolder(self: *State, path: []const u8) void {
        const n = @min(path.len, self.folder_buf.len);
        @memcpy(self.folder_buf[0..n], path[0..n]);
        self.folder_len = n;
    }

    pub fn setStatus(self: *State, comptime fmt: []const u8, args: anytype) void {
        const s = std.fmt.bufPrint(&self.status_buf, fmt, args) catch return;
        self.status_len = s.len;
    }

    pub fn status(self: *const State) []const u8 {
        return self.status_buf[0..self.status_len];
    }

    pub fn filter(self: *const State) []const u8 {
        return self.filter_buf[0..self.filter_len];
    }

    pub fn folder(self: *const State) []const u8 {
        return self.folder_buf[0..self.folder_len];
    }

    pub fn clearImages(self: *State) void {
        var it = self.thumbs.iterator();
        while (it.next()) |entry| {
            self.gpa.free(entry.value_ptr.rgba);
        }
        self.thumbs.clearRetainingCapacity();
        self.requested.clearRetainingCapacity();
        self.thumb_reqs.clear();
        self.thumb_msgs.clear();
        self.scan_msgs.clear();
        self.full_msgs.clear();
        if (self.tree) |*t| freeNode(self.gpa, t);
        self.tree = null;
    }

    pub fn reset(self: *State) void {
        self.generation +%= 1;
        self.clearImages();
        for (self.paths.items) |p| self.gpa.free(p);
        self.paths.clearRetainingCapacity();
        self.filtered.clearRetainingCapacity();
        self.filter_len = 0;
        self.current = null;
        self.slideshow = false;
        self.sidebar_open = false;
        self.scan_phase = .idle;
        self.scan_total = 0;
        self.scan_visited = 0;
        if (self.full_rgba) |p| self.gpa.free(p);
        self.full_rgba = null;
        self.full_width = 0;
        self.full_height = 0;
        self.full_token +%= 1;
        self.full_loading = false;
        self.full_error = false;
    }

    /// 保证 thumb_flags 长度覆盖所有图片索引，值为索引本身（供 paint 的稳定指针）。
    pub fn syncThumbFlags(self: *State) void {
        if (self.thumb_flags.len < self.paths.items.len) {
            const new_len = @max(self.paths.items.len, self.thumb_flags.len * 2, 128);
            const grown = self.gpa.realloc(self.thumb_flags, new_len) catch return;
            self.thumb_flags = grown;
        }
        for (self.thumb_flags, 0..) |*v, i| v.* = @intCast(i);
    }

    pub fn applyFilter(self: *State) void {
        self.filtered.clearRetainingCapacity();
        const q = self.filter();
        for (self.paths.items, 0..) |path, i| {
            if (q.len == 0 or std.mem.indexOf(u8, path, q) != null) {
                self.filtered.append(self.gpa, @intCast(i)) catch return;
            }
        }
    }

    pub fn numImages(self: *const State) usize {
        return self.filtered.items.len;
    }

};

fn freeNode(gpa: Allocator, node: *Node) void {
    for (node.children.items) |*child| freeNode(gpa, child);
    node.children.deinit(gpa);
}
