const std = @import("std");

pub fn build(b: *std.Build) void {
    const target = b.standardTargetOptions(.{});
    const optimize = b.standardOptimizeOption(.{});

    const gooey_dep = b.dependency("gooey", .{ .target = target, .optimize = optimize });

    const exe = b.addExecutable(.{
        .name = "gooey_app",
        .root_module = b.createModule(.{
            .root_source_file = b.path("src/main.zig"),
            .target = target,
            .optimize = optimize,
            .imports = &.{
                .{ .name = "gooey", .module = gooey_dep.module("gooey") },
                .{ .name = "gooey-components", .module = gooey_dep.module("gooey-components") },
            },
        }),
    });
    b.installArtifact(exe);

    const run_step = b.addRunArtifact(exe);
    run_step.step.dependOn(b.getInstallStep());
    b.step("run", "Run the app").dependOn(&run_step.step);
}
