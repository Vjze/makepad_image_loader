/// 组件向 App 发出的高层协调命令：
/// 组件在各自的 handle_event / WidgetMatchEvent 中处理完自身逻辑后，
/// 通过 `cx.widget_action` 发出，由 App 在 MatchEvent::handle_actions 中统一消费，
/// 完成需要跨组件协调的 UI 操作（切换页面、加载图片等）。
#[derive(Clone, Debug)]
pub struct OpenImage {
    pub image_index: usize,
}

/// 胶片条点击某张缩略图：切换幻灯片到该图（不重新进幻灯片页）。
#[derive(Clone, Debug)]
pub struct FilmStripPick {
    pub image_index: usize,
}

// 后台线程解码缩略图的结果不走 action：它经共享状态队列回传，
// 由 ImageGrid 在 `Event::Signal` 里 drain 消费（见 `scan.rs` 的 `ThumbMsg`）。
// 失败也必须回传，否则 `thumb_in_flight` / `loaded_image_idxs`
// 会永久残留该索引，坏图一多就再也无法加载任何缩略图。

/// 后台扫描线程回传的**图片总数**。
///
/// 走 Makepad 的 action 通道（`Cx::post_action`）：产出的是**裸 action**（不是
/// `WidgetAction`），UI 侧直接 `action.downcast_ref::<ScanTotal>()` 取，
/// 不要套两层 downcast。
///
/// 只在统计阶段发一次，用来驱动「Start → Scanning(total>0) / Done(total==0)」
/// 的状态迁移 —— 详见 `scan.rs`。
///
/// 注意：`ActionTrait` 有 blanket impl（`platform/src/action.rs`），
/// 这里**不要**手写 `impl ActionTrait`，否则 `conflicting implementations`。
#[derive(Clone, Debug)]
pub struct ScanTotal {
    pub total: usize,
}
