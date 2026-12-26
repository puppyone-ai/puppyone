# PuppyOne Web 聊天核心

[工作台架构](../ARCHITECTURE.md)说明了共享规则、浏览器和 Host 的分工。绑定工程通过 `#[path]` 直接编译 `shared/rust/contracts/src/agent/contract/chat_replay.rs`。独立的 Cargo 工作区和锁文件让原生端无需引入 wasm-bindgen。

## 运行和验证

在 `web/` 目录下运行。普通 Web 开发和部署只需要 Node 22 和仓库中的生成文件。`npm run build` 会先执行 `wasm:check`。

```sh
npm ci
npm run wasm:check
npm run test:unit -- tests/agent/chat-core.test.ts tests/ade/computer-workspace.test.ts
```

`wasm:check` 检查输入源码、锁文件、生成文件的 SHA-256 和二进制格式。独立部署上下文缺少仓库根目录时仅检查 Web 内文件。完整仓库中的 Web CI 还会重新编译并检查生成目录是否产生差异，然后对实际模块运行回放样本和独立服务探测。

## 更改共享逻辑

在完整的 PuppyOne 仓库中修改 Rust 和 TypeScript 兼容实现，从 `web/` 重新生成。构建过程固定使用 Rust 1.97.1 和 wasm-bindgen CLI 0.2.129。已安装对应 CLI 时可以跳过安装，或者用环境变量 `WASM_BINDGEN` 指向可执行文件的绝对路径。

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
| `history_order` | 已校验的非负 JS 安全整数序号 | 稳定排序后的原数组下标，重复序号保留第一条 |
| `history_state` | 规整后的 Host 状态 | 规范化状态，未知值由调用方选择默认值 |
| `tool_cuts` | UTF-8 文本和按升序排列的字节偏移 | 可直接用于 JS 字符串切片的 UTF-16 下标，半个字符向前取整 |
| `stream_plan` | 单个运行的游标、等长的序号和事件类型数组 | 忽略、应用文本、重置或补读快照，遇到补读立即停止 |

浏览器把操作限制在已验证的当前项目和会话。WASM 不持有用户状态。若模块未加载或被浏览器策略阻止，继续使用同步兼容实现。更新接口时需覆盖两种实现，尤其要检查超出 32 位的序号、混合语言、异常帧、重放和取消。
