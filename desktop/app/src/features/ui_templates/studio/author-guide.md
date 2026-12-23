# PuppyOne Rust 风格工作区

官方窗口只用内置风格。在官方窗口的设置中选择这个目录，确认信任后再打开开发者窗口。直到停止或退出，保存会触发本地编译并启动新窗口。原生 Rust 可以读写文件、访问网络，代码错误会使开发者窗口退出。请在授权前审阅修改。不要加入构建脚本或 Cargo 项目。

## 在创意模式中协作

当前目录名以 `creative-` 开头时，这是用户的独立外观草稿。只编辑当前目录的界面和图片，尊重用户已有修改。根据用户的描述或参考图调整外观，简短说明实际改了什么。可以把建议的风格名写入 `STYLE_NAME.txt`（一行，至多 48 字）。不要更改应用、运行工具链、启动预览或替用户确认授权。

调色优先编辑应用生成的 `canvas.rs` 中的 LIGHT 和 DARK 两行数组。依次对应底色、侧栏、文字、主色、气泡、点缀。用 `Some(0x2563ebff)` 表示红绿蓝和不透明度，用 `None` 表示继承。保留其它代码和格式。两行可分别修改，保存后主窗口同步。任意 Rust 配色逻辑写在 `theme.rs`，注意已有色块会覆盖同一颜色。用户气泡和它的字体可从 `chat/user_message.rs` 开始调整。更复杂的 Rust 修改需要用户确认后才能运行，在独立的预览窗口看完整效果。

## 直接使用 GPUI

只改一个区域时不需要根文件。要完全控制 Agent 界面，在此目录新建 `native.rs`，下面的例子增加一条横幅，保留侧栏、聊天工作台和右侧抽屉。每个原生组件只能取一次。两侧栏沿用窗口宽度，可写 `ui.sidebar().map(|pane| pane.w(px(240.)))` 指定宽度。`native.rs` 优先于 `main.rs` 的根布局。

```rust
use po_ui_templates::native::prelude::*;

pub fn view(ui: &mut Ui) -> impl IntoElement {
    let accent = if ui.is_dark() { 0x35ddbf } else { 0xb0f2dd };
    div().flex().flex_col().size_full()
        .child(div().p_3().bg(rgb(accent)).text_color(rgb(0x101010)).child("My workspace"))
        .child(div().flex().flex_1().min_h_0()
            .children(ui.sidebar())
            .child(div().flex_1().min_w_0().child(ui.workbench()))
            .children(ui.context_drawer()))
}
```

## 用原生 GPUI 只重做一个区域

在当前风格的 `native/` 目录新建一个下表中的 `.rs` 文件。它和根布局 `native.rs` 相互独立，不需要复制 `main.rs`。推荐先看 `../default/native/pane_header.rs`。例如在 `native/pane_header.rs` 移动图标、单独给标题上色，保留系统拖动和原生操作：

```rust
use po_ui_templates::native::prelude::*;

pub fn view(ui: &mut PaneHeaderUi) -> impl IntoElement {
    let title = ui.title_view.take().map(|v| v.text_color(ui.inks.secondary));
    let label = div().flex().flex_1().min_w_0().items_center()
        .children(title).children(ui.location.take());
    div().flex().flex_1().min_w_0().h_full().items_center()
        .children(ui.caption(label))
        .children(ui.mark_with(ui.inks.muted))
        .children(ui.actions.take())
}
```

文件名（省略 `.rs`）与 `view` 的 `&mut` 参数类型如下。只能在信任并编译的原生风格中使用；不要加载陌生源码。每次绘制得到当前区域的新对象，不要缓存控件。用 `.children(ui.editor.take())` 取走一个控件，第二次取或当前不可用时为 `None`。颜色优先复用 `ui.inks` 中已有的 `primary`、`secondary`、`muted`；`PaneHeaderUi.ink` 还考虑了非活跃窗格和 compact 覆盖。

| 文件 | 参数类型 | 可用内容 |
|---|---|---|
| `pane_header` | `PaneHeaderUi` | 已启动窗格的 `title`、`title_view`、`location`、`mark()`、`caption(element)` 和 `actions`；窗口两端和空白页仍由应用维护 |
| `launcher` | `LauncherUi` | `heading`、`location`、`composer`、`recent`（仅有历史区时）；错误和权限提示留在宿主 |
| `composer` | `ComposerUi` | `launcher`、`focused`、`running`、`can_send`，附件 `attachments`、编辑器 `editor` 和 `attach`、`visibility`、`sync`、`picker`、`primary` |
| `sidebar` | `SidebarUi` | `rail`、`computers`、`heading`、`search`、`list`、`account`；保留当前列表策略和拖放 |
| `machine_header` | `MachineHeaderUi` | `identity`、`new_chat`、`more`、`search` |
| `computer_tile` | `ComputerTileUi` | `name`、`edge`、`running`、`offline`、`connecting`、`creating`、`selected`、`mark`；不要越出方块 |
| `chat_card` | `ChatCardUi` | 在 `height` 内组合 `title`、`mark`、`status`、`more` 和 `updated`；标题带改名输入框 |
| `user_message`、`assistant_message` | `MessageUi` | `identity`、`streaming`、`body`，页脚 `actions` 或拆开的 `copy`、`timestamp`；不读取原文 |
| `activity` | `ActivityUi` | 步骤头的 `kind`、`status`、`expanded`、`duration_ms`、`icon`、`title`、`subject`、`metadata`；展开和详情留在宿主 |
| `model_row` | `ModelRowUi` | 仅替换菜单行的文字区，`label`、`provider`、`selected`、`disabled`；选择和键盘导航仍由菜单维护 |
| `drawer_header` | `DrawerHeaderUi` | `computer`、`files`、`screen`、`drag_area`、`more` |
| `files_toolbar` | `FilesToolbarUi` | `back`、`forward`、`breadcrumb`、`search`、`switcher`；搜索输入保留原生布局 |
| `new_machine` | `NewMachineUi` | `booting`、`header`、`hero`、`body` |
| `terminal` | `TerminalUi` | `title`、`status`、`rows`、`columns`、`grid`、`new_terminal` |
| `panel` | `PanelUi` | 已声明的非网页面板的 `id`、`content`、`running`、`waiting`、`details` 和可用时的 `new_chat` 回调 |
| `git`、`history`、`session_history`、`host_tools`、`browser`、`preview`、`screen` | `PageUi` | 用 `ui.take(po_ui_templates::surface::Slot::GitToolbar)` 等获取本页原生挂载点，未取走的挂载点跟在自定义内容后 |

`PageUi` 可取的挂载点：`git` 有 `GitToolbar`、`ChangesViewport`；两个历史页有 `HistoryToolbar`、`HistoryViewport`、`HistoryFooter`；`host_tools` 有 `ComputerName`、`ToolTabs`、`ToolLauncher`、`ToolViewport`；`browser` 有 `Back`、`UrlLabel`、`Reload`、`OpenExternal`、`BrowserViewport`；`preview` 有 `Back`、`Forward`、`Breadcrumb`、`FileName`、`SaveStatus`、`EditorViewport`；`screen` 有 `ScreenViewport`、`ConnectionStatus`、`ControlButton`、`Screenshot`、`ScreenExpand`、`DisplayOptions`、`StatusLed`、`PowerButton`、`Reconnect`。视口请放在 `.flex_1().min_h_0().min_w_0()` 的容器里，给操作区留出空间。

新入口只替换对应区域的构图。已有配色、组件尺寸、原生控件和背景仍可复用；删除该原生文件即回到原有动态或静态布局。不要取出后丢弃编辑器、发送/停止、菜单、视口等必要控件，也不要遮住它们；应用只能补挂尚未取走的控件，不能验证任意 GPUI 代码。用窄窗、分屏、深浅色、键盘和鼠标分别检查。

## 只改间距、字号或控件外观

在自己的风格目录根部编辑 `visuals.rs`。已有这个文件时直接改对应字段。新建时可以只写下面这个函数，其他值继承应用内置的 Default。

```rust
use po_ui_templates::visuals::*;

pub fn visuals(dark: bool) -> Visuals {
    let mut v = Visuals::for_mode(dark);
    v.chat.bubble_fraction = 0.65;
    v.tools.card_radius = if dark { 0. } else { 8. };
    v.files.row_height = 100.;
    v.attachments.card = 52.;
    v.attachments.image_icon = 24.;
    v.sidebar.action_stroke = 2.;
    v.sidebar.overview_min_width = 144.;
    if let Some(tiers) = v.conversation.as_mut() {
        tiers[1].content = 15.; // 中档对话字号
    }
    v.drawer.controls.header = 48.;
    v.drawer.tints.tab_selected = 0.12;
    v.tints.location_muted = if dark { 0.8 } else { 0.6 };
    v
}
```

可在 `../default/visuals.rs`、`../default/typography.rs` 和 `../default/drawer.rs` 查默认值。共享间距会影响多个控件，改一个组件优先用对应字段。区域文件中显式指定的样式优先。两种明暗模式都会校验，无效的值会阻止新预览启动。

首页和聊天输入框共用 `attachments`。可以分别改两个图标的大小和描边，也可以改移除按钮的大小与偏移。`tints.location_muted` 是路径文字混色中次级文字的权重，取值 0 到 1。`tints.nav_selected` 和 `tints.nav_hover` 同时控制侧栏行与角标周围的底色。电脑配色可查 `marks`，云电脑加载和重试标题的颜色在 `indicators.sidebar_machine`。

复制 Default 或只改颜色时，对话排版会随风格一起继承。三档按小、中、大排列。每档的 `content` 与 `unread` 取 8 到 48，`weight` 与 `reply_weight` 取 100 到 900。设置 `v.conversation = None` 可沿用紧凑排版。首页电脑卡片的宽度需满足 `1 <= overview_min_width <= overview_max_width`。

Agent 右抽屉的顶栏高度 `v.drawer.controls.header` 取 32 到 96，文件工具栏高度用 `v.drawer.files.toolbar`，选中、悬停等颜色权重用 `v.drawer.tints`（0 到 1）。分隔线和阅读字号在 `components.rs` 的 `c.drawer` 中。

优先用 `Visuals::for_mode(dark)` 继承默认值。如果旧风格完整列出了 `Visuals { ... }` 的每个字段，可在最后添加 `..Visuals::for_mode(dark)`，继承新增的 `conversation` 和 `drawer`。

### 只改某个组件

可选的 `components.rs` 与 `visuals.rs` 放在同一目录。新风格调用 `ComponentStyles::for_mode(v, dark)`，只覆盖需要的组件。原有返回 `Components` 的函数、完整结构体写法和仅含 `visuals.rs` 的风格都可继续使用。

```rust
use po_ui_templates::visuals::*;

pub fn components(v: &Visuals, dark: bool) -> ComponentStyles {
    let mut c = ComponentStyles::for_mode(v, dark);
    c.sidebar.width = Some(300.);
    c.sidebar.divider = 16.;
    c.path_heading.height = 36.;
    c.path_heading.margin_top = 16.;
    c.computer_tile.size = 40.;
    c.computer_tile.badges = true;
    c.composer.attachment_padding = 8.;
    c.pane_header.height = 48.;
    c.pane_header.location = Location::DrawerButton;
    c.drawer.divider = DrawerDivider::Inset(14.);
    c.drawer.header_secondary = true;
    if let Some(mut reading) = c.drawer.reading {
        reading.medium.body = 15.;
        reading.medium.body_line_height = 26.;
        reading.medium.edge = 24.;
        c.drawer.reading = Some(reading);
    }
    c
}
```

`sidebar.width` 指定初始宽度，用户拖过左栏之后优先使用保存的宽度。按路径分组时，目录标题和已保存分组共用 `path_heading`。高度范围为 24–96，上间距为 0–96，外侧缩进 `inset` 和内边距 `padding` 分别为 0–64。默认后三项跟随 `v.spacing.normal`。

`drawer` 控制右侧抽屉顶栏与窄栏文件排版：`divider` 可选 `DrawerDivider::None`、`DrawerDivider::Full` 或 `DrawerDivider::Inset(0..=64)`（当 `context_drawer/layout.rs` 已声明显式 `border_b` 时以布局边框为准）；`header_secondary` 决定抽屉电脑名是否采用次级文字色；`reading` 提供小/中/大三档 `DrawerReading`（默认 `Some(DrawerReading::balanced())`，设为 `None` 可退回紧凑文件列表和编辑器默认间距）。所有字段都会在安装前校验范围。

`computer_tile.size`（28–44）和 `mark`（14–32）默认继承 `v.sidebar.tile_size` 和 `v.sidebar.mark_size`。显式设置 `computer_tile().size(px(40.))` 会覆盖该尺寸，图标和内边距需要放得下。中心由 `computer_tile.center` 控制。图标闪动表示电脑有任务在运行，连接中由状态灯提示。`badges` 控制网格角标显示的细节。

左右栏和会话标题的排版互相独立。按路径分组只影响侧栏会话组织。选中标题色可直接写 `chat_card().selected_text_color(rgb(0x2255ff)).child(card_body())`，在拆分标题的视图中同样生效。文件卡片要自定悬停和选中色，请用 `file_name()` 组合布局。

## 从一个文件开始

- `../default/` 和其余风格是同级目录。只修改此目录下的文件，其他目录不会参与当前预览。
- 新对话头像可在 `agent_bench/launcher.rs` 里写 `launcher().child(portrait("assets/images/face.png")).child(speech_bubble("Hi")).child(launcher_body())`。把透明 PNG 放在本目录的 `assets/images/`。
- 用 Rust 函数和链式布局。只有本目录下的文件参与构建，无需 Cargo.toml、构建脚本或配置语言。动态入口使用 `puppyone_ui::prelude::*`。使用与安装包匹配的 Rust 工具链。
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
- 从 Default 复制整个窗口时，同时复制 `main.rs` 和 `panes.rs`。后者定义两侧栏的初始宽度。只改一处时不需要整套复制。
- `agent_bench/new_machine.rs` 改新建电脑面板的宽度、圆角、标题、图标区和内容外框。`chat/session_menu.rs` 改模型菜单的宽高、左列和按钮。`chat/history.rs` 改启动页会话历史的工具栏、列表、页脚和行。用 `chat/activity.rs` 的 `ActivityKind::Timeline` 分支改时间线标题、色带和间距。保留每一个原生操作。
- `chat/layout.rs` 可以分别摆放任务、状态、聊天流和输入框。`chat/turn.rs` 可以组合提问、步骤和回答。Receipt 和 Headline 示例各有额外的 `chat/` 文件。原生滚动和编辑状态由应用维护。

## 改配色

在设置里打开配色文件时，应用会为新草稿准备 `theme.rs` 和 Default 的 `palette.rs`。要查看亮暗两套原始色值、Markdown 和表格的默认参数，请打开 `palette.rs`。手动复制 Default 的 `theme.rs` 时一起复制它引用的 `palette.rs`。只改几个字段时可以单独写下方的 `theme.rs`，无需复制默认值。

不论是否有 `main.rs`，都用同一个 `theme.rs` 定义颜色、Markdown 和表格。动态视图可以直接读 `cx.colors().text_muted`、`cx.colors().accent` 等已解析的角色值。例如 `row().bg(cx.colors().sidebar)`。如果希望从官方的 Warm 变体开始，把 `../default/variants/warm.rs` 复制到本目录同名子目录，在文件顶部添加 `#[path = "variants/warm.rs"] mod warm;`，然后在下面函数开头调用 `warm::apply(t, is_dark(), rgba);`。

浅色和深色各调用一次同一个函数。只填写要修改的字段，其余字段使用默认值。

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
- 预览期间保存会触发编译。构建失败时保留上一版，在设置中查看诊断。不需要导出或安装风格包。

## 在聊天旁边打开网页

在风格目录中新建 `panels/reader.rs`。把下面的网址替换成你信任的 HTTPS 网站。网页自己负责内容、播放和滚动。

```rust
use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    panel().size_full().child(webview("https://example.com/").flex_1())
}
```

想让网页常驻聊天外侧，把下面这段放进同一风格的 `main.rs`。保存并编译成功，右边就有可拖宽的网页面板。核对站点后点「允许并加载网页」。切换聊天时，窗口里的网页保留。

```rust
use puppyone_ui::prelude::*;

pub fn view(cx: &Ui) -> View {
    row().size_full()
        .child(div().flex_1().overflow_hidden().child(official::root(cx)))
        .child(cx.panel("reader").resizable(px(360.)))
}
```

- `official::root(cx)` 是 Default 的布局。可以只放 `cx.workbench()`，也可以完全省略工作台、侧栏和抽屉。把多个不同名字的面板用 `row()` 和 `column()` 组合成多栏或网格。每个名字只在当前风格的 `panels/` 中查找，根布局里每帧最多使用一次。原生 GPUI 的 `native.rs` 用 `ui.panel("reader")` 取一次，找不到或重复取时返回 `None`。
- 自绘标题栏时，给标题和空白处留一个可拖动容器，例如 `row().window_drag().flex_1().h(px(48.)).child(text("Studio"))`。把按钮放在容器旁边。拖动区只用于窗口根布局，不能嵌套点击操作、滚动列表或原生控件。
- 窗口级开关用 `cx.window_toggled(0)` 读取，给按钮加 `.on_click(cx.actions().window_toggle(0))`。编号为 0 到 63，切换电脑时保留，换外观时重置。按电脑保存的开关仍用 `cx.toggled(0)`。参考 `../matinee/main.rs`。
- 要把面板作为聊天分屏里的独立标签，可在当前风格的新建空白页点「添加面板」。这个菜单只列出当前风格的面板。切换外观会保留用户已打开的标签。

每个独立面板最多放一个 `webview()`，不能放进折叠区、消息或侧栏。只支持 HTTPS 域名。同一站点内可以翻页，跨域跳转、弹窗和下载受限，依赖外部登录或跨域播放器的网页可能无法正常工作。网页不能调用应用接口或读取聊天。关闭网页、切走整个面板或模板更换地址后需重新允许。网页仍可请求外部资源。不要把密码或令牌写入网址，分享风格源码时也会分享网址。

## For agents

Edit trusted Rust files in this directory. For a new root or a dynamic chat override, import `puppyone_ui::prelude::*`. Set colours and document metrics in `theme.rs` with `fn theme(t: &mut Theme)`. Read resolved colour roles from `cx.colors()` in dynamic views. Use GPUI Styled functions in each region for composition. Preserve the native viewports and actions. References in `../default/` and sibling styles are never compiled as part of the local draft. For direct GPUI, use native.rs and po_ui_templates::native::prelude. A developer session runs native code with the user’s permissions. Never change files outside the chosen source directory.
