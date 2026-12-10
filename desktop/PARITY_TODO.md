# Rust 前端与 Web 产品对齐 TODO

参考实现：`../../puppyone-baseline-5e87974ef`（v0.4.4 正式版 `5e87974ef`，2026-11-11，`product-source.json` 固定；此前的基准是 qubits@`686d41c49` 与 `671143f2a`）。本清单跟踪原生产品迁移；本轮要求的五个 1:1 复刻领域统一列于 §0.3，后文保留各模块的详细验收项。
状态：`[ ]` 未开始 · `[~]` 部分完成（写明缺什么）· `[x]` 完成并有测试/截图证据。

**qubits@686d41c49 对齐（2026-11-08）**：首页三类受众、Cloud 空间与团队发布、"谁能打开"、新建对话框、退役 Share 与服务对话框、Cloud 打开失败分类与推送合同码、Cloud Agents、单文件窗口、`puppyone open`、其他电脑（访问端与 Rust 原生 Host）。各组合同、提交、测试与真实 Cloud 收据、未覆盖项见 puppy-issues [Rust Alignment with qubits 686d41c49](https://github.com/puppyone-ai/puppy-issues/blob/main/document/puppyone-desktop/platform/rust-native-frontend/qubits-alignment.md#verification)；迁移映射登记在 `tools/ui-migration-map.json`。

**v0.4.4 对齐（2026-11-14，已实现并验收，未推送）**：159 个提交的差距（空间与标题栏、首页按地点分组、Create space、设置限定一个空间与 Members / Plan、Excalidraw 白板、HTML 文件夹访问与链接、Getting Started v2、从其他应用导入、项目文件夹丢失、Claude Code 登录、Git 元数据对账、其他电脑发布门控）。逐项清单与 ID（PN / RT / SC / TB / HG / CS / ST / MB / PL / AP / WB / HT / OB / IM / FA / AX / GW / HX / AC）见《PuppyOne-Rust-对齐v0.4.4-TODO-2026-11-14》；各组落地后合同在上面的 puppy-issues 文档原位更新。

**补齐缺口（2026-11-15，`bdd19b2e3`..，已实现，未推送）**：发布链路与自动更新（DS-1..5）、Mermaid / KaTeX 渲染服务（RD-1..4）、Markdown 行内图片 / 视频 / 网页嵌入 / MDX Tabs / 表格列宽 / 缺失与歧义链接 / 主题包作用到正文（MD-1..7）、DuckDB、白板内嵌 HTML 与主题切换、HTML 文件夹询问对话框、新建 Context Map（VW-1..5）、改类型重命名、剪贴板提示、拖到其他应用（EX-1、2、4）、发布分支、Continue / Abort、Git 错误对话框、备份到 Cloud、Word 修订对比（GT-1..5）、Model Connections 表单与 Host server 的 Cloud 一节（ST-1、2）、长回答折叠与历史打开失败原因（AG-1、2）、终端 OSC 8 与跨 scrollback 选区（TM-1、2）、PAC 代理（WN-2）。逐项状态与偏差见《PuppyOne-Rust-补齐缺口TODO-2026-11-14》；View 菜单缩放（WN-1）未做。

v0.4.4 收尾（`f677bd014`）：
- 各组全部提交，`tools/verify.py` 全过。
- 真实 qubits 上两项验收通过：
  - Cloud 项目链路；
  - 空间、成员、Plan、Create space 与邀请，结束时撤销邀请、删除空间。
  - qubits 的 catalog 里没有可购买的套餐，所以没有走报价和 checkout。
- Plan 用 v0.4.4 的 harness 做了两种主题的像素对照。
- 已知差异：
  - 白板的 SDK 打成一个 8.5 MB 脚本，切换主题后撤销历史清空（已修正，VW-3）；
  - HTML 的文件夹询问用系统对话框（已改为产品对话框，VW-4），页面摘要用 blake3；
  - Find it… 没有起始目录（GPUI 的限制）；
  - Computer access 在 Host 状态读取失败时显示“未共享”。
- 证据见 puppy-issues 的 `qubits-alignment.md#v044-alignment`。

## 0. 工作方法

### 0.1 TS → Rust 映射规则

按"组件边界"映射，而不是机械地一个文件对一个文件：

| TS 源 | Rust 目标 | 说明 |
| --- | --- | --- |
| `Foo.tsx` 组件 | `foo.rs` 模块，或所属模块里的 `fn foo(...)` | 名称保持 snake_case 同名，便于检索 |
| `useFoo.ts` hook | 所属 entity/controller 的状态与方法 | React hook 没有 GPUI 对应物，不单独建文件 |
| `fooModel.ts` / `*Registry.ts` 纯模型 | 同名纯 Rust 模块（无 gpui 依赖） | 由 `check-ui-boundaries.py` 守护 |
| `*.css` | `theme.rs` token + `ui/` 样式原语 | 功能代码不得自定义颜色 |
| `*VisualSmokeHarness.tsx`、`__tests__` | `excluded`（写明原因）或 Rust 测试 | 不计入映射 |

映射登记在 `tools/ui-migration-map.json`，`python3 tools/audit-ui-migration.py` 枚举源目录全部文件，未登记的自动记为 `pending`，被删除/改名的映射目标会报错。状态只允许 `partial` / `ported` / `excluded`：`ported` 必须写明验证证据（测试名或截图），否则审计失败。Agent 运行时层继续使用已有的 `tools/agent-migration-map.json`。

### 0.2 样式体系

- `src/theme.rs` 是唯一的颜色/几何/字号来源，取值来自：
  - 颜色：`sub-themes/default-neutral/theme.css`（原语）+ `src/styles/tokens.css`（语义层：sidebar、header、divider、menu…）
  - 几何：`packages/shared-ui/src/styles/control-geometry.css`、`tokens.css`（控件尺寸、行高、圆角、间距）
  - 字号：`src/styles/typography/foundations.css`（UI 字号角色，随三档文字尺度变化）
- `src/ui/` 提供与 Web 同名语义的样式原语（sidebar row/group、settings row/switch/segment/select/action、menu、icon button），功能代码只组合原语。
- `check-ui-boundaries.py` 扩展：`features/`、`app/` 等不得出现 `rgb(`/`rgba(` 字面色值。

### 0.3 五个领域的 1:1 复刻验收（2026-10-28 起）

验收单位是 TS 的产品行为、状态转换、异常处理和真实入口；已有接口或局部测试不算整项完成。参考 HEAD 必须同时绑定实际工作树输入哈希。

| 领域 | 当前已接入 | 完成前还必须验证 |
| --- | --- | --- |
| 文件操作 `[~]` | 原 Working Copy/Entity 重绑定；隐藏文档与目录后代保存屏障；复制源 flush；未知回执只对账；移动后 Undo 写回新路径；改扩展名换查看器（E-2）与改类型重命名（EX-1）；按资源范围排队（E-3） | 所有格式的实机验收；跨 Root 操作（多根工作区为实验功能，不在范围） |
| 工作区与 Explorer `[~]` | 本地树/选择/滚动/剪贴板保活及重核；目录移动保留子树；同工作区单文件边缘拖放及目标生命周期隔离；目录订阅（FSEvents）；Finder 拖入（含 WebView 窗格）与拖到其他应用（EX-4） | 完整每 Pane 视图状态、跨 Root composition；拖放实机验证；键盘/可访问性与 OS/像素验收 |
| Cloud 完整链路 `[~]` | 认证和 running Provider；显式 opening/polling 协议、项目/generation/期限/取消校验与根目录准入；首页/项目菜单进入、位置菜单、Agents、Share（2026-11-04）；同目标打开合并、草稿/未知结果（C-6.6）、viewer budget 准入；真实 qubits 上的 Cloud 项目链路验收（v0.4.4） | 生产后端验收；执行隔离（Cloud 项目不开放本地执行） |
| 文件查看器 `[~]` | Markdown、CSV、图片；代码/JSON 原生语法编辑、行号/折叠/缩进/括号补全、括号匹配/同词高亮/行尾空格、多光标/撤销；同实例语言重绑；产品查找及 Unicode 规范化；HTML Interact/Edit/Source、PDF、SQLite/DuckDB、Office、音视频、Excalidraw、Context Map、App 预览 | 严格几何/字体与历史预算；PuppyFlow；各查看器的完整 TS 能力、失败态与像素验收 |
| Markdown 高级功能 `[~]` | 原生基础格式、代码块及表格；真实工作区元数据解析；CSV 引用打开；Markdown/Wiki 点击与当前文档标题跳转；Front matter、Callout、脚注、图片行、行内 HTML、HTML 块（2026-11-04）；KaTeX、Mermaid、文字旁的行内图片、视频、网页嵌入、MDX Tabs、表格列宽、缺失 / 歧义链接样式（2026-11-15，RD、MD 组）；标题刻度轨与居中标题列表（Experimental 开关，默认开启）、Markdown / HTML 链接打开另一文档后定位到其标题（2026-12-09）；选区格式工具栏（块类型菜单、行内格式、五种高亮颜色，⌥F10 / Esc）、插入表格 / 代码块 / 数学块 / 分隔线 / 脚注 / 引用链接与清除格式快捷键、⌘0–6 标题、Mac ⌘⌥ 备用键、选中图片 / 公式按 Enter 显示源码、表格单元格 Tab / Shift-Tab / Enter / ⌘Enter / Esc、块拖拽手柄对齐组件可见顶部、重新加载的图片保持原尺寸（2026-12-09；插入表格直接用默认 3×2，未做行列对话框） | 其余 MDX 组件；backlinks/资源预览；HTML 文档内的 id 定位、引用可访问性；多 Root URI 和不同系统 locale 排序 |

工作区引用续作：`tools/reference-navigation.mjs --check` 固定 TS HEAD 与实际输入哈希，Rust 对照 1,200 个解析结果、4 个标题索引及 18 个 URL 策略。Shell 测试覆盖 CSV→真实文件、目录重绑定后缓存更新和跨项目保活；GPUI 覆盖 Markdown 点击、4px 拖选取消、空白命中与标题跳转不改正文。完整链接图、资源预览及多 Root 未完成，不能将该切片记为整项通过。

代码编辑续作（2026-10-29）：`tools/reference-code.mjs --check` 执行真实 TS 语言解析与 CodeMirror SearchQuery，756 组语言/缩进与 290 组 Unicode 搜索由 Rust 对照，31 个实际输入摘要保存在 `fixtures/editor/code-reference.json`。原生输入测试覆盖 emoji UTF-16、IME 提交/取消/unmark、冻结保存、外部替换、语言重绑后 Undo、实际键盘 JSON 配对/缩进、多光标、产品查找入口与编辑后计数。`dev-capture` 全量 460 passed / 9 ignored，Clippy all-targets `-D warnings` 与边界检查通过；未计为代码编辑或所有查看器的完整 1:1/OS/像素验收。

本批执行证据：`renaming_a_hidden_document_rebinds_its_native_history_without_changing_focus`、`resource_barrier_waits_for_composition_and_cannot_be_stolen_by_close`、`copying_a_directory_flushes_hidden_working_copies_without_replacing_them`、`failed_snapshot_cancels_the_mutation_and_thaws_every_affected_document`、`lost_rename_receipt_is_reconciled_without_replaying_the_mutation`、`project_return_restores_explorer_state_and_revalidates_loaded_folders`、`delayed_drop_cannot_attach_to_a_removed_and_recreated_pane_id`。这些覆盖文件与工作台切片，不将后面三项标为完成。

### 0.4 已完成项收口（2026-10-28）

- [x] CSV 宿主引用、Pane 菜单与查找接线已验收，见 N9；修正遗留的未完成标记。
- [x] 同步 8 个 locale 的现行 TS 投影；移除已退役的 Git sidebar layout 设置，补上持久化的“显示文件图标”开关；隐藏 glyph 保留行内槽位。证据：`hidden_file_icons_survive_preference_reload`、`legacy_theme_flag_becomes_an_explicit_mode_and_new_fields_default` 和 localization/file-icons 门禁。
- [x] 旧 native-editor-probe 明确退役，其验证入口迁到产品 `src/editor/`，不再构建已删除的输入实现。新门禁要求 IME、CSV 与宿主的具体契约用例通过，零匹配不能报成功；原实验源码仅保留为历史。
- [x] `tools/verify.py` 18 项全部通过：`dev-capture` **448 passed / 9 ignored**，fmt、边界、TS 参考、资产、Clippy、release、CPU 帧预算及现行编辑器专项 **46 passed**。运行前后源文件哈希一致；共享 `CARGO_TARGET_DIR` 的 release 哈希取自 Cargo 实际输出目录。收据：`artifacts/gpui-verification/result.json`、`artifacts/native-editor-verification/result.json`。

此前各日期下“localization / native probe 尚未解决”是当时记录，现由本节更新。§0.3 的五个完整领域仍未通过整体验收；没有把 Cloud、缺失查看器、Markdown 高级功能、跨 Root 或严格像素验收归档或改成完成。

### 0.5 2026-10-29 夜间批次（基准 v0.4.0；历史记录，基准已改为 qubits@671143f2a，现状见 §0.6）

参考实现改为 `../../puppyone`（v0.4.0，`9c500b3d`）。本批完成并有测试：

- [x] 基准升级：6 份参考夹具复核漂移后重新固定；映射审计扩大到 cloud/automation/payments 等 21 个根（未登记数相应增加，见审计输出）。
- [x] Explorer 导入/移动失败横幅（`operationError`）与首页取消关联提示（`removeHint`）。证据：`failed_import_or_move_shows_above_the_tree_and_retry_rereads_the_root`。
- [x] 运行底座：`platform::tasks`（EditorTaskScheduler 策略 v1）、`platform::host_budget`（itemHostBudgetDefaults，终端与 Agent CLI 接入）、File → Manage Running Sessions、`platform::watchdog`（主线程 250 ms 卡顿记录、worker panic 兜底、崩溃记录）、每查看器 `maxSourceBytes` 准入（本地文本上限升至 16 MiB）。
- [x] 多窗口：`app::windows`（New Window、菜单跟随当前窗口、Quit 逐窗口屏障、共享偏好）；本地目录订阅（FSEvents）。2026-11-04 起按 671143f2a：一个项目可在多个窗口打开、在哪选就在哪开（W-5）；Finder / 命令行打开文件夹总是开新窗口，不再注册文件夹处理程序（W-8）；macOS 关掉最后一个窗口不退出，点 Dock 恢复上次项目（W-13）。证据：`windows_share_preferences_and_a_project_opens_where_it_was_chosen`、`external_changes_reread_loaded_folders_through_the_directory_subscription`。
- [x] 应用菜单按 `native-menu-service` 补齐（About、Check for Updates、Services、Hide、Window、Help、Close Window）。
- [x] PDF 查看器（PDFium，`tools/fetch-pdfium.py`）与 AVIF（ImageIO 转码）。内容为引擎渲染，接近即可；外框与状态未做像素对比。
- [x] 账户与 Cloud 拆分（#83 #89）：`features::flags`、Settings Account/Plan 分组、首页 Sign in 跟随 Cloud。
- [x] Cloud 协议/模型：`workspace::cloud::{failure, locator, catalog, recovery, publish}`（打开失败分类、remote 定位与可信 origin、资源链接、首页目录合并排序、仓库关联重试、首次发布状态轴）。**界面尚未接入，C-6.6 草稿策略未做，Cloud 编辑仍不得开放。**

- [x] 第二轮：WebView 底座（`web_host`、`platform::webview` 协议）；HTML Interact/Source；音视频；Office（docx-preview、pptx-renderer、SheetJS、textutil）；SQLite 数据库预览；代码编辑器括号匹配/同词高亮/行尾空格；Cloud 首页目录、显式打开、Cloud Explorer Copy Link（打开时的画面已于 2026-11-04 改为产品的项目窗口等待画面，W-3；旧的两句加载文案已删除）。Cloud 文档在 C-6.6 草稿策略完成前只读。新界面均未做像素对比，WebView 显示未经真实窗口截图确认。

仍未完成（第二轮后）：HTML 可视化编辑、Context Map、App 预览；Cloud 切换/Share/History/Agent/发布界面/服务管理页/Billing/草稿策略；全部像素对比流程；右侧栏、设置与账户付费的剩余项。

- [x] 第三轮（`15ecae65`..`64e15606`）：Cloud 草稿与未知结果策略（`deferCloudBaseline`，C-6.6，Cloud 文档恢复可编辑）；Header Share 与 Share this project 对话框（缩略图未画）；Cloud History 侧栏（80 条分页、按需详情、共享有界缓存）；Header 本地/Cloud 切换、两侧宿主保活、checkout 的 Cloud 关联（C-4.3、C-7.1–7.3、C-5.4、C-5.8；Header 切换已于 2026-11-04 按产品删除，改为位置菜单，C-1/C-2）。像素流程新增：Cloud History（list 99.98% / detail 99.27% / empty 99.91%）、代码 99.7%、JSON 99.7%、图片 99.94%、图片失败 99.89%、二进制占位 99.83%。为代码 gutter 引入 `vendor/gpui-base`（0.8.0 + GutterMetrics，见 `PUPPYONE_PATCH.md`，`[patch.crates-io]`）。
- [x] 第四轮（`110df209`、`9d5be178`、`01568662`）：
  - 首页与 Header 项目菜单共用一个扁平列表（`buildHomepageProjects`），按实际修改时间、`localeCompare` 名称、ID 排序。（已过时：本轮的合并行、Open 下拉、打开偏好和只在 Cloud 的项目开专用窗口，产品在 671143f2a 都删除了。现状：本地文件夹和它的 Cloud 项目是两个条目，所有入口都在当前窗口进入，ADR-001、H-4、W-1。证据：`one_flat_list_ordered_by_actual_modification`、`a_folder_and_its_cloud_project_are_two_entries`、`a_linked_folder_opens_its_cloud_project_in_the_same_window`。）
  - 账号权限（用户、会话代次、API、Cloud 开关）变化时撤销 Cloud 选择：取消进行中的打开、丢弃保活的 Cloud 宿主和 Share 对话框，窗口回到保留的本地宿主、其文件夹或首页；等待中的 Header 切换意图保留。同一目标的重复打开合并，新的选择会取消被替换的准备（C-2.5、C-5.5、C-5.6）。证据：`signing_out_revokes_the_hosted_selection_and_returns_home`、`turning_cloud_off_cancels_an_opening_in_flight`、`the_same_cloud_target_joins_its_pending_opening`。
  - `ui::components::notice`（FloatingNotice / NoticeStack / NoticeAction）；Cloud 冲突改为编辑器内不可关闭的危险提示（“丢弃并重新加载”），不再是对话框；同一账号重新打开同一项目时重新绑定保留的宿主（Explorer、Working Copy、预览）到新租约，`Workspace::adopt` 重读后按存储观察对账，未保存输入下的远端新文本被搁置，失败的写入不重试；变更订阅断开静默重试，租约被服务端替换时在后台静默自动重开一次并保持已打开文档与首页状态，两分钟内再次丢失租约才显示工作区警告提示（Retry、关闭）并在重试时重新绑定同一宿主（S-11 部分、C-6.3、C-6.7）。证据：`a_new_lease_of_the_same_storage_rebinds_the_working_copy_and_keeps_saving`、`a_rebind_holds_newer_remote_text_back_under_unsaved_input`、`a_project_that_keeps_losing_its_lease_reopens_once_then_offers_retry`、`a_replaced_workspace_reopens_quietly_and_keeps_its_document`、`a_file_asked_for_while_reconnecting_opens_once_the_project_is_back`、`a_change_subscription_that_ends_says_nothing_and_subscribes_again`。
  - 映射审计新登记 6 个 Cloud 组共 38 个源文件（`src/features/cloud` pending 230 → 192）。
  - 本轮新界面（浮动提示）没有像素对比；合并行与 Open 下拉已随产品删除。

仍未完成（第四轮后）：Cloud 预览资源（Office/数据库临时文件、HTML data URL 投影）、Scope、MissingCloudProjectRecovery、发布流程与价值页、Cloud Agent、服务管理页、Billing；浮动提示的其余使用方（保存状态浮层、文件操作提示）；首页 Cloud 行与浮动提示的像素流程；HTML 可视化编辑、Context Map、App 预览；右侧栏、设置与账户付费的剩余项。

- [x] 第五轮（`a377a14b`..`cd428fc0`，10 个提交）：一套 Cloud 连接配置（`VITE_*` 名称、打包 `desktop-cloud.json`、回环白名单）与请求级账号核对（C-2.1、C-2.4）；打开失败恢复提示（详情、重试，C-5.5、C-5.7）；Cloud 预览资源（数据库私有副本拒绝 sidecar、HTML 按 64 个 / 4 MiB 预算，协议后台读取，C-6.5）；隐藏宿主释放订阅（C-6.7）；文件夹读取失败独占一行、Git 确认对话框、原生文本撤销预算（S-2、G-10）；ICU `select` 与系统区域日期（S-17）；Rail 重命名/取消关联（S-10）；首次发布（`cloud_publication`：journal v2、检查点、幂等键、URL 范围凭据助手、`--force-with-lease`、ls-remote 对账、清理，C-11）与关联目标消失时替换（C-4.5）；首次登录页（C-2.2）；PuppyOne 算力（余额、试用、充值、托管推理，P-1–P-3）；GitHub/GitLab 导入（S-8）。均未做像素对比。
- [x] 第六轮（`43f8a1f7`..`929d61b5`，7 个提交）：
  - 模型连接详情：服务模型目录（Ollama tags/ps/show、LM Studio `/api/v1/models`、OpenAI `/models`）与逐个模型的“验证 Agent 支持”（`puppyone_connection_check` 两步工具往返，60 秒超时）（S-21）。证据：`ollama_catalog_marks_loaded_models_and_their_context`、`a_model_passes_after_calling_the_check_tool_and_replying`。
  - HTML Edit 模式（V-HTML-3）：产品 `HtmlVisualSurface` 由 `tools/import-html-visual.mjs` 打包为 `assets/web/html-visual.{js,css}`（源码哈希回执 `html-visual.json`，`verify.py` 的 `html-visual` 项检查漂移），在 WebView 里运行，浮层也在页内；页内镜像是产品的 `CodeMirrorDocumentModel`，本地改动以 UTF-16 变更 + 代次发给原生代码编辑器，撤销/重做走原生历史并以外部更新整体重置；`puppyone-local:` 资源协议只服务资源；IPC 只接受入口页 frame；图片导入写入同目录（`platform::webview::import_image`）。gpui-base 补丁 `replay_undo`。真实 WKWebView 窗口验证了加载、桥接握手和双向消息（lab `editor-html-edit`）。证据：`html_edit_mode_applies_page_edits_to_the_source_and_its_history`、`utf16_changes_apply_to_the_mirror_or_are_refused`。
  - 代码查看器撤销历史按 `DOCUMENT_HISTORY_POLICY`（200 条 / 8 MiB，gpui-base 补丁 `set_history_retention`）（V-CODE-4）。
  - 改扩展名换查看器（E-2）、按资源范围排队的文件操作（E-3）、Finder → Pane / 终端、Explorer → 终端 / Agent 输入框（E-4 部分）、保存状态条与可重试的保存失败提示（E-6）。证据：`a_new_extension_moves_the_working_copy_to_its_viewer`、`file_operations_queue_by_resource_scope`、`finder_drops_open_only_one_file_of_this_workspace`、`a_failed_autosave_is_a_pane_status_with_retry_not_a_dialog`。
  - 本轮新界面都**没有**像素对比。

仍未完成（第六轮后，历史记录；服务页、Billing、Scope、Share 及 C-8–C-16 已于 2026-11-04 完成，见 §0.6）：Cloud Agent、服务管理页、Billing、Scope、历史图、Share 缩略图、真实后端验收；从应用拖到外部、WebView Pane 的 Finder 拖放；Context Map、App 预览；右侧栏（G-1–G-8、G-11–G-13）与设置（S-3–S-5、S-7、S-9、S-12–S-15、S-18–S-20、S-22）的剩余项；全部新界面的像素流程。

- [x] 第七轮（`3529435f`..`25b1b59f`，7 个提交）：
  - 字体：`typography::fonts`（`fontCatalog.ts` 的目录、角色回退、id 规范化；`locales.css` 的按语言字体栈）与 `ui::fonts`（按 Chromium 的方式解析字体栈）；界面与正文用系统字体（SF Pro）、代码用系统等宽字体（SF Mono）、终端 Terminal Mono（S-15）；原生应用不内嵌字体（2026-11-25）。存储格式 `puppyone.desktop.typography` 的解析归 PL-3。
  - 终端：xterm WebGL 单元格（W 前进宽度、Blink 取整字框 ×1.24、设备像素网格）、会话内边距与 FitAddon、6000 行、450/700、光标闪烁与失焦描边、`isCursorInitialized`、产品 xterm 自定义字形（`tools/import-xterm-glyphs.mjs` + verify 漂移检查）、链接、滚动条、系统行、顶部提示；工作台像素用例 `terminal`（产品 xterm + 离线 PTY 桥，`fixtures/terminal-session.ansi`）95.3%；标签按文件夹命名、溢出详情、32/8 上限；48 个终端源文件全部登记（G-9）。
  - 滚动条：`theme::product_scrollbar` + `ui::scrollbar`，gpui-base 补丁“悬停视口显示”（`PUPPYONE_PATCH.md`）（S-3）。
  - Git：仓库子目录作为项目时与 TS 一致地管理整个仓库，操作只作用于文件夹内（G-13 / D-5）。
  - 像素流程：`capture-workbench` / `compare` / `diff-hotspots` 先按 ICC 转 sRGB；Settings 15 页 96.3–99.7%（S-13）。
  - 项目入口：`ProjectEntryLauncherDialog`、`ProjectNavigationFailure`（S-7）。`RestoringWorkspaceScreen` 只在没有项目可恢复时出现；恢复上次项目改为在项目窗口里等待（W-4，2026-11-04）。
  - Electron 数据导入：首次启动读取 `desktop-workspace-state.json`、`desktop-locale-preference.json` 与 `localStorage`（rusty-leveldb，副本读取），按产品解析器映射为原生偏好；凭据不读（PL-3）。
  - Git 刷新调度：无轮询；工作区与元数据（`platform::git_watch`）失效防抖、聚焦超 5 秒刷新、上游静默 fetch（G-11）。
  - Agent 输入框：`@path` 提及为 Kit 原子内联标记，插在光标处，删除即移除引用，草稿恢复标记（G-5）。
- [x] 第八轮（S-22，本地 Agent 安装、激活与 Hooks）：
  - Hooks：`platform::agent_activity` 移植 `terminal-agent/activity` 与 `agent-activity`。只增删本产品拥有的条目（`~/.codex/hooks.json`、`~/.claude/settings.json`、`~/.cursor/hooks.json`）：文件未变才写回，保留用户键序，原子替换。桥接脚本放在数据目录，执行本程序的 `--agent-activity-hook`（不依赖 Node）；载荷投影与 shell 读意图在 hook 进程内完成；每用户 Unix socket（0600），会话令牌只保存 SHA-256；声明以两分钟租约计，限定在工作区内（解析符号链接）。Hook 启用后，终端注入活动环境变量，PTY 结束即关闭会话。
  - 文件活动提示：`features::agent_presence`（按窗口归属，完成后停留 4 秒），Explorer 行与编辑器窗格的提示（首字母、眼/手图标、+N、呼吸边框、完成后变暗、68px 行预留），受 `agentFileActivityIndicators` 偏好控制（从 Electron 导入）。像素用例 `agent-presence` 97.9%。
  - 设置 → Agents → Hooks：真实开关，每次只处理一项，加载/空/错误加重试；修改后同步提示偏好。复选框按 Chromium 绘制：14px `accent-color`，深色方案下勾为深灰（`native-check.svg`）。像素用例 `agent-hooks` 98.9%。
  - 安装指引：`platform::local_agent_setup` 的 8 条路由、伴随 App 扫描（只读 Info.plist）、建议逻辑；`SetupSection` 同时用于设置（建议开关、恢复、操作行、Set up Agents 目录）与工作台启动器（建议与进行中的激活）。
  - 激活：激活服务（按窗口的计划、最多 3 个并发、v2 日志、重启后标为 interrupted）。codex/cursor 安装器使用产品审核过的 recipe：HTTPS 主机白名单、不跟随重定向、512 MiB 上限、摘要校验；归档先整体校验再写入；`install.lock` 租约与 Electron 的 proper-lockfile 兼容（两个产品共用 `~/.puppyone/agent-runtimes`）；先写回执，再原子切换 `current`；用清理过的环境运行 `--version`。激活对话框（同意/引导、步骤圆圈、安装详情、各状态按钮）的像素用例 `agent-activation` 为 96.7% / 94.0%：浅色背景模糊（D-3）与 20.8px 行高取整。
  - Provider 活动提示（G-2）：会话快照中最多 32 条，脱敏规则移植自 `redactSecretText`，来源包括 Pi 扩展的 notify 和 Claude 的 auth_status。显示在输入框上方：醒目的逐行列出，其余收进 Notifications N。`chat-activities` 98.9%。
  - 工作台（G-4）：会话头布局动效 200ms；拖动预览放在指针左 18px、下 12px；从 History 打开的对话恢复失败时，标签退回启动页，并弹出“重试/关闭”提示。React 渲染错误边界登记为排除，并写明原因。
  - 引用附件（G-6）：工作区内是活引用，每次发送重新校验并读取；工作区外的文件复制成私有快照（SHA-256，归属单个对话，去重，30 分钟过期，移除或关闭对话即撤销，清理已退出进程的暂存目录）；上限 32 个，单个和总计各 25 MB。
  - 编辑器外框像素（E-5 部分）：新增 `md-menu`、`csv-menu`、`md-source`、`md-find` 四个用例；删掉了产品里没有的“拆分编辑器”菜单项。
  - Header 功能引导（S-5 部分）：移植 `useHeaderCoachmarks`。Agent 入口每次进入项目时引导；Changes 在第一次出现本地改动时引导，排在 Agent 之后。打开对应面板即算确认，确认结果持久保存，并从 Electron 的 `puppyone.desktop.headerCoachmarks.v1` 导入。缺 Esc 关闭和像素对比。
  - 子主题（S-14）：`platform::themes` 移植产品的主题服务（Themes 文件夹、单文件 / `theme.css` 目录 / `theme.json` 包、全部契约与编译检查）。用产品自己的服务跑 `fixtures/themes/folder` 生成 oracle，原生结果的主题和诊断与之完全一致。安装主题的 Application 目标叠在 Neutral 上投影为原生调色板；内置主题的投影与 `assets/themes.json` 逐字节相同。浅色和深色分别记住所选主题；缺失或不兼容时画 Neutral。外观页：已安装主题、缺失主题项、打开 Themes 文件夹、添加主题（生成 `custom-theme` 并选中）、内容字体覆盖提示、目录错误与加载问题。菜单栏 Theme 菜单（单选项、打开 Themes 文件夹）。只有 Application 目标原生绘制：Markdown/CSV 目标仍按 Neutral 显示（属于附录 B 的原生编辑器）；`@media`/`@supports` 只校验不求值。产品的“调色板”是界面风格（Windows XP）的属性，随界面风格放在 P3（D-6）；强制颜色模式只在 Windows 高对比度下出现，macOS 不适用。
（第一轮记录）仍未完成：HTML/Office/音视频/数据库/Context Map/App 预览查看器；代码编辑器装饰与冲突横幅；Cloud 全部界面；各处像素对比流程；右侧栏、设置与账户付费的剩余项。完整清单与状态见桌面迁移清单第 2 版。

### 0.6 2026-11-04 对齐批次（基准 qubits@671143f2a）

审计清单（`PuppyOne-Rust-对齐清单-2026-11-04.md`）逐项关闭；提交从 `6109dbda0` 到本节所在提交，每个提交在标题或正文里写着对应编号。

- [x] T 节：参照固定到 qubits@671143f2a（T-1）；工具链跟随产品搬家的源文件（T-2）；UI / Agent 迁移映射重建并与当前代码一致，审计通过（T-3、T-4）；Cloud 参考 fixture 重新固定（T-5）；文案目录从基线重新导入并删除已退役键（T-6）；全部像素参考图按新基线重拍（T-7，分数见下）。
- [x] 窗口（W 节）：所有入口在当前窗口进入（W-1）；Markdown / CSV / HTML 文件窗口（W-2）；选中项目立刻进入项目窗口等待（本地和 Cloud，Esc 取消，W-3），恢复上次项目同样等待（W-4）；去掉“一个项目一个窗口”（W-5）；后选的替换正在打开的（W-6）；模板副本在已有项目时开新窗口（W-7）；Finder / 命令行开文件夹总是新窗口（W-8）；窗口标题与 represented filename（W-9）；1180×760 居中（W-10）；最小宽度 720（W-11）；红绿灯 (12, 13)（W-12）；关掉最后一个窗口不退出、点 Dock 恢复（W-13）；保存失败时“仍然关闭”（W-14）。W-15：窗口的项目状态仍分散在 `Shell` 的字段里，用户可见的部分（W-3、W-6）已和产品一致。
- [x] 首页（H 节）：Grid 文件夹墙为默认、List 可切换并记忆（H-1）；单色填充的 `ProjectFolderGlyph` 与 `--po-project-folder-*`（H-2）；Cloud 标记与已关联角标（H-3）；本地文件夹和 Cloud 项目是两个条目（H-4）；工具栏与 New project 分裂按钮（H-5）；列宽 640 与内边距（H-6–H-9）；悬停区、⋯ 菜单、筛选排序、最终顺序与加载占位、目录缓存（H-10–H-13）；不限 20 个（H-14）；键盘导航与焦点归还（H-15）；拖出为路径（H-16，原生拖拽会话无法在测试里合成，未实机拖到其他应用验证）；空态布局、产品名、账号区（H-17–H-19）；模板链接卡片与 Getting started（H-20）；项目菜单图标与 Rail 行菜单（H-21、H-22）。
- [x] Cloud 界面（C 节）：Header 位置菜单（Put in the Cloud / History / Open in Cloud）取代本地/Cloud 切换（C-1、C-2、C-5）；Agents 标记、Agents 卡片、邀请与 Manage agents（C-3）；Share 改为按钮下的卡片、只分享给人、只有图标（C-4、C-6）；本地文件夹的 Cloud 提示（C-7）；Billing、实验开关、删除的开关（C-8–C-10）；首次发布确认（C-11）；打开失败提示与 Replace Cloud connection（C-12、C-13）；Cloud Explorer 没有 Share with…（C-14）；服务侧栏的 Share、MCP 标记与品牌标记（C-15）；账号页不再显示 Open it again（C-16）。C-17：产品在 v0.4.0 之后对其余服务页只删除了 Automation 区和对话框标题栏的位置控件，Rust 两样都没有；这些页没有产品像素参考（参考流水线只覆盖 Cloud History），Settings 的 Account / Plan 页按新基线比对 99.38–99.70%。
- [x] 协议（N 节）：Idempotency-Key、PUT / DELETE 项目、发布 remote 的信任边界、登录 handoff 被拒立即停止（N-1–N-5）；agentLinks 全组请求（N-6）；opening 阶段与错误码（N-7、N-8）；SSE、超时与写路径（N-9–N-11）；项目目录持久缓存（N-12）；托管算力、401 刷新重放、安全重放白名单、refresh 400、用户变化、登出顺序、凭据文件损坏、登录结果页、配置来源（N-14–N-22）。N-13：非 workbench 的 `/content/{id}/inline/sign`、`stat?path=` 只在预览请求不带 workbench 时使用，而产品渲染层每次都带（`src/features/cloud/files/cloudDataPort.ts:179-180`），当前界面触达不到，不移植。N-23 见 §10。
- [x] 其他（O 节）：Explorer 固定文件与树折叠（O-1）；工具活动 step lines（O-2，原生模型没有每步耗时）；HTML Interact 的 CSP（O-3）；Markdown 行内 HTML、图片（独占一行的图片和图片链接；文字旁的行内图片仍显示源码）、HTML 块及其中的 Markdown、Callout、脚注、Front matter、行内语法投影与数学（数学按 Unicode 文本显示，不是 KaTeX）（O-4–O-6；表格列宽本来就不计标签源码）；块拖拽实验：⌘⇧↑/↓ 与拖拽手柄（O-7，没有产品那份跟随指针的半透明副本和边缘自动滚动）；composer 控件尺寸与工具栏内边距（O-8）；Agent 品牌名整词识别（O-9）；对话框里失去焦点的控件把焦点还给对话框（O-10；背景由遮罩挡住指针、焦点陷阱挡住键盘；GPUI 的悬停是事件驱动的，对话框关掉后指针不动，首页的行不会亮）；Header 文件标签跟随实验（O-11）。O-12 见 §10。
- [x] D 节：本文件与 README 中过时的说法已改正（基准、合并行与 Open 下拉、多窗口、Header 切换、加载画面、最小宽度、首页、工具 rail、服务页、opening 状态机、Billing 注释、单窗口）。

像素分数（容差 8，参考图按 671143f2a 重拍，原生端离屏渲染）：

| 套件 | 范围 |
| --- | --- |
| workbench（16 例 × 深浅） | launcher 99.73 / 99.64、chat-empty 99.37 / 99.35、chat-picker 99.46 / 99.45、history 99.24–99.36、tabs-narrow 98.38 / 98.34、对话类 91.4–98.6（见 §3 表） |
| settings（17 例） | 94.01–99.82；agent-activation 浅色 94.01（背景模糊 D-3 与行高取整），其余 ≥ 96.67 |
| cloud（History 3 例） | 99.26–99.98 |
| shell（反馈、引导卡片、首页空态与开场 9 例） | 99.45–99.99 |
| editor（代码、JSON、Markdown 及其菜单 / 源码 / 查找、CSV、图片、二进制 11 例） | 99.30–99.99 |

### 0.7 2026-11-05 右侧栏与单文件窗口

- [x] 右侧栏把“开没开”和“显示什么”分开（`rightSidebarOpen` / `rightSidebarSurface`）：收起时内容不变，所以 Git 收起时不再闪成 Chat；显示什么（Chat / Changes / History）存为 `puppyone.desktop.rightSidebarSurface`，从 Electron 导入，启动时恢复到收起的侧栏上，History 跨项目保留；Header 的 Git 入口回到 Changes 列表，从边缘拉出时打开上次的面板。
- [x] 单文件窗口按 `FileModeApp` 逐项对齐：
  - 状态：找到文件前是 `PageLoading`，标题栏还没有名字；文件不在了是 `FileUnavailable`，超过 1 MB 时多一行限制说明；这两种情况都不读文件。
  - 不是 UTF-8 的文本：先按 GB18030 解码，解不了就用替换字符显示（`decodeTextFile`）；只读，上方显示编码提示，永远不写回；视图切换照常可用。
  - Save 提示：有未保存的编辑时显示 Save changes，保存中和保存后显示 Saving… / Saved，图标、脉冲和淡入用 `EditorSaveButton` 原样。
  - 关闭：有未保存的编辑时弹原生警告（Save 是默认，Cancel 对应 Esc），同一时间只问一次。
  - 外部改动：不监听文件；窗口回到前台时重读一次，有草稿时按监听的规则保留草稿。
  - 孤立文件：链接到其他文件不打开，没有引用上下文、拖入或 presence 标记；Settings、Help、Close File 在单文件窗口里不起作用；最小尺寸是窗口自己的 720 × 520。
  - 标题栏菜单：用产品的菜单行（视图项带自己的图标，末尾一个淡色勾；开关项的勾在图标位），按钮在打开状态下保持标题的颜色。
  - 启动：命令行最后一个文件或文件夹参数生效，非路径参数忽略，不再报用法错误；Finder 在启动时要打开的东西替代默认窗口；单实例锁，后启动的进程把参数交给已运行的进程（`handleSecondInstanceLaunch`）。
- [x] 顺带发现并修正的编辑器问题：Markdown 的强调、粗体、删除线、行内代码使用各自的颜色，行内代码用主题的内边距（Kit 原来固定 4px），链接不再有下划线；CSV 表格查看器没有源码切换（产品的 `providerPolicy.sourceToggle` 为 false），左下角的切换和快捷键在所有窗口都去掉了。
- [x] Check for Updates 按产品菜单动作：这个构建没有更新服务，所以弹原生的 Updates Unavailable。（已过时：DS-5 起由本应用的更新服务检查、下载并安装。）
- 像素（新套件 `tools/file-scenarios.json`，参考为真实 `FileModeApp`）：md 99.42、视图菜单 99.36、已编辑 99.33、旧编码 99.52、csv 99.99、csv 菜单 99.87、加载 99.97、打不开 99.95、超大 99.95；剩下的差异是文字抗锯齿。editor 套件 md 从 99.37 升到 99.53，csv 99.99。
- 未改：菜单栏本身和产品不完全一样（多 Open Folder / Reload / Close File，Help 菜单是反馈而不是系统帮助菜单，没有 Edit / View 角色菜单的全部项目）；这影响所有窗口，留作下一批。（菜单已在 §0.8 改正；View 的缩放项仍未做，WN-1。）

### 0.8 2026-11-05 Shell 拆分与菜单栏

- [x] `Shell` 从 62 个字段降到 30 个，状态按产品的 store / hook 分组，每组一个模块：
  - `right_sidebar::RightSidebar`：右侧栏显示什么（Agent / Git / 托管项目的 History）、三个常驻视图、Header 入口的判断、存取 `rightSidebarSurface`、History 的作用域守卫（`useGitPresentation`、`handleToggleAgentWorkbench`、`useCloudWorkspaceSidebar`）。开没开、多宽仍归 `panes`（`rightSidebarOpen` / 宽度），每个入口只回答“该不该开”。
  - `window_project::WindowProject`：窗口显示的项目及来历（名称、托管项目与账号、启动恢复、先打开的文档、进入次数、工作区提示，`WindowWorkspaceState` / `useWorkspaceSession`）。
  - `window_cloud::WindowCloud`：目录、关联与首次发布、托管项目里的 Agents、Share 卡片、收起的提示。
  - `editor_area::EditorArea`：编辑器宿主、拖放预览、分屏缩放、标签焦点、保存提示；文档本身仍是工作台运行时（`Shell::files`）。
  - `home::Homepage`：首页是否显示、列出的最近项目和滚动位置并入首页自己的状态。
- 没拆：单文件窗口仍和项目窗口共用 `Shell` 这个根视图。产品的 `FileModeApp` 是单独的根组件，但这里文档管线（运行时、编辑器宿主、receive / sync 循环、关闭协议）都在 `Shell` 上，单独成根要先把这条管线做成独立 entity，留作下一步。
- [x] 菜单栏和快捷键按产品：
  - 菜单是 `createApplicationMenuTemplate`：应用、File（New Window / Manage Executions / Close Window）、Edit、View、Theme、Window、Help。产品自己的命令走本地化，Electron 角色项保留 Electron 的英文标签。About 改为系统的 About 面板。View 只保留 Toggle Full Screen，重新加载、开发者工具、页面缩放只对网页有意义。
  - `⌘W` 先关当前编辑器，没有编辑器时关窗口（对话框不拦）；单文件窗口里 `⌘W` 和关窗口一样，有未保存的编辑时先询问。`⌃Tab` / `⌃⇧Tab` 在标签间切换。`⌘/` 和 `⇧⌘M` 切换 Markdown 实时预览与源码。
  - 去掉产品没有的：`⌘B` / `⌘J` / `⌘O`、File → Open Folder / Reload from Disk / Close File、Format 菜单、View → Toggle Markdown Source、Help → Feedback、窗口内的 About 对话框。
- [x] 快捷键参考与编辑快捷键（herbself `f320719fc`、`keyboardShortcuts.ts`）：
  - Settings › App › Keyboard shortcuts：按区域分组、可搜索，按键是本平台的（macOS 用 `⌘⌥⇧`，其他平台 `Ctrl` / `Alt` / `Shift`），直接读运行中的 GPUI keymap（启动时 `bind_all_keys` 一次注册全部，含编辑器扩展的 keymap）。每个绑定的 action 要么有一行说明，要么列在 `UNLISTED`，`keyboard_shortcuts` 的组件测试在新绑定两者都不是时失败。没有产品的平台切换（只显示本机的按键）。
  - 文档编辑器（CodeMirror `defaultKeymap`）：`⌥↑/↓` 移动行、`⌥⇧↑/↓` 复制行、`⇧⌘K` 删除行、`⌘Enter` 插入空行、`⌘]` / `⌘[` 缩进、`⇧⌘\` 跳到配对括号、选中整行（macOS `⌃L`，其他平台 `Alt+L`）；Windows / Linux 上 `Ctrl+Y` 也是重做。代码文件：折叠 / 展开（macOS `⌥⌘[` / `⌥⌘]`，其他平台 `Ctrl+Shift+[` / `]`）、全部折叠 / 展开（`⌃⌥[` / `⌃⌥]`）、`⌘/` 行注释（没有注释语法的语言留给窗口，Markdown 照旧切换源码）、`⌥⇧A` 块注释。
  - CSV：`⌘Enter` 打开单元格里的链接；点链接用平台的主修饰键（Windows / Linux 是 Ctrl）。
  - 未做：多光标（`⌘⌥↑/↓`）、`⌘I` 选中语法结构、选区撤销（`⌘U`）、`Ctrl+M` Tab 焦点、`⌘⌥\` 重新缩进；View 菜单缩放（WN-1）仍未做。
- [x] `a_project_that_cannot_open_reports_why_and_retries` 不再在负载下偶发失败（重试后的状态读取和再次失败存在竞争）。

### 0.9 2026-11-08 组件拆分与层级结构（`04deab1b2`..）

按桌面 TODO《组件拆分与架构》逐组完成；结构见 README「结构」一节与 puppy-issues `rust-native-frontend/architecture.md`。

- [x] Shell 拆成 entity（S-1..S-9）：`DialogLayer`、`Homepage` / `ProjectActions`、`WindowCloud`、`HeaderCoachmarks`、`EditorArea` / `DocumentSession`、`FileWindow`、`ProjectLifecycle`、`RightSidebar`、`WindowChrome`、`WindowPreferences`；`Shell::render` 只读（不调用 `sync_*` / `guard_*`），`Workbench::render` 不再 persist；`app/mod.rs` ≤ 800 行；测试按 owner 拆到 `app/tests/`。
- [x] Agent 的进程内调用有类型（AG-0..AG-8）：`AgentRequest` / `AgentResponse` / `AgentEvent` 经 `AgentHostHandle`，`agent/ipc` 删除，授权在 `application/agent_requests.rs`；窗口侧显示为 `AgentProjection`；`contract::js` 只在 `agent/` 内；`event_loop` 换成 tokio 任务与带原因的 `CancellationToken`（`agent::tasks`）；`node_path` 换成 `platform::paths`；工作台标签只认 `WorkbenchItem`（Agent 对话、Terminal 各自实现）；provider 名只出现在 runtime / adapter / 组合根；Agent 内的 `dead_code` 豁免与死代码清除。
- [x] 目录归拢（D-1..D-7）：`cloud/`（客户端）与 `features/cloud/`（窗口功能）；`features/terminal/`；`agent/model_connections`；每个功能 `mod.rs` 作门面、跨功能深层 import 清零；`features/local_agents/`；`app/sidebar/`；`shell/` → `app/`，截图场景与基准在 `app/dev/`。
- [x] 倒挂与清理（C-1..C-5）：platform 不依赖 agent、model 不依赖 settings；全仓库 `#[allow(dead_code)]` / `expect(dead_code)` 清零（删除，或按 `cfg(test)` / `dev-capture` / `test-support` 编译；只有 `web_host.rs` 在没有 WebView 的平台上保留按平台的豁免）；Cloud 账号的全局访问收敛到一个模块；大文件按职责拆分。
- [x] 侧栏遗留（L-1..L-3）：边缘聚焦 2px focus outline；收起的右侧边缘接受按键；`tools/frame-pacing.py` 在真实前台窗口（`PUPPYONE_CAPTURE_LIVE`）上测帧节奏。
- [x] Cargo workspace（K-1..K-4）：`po-contracts` ← `po-platform` ← `po-workspace` ← `po-agent`；`po-ui`；`po-editor`；根包 `po-app`（二进制仍为 `puppy-one-rust`）。改一个功能文件后的增量构建 debug 35.5s → 13.2s、测试 70.8s → 19.1s、release 440s → 152s。
- [x] 守护（G-1..G-3）：`tools/check-ui-boundaries.py` 检查 render 纯度、跨功能深层 import、provider 名、窗口与视图中的无类型 JSON、`impl Shell` 的位置与行数、每个源模块只属于一个 crate，并作为 `cargo test` 的一项（`the_architecture_boundaries_hold`）。
- 保留与偏差：Main 侧（`AgentService` 与 domain reducer）仍以产品的 JSON 记录运行，逐字节对照 `electron/main/agent/`；Cloud Agent 的 API 客户端保留 JSON；`dev-capture` 截图驱动是 `impl Shell` 的唯一例外；`src/bench.rs` 是编辑器与窗口两组基准共用的测试辅助，两边的测试各编译一次。

## 1. 基础设施

- [x] S1 样式 token：`theme.rs` 从 5 个内置主题包（`assets/themes.json`，`tools/import-themes.mjs`）+ `tokens.css` 语义层公式构建；控件几何、UI 字号角色随三档尺度变化。证据：`semantic_tokens_follow_the_web_formulas`、`medium_literals_follow_the_product_role_table`
- [x] S2 样式原语：组件库 `src/ui/components/`（SidebarRow/SidebarGroup、Settings 行/开关/分段/下拉/按钮、IconButton + tooltip、Menu/PopoverMenu、Dialog）与 `src/ui/loading/`（rounded / dither mark、placeholder）
- [x] S3 本地化：加入 `source-control` 命名空间；ICU 子集覆盖目录实际用到的 `{arg}`、`number`、`plural`（含 `=N`、`#`），`select` 后来在 S-17 补上；全局当前语言 + `localization::spawn` 让工作线程继承语言。证据：`icu_subset_matches_product_catalog_usage`、`workers_inherit_the_spawning_locale`
- [x] S4 图标：七种产品语义从真实 `PRODUCT_ICONS` 注册表导入；`Icon::product(ProductIcon)` 是视图入口，兼容名称仅在素材层归并；通用 Lucide 保留。证据：`product_registry_is_exhaustive_and_preserves_geometry`、`referenced_icons_exist` 与 UI 边界审计
- [x] S5 文件类型图标：按当前 TS 注册表仅保留 `default`，完整覆盖格式层的 22 种语义类型；导入参数化 glyph、尺寸/线宽策略及颜色绑定，不再固定 18px / 默认主题颜色。852 个 TS 分类与 308 个尺寸/线宽 oracle；继承行文字颜色、当前主题、DPR 均进入渲染/缓存。证据：`classification_and_display_follow_the_product_registry`、`every_kind_has_late_bound_ink_and_valid_geometry_at_each_size`、`every_theme_binding_uses_the_active_palette_and_inherited_ink`。大型文件卡片预览与严格像素一致仍未验收
- [x] S6 映射清单 `tools/ui-migration-map.json` + `tools/audit-ui-migration.py`（29 组；ported 必须引用存在的测试或产物；接入 `tools/verify.py`）
- [x] S7 边界守护：`check-ui-boundaries.py` 拒绝 `theme.rs` 以外的颜色字面量；终端 ANSI/256 色改由 `Theme::ansi_index` 提供

## 2. P0 — 行为错误 / Bug

- [x] P0-1 Settings「Git Ignore」页改回 Web 语义：显示隐藏文件开关 + 排除规则（应用/重置），偏好持久化并作用于文件树。证据：`visibility_display_names_and_selection_follow_the_product`、截图
- [x] P0-2 恢复会话 Tab 的 `history` 图标已导入。证据：`referenced_icons_exist`
- [x] P0-3 Header 右侧入口：Agent 气泡图标 + 显示/隐藏提示；Changes 用 ⚠/↓/↑/✱ 图标 + 计数（无改动时与 Web 一样显示 ✱ 0）
- [x] P0-4 内置 Agent 改名 "Built-in Agent" 并排在最后；"Hermes Agent"；WorkBuddy 区分 China / International
- [x] P0-5 Local Agents 设置：只列已检测到的 Agent + 显示开关（持久化）+ 扫描/空/错误状态 + 对话历史发现开关；Launcher 遵守隐藏
- [x] P0-6 Model Connections 页去掉重复标题
- [x] P0-7 Header Home 按钮进入首页；Explorer 收起时显示展开按钮。证据：`project_menu_home_shows_the_homepage_and_hides_the_editor`

## 3. P1 — 主要功能差距

### 本地化
- [x] P1-1 Agent、Workbench、Changes、Terminal、Model Connections、Local Agents、Shell 空态/弹窗、Create 对话框、Feedback、菜单栏、文件操作/编辑器/Git/模型配置报错全部走本地化（产品目录优先，原生独有文案在 `assets/native-locales.json`，8 种语言齐全，测试校验）。zh-Hans 截图核对

### 左侧栏（`ExplorerTree.tsx` / `DataWorkspace.tsx` / `nodeActions.tsx`）
- [x] P1-2 文件类型图标（跟随文件图标主题设置）+ 扩展名区分
- [x] P1-3 ~~行内 Git 状态字母~~：桌面产品的 Explorer 行不显示 Git 字母/颜色（实测 qubits），已移除；Git 状态只在 Header 与 Changes 中呈现
- [x] P1-4 悬停行操作与右键菜单：在此新建、复制路径、复制相对路径、在 Finder 中显示、用默认应用打开、创建副本、复制/剪切/粘贴、重命名、删除（确认）。证据：`rename_move_copy_import_and_delete_stay_inside_the_grant`
- [x] P1-5 键盘：↑↓←→ Home End Enter；多选（⌘ 加选、⇧ 范围）
- [x] P1-6 拖拽：树内移动到文件夹；从系统拖入文件导入
- [~] P1-7 "New" 是列表末尾的一行；加载/空状态行已做。文件夹读取失败时，错误和"重试"显示在该文件夹行尾（Web 是文件夹下方单独一行）。证据：`failed_folder_read_stays_on_its_row_until_a_retry_succeeds`
- [~] P1-8 最新 macOS 产品不显示底部栏：原生高度归零、Explorer 延伸到底部、去掉 footer 渐隐；Settings 留在应用菜单 / `⌘,`。证据：`macos_has_no_sidebar_footer_and_settings_stays_in_the_app_menu`。非 macOS 保留 Settings + Help（产品 `useWorkspaceSurfaceContent` 把 `git` 从底部导航过滤掉，Changes 在 Header）；无分割线，树在仍有下方行时以 18px 渐隐过渡到底部栏（`useScrollEdgeState`）；高度 = control + 16 随文字尺度变化，按钮 control−4、图标 14px / 描边 1.65、utility 色（`mix(muted 80%, sidebar)`），Help 用产品自有 `FeedbackHelpIcon`。证据：`sidebar_footer_follows_the_navigation_height_formula`、`sidebar_tree_fade_follows_use_scroll_edge_state`、`sidebar_tree_fades_into_the_footer_only_while_rows_remain_below`。已知差异：忙碌时右侧的共享 LoadingMark 是原生临时进度提示（产品用 `FloatingNoticeStack`，尚未移植）；Project Rail 打开时产品隐藏底部栏、把工具按钮移入 Rail，原生未移植
- [~] P1-9 最近项目持久化；项目菜单（项目列表、打开文件夹、首页、移除）；Project Rail 列出项目。Rail 上的重命名/取消关联已做（S-10）；最近项目不再限 20 个（H-14）。证据：`the_rail_offers_rename_and_unlink_for_a_remembered_project`
- [x] P1-10 首页（`MinimalOnboarding` / `OnboardingHomeLayout` / `OnboardingProjectEntryDialog`，`src/app/home/`）。以下是 v0.4.0 设计下的记录；671143f2a 的首页（Grid 文件夹墙 / List、New project 分裂按钮、筛选排序、行操作、模板链接、拖出路径）见 §0.6 H 节，像素分数见那里：
  - 品牌标记 28px + 标题（`text-muted`，−0.035em 字距由 `ui::tracked_text` 逐字形绘制）；深色下标记按产品 `grayscale(1) brightness(0.7)` 预烘焙（`brand/puppy-dark-onboarding.svg`）。有项目时标题为「Which project…」，无项目时为「Start with your files…」且 New empty project 为主按钮
  - 最近项目按最后修改时间排序（`readWorkspaceModifiedAt`：Git 提交时间 + 改动文件时间，非仓库扫描文件，超过 1024 项视为未知，后台线程读取，`src/platform/project_activity.rs`），每行显示上级目录（`~` 缩写）、相对时间（`Intl.RelativeTimeFormat` 规则，8 种语言）与悬停时的取消关联按钮（确认后移出列表）。行用 `MenuRow` + `MenuVariant::Homepage`
  - New empty project 打开创建对话框：默认名「My project XXXX」、默认位置 `~/Documents/PuppyOne`、名称规则同 `requireProjectName`、可改位置、创建空文件夹后打开；Open a folder；Header 右侧 Sign in（打开 Settings → Account）
  - 实测（v0.4.0 参考，1280×800，区域一致率，容差 8）：有项目深色 97.6% / 浅色 97.5%、空状态 99.2%、创建对话框 97.9%。671143f2a 参考下空状态 99.58% / 99.57%（§0.6）
  - 已知差异：Import（Git 克隆 / 云端来源）与模板链接以禁用态显示（悬停提示「not available」）
  - 空态开场（`OnboardingEmptyStateIntro`）与遥测说明（`OnboardingTelemetryDisclosure`）见 P1-18
  - 证据：`project_names_and_folders_display_like_the_product`、`modification_times_round_down_to_minutes_hours_and_days`、`project_names_follow_the_product_rules`、`a_new_project_starts_with_its_guide`、`a_repository_counts_its_commit_and_its_changes`、`relative_past_follows_intl_relative_time_format`；截图场景步骤 `home` / `remember:` / `forget:` / `create-project:`

### Settings
- [x] P1-11 Appearance：System/Light/Dark（带预览、跟随系统）、主题包、文件图标主题与显示开关、加载样式、Header 元素、指针样式；已移除 TS 退役的 Git 侧栏布局入口；主题包目录/添加、调色板、界面风格禁用展示
- [x] P1-12 Experimental：与 Web 同样的分组和全部行；有原生消费者的接通，其余禁用
- [x] P1-13 Project Info：名称、路径、模式、受保护状态、从最近项目移除
- [x] P1-14 Git：分支、分支数、上游、同步状态、HEAD、远程（复制 URL）、刷新。证据：`remote_labels_and_masking`、截图
- [x] P1-15 General：版本号行；更新行带图标
- [x] P1-16 Other App Imports 页（受 Experimental 开关控制）。证据：`project_and_import_pages_follow_visibility`
- [~] P1-17 Model Connections：列表 → 配置 → 详情的流程与文案已做；本地服务发现、服务模型目录与逐模型的工具支持验证（S-21）；新增 / 编辑用产品的 `ModelConnectionSetup` 表单与服务形态的存储（ST-1）。缺：托管连接（`modelConnections.managed`）
- [x] P1-19 Header 功能引导（`9c0e9267`、`e0d9c03d`，S-5）：`useHeaderCoachmarks` 的触发、确认、排队和持久化；Esc 在 Shell 层拦截，焦点在哪都能关，且不阻止按键继续传；对话框打开时浮层隐藏。像素 `coachmark-agent` / `-changes` 99.89%。证据：`escape_acknowledges_the_header_introduction_wherever_focus_is`、`the_agent_is_introduced_once_and_changes_wait_their_turn`
- [x] P1-18 隐私、反馈与首页开场（`47154780`，S-20 / S-9）
  - 遥测（`electron/main/telemetry`、`shared/desktop-telemetry-*`）：只有打包的 Stable 构建在看过一次性说明后发送两种有界匿名事件（首次运行、每日活跃）；开发、未打包和非 Stable 构建保持 Basic 默认值、从不发送。偏好/身份/生命周期/队列四个原子 JSON 存储，HMAC 按月轮换 ID，只保留 7 个日历日、不存时刻，留存 ID 限 100 天。关闭即清空队列和本地身份。固定的 HTTPS 上报地址，可重试失败退避、被拒批次丢弃、不记录载荷。Electron 的选择导入一次；窗口获得焦点记前台活动。Privacy 开关接真实状态（加载、写入、失败文案）
  - Help → Feedback（`DesktopHelpLauncher`）：留言（2000 个 UTF-16 码元）和邮箱必填；截图可选文件、拖放或粘贴图片（嗅探类型、源文件上限 20 MiB、大图重新编码）；发送中/已发送/失败，失败后编辑即重新可发；提交到产品同一个表单地址，不带工作区和账号数据。和产品一样只有关闭按钮能关（背景、Esc、⌘W、再点 Help 都不关）
  - 首页：1100ms 的开场遮罩（标题栏在遮罩之上；减少动态效果时跳过；开发构建 Alt+Shift+L 重放），结束后在右下角（24/16px）显示遥测说明，显示即记为已读
  - 像素（`--suite shell`，真实 `DesktopHelpLauncher` / `MinimalOnboarding`）：反馈 99.45–99.79%，首页 99.73–99.99%
  - 证据：`feedback_leaves_only_by_its_close_button_and_forgets_the_draft`、`an_empty_homepage_plays_its_intro_then_shows_the_analytics_disclosure`、`send_needs_a_message_and_an_email_and_a_failure_rearms_on_edit`、`a_pasted_image_becomes_the_screenshot_and_text_still_pastes`、`platform::telemetry::service` 24 项
  - 滚动条修复（`ef10eefe`）：Kit 滚动条按父元素 100% 绝对布局，GPUI 滚动容器把绝对定位子元素也算进内容，带内边距的容器即使放得下也能多滚一段内边距，Settings 因此每页都留了 12px 滚动条槽。改成零尺寸盒子后 Settings 34 个用例中 22 个提升（Appearance 96.3→97.2%，Typography 98.2→98.6%），其余四个套件不变。证据：`a_padded_owner_scrolls_only_as_far_as_its_content`

### 右侧 Agent / 工作台
- [x] P1-18 Agent 头部：Web 产品里 `AgentSurfaceHeader` 只在视觉冒烟 harness 中使用，实际由工作台 Tab 承担：品牌图标 + 标题，运行中叠加脉动圆点（`AuxiliaryWorkbenchStatus`）；会话菜单（新会话、History、压缩上下文、关闭连接 + Fork/Rename/Copy）在 Tab 右键菜单；诊断信息与产品的 `AgentPanelStatus` 一样，放在失败状态卡片里可展开（截图 `PUPPYONE_CAPTURE_SURFACE=agent-failed`）
- [x] P1-19 Launcher：已安装组 + 内置组（Built-in Agent、Terminal）；重新扫描、History 按钮、错误/可用性状态；历史浏览器独立
- [x] P1-20 模型配置入口跳转 Settings → Model Connections

### 右侧栏像素级对齐（参考流水线：`tools/reference-workbench.mjs` 渲染真实 TS 组件，`tools/capture-workbench.py` 对比原生 lab）

场景与当前一致率（容差 8，含 Chromium/CoreText 抗锯齿差；2026-11-04 起参考图按 qubits@671143f2a 重拍）：

| 场景 | 深色 | 浅色 | 覆盖内容 |
| --- | --- | --- | --- |
| launcher | 99.73% | 99.64% | 居中行、Tab 栏底色、扫描/History 按钮 |
| chat-empty | 99.37% | 99.35% | 空态品牌标记、输入框、选择器 |
| chat-activities | 98.60% | 98.58% | Provider 活动 |
| chat-references | 98.96% | 98.96% | 40px 图片卡、`@path` 提及 chip |
| chat-picker | 99.46% | 99.45% | 选择器弹层（搜索、选中对勾） |
| close-dialog | 99.10% | 97.81% | 关闭确认对话框（浅色差异主要是遮罩 `blur(2px)`） |
| history-permission / history-list | 99.24% / 99.36% | 99.24% / 99.34% | 跨运行时历史浏览器 |
| tabs-narrow | 98.38% | 98.34% | 窄宽度 Tab 布局 |
| agent-presence | 97.92% | 97.93% | 文件上的 Agent 标记 |
| terminal | 95.31% | 95.26% | xterm 字形抗锯齿 |
| chat-transcript / tool-expanded / running / approval / question | 91.5–94.9% | 91.4–94.8% | 对话记录、工具 step lines（O-2，无耗时）、审批/提问 dock；对话中间若干行距比产品多 2–3px，把上方内容推高约 5px |

已完成：
- [x] Tab 栏：产品几何（`header_layout`）、拖拽插入槽（虚线 accent / 拒绝时 danger）、源 Tab 0.56 透明度、拖拽 pill
- [x] 分屏：内容区半区预览（拒绝时 135° 斜纹）、按条目最小尺寸校验（chat 280×260、终端 188×196）、1px 分隔线 + 8px 命中区、拖拽钳制、Alt+Shift+方向键移动到边缘
- [x] 关闭确认：窗口级 380px `DesktopDialog`（chat/终端各自文案、Esc/背景点击关闭、初始焦点在取消）
- [x] 终端 Tab：Agent CLI 活动网格（`TerminalActivityController`：700ms 输出静默、250ms resize 屏蔽、braille/Cursor 标题协议）
- [x] 启动器：跨运行时 History 浏览器（权限门、合并排序、搜索、刷新、加载更多、已打开排除、来源提示）；容量不足时保留启动器并显示 `launchError`
- [x] 输入框：图片附件架、`@path` 原子提及（空输入 Backspace 删除）、选择器弹层（>6 项搜索、无匹配、N/M 页脚、键盘导航）
- [x] 对话记录：显示窗口截断提示（`AgentHistoryNotice`）、"Starting turn" 状态、空态 logo 悬停变色/按压 91%

## 4. P2 — 视觉与细节

- [x] P2-1 Settings 视觉：侧栏通栏分隔线、组间距、行高、标签色 `text-subtle`、开关/分段/下拉样式（截图核对，无像素比对门禁）
- [x] P2-2 Tab 栏：去掉 `⇵ ◫` 按钮（分屏走拖拽），`× … +` 改为图标，对话 Tab 显示 Agent 品牌图标（Codex 用单色 ChatGPT 标记，与 `AgentMonochromeBrandImage` 一致）
- [x] P2-3 空态：单色品牌标记（点击旋转）+ 本地化提示
- [x] P2-4 对话记录：用户消息气泡、助手消息无角色行、工具活动按产品改为 step lines（读三个以上文件折成 Explored，O-2）、回合耗时摘要、工作中指示、跳到最新
- [x] P2-5 输入框：选择器单行不换行、附件菜单（文件 + 项目引用）、发送按钮忙碌态
- [x] P2-6 Header 中项目按钮、右侧按钮几何与 Web 对齐
- [x] P2-7 弹层与侧栏页面对齐（以完整 TS 应用实测为参照，目标约 95% 而非逐像素）：
  - 菜单组件 `ui/components/menu.rs` 按 `DesktopMenuSurface` 变体（UI / left-sidebar 字体、popover / compact / 项目菜单阴影、3px 项目菜单内边距、侧栏 launcher 行几何且隐藏分隔线）；定位、视口夹取、外部点击与 Esc 关闭交给 GPUI Kit 的 `Popover` / `Positioner`（`ui/components/popover.rs`），不再手写坐标。证据：`explorer_row_menus_light_their_trigger_and_dismiss`、`project_popup_toggle_outside_and_escape_restore_focus`、`the_place_menu_states_the_place_and_escape_closes_it`
  - Explorer：行 ⋮ / + 以按钮矩形为锚（下 4px / 6px），右键以指针为锚，"New" 菜单与行同宽右对齐；菜单打开时行保持 open 态（底色、按钮高亮、操作可见）；条目顺序同 `DesktopNodeActionMenu`（含 Change file type，粘贴项禁用而非隐藏）；Custom files 为悬停子菜单；行几何改用桌面 token（content-left 6、gap 4、400 字重、19 行高、`TreeDisclosureMarker`、选中渐变）
  - Header：项目菜单挂在按钮下 2px、240 宽、`.desktop-project-menu` 外观；位置切换按钮已随产品删除，改为项目菜单里的位置菜单（C-1/C-2）；Changes 与 Agent 之间 1×18 分隔线
  - 布局：移植 `resolveDesktopPaneLayout`（Explorer 默认 320 / 220–520，右侧栏默认 560 / ≥320，主区 ≥320，主区先让、右侧栏次之）；右侧栏内容不再被 8px sash 内缩
  - 窗口下限（`window-layout:set-minimum-width`）：原生窗口最小宽度 = 打开的各栏最小宽度之和（+ Project Rail），且不低于 720 × 520（W-11）；窗口已经更窄时（如在小窗口里打开右侧栏）自动加宽，不再把右侧栏挤出窗口右缘。全屏无法加宽时布局保持最小宽度。证据：`opening_a_pane_in_a_narrow_window_widens_it_to_the_pane_minima`、`the_window_minimum_follows_the_open_panes`
  - 工作台没有任何标签时，启动器铺满右侧栏、不显示标签栏（`AuxiliaryWorkbenchPanel` 的空态）；1280×800 fixture 右侧栏区域 99.7%
  - Changes：`GitChangesSidebar` 结构（安静标题 + History、可折叠 Staged/Unstaged/Merge/Committed 面板、行内 Commit / Stage and Commit、悬停行操作、12px 分隔、Pull 提示），提交使用产品默认消息（`buildDefaultCommitMessage`），去掉底部提交输入框与 Fetch/Refresh。证据：`empty_commits_take_the_product_default_message`
  - 实测（1280×800 深色，同一 fixture 仓库，区域一致率，容差 8）：节点菜单 98.2%、行 + 菜单 98.3%、New 菜单 98.3%、右键菜单 98.8%、项目菜单 98.1%、Changes 99.6%、Agent 右侧栏 97.7%
  - 复现：`dev-capture` 构建以 `PUPPYONE_SCREENSHOT=out.png PUPPYONE_CAPTURE_SCENARIO="select:src;node-menu:docs" ./target/debug/puppy-one-rust --workspace <repo>` 截图（步骤见 `src/app/dev/capture_scenario.rs`；窗口在后台、不抢焦点）
- [x] P2-9 Git 右侧栏（`GitChangesSidebar` / `WorkingFileDetail` / `GitFileDiffSurface` / `GitHistoryTimeline` / `GitCommitDetail`，`src/features/source_control/`）：
  - 点开改动在侧栏内打开文件 diff：顶部返回 + Open file / Stage（Unstage）/ Discard（`ButtonVariant::GitAction`），已删除文件不能打开；未跟踪文件也可丢弃（删除文件，同 `discardWorkspaceGitPaths`）
  - Diff Registry（`diff/mod.rs`）：按格式选择渲染器，顺序同产品（docx 修订视图见 GT-5，`diff/docx_redline.rs`）。统一文本 diff：行号 / `+-` / 等宽、增删底色、hunk 分隔、长行换行、截断提示；二进制摘要：格式名、前后大小、打开当前文件。卡片头：文件名（重命名 `old → new`）、状态徽标、`+n −m`。变高虚拟列表渲染
  - 结构化 diff（`platform/git_diff.rs`）移植 `parseGitPatch`（每文件 900 行 / 总 4000 行上限）、未跟踪文件全部视为新增、二进制前后大小；Changes 列表的重命名显示 `old -> new`，状态字母按产品行高度量对齐基线
  - History（`history.rs`、`platform/git_history.rs`）：按本地日期分组（今天 / 昨天 / 月日，8 种语言），可折叠；每条提交显示增删总数与最多 4 个文件预览（新增 `+`、删除 `−`、`+N files`）。提交详情：标题 + HEAD、可复制 ID、`N files changed +a -d`，下方为该提交的文件 diff（History 用页面密度：13px、42px 行号列）
  - 实测（1280×800 深色，`/tmp` 专用 Git fixture，右侧栏区域，容差 8）：Changes 列表 99.4%、代码 diff 96.0%（浅色 95.8%；剩余为 Chromium / CoreText 字形抗锯齿）、二进制 99.3%、新文件 99.5%、删除 99.5%、重命名 99.6%、History 99.4%、提交详情 99.4%
  - 已知差异：Discard 与 Abort 前用系统确认框（产品为 `window.confirm`），Pull / Push 与产品一样不确认；Git 失败是产品的错误对话框（GT-3）；没有远程时显示备份到 Cloud 卡片（GT-4）。分区之间的拖动 / 键盘调整大小未移植；待拉取改动审阅（`IncomingChangesRegion`）只在 Reach 实验下出现，不在范围
  - 证据：`patches_parse_like_parse_git_patch`、`long_patches_are_capped_per_file`、`working_tree_diffs_cover_each_scope`、`each_file_resolves_to_the_products_renderer`、`the_list_lays_out_cards_with_their_hunks`、`logs_merge_like_read_git_history`、`a_repository_reads_its_history_and_head`、`commits_group_by_day_newest_first`、`changes_open_file_opens_it_in_the_editor`；截图步骤 `git-diff:` / `git-diff-staged:` / `git-history` / `git-commit:`
- [x] P2-8 侧栏动效（移植 `explorerMotionPlan.ts` / `explorerMotionAnimation.ts` / `CollapsiblePaneFrame`）：
  - 文件夹展开 / 收起 220ms，产品的「平滑起步 → 匀速 → 平滑刹停」曲线（ramp 0.22）：新出现的行按连续段依次自上而下露出，消失的行留在原位作为幽灵行、最后一行先收起，其余行与列表末尾 New 行从旧位置平移（FLIP），展开箭头同步旋转；项目首次载入和换项目不播放（`src/app/explorer/motion.rs`）
  - 侧栏开合 360ms `cubic-bezier(0.42, 0, 0.58, 1)`：只有外框宽度在动，内容保持展开宽度、贴外侧边缘，由画在其上的编辑区遮住而不裁切（裁切会让缓存的 Explorer / 右栏每帧重渲染），主区跟随；窗口缩放与拖动分隔条不播放，动画中途反向从当前画面开始；动画按帧推进，迟到的一帧最多推进 33ms（`src/app/panes/{mod,motion,stack}.rs`、`src/ui/motion.rs` 的 `FrameTimeline`）。证据：`a_closing_explorer_moves_without_rendering_its_rows_again`；基准 `app::dev::bench::pane_motion_frame_cost`：每次开合 Explorer 由约 40 次渲染降到 1 次，拖窄 60 个采样由 61 次降到 3 次
  - 边缘键盘调宽（`SidebarResizeHandle` 的 `onKeyboardResize`）：聚焦的边缘 ←/→ 12px（⇧ 24px），Home 收起，End 展开到最宽；聚焦时显示 hover 描边（产品为 2px focus outline），收起的右侧边缘不接受按键。证据：`keys_on_an_edge_step_the_width_and_close_below_the_minimum`
  - 系统「减少动态效果」开启时两者都不播放。证据：`opening_a_folder_animates_its_rows_unless_motion_is_reduced`、`closing_the_explorer_moves_its_frame_unless_motion_is_reduced` 及两模块的单元测试
  - 逐帧核对：`dev-capture` 构建加 `PUPPYONE_MOTION_AT=<0..1>` 把动画定格在该进度截图（场景步骤 `expand:` / `collapse:` / `toggle-explorer` / `agent`）

## 5. 已知差异（有意保留）

- ~~Changes 面板只在打开的文件夹就是仓库根目录时管理 Git~~（已改，G-13 / D-5）：与 Web 一样，仓库子目录也管理整个仓库；暂存、丢弃、diff 与 Open file 只作用于文件夹内的改动。
- 右侧栏残余像素差（GPUI 能力边界）：行高/基线取整（≤2px 累积漂移）、无 `letter-spacing`（上下文分隔标签）、无 `backdrop-filter`（对话框遮罩模糊）、行内代码 chip 用占位字形近似。（Mermaid 已由渲染服务绘制，RD-2。）
- ~~`@path` 提及排在提示词首行开头~~（已改，G-5）：提及是 Kit 的原子内联标记，插在光标处。
- ~~历史日期按 en-US 格式显示~~（已改，S-17）：与产品一样按系统区域格式化（`platform::locale_format`）。
- 聚焦分组的 1px 内阴影在产品中被不透明子层完全覆盖（参考图像素验证），不移植。
- 拖拽 pill 的 `--po-surface` 在产品主题中未定义，产品实际为透明底；Rust 同样透明，且不画外阴影（GPUI 会把阴影画到透明主体下方）。
- 菜单面板的 `background-clip: padding-box`（`menus.css`）：GPUI 把边框画在底色上，半透明边框叠在菜单底色上而不是背后的页面，浅色下边框约深 12 个色阶。Header 引导卡片已用 `menu::padding_box_fill` 改到边框以内（`e0d9c03d`）。**待做**：通用 `Menu` 的面板本身就是滚动容器，绝对定位的底色层会算进内容尺寸、撑大滚动范围，要先拆成外层（边框、阴影、底色）加内层滚动再套用。底色层改法会让 GPUI 在透明边框环下面多画出一点阴影（CSS 会裁掉），实测在容差以内。
- Kit 按钮的 650 字重文字比 Chromium 宽 1–2px（Header 引导的 Later / 主按钮），导致按钮整体左移 2–3px。

## 6. 验证

```bash
python3 tools/verify.py          # fmt、边界守护、本地化/资产/Agent 标记校验、UI 映射审计、测试、clippy、release
python3 tools/audit-ui-migration.py
```

截图：`PUPPYONE_SCREENSHOT=out.png PUPPYONE_LOCALE=zh-Hans PUPPYONE_CAPTURE_SURFACE=settings PUPPYONE_CAPTURE_SETTINGS_PAGE=Git ./target/debug/puppy-one-rust`（需 `--features dev-capture` 构建；`PUPPYONE_LOCALE` 代替系统语言）。

## 7. 原生编辑器：Markdown / CSV / 多窗格（Rust 原生，基于 GPUI Kit `editor_host`）

决定：MD 与 CSV 由 Rust 原生实现；正文文字由 **GPUI Kit `editor_host`** 排版与绘制（不修改 Kit 源码），宿主（本应用）负责文档、装饰、每个块的盒子几何、选区、光标、输入法和指针。沿用原型 `native_editor` 的分层与 Kit 适配方式（`collect_leaf_geometry` 叶子几何），文档内核改为与产品一致的“Markdown 源码为唯一真相”。Markdown / CSV 不内嵌 WebView，也没有 WebView 兜底；HTML、白板、Office、音视频等网页类查看器另由系统 WebView 承载（§0.5 第二轮）。

### 7.1 架构

完整说明见 `src/editor/ARCHITECTURE.md`（分层、依赖方向、各契约、如何新增 Markdown 功能、如何单独改某一种元素的样式）。要点：

- 视图层（`view/`）：`EditorView` + Kit `editor_host`；块组件契约 `BlockWidget::render(&mut WidgetCx)`，组件拿到块状态（整块选中 / 光标在内 / 编辑器聚焦 / 只读）和回到编辑器的命令通道（`Command`：功能 id + 类型化载荷）；渲染上下文拆在 `view/render/`。
- Markdown（`markdown/`）：`core/feature.rs` 功能契约（与产品 markdownFeatureContract 对应），`composition.rs` 是唯一的内置功能列表；每个功能是一个纵向切片（`features/{code_block,table,rule,task}/`：模型、计划、装饰、组件、命令、样式）；`style/` 每种元素一个类型化样式（surface / body / heading / inline / blockquote / list / block），`cascade.rs` 是行级 CSS 级联，`marks.rs` 是行内标记；core 不认识任何具体功能。
- 表格（`table/`）：CSV 与 Markdown 表格共用的可编辑表格基础件：列宽、结构操作词汇、`--po-editable-table-*` 样式、画布绘制、手势（`Tracks` 几何 + `Gestures` 状态：悬停、行列拖动与落点、结构选区、列宽拖拽）、增行 / 增列条与手柄、操作菜单。
- CSV（`csv/`）：`CsvEditor` 由各部件组合（视口、活动单元格、共享手势、菜单、扩展控件、引用单元格、查找）。

像素对齐手段（均不改 Kit）：
- 块几何由宿主按产品 CSS 精确计算并绝对定位（GPUI 会把盒子和行高取整到像素，逐块累计会漂移）；行数用 GPUI `shape_text` 以与 Kit 相同的 run 预测，Kit 实际行数不同则下一帧校正。
- 每个 Kit 文字叶子按 Chromium 的规则放置，使首行基线落在同一设备像素（Chromium：上下 metrics 取整到设备像素、上半 leading 向下取整；GPUI：整数行高、按实际 metrics 居中、基线取整）。
- 字体：编辑器用系统字体（`theme::SANS` / `SERIF` / `MONO`），字重取最近的静态字重（`face_weight`，平局取轻），正文 400；Kit 粗体经 `vendor/gpui-base` 补丁画成产品 strong 600，行内代码保持满字号（`with_inline_code_scale(1.)`）。
- 字体平滑：产品全局 `-webkit-font-smoothing: antialiased`；进程启动时把本应用的 `AppleFontSmoothing` 设为 0，GPUI 不再加粗浅色字形（`platform/text_rendering.rs`）。

### 7.2 验收（`tools/compare-native-geometry.py` + 截图像素对比）

- 产品参照：`electron tools/probe-editor.mjs artifacts/probe/sample*.json`（字符矩形、行盒、组件盒、截图）。
- 原生：`dev-capture` 构建，`PUPPYONE_EDITOR_GEOMETRY=out.json`（字符矩形，坐标同参照）；`PUPPYONE_EDITOR_SCROLL` 用于截取下半部分。
- 历史 `fixtures/editor/sample.md`（旧 Web 样式，深色 / 中号；不是本次最新样式的验收结果）：
  - 所有块的位置和高度与参照完全一致（H1 48/71、H2 56.5、H3 47.5、代码块 114、表格 147、分隔线 37）。
  - 字符位置：标题 0.00–0.09px，列表 / 任务 / 引用 ≤0.13px（垂直 0.25px），表格单元格 ≤0.05px，代码块 ≤0.05px。
  - 像素一致率（逐像素差 ≤8）：首屏 99.0%，滚动后的下半部分 99.84%（代码块 100%、表格 99.98%）。

本次最新 Web 样式回归（`tools/verify-editor-style.py`，14 场景，ICC 归一化至 sRGB）：
- 深浅色 × 三档字号的标题、正文、行内代码继承色；正文按内容语言选择 450 / 500；Blink 小数行盒截断与两侧 scrollbar gutter；独立 Markdown 自动列宽（84 个真实 TS oracle 案例）；不改 CSV 列宽策略。
- 所有场景的顶层块边界最大差异 **0.000px**。这不表示块内每个字符或选区像素都一致。
- 两次完整运行中，样式 / 表格逐像素完全相同约 **95.69–98.78%**，RGB 容差 8 约 **97.77–99.69%**；聚焦选区完全相同约 **90.31–97.87%**（浅色选区大面积相差约一个色阶）。截图的细微色阶 / 状态变化仍影响严格分数，不把较好的一次当成固定 golden。背景像素也计入分母，不能把这个数等同于功能完成率。
- `--check` 明确失败，**尚未达到像素级验收**；没有忽略滚动条、选区或字体差异。保留官方 GPUI Kit，没有 fork / patch。
- 345 个应用测试通过（两种 features），9 ignored；Clippy / release / 帧预算通过。继承的 localization 与 native-editor-probe 全验证问题仍未解决。

### 7.3 已知差异（严格像素验收仍未通过）

- ~~Kit 文本标记无法单独设颜色；链接固定下划线；行内代码固定 4px 内边距~~（已改，§0.7：`vendor/gpui-base` 的文本颜色标记、行内代码内边距与无下划线链接补丁，见其 `PUPPYONE_PATCH.md`）。
- GPUI 行高取整到整像素：多行换行段落第 2 行起每行有 ±0.25px 的行距差（块边界已精确）。
- Web 原生滚动条、代码内部换行的选区尾格，以及两个渲染器的字形/颜色量化仍有差异。代码块的聚焦底色和悬停描边已同步；比图会等待 Web 的 140ms 焦点描边过渡完成。

### 7.4 进度

- [x] N1 主题 token 导入与强类型主题（含 editable-table 契约）
- [x] N2 编辑字体（静态字重、合成斜体、Bold 槽、行内代码族、`ch` 度量）
- [x] N3 文本内核（单元测试）
- [x] N4 视图：基于 Kit `editor_host` 重写（块几何、基线对齐、Kit 叶子几何上的光标 / 命中 / 选区 / 行边界、输入法、指针）
- [x] N5 Markdown 语法、块节奏、计划、装饰：标题、段落、强调 / 粗体 / 删除线 / 行内代码 / 链接 / 维基链接 / 转义（含源码揭示）、列表（符号、编号列、嵌套）、任务、引用、分隔线、空行节奏、正在输入的块前缀行、隐藏块标记的光标规则
- [~] N6 Markdown widget
  - [x] 分隔线、代码块（Kit CodeBlock 叶子 + tree-sitter 高亮，映射到产品 11 个颜色角色）、表格（单元格 Kit 叶子直接编辑、表头、边框）
  - [x] 表格交互（共用表格基础件）：增行 / 增列条、行列拖动手柄（拖动移动、单击打开该轴菜单）、右键操作菜单（行、列、对齐、删除表格）、落点线、结构选区；每次结构修改都是一次源码事务（按产品 `serializeMarkdownTable` 重写整表，单步撤销），光标落到目标单元格
  - [x] 块级状态：整块选中时代码块显示选中描边（`--cm-md-block-selected-ring`）、表格边框变为选区色并加 1px 外描边，块内不再画文字选区；代码块悬停 / 光标在内时显示悬停描边
  - [x] 2026-11-04：Front matter、Callout（含折叠）、脚注、数学（Unicode 文本）、图片行、行内 HTML、HTML 块（含其中的 Markdown）、块拖拽实验（O-4、O-5、O-6、O-7）
  - [x] 2026-11-15：表格列宽拖拽（MD-5）、Mermaid 与 KaTeX（RD-1、RD-3、RD-4）、行内图片（MD-1）、视频（MD-2）、网页嵌入（MD-3）、MDX Tabs（MD-4）
  - [ ] 单元格内编辑器（产品为浮层输入框）、Tabs 以外的 MDX 组件
- [x] N7 Markdown 命令与键位：回车续列表与重新编号、引用续行、Tab 缩进、标题 / 列表 / 引用切换、行内格式切换、链接、标记删除单元、← / Home 跨隐藏标记、任务切换；源码模式
- [x] N8 原生几何与截图对比工具；sample.md 对比通过
- [~] N9 CSV 原生（`fixtures/editor/sample.csv` 对 `artifacts/editor-reference/csv-{dark,light}.png`：像素一致率 99.98%，所有单元格文字 dx/dy = 0.00，记录号 ≤0.02px）
  - [x] 文档模型、结构操作、历史、列宽（单元测试）
  - [x] 表格绘制：每个单元格自带右 / 下边框（`border-collapse: separate`），最后一列 / 行无边框，四角单元格 9px 圆角，每个像素只画一次；粘性表头（z3）、粘性记录号列（z2，横向滚动后加左边框）、角落（z4），粘性背景为叠在编辑器底色上的不透明色
  - [x] 单元格文字按 `<input>` 规则放置：输入框高度为 100%，Chromium 对内部编辑器改用 `line-height: normal`（13+4=17px）并在内容盒中居中
  - [x] 活动单元格：原生 `EditorView`（与静态文字逐像素一致），2px 聚焦框；Tab / Shift-Tab 按阅读顺序移动，Enter / Esc 无动作，⌘Z 走表格模型历史，粘贴的换行被去掉；点击时光标落在指针处
  - [x] 悬停显示增行 / 增列条（含 + 号）与右下角扩展控件；源码模式（纯文本编辑器）与切换按钮；DocumentEditor 接入（快照 / 脏标记 / 历史 / 只读）
  - [x] 列宽：悬停列右边缘的 9px 调整条（强调色线）、指针捕获拖拽（96–560，Esc 取消）、双击自适应；窗格菜单的“适应视口宽度 / 重置列宽”（`fitEditableTableColumnWidths` 逐项移植）
  - [x] 表头 / 行号开关与每文档视图偏好（表头、行号、列宽 + 分隔符；最近 200 个文档；后台原子写入）
  - [x] 表格操作菜单（`po-editable-table-context-menu` 图标工具栏，共用于 Markdown 表格）：单元格 / 表头 / 记录号右键，方向键 / Home / End / 首字母跳转、Enter 执行、Esc 关闭并归还焦点；移动类操作结束编辑并留下结构选区
  - [x] 行 / 列拖动手柄：跟随悬停，靠近滚动边缘时停靠进粘性表头 / 行号格（遮住文字），单击打开该轴菜单（高亮行 / 列），拖动超过 4px 显示落点线并在松开时移动，Esc 取消；结构选区为 2px 外框，点单元格或 Esc 清除
  - [x] 右下角扩展控件：拖拽按整行（31px）/ 整列（96px）预览并扩展（预览单元格、强调色外框、尺寸状态条，纵向受视口限制，横向贴边自动滚动），单击打开 6×6 尺寸选择器（悬停 / 方向键 / Enter）
  - [x] 引用单元格（`documentNavigation` 的整值识别：URL、Markdown 链接、维基链接、工作区路径，拒绝不安全协议 / 凭据 / 控制字符）：外链显示为下划线链接、点击打开；工作区链接显示标签、悬停操作按钮与来源预览，⌘ 点击打开；宿主解析器接口与 `OpenPaths` 打开消息已就绪
  - [x] 查找适配器（`useCsvFindAdapter`）：匹配单元格着色与内框、当前项 2px 框、编辑后保持当前项
  - [x] 宿主侧：已加载工作区元数据解析、窗格 ⋯ 菜单与查找栏接入。证据：`csv_contributes_view_items_and_find`、`csv_references_use_real_workspace_and_follow_directory_rebinds`；完整 backlinks/跨 Root 等另归 §0.3
  - 截图核对暂停：当前机器处于锁屏，`screencapture -l` 只返回旧图；交互部分已用 GPUI 测试覆盖，解锁后补拍悬停 / 菜单 / 拖拽状态
- [~] N10 编辑器工作台原生
  - [x] 窗格外框（单窗格）：⋯ 手柄（窗格上三分之一悬停显示）、动作菜单（Markdown 实时 / 源码分段控件、查找、用默认应用打开、关闭；CSV 的表头 / 行号开关与列宽命令；开关不关菜单、命令关菜单；方向键 / Home / End / Enter / Esc）
  - [x] 查找栏（`EditorFindHost`）：⌘F / 菜单打开，Enter / ⇧Enter 上下，结果“n / 共 m”，Esc 关闭并回到编辑器；CSV 适配器与编辑视图适配器（CodeMirror 等价：不区分大小写的字面匹配、当前项选中并居中、匹配标记与当前项外框、编辑后保持）
  - [~] 本地标签/MRU、递归分屏与 Pane 移动/调宽、独立 Working Copy、原生布局恢复和本地项目文档保活已接进 Shell；真实 TS 600 个 Pane 转换及原生 Undo/后台保存集成测试覆盖。本批补充本地资源历史重绑定、Explorer 状态保活与同工作区边缘拖放。**不是完整工作台迁移**：完整 Pane 视图生命周期、跨 Root composition 等仍缺失（Cloud 文档、扩展名变化后的 viewer 转换、并发资源队列与拖到其他应用已接入，见 §0.3）；详见 §0.3 与 README 的 Retained Editor workbench。
  - 已知差异：当前匹配被选中时，选区由 Kit 绘制在匹配底色之上（产品为底色在选区之上），颜色叠加顺序略有不同
- [~] N11 路由：MD / CSV / 代码 / 文本只走原生编辑器；旧的 WebView 编辑器、其产品代码打包（`editor/`）和 GUI 冒烟驱动已删除，不存在回退路径。代码 / JSON 语法高亮与 HTML / PDF / 媒体等查看器已由查看器注册表路由（`editor/registry/builtin.rs`）；原型 `native_editor` 已删除（其自绘输入框无人使用，一并删除；共享编辑动作在 `src/ui/input.rs`，文档格式动作在 `src/editor/actions.rs`）

## 8. 图标注册与共享 Loading 验证（2026-10-27）

- 范围是 `fileFormats → FileSemanticKind → file-icon theme → FileIcon` 与七种 `ProductIcon`；不是 SaaS Logo / 营销素材迁移。那些试验新增文件已移出工作树，本轮不交付。
- 双配置测试各 **351 passed / 9 ignored**；fmt、双配置 Clippy、release、导入物 / 分层 / UI 边界检查、编辑器帧预算通过。整套 `verify.py` 的既有本地化快照与 retired native-probe 问题未在本轮解决。
- `tools/verify-ui-assets.py` 同时渲染真实 TS 和原生共享 fixture：21 个产品图标样本、132 个文件图标（22 类型 × 四种尺寸及两种继承色）、60 个 LoadingMark、2 个 placeholder；深浅色 × 5 时间点，共 10 张组件板，另有 4 张 reduced-motion 板。
- 原生截图先等全部 glyph 解码，再取 OS 图；Web 等字体、组件与冻结动画就绪。保留原图、ICC 归一化后的对比、逐组件分数和差分；不会屏蔽不同像素。
- 全板 exact **96.89–98.46%**；文件图标槽平均 exact **93.97%**、容差 8 **97.16%**。这些都包含背景，**严格 `--strict` 仍失败**，不作像素验收通过声明。不同光栅器的抗锯齿、色阶、alpha 量化和窗口圆角仍有差异。
- 深浅色下，reduced-motion 的 0s / 2.1s 原生图各自完全相同，Web 图也各自相同；dither 的 27 个 TS alpha oracle 逐字节匹配。并未测得 GPU 提交或真实输入延迟保证。
- 大型 `FilePreviewIcon` 卡片预览不在已移植范围；不改 GPUI Kit、不牺牲既有可见区渲染 / 面板缓存。

## 9. Workspace Provider 底座（Cloud 接入第一步）

- [x] `workspace.rs` 统一入口 + `contracts.rs` / `ports.rs`，本地适配器私有；稳定存储/资源身份与可撤销打开租约分离。
- [x] 本地目录、文档条件读写、新建/重命名/移动/复制/导入/删除、预览与文档观察走端口；类型化错误在展示边界转成文字。
- [x] Provider 变更通知取代 Documents 自行定时观察；本地保留 500ms 观察，订阅有界合并、Drop/撤销清理；不是完整目录监听 journal。
- [x] 原文件系统测试经统一入口运行；无本地目录的内存 Provider 验证真实 Documents 保存/预览流程；覆盖身份隔离、权限准入、迟到结果、未知写入结果和监听清理。
- [~] Cloud 认证与 live 文件 Provider 的已验证切片见下节；项目导航、保活与 Cloud 草稿策略已接入（§0.5、§0.6），执行隔离与生产后端验收仍缺。

## Native Cloud authentication（第二步）

- [x] 原生 Broker + 独立 macOS Keychain adapter；恢复/刷新合并、账号/环境代次、取消/超时、退出和安全回调；不导入 TS 凭据，不做明文回退。协议参考来源与实际脏输入哈希由 `fixtures/cloud/auth-reference.json` / `tools/check-auth-reference.py` 固定。
- [x] Settings 投影真实公开状态及登录/重开浏览器/取消/重试/退出；原生服务不依赖 GPUI，视图不持有令牌。不确定业务写入不自动重放；Cloud 打开与 Billing / Plan 不由登录开启，另行接入（§0.6、v0.4.4）。
- [x] 正常关闭在现有 Shell 屏障等待凭据修改与失败回滚；清理失败阻止关闭，文档沿原会话恢复输入/监听，普通关闭不当作退出登录。证据：`close_preflight_waits_for_slow_vault_work_before_framework_shutdown`、`failed_rollback_blocks_close_until_cleanup_succeeds`、`another_close_participant_failure_thaws_the_same_session_and_resumes_its_watch`。
- [x] 29 项认证测试 + GPUI 公开投影回归，使用合成 Supabase、真实本地 TCP/HTTP 和内存凭据；全部 Rust 回归两配置各 392 passed / 9 ignored，Clippy / release / frame budgets 通过。
- [ ] 实际 Keychain/系统浏览器/托管测试账号验收、Windows/Linux、同 profile 多进程协作。回调结果页为纯文本，错误诊断仍为原生英文；完整本地化和像素一致未验收。不得用本地 fixture 替代真实环境验收。
- [ ] 完整多根/多文档工作副本注册表、跨平台实机与严格像素一致性：仍未完成。

## Live Cloud file Provider（第三步协议切片）

- [x] 项目根 context + running workbench/generation + 实际根列表准备；5 秒一次性收据。独立 Provider 实现 live list/read、CAS、新建/目录、重命名/移动/删除、不可变字节预览，无本地镜像或 Git 内容回退。
- [x] Broker 持有 HTTP/SSE 与凭据；绑定账号/环境/lease，路径与文件完整性校验，Cloud 8 MiB/10,000 条目与本地原有边界分开；BOM/CRLF 保留，不确定写入不重放。
- [x] 文档/树订阅共享有界 reset SSE；失效后重读、有限重连、正常 token 续期、取消/Drop/权限与 generation 撤权；无 Agent cursor、文件轮询或自动唤醒计算。
- [x] 20 项新增真实 loopback 协议/故障测试；两配置各 412 passed / 9 ignored，Clippy 通过；12 个 TS/后端输入哈希由 `tools/check-cloud-reference.py` 固定。不是实际后端或托管验收。
- [x] 显式 workbench 创建/唤醒、opening/polling/recovery 准备状态机（`src/workspace/cloud/opening.rs`）：阶段跟随服务端 `operation.phase`、保留失败码（N-7、N-8），由首页和项目菜单接入。
- [~] 按项目选择 → 显式准备 → Explorer → 既有 Editor 的链路已接入（Cloud 项目在当前窗口进入，W-1、W-3），TS 的 Cloud 草稿 / 未知写结果行为已迁入（C-6.6），v0.4.4 收尾在真实 qubits 上验收了 Cloud 项目链路。还缺生产后端验收与执行隔离。
- [ ] Scope、Cloud 复制/导入、本地执行能力不开放；真实账号/项目、平台、可访问性、大文件编辑延迟和严格视觉验收未覆盖。localization 与旧 probe 验证入口已在 §0.4 收口，其他缺口继续保留。

## 10. 明确不在本轮范围

需要 Cloud 服务或平台服务、当前没有原生实现的功能保持如实提示，不伪造：Reach、Windows XP 界面风格。（Plan 已随 v0.4.4 接入；Host Server 页的 Cloud 连接一节见 ST-2；自动更新与 Header 的 `DesktopUpdateTitlebarButton` 见 DS-5。）产品 CI 的真实环境邮箱登录门禁（`bc579a4d6`，复用 Cloud 仓库的 e2e workflow、Supabase 与 Cloud Web 镜像）依赖 Cloud 仓库和 CI，不在本地范围（N-23）。Account 登录须显式配置原生 API/Web 环境；服务实现与本地协议测试不等于真实账号验收。
