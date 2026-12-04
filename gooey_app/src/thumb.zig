//! 缩略图后台线程：读文件 → WIC 解码 → 下采样到 THUMB_SIZE → 投递给主线程。

const std = @import("std");
const gooey = @import("gooey");
const s = @import("state.zig");

const decoder = gooey.internals.image.loader;

/// 缩略图解码 Job：一次 run 把队列里所有待解码请求处理完，然后 post 一次结果。
///
/// 关键：gooey 只在 Job 完成事件（routeJob）时置 render_requested 触发重绘；
/// wakeHost() 只唤醒事件循环、不请求重绘。所以必须 post 结果，主线程才会
/// 重新渲染并把新缩略图贴进图集。
pub const ThumbJob = struct {
    pub const Input = struct { state_addr: usize };
    pub const Result = struct { count: u32 };
    /// worker 模式下 posts_max 不限制 post 次数（仅 main_thread 模式会断言），
    /// 但结果槽有限，post 会阻塞等待主线程消费，形成天然背压。
    pub const posts_max: u32 = 1;

    pub fn run(input: *const Input, job: *gooey.Job(Result)) !void {
        const state: *s.State = @ptrFromInt(input.state_addr);
        const io = job.io();
        const file_buf = state.gpa.alloc(u8, 16 * 1024 * 1024) catch return;
        defer state.gpa.free(file_buf);

        // 常驻解码循环：每处理完一批就 post 一次结果。
        // gooey 在收到 Job 完成事件（routeJob）时会置 render_requested，主线程因此
        // 重新渲染并把新缩略图贴进图集——这是唯一可靠的"后台完成 → 重绘"通道
        //（wakeHost 只唤醒事件循环，不会请求重绘）。
        var count: u32 = 0;
        while (!state.thumb_stop.load(.acquire)) {
            const req = state.thumb_reqs.pop() orelse {
                // 空闲：低频心跳 post，给主线程一个"带 effects 的回调"时机，
                // 用于启动那些只能在 handler 上下文里做的动作（如 spawn 全图解码 Job）。
                // 频率压低到 200ms，避免空转重绘。
                io.sleep(.fromMilliseconds(200), .awake) catch {};
                _ = job.post(&.{ .count = 0 });
                continue;
            };
            const path = req.path[0..req.path_len];
            const result = decode(state.gpa, io, path, file_buf) catch {
                state.thumb_msgs.push(state.gpa, .{ .index = req.index, .ok = false });
                count += 1;
                continue;
            };
            state.thumb_msgs.push(state.gpa, .{
                .index = req.index,
                .ok = true,
                .width = result.width,
                .height = result.height,
                .rgba = result.rgba,
            });
            count += 1;
            // 每 8 张汇报一次，兼顾重绘及时性与开销。
            if (count % 8 == 0) {
                _ = job.post(&.{ .count = count });
                count = 0;
            }
        }
        _ = job.post(&.{ .count = count });
    }
};

const Decoded = struct { width: u32, height: u32, rgba: []u8 };

fn decode(gpa: std.mem.Allocator, io: std.Io, path: []const u8, staging: []u8) !Decoded {
        var file = try std.Io.Dir.cwd().openFile(io, path, .{});
        defer file.close(io);
        const len = try file.length(io);
        if (len > staging.len) return error.TooLarge;
        const bytes = staging[0..@intCast(len)];
        const read = try file.readPositionalAll(io, bytes, 0);
        if (read != bytes.len) return error.ShortRead;

        var image = try decoder.loadFromMemory(gpa, bytes);
        defer image.deinit();

        const size = s.THUMB_SIZE;
        const out = try gpa.alloc(u8, @as(usize, size) * size * 4);
        errdefer gpa.free(out);

        // 面积加权下采样（box filter），比最近邻平滑。
        const sx = @as(f32, @floatFromInt(image.width)) / @as(f32, @floatFromInt(size));
        const sy = @as(f32, @floatFromInt(image.height)) / @as(f32, @floatFromInt(size));
        var y: u32 = 0;
        while (y < size) : (y += 1) {
            const y0: u32 = @intFromFloat(@as(f32, @floatFromInt(y)) * sy);
            const y1: u32 = @min(@as(u32, @intFromFloat(@as(f32, @floatFromInt(y + 1)) * sy)), image.height);
            var x: u32 = 0;
            while (x < size) : (x += 1) {
                const x0: u32 = @intFromFloat(@as(f32, @floatFromInt(x)) * sx);
                const x1: u32 = @min(@as(u32, @intFromFloat(@as(f32, @floatFromInt(x + 1)) * sx)), image.width);
                var r: u32 = 0;
                var g: u32 = 0;
                var b: u32 = 0;
                var a: u32 = 0;
                var n: u32 = 0;
                var py = y0;
                while (py < y1) : (py += 1) {
                    var px = x0;
                    while (px < x1) : (px += 1) {
                        const off = (@as(usize, py) * image.width + px) * 4;
                        r += image.pixels[off];
                        g += image.pixels[off + 1];
                        b += image.pixels[off + 2];
                        a += image.pixels[off + 3];
                        n += 1;
                    }
                }
                if (n == 0) {
                    const off = (@as(usize, @min(y0, image.height - 1)) * image.width + @min(x0, image.width - 1)) * 4;
                    r = image.pixels[off];
                    g = image.pixels[off + 1];
                    b = image.pixels[off + 2];
                    a = image.pixels[off + 3];
                    n = 1;
                }
                const dst = (@as(usize, y) * size + x) * 4;
                out[dst] = @intCast(r / n);
                out[dst + 1] = @intCast(g / n);
                out[dst + 2] = @intCast(b / n);
                out[dst + 3] = @intCast(a / n);
            }
        }
        return .{ .width = size, .height = size, .rgba = out };
}

/// 全图解码 Job：把解码后的 RGBA 通过 State.full_msgs 交给主线程。
pub const FullJob = struct {
    pub const Input = struct {
        state_addr: usize,
        generation: u64,
        token: u64,
        path_len: u16,
        path: [s.PATH_MAX]u8,
    };
    pub const Result = struct { ok: bool };
    /// 必须 post 一次：完成事件会让主线程置 render_requested，触发新一帧渲染。
    pub const posts_max: u32 = 1;

    pub fn run(input: *const Input, job: *gooey.Job(Result)) !void {
        const state: *s.State = @ptrFromInt(input.state_addr);
        const io = job.io();
        const path = input.path[0..input.path_len];
        var file = std.Io.Dir.cwd().openFile(io, path, .{}) catch {
            state.full_msgs.push(state.gpa, .{
                .generation = input.generation,
                .token = input.token,
                .ok = false,
            });
            _ = job.post(&.{ .ok = false });
            return;
        };
        defer file.close(io);
        const len = try file.length(io);
        const bytes = try state.gpa.alloc(u8, @intCast(len));
        defer state.gpa.free(bytes);
        const read = try file.readPositionalAll(io, bytes, 0);
        if (read != bytes.len) {
            state.full_msgs.push(state.gpa, .{
                .generation = input.generation,
                .token = input.token,
                .ok = false,
            });
            _ = job.post(&.{ .ok = false });
            return;
        }

        var image = decoder.loadFromMemory(state.gpa, bytes) catch {
            state.full_msgs.push(state.gpa, .{
                .generation = input.generation,
                .token = input.token,
                .ok = false,
            });
            _ = job.post(&.{ .ok = false });
            return;
        };
        defer image.deinit();

        // 限制最长边（与 core 的 FULL_MAX_DIM 一致），等比缩放。
        const max_dim: f32 = @floatFromInt(s.FULL_MAX_DIM);
        const longest: f32 = @floatFromInt(@max(image.width, image.height));
        const scale: f32 = @min(1.0, max_dim / longest);
        const w: u32 = @max(@as(u32, 1), @as(u32, @intFromFloat(@as(f32, @floatFromInt(image.width)) * scale)));
        const h: u32 = @max(@as(u32, 1), @as(u32, @intFromFloat(@as(f32, @floatFromInt(image.height)) * scale)));

        if (scale >= 1.0) {
            const rgba = try state.gpa.dupe(u8, image.pixels);
            state.full_msgs.push(state.gpa, .{
                .generation = input.generation,
                .token = input.token,
                .ok = true,
                .width = w,
                .height = h,
                .rgba = rgba,
            });
        } else {
            const rgba = try state.gpa.alloc(u8, @as(usize, w) * h * 4);
            const sx = @as(f32, @floatFromInt(image.width)) / @as(f32, @floatFromInt(w));
            const sy = @as(f32, @floatFromInt(image.height)) / @as(f32, @floatFromInt(h));
            var y: u32 = 0;
            while (y < h) : (y += 1) {
                const y0: u32 = @intFromFloat(@as(f32, @floatFromInt(y)) * sy);
                const y1: u32 = @min(@as(u32, @intFromFloat(@as(f32, @floatFromInt(y + 1)) * sy)), image.height);
                var x: u32 = 0;
                while (x < w) : (x += 1) {
                    const x0: u32 = @intFromFloat(@as(f32, @floatFromInt(x)) * sx);
                    const x1: u32 = @min(@as(u32, @intFromFloat(@as(f32, @floatFromInt(x + 1)) * sx)), image.width);
                    var r: u32 = 0; var g: u32 = 0; var b: u32 = 0; var a: u32 = 0; var n: u32 = 0;
                    var py = y0;
                    while (py < y1) : (py += 1) {
                        var px = x0;
                        while (px < x1) : (px += 1) {
                            const off = (@as(usize, py) * image.width + px) * 4;
                            r += image.pixels[off]; g += image.pixels[off + 1];
                            b += image.pixels[off + 2]; a += image.pixels[off + 3]; n += 1;
                        }
                    }
                    const dst = (@as(usize, y) * w + x) * 4;
                    rgba[dst] = @intCast(r / n); rgba[dst + 1] = @intCast(g / n);
                    rgba[dst + 2] = @intCast(b / n); rgba[dst + 3] = @intCast(a / n);
                }
            }
            state.full_msgs.push(state.gpa, .{
                .generation = input.generation,
                .token = input.token,
                .ok = true,
                .width = w,
                .height = h,
                .rgba = rgba,
            });
        }
        _ = job.post(&.{ .ok = true });
    }
};

/// 一次性触发 Job：run 里什么都不做，只 post 一次结果。
/// 用于在 handler 上下文中"过一手"——把渲染阶段无法 spawn 的动作
/// （如 spawn 全图解码 Job）推迟到一个带 effects 的完成回调里。
pub const KickJob = struct {
    pub const Input = struct { state_addr: usize };
    pub const Result = struct { ok: bool };
    pub const posts_max: u32 = 1;

    pub fn run(_: *const Input, job: *gooey.Job(Result)) !void {
        _ = job.post(&.{ .ok = true });
    }
};
