# PuppyOne Rust 风格工作区

编辑这个目录下的 Rust 源码。只有在开启本机实时预览后，工具才会编译并运行你的源码。只预览你信任的代码。分享时使用应用导出的成品目录。应用加载成品时只读取数据和图片。

## 改配色

编辑根目录的 `theme.rs`。浅色和深色各调用一次同一个函数。只填写要修改的字段，其余字段使用默认值。

```rust
use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let dark = is_dark();
    t.style.agent_sidebar = Some(rgb(if dark { 0x162420 } else { 0xdce5e0 }));
    t.style.user_bubble = Some(rgb(if dark { 0x234037 } else { 0xd6e9e1 }));
    t.markdown.block_gap = Some(Length::Px(16.));
    t.table.radius = Some(Length::Px(8.));
}
```

## 改布局

- `agent_sidebar/` 管左栏，`agent_bench/` 管工作台，`chat/` 管聊天，`terminal/` 管终端，`context_drawer/` 管右栏，`panels/` 可以新增面板。
- 组件用 Rust 函数和 GPUI Styled 编写。例子有 `.font_family("Georgia")`、`.italic()`、`.border_l(px(2.))`。保留原生控件和唯一视口。输入法、编辑、滚动、终端、发送与权限检查由应用维护。
- 新草稿从官方源码开始。可以从 `../official/` 或 `../presets/paper/` 等目录复制同名文件。复制带壁纸的布局时一并复制图片。删除不需要的覆盖文件即可继承内置布局。两个模式应提供相同的区域、面板和左栏视图名。
- 使用 `wallpaper("wallpaper.jpg")` 时在对应目录放置 JPEG，也可分为 `wallpaper.light.jpg` 与 `wallpaper.dark.jpg`。每张最多 1 MiB，两种模式的不同图片共用 2 MiB。
- 预览期间保存会触发编译。构建失败时保留上一版，在设置中查看诊断。无需编辑编译缓存或生成的 manifest.json。

## For agents

Edit trusted Rust files in this directory. Use the root `theme.rs` for the shared palette and document metrics. Use GPUI Styled functions in each region for composition. Preserve the native viewports and actions. References in `../official/` and `../presets/` are never compiled as part of the local draft. Share only the exported package.
