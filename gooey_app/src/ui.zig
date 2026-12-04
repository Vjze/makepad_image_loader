//! gooey 版完整 UI：工具栏 + 进度 + 侧栏 + 缩略图虚拟网格 + 幻灯片。

const std = @import("std");
const gooey = @import("gooey");
const components = @import("gooey-components");

const s = @import("state.zig");

const ui = gooey.ui;
const Cx = gooey.Cx;
const Button = components.Button;
const TextInput = components.TextInput;
const List = components.List;
const Color = ui.Color;

const THUMB: f32 = 96.0;
const CARD_W: f32 = 168.0;
const CARD_GAP: f32 = 12.0;
const GRID_PAD: f32 = 12.0;
const MIN_CARD_W: f32 = THUMB + 40.0;
const ROW_H: f32 = THUMB + 16.0 * 2.0 + 12.0 + 22.0 + 8.0;
const SIDEBAR_W: f32 = 220.0;
pub const full_key = "gooey-full://current";

pub fn root(cx: *Cx) void {
    const st = cx.state(s.State);
    if (st.slideshow) {
        cx.render(ui.box(.{ .style = .{
            .width = .{ .grow = 1 },
            .height = .{ .grow = 1 },
            .direction = .column,
            .background = .bg,
        } }, .{
            Toolbar{},
            ScanBar{},
            SlideStage{},
        }));
        return;
    }
    cx.render(ui.box(.{ .style = .{
        .width = .{ .grow = 1 },
        .height = .{ .grow = 1 },
        .direction = .column,
        .background = .bg,
    } }, .{
        Toolbar{},
        ScanBar{},
        ui.box(.{ .style = .{ .direction = .row, .width = .{ .grow = 1 }, .height = .{ .grow = 1 } } }, .{
            Sidebar{},
            // 不要再套一层滚动容器：List 自己带滚动（key = "thumb-grid"），
            // 外层再 scroll 会让两层 viewport 高度互相干扰，导致可见行数失控、
            // 一次性渲染上千张卡片，把图集撑爆。
            Grid{},
        }),
    }));
}

const Toolbar = struct {
    pub fn render(_: Toolbar, cx: *Cx) void {
        const st = cx.state(s.State);
        // 同步 TextInput 绑定视图。
        st.filter_view = st.filter();
        var count_buf: [96]u8 = undefined;
        const count_text = std.fmt.bufPrint(&count_buf, "共 {d} 张", .{st.numImages()}) catch "共 0 张";
        cx.render(ui.box(.{ .style = .{
            .direction = .row,
            .width = .{ .grow = 1 },
            .padding = .symmetric(12, 8),
            .gap = 10,
            .alignment = .center_cross,
            .background = .surface,
        } }, .{
            Button{
                .label = "侧栏",
                .variant = .secondary,
                .size = .small,
                .on_click = cx.on(s.State.toggleSidebar, .{}),
            },
            Button{
                .label = "打开文件夹",
                .variant = .primary,
                .on_click = cx.on(s.State.openFolder, .{}),
            },
            Button{
                .label = "关闭文件夹",
                .variant = .secondary,
                .on_click = cx.on(s.State.closeFolder, .{}),
            },
            ui.text(count_text, .{ .size = 14, .color = .text }),
            TextInput{
                .key = "filter",
                .bind = &st.filter_view,
                .placeholder = "过滤文件名…",
                .width = 180,
            },
            ui.box(.{ .style = .{ .width = .{ .grow = 1 } } }, .{}),
            Button{
                .label = if (st.slideshow) "退出幻灯片" else "幻灯片模式",
                .variant = .secondary,
                .on_click = cx.on(s.State.toggleSlideshow, .{}),
            },
        }));
    }
};

const ScanBar = struct {
    pub fn render(_: ScanBar, cx: *Cx) void {
        const st = cx.state(s.State);
        if (st.scan_phase == .idle) return;
        var buf: [256]u8 = undefined;
        const label = switch (st.scan_phase) {
            .counting => "正在统计文件数…",
            .scanning => std.fmt.bufPrint(&buf, "正在扫描 {d}/{d}", .{ st.scan_visited, st.scan_total }) catch "正在扫描…",
            .idle => unreachable,
        };
        cx.render(ui.box(.{ .style = .{
            .direction = .row,
            .width = .{ .grow = 1 },
            .padding = .symmetric(14, 6),
            .gap = 10,
            .alignment = .center_cross,
            .background = .surface,
        } }, .{
            ui.text(label, .{ .size = 13, .color = .subtext }),
        }));
    }
};

const Sidebar = struct {
    pub fn render(_: Sidebar, cx: *Cx) void {
        const st = cx.state(s.State);
        if (!st.sidebar_open) return;
        cx.render(ui.box(.{ .style = .{
            .width = .{ .fixed = SIDEBAR_W },
            .height = .{ .grow = 1 },
            .direction = .column,
            .padding = .all(10),
            .gap = 8,
            .background = .surface,
            .border = .{},
        } }, .{
            ui.text("文件列表", .{ .size = 16, .weight = .bold, .color = .text }),
            ui.box(.{ .key = .{ .name = "tree-scroll" }, .style = .{
                .width = .{ .grow = 1 },
                .height = .{ .grow = 1 },
                .scroll = .{},
            } }, .{
                TreeView{},
            }),
        }));
    }
};

const TreeView = struct {
    pub fn render(_: TreeView, cx: *Cx) void {
        const st = cx.state(s.State);
        const tree = st.tree orelse {
            cx.render(ui.text("（无文件树）", .{ .size = 12, .color = .subtext }));
            return;
        };
        var root_node = tree;
        cx.render(ui.box(.{ .style = .{ .direction = .column, .gap = 2, .width = .{ .grow = 1 } } }, .{
            TreeNode{ .node = &root_node, .depth = 0 },
        }));
    }
};

const TreeNode = struct {
    node: *const s.Node,
    depth: u32,

    pub fn render(self: TreeNode, cx: *Cx) void {
        const indent: f32 = @as(f32, @floatFromInt(self.depth)) * 14.0 + 4.0;
        const name = self.node.nameSlice();
        const is_dir = self.node.image_idx == null;
        // 用 ASCII 前缀：Microsoft YaHei 不含 emoji 字形，会渲染成空白方块。
        const prefix = if (is_dir) "[D] " else "[F] ";
        var buf: [s.NAME_MAX + 8]u8 = undefined;
        const label = std.fmt.bufPrint(&buf, "{s}{s}", .{ prefix, name }) catch name;
        cx.render(ui.box(.{ .style = .{
            .direction = .column,
            .width = .{ .grow = 1 },
            .padding = .{ .left = indent, .top = 3, .right = 4, .bottom = 3 },
        } }, .{
            ui.text(label, .{ .size = 13, .color = .text }),
            NodeChildren{ .node = self.node, .depth = self.depth },
        }));
    }
};

const NodeChildren = struct {
    node: *const s.Node,
    depth: u32,

    pub fn render(self: NodeChildren, cx: *Cx) void {
        if (self.depth >= 6) return;
        for (self.node.children.items) |*child| {
            cx.render(TreeNode{ .node = child, .depth = self.depth + 1 });
        }
    }
};

const Grid = struct {
    pub fn render(_: Grid, cx: *Cx) void {
        const st = cx.state(s.State);
        const count = st.numImages();
        if (count == 0) {
            cx.render(ui.box(.{ .style = .{
                .width = .{ .grow = 1 },
                .height = .{ .grow = 1 },
                .alignment = .center,
            } }, .{
                ui.text("没有图片 · 点击「打开文件夹」选择目录", .{ .size = 15, .color = .subtext }),
            }));
            return;
        }

        // 响应式列数：用滚动视口宽度，减去左右对称 padding。
        //
        // cx.scroll 返回的 viewport 滞后一帧：侧栏刚展开的那一帧，它还是
        // "未扣侧栏"的旧宽度，直接用会多算一列，最右一列被裁掉。
        // 用上一帧的侧栏状态判断 viewport 是否已包含侧栏宽度，再做补偿。
        const scroll = cx.scroll(cx.id(.{ .name = "thumb-grid" }));
        var viewport_w = if (scroll) |sc| sc.viewport.width else 1200.0;
        const sidebar_shown = st.sidebar_open;
        // viewport 未包含侧栏宽度时补上（sidebar_prev 记录 viewport 对应的侧栏状态）。
        if (sidebar_shown != st.sidebar_prev) viewport_w -= SIDEBAR_W;
        if (viewport_w < MIN_CARD_W) viewport_w = MIN_CARD_W;
        const inner = @max(viewport_w - GRID_PAD * 2.0, MIN_CARD_W);
        const cols: usize = @intCast(@max(1, @min(12, @as(i32, @intFromFloat(@floor((inner + CARD_GAP) / (CARD_W + CARD_GAP)))))));
        const card_w = @max((inner - CARD_GAP * @as(f32, @floatFromInt(cols - 1))) / @as(f32, @floatFromInt(cols)), MIN_CARD_W);
        const rows: u32 = @intCast((count + cols - 1) / cols);
        st.grid_cols = @intCast(cols);
        st.grid_card_w = card_w;
        // 记录"viewport 对应的侧栏状态"，供下一帧判断是否需要补偿。
        st.sidebar_prev = sidebar_shown;

        cx.render(List(ThumbRow){
            .key = "thumb-grid",
            .count = rows,
            .gap = 8,
        });
    }
};

const ThumbRow = struct {
    index: u32,

    pub const count_max: u32 = 4096;

    pub fn height(_: *Cx, _: u32, _: f32) f32 {
        return ROW_H;
    }

    pub fn render(self: ThumbRow, cx: *Cx) void {
        const st = cx.state(s.State);
        const cols = st.grid_cols;
        const start = self.index * cols;
        var children: [12]ThumbCard = undefined;
        var n: usize = 0;
        var col: usize = 0;
        while (col < cols and n < children.len) : (col += 1) {
            const pos = start + col;
            if (pos >= st.numImages()) break;
            children[n] = .{ .pos = @intCast(pos) };
            n += 1;
        }
        cx.render(ui.box(.{ .style = .{
            .direction = .row,
            .width = .{ .grow = 1 },
            .height = .{ .grow = 1 },
            .padding = .{ .left = GRID_PAD, .right = GRID_PAD },
            .gap = CARD_GAP,
        } }, children[0..n]));
    }
};

const ThumbCard = struct {
    pos: u32,

    pub fn render(self: ThumbCard, cx: *Cx) void {
        const st = cx.state(s.State);
        const card_w = st.grid_card_w;
        if (self.pos >= st.filtered.items.len) return;
        const idx = st.filtered.items[self.pos];
        var key_buf: [64]u8 = undefined;
        const key = thumbKey(idx, &key_buf);

        // 只为可见卡片请求/注入缩略图，避免 3000 张把图集 1024 条目挤爆。
        if (!st.requested.contains(idx)) {
            st.requested.put(st.gpa, idx, {}) catch {};
            if (idx < st.paths.items.len) {
                var req: s.ThumbRequest = .{ .index = idx, .path_len = 0, .path = @splat(0) };
                const path = st.paths.items[idx];
                const n = @min(path.len, req.path.len);
                @memcpy(req.path[0..n], path[0..n]);
                req.path_len = @intCast(n);
                st.thumb_reqs.push(st.gpa, req);
            }
        }
        if (st.thumbs.get(idx)) |thumb| {
            const window = gooey.internals.cx.windowOf(cx);
            const atlas = window.resources.image_atlas;
            if (atlas.get(gooey.internals.images.keyFor(key)) == null) {
                _ = atlas.cacheRgba(gooey.internals.images.keyFor(key), thumb.width, thumb.height, thumb.rgba) catch {};
            }
        }
        var name_buf: [s.NAME_MAX]u8 = undefined;
        const path = st.paths.items[idx];
        const name = std.fs.path.basename(path);
        const shown = if (name.len <= name_buf.len) name else name[name.len - name_buf.len ..];
        @memcpy(name_buf[0..shown.len], shown);

        cx.render(ui.box(.{
            .on_click = cx.on(s.State.openThumb, .{ .arg = self.pos }),
            .style = .{
                .direction = .column,
                .width = .{ .fixed = card_w },
                .height = .{ .fixed = ROW_H - 8.0 },
                .padding = .all(16),
                .gap = 8,
                .alignment = .center_cross,
                .background = .{ .rgba = Color.hex(0x232634) },
                .border = .{},
                .corner_radius = .all(10),
            },
        }, .{
            ui.paint(u32, &st.thumb_flags[idx], paintThumb, .{
                .width = .{ .fixed = THUMB },
                .height = .{ .fixed = THUMB },
            }),
            ui.text(name_buf[0..shown.len], .{ .size = 12, .color = .text }),
        }));
    }
};

fn thumbKey(index: u32, buf: *[64]u8) []const u8 {
    return std.fmt.bufPrint(buf, "gooey-thumb://{d}", .{index}) catch "gooey-thumb://0";
}

fn paintThumb(index: *const u32, painter: *ui.Painter) void {
    var buf: [64]u8 = undefined;
    const key = thumbKey(index.*, &buf);
    painter.image(key, painter.bounds, .{ .fit = .contain, .corners = .all(6) });
}

const SlideStage = struct {
    pub fn render(_: SlideStage, cx: *Cx) void {
        const st = cx.state(s.State);
        var label_buf: [96]u8 = undefined;
        const label = if (st.current) |cur|
            std.fmt.bufPrint(&label_buf, "第 {d} / {d} 张 · 缩放 {d:.0}%", .{ cur + 1, st.numImages(), @as(f32, st.zoom) * 100.0 }) catch ""
        else
            std.fmt.bufPrint(&label_buf, "共 {d} 张", .{st.numImages()}) catch "";
        cx.render(ui.box(.{ .style = .{
            .direction = .column,
            .width = .{ .grow = 1 },
            .height = .{ .grow = 1 },
            .gap = 8,
            .padding = .all(8),
        } }, .{
            ui.box(.{ .style = .{ .direction = .row, .width = .{ .grow = 1 }, .gap = 8, .alignment = .center_cross } }, .{
                Button{ .label = "<", .variant = .secondary, .on_click = cx.on(s.State.prev, .{}) },
                Button{ .label = ">", .variant = .secondary, .on_click = cx.on(s.State.next, .{}) },
                ui.text(label, .{ .size = 14, .color = .subtext }),
                ui.box(.{ .style = .{ .width = .{ .grow = 1 } } }, .{}),
                Button{ .label = "缩小", .variant = .secondary, .size = .small, .on_click = cx.on(s.State.zoomOut, .{}) },
                Button{ .label = "复位", .variant = .secondary, .size = .small, .on_click = cx.on(s.State.zoomReset, .{}) },
                Button{ .label = "放大", .variant = .secondary, .size = .small, .on_click = cx.on(s.State.zoomIn, .{}) },
            }),
            ui.box(.{
                .key = .{ .name = "slide-stage" },
                .focusable = true,
                .on_gesture = cx.on(s.State.gesture, .{}),
                .on_pointer_drag = cx.on(s.State.drag, .{}),
                .style = .{
                    .width = .{ .grow = 1 },
                    .height = .{ .grow = 1 },
                    .clip = .clip,
                    .background = .{ .rgba = Color.hex(0x11131c) },
                },
            }, .{
                ui.paint(s.State, cx.state(s.State), paintSlide, .{
                    .width = .{ .grow = 1 },
                    .height = .{ .grow = 1 },
                }),
            }),
        }));
    }
};

fn paintSlide(st: *const s.State, painter: *ui.Painter) void {
    if (st.full_rgba == null) return;
    const iw: f32 = @floatFromInt(st.full_width);
    const ih: f32 = @floatFromInt(st.full_height);
    if (iw <= 0 or ih <= 0) return;
    const b = painter.bounds;
    const fit = @min(b.width / iw, b.height / ih);
    const scale = fit * st.zoom;
    const dw = iw * scale;
    const dh = ih * scale;
    const rect = ui.Rect{
        .x = b.x + (b.width - dw) * 0.5 + st.pan_x,
        .y = b.y + (b.height - dh) * 0.5 + st.pan_y,
        .width = dw,
        .height = dh,
    };
    painter.image(full_key, rect, .{ .fit = .fill });
}
