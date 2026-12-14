# PuppyOne Rust 风格工作区

每个目录都是一个独立的风格。新增风格从原生默认布局开始，可只覆盖需要的区域。只预览你信任的源码，静态扩展会在本机运行导出工具。分享时提供应用导出的成品目录。动态包中包含受限的 Wasm 模块，安装者无需 Rust。

在 Agent 界面用 ⌘⌥⇧0（其他平台 Ctrl+Alt+Shift+0）停止预览并恢复内置布局。源码和会话保留。

## 从一个文件开始

- `../default/` 和其余风格是同级目录。只修改此目录下的文件，其他目录不会参与当前预览。
- 新对话头像可在 `agent_bench/launcher.rs` 里写 `launcher().child(portrait("assets/images/face.png")).child(speech_bubble("Hi")).child(launcher_body())`。把透明 PNG 放在本目录的 `assets/images/`。
- 用 Rust 函数和链式布局。只有本目录下的文件参与构建，无需 Cargo.toml、构建脚本或配置语言。动态入口使用 `puppyone_ui::prelude::*`。工具链需要 `wasm32-unknown-unknown`。
- 只给输入框加光晕时，把下面的内容存成 `chat/composer.rs`。`official::composer` 复用原生输入框，`cx.composer` 会再次调用当前覆盖。

```rust
use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, id: SessionId) -> View {
    div()
        .rounded(px(24.))
        .shadow(drop_shadow(0., 0., 30., rgba(0x8855ff55)))
        .child(official::composer(cx, id))
}
```

- 要改变整个 Agent 界面，复制 `../board/main.rs` 到 `main.rs`。用 `mod` 引用自己的模块。`cx.sessions()` 提供当前电脑可见的会话卡片，`cx.actions().open_chat(id)` 将真实点击绑定到会话。
- `chat/layout.rs` 可以分别摆放任务、状态、聊天流和输入框。`chat/turn.rs` 可以组合提问、步骤和回答。Receipt 和 Headline 示例各有额外的 `chat/` 文件。原生滚动和编辑状态由应用维护。

## 改配色

在设置里打开配色文件时，应用会为新草稿准备 `theme.rs` 和 Default 的 `palette.rs`。要查看亮暗两套原始色值、Markdown 和表格的默认参数，请打开 `palette.rs`。手动复制 Default 的 `theme.rs` 时一起复制它引用的 `palette.rs`。只改几个字段时可以单独写下方的 `theme.rs`，无需复制默认值。

新的 `theme.rs` 使用静态签名。也可以用下面的动态签名替换它，只改一个属性。

```rust
use puppyone_ui::prelude::*;

pub fn theme(cx: &Appearance) -> Theme {
    let mut t = official::theme(cx);
    t.user_bubble = Some(rgb(if cx.is_dark() { 0x234037 } else { 0xd6e9e1 }));
    t
}
```

若要设置更细的文档属性，可以改用 `../default/theme.rs` 的静态接口。两种写法任选一种。浅色和深色各调用一次同一个函数。只填写要修改的字段，其余字段使用默认值。

```rust
use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let dark = is_dark();
    t.style.agent_sidebar = Some(rgb(if dark { 0x162420 } else { 0xdce5e0 }));
    t.style.user_bubble = Some(rgb(if dark { 0x234037 } else { 0xd6e9e1 }));
    t.style.sidebar_divider = Some(rgba(if dark { 0xffffff25 } else { 0x13281f24 }));
    t.style.composer_focus = Some(rgb(if dark { 0x99debf } else { 0x237851 }));
    t.markdown.block_gap = Some(Length::Px(16.));
    t.table.radius = Some(Length::Px(8.));
}
```

## 改布局

例如把下方文件保存为 `chat/user_message.rs`。消息正文只取消左内边距和圆角，其他三边沿用 Default。要让四边都没有留白，改成 `.p(px(0.))`。省略的区域继承完整默认布局。已提供的区域按原生控件匹配外框，按钮和顺序使用自己写的结构。

```rust
use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    user_message()
        .child(message_body().pl(px(0.)).rounded(px(0.)))
        .child(message_actions())
}
```

- 终端留白改 `terminal/layout.rs` 里的 `terminal_grid()`。左栏会话卡片改 `agent_sidebar/components/chat_card.rs`。右侧文件和屏幕分别在 `context_drawer/files/` 和 `context_drawer/screen/`。

- `agent_sidebar/` 管左栏，`agent_bench/` 管工作台，`chat/` 管聊天，`terminal/` 管终端，`context_drawer/` 管右栏，`panels/` 可以新增面板。
- 组件用 Rust 函数和 GPUI Styled 编写。例子有 `.font_family("Georgia")`、`.italic()`、`.border_l(px(2.))`。保留原生控件和唯一视口。输入法、编辑、滚动、终端、发送与权限检查由应用维护。
- 新草稿默认继承官方布局。可以从 `../default/` 或 `../paper/` 等目录复制同名文件。复制带壁纸的布局时一并复制图片。删除不需要的覆盖文件即可继承内置布局。两个模式应提供相同的区域、面板和左栏视图名。
- 使用 `wallpaper("wallpaper.jpg")` 时在对应目录放置 JPEG，也可分为 `wallpaper.light.jpg` 与 `wallpaper.dark.jpg`。每张最多 1 MiB，两种模式的不同图片共用 2 MiB。
- 预览期间保存会触发编译。构建失败时保留上一版，在设置中查看诊断。无需编辑编译缓存或生成的 manifest.json。

## For agents

Edit trusted Rust files in this directory. For a new root or a dynamic chat override, import `puppyone_ui::prelude::*`. Use the static `theme.rs` signature if you need document metrics. Use GPUI Styled functions in each region for composition. Preserve the native viewports and actions. References in `../default/` and sibling styles are never compiled as part of the local draft. Share only the exported package.
