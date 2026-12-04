//! 目录扫描：后台线程递归遍历，流式投递图片路径与文件树。

const std = @import("std");
const gooey = @import("gooey");
const s = @import("state.zig");

const Allocator = std.mem.Allocator;
const MAX_DEPTH: u32 = 32;

const extensions = [_][]const u8{
    ".png",  ".jpg",  ".jpeg", ".gif",  ".bmp",  ".webp",
    ".tiff", ".tif",  ".ico",  ".ppm",  ".pgm",  ".pbm",
};

fn isImage(name: []const u8) bool {
    const ext = std.fs.path.extension(name);
    for (extensions) |e| {
        if (std.ascii.eqlIgnoreCase(ext, e)) return true;
    }
    return false;
}

fn copyPath(dest: *[s.PATH_MAX]u8, src: []const u8) u16 {
    const n: u16 = @intCast(@min(src.len, dest.len));
    @memcpy(dest[0..n], src[0..n]);
    return n;
}

fn copyName(dest: *[s.NAME_MAX]u8, src: []const u8) u16 {
    const n: u16 = @intCast(@min(src.len, dest.len));
    @memcpy(dest[0..n], src[0..n]);
    return n;
}

/// 递归扫描一个目录，结果写入 State 的共享队列。
/// 在后台线程调用；所有 State 写操作都通过 mutex 队列完成。
pub fn scanDirectory(
    gpa: Allocator,
    root_path: []const u8,
    generation: u64,
    state: *s.State,
    io: std.Io,
) void {
    // 第一遍：统计条目数（进度条分母）。
    var total: u32 = 1;
    countEntries(io, root_path, 0, &total);
    state.scan_msgs.push(gpa, .{ .counted = total });

    var visited: u32 = 0;
    var index_counter: u32 = 0;
    var batch: s.ScanMsg.Batch = .{ .count = 0, .paths = undefined };
    var root = makeNode(root_path, std.fs.path.basename(root_path), null);

    walk(gpa, io, root_path, root_path, &root, 0, &visited, &index_counter, &batch, state, generation);

    if (batch.count > 0) {
        batch.visited = visited;
        state.scan_msgs.push(gpa, .{ .batch = batch });
    }
    state.scan_msgs.push(gpa, .{ .done = .{ .root = root } });
}

fn countEntries(io: std.Io, path: []const u8, depth: u32, total: *u32) void {
    if (depth > MAX_DEPTH) return;
    var dir = std.Io.Dir.openDirAbsolute(io, path, .{ .iterate = true }) catch return;
    defer dir.close(io);
    var it = dir.iterate();
    while (it.next(io) catch null) |entry| {
        total.* +%= 1;
        if (entry.kind == .directory and entry.name.len > 0 and entry.name[0] != '.') {
            const child = std.fmt.allocPrint(std.heap.page_allocator, "{s}/{s}", .{ path, entry.name }) catch continue;
            defer std.heap.page_allocator.free(child);
            countEntries(io, child, depth + 1, total);
        }
    }
}

fn makeNode(path: []const u8, name: []const u8, image_idx: ?u32) s.Node {
    var node = s.Node{
        .name_len = copyName(&node_name_scratch, name),
        .name = undefined,
        .path_len = copyPath(&node_path_scratch, path),
        .path = undefined,
        .image_idx = image_idx,
    };
    @memcpy(&node.name, &node_name_scratch);
    @memcpy(&node.path, &node_path_scratch);
    return node;
}
var node_name_scratch: [s.NAME_MAX]u8 = undefined;
var node_path_scratch: [s.PATH_MAX]u8 = undefined;

fn flushBatch(gpa: Allocator, state: *s.State, g: u64, batch: *s.ScanMsg.Batch, visited: u32) void {
    _ = g;
    if (batch.count == 0) return;
    batch.visited = visited;
    state.scan_msgs.push(gpa, .{ .batch = batch.* });
    batch.count = 0;
}

fn walk(
    gpa: Allocator,
    io: std.Io,
    root_path: []const u8,
    dir_path: []const u8,
    node: *s.Node,
    depth: u32,
    visited: *u32,
    index_counter: *u32,
    batch: *s.ScanMsg.Batch,
    state: *s.State,
    generation: u64,
) void {
    if (depth > MAX_DEPTH) return;
    var dir = std.Io.Dir.openDirAbsolute(io, dir_path, .{ .iterate = true }) catch return;
    defer dir.close(io);

    var it = dir.iterate();
    while (it.next(io) catch null) |entry| {
        visited.* +%= 1;
        if (entry.name.len == 0 or entry.name[0] == '.') continue;

        const full = std.fmt.allocPrint(gpa, "{s}/{s}", .{ dir_path, entry.name }) catch continue;

        if (entry.kind == .directory) {
            var child = makeNode(full, entry.name, null);
            walk(gpa, io, root_path, full, &child, depth + 1, visited, index_counter, batch, state, generation);
            node.children.append(gpa, child) catch {};
            gpa.free(full);
        } else if (entry.kind == .file and isImage(entry.name)) {
            const idx = index_counter.*;
            index_counter.* += 1;
            const child = makeNode(full, entry.name, idx);
            node.children.append(gpa, child) catch {};

            var pe: s.PathEntry = .{ .len = 0, .bytes = undefined };
            pe.len = copyPath(&pe.bytes, full);
            gpa.free(full);
            batch.paths[batch.count] = pe;
            batch.count += 1;
            if (batch.count == batch.paths.len) flushBatch(gpa, state, generation, batch, visited.*);
        } else {
            gpa.free(full);
        }
    }
}

/// gooey Job：在框架的 worker 线程上执行扫描，使用 job.io()（保证线程安全）。
/// Input 不能含指针，故把 State 地址以整数传入。
pub const ScanJob = struct {
    pub const Input = struct {
        state_addr: usize,
        generation: u64,
        path_len: u16,
        path: [s.PATH_MAX]u8,
    };
    pub const Result = struct { ok: bool };
    pub const posts_max: u32 = 1;

    pub fn run(input: *const Input, job: *gooey.Job(Result)) !void {
        const state: *s.State = @ptrFromInt(input.state_addr);
        const path = input.path[0..input.path_len];
        scanDirectory(state.gpa, path, input.generation, state, job.io());
        _ = job.post(&.{ .ok = true });
    }
};
