# PuppyOne Web · 共享 Rust 核心与浏览器工作台

本页描述 PuppyOne 仓库的 `web/`，它以独立目录构建 Next.js 应用。桌面程序内嵌的 `web-ui/` 是另一套构建入口。这里记录可落地的模块边界，跨服务的接口仍以 Host 契约和团队架构文档为准。

## 云电脑的一次对话经过哪些模块

```text
Desktop / GPUI       iOS / Android                    Web / React
     │                    │                                │
     │                po-mobile                     ADE 导航与布局
     └─────────┬──────────┘                                │
           po-client                              账号下的工作区
               │                                ┌──────────┼──────────┐
         原生会话与回放                         Chat       Files      Screen
               │                                  │          │          │
               └── 共用 Rust 规则源码 ── WASM ── Web 会话     │          │
                    po-contracts                   │          │          │
                                               HTTP/SSE   文件服务    WebRTC/RFB
                                                  │          │          │
                                              云项目代理     │          │
                                                  ↓          ↓          ↓
                                             云电脑 Host 与工作区服务
```

## Web 工作区

```text
当前电脑 → useComputerTarget → AdeWorkspaceShell
                              ├─ AgentSidebar → ComputerTab、SessionGroup、SessionRow
                              ├─ AgentBench → ChatPane → ChatLauncher 或 Conversation → AdeComposer
                              └─ DrawerFrame → 文件、屏幕和可用操作
```

- 两种电脑共用布局、字号、图标、折叠动效和输入框样式。切换电脑时按目标标识重置列表与搜索。个人电脑正在连接或离线时仍然是当前目标，后台的云会话不会因此被标成已读。
- `features/ade/computer/useComputerTarget.ts` 提供当前电脑和可用操作。个人电脑通过 Host 目录、Chat 和 Files 接入，云电脑通过项目、会话卡片和云服务接入。共用组件只呈现当前目标提供的操作，例如只有支持在指定分组里创建会话时，才在该组显示新建按钮。
- 两种目标的切换、键盘操作和布局偏好由 `tests/ade/computer-workspace.test.tsx` 覆盖。

## 个人电脑的访问路径

```text
GET /api/v1/hosts → 当前账号的设备与共享目录 → 选择设备
                                            │
               浏览器 WebCrypto 访问密钥 → 签名证明
                        ┌───────────────────┴────────────────┐
             短期 SSH 证书、主机公钥                    屏幕许可与显示器选择
                        │                                    │
          浏览器 host-wasm / russh 客户端                WebRTC 只看模式
                        │                                    │
                文件夹 WebSocket 隧道                    TURN 中继
                        │                                    │
              主机校验 SSH 证书与授权                     本机屏幕服务
                 ┌──────┴─────┐
        Agent Session        Files
       项目、对话、回执      目录、文本预览
```

- `AdeWorkspaceShell` 始终承载账号菜单、机器栏和工作区。个人电脑和云电脑同时出现在机器栏，离线设备也可见。首页优先恢复当前账号上次查看的个人电脑，首次进入优先选在线电脑并打开已有对话。云项目深链接和显式打开的电脑总览保持原有导航。个人电脑的会话数据转换后交给同一套 `AdeTranscript` 和 `AdeComposer` 组件，文件与屏幕从右侧打开。
- `features/ade/personal/` 使用设备目录的登记 ID 申请证书，使用共享文件夹 ID 登录 SSH。已登录的浏览器首次进入在线个人电脑时，后台按网关协议以 PuppyOne Web 和实际操作系统注册出站访问客户端，再次进入时复用已登记的身份。每个账号的 Ed25519 签名密钥保存在当前源的 IndexedDB，私钥不可导出。撤销后不会静默生成替代身份。
- `middleware.ts` 只将同源 `/api/host-socket/{tunnel|screen}/{uuid}` 的 WebSocket 升级转发给配置的 API。前置反向代理需要支持 Upgrade 和 Sec-WebSocket-Protocol，并保留原请求的 Host。协议头包含短期令牌和签名，不应记录。Next 只把浏览器的签名证明翻译为网关现有的请求头，账号、签名和服务许可仍由网关及主机验证。
- Chat 和 Files 按需打开同一 SSH 会话上的独立子系统。浏览器验证登记公钥，临时 SSH 私钥留在 WASM。浏览器每 10 秒通过 WASM 发送 SSH 保活请求，20 秒无应答时释放连接。意外断开后尝试重新连接一次，期间保留草稿，不重发提交。目录按版本分页，正在运行的对话通过快照更新。当前标签页按账号、设备、登记和共享目录记住选中的会话 ID，只有它仍在可见目录中才会恢复。文本预览上限为 2 MiB。屏幕单独发起只读连接，离开标签时立即断开。设备离线、重新登记、切换账号或离开工作区会释放旧连接。
- 云项目与个人电脑的 ID、权限和数据来源各自独立。个人电脑访问依赖支持 WebCrypto Ed25519、IndexedDB 和 WASM 的安全上下文。加载或授权失败时显示错误，不改用云项目或明文传输。

## 依赖与所有权

- **Rust 规则**。`shared/rust/contracts/src/agent/contract/chat_replay.rs` 保持无网络、无文件系统、无 UI。原生端编译同一份源码。Web 的 `wasm/` 是独立的绑定工程，按需编译这一小部分，避免带入整个 Tokio 和原生工作区。排序、状态规范化与 UTF-8 文本边界共享同一份规则。
- **Web 会话**。`features/agent/runtime/` 保留 Host 身份检查、协议验证、订阅与快照读取。两个聊天入口使用同一个实时事件处理流程。WASM 根据序号和事件种类决定忽略旧事件、应用文本、采用重置或补读快照。重置必须核对目标、会话、运行和序号。补读后最多重判一次。会话历史序号与单个运行的游标分开保留。
- **浏览器工作区**。`features/ade/store/` 负责电脑选择、草稿、回执和资源生存期。面板保留自己的滚动位置、返回栈和焦点，不能因一个面板卸载就丢弃另一个面板仍在用的数据。云目标依赖账号和组织可见的项目，个人目标区分稳定设备 ID 与当前登记 ID。重新登记需要丢弃旧的访问状态。
- **文件和屏幕**。编辑器使用文件服务和版本快照，屏幕由浏览器标签页级的 `AdeScreenRuntime` 独占活动连接和输入控制。文件工作区在线不能替代屏幕许可。切换账号时撤销旧资源，迟到的结果不得回填新账号。
- **执行端**。Host 负责授权、Agent 执行和文件访问。聊天回放 WASM 没有凭据、持久化、网络调用或启动程序的能力。待确认的提交只能查回执，切换实现或断线恢复都不能自动重发。

## 现有代码如何进入这套架构

| 场景 | 重构前 | 当前实现 |
| --- | --- | --- |
| 对话历史和工具位置 | 原生和浏览器各有一套规则 | 原生直接链接共享源码，浏览器通过 `chatCore.ts` 选择 WASM 或兼容实现 |
| 流式事件 | Agent 页面与 ADE 各自更新文本、判断缺口 | 两个入口共用 `liveBatch.ts`，WASM 批量规划下一步，浏览器核对身份、请求快照并应用文本 |
| 账号切换 | 在 React 渲染过程中销毁旧对象 | `useScopedAdeStores.ts` 在页面提交后释放旧账号的工作台，取消订阅和屏幕连接 |
| 电脑与会话 | 多处单独建立客户端，文件服务存在模块级缓存里 | `AdeMachinePool` 为每个云项目持有 `ComputerWorkspace`，复用 Host 客户端与文件服务，按账号、项目和会话查找历史缓存 |
| 浏览文件与预览 | 抽屉与预览通过全局账号变量判断是否仍有权使用服务 | 同一电脑共享服务，目录代次或写权限变更时替换，删除电脑和退出账号时旧服务失效 |

账号内切换组织或页面时保留工作台，界面只展示当前可见的电脑。缓存按需恢复，打开 Chat 不会创建文件会话或开始投屏。云电脑屏幕仍由单独的 `AdeScreenRuntime` 管理。浏览器的实时事件规划只用于 Web，原生端保留自己的传输和订阅逻辑。

## 加载与发布

```text
共享源码 + web/wasm 绑定
    → Cargo 锁定依赖 → wasm-bindgen → web/packages/chat-wasm
    → 独立 Web 构建校验 → Next.js 按需加载 JS 与 .wasm
```

个人电脑的传输包由独立的 `web/host-wasm` 工程和仓库中的 `vendor/russh` 构建。使用相同版本的 Rust 和 wasm-bindgen，另需支持 wasm32 的 Clang 编译 ring。在 web 下执行 `npm run host-wasm:build` 生成，`npm run wasm:check` 校验两个包。

已生成的浏览器包随仓库提交，以便只提供 `web/` 的部署和本地登录构建不依赖 Rust。切勿手改生成文件。生成与测试方法见 [WASM 构建说明](./wasm/README.md)。Web CI 另从真实 Rust 源码构建并运行对照测试。

用户打开对话时，Web 可以并行获取网络数据和代码。标签页内合并并发初始化。禁止在 React render 中发起下载。SSR、禁用 WebAssembly、初始化尚未完成和加载失败时使用兼容的 TypeScript 规则。降级只替换纯计算，不吞掉无效协议、网络错误或授权拒绝。两条路径必须通过同一组回放样本。

## 后续扩展的判断依据

- 新规则先找原生端实际使用的纯函数，确认其输入、输出及兼容边界。避免每个 token 传递整个会话、DOM 或凭据。
- 只有出现阻塞主线程的测量证据时才给重计算增加 Worker。网络、页面生命周期与 WebRTC 留在浏览器。原生端的多线程运行时不能直接移植。
- 个人 Host 接入应独立验证目录授权、断线、撤销、显示器选择和输入控制。没有这项授权时，个人设备仍只提供详情。
