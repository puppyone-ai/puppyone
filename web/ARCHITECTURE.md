# PuppyOne Web · Client 与浏览器工作台

`web/` 独立构建 Next.js 应用。它与 Desktop 和 Mobile 共用 `po-client` 中的可移植规则。`web-ui/` 是桌面程序内嵌界面的构建入口。跨服务的命名和总体结构见 [PuppyOne 架构](https://github.com/puppyone-ai/puppy-docs/tree/main/puppyone/architecture-new)。

## 一次业务操作经过哪些模块

```text
PuppyOne Client
  Desktop (Rust)        Mobile (FFI)       Web (React)
       │                    │                  │
       │                    │            web/client/application
       │                    │                  │
       │                    │          web/client/bindings + WASM
       └────────────────────┴─────────┬────────┘
                              po-client / Application
                  电脑目录、选屏、个人会话指令、操作计划
                                    │
                   ┌────────────────┴────────────────┐
              Cloud Access                      Server Access
           账号、目录、项目、准入              Agent、文件、屏幕会话
                   │                                 │
                   └──── web/client/browser 适配 ────┘
                         │                     │
                    PuppyOne Cloud       网关、代理或中继
                                               │
                                         PuppyOne Server
```

上图下半段展示 Web 的传输。原生端使用各自的 I/O 适配。请求的归属取决于服务的职责。比如发起一次聊天，查账号下的项目和申请准入归 Cloud Access，经项目代理访问目标电脑的 Agent 归 Server Access。Cloud 的代理地址保留既有 `/host/*` 契约。

1. 页面、组件、Hook 和视图状态调用 `client/application/` 的具体操作。工作台保留焦点、布局、回执和视图订阅，不能选择 HTTP 方法、地址、认证头或 SSH 消息。
2. `client/cloud_access/` 和 `client/server_access/` 分别限定可发起的操作。`client/bindings/operations.ts` 交给 Rust 校验操作、构造路径并决定传输、重试策略。`packages/cloud-core` 的领域 API 使用同一套操作名。浏览器端的请求体、流式解析、编辑器和媒体适配仍由 TypeScript 实现。
3. `client/browser/` 持有账号 SDK、HTTP、分片上传和实时连接适配。退出账号令旧的请求、SSE、设备证明和预览失效。重复登录同一账号也要生成新的生命周期。只有纯对话显示逻辑可以回退到 TypeScript。WASM 不可用时无法建立新的业务请求。
4. `app/api/`、OAuth 与邮箱确认的服务端回调、`middleware.ts`、服务端部署配置和 WebSocket Upgrade 单独验收。它们在 Next.js 服务端运行。展示已经签发的媒体地址允许浏览器原生分段播放。Office 预览只接收文件服务读出的数据。本地预览读取器拒绝网络地址。

## 电脑目录与部署配置

```text
Next 首次渲染 ─┐
              ├─ getServerDeployment → 配置的 API /.well-known/puppyone
浏览器刷新 ────┘        │
  deployment.read      ▼
  /api/deployment   Rust WASM · Deployment::discover
                       │ 公开配置、来源、可查询的目录
                       ▼
DeploymentProvider → Application · directoryOwners
                       │ 当前登录
                       ▼
                useComputerCatalog
                  ├─ 个人电脑 → ComputerList / computers.list
                  └─ 云电脑   → 当前组织 / projects.list
                       │
                       ▼
                工作区和侧栏共用的 machineRows
```

- 原生和 Web 共用 `shared/rust/contracts/src/cloud/deployment.rs` 解析能力。Rust Application 的 `ComputerDirectories` 分别判定两个目录。平台的灰度开关可以进一步收窄范围。本机是否允许入站访问不影响查询。
- Next 只向已配置的后端读取公开文档，不转发登录信息，不接受跳转。只有两个内置 HTTPS API 的发现端点返回 404 时，才使用原生客户端的旧版默认值。其他失败返回 503。已收到明确配置的页面拒绝回退到旧版默认值。
- 首屏读取配置最多等待 3 秒。独立的 `/api/deployment` 请求最多等待上游 10 秒，让慢连接可以恢复。页面保持可见且联网时，连续失败由 SWR 逐步延长重试间隔，成功后停止错误重试。用户也可直接重试。
- 浏览器用同一份 WASM 复核刷新结果。处于旧版兼容状态的页面每分钟复查，收到明确配置后停止轮询。首次失败显示重试，刷新失败保留上次成功的配置并提示。服务关闭目录、目录查询失败、成功返回空列表分别展示。用户身份、组织授权和具体操作准入仍由相应服务核验。
- `tests/ade/directory-discovery.test.tsx` 从部署响应验证到已登录侧栏。`node scripts/test-deployment-runtime.mjs` 验证独立生产包中服务端 WASM、配置读取和恢复。

## Web 工作区

```text
当前电脑 → useComputerTarget → AdeWorkspaceShell
                              ├─ AgentSidebar → ComputerTab、SessionGroup、SessionRow
                              ├─ AgentBench → ChatPane → ChatLauncher 或 Conversation → AdeComposer
                              └─ DrawerFrame → 文件、屏幕和可用操作
```

- 两种电脑共用布局、字号、图标、折叠动效和输入框样式。切换电脑时按目标标识重置列表与搜索。个人电脑正在连接或离线时仍然是当前目标，后台的云会话不会因此被标成已读。
- `features/ade/computer/useComputerTarget.ts` 提供当前电脑和可用操作。个人电脑通过账号电脑目录、Chat 和 Files 接入，云电脑通过项目、会话卡片和云服务接入。共用组件只呈现当前目标提供的操作，例如只有支持在指定分组里创建会话时，才在该组显示新建按钮。
- 两种目标的切换、键盘操作和布局偏好由 `tests/ade/computer-workspace.test.tsx` 覆盖。

## 个人电脑的访问路径

```text
GET /api/v1/hosts → 当前账号的设备与共享目录 → 选择设备
                                            │
               浏览器 WebCrypto 访问密钥 → 签名证明
                        ┌───────────────────┴────────────────┐
             短期 SSH 证书、主机公钥                    屏幕许可与显示器选择
                        │                                    │
          浏览器 ssh-wasm / russh 客户端                WebRTC 主画面与只读预览
                        │                                    │
                文件夹 WebSocket 隧道                    TURN 中继
                        │                                    │
              主机校验 SSH 证书与授权                     本机屏幕服务
                 ┌──────┴─────┐
        Agent Session        Files
       项目、对话、回执      目录、文本预览
```

- `AdeWorkspaceShell` 始终承载账号菜单、机器栏和工作区。个人电脑和云电脑同时出现在机器栏，离线设备也可见。首页优先恢复当前账号上次查看的个人电脑，首次进入优先选在线电脑并打开已有对话。云项目深链接和显式打开的电脑总览保持原有导航。个人电脑的会话数据转换后交给同一套 `AdeTranscript` 和 `AdeComposer` 组件，文件与屏幕从右侧打开。
- `client/application/personal/` 使用设备目录的登记 ID 申请证书，使用共享文件夹 ID 登录 SSH。已登录的浏览器首次进入在线个人电脑时，后台按网关协议以 PuppyOne Web 和实际操作系统注册出站访问客户端，再次进入时复用已登记的身份。每个账号的 Ed25519 签名密钥保存在当前源的 IndexedDB，私钥不可导出。撤销后不会静默生成替代身份。
- `middleware.ts` 只将同源 `/api/host-socket/{tunnel|screen}/{uuid}` 的 WebSocket 升级转发给配置的 API。前置反向代理需要支持 Upgrade 和 Sec-WebSocket-Protocol，并保留原请求的 Host。协议头包含短期令牌和签名，不应记录。Next 只把浏览器的签名证明翻译为网关现有的请求头，账号、签名和服务许可仍由网关及主机验证。
- Chat 和 Files 按需打开同一 SSH 会话上的独立子系统。浏览器验证登记公钥，临时 SSH 私钥留在 WASM。浏览器每 10 秒通过 WASM 发送 SSH 保活请求，20 秒无应答时释放连接。意外断开后尝试重新连接一次，期间保留草稿，不重发提交。目录按版本分页，正在运行的对话通过快照更新。当前标签页按账号、设备、登记和共享目录记住选中的会话 ID，只有它仍在可见目录中才会恢复。文本预览上限为 2 MiB。设备离线、重新登记、切换账号或离开工作区会释放旧连接。
- 屏幕使用独立连接。`client/application/screen/personal.ts` 管理一次选屏、登录状态、首帧和输入授权。`client/server_access/screen/personal.ts` 处理信令、ICE 和媒体。主画面在实际收到视频、确认双方许可且用户主动接管后才发送输入。每路预览都有单独的只读许可，必须关联主订阅。
- 已准入的主画面断线时，立即释放旧的控制权和预览。浏览器用与原生端相同的 Rust `ScreenRecovery`，在没有新画面时最多重连三次，每次重新验证身份并锁定原屏。登录变化、授权失败或用户关闭面板时停止。原屏被移除后只列出已核验的剩余显示器，即使只剩一个也等待用户选择。切屏、重连都不自动接管。`tests/ade/personal-screen-layout.test.tsx` 覆盖这些约束。
- 云项目与个人电脑的 ID、权限和数据来源各自独立。个人电脑访问依赖支持 WebCrypto Ed25519、IndexedDB 和 WASM 的安全上下文。加载或授权失败时显示错误，不改用云项目或明文传输。

## 工作区中的状态与生命周期

- **Rust 规则**。`wasm/Cargo.toml` 直接依赖 `po-client`。`ComputerList` 持有当前账号的目录，`DisplaySelection` 持有有限期的显示器选择。每次重新登记或切换账号都要丢弃旧句柄。操作表位于仓库根目录下 `client/src/{cloud_access,server_access}/operations.json`。Web 绑定校验并生成 TypeScript 操作类型。
- **Web 会话**。`client/application/agent/` 保留目标身份检查、协议验证、订阅与快照读取。两个聊天入口使用同一个实时事件处理流程。WASM 根据序号和事件种类决定忽略旧事件、应用文本、采用重置或补读快照。重置必须核对目标、会话、运行和序号。补读后最多重判一次。会话历史序号与单个运行的游标分开保留。
- **浏览器工作区**。`features/ade/store/` 负责电脑选择、草稿、回执和资源生存期。面板保留自己的滚动位置、返回栈和焦点，不能因一个面板卸载就丢弃另一个面板仍在用的数据。云目标依赖账号和组织可见的项目，个人目标区分稳定设备 ID 与当前登记 ID。重新登记需要丢弃旧的访问状态。
- **文件和屏幕**。编辑器使用文件服务和版本快照，云电脑屏幕由浏览器标签页级的 `AdeScreenRuntime` 独占活动连接和输入控制。文件工作区在线不能替代屏幕许可。切换账号时撤销旧资源，迟到的结果不得回填新账号。
- **执行端**。PuppyOne Server 负责授权、Agent 执行和文件访问。聊天回放 WASM 没有凭据、持久化、网络调用或启动程序的能力。待确认的提交只能查回执，切换实现或断线恢复都不能自动重发。

## 现有代码如何进入这套架构

| 场景 | 重构前 | 当前实现 |
| --- | --- | --- |
| 对话历史和工具位置 | 原生和浏览器各有一套规则 | 原生直接链接共享源码，浏览器通过 `chatCore.ts` 选择 WASM 或兼容实现 |
| 流式事件 | Agent 页面与 ADE 各自更新文本、判断缺口 | 两个入口共用 `liveBatch.ts`，WASM 批量规划下一步，浏览器核对身份、请求快照并应用文本 |
| 账号切换 | 在 React 渲染过程中销毁旧对象 | `useScopedAdeStores.ts` 在页面提交后释放旧账号的工作台，取消订阅和屏幕连接 |
| 电脑与会话 | 多处单独建立客户端，文件服务存在模块级缓存里 | `AdeMachinePool` 为每个云项目持有 `ComputerWorkspace`，复用 Agent Client与文件服务，按账号、项目和会话查找历史缓存 |
| 浏览文件与预览 | 抽屉与预览通过全局账号变量判断是否仍有权使用服务 | 同一电脑共享服务，目录代次或写权限变更时替换，删除电脑和退出账号时旧服务失效 |

账号内切换组织或页面时保留工作台，界面只展示当前可见的电脑。缓存按需恢复，打开 Chat 不会创建文件会话或开始投屏。云电脑屏幕仍由单独的 `AdeScreenRuntime` 管理。浏览器的实时事件规划只用于 Web，原生端保留自己的传输和订阅逻辑。

## 加载与发布

```text
共享源码 + web/wasm 绑定
    → Cargo 锁定依赖 → wasm-bindgen → web/packages/client-wasm
    → 独立 Web 构建校验 → Next.js 按需加载 JS 与 .wasm
```

个人电脑的传输包由独立的 `web/ssh-wasm` 工程和仓库中的 `vendor/russh` 构建。使用相同版本的 Rust 和 wasm-bindgen，另需支持 wasm32 的 Clang 编译 ring。在 web 下执行 `npm run ssh-wasm:build` 生成，`npm run wasm:check` 校验两个包。

已生成的浏览器包随仓库提交，以便只提供 `web/` 的部署和本地登录构建不依赖 Rust。切勿手改生成文件。生成与测试方法见 [WASM 构建说明](./wasm/README.md)。Web CI 另从真实 Rust 源码构建并运行对照测试。

`npm run check:client` 在生产构建前检查生产代码的导入、导出、网络调用和账号访问。`npm run test:client-boundaries` 验证违规代码会被拦截。部署也要保留服务端的身份和权限检查。静态检查只负责代码分层。

## 后续扩展的判断依据

- 新规则先找原生端实际使用的纯函数，确认其输入、输出及兼容边界。避免每个 token 传递整个会话、DOM 或凭据。
- 只有出现阻塞主线程的测量证据时才给重计算增加 Worker。网络、页面生命周期与 WebRTC 留在浏览器。原生端的多线程运行时不能直接移植。
- 个人电脑接入应独立验证目录授权、断线、撤销、显示器选择和输入控制。没有这项授权时，个人设备仍只提供详情。
