# Alias Manager 用户指南

本文面向使用 Alias Manager 的最终用户，覆盖安装、首次 Shell 集成、CLI/TUI/GUI 使用、配置、导入导出、限行、语言、卸载、安全边界与故障排查。构建与开发细节不在本文范围内。

## 1. 简介与支持平台

Alias Manager 统一管理以下 Shell 的别名：

- Bash（Linux、Git Bash）
- Zsh（Linux、MSYS2/Cygwin）
- Windows PowerShell 5.1
- PowerShell 7（pwsh）

支持 Linux 与 Windows。三个入口共用同一份配置与 SQLite 数据库：

- **CLI**：`aliasmgr` 命令，适合脚本与精确操作。
- **TUI**：`aliasmgr tui`，终端内的管理界面。
- **GUI**：Tauri 2 桌面应用（预发布）。

数据流：

1. 别名写入 `<config-root>/aliases.db`（唯一事实来源）。
2. 保存后（`runtime.auto_sync = true`，默认）自动生成 `<config-root>/generated/*` 文件。
3. 各 Shell 的 RC/Profile 中有一个带 `# >>> Alias Manager >>>` / `# <<< Alias Manager <<<` 标记的 loader 块，用于加载生成文件。
4. 已打开的 Shell 需要手动 `reload`（Bash/Zsh `source '...sh'`，PowerShell `. '...ps1'`）或重新打开终端；新终端通过 loader 自动加载。

## 2. 安装

### 2.1 下载预发布构建

从 GitHub Releases 的 `v*-prerelease` 页面下载：

| 平台 | 文件 |
|---|---|
| Linux CLI | `aliasmgr-linux-x86_64-<version>` |
| Windows CLI | `aliasmgr-windows-x86_64-<version>.exe` |
| Windows GUI 安装器 | `aliasmgr-windows-x86_64-<version>-setup.exe`（NSIS）、`aliasmgr-windows-x86_64-<version>.msi` |
| Linux GUI | `aliasmgr-linux-x86_64-<version>.AppImage`、`.deb` |

同时提供 `SHA256SUMS` 与 `manifest.json`。下载后先校验 SHA256。当前产物未签名。

- Linux CLI：将 `aliasmgr-linux-x86_64-<version>` 放到 `PATH` 中并 `chmod +x`。
- Windows CLI：将 `.exe` 放到 `PATH` 中，或使用完整路径运行。
- GUI：Windows 需 WebView2 Runtime；Linux GUI 需 WebKitGTK 4.1 等依赖（`.deb` 会声明依赖）。

### 2.2 从源码构建

需要 Rust stable（版本见 `rust-toolchain.toml`）。Windows 下 `rusqlite` 使用 bundled SQLite，需要 MinGW-w64 `gcc` 在 `PATH` 中（Git Bash 可 `export PATH="/d/mingw64/bin:$PATH"`）。

```bash
cargo build --release -p aliasmgr-cli                    # 含 TUI
cargo build --release -p aliasmgr-cli --no-default-features  # 纯 CLI，不链接 TUI 依赖
```

产物为 `target/release/aliasmgr`（Linux）或 `target/release/aliasmgr.exe`（Windows）。`--no-default-features` 下 `aliasmgr tui` 会提示未编译 TUI 支持并退出（退出码 1）；交互式 `doctor` 会回退为逐行提示。

GUI 构建（需要 Node.js 18+ 与平台 Tauri 原生依赖）：

```bash
cd crates/aliasmgr-gui/ui
npm ci
npm run build
cd ../..
cargo build --release --manifest-path crates/aliasmgr-gui/src-tauri/Cargo.toml
```

Windows 安装包可用 `cargo tauri build --bundles nsis,msi` 构建，会带入卸载钩子（见第 9 节）。

## 3. 首次使用与 Shell 集成

首次使用需要告诉 Alias Manager 在哪些 Shell 中启用别名。**没有 `setup` 命令**；使用交互式 `aliasmgr doctor`、TUI 首次引导或 GUI 首次引导。

### 3.1 CLI：交互式 `doctor`

在交互式终端运行：

```bash
aliasmgr doctor
```

- 列出全部四个 Shell（即使未检测到），显示 detected/path/version/WSL/loader 状态。
- `↑/↓` 选择，`Space` 勾选，`Enter` 预览/应用，`r` 重新检测，`q` 退出。
- 检测完成后自动刷新；版本探测有约 2 秒超时。
- 勾选已检测到的 Shell：预览 profile/RC 路径与标记块，确认后启用 + 安装 loader + 同步一次，并显示 reload 命令。
- 勾选未检测到的 Shell：选择 1) 安装并加入 PATH 后重启；2) 填写绝对 executable 与 profile/RC 路径（前导 `~/` 或 `~\` 会展开，相对路径被拒绝）；3) 取消。
- WSL 的 `bash.exe` 会标记为 WSL：不会写入 Windows profile；可在 WSL 发行版内运行 `doctor`，或手动填写原生 Windows executable/profile（例如 Git Bash）。
- 非 TTY（脚本/CI）时 `doctor` 保持文本/JSON 输出，不进入交互模式：`aliasmgr doctor --format json`。
- 本地旧版本升级后 `shells.enabled` 默认为空：`add`/`update` 会以退出码 12 拒绝，直到运行一次 `doctor` 完成启用；这是有意为之，不会自动启用。

非交互启用/安装：

```bash
aliasmgr shell enable bash          # 仅写启用意图
aliasmgr shell install bash         # 安装 loader；成功后自动启用
aliasmgr shell disable bash
aliasmgr shell uninstall bash       # 移除 loader；成功后自动禁用
aliasmgr shell detect
```

`shell enable/disable` 幂等；未知 Shell 返回退出码 12。`shell install` 先写 loader 再启用，失败不会写入启用意图；若启用写入失败（例如配置根不可写），会回滚 profile 与本次安装产生的备份，不留下部分写入。`shell uninstall` 先移除 loader 再禁用，失败保留启用状态。

### 3.2 GUI 首次引导与后续启动

- 配置根没有 `config.toml` 时，GUI 首次启动以 **onboarding 模态对话框**（“Welcome to Alias Manager / 欢迎使用 Alias Manager”）引导完成 Shell 集成，不再占用业务页面：步骤为 Choose shells（选择 Shell）→ Review & apply（检查并应用）→ Done（完成）。
- 每个 Shell 一行：图标、名称、Detected / Not detected 徽章与开关；目标文件（如 `~/.bashrc`，主目录路径缩写为 `~/...`）作为一行副信息，可执行文件/版本/loader 目标收在可展开的 Details（详情）里；未检测到的 Shell 只在徽章显示一次状态（不再重复一行 “Not detected”）；未检测到或需要路径的 Shell 在选择后显示可执行文件与 Profile 路径输入。
- 默认只勾选已启用或已有有效 loader 的 Shell；确认后才写入 `shells.enabled`。可 Skip for now 跳过，不阻塞进入主界面；后续只显示紧凑的“尚未配置”提示（单行提示 + Set up shells 按钮 + 关闭）。
- 后续启动只检查已启用 Shell 的 executable/loader；失效时显示一条合并的非阻塞提示（同屏最多一条，列出受影响的 Shell），提供“重新启用”（批量重新启用）/“禁用（持久化）”（关闭这些 Shell 的集成并记录 `shells.seen`，直到 Shell 变化前不再提示）/“暂时忽略（仅本次会话）”/关闭 ✕（仅本次会话）。横幅文案会说明“暂时忽略”只在本次运行隐藏提示，而“禁用”会持久关闭 Shell 集成。
- 新检测到但未启用的 Shell 会提示一次；选择“不再提示”会记住当前 executable（`shells.seen`），同一安装不重复提示，路径变化后才会再次提示（提示文案会说明该语义，与“暂时忽略”区分）。
- 左下角页脚状态与横幅/健康状态同源：一切正常为 “Shells ready / Shell 就绪”；存在失效集成时显示问题数量（如 “1 issue / 1 个问题”）；没有任何已启用 Shell 时显示 “Not configured / 未配置”。
- 卸载成功后（应用内卸载会同时清空 `shells.enabled`），界面回到“未配置 Shell 集成”状态，不再显示 “Shell integration needs attention” 警告。
- 设置页 **Shell integration** 区块为每个 Shell 提供卡片：启用开关、加载器状态徽章（Loader installed / Loader missing / Needs repair / Not detected）、一行目标文件；次级操作（Update setup、Install/Repair loader、Remove loader）收在卡片右侧的 `⋯` 菜单中，安装/修复/移除前显示影响预览与确认对话框；路径覆盖编辑器仍支持 Preview/Apply 与就地校验。

### 3.3 TUI 首次引导与后续启动

- 新配置启动 `aliasmgr tui` 时打开 Shell 集成界面；`Space` 勾选、`Enter` 预览、`r` 重新检测、`q` 跳过。嵌入主 TUI 时只使用底部单一键栏与状态行（按子模式显示列表 / 路径输入 / 选项 / 确认 / 结果键位），标题显示列表位置 `[i/N]`，80x24 下四个 Shell 与 loader 目标均可见；独立 `aliasmgr doctor` 交互屏保留自己的 Keys/Status 面板。路径输入使用完整单行编辑（光标移动、Home/End、Delete、中间插入、粘贴与 Ctrl 编辑键）。
- 后续启动只探测已启用 Shell；失效或新检测到 Shell 时显示一次性模态提示（`Enter` 修复/启用、`i` 仅本次忽略、`d` 持久化禁用/忽略）。
- 设置页 `S` → `shells.enabled` 提供 Shell 面板：启用/禁用、重新检测、路径覆盖、清除默认，以及 `i` 安装/修复 loader、`u` 移除 loader（均有影响确认模态框）。

### 3.4 保存即完成（auto-sync）与预检

- `config.toml`：

```toml
[runtime]
auto_sync = true
language = "en"

[shells]
enabled = ["powershell5", "powershell7"]   # 稳定拼写：bash|zsh|powershell5|powershell7

[shells.executables]                       # 可选：非标准安装路径
powershell7 = "C:\\Program Files\\PowerShell\\7\\pwsh.exe"
```

- CLI 的 `add`/`update`/`remove`/`rename`/`enable`/`disable` 成功后自动同步受影响的 Shell；`import --yes` 成功后同步一次。`--no-sync` 跳过本次；`runtime.auto_sync = false` 全局关闭。
- 同步部分失败：数据库已保存，命令以 `PartialSync`（退出码 10）返回并列出失败 Shell；TUI/GUI 显示每个 Shell 结果与 reload 命令。
- CLI 保存前检查目标 Shell：未启用或 loader 无效时拒绝（退出码 12）并提示 `aliasmgr doctor`；`--allow-missing-loader` 可显式保存并警告（该 Shell 暂不生效）。`--no-sync` 仍检查启用但跳过 loader 检查。
- TUI/GUI 同样严格拦截并保留草稿，不提供 `--allow-missing-loader`。
- loader 缺失不阻止同步，但会提示“新终端不会自动加载”；TUI/GUI 的结果/警告会说明。
- Alias Manager 不会自动 reload 已打开的终端，也不会自动重启 Shell。

### 3.5 重载（reload）

保存/同步后，当前已打开的 Shell 需要重新读取生成文件：

```bash
# Bash / Zsh
source '<config-root>/generated/bash.sh'
source '<config-root>/generated/zsh.sh'

# PowerShell 7
. '<config-root>\generated\powershell7.ps1'

# Windows PowerShell 5.1
. '<config-root>\generated\powershell5.ps1'
```

PowerShell 开头的 `.` 是 **点源（dot-source）运算符**，不是逗号。`aliasmgr reload --print --shell bash` 可输出对应当前配置根的命令。新终端/新 Shell 会通过 loader 自动加载，通常无需手动 reload。

## 4. CLI 使用

### 4.1 全局选项

除下文说明的 `--format` 例外外，全局选项必须写在子命令之前：`aliasmgr --config-dir /tmp/cfg tui`。

| 选项 | 说明 |
|---|---|
| `--config-dir <PATH>` | 显式配置根，优先级最高 |
| `--format table\|json` | `list`/`find` 输出格式（默认 `table`） |
| `--quiet` | 抑制成功时的 stdout |
| `--no-color`、`--verbose` | 预留兼容项，当前无效果 |

`--format table|json` 对 `list` 和 `find` 可写在子命令之前，也可写在子命令之后（如 `aliasmgr list --format json`、`aliasmgr find <QUERY> --format json`）；两处同时出现时以子命令后的值为准。其余子命令不支持在子命令后追加 `--format`（`doctor --format` 是 `doctor` 自己的选项，见第 4.5 节）。

`get` 固定输出 Rust debug 表示，忽略 `--format`。敏感环境变量键（`PASSWORD`/`TOKEN`/`SECRET`/`API_KEY`/`APIKEY`，不区分大小写，按子串匹配）的值以 `***` 掩码输出，非敏感值（如 `FOO=bar`）原样保留；`--heartbeat` 等不存在。

### 4.2 别名管理

```bash
aliasmgr add <NAME> --exec <PROGRAM> [选项]
aliasmgr update <NAME> [选项]
aliasmgr remove <NAME> [--yes]
aliasmgr rename <OLD> <NEW>
aliasmgr get <NAME>
aliasmgr list [--sort FIELD] [--desc] [--limit N] [--tag TAG]...
aliasmgr find <QUERY> [--fuzzy] [--field FIELD] [--limit N] [--tag TAG]...
aliasmgr enable <NAME>
aliasmgr disable <NAME>
```

`add` 常用选项：

| 选项 | 说明 |
|---|---|
| `--exec <PROGRAM>` | 目标程序或命令（必填） |
| `--arg <VALUE>` | 固定参数，可重复；每个参数是一个 argv 元素。允许以 `-` 开头（`--arg --oneline`）；与后续 flag 混淆时用 `--arg=<value>` 或把其他 flag 放前面 |
| `--shell <SHELL>` | 目标 Shell：`bash`、`zsh`、`powershell5`、`powershell7`，可重复；省略默认仅 `bash` |
| `--cwd <PATH>` | 运行时工作目录（不改变调用者 Shell 的当前目录）；必须为绝对路径。保存/导入时会修剪首尾空白，并把开头的 `~` 展开为主目录（`~user` 不支持并被拒绝；渲染生成文件时也会对旧记录做同样兜底，因为生成包装器用单引号引用目录、不会依赖 Shell 自行展开 `~`）。仅当 `runtime.allow_relative_paths = true` 时才接受相对路径；GUI、CLI、TUI 与导入入口共用同一规则 |
| `--env KEY=VALUE` | 运行时环境变量，可重复；敏感值不会被导出 |
| `--tag <TAG>` | 标签，可重复（过滤时为 AND） |
| `--description <TEXT>` | 描述/备注；`update --description ""` 清空 |
| `--no-pass-args` | 不透传用户参数（默认透传）；`update` 可用 `--pass-args`/`--no-pass-args` |
| `--target-type <TYPE>` | `native_executable`（默认）、`python_script`、`powershell_script`、`batch`、`shell_script`、`java_jar`、`cmdlet`、`change_directory`。只是分类/校验元数据，不会自动添加解释器 |
| `--path-mode <MODE>` | `absolute`（默认）或 `relative_to_working_directory` |
| `--restrict <MODE>` | `whitelist` 或 `blacklist`；需配合至少一个 `--restrict-path` |
| `--restrict-path <PATH>` | 限行目录，可重复，必须是当前平台的绝对路径 |
| `--no-sync` | 本次保存不自动同步 |
| `--allow-missing-loader` | 跳过 loader 预检并警告（仅 CLI） |

`update` 只修改显式提供的字段；`--arg`/`--shell`/`--tag` 整体替换，`--env` 合并键，`--cwd` 替换。`update` 额外支持 `--clear-restriction`（与 `--restrict`/`--restrict-path` 互斥）；`add` 不接受该 flag（退出码 2）。`--restrict` 单独使用改变模式保留路径；`--restrict-path` 单独使用替换路径保留模式；记录原本没有限制时报错。

`list` 排序字段：`name`（默认）、`updated_at`、`created_at`、`target_type`、`enabled`；`--tag` 多个为 AND。`find --field`：`all`（默认，同时搜索名称、目标、描述、标签、Shell 与目标类型）、`name`、`target`、`description`、`tags`、`shells`、`target_type`；名称命中优先于字段命中。非 `--fuzzy` 时字段值为精确匹配或子串匹配，`--fuzzy` 额外启用子序列匹配（名称与各字段）。`target_type` 与 Shell 名同时接受 CLI/配置拼写（如 `python_script`、`powershell5`、`posix_sh`）、JSON serde 拼写（如 `power_shell5`、`power_shell_script`）以及去下划线/空格写法（如 `pythonscript`、`posixsh`）。

`remove` 在非交互环境需要 `--yes`（否则退出码 14）；会为每个绑定的 Shell 写入 tombstone，下一轮同步清理生成定义。

### 4.3 目标类型语义

| 目标类型 | 运行时行为 |
|---|---|
| `native_executable` | 直接执行 `executable` |
| `python_script` | 直接执行 `executable`，**不会**自动加 `python` |
| `powershell_script` | 直接执行 `executable` |
| `shell_script` | 直接执行 `executable` |
| `java_jar` | 直接执行 `executable` |
| `cmdlet` | 直接执行 `executable` |
| `batch` | 直接执行，并额外拒绝 `% ! & \| ^ < >` |
| `change_directory` | 生成 `cd`，不执行程序 |

因此运行 `python test.py` 应写：

```bash
aliasmgr add ptest --exec python --arg test.py --shell powershell7
```

而不是把 `python test.py` 整个放进 `--exec`（会被当作一个名为 `python test.py` 的程序）。类型区分用于分类、校验与 `batch`/`change_directory` 的特殊行为；不会自动猜测解释器。

### 4.4 限行（执行目录限制）

- 白名单：仅当调用时当前工作目录位于配置目录之一（含子目录）时允许；否则拒绝。
- 黑名单：调用时当前工作目录位于配置目录之一时拒绝；否则允许。
- 匹配按路径组件边界（`/home/user` 不匹配 `/home/user2`）；根目录 `/` 或盘符根匹配所有目录。
- 当前目录与配置目录会解析为真实路径（Bash/Zsh `pwd -P`、PowerShell 符号链接/联接点解析）；不存在的配置目录在运行时被跳过（只含失效目录的白名单会拒绝执行）。
- 拒绝时向 stderr 输出一行原因并以非零状态返回；PowerShell 还会让 `$?` 为 false、`$LASTEXITCODE = 1`，`&&` 不会继续。
- `add --restrict whitelist --restrict-path /srv/project`；`update --clear-restriction` 清除。
- 限行是**防护栏不是沙箱**：只检查调用时的 cwd；命令本身仍可切换目录或访问绝对路径；直接按路径调用生成文件或修改生成文件可绕过。详见第 10 节。

### 4.5 同步、预览、诊断、重载

```bash
aliasmgr sync [--dry-run]
aliasmgr reload [--print] [--shell <SHELL>]
aliasmgr doctor [--format json|table]
```

- `sync` 生成/更新每个被引用 Shell 的生成文件；`--dry-run` 不写任何东西。部分 Shell 失败返回退出码 10。
- `reload --print --shell bash` 输出 `source '...'`；PowerShell 输出 `. '...'`。
- `doctor` 检查数据库、生成文件/checksum、过期状态、同步错误、loader 安装与文件系统可靠性；不自动修复。交互式 TTY 下进入 Shell 集成界面，否则输出文本/JSON。
- `shell detect` 除进程检测结果外，还列出每个 Shell 生效的可执行文件解析结果（含 `shells.executables.*` 覆盖）；覆盖路径不存在或不可执行时明确标注原因。
- `shells.executables.*` 覆盖对检测是权威的：被覆盖的路径缺失或不可执行时该 Shell 视为未检测到，`doctor` 输出 `executable_override_missing` / `executable_override_not_executable` 告警（含 `shells.executables.<shell>` 提示与修正建议）。
- 之前写入过 loader 的旧 Profile 路径记录在 `shells.previous_profiles`（清除或更改路径覆盖时自动记录）；若旧位置仍有标记块，`doctor` 输出 `legacy_loader_block` 告警，`uninstall` 会一并移除并备份。

### 4.6 导入/导出

```bash
aliasmgr export <FILE>                 # .toml 用 TOML，否则 JSON
aliasmgr import <FILE> [--yes] [--no-sync]
```

- 同一 JSON/TOML 信封（`format_version`、`exported_at`、`exported_by_version`、`aliases`）可在 Bash/Zsh/PowerShell 5.1/7 间迁移；每条记录带 `shells`。
- 导出前删除环境变量名包含 `PASSWORD`、`TOKEN`、`SECRET`、`API_KEY`、`APIKEY`（不区分大小写）的项；导入同样过滤并告警。
- 不带 `--yes` 只预览并报告 `imported/skipped/unsupported/warnings`，不写库；`--yes` 原子写入。
- 冲突默认 `Ask`（跳过）；记录名冲突、PowerShell 大小写折叠冲突、相对路径目标、非法记录会跳过并给出警告（预览行显示与 CLI 同源的具体原因，例如 `invalid alias name: 'bad name!'`）。
- 未知/不支持的字段不会被静默丢弃：每条记录的未知字段都会单独告警（`unknown field ignored: ...`）；安全敏感的 `raw_shell_command` 字段被显式忽略并告警“不会导入原始 Shell 命令”（不会被采纳为普通别名）。
- `advanced_shell_mode: true` 或 `target_type = raw_shell_command` 的记录仍整条跳过（`unsupported`），同时为每条记录给出原因（`unsupported record skipped: <name> (advanced_shell_mode is not supported)` / `(raw shell commands are not supported)`）。
- 导出文件缺少 `record_checksum` 或记录不符合格式时，CLI/导入对话框给出可读错误（`not a valid Alias Manager export: record #N (<name>): missing field ...; record checksum missing ...`），不再出现 “expected a sequence” 一类的误导性序列化错误。
- 跨平台目标：在非 Windows 主机上，目标是 Windows 盘符或 UNC 绝对路径（如 `C:\Tools\app.exe`）的记录会在导入预览中跳过并告警（`target path cannot run on this platform`），避免确认后所有 Shell 同步失败；POSIX 主机上的 POSIX 目标不受影响。
- 跨平台限制：目标记录若带当前平台不支持的绝对限行路径，整条记录会被跳过（fail-closed），不会去掉限制后导入；Windows 绝对目标路径在非 Windows 主机上同样整条跳过并告警。
- 工作目录策略同样作用于导入：`runtime.allow_relative_paths` 关闭（默认）时，`working_directory` 为相对路径的记录整条跳过并告警（`relative working directory requires allow_relative_paths: <name>`）；开启后导入并保留相对路径（修剪首尾空白）。含 `~`/首尾空白的绝对工作目录在导入时统一规范化后再入库。旧数据中遗留的相对工作目录仍可 disable/enable/sync（GUI 行内启停与 CLI/TUI 一样只切换 enabled，不重新校验工作目录），但 update 或 GUI/TUI 编辑保存会被拦截，直到开启 Allow relative paths 或改为绝对路径。
- `import --yes` 成功后按 `runtime.auto_sync` 同步一次；`--no-sync` 跳过。

### 4.7 语言

```bash
aliasmgr language              # 显示当前模式
aliasmgr language en|zh        # 设置并原子保存到共享 config.toml
```

默认 `en`；旧配置缺少 `language` 也按 `en` 解释，不支持的值读取时归一为 `en`。CLI 的 `--help`、`help <COMMAND>`（含默认值/可选值说明）、用户消息和 CLI 生成错误跟随当前模式；解析前会预读 `--config-dir`/`ALIASMGR_CONFIG_DIR`，配置损坏/缺失时回退英文。非法值退出码 2。CLI/TUI/GUI 共用同一模式，语言包可各自实现。

### 4.8 卸载

```bash
aliasmgr uninstall [--retain | --purge-aliases] [--yes]
```

- `--retain`（默认）：移除 loader 标记块，保留 `aliases.db`、`aliases.db.open.lock`、`generated/`、`operation.journal`、备份与 `config.toml`。
- `--purge-aliases`：额外删除 `generated/bash.sh`、`zsh.sh`、`powershell5.ps1`、`powershell7.ps1`、`aliases.db`、`aliases.db.open.lock`、`operation.journal`；保留备份、`config.toml` 与所有用户目标文件。
- 两者互斥；purge 非交互缺少 `--yes` 返回 14。畸形/不可读 profile 会阻止并在写入前中止；正常清理前会备份。
- 配置回写失败：若 `config.toml` 存在但不可读（权限/ACL 拒绝、路径被目录占用等）或写回失败（例如只读），profile 加载器块（purge 时还包括受管数据文件）已按计划清理，但 `shells.enabled` 未清空——CLI 返回非零（退出码 13，stderr 含 `config_update_failed`）。`config.toml` 不存在、无法解析或包含非 UTF-8 字节时按畸形配置处理：文件保持原样、其余清理照常执行并返回 0（best-effort）。
- 完整语义见第 9 节。

### 4.9 退出码

| 码 | 含义 |
|---:|---|
| 0 | 成功 |
| 1 | 配置/未分类错误（含不支持 Shell、非法 KEY=VALUE、非 TTY 启动 TUI、TUI 未编译） |
| 2 | 用法错误（clap：未知参数、冲突 flag、非法值） |
| 3 | 名称/定义冲突（含 PowerShell 大小写折叠、保留名） |
| 4 | 未找到别名 |
| 5 | 校验失败（非法名称、参数模板、限行路径等） |
| 6 | 不安全/缺失目标（含 loader 路径 unsafe） |
| 7 | 权限问题（保留映射） |
| 8 | 锁超时 |
| 9 | 语法检查失败（core；当前 CLI 同步通常表现为 10） |
| 10 | 部分同步失败（同步或保存后 auto-sync 失败；DB 已提交） |
| 11 | 回滚失败（保留） |
| 12 | 不支持环境（schema 过新、Shell 未安装/未启用/loader 未就绪） |
| 13 | 存储错误（checksum、SQLite、序列化、I/O、不可靠文件系统） |
| 14 | 非交互需要 `--yes` 确认 |

安装版 GUI helper（`aliasmgr-gui.exe --uninstall ...`）复用核心错误码，并额外用 2 表示参数错误、12 表示拒绝 SYSTEM/其他用户 profile 上下文或环境推导的相对配置根。

## 5. TUI 使用

启动：

```bash
aliasmgr tui
aliasmgr --config-dir /tmp/aliasmgr-demo tui
```

需要 stdin/stdout 都是交互式 TTY；管道/CI 会立即报错（退出码 1），不会进入 raw mode。最小可用尺寸 80x24；≥120 列显示列表+详情双栏（`Tab`/`Enter` 切换列表/详情焦点，详情焦点 `Tab`/`Enter`/`Esc` 返回列表；宽屏会清除单栏详情状态，缩回窄屏后显示列表）；80–119 列单栏（`Enter` 或 `Tab` 打开详情并聚焦详情，详情中 `Tab`/`Esc`/`Enter` 返回列表）；窗口缩放后按新布局校准焦点；更小只接受 `q`/`Ctrl+C` 并显示“终端太小”。

TUI 是面向交互式终端的全屏界面（alternate screen、raw mode、键盘操作，不捕获鼠标以保留终端文本选择）：屏幕阅读器、线性/纯文本阅读、脚本与自动化请使用 CLI 命令（如 `aliasmgr list --format json`、`aliasmgr find <QUERY> --format json`、`aliasmgr get <NAME>`、`aliasmgr doctor --format json`、`aliasmgr sync --dry-run`、`aliasmgr export`/`import` 等，见第 4 节）；TUI 不提供内嵌的线性/plain 模式。`TERM=dumb` 时降级为无颜色与 ASCII 边框/分隔符（`—`/`–` 折叠为 `-`），但仍使用 alternate screen 与 raw mode；若终端不支持这些序列请改用 CLI。正常退出、初始化失败及同线程 panic 会恢复终端（离开 alternate screen、关闭 bracketed paste、显示光标）；外部强制终止（如 Unix SIGTERM/SIGHUP、控制台关闭或断电）不保证恢复，可能需手动执行 `reset` 或重开终端。独立 `aliasmgr doctor` 交互屏遵循同一 80x24 最小尺寸提示（只接受 `q`/`Ctrl+C`），且与主 TUI 一样只响应 Press/Repeat 按键（忽略 Release），同时保留自己的 Keys/Status 面板。

### 5.1 浏览与常用键

- `↑/↓` 或 `j/k` 移动；`PgUp/PgDn`、`Home/End` 或 `g/G`；`Enter` 详情；`/` 搜索；`F` 模糊搜索
- `n` 新建；`e` 编辑；`r` 重命名；`Space` 启用/禁用；`d` 删除（确认）；`s` 同步；`p` 按别名预览（`f` 切换整 Shell 文件回退）；`D` Doctor
- `t` 标签 facet（显示每个标签数量，`Space`/`x` 多选、`c` 清除、`Enter` 应用；多标签为 AND，与 CLI `--tag` 一致）
- `o` 切换排序字段（`name`/`updated_at`/`created_at`/`target_type`/`enabled`），`O` 切换升降序
- `v` 批量模式：`Space` 标记/取消、`a` 全选当前可见、`e` 批量启用、`u` 批量禁用、`d` 批量删除（确认框列出数量、各别名 Shell、tombstone 修订与“目标文件不会删除”警告）、`t`/`T` 批量加/去标签（逗号分隔）、`Esc`/`v` 退出；逐项结果/摘要；成功后按受影响 Shell 自动同步一次
- `R` 手动刷新并检测外部变更；`I` 导入；`X` 导出；`S` 设置；`U` 卸载；`L` 切换语言；`?` 帮助；`Ctrl+C` 全局退出，`q` 仅在键栏/帮助声明 `q quit` 的界面退出
- `?` 帮助入口：在非文本输入界面（设置的非文本字段、导入/导出非输入阶段、卸载、预览、诊断、同步/批量结果、Shell 集成列表/选择/确认/结果、多选模式等）按 `?` 打开帮助；`Esc` 关闭并回到原屏幕，保留草稿、输入与滚动位置。文本输入中（编辑器文本字段与列表子输入、文本设置字段、导入/导出路径、Shell 路径输入、筛选编辑、重命名/批量标签等文本弹层）`?` 作为普通字符输入；编辑器非文本字段（非保存中）也打开帮助，保存期间编辑器保留自身键位
- 宽屏列表列：单栏列表窗格（含边框）≥90 列显示带 `sh:` 前缀的 shells 列，≥110 列显示带 `tg:` 前缀的 tags 列（中文为 `壳:`/`标:`），与目标列可区分；80 列以及 ≥120 列双栏（列表窗格较窄）不显示附加列以保留目标列
- 结果屏：同步/批量结果屏 `s` 触发同步或重试失败 Shell；`r` 仅重试失败 Shell（同步结果）；`Esc` 返回
- 详情焦点：`j/k`、`PgUp/PgDn`、`Home/End`（`g/G`）滚动详情，标题显示 `rows a-b/N`；`Esc`/`Tab`/`Enter` 返回列表（`Esc` 同时清除已应用筛选）
- 编辑：`Tab`/`Shift+Tab` 切换字段，`Ctrl+S` 保存，`Esc` 取消；固定参数逐行编辑（空格、引号、空字符串、CJK、`{{args}}` 原样保留，不拆分/不求值）；Shell 行显示 `[enabled]`/`[disabled]`/`[not installed]`/loader invalid；列表子输入未 Enter/Tab 提交时也计入未保存修改（标题 `*`、退出/F6 挂起后的确认均保护）
- 窄屏（<100 列）编辑页 `Draft checks` 将实时校验/冲突与目标类型语义置顶，标题与键栏提示 `PgUp/PgDn`，用于滚动查看 argv 预览与保存/重载说明；校验或冲突变化时自动回到顶部
- 文本输入（筛选、重命名、批量标签、导入/导出路径、设置文本、Shell 路径输入、编辑器字段与列表子输入）：普通字符只用于输入，不触发全局键；`Ctrl+W` 删前一词、`Ctrl+U`/`Ctrl+K` 删至行首/行尾、`Ctrl+A`/`Ctrl+E` 或 `Ctrl+Home`/`Ctrl+End` 移行首/行尾、`Ctrl+Left/Right` 按词移动；`Ctrl+S`/`Ctrl+C` 等保留给界面/全局快捷键。AltGr（终端上报为 `Ctrl+Alt`）可打印字符（如 `[]{}@\~€` 与非美式布局字母）可正常输入，但 `Ctrl+S`/`Ctrl+C` 仍保持全局语义。
- 粘贴（bracketed paste）：进入 TUI 时启用并在退出/恢复（含 panic、初始化失败）时成对关闭；粘贴只进入当前文本输入（筛选、重命名、批量标签、编辑器字段/列表子输入、设置文本、导入/导出路径、Shell 路径输入），换行/回车/制表与控制字符折叠或清洗为空格/`?`，绝不会当作 `Enter`、`y` 或快捷键提交/确认；无文本目标或非文本弹层时忽略。
- 终端光标：活动文本输入时主 TUI 会在对应单元格设置真实终端光标位置（筛选、重命名/批量标签弹层、编辑器字段与列表子输入、设置文本、导入/导出路径、主 TUI 内嵌 Shell 路径输入），并考虑边框/滚动/换行/CJK 宽字符；行内反显仍作为次要视觉提示；无输入或非文本弹层时隐藏。独立 `aliasmgr doctor` 交互屏的 Shell 路径输入仅使用行内反显光标，不设置终端光标。
- 弹层：内容按真实换行行数限高并支持内部滚动（`j/k`、`PgUp/PgDn`、`Home/End`；重命名/批量标签等文本弹层保留输入键，用 `Up/Down`/`PgUp/PgDn` 滚动），高度不会覆盖底部键栏；按键提示统一由全局底部键栏提供（控制类与危险操作措辞一致），弹层正文只保留选项后果、校验与输入，不再内嵌重复键位行；冲突弹层固定显示各选项后果（正文）与对应按键（底部键栏），`Esc` 关闭弹层并保留草稿继续编辑（外部变更仍待处理），未知键不会关闭弹层而会提示可用键。文本输入弹层在滚动后输入或粘贴会立即把输入行带回视口并复位滚动。

### 5.2 Footer 与显示

异步与退出：保存、删除、重命名、启停以及外部变更快照刷新在后台线程执行，界面先显示 `saving/deleting/renaming/updating…`/忙碌标签并保持响应；保存期间草稿冻结、重复 `Ctrl+S` 提示“保存已在进行中”，过期结果按请求序号丢弃，失败保留可编辑草稿与字段错误。同步/自动同步完成时只有仍停留在发起该同步的屏幕才就地打开同步报告（自动同步不会替换 Import 输入页）；若已切换屏幕则保留当前屏幕/草稿/输入，仅更新状态与 Header 同步徽标，状态栏提示 `F6`，按 `F6` 可打开暂存的同步报告并在 `Esc` 后回到原屏幕（`F6` 入口也会出现在键栏）；批量结果屏（BulkResult）保持结果列表，更新其 sync 摘要，并把报告放入 `F6` 暂存。若原屏幕是未保存的 Settings/Editor 草稿，经 `F6` 查看报告时按 `q`/`Ctrl+C` 仍会先走未保存草稿确认。后台任务运行中按 `Ctrl+C`（所有界面）或当前界面绑定 `q=退出` 的 `q`（包括导入预览/确认与导出运行中）会先弹出确认：只读任务（Doctor、导入预览、快照刷新）可放弃结果后退出；写入任务（同步、自动同步、导入确认、导出、loader、卸载）必须等待完成（确认后先等待，完成后再退出），卸载运行中按 `q` 或 `Ctrl+C` 同样走此确认；未绑定 `q` 的界面（如设置的非文本字段、导入预览等）按 `q` 无动作，文本输入中 `q` 作为字符、Shell 集成面板中 `q` 为跳过/返回（这些场景 `Ctrl+C` 走确认）；终端过小时退出也会等待未完成的写入任务。只读的导入预览与 Doctor 扫描运行中可按 `Esc` 放弃等待并离开当前屏；晚到结果只清除后台任务状态，不弹出结果、不覆盖当前屏幕/草稿/输入。写入任务（保存、删除、重命名、启停、导入确认、导出、同步/自动同步、卸载、loader）运行中 `Esc` 不会取消，也不会放弃结果。批量操作、设置保存与手动 `R` 刷新仍为同步执行；无未保存草稿且无后台任务时 `Ctrl+C` 直接退出（当前界面绑定 `q=退出` 时 `q` 同样直接退出），存在草稿或任务时才走上述确认。

底部键栏按逻辑分组（导航 / 同步查看 / 编辑操作 / Doctor / 配置 / 消息 / 帮助退出）：快捷键使用主强调色加粗，标签跟随终端默认前景并使用 DIM（浅色/深色主题均可读）；组间 `│`、组内 `·`；`ALIASMGR_TUI_ASCII=1` 回退为 `|`/`-` 并将 `—`/`–`、`…` 折叠/替换为 `-`、`.`（界面模板中的省略号使用 `...`）；`NO_COLOR` 仅在非空时禁用颜色，无颜色终端仍可读。80x24 优先保留高优先级整组（导航、同步、`D doctor`、编辑、`! msg`、`? help/more`、`q quit`），仅丢弃低优先级配置组（导入/导出/设置/卸载/语言/刷新/多选），不截断单个键位；详情焦点时键栏切换为详情滚动/返回键。状态行保留：警告/错误最多占两行（保留 `press s to retry` 等尾部恢复指引），`!` 或 `m` 打开最近警告/错误完整消息（`j/k`、`PgUp/PgDn`、`Home/End`/`g/G` 滚动，`Esc`/`Enter` 关闭）；文本输入、多选模式与弹窗内不抢占 `!`/`m`；嵌入 Shell 集成时 `!`/`m` 显示当前 Shell 面板状态而非外层旧状态，状态行使用 `[info]` 的 muted 样式。有暂存同步报告时键栏增加 `F6 sync report`。设置页与编辑器页脚提示 `PgUp/PgDn` 滚动；窄屏编辑器 `Draft checks` 标题同样提示。删除操作带 `(!)` 标记，不只靠颜色。

四层状态：DB 已写入 / 生成文件已更新 / loader 已安装 / 当前终端是否已加载（无法确认，显示需手动 reload）。预览只读，仅将敏感环境变量值（PASSWORD/TOKEN/SECRET/API_KEY/APIKEY，与 CLI `get`/`list`/导出同一判定）脱敏为 `***`，非敏感值保持可见；预览标题标注 “(sensitive env masked)”；不自动 reload。

### 5.3 TUI 集成功能

- 首次引导与后续启动检查见第 3.3 节。
- 导入 `I`：路径输入 → 格式识别（`.toml` 为 TOML，其他 JSON）→ 只读预览 → 冲突策略（Ask/Skip/Overwrite/Rename）→ 确认原子导入 → 刷新；文件在预览后变化会拒绝并要求重新预览；后台执行。
- 导出 `X`：路径、JSON/TOML、覆盖确认、无敏感环境变量、结果/路径。
- 设置 `S`：默认 Shell、语言、`allow_relative_paths`、备份/日志保留（含文本数字字段）、`runtime.auto_sync`；`Tab`/`Up/Down` 在所有字段（含文本数字字段）切换（`Left/Right`/`Space` 切换值），`PgUp/PgDn`/`Home/End` 滚动并保持选中字段与 `Effects` 说明可达；配置目录只读并提示 `ALIASMGR_CONFIG_DIR` 重启；保存前重读共享配置并合并编辑字段，原子写。
- 新建/编辑表单与详情面板的保存提示按当前 `runtime.auto_sync` 动态显示：开启时说明 `Ctrl+S` 保存后会在后台自动同步受影响的 Shell（重载仍不会自动执行），`Effects` 说明同步反映 `auto_sync` 当前开关；关闭时提示按 `s` 手动同步、同步与重载是独立的显式步骤。`Effects` 等长段落换行时续行保留悬挂缩进。
- Shell 面板（`S` → `shells.enabled` → Enter）：启用/禁用、重新检测、路径覆盖/清除、`i` 安装/修复 loader、`u` 移除 loader（影响确认）。后台任务运行中拒绝打开面板，确认应用/loader 操作与设置页禁用操作也会被拒绝并提示等待（同步写配置只发生在前台确认后）；启动通知在任务运行期间延迟到完成后显示，Shell 通知/预检弹层在被拒绝时保留原选中项与弹层而不丢通知；独立 `aliasmgr doctor` 保留自身 Keys/Status 面板与键位句，嵌入模式正文不重复键位句（统一由底部 footer 显示）；Result 的完整多行摘要固定在正文显示（标题显示 `rows a-b/N`，`j/k`、`PgUp/PgDn`、`Home/End`（`g/G`）滚动可达，含每 Shell 结果与 `Reload:` 行），嵌入 footer 只显示单行 `Shell integration result; press m for the full summary.` 并可用 `m` 在消息视图查看完整摘要；Confirm/LoaderConfirm 标题显示 `rows a-b/N` 并支持同样滚动键；PathInput 只有聚焦字段显示反显光标；失败 Result 底部显示 `Enter retry · q/Esc close`，成功为 `Enter/Esc continue`。
- 卸载 `U`：Retain 默认 / Purge 可选；只读影响预览（loader 状态、purge 删除清单、保留的备份/config、目标文件永不删除、警告/阻塞）；不存在的 config 根回退 profile（旧版 `<config>/.bashrc`/`.zshrc`）不再列出，旧覆盖路径中仍存在的标记块会列出并一并清理；`Retained backups` 显示真实存在的备份目录（包括 Profile 同级的 `backups/rc`，如 `$HOME/backups/rc`）；长路径换行时续行保留悬挂缩进；`j/k`、`PgUp/PgDn`、`Home/End`（`g/G`）在真实换行行数内滚动，标题显示 `rows a-b/N`；Purge 需要第二次显式 `y` 确认；后台执行；运行中不响应普通键，`q`/`Ctrl+C` 走安全退出确认（写入任务需等待完成）；完成后结果报告。Purge 后返回浏览会创建新的空 `aliases.db`；从结果屏直接退出则保持已清理状态；若重开 DB 失败会停留结果屏并拒绝写入。
- Shell 面板与首次引导列表：某 Shell 在当前操作系统没有可用 Profile 目标时（例如 Linux 上的 PowerShell 5.1）显示 “not available on this OS / 此操作系统不可用”，而不是混用 `[unavailable]` / `[missing]` 标签；Unicode/长路径按终端宽度截断并可展开。
- 语言：`L` 或设置页切换，立即重绘并写回共享配置；外部修改在 `R`/打开设置/下次启动生效。

完整键位与界面说明可在 TUI 内按 `?` 查看。

## 6. GUI 使用

GUI（Tauri 2，预发布）采用现代桌面布局：左侧为 240px 中性浅色导航栏，分组为 **Workspace**（Aliases、Sync、Doctor，Doctor 带问题数量徽章）与 **System**（Settings）；底部为状态按钮（Shells ready 状态点 + 版本号），点击打开状态浮层查看版本、已检测 Shell、配置文件夹，并可 **Copy path / Open folder**。旧的底部状态抽屉已移除。每个页面使用统一的页头（标题 + 一行副标题 + 至多一个主操作按钮）；宽屏下列表内容最大宽度约 1400px；窗口窄于 900px 时侧栏折叠为顶部栏，表格隐藏描述/标签列。页面切换与对话框关闭后焦点回到标题或触发按钮；点击当前所在页面的导航项（同页导航）也会重新读取共享数据库与 Shell 状态，因此外部 CLI 的写入可在前台随时通过再次点击当前导航立即刷新（此外焦点/可见性变化与切换页面同样会刷新）。

- **Aliases（别名页）**：
  - 工具栏单行排列（Fuzzy 开关与搜索框同行；计数固定在右侧，不随 Reset filters 出现而跳动）：搜索框（放大镜图标、占位符提示可搜索字段、右侧清除按钮）、Fuzzy match 开关（带 ⓘ 提示“忽略大小写；按顺序匹配字符（子序列）”）、**Tags** 弹出层（搜索 + 复选列表 + 计数 + Clear/Done）、**Status** 筛选（全部/已启用/已停用）、仅在筛选激活时出现的 **Reset filters**（始终单行不换行；重置会同时关闭 Fuzzy match 并恢复 Status=全部），右侧显示当前数量；达到 200 条筛选上限时在表格上方提示。
  - 表格 5 列：**Name**（名称按钮 + 子行显示目标命令）、**Description**（最多 2 行截断）、**Tags**（最多 2 个标签 + `+N` 徽章，单行不换行，悬停查看全部标签）、**Status**（可访问的 role=switch 开关，直接调用既有 `set_alias_enabled` 启用/停用命令，支持 R2-2 旧版相对工作目录记录）、**Actions**（可见表头 + Edit 图标按钮 + `⋯` 菜单，含 Delete）。表头在页面滚动时吸顶、固定列宽、行高约 48–56px；长名称/目标单行省略并带 tooltip。
  - 点击名称/箭头按钮打开右侧 **Details** 详情 Sheet（默认只读显示描述、目标类型、Shells、是否传递参数、固定参数、工作目录、环境变量（敏感值脱敏为 `***`）与限行；路径模式/来源、修订版本与 ID 收在底部可展开的 Technical details 中；底部提供 Edit alias 主按钮与 Close）。原表格内的 Details 文字按钮已移除，不再遮挡名称。
  - **新建/编辑别名** 使用居中模态 Dialog（最大宽度 720px，最大高度 `calc(100vh - 64px)`，窄屏全宽），带遮罩、Esc/遮罩关闭、焦点陷阱与关闭后焦点返回；未保存更改时先显示内联确认（Keep editing / Discard changes）。内容分組：Basics（Name、Target command、Target type（说明在 ⓘ 中）、Description、Tags）、Behavior（Shells 选择、Accept extra arguments 开关、Working directory、Limit execution folder 开关与限制目录编辑器）、可折叠 **Advanced**（固定参数、环境变量、Command preview/argv）、可折叠 **Preview**（按需 Render preview，敏感值脱敏）。底部固定 Cancel + Save alias / Save changes；保存中禁用并显示 Saving…，失败摘要置顶并聚焦（重名错误同时在 Name 字段显示红色边框与字段级错误；出现未保存确认时隐藏旧错误摘要），成功后关闭并显示 Toast；新建时 Shells 默认只勾选 Shell 集成中**已启用**的 Shell（未启用的 Bash 不再默认勾选，且无状态数据时不预选），Shell 复选框的可访问名称仅为 Shell 名、集成状态通过 `aria-describedby` 关联；保存被拦截时文案点名具体未启用 Shell 并提供 “Enable <shell> / 启用 <shell>” 动作（打开 Shell 设置）；后端保存失败只在对话框内本地化显示；Working directory 规则与旧版一致（绝对路径或 `~/folder`，保存时修剪空白并展开 `~`；除非设置中启用 Allow relative paths，否则相对路径被拒绝并就地报错），相对限制目录会立即报错。
  - **删除** 使用 AlertDialog 二次确认（标题 `Delete “{name}”?`，默认焦点在 Cancel，Esc 取消并返回焦点，确认按钮为 danger 实心 `Delete alias`），不再在行内展开 Confirm delete/Cancel。
  - 空态：无别名时为 EmptyState（标题 + 说明 + New alias / Import… 按钮）；筛选无结果为“No aliases match these filters.” + Reset filters；首次加载显示骨架行。数据库无法加载时显示恢复入口（Retry load / Open config folder / Open Doctor），恢复卡为带标题的分组，打开配置目录失败时显示可手动打开的完整路径。
- **Import（导入对话框）**：可从 Aliases 页头的 **Import…** 或 Settings → Data & backup 打开，三步对话框（Choose file → Review → Done）：
  1. Choose file：带虚线边框与上传图标的拖放区（可拖入或点击 Choose file 选择 `.json`/`.toml`；Tauri 使用系统原生文件选择对话框，对话框打开期间只显示 “Waiting for file selection… / 等待选择文件…”，选定后才显示 “Reading and validating file… / 正在读取并校验文件…”；取消不会清空已有状态；文件须不超过 16 MiB 且为有效 UTF-8）；错误以 Alert 显示文件名校验原因，原始解析错误收在 Technical detail。
  2. Review：摘要“N of M ready to import” + 可点击的统计徽章（All / Ready N / Skipped / Warnings / Unsupported，点击按状态筛选；确认前行状态与徽章使用将来时“Ready to import / 待导入”，只有 Done 步骤才显示 “Imported / 已导入”）；下方为可筛选明细表（Name / Status / Reason，可滚动）；同步警告显示在摘要与明细表之间（位于底部按钮之上，无需滚动即可看到）；冲突默认跳过；Warnings 只列独立警告（敏感变量省略、重命名、跨平台目标），跳过的名称冲突/非法记录/平台原因只进 Skipped，不重复计入警告；0 条可导入时 Import 按钮禁用并说明原因。
  3. Done：显示“Imported N of M”与同一组统计徽章、自动同步结果（含 reload 命令折叠）；完成后 Done 关闭。
- **Export（导出对话框）**：Settings → Data & backup 的 **Export…** 打开 Export Dialog，只显示一次“Secrets are not exported.”，并在 ⓘ 中列出被省略的敏感环境变量类别（PASSWORD、TOKEN、SECRET、API_KEY 等）；确认后调用与 CLI `export` 相同的系统保存对话框（JSON/TOML 格式一致），成功后显示 Toast（只显示文件名与数量，不显示绝对路径），取消无副作用。若文件名已带扩展名不会被再次追加。
- **Sync（同步页）**：页头为 Sync + 一行副标题；“How sync works” ⓘ 折叠同步与重新加载机制。工具栏包含 Shell 选择与唯一主按钮 **Sync now**；同步结果为状态行 + 逐 Shell 卡片（成功/失败徽章、生成路径、失败原因与 Technical detail、reload 命令与 Copy、loader 缺失警告），重新加载说明只在结果区顶部显示一次（不显示 revision）；空态下方两张卡片：**Generated file**（按钮为 **Preview / 预览**，按需显示脱敏预览并复制脱敏内容，明确标注 `***`；空态说明为一句话）与 **Reload command**（按钮为 **Show command / 显示命令**，显示并复制对应当前 Shell 的 reload 命令）；一旦出现同步结果，这两张静态卡片折叠进 **Generated file preview & reload command / 生成文件预览与重新加载命令** 折叠区，避免重复 reload 说明。Import/Export 不再位于 Sync 页。
- **Doctor（诊断页）**：页头与其他页面一样位于页面背景上（不在卡片内）；结果优先——健康时显示成功态 EmptyState（Everything looks good）；有发现时顶部为严重度筛选徽章（All / Errors / Warnings / Info 计数），finding 按严重度排序并以图标 + 标题 + 一行说明呈现，动作按钮（Sync now / Install shell integration）直接显示在行内而非折叠中；Details 展开原始 code、建议与 Copy suggestion。只读/CLI 边界与手动说明收进页头 ⓘ（How actions work）；Rescan 完成后显示可见状态并无障碍播报。数据库/文件系统原始错误会本地化为短句（如“别名数据库无法读取，文件可能已损坏”“文件只读，无法保存”），原始错误收在 Technical details；损坏数据库时只显示一份恢复卡片（Doctor 页不再重复顶部横幅）。Overridden definitions 独立卡片默认显示数量徽章，可 Scan overrides 并复制脱敏元数据。当前平台未安装、没有可用 profile 目标的已启用 Shell 使用 `loader_unsupported`，不提供必败的安装按钮。
- **Settings（设置页）**：采用二级导航（General / Shell integration / Data & backup / Advanced / Danger zone），不再使用吸顶锚点胶囊条：
  - **General**：Language（第一项，标“Applies immediately / 立即生效”，切换后立即更新界面并持久化，不产生 Unsaved changes 保存条；保存失败会回退语言并提示 Toast）；Default shell；Allow relative paths 开关；Auto-sync 开关。
  - **Shell integration**：清除 profile 覆盖或填写新的 profile 路径时会提示：旧 profile 中的 Alias Manager 标记块会保留到卸载时清理（Settings → Danger zone）；Doctor 的 `legacy_loader_block` 会在旧位置报告该标记块（Doctor 建议同时给出 CLI 与 GUI 入口）。Shell 卡片默认只显示图标 + 名称 + 单一状态徽章（加载器已安装/缺失/需修复/未检测到）+ 开关 + `⋯` 菜单（Update setup / Install-Repair loader / Remove loader）+ 一行目标文件（主目录路径缩写为 `~/...`，完整路径在悬停提示与 Details 中）；可执行文件路径、来源、版本与加载器状态收在卡片的 Details 展开中；卡片与容器使用 `minmax(0, 1fr)` 网格列与可收缩 flex 子项，长路径以省略号截断而不撑出面板；中文界面统一使用“加载器”术语；同时提供 Rescan；路径覆盖编辑器在 Preview/Apply 时就地校验并区分可执行文件不存在、Profile 目录不存在等原因（错误显示在输入框下方并聚焦滚动，两个路径输入通过 `aria-describedby` 关联）；提供“Use default paths / Use default executable / Use default profile”清除覆盖；无 profile 目标的 Shell 禁用 Update setup；长自定义路径可悬停查看完整值。
  - **Data & backup**：Import… 与 Export… 入口（打开对应对话框）；Backups to keep / Operation logs to keep（备份与日志保留数字输入）；Config folder 只读路径 + Copy path（复制成功后以 Toast 提示）。
  - **Advanced**：Config folder 的环境变量说明与示例命令（`ALIASMGR_CONFIG_DIR`）+ Copy example（复制成功后以 Toast 提示）；配置目录在应用启动时固定，修改后需重启。
  - **Danger zone**：卸载入口（见第 9 节），独立于普通设置。
  - 未保存更改时，内容列底部出现独立一行的保存条（不覆盖最后一列表单；内容区在保存条上方滚动）：显示 Unsaved changes 与“Other changes apply after saving.”，提供 Cancel / **Discard changes**（放弃更改，重新读取已保存值）/ Save settings；Cancel 或 Discard changes 前会先确认（Keep editing / Discard changes），Escape 可关闭确认并恢复焦点。保存成功显示 Toast。
  - 保存只提交**改动过的字段**（patch），后端在读到的当前 `config.toml` 上合并：例如本窗口只改了 Auto-sync 时，CLI/其他窗口刚改的 `runtime.language` 不会被写回旧值；语言切换也只提交 `language` 字段。存在外部语言变更提示时，只在该提示位于保存条上方显示一处（不再在页面顶部重复），保存或放弃当前草稿后新语言生效。
  - 在非 General 标签页出现的保存错误会带“General settings: / 通用设置：”作用域前缀，避免误读为当前标签页失败。
- **全局 Toast**：同一时间只显示一条通知（新通知替换旧通知），成功/信息类自动消失，错误类保留到关闭；消息只显示文件名/短句（不显示临时绝对路径与 revision）。
- **Shell 启动横幅**：同一时间最多一条横幅；多个 Shell 集成失效时合并为一条“Shell integration needs attention”（标题已说明需要处理，正文只列受影响 Shell 及其集成无效或缺失，不再重复短语；提供 Re-enable / **Disable（禁用，持久化）** / Ignore for now（暂时忽略，仅本次会话）/ 关闭 ✕，并说明两种忽略/禁用的区别）；批量重新启用的结果面板只显示简短摘要（已启用 / 加载器状态 / 同步结果）+ **Copy reload command**，完整路径与 reload 命令收在可展开的 Details 中；结果、未配置、新检测到 Shell（Enable / Don't ask again / 不再提示）的提示也互斥显示。
- **Alias 编辑冲突**：保存时若别名已被其他窗口或 CLI 修改，对话框头部固定显示冲突横幅（不随表单滚动）与 **Reload latest / 重新加载最新版本** 动作，文案为“该别名已在其他窗口或通过 CLI 被修改。请重新加载最新版本后再保存。”，不显示 revision 数字；重新加载会用最新记录替换草稿。
- **向导/编辑对话框**：Shells 选项采用两列紧凑布局、并收紧表单间距，默认窗口高度下四个 Shell 选项均可见（窄窗口回退单列）；首次引导向导的 Shell 卡片同样两列显示。Git Bash/Zsh 等 POSIX Shell 的目标路径按 `~/.bashrc` 形式显示（不与 Windows 反斜杠混用），PowerShell 保持 `~\...`。
- **未启用 Shell 拦截**：保存被拦截时红色横幅说明原因并点名具体未启用 Shell，提供 **Enable &lt;shell&gt; / 启用 &lt;shell&gt;** 动作（打开 Shell 设置；其他非禁用类原因时为 Open shell setup / 打开 Shell 设置），下方只补充“未向别名数据库写入任何内容”，不再重复“请先启用 Shell”。
- **首次 Setup 与 Repair**：Setup 第 2 步与 Repair 对话框默认只显示将修改的文件摘要，托管加载器代码收在 Show shell code 折叠中；首次引导 Done 步标题显示 “Setup complete / 设置完成”（不再沿用 Welcome），副标题在 Done 步改为 “Your shell integration is ready… / Shell 集成已就绪…”，正文小标题为 “Setup summary / 设置摘要”（不与弹窗标题重复）；完成页显示简短摘要与 Copy reload command，完整路径与结果行收在 Details 中。首次无别名时同步结果为 0 个 Shell：显示 “No aliases yet — nothing to sync. / 尚无别名，无需同步。” 与 “Shell integration is saved. Save your first alias to generate shell files. / Shell 集成已保存。保存第一个别名后会生成 Shell 文件。”，不再显示无意义的 Synced 0 行、指向不存在文件的 Reload command 或“别名将在新的 Shell 中生效”的通用文案；弹窗正文预留底栏空间并可滚动，默认窗口下两组结果完整可见，小窗口滚动到底时最后一项不被底栏截断。
- **卸载（应用内）**：Danger zone 的单行入口打开 **Uninstall Review Dialog**：选择 Keep my aliases（保留别名）或 Delete everything（删除全部数据），可展开“What exactly changes?”查看用户语言的影响清单（Your aliases / Generated shell files / The Alias Manager block in your shell profiles / Operation history）；点击 **Review uninstall**（Delete everything 模式下为 **Review purge**；中文分别为“查看卸载影响 / 查看清除影响”）后显示影响预览（loader 行以用户语言摘要如“Bash：将移除 Alias Manager 片段”，默认不显示 profile/备份绝对路径；具体路径、备份目录、保留备份与配置、实现文件名收在展开的 Technical details 中；阻塞/警告仍直接显示）；Delete everything 必须勾选 “I understand this permanently deletes my aliases.”（中文：“我了解这会永久删除我的别名。”）才能点击确认按钮（**Confirm uninstall** / **Confirm purge**）；该确认复选框固定在弹窗底栏、确认按钮上方，860×560 等小窗口下无需滚动即可看到（F2-05）；完成后对话框内显示结果与 Close。

GUI 不支持 `--allow-missing-loader`；目标 Shell 未启用/loader 无效时保存被拦截并保留草稿。真实 GUI 窗口的视觉/交互/可访问性验收为人工项。

## 7. 配置与数据

配置根优先级：`--config-dir` → `ALIASMGR_CONFIG_DIR`（非空）→ 平台默认（Windows `%LOCALAPPDATA%\alias-manager` 或 `%APPDATA%\alias-manager`；Linux `$XDG_CONFIG_HOME/alias-manager` 或 `$HOME/.config/alias-manager`）。配置目录在应用启动时固定，GUI 内不能修改；切换需设置 `ALIASMGR_CONFIG_DIR=<路径>` 并重启（或 CLI 使用 `--config-dir`）。

配置根内容：

- `aliases.db`：SQLite 唯一事实来源。
- `aliases.db.open.lock`：数据库打开锁文件，用于跨线程/跨进程串行化打开、迁移与备份；purge 时随 `aliases.db` 一并删除。
- `generated/bash.sh`、`zsh.sh`、`powershell5.ps1`、`powershell7.ps1`：派生文件，可重建。生成文件顶部统一输出每个受管/已退役名称的清理块（Bash/Zsh 为 `unalias` + `unset -f`，PowerShell 为 `Remove-Item Alias:/Function:`），每个别名定义内部不再重复预处理；头部 `# managed`/`# retired`/`# fingerprint` 对同名只出现一次（F2-16）。旧版本生成的 Bash/Zsh/PowerShell 文件（含重复预处理/清理块或重复头部）在升级后会被 Doctor 暂时标记为过期/`generated_modified`，运行一次 `aliasmgr sync`（或任意保存/同步）重建后即恢复。
- `config.toml`：共享设置（`runtime.auto_sync`、`runtime.language`、`runtime.default_shell`、`runtime.allow_relative_paths`、`backups.*`、`logs.*`、`shells.enabled`、`shells.seen`、`shells.executables`、`shells.previous_profiles`、profile 路径覆盖）。
- `backups/generated/`、`backups/db/`：生成文件与数据库备份；保留策略由 `backups.generated_keep`/`db_keep` 控制。
- RC/Profile 备份实际写入**被改写 Profile 的同级目录** `<profile 父目录>/backups/rc`（例如 `~/.bashrc` → `$HOME/backups/rc`，`~/.zshrc` → `$HOME/backups/rc`；Windows PowerShell Profile → `Documents\...\backups\rc`），而不是配置根目录；保留策略由 `backups.rc_keep` 控制（RC 新建备份始终保留 1 份）。`<config-root>/backups/rc` 可能因目录初始化存在但通常为空。卸载预览的 Retained backups 会列出实际存在的备份目录（包括 Profile 同级 `backups/rc`）。
- `operation.journal`：同步操作日志，用于崩溃恢复。

`config.toml` 关键项：

```toml
[runtime]
auto_sync = true
language = "en"            # en | zh
default_shell = "bash"     # 可选；当前仅持久化，不改变检测
allow_relative_paths = false

[shells]
enabled = ["bash", "zsh", "powershell5", "powershell7"]
bash_rc_path = "/home/me/.bashrc"            # 可选覆盖，必须绝对路径
zsh_rc_path = "/home/me/.zshrc"
powershell5_profile_path = "C:\\Users\\me\\Documents\\WindowsPowerShell\\Microsoft.PowerShell_profile.ps1"
powershell7_profile_path = "C:\\Users\\me\\Documents\\PowerShell\\Microsoft.PowerShell_profile.ps1"

[shells.executables]
powershell7 = "C:\\Program Files\\PowerShell\\7\\pwsh.exe"
```

- Bash/Zsh 默认 profile 为主目录 `~/.bashrc`/`~/.zshrc`（Windows 为 `%USERPROFILE%`）；旧版本写在配置根目录的 loader 仍会被卸载清理（文件不存在时不在预览中列出）。
- `shells.previous_profiles` 记录曾写入 loader 的 Profile 路径（例如清除/更改自定义 profile 覆盖时自动保留旧路径；GUI 清除 profile 覆盖的预览会提示旧 profile 中的标记块将保留到卸载时清理）；旧位置若仍有标记块，`doctor` 会给出 `legacy_loader_block` 告警（CLI 的 `doctor --format json` 在英文模式下也使用英文 message/action），卸载会一并移除并备份。
- profile/executable 覆盖必须为绝对路径；`~` 在加载/提示时展开；相对路径被拒绝。
- 未知顶层字段会保留；嵌套未知字段不保证保留。

## 8. 导入/导出格式

JSON/TOML 信封：

```json
{
  "format_version": 1,
  "exported_at": "2026-12-16T00:00:00Z",
  "exported_by_version": "0.1.0",
  "aliases": [ ... ]
}
```

每条记录包含 `name`、`description`、`target_type`、`executable`、`fixed_args`、`pass_args`、`working_directory`、`environment`、`shells`、`enabled`、`tags`、`path_mode`、`path_origin`、`restriction` 等。敏感环境变量在导出/导入时过滤；`format_version` 不支持时拒绝；也接受裸记录数组（兼容 GUI 粘贴示例）。

跨平台：使用当前平台不支持绝对路径的限行记录在导入时整条跳过并告警，不会去掉限制后导入。

## 9. 卸载

### 9.1 应用内卸载

- **CLI**：`aliasmgr uninstall [--retain | --purge-aliases] [--yes]`（见 4.8）。
- **GUI**：Settings → Danger zone → **Uninstall…** 打开 Review Dialog，先选择 Keep my aliases（Retain）或 Delete everything（Purge），再点击 **Review uninstall** / **Review purge** 查看用户语言的影响清单（默认只有摘要，路径/备份/技术文件名收在 Technical details），Delete everything 需勾选 “I understand this permanently deletes my aliases.” 后执行确认；结果在对话框内显示。
- **TUI**：`U`，Retain 默认，Purge 需第二次显式确认。

语义：

| 项 | Retain（默认） | Purge |
|---|---|---|
| loader 标记块 | 移除 | 移除 |
| `generated/*` | 保留 | 删除 |
| `aliases.db` | 保留 | 删除 |
| `aliases.db.open.lock`（与数据库一起清理） | 保留 | 删除 |
| `operation.journal` | 保留 | 删除 |
| 备份、`config.toml` | 保留（仅清空 `shells.enabled`，其余设置保留） | 保留（仅清空 `shells.enabled`，其余设置保留） |
| 用户引用的目标文件 | 不删除 | 不删除 |

畸形/不成对 marker、不可读 profile 会在任何写入前阻塞并说明原因；正常清理前备份；不删除标记块以外的 profile 内容。卸载会清理当前路径以及 `shells.previous_profiles` 中记录的旧位置标记块，并清空 `shells.enabled`（卸载后 GUI 回到“未配置”态而不是报集成失效）；无法解析或非 UTF-8 的 `config.toml` 保持原样不动（best-effort，退出码 0）。若 `config.toml` 存在但不可读（权限/ACL 拒绝）或写回失败（例如只读），清理已完成但配置意图未清空，按“完成但有错误”处理：CLI 退出码 13（stderr 含 `config_update_failed`）；TUI 结果屏显示 “Uninstall completed with N error(s). / 卸载完成，但有 N 个错误。”并列出错误，随后重新加载界面；GUI 完成页显示 “Uninstall completed with N error(s): / 卸载完成，但有 N 个错误：”与本地化错误项（`config.toml` 更新失败会说明 Shell 集成已移除但启用状态可能暂时保留），并照常触发刷新而不是停留在确认页。修复配置文件读写权限后重新运行卸载即可清空 `shells.enabled`。

### 9.2 Windows 安装器卸载（NSIS / MSI）

- 安装版 GUI 二进制提供无头模式：

```text
aliasmgr-gui.exe --uninstall [--retain | --purge-aliases] [--yes]
                 [--config-dir <绝对路径>] [--user-profile <绝对路径>]
                 [--log <路径> | --log-temp] [--notify-on-failure]
```

它复用 core 卸载计划/应用，拒绝清理 SYSTEM/其他用户 `systemprofile` 上下文与相对路径；退出码沿用核心映射（purge 无 `--yes` 为 14；拒绝上下文/相对根为 12；malformed 6；unreadable/I/O 13）。

- **NSIS `setup.exe`**：安装器使用应用图标（`bundle.windows.nsis.installerIcon: icons/icon.ico`，多尺寸 16/32/48/256）；内置页面与自定义页面支持简体中文（`languages: ["English", "SimpChinese"]`，zh-CN 系统自动使用中文；自定义语言文件位于 `nsis-languages/`）与英文。安装器与卸载器都跟随系统语言、**任何模式下都不弹出语言选择对话框**：模板已移除 `MUI_LANGDLL_DISPLAY`/`MUI_UNGETLANGUAGE` 且不再定义 `MUI_LANGDLL_REGISTRY_*`（因此安装器不会持久化 `Installer Language`），`displayLanguageSelector` 保持关闭（即使启用也不会出现仅安装器弹框的不对称行为）。卸载器仅当 HKCU 已存在合法的保存值（旧版本写入或手工设置）且为本安装器已编译的语言 ID（English 1033 或 SimpChinese 2052）时才沿用，否则（不存在、未知或过期值）回退到系统默认语言（F2-01/F2-11）。卸载时先执行运行中应用检查（取消/无法结束则中止且不清理），并在弹出 Retain/Purge 选择前先检查清理程序（helper）是否存在：helper 缺失时直接给出单按钮警告（中英文，DetailPrint 也已本地化且缩短到约 280px 进度日志列宽内），不显示无效的 Retain/Purge 选择，也不改动任何配置或数据（F2-12）。helper 存在时再交互提示（中英文）：默认按钮 **Yes = 保留数据（Retain）**，No = 清除数据（Purge）；静默/被动模式默认 Retain，`/ALIASMGR_PURGE=1` 显式 Purge，`/UPDATE` 跳过清理。helper 失败会记录退出码并（交互时）提示残留位置，卸载继续。
- NSIS 升级/维护页：检测到已安装版本时跳过 Welcome 与安装目录页，直接进入“已安装”维护页。维护页使用更高的正文控件与按行显式折行的中英文文案（`nsis-pages/reinstall.nsh` 模板分支，F2-02），在中文/英文下都不会截断关键指引。同版本重装时选项为 **Add/Reinstall（添加/重新安装）** 与 **Uninstall**：Add/Reinstall 保留别名数据、设置、备份与现有 Shell 加载器，且**不会运行旧版本的卸载清理助手**；如需移除 Shell 集成请先选择 Uninstall。旧版本升级/降级时选项为 **Uninstall before installing（安装前卸载，默认）** 与 **Do not uninstall（请勿卸载）**：前者先运行旧版本的卸载程序（按其提示决定加载器标记与别名数据的保留/清除）再安装；后者保留别名、设置、备份和现有 Shell 加载器，不运行旧清理助手并直接替换程序文件。卸载确认页的默认复选框已改写为 “Delete WebView2 runtime cache (aliases, settings and backups are kept) / 删除 WebView2 运行时缓存（别名、设置和备份会保留）”，它只删除 WebView2 运行时目录（`%APPDATA%`/`%LOCALAPPDATA%\com.aliasmanager.app`），不会删除别名数据（数据处置由上面的 Retain/Purge 提示决定）。
- **MSI（重要：默认保留、如何彻底清除）**：MSI 卸载**默认 Retain**（仅移除 Shell 配置中的加载器标记块，保留 `aliases.db`、生成文件、设置与备份），**不会弹出 Retain/Purge 选择框**。要彻底删除别名数据，请使用以下任一方式：以管理员/当前用户运行 `msiexec /x <msi> ALIASMGR_PURGE=1`（公共属性名必须大写）；或卸载后在 GUI（Settings → Danger zone → Delete everything）/ TUI（`U` 后选 Purge）/ CLI 执行 `aliasmgr uninstall --purge-aliases --yes`。自定义动作在 `RemoveFiles` 前以运行 helper 的账户上下文执行；同用户 UAC 提权清理该用户；输入其他管理员凭据时清理管理员账户，原用户数据需在原用户会话清理或用 `--config-dir`/`--user-profile`。
- Linux `.deb`：包内 `DEBIAN/postrm`（由 `bundle.linux.deb.postRemoveScript` 打包）只输出提示、不自动清理。`apt remove` 不会删除 Shell 集成块、`aliases.db`、`config.toml` 与备份；`.deb` 只安装 `aliasmgr-gui`，不包含独立的 `aliasmgr` CLI，因此清理时需从同一发布获取独立 `aliasmgr` CLI 并运行 `aliasmgr uninstall`（`--purge-aliases --yes` 可同时删除别名数据与生成文件），或手动移除 Shell 配置中的 Alias Manager 标记块（`~/.bashrc`/`~/.zshrc`）。别名数据默认位于 `~/.config/alias-manager`（或 `ALIASMGR_CONFIG_DIR`/`--config-dir`）。`.AppImage` 没有 `postrm`，同样需手动清理。
- Windows 安装器真实 VM 端到端验收（交互提示、提权、多用户、升级、helper 失败）仍为人工待办。

## 10. 安全边界与已知限制

- Alias Manager 写入 profile 只修改标记块内的内容；卸载不会删除用户目标文件、备份或 `config.toml`。
- 普通执行路径不使用 `eval`、`Invoke-Expression` 或整行字符串求值；高级 Shell 模式与 `RawShellCommand` 被拒绝。
- PowerShell 生成文件（`powershell5.ps1`/`powershell7.ps1`）的头部仅为每个受管/已退役名称各列一次（当前别名不会同时列为 retired），清理块每名称只保留一处（不再在每个函数前重复 `Remove-Item`）。
- 敏感环境变量（`PASSWORD`/`TOKEN`/`SECRET`/`API_KEY`/`APIKEY`）不会导出。CLI `get`、`list --format json`/`find --format json` 行、别名预览与 GUI 详情/生成文件预览仅掩码敏感键的值（显示为 `***`，非敏感值保留；生成文件预览不修改磁盘文件）。GUI 的生成文件预览标题/说明会明确标注“预览已脱敏”，其 Copy 按钮复制的是这份脱敏预览（按钮可读名称为 “Copy masked preview / 复制脱敏预览”），不是磁盘上的真实生成文件；别名向导预览同样提示敏感值显示为 `***`。TUI 的详情、预览与编辑列表同样只掩码敏感键（与 CLI 共用 `PASSWORD`/`TOKEN`/`SECRET`/`API_KEY`/`APIKEY` 判定），非敏感值保持可见；预览标题标注 “(sensitive env masked) / （敏感环境变量已隐藏）”。
- 限行是防护栏不是沙箱：只检查调用时 cwd，命令仍可切目录/访问绝对路径，直接调用生成文件或编辑生成文件可绕过；ConstrainedLanguage/Add-Type 被阻止时 PowerShell 真实路径解析回退为词法路径，联接点可能绕过或误拒；限行 PowerShell 包装器是高级函数，会消费 `-Verbose`/`-ErrorAction` 等公共参数。
- 无法保证自动检测所有 Shell 安装（便携版、Store、WSL、PATH 差异）；始终列出四个并允许手动路径；WSL profile 需在发行版内集成。
- 导入预览不写库；Ask/Skip 无逐条冲突提示；导出固定为全部别名，无选择导出。
- 批量操作目前仅 TUI 提供（core API 已就绪，CLI/GUI 尚未暴露）。
- 标签过滤仅 AND，无 OR；标签规范化按 trim 后精确去重（保留大小写），搜索过滤仍 ASCII 不区分大小写。
- TUI 某些技术细节（路径、Shell 名、core 错误文本、配置键、英文目标类型标识）仍保持源语言；未知 Doctor code 回退 core 文案。
- TUI 面向交互式终端：屏幕阅读器/线性输出/脚本与自动化请使用 CLI（见第 4、5 节）；`TERM=dumb` 仅降级颜色与 Unicode 边框，仍使用 alternate screen 与 raw mode；SIGTERM/SIGHUP、控制台关闭等外部强制终止不保证终端恢复，正常退出/初始化失败/同线程 panic 会恢复终端。
- 当前语言包由各前端维护，措辞/覆盖可能不同；CLI/TUI/GUI 共享模式（`runtime.language`），外部修改非推送式实时事件（GUI 在焦点/可见性变化时重读，TUI 在 `R`/设置/重启时重读）。
- PowerShell 5.1/7.0–7.2 的原生参数重建可能与 7.3+ 不同；Alias Manager 保证结构化数组边界，主机重建受其限制。
- 语法检查为 best-effort（解释器缺失时 no-op）；生成文件 checksum 校验、备份/轮转、journal 恢复、SQLite 锁继续生效。
- 未签名产物；Windows 安装器升级（NSIS）的 Add/Reinstall 不运行旧版本清理助手（保留旧 loader 标记，维护页有说明）；MSI 无交互选择、默认 Retain（彻底清除见 9.2）；`deb` 仅提供提示型 `postrm`，`AppImage` 无自动卸载 hook。
- GUI 真实窗口/视觉/可访问性、真实终端字体/CJK/PTY 差异、真实 Profile/OneDrive/ExecutionPolicy/oh-my-zsh 顺序为人工验收项。
- `runtime.default_shell` 目前仅持久化，不改变检测；`runtime.allow_relative_paths` 控制别名工作目录（`working_directory` / `--cwd`）是否允许相对路径：关闭（默认）时 GUI、CLI、TUI 与导入都跳过/拒绝相对工作目录并提示改用绝对路径，开启后才接受（解析基准为调用别名时的当前目录）。保存/导入时统一修剪首尾空白并展开开头的 `~` 为绝对路径（`~user` 不支持），渲染层对旧记录做同样兜底；enable/disable/sync 等不重写工作目录的操作不重新校验（含 CLI `enable`/`disable`、TUI 切换与 GUI 行内启停）。
- 恢复路径 committed-journal 重新渲染尚未执行语法检查（当前不可达，属未来工作）。
- 已知缺陷/限制以本文件及发布说明为准；不再随发行版提供内部技术/规划文档。

## 11. 故障排查

| 现象 | 处理 |
|---|---|
| `x: 无法将“x”项识别为 cmdlet/函数` | 目标 Shell 未启用或 loader 未安装/未 reload。运行 `aliasmgr doctor` 启用并安装；当前终端执行 reload 或重开终端；`doctor` 查看 loader 状态 |
| `aliasmgr add` 退出码 12 / `ShellNotReady` | 目标 Shell 未启用或 loader 无效：运行 `aliasmgr doctor`；紧急脚本可 `--allow-missing-loader`（该 Shell 暂不生效） |
| 新终端没有别名 | loader 未安装或指向旧配置根：检查设置/`doctor`；重装 loader；确认 `ALIASMGR_CONFIG_DIR` 未在启动后改变 |
| 当前终端看不到新别名 | 需要手动 reload；复制 `aliasmgr reload --print --shell <shell>` 输出执行，或重新打开终端 |
| `PartialSync`（退出码 10） | 数据库已保存；查看 stderr/同步结果失败 Shell；修复权限/目标/锁后运行 `aliasmgr sync` 或 `doctor` |
| 同步报锁超时（8） | 另一入口正在同步；等待或关闭并发操作后重试；不要删除锁文件 |
| 生成文件缺失/被手动修改 | 运行 `doctor` 查看；TUI/GUI 的 Doctor 可重新同步；生成文件/数据库备份位于配置根 `backups/`，RC/Profile 备份位于 Profile 同级 `backups/rc`（如 `$HOME/backups/rc`） |
| 升级后 `doctor` 报生成文件过期/`generated_modified` | 旧版本生成的 Bash/Zsh/PowerShell 文件含重复预处理/清理块或头部，检查和不匹配；运行一次 `aliasmgr sync`（或任意保存/同步）重建即可 |
| PowerShell 找不到 profile | 设置 `shells.powershell5_profile_path`/`powershell7_profile_path` 为绝对路径（OneDrive 重定向需手动指定）；重新安装 loader |
| WSL 中无别名 | 在对应 WSL 发行版内安装/运行 `doctor`；或对原生 Windows Bash（Git Bash）手动指定 executable/profile |
| 导入全部被跳过 | 检查 `format_version`、非法名称/保留名、PowerShell 大小写冲突、跨平台限行路径、跨平台目标路径（Windows 路径在 Linux 上会被跳过）、相对工作目录（需开启 Allow relative paths）、JSON/TOML 格式；Skipped 列表与预览警告会说明原因 |
| 中文模式出现英文片段 | 技术 payload（路径、标识符、core 错误文本、未知 Doctor code）按设计保留源语言；可反馈具体界面 |
| `aliasmgr tui` 立即退出 | 确认 stdin/stdout 都是 TTY；非交互环境使用 CLI；终端至少 80x24 |
| 配置目录灰色不可改 | 配置目录启动时固定；设置 `ALIASMGR_CONFIG_DIR=<绝对路径>` 后重启应用，或 CLI 使用 `--config-dir` |
| 卸载后数据仍在 | 默认 Retain 保留数据；使用 `--purge-aliases --yes` 或 GUI/TUI 的 Purge；备份/config/目标文件按设计保留 |
| 卸载后 GUI 仍显示已启用 Shell / CLI 退出码 13 且 stderr 含 `config_update_failed` | 清理已执行但 `config.toml` 未能写回（权限/ACL/只读）；修复配置文件读写权限后重新运行卸载（或手动清空 `shells.enabled`）。畸形或非 UTF-8 的 `config.toml` 不会被改写且退出码为 0 |
| 安装器卸载后仍有残留 | 查看安装器日志/残留位置提示；对其他 Windows 账户用该账户会话或 `--config-dir`/`--user-profile`；MSI 需 `ALIASMGR_PURGE=1` 才清除数据 |

## 12. 文档与支持

发行版只附带：

- `README.md`（概览、下载、快速开始）
- `docs/user-guide.md`（本指南）
- `LICENSE`

架构、CLI 契约、退出码、TUI 详细说明、安全/限制、卸载与安装器设计等内部开发文档不随发行包提供，仅保留在开发仓库本地。

遇到问题时请提供：操作系统/Shell 版本、别名版本与 SHA256、脱敏后的配置根、执行的命令、退出码、`aliasmgr doctor --format json` 输出（移除敏感内容）以及相关日志（不要包含环境变量值/token）。
