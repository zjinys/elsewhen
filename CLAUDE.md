# 仓库协作指南

本文件由 `AGENTS.md` 链接共享，适用于在本仓库工作的编码助手。

## 实现原则

1. **不保留向后兼容**：修改代码时**不必过多考虑历史兼容性问题**；过时代码、旧接口、旧配置与临时兼容分支直接删除或整体重构，不保留兼容层、不写迁移脚本或回退方案，防止历史包袱堆积。
2. **极简主义**：选择满足当前需求的最简实现，不做预防性抽象，不为假设中的需求增加复杂度。
3. **小步快跑**：先跑通最小端到端版本，再按实际需求迭代；不为臆想的未来拆分当前能工作的架构。
4. **模块化**：组件保持独立，职责单一，关注点分离，依赖关系明确。
5. **不造轮子**：优先使用成熟、持续维护的第三方库，避免自建已有可靠解决方案的基础能力。
6. **先查再写**：动手前检查项目已有实现与依赖（如 `Cargo.toml`、`ui/pubspec.yaml`），优先复用；新增依赖前核实能力、维护状态与适配性，不凭印象引包。
7. **保持代码干净与可维护（架构有远见）**：坚决杜绝堆砌特例、重复逻辑、绕行补丁等“屎山代码”。在当前需求内保证边界清晰、结构整洁、长期可维护；修改一处时顺手清理被替代的旧逻辑，不接受“先凑合、以后再说”的临时拼接，不用未来重写为当前设计问题开脱。
8. **借鉴成熟实践**：设计前先看成熟产品和项目如何解决同类问题，采用经过验证且适合本项目的模式，避免从零发明。

## 项目与入口

Elsewhen 是本地优先的个人事件系统：Rust 核心、SQLite 存储、Flutter UI。原始事件是事实来源，AI 分析与知识整理异步执行。Rust 仅构建桥接库；Flutter 是唯一 GUI，使用单主窗口，不恢复独立 Capture 窗口或旧 CLI。

- `src/storage/`、`migrations/`：存储、迁移、事务、任务队列与同步。
- `src/ai/`：模型渠道、会话、上下文预算和工具。
- `src/knowledge/`、`src/knowledge_background/`、`src/wiki.rs`：知识检索、来源依赖、整理与后台任务。
- `src/api/`：flutter_rust_bridge 业务接口，不暴露原始 SQL。
- `ui/`：Flutter 应用；`src/config.rs` 管理数据目录，可用 `ELSEWHEN_DATA_DIR` 覆盖。

## 必须保持的约束

- 事件通过 `Store::insert_event()` 及既有事件写入入口提交，原文只追加、不可修改；事件与分析/知识任务原子入库。AI 失败不能阻塞记录或丢失原始事件。
- AI 渠道配置以数据库为准。知识整理由后台 worker 驱动，不增加手动触发或重试按钮；队列与运行日志只读。
- 自动整理可发布参考知识；人工编辑、待审/已拒绝建议及已确认规则仍受保护，实质修改须走既有审核。
- 阅读、使用与认可来源是不同状态。生成摘要必须标明生成性质、来源版本和覆盖范围，不能冒充逐字原文或完整阅读。
- 派生内容保留明确的来源依赖；上游变更使直接和间接依赖失效。不得用当前内容推造历史依据，也不得删除来源关系却保留无依据的正文。
- 审核、部分采纳、合并/拆分与撤销绑定原版本和证据；不得给已展示内容换上新 revision/token，缺少依据时不得撤销。
- 自然语言“确认”不直接执行或丢弃待审操作；采用建议不等于执行，也不自动建立永久规则。反馈追加保存并归属原会话。
- 复合本地写入在同一事务中校验依据并保存结果。保留幂等、租约与迟到结果隔离；只恢复过期租约，不盲目重放结果不明的非原子操作。指定联系人 slug 失效时不按姓名偷偷替换。
- 预算核对真实序列化请求，包含工具定义、结果与输出预留；窗口来自渠道配置。时间提示是合成上下文，不能充当事实或改写原始消息。
- **双远端推送隔离**：`corp` 保留完整历史，可直接 `git push corp <分支>`；向 GitHub `origin` 推送**严禁直接运行 `git push origin`（也严禁 `--no-verify` 绕过本地 `pre-push` 钩子）**，必须通过 `./scripts/push-origin.sh --push <分支>`（首次覆盖旧历史加 `--force-with-lease`）清洗并剥离 `docs`、`.claude`、`.pi`、`.workbuddy`、`scout-cf`、`scout` 后再推送。

## 常用命令

首次搭建先读 [构建环境](docs/development/build-environment.md)，安装系统依赖后运行 `./scripts/bootstrap.sh`（仅准备加 `--setup-only`）。日常启动用 `./scripts/elsewhen.sh`，诊断用 `./scripts/debug-run.sh`。

```bash
# 仓库根目录
cargo test --lib <filter>       # 定向回归
cargo test --all-targets        # Rust 完整门禁
cargo build --release          # 桥接库，亦为 CI 门禁
./scripts/regen.sh             # 修改公开 Rust API 后重新生成桥接并构建
./scripts/push-origin.sh --push <branch>  # 剥离仅 corp 保留的目录后推往 origin

# ui/ 目录；始终使用项目固定的 FVM SDK
fvm flutter pub get
fvm flutter run -d linux
fvm flutter analyze
fvm flutter test
```

- 公开 Rust API 变动必须 regen，并确保 Dart/Rust 桥接 hash 一致；APK 构建不会自动 regen。
- Windows 使用相应 `.ps1`，设备参数用 `-Device`；脚本兼容 PowerShell 5.1 并保留 UTF-8 BOM。LLVM/ffigen 排障见构建环境文档，不向共享桥接配置写入本机路径。
- 打包按需查 `Makefile` 和 `scripts/package-*`，无需日常执行。

## 测试与验收

- 自动测试使用临时隔离数据库，不读写个人数据库。Flutter 真实桥接测试通过 `ui/test/support/isolated_bridge.dart` 初始化。
- 先运行受影响模块回归，再按变更范围运行完整门禁；CI 在 Linux、macOS、Windows 执行 Rust 全目标测试和 release 构建。
- Mock、桥接测试和真实模型/App 验收分别记录，不能互相替代；未验证的质量、性能或规模能力不得标为完成。

## UI 与平台注意事项

- 捕获提交不等待网络或 AI；托盘仅隐藏、唤回主窗口。
- `ListTile` 的背景与水波纹需要可见的 `Material` 祖先；优先用 `tileColor`，有色容器内用 `Material` 包裹。
- Android 同步保活仅用于配对/传输窗口，`hold/release` 按持有者配对并保持同步调用；退出时释放，不做永久保活。改服务时核对 Manifest 注册、前台服务权限及 `sync_keep_alive.dart` 生命周期。

## 计划与文档

- 产品主线：[个人认知主循环](docs/roadmap/2026-09-17-personal-cognition-main-loop-roadmap.md)。具体任务以对应 `docs/roadmap/` 路线为准，完成步骤同步勾选并附实现与验收证据；涉及主线时同步主线进度。
- 未完成提案总览：[proposal-backlog](docs/proposal-backlog.md)。提案创建、推进或完成时，同步索引、对应 Note 状态及证据。
- 决策记录沿用 `docs/notes/`；实现细节和历史排障放专题文档，本文件只保留常用规则与入口。

按任务查阅：

- 知识能力与边界：[实现缺口](docs/llm-wiki-implementation-gaps.md)、[真实资料验收](docs/testing/llm-wiki-real-world-testing.md)、[规模与重构](docs/llm-wiki-scale-and-refactoring.md)。
- 对话行为：[体验路线](docs/roadmap/2026-09-30-ai-chat-experience-roadmap.md)、[契约与基线](docs/testing/ai-chat-contract-and-baseline.md)。
