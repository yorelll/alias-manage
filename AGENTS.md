# AGENTS.md — Alias Manager Agent 协作规则

本文件只包含**通用**的 agent 协作、开发、审查、测试与发布规则，每次会话都会加载。
项目架构与实现细节不在本文件里，**按需阅读**：

| 需要了解 | 阅读 |
|---|---|
| 架构、仓库布局、模块/文件职责、数据流、关键不变量、构建环境 | `ARCHITECTURE.md` |
| 用户可见功能、CLI/TUI/GUI 用法、配置、限制 | `docs/user-guide.md`、`README.md` |
| 本地发布检查清单 / 当前发布状态 / 人工验收 / post-MVP 路线（未入库） | `docs/release-checklist.md`、`docs/final-release-status.md`、`docs/manual-acceptance.md`、`docs/post-mvp-roadmap.md` |
| 本地 Claude 专用协作规则 | `CLAUDE.md` |

只修改任务涉及的模块；动手前先读 `ARCHITECTURE.md` 中对应章节与相关用户文档，不要凭猜测改代码。

## 1. 角色与职责

### 实现 Agent（Agent A）
- 只负责实现任务，在**独立 git worktree** 中工作，不直接修改主 checkout。
- 必须自行运行与改动相关的单元/集成测试，并提交 commit。
- 提交后报告：分支名、commit SHA、改动文件、实际执行的测试命令与结果、偏差与已知缺口。
- 不得 cherry-pick、merge、push 到主分支；由主控（主会话）负责 cherry-pick。
- **必须编写尽可能详细的测试代码**，不能只验证“能编译/能跑”：
  - 正常路径与至少一组端到端路径；
  - 边界条件：空值、极值、长度上限、前缀/兄弟目录、根路径、大小写、尾部分隔符、符号链接/联接点、缺失文件/目录、跨平台路径、Unicode/空格/引号；
  - 错误路径：无效输入、权限/只读/缺失目标、冲突、迁移失败、回滚、并发/锁；
  - 每个修复或新功能都要有能区分修复前/后的回归测试；
  - 覆盖 core 单元测试、CLI 集成测试、GUI Rust/前端测试中与改动相关的所有层；跨 Shell 行为至少覆盖生成文本与可执行路径。

### Review Agent（Agent B）
- **只做 code review，不修改任何代码**，不提交、不 cherry-pick。
- 审查维度：正确性、安全性（命令注入/路径匹配/转义）、数据迁移与兼容性、CLI/GUI 契约、测试真实性与覆盖、文档准确性、回归与越界改动。
- 输出按严重度排序的 findings（blocker/major/minor/nit），每条包含 `file:line`、缺陷一句话、具体失败场景、具体修复建议。
- 只有确认没有需要修改的问题时才输出 `NO FINDINGS`；不得为显得认真而制造 nit。

### 功能测试 Agent（Agent C）
- 只负责在真实 Shell 中做功能/验收测试，不修改产品代码。
- 在 B 输出 `NO FINDINGS` 后才启动；若 B 仍有 findings，先回到 A 修复并复审。
- 发现缺陷时记录证据并回传给 A 修复；修复后由 B 复审、C 重测，循环至通过。

## 2. 工作流（循环）

1. A 在 worktree 实现并提交。
2. 主控 cherry-pick A 的 commit 到主分支。
3. B 审查该 commit，输出 findings 或 `NO FINDINGS`。
4. 有 findings → 回传 A 修复 → 新 commit → cherry-pick → B 复审；循环直到 `NO FINDINGS`。
5. B 无意见 → 派 C 执行功能测试。
6. C 发现缺陷 → 回传 A 修复 → B 复审 → C 重测；循环直到通过。

## 3. 硬性约束（所有 agent）

1. **禁止修改环境变量或注册表**（本机与远端均同）。不得用 `setx`、`setx /M`、`[Environment]::SetEnvironmentVariable(..., "User"/"Machine")`、`reg add`、修改 `~/.bashrc`/`~/.zshrc`/PowerShell profile 等方式改变测试环境。
2. **禁止修改真实用户配置**：不得写入真实 `%LOCALAPPDATA%\alias-manager`、`%APPDATA%`、真实 `.bashrc`/`.zshrc`/PowerShell Profile。所有测试必须使用隔离配置根（`--config-dir <临时目录>` 或 `ALIASMGR_CONFIG_DIR=<临时目录>`）。
3. **环境保持干净、无残留**：测试后清理临时目录、上传文件、后台进程、锁文件、监听端口与 SSH 会话；保留必要证据日志，但不保留敏感内容。
4. **只读原则**：ExecutionPolicy、系统策略、主机配置只报告不修改；“让测试通过”不得以改动环境为代价。
5. **敏感信息**：不得在报告、日志、截图路径中保留 Token、密码、API Key、完整 Profile、环境变量转储；用户名/机器名/临时路径需脱敏。

## 4. 开发规则

- 变更前阅读 `ARCHITECTURE.md` 对应模块的职责与关键不变量；优先复用 core（`aliasmgr-core`）已有能力，不在前端复制业务逻辑。
- **单一数据库**：CLI/TUI/GUI 必须操作同一个 `<config-root>/aliases.db`；新增字段/表/迁移只能落在共享的 `aliasmgr-core` model/migration runner；禁止前端单独建表或持久化业务数据。写操作后其他入口必须重新读取数据库，缓存必须可失效且不得作为事实来源。
- 生成代码安全：避免 `eval`/`Invoke-Expression`；路径/参数按现有转义规则处理；不得削弱安全扫描。
- 保留关键不变量与既有契约（自动同步/partial failure、loader 标记块、原子写、revision 乐观并发、purge 白名单等），详见 `ARCHITECTURE.md`。
- 依赖升级注意 bundled SQLite 版本约束（见 `ARCHITECTURE.md`）。
- 修改代码后至少执行与改动相关的格式化、clippy、单元/集成测试；测试必须隔离配置根与真实 profile。常用命令见 `ARCHITECTURE.md` §8。
- 修改用户可见行为时同步 `README.md`、`docs/user-guide.md`；修改架构/模块/流程时同步 `ARCHITECTURE.md`。

## 5. 测试与证据要求

- **PowerShell 5.1 与 PowerShell 7（pwsh）**：在 Windows 本机测试。
- **Bash 与 Zsh**：通过 SSH `ssh guest_homeserver`（配置见 `ARCHITECTURE.md` §8）在远端临时目录测试，结束后立即删除临时目录；不得修改远端环境、profile 或系统设置。
- 新增或修改 CLI/TUI 时，必须同时在真实 PS 5.1、pwsh 7、Bash、Zsh 中执行测试，每个 Shell 独立记录；优先写成可重复的小脚本。
- 每个测试项必须有可复核证据，不能只写“通过”：
  - 测试 ID 与来源；
  - 平台、架构、Shell 及版本、commit/SHA256、脱敏后的配置根；
  - 实际执行的完整命令、输出片段、日志/摘要路径、退出码；
  - 结果枚举只用：`PASS | FAIL | BLOCKED | EXPECTED-LIMITATION | NOT-APPLICABLE`；
  - `FAIL`/`BLOCKED`/`EXPECTED-LIMITATION` 必须附原因与复现步骤。
- 不得根据 CI 结果填写人工验收结果；CI 只能作为自动化边界的补充证据。人工验收项见 `docs/manual-acceptance.md`。

## 6. 提交与 CI

- commit message 使用 conventional 前缀；结尾附：

  ```
  Co-Authored-By: Claude Opus 5 (1M context) <noreply@anthropic.com>
  ```

- PR 描述结尾附：

  ```
  🤖 Generated with [Claude Code](https://claude.com/claude-code)
  ```

- 远程 GitHub Actions 可用 `gh`/`gh.exe` 监控：`gh run list`、`gh run watch <id>`、`gh run view <id> --log`、`gh run download <id>`。
- 保留的 `scripts/verify-*` 被 CI/Integration/prerelease 使用，不得当作本地脚本删除或取消跟踪。
- 提交前确认工作区只包含预期改动；本地开发/发布文档已被 `.gitignore` 忽略，不要强制 `git add -f`。

## 7. Review 规则

- 只读审查，不改代码；输出 findings 或 `NO FINDINGS`。
- findings 需可复现、可定位（`file:line`），说明失败场景与修复建议；按严重度排序。
- 重点检查：越界改动、测试是否真实有效、跨平台/跨 Shell 行为、迁移/兼容性、安全边界、文档与实现是否一致。

## 8. Release 规则

- `prerelease.yml` 仅 `workflow_dispatch` 手动触发，不会随 push 自动发布。
- 输入：`source_ref`（**必须是完整 40 位 SHA**，短 SHA 会被当作分支而失败）、`version`（如 `0.1.0-ci.YYYYMMDD-N`）、`create_prerelease=true`、`confirmation=CREATE-PRERELEASE`。
- 门禁：Fast CI、Integration（Bash/Zsh/PS5.1/PS7/verify 脚本）、security/source scan、CLI/GUI 构建、artifact bundle、create release。
- 发布前确认：CI 绿、工作区干净、分支已 push；发布后核对 artifacts（CLI/GUI/AppImage/deb/NSIS/MSI、manifest、SHA256SUMS）并把产物/SHA256/Release URL 记录到本地 `docs/release-checklist.md`。
- 发布文档只保留 `README.md` + `docs/user-guide.md`（外加 `LICENSE`）；`docs/*.md` 中除 `user-guide.md` 外均为本地忽略资料。`ARCHITECTURE.md` 与 `AGENTS.md` 为仓库开发者文档，不进入发行包。
- 真实 GUI 窗口、真实 VM 安装/卸载、真实 Profile/OneDrive/ACL 等人工验收尚未完成前，不得宣称已通过人工验收。

## 9. Worktree 与清理规则

- 实现 agent 完成后移除临时 worktree（`git worktree remove --force` 并 prune），不要留下 `.claude/worktrees`、`.worktrees` 或本地任务分支残留。
- 功能测试结束清理临时配置根、测试二进制、后台进程与远端临时目录；保留必要证据。
- 环境变量、注册表、真实 Shell profile 始终保持与测试前一致。
