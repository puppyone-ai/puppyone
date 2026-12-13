# PuppyOne UI 模板工作区

这里的 Rust 只在你开启本机实时预览时编译运行。请仅编辑可信源码。应用不会从下载的显示数据执行 Rust。

- 活动源码在本目录。示例入口是 `context_drawer/files/layout.rs`，显示在 Agent 右侧的文件页。
- 需要改其他区域时，从相邻的 `../official/` 复制同名相对路径的单个文件。未提供的区域沿用内置模板。移除该文件即可恢复对应区域。
- `agent_sidebar/` 管左栏视图，`agent_bench/` 管工作台，`chat/` 管聊天，`terminal/` 管终端，`context_drawer/` 管右栏，`panels/` 可以新增面板。
- 使用 Rust 函数和 GPUI Styled。颜色省略时保留原生外观，固定色用于两种模式。用 `po_ui_templates::is_dark()` 分别选取深浅配色，共用同一份布局。每种模式必须导出相同的区域、面板和左栏视图名。
- 使用壁纸时写 `wallpaper("wallpaper.jpg")`，在对应目录放置 JPEG。也可选用 `wallpaper.light.jpg` 和 `wallpaper.dark.jpg`。每张最多 1 MiB，总计最多 2 MiB。
- 保留必要的原生控件及唯一视口。不要写文件操作、网络访问或点击回调。输入法、文件编辑、终端和发送行为由宿主维护。
- 开启实时预览后，保存即编译。若出错请查看设置里的诊断，修复再保存。不要修改缓存或生成的 manifest.json。只分享生成的成品目录。

## Author notes

This is the active local Rust workspace. Start with one file from `../official/` at the same relative path. Use GPUI Styled and `po_ui_templates::is_dark()`. Preserve required controls and viewport ownership. Never execute untrusted source. Saving while Live Preview is enabled builds both appearances. Share only the generated data folder.
