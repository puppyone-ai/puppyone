# PuppyOne Web · Rust Client 绑定

[工作台架构](../ARCHITECTURE.md)说明了共享规则、浏览器和 Server 的分工。这个独立 Cargo 工作区直接依赖 `po-client` 的 wasm32 构建，导出 Application 的部署能力、目录、业务请求计划、个人会话、选屏和聊天回放。`../ssh-wasm/` 单独编译 SSH 传输。两者有各自的锁文件与生成目录。

## 运行和验证

在 `web/` 目录下运行。普通 Web 开发和部署只需要 Node 22 和仓库中的生成文件。`npm run build` 会先执行 `wasm:check`。

```sh
npm ci
npm run wasm:check
npm run check:client
npm run test:client-boundaries
npm run test:unit -- tests/agent tests/ade tests/workspace tests/auth
```

`wasm:check` 检查输入源码、锁文件、生成文件的 SHA-256 和二进制格式。独立部署上下文缺少仓库根目录时仅检查 Web 内文件。完整仓库中的 Web CI 还会重新编译并检查生成目录是否产生差异，然后对实际模块运行回放样本和独立服务探测。

## 更改共享逻辑

在完整的 PuppyOne 仓库中修改 Rust 规则及对应的 TypeScript 适配器，从 `web/` 重新生成。构建过程固定使用 Rust 1.97.1 和 wasm-bindgen CLI 0.2.129。已安装对应 CLI 时可以跳过安装，或者用环境变量 `WASM_BINDGEN` 指向可执行文件的绝对路径。

```sh
rustup toolchain install 1.97.1 --profile minimal --target wasm32-unknown-unknown
cargo +1.97.1 install wasm-bindgen-cli --locked --version 0.2.129
RUSTUP_TOOLCHAIN=1.97.1 npm run wasm:build
npm run wasm:check
npm run test:unit -- tests/agent tests/ade
(cd .. && cargo test --locked -p po-contracts -p po-client --lib)
```

提交共享源码、绑定、对应测试及 `web/packages/client-wasm/` 下的生成文件和清单。变更工具版本时同步更新锁文件、构建脚本、CI 中的版本和下载校验值。生成文件由 Next.js 分包，服务器必须以 `application/wasm` 提供带内容哈希的资源。

## 调用契约

| 函数 | 输入 | 返回 |
| --- | --- | --- |
| `discover_deployment` | Next 配置的 API、响应状态和公开文档 | 经过筛选的能力、配置来源、电脑目录范围。无法验证时无返回值 |
| `read_deployment_snapshot` | 浏览器收到的同源配置 | 重新验证能力并推导目录范围，忽略响应中的目录提示 |
| `plan_operation` | 类型化操作名、路径参数数组、查询参数 | Cloud 或 Server、传输种类、方法、路径与重试策略 |
| `ComputerList` | 当前读取序号与云端目录或失败状态 | 可见设备、能力与刷新结果。拒绝迟到响应 |
| `personal_action` | Agent 会话操作或受限文件操作 | 目标 SSH 子系统和协议消息 |
| `screen_inventory`、`DisplaySelection` | 屏幕能力、显示器标识、角色与确认消息 | 显示器、并发上限、输入许可 |
| `history_order` | 已校验的非负 JS 安全整数序号 | 稳定排序后的原数组下标，重复序号保留第一条 |
| `history_state` | 规整后的 Server 状态 | 规范化状态，未知值由调用方选择默认值 |
| `tool_cuts` | UTF-8 文本和按升序排列的字节偏移 | 可直接用于 JS 字符串切片的 UTF-16 下标，半个字符向前取整 |
| `stream_plan` | 单个运行的游标、等长的序号和事件类型数组 | 忽略、应用文本、重置或补读快照，遇到补读立即停止 |

Next 在启动目录读取同一份 `packages/client-wasm/client_core_bg.wasm`，通过 `initSync` 初始化服务端实例。独立构建须保留该文件。`scripts/test-deployment-runtime.mjs` 校验模块内容，并使用本地测试服务验证能力接口。实例只处理公开配置，不保存账号状态。

浏览器按登录生命周期持有目录和选屏句柄，释放时调用 `free()`。Web 的长效账号凭据与签名私钥留在浏览器适配器内。操作计划不会向 React 暴露任意网络请求能力。只有上表最后四项纯计算支持兼容回放。模块加载失败时，登录、目录、业务请求和个人会话都停止。`tests/workspace/required-client.test.ts` 验证这一点。

添加新操作时先在仓库根目录的 `client/src/cloud_access/operations.json` 或 `client/src/server_access/operations.json` 登记一个名字，再通过所属模块实现具体动作。运行 `npm run wasm:build` 生成类型和清单。Cloud 在只检出 `web/` 时，也能用生成的 `packages/client-wasm/requests.json` 逐项核对 OpenAPI。浏览器运行时由 Rust 解析操作，界面不读取这份测试数据。`packages/client-wasm/operations.ts` 由生成器维护，修改源表后要随生成文件一并提交。`npm run ssh-wasm:build` 只在 SSH 绑定或传输依赖改变时需要，编译环节还需要支持 wasm32 的 Clang。
