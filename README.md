# Alias Manager

跨平台命令别名管理器，目标平台为 Linux 与 Windows，支持 Bash、Zsh、PowerShell 5.1 和 PowerShell 7。

SQLite 是唯一事实来源，各 Shell 的生成脚本是可重建的派生文件。CLI、TUI 与 GUI 通过同一配置根读写同一个 `<config-root>/aliases.db`，不维护多份数据库。普通路径使用结构化参数数组，不执行整行字符串求值；用户 RC/Profile 只写入一个带标记的 loader 块。

## 功能

- 别名增删改查、启用/禁用、重命名、精确/模糊搜索、标签过滤与排序
- 别名描述/备注与标签；`list`/`find` 按标签过滤，GUI 提供标签分面
- 限行（执行目录限制）：白名单/黑名单，为每个别名生成目录守卫；见 [docs/restrictions.md](docs/restrictions.md)
- Bash、Zsh、PowerShell 5.1、PowerShell 7 适配器；简单别名使用原生 `alias`/`Set-Alias`，其余生成函数包装器
- 结构化 argv 透传、工作目录、环境变量、`{{args}}` 占位符
- 同步锁、备份与轮转、operation journal、崩溃恢复、生成文件 checksum 与语法检查
- 统一跨 Shell 导入/导出：同一份 JSON/TOML 文件（带 `format_version` 信封）可在 Bash、Zsh、PowerShell 5.1 和 PowerShell 7 之间迁移；敏感环境变量过滤，预览与确认分离
- 保留/清除式卸载；从不删除用户引用的目标文件
- 共享保留/清除式卸载（CLI/GUI/TUI）：先基于 core `uninstall` 生成只读计划（loader 目标与 present/missing/shared/unsafe/unreadable 状态、purge 白名单、保留的备份与 config、明确“目标文件永不删除”、警告与阻塞原因），确认后应用；purge 在 TUI 中还需要第二次显式确认；畸形/不可读 profile 直接阻止且不做部分破坏；目标 EXE/BAT/CMD/PY/PS1/SH/JAR、备份与 `config.toml` 永不删除；`aliasmgr uninstall --retain|--purge-aliases --yes` 显式提供非交互入口（CLI 默认仍为 retain，`--retain` 与 `--purge-aliases` 互斥）
- Windows 安装器卸载集成（R2.5）：已安装 GUI 二进制提供无头 `--uninstall [--retain|--purge-aliases] [--yes] [--config-dir ...] [--user-profile ...] [--log ...]` helper（复用同一 core 卸载逻辑，不捆绑第二个 CLI sidecar；拒绝清理 SYSTEM/其他用户 `systemprofile` 上下文并将退出码/无敏感信息摘要写入安装器日志）。NSIS `setup.exe` 通过 `installerHooks` 的 `NSIS_HOOK_PREUNINSTALL` 在删除应用文件前先执行 Tauri 的运行中检测（取消/静默结束失败会中止且不清理），再交互提示（默认按钮 **保留数据**；选择清除时说明影响），静默/被动默认保留、`/ALIASMGR_PURGE=1` 显式清除、`/UPDATE` 跳过；helper 缺失或失败时显示退出码与残留位置并继续卸载。MSI 通过 WiX fragment 在 `RemoveFiles` 前以运行 helper 的账户上下文执行（同用户 UAC 提权即该用户；输入其他管理员凭据时为该管理员账户，原用户数据保持不动）：默认保留，`msiexec /x <msi> ALIASMGR_PURGE=1` 清除（Tauri WiX 无受支持自定义 UI 钩子，MSI 不弹选择框，详见 `docs/uninstall.md`）。`deb`/`AppImage` 的 `postrm` 仍仅提示先运行 `aliasmgr uninstall`；Windows 安装器真机/VM 端到端验收仍为待办
- 统一终端 UI（`aliasmgr tui`）：列表/搜索/标签过滤/排序、创建/编辑/重命名/启用/禁用/删除、结构化参数编辑、生成预览、后台同步、Doctor、导入/导出与共享 `config.toml` 编辑；Bash/Zsh/PowerShell 5.1/PowerShell 7 共用一个 TUI
- 保存即完成：`add`/`update`/`remove`/`rename`/`enable`/`disable` 成功后自动同步受影响的 Shell；`--no-sync` 关闭单次自动同步，`runtime.auto_sync = false` 全局关闭
- 首次 Shell 集成：交互式 `aliasmgr doctor`、TUI 首次启动与 GUI 首次启动都检测四个 Shell、勾选启用、预览并安装 loader、执行同步并显示 reload 命令；TUI 后续启动只检查已启用 Shell 的失效并与一次性新 Shell 提示，正常时保持静默；非 TTY `doctor` 保留文本/JSON 输出
- 每 Shell 高级 loader 操作（GUI/TUI 设置面板）：安装/修复或移除单个 Shell 的受管 loader 块；先展示核心影响预览（目标 profile/RC、当前 loader 状态、将写入/替换/移除的标记块、启用/禁用意图、备份与保留数、共享 profile 提示、WSL 限制），确认后才应用；`shell install`/`uninstall` 语义与 CLI 一致（先写/移除 loader，成功后才启用/禁用）；只改标记块、`shells.enabled` 以及移除并禁用已检测到的 Shell 时写入的 `shells.seen`，不修改数据库、生成文件或用户目标文件，移除时保留备份（`rc_keep=0` 时新鲜备份仍保留 1 份）
- 共享语言模式（默认 `en`，可切换 `zh`）：`aliasmgr language` 读取，`aliasmgr language en|zh` 原子写入共享 `config.toml` 的 `runtime.language`；CLI 的 `--help`/子命令帮助/参数说明（含默认值与可选值说明）与用户消息、CLI 生成错误随当前模式本地化，解析前预读 `--config-dir`/`ALIASMGR_CONFIG_DIR`；TUI 提供完整 zh/en 语言包（`L` 或设置页切换并立即写回共享配置），GUI 沿用自身 zh/en 语言包并在获得焦点/可见性变化时重读共享模式（不覆盖未保存的设置草稿）；三者共用同一模式，语言包可各自实现
- Tauri 2 GUI（预发布）

## 构建要求

- Rust stable（版本见 `rust-toolchain.toml`）
- Windows：需要 MinGW-w64 `gcc` 在 `PATH` 上（`rusqlite` 使用 bundled SQLite）。Git Bash 示例：
  ```bash
  export PATH="/d/mingw64/bin:$PATH"
  ```
- Node.js 18+：仅构建 GUI 前端时需要
- Linux GUI 构建还需要 `webkit2gtk-4.1`、`libgtk-3-dev` 等 Tauri 原生依赖；仅构建 CLI 不需要
- SQLite 由 `rusqlite` 的 `bundled` feature 提供（当前 3.54.1），不依赖系统 SQLite；SQLite 3.7.0–3.51.2（不含 3.44.6/3.50.7 backport）存在 WAL reset 多连接损坏缺陷；本项目要求/内置 >=3.51.3（当前 3.54.1）

## 构建 CLI

```bash
cargo build --release -p aliasmgr-cli
```

产物：Linux 为 `target/release/aliasmgr`，Windows 为 `target/release/aliasmgr.exe`。

默认构建包含 `tui` feature（ratatui + crossterm）。只构建非交互 CLI：

```bash
cargo build --release -p aliasmgr-cli --no-default-features
```

该模式下不链接任何 TUI 依赖，`aliasmgr tui` 会明确提示未编译 TUI 支持并以退出码 1 结束。交互式 `aliasmgr doctor` 会回退为逐行提示（仍可完成检测、路径填写、预览、安装与同步），不会链接 crossterm。现有非交互命令、参数、输出与退出码不因 TUI 改变。

## 快速开始

```bash
aliasmgr doctor
aliasmgr add gs --exec git --arg status --shell bash --tag git
aliasmgr list
aliasmgr sync
aliasmgr reload --print --shell bash
aliasmgr tui
```

首次使用先运行 `aliasmgr doctor`：它列出全部四个受支持 Shell（即使未检测到），由用户确认后启用并安装 loader。TUI 与 GUI 首次启动也提供同样的 Shell 集成面板（可跳过，不阻塞进入主界面）；没有单独的 `setup` 命令。非交互环境可用 `aliasmgr shell install <shell>` 一次性启用并安装（`shell enable/disable` 只写启用意图，`shell uninstall` 移除 loader 并禁用）。GUI/TUI 设置页的 Shell 面板还提供逐 Shell 的**安装/修复 loader** 与**移除 loader** 高级操作：先显示影响预览与确认框，确认后才应用；WSL launcher 会被拒绝并提示在发行版内运行 `doctor`，共享 profile 会提示一个加载块只能加载一个生成文件；移除 loader 只删除带标记的块，保留 profile 其他内容、数据库、生成文件与备份，不删除任何用户目标文件；禁用时与 CLI 一样会在检测到可执行文件时写入 `shells.seen`，避免启动提示立即重复出现。未启用的 Shell 或 loader 无效时，`add`/`update` 会在写库前拒绝并提示运行 `doctor`；TUI 与 GUI 同样严格拦截并保留草稿，不提供 `--allow-missing-loader`。`--allow-missing-loader` 仅属于 CLI，可显式保存并警告（该 Shell 暂不生效）。

配置根优先级：

1. `--config-dir <PATH>`
2. `ALIASMGR_CONFIG_DIR`（空值视为未设置）
3. 平台默认：
   - Windows：`%LOCALAPPDATA%\alias-manager`，其次 `%APPDATA%\alias-manager`
   - Linux：`$XDG_CONFIG_HOME/alias-manager`，其次 `$HOME/.config/alias-manager`

已打开的父 Shell 不会被 CLI 子进程自动更新；执行 `reload --print` 输出的命令（或重新打开 Shell）后生效。

### Shell 集成与保存即完成

`config.toml` 保存用户意图，loader 是否有效每次运行时重新检测：

```toml
[runtime]
auto_sync = true

[shells]
enabled = ["powershell5", "powershell7"]   # 稳定拼写：bash|zsh|powershell5|powershell7
# 现有 profile 路径覆盖继续有效
powershell7_profile_path = "C:\\Users\\me\\Documents\\PowerShell\\Microsoft.PowerShell_profile.ps1"

[shells.executables]                       # 可选：非标准安装路径
powershell7 = "C:\\Program Files\\PowerShell\\7\\pwsh.exe"
bash = "C:\\Program Files\\Git\\bin\\bash.exe"
```

- `enabled` 默认空；加载旧配置不会自动启用任何 Shell，只有用户在 `doctor`/设置中确认后才写入。**升级提示**：已有安装的 `shells.enabled` 为空，`add`/`update` 会以 `ShellNotReady`（退出码 12）拒绝保存，直到运行一次 `aliasmgr doctor` 完成启用；这是有意为之，不会自动启用。
- `runtime.auto_sync` 默认 `true`。`add`/`update`/`remove`/`rename`/`enable`/`disable` 成功后只同步一次受影响的 Shell；`import --yes` 成功后也同步一次（`import --no-sync` 关闭）。任一 Shell 同步失败时数据库已保存，命令以 `PartialSync`（退出码 10）返回并列出失败 Shell。`--no-sync` 跳过本次自动同步；`runtime.auto_sync = false` 全局关闭。
- `runtime.language` 默认 `en`（旧配置缺少该字段时也按 `en` 解释；不支持的值读取时归一为 `en`）。用 `aliasmgr language` 查看、`aliasmgr language en|zh` 切换；值保存在共享 `config.toml`，不写环境变量或注册表。CLI 的 `--help`、`help <COMMAND>`（含默认值与可选值说明）、用户消息和 CLI 生成错误跟随该模式，设置命令的确认消息使用新选择的语言；TUI 的完整 zh/en 语言包覆盖全部界面文案与 Doctor 发现（按稳定 code 本地化，未知 code 回退 core 文案），在浏览页按 `L` 或在设置页切换后立即重绘并写回共享配置，外部修改在手动刷新 `R`、打开设置/重载配置或下次启动时生效；GUI 在窗口获得焦点或页面重新可见时重读 `config_get`，设置页无未保存草稿时应用语言与状态，草稿未保存/正在编辑时延迟并显示提示。CLI、GUI 与 TUI 共用同一模式，但语言包可以不同。CLI 帮助本地化采用解析前预读 `--config-dir`/`ALIASMGR_CONFIG_DIR` 的方式；配置损坏或缺失时回退英文。局部边界见 [docs/limitations.md](docs/limitations.md)。
- Bash/Zsh 的默认 profile 是用户主目录的 `~/.bashrc` / `~/.zshrc`（Windows 为 `%USERPROFILE%\.bashrc` / `.zshrc`），不是配置根目录；旧版本写在配置根目录的 loader 仍会被 `uninstall` 清理。
- 手动填写的 executable/profile 覆盖必须是绝对路径；交互提示中前导 `~/`（Windows 也支持 `~\`）会展开为主目录，相对路径会被拒绝并给出错误。`config.toml` 中的前导 `~` 在加载时展开。
- 检测来源：`PATH`、Windows 已知安装路径（PS5 系统路径、PS7 Program Files/WindowsApps、Git Bash、MSYS2/Cygwin Zsh）、Unix `/bin`、`/usr/bin`、`/usr/local/bin`，以及 `shells.executables` 手动路径（最高优先级）。版本探测有约 2 秒超时；失败只表示版本未知，不表示未安装。
- 无法保证发现所有安装方式（便携版、Store 别名、启动后安装、WSL、不同 PATH）。`doctor` 始终列出四个 Shell 并允许手动填写路径。
- Windows `System32\bash.exe`/WindowsApps `bash.exe` 会标记为 WSL；不会向 Windows profile 写入 WSL 的 loader。若同一机器还有 Git Bash，检测会优先选择非 WSL 的已知安装；WSL 行也可在 `doctor` 中手动输入原生 Windows executable/profile，或在 WSL 发行版内运行 `doctor`。

### GUI 首次集成、启动检查与自动同步

- **首次启动**：配置根下没有 `config.toml` 时，GUI 在主页顶部显示首次集成面板。它始终列出四个 Shell 及 detected/路径/版本/WSL/loader 状态；默认只勾选已启用或已有有效 loader 的 Shell，用户确认后才写入 `shells.enabled`。勾选 detected Shell 后会先预览 profile/RC 路径与标记块，再安装 loader、执行一次同步并显示 reload 命令。未检测到的 Shell 可填写 executable/profile（或先安装并加入 PATH 后重启）；WSL 行可用原生 Windows 路径覆盖，或在 WSL 发行版内运行 `doctor`。`暂时跳过` 会写入空的 `shells.enabled`，因此后续启动只显示紧凑的“尚未配置”提示，而不是每次弹出完整向导。
- **后续启动**：只检查已启用 Shell 的 executable/loader。executable 缺失或 loader 无效时显示非阻塞提示，提供 `重新启用` / `暂时忽略`（仅本次会话）/ `禁用`（持久化）。新检测到但未启用的 Shell 显示可忽略的启用提示；忽略或禁用会记住当前 executable（`shells.seen`），同一安装不会每次启动重复提示，换路径重装后才会再次提示。不会自动启用。设置结果（含 loader/同步失败）在用户确认前保持可见。
- **设置页 Shell 面板**：逐 Shell 启用/禁用（重新读取共享配置，不会覆盖其他入口的启用）、重新检测、查看 loader 状态与路径、为非标准安装填写 executable/profile、用“使用默认值”显式清除已有覆盖、重新运行 setup。预览通过后才写入，且只修改标记块。每个 Shell 还有**安装/修复 loader** 与**移除 loader** 按钮：点击后调用共享 core 计划并弹出影响确认对话框（目标路径、当前 loader 状态、将写入/替换/移除的标记块、启用/禁用意图、备份与保留数、共享 profile 提示、数据边界），确认后才通过异步 Tauri 命令应用；结果显示在对应 Shell 行并刷新状态，错误保留在对话框中；WSL 行禁用按钮并显示发行版内集成提示，缺少 profile 目标时同样禁用并说明原因；未保存的路径编辑草稿不会被清空。
- **保存预检（严格）**：GUI 创建/编辑别名时，若目标 Shell 未启用或 loader 无效，保存被拦截并保留草稿，提供“打开 Shell 设置”按钮；不会静默保存不会生效的别名。`--allow-missing-loader` 仅属于 CLI；CLI 与 GUI 现在共用 core 的预检规则。启动状态读取失败时显示可重试提示。
- **自动同步**：GUI 创建/更新/删除/启停别名成功后，若 `runtime.auto_sync = true`，在一次数据库写入后同步受影响的 Shell（更新为旧 ∪ 新集合），并在页面上显示每个 Shell 的结果与 reload 命令；同步失败、loader 缺失（新终端不会加载）都会明确警告，不伪装成功。导入预览不同步，确认导入后同步一次。设置页可关闭自动同步。检测/保存/同步等较重的 Tauri 命令在 UI 线程之外执行；启动状态只探测一次并与设置页/别名向导共享。
- 检测边界同 CLI：无法保证发现所有安装方式；始终列出四个 Shell 并允许手动路径。版本探测有约 2 秒上限，失败只表示版本未知。GUI 不自动 reload 当前终端、不写环境变量/注册表、不修改标记块以外的 profile 内容。

### TUI 首次集成、启动检查与自动同步

- **首次启动**：配置根下没有 `config.toml` 时打开共享的 Shell 集成界面，列出全部四个 Shell 及 detected/路径/版本/WSL/loader 状态；`Space` 勾选、`Enter` 预览、`r` 重新检测、`q` 跳过。检测本身不会启用任何 Shell；默认只勾选已启用或已有有效 loader 的 Shell。确认后写入 `shells.enabled`、只安装缺失/不匹配的 loader、同步一次并显示 reload 命令。未检测到的 Shell 提供三选项（安装并加入 PATH 后重启 / 手动填写 executable+profile / 取消）；WSL 仅接受原生 Windows 路径或提示在发行版内运行 `doctor`。`q` 跳过会持久化空的 `shells.enabled`，之后只显示紧凑的“尚未配置”提示。
- **后续启动**：后台只探测已启用 Shell 的 loader/executable 与新检测到的 Shell。失效时显示一次性模态提示：`Enter` 重新启用（进入同一预览流程）、`i` 仅本次会话忽略、`d` 持久化禁用。新检测到但未启用的非 WSL Shell 可启用或 `d` 持久化忽略（写入 `shells.seen`），同一安装不会反复提示；换路径重装后再次提示一次。正常时静默，不弹完整向导。
- **设置页 Shell 面板**：`S` → `shells.enabled` 字段打开，逐 Shell 启用/禁用（禁用持久化）、重新检测、查看 loader 状态/路径、`e` 编辑 executable/profile、`c` 预览“使用默认值”清除覆盖、`Enter` 预览并应用。应用是幂等的，只修改标记块。`i` 对当前行执行**安装/修复 loader**（缺失写入、过期/手动修改/位置移动/指向其他配置根的块替换或移到末尾），`u` 执行**移除 loader**（只移除标记块后禁用意图）；两者都先打开影响确认模态框，`y` 确认、`n`/`Esc` 取消，结果显示并刷新行/计划。WSL 行与不安全/不可读/无目标/配置错误的 profile 会在模态框前拒绝并说明原因；共享 profile 在确认框提示；备份目录与保留数、数据库/生成文件/目标文件不受影响都会显示。
- **保存预检（严格）**：编辑器里的 Shell 选择显示 `[enabled]`/`[disabled]`/`[not installed]`/loader invalid。目标 Shell 未启用或 loader 无效时 `Ctrl+S` 被拦截并保留草稿；`e`/`Enter` 打开同一启用流程，`Esc` 保留草稿不保存。TUI 没有 `--allow-missing-loader`。
- **自动同步**：TUI 创建/更新/删除/重命名/启停别名成功后，若 `runtime.auto_sync = true`（默认），在数据库提交后后台同步一次受影响的 Shell（更新为旧 ∪ 新集合）；确认导入同步一次，导入预览不同步。结果页逐 Shell 显示状态、生成文件、loader 与 reload 命令；同步失败或 loader 缺失会明确警告，但不会回滚已提交的数据库。UI 不阻塞，`s` 仍是手动重试/修复。
- 检测边界同 CLI；TUI 不自动 reload、不写环境变量/注册表、不修改标记块以外的 profile 内容。与 GUI 共用同一 `config.toml`、`aliases.db` 和 `shells.enabled`。

- Bash/Zsh 使用 `source '<config-root>/generated/bash.sh'`。
- PowerShell 使用 `. '<config-root>\generated\powershell7.ps1'`；开头的 `.` 是 **点源（dot-source）运算符**，不是逗号，表示在当前会话中运行该文件。

重载会让当前 Shell 重新读取生成文件，适用于别名变更后或在已打开的 Shell 中同步后；新 Shell/终端会通过 loader 自动加载。重载不会修改数据库。

目标类型（`--target-type`）只是分类/校验元数据，不会自动添加解释器。要运行 `python test.py`，请设置 `--exec python --arg test.py`，不要写成 `--exec "python test.py"`。各类型的运行时行为见 [docs/cli-commands.md](docs/cli-commands.md#target-type-semantics)。

## 终端 UI（TUI）

```bash
aliasmgr tui
aliasmgr --config-dir /tmp/aliasmgr-demo tui
```

需要交互式终端（stdin/stdout 均为 TTY）；管道、CI 或重定向输出中会立即报错退出（退出码 1），不会挂起或输出转义序列。最小可用尺寸 80x24；≥120 列时列表与详情双栏，80–119 列窄屏用 `Enter` 打开详情、`Tab` 在列表/详情间切换焦点、`Esc` 返回；更小尺寸只接受 `q`/`Ctrl+C` 并显示明确的“终端太小”提示，其余按键不会触发任何操作。

常用键：`↑/↓` 或 `j/k` 移动，`Enter` 详情，`/` 搜索，`n` 新建，`e` 编辑，`r` 重命名，`Space` 启用/禁用，`d` 删除，`s` 后台同步，`p` 按别名预览（`f` 切换整文件回退），`D` Doctor，`t` 标签面板（显示每个标签的数量，`Space` 多选，AND 语义与 CLI `--tag` 一致），`o`/`O` 在 `name`/`updated_at`/`created_at`/`target_type`/`enabled` 间切换排序并切换升降序（顶部显示当前排序），`v` 进入多选模式（`Space` 标记、`a` 全选可见、`e`/`u` 批量启停、`d` 批量删除需确认并列出受影响 Shell 与墓碑、`t`/`T` 批量加/去标签、`Esc` 退出；逐项结果与部分失败摘要、成功后按受影响 Shell 自动同步一次），`R` 手动刷新，`I` 导入，`X` 导出，`S` 编辑共享配置，`U` 卸载预览与确认（保留/清除），`L` 切换中英文（立即重绘并写回共享配置），`?` 帮助，`q`/`Ctrl+C` 退出；同步结果页 `r` 仅重试失败的 Shell，`Esc` 清除已应用的搜索/标签/排序筛选。编辑时 `Tab` 切换字段、`Ctrl+S` 保存、`Esc` 取消；固定参数逐行编辑（空格、引号、空字符串、CJK 与 `{{args}}` 原样保留，不做拆分或求值）。底部键栏按逻辑分组（导航 / 编辑操作 / 同步查看 / 配置 / 帮助退出），快捷键使用主强调色加粗、标签使用中性色，仅组间用 `│`、组内用 `·`；`ALIASMGR_TUI_ASCII=1` 时回退为 `|`/`-`，80x24 优先保留高优先级整组并丢弃低优先级整组而不截断单个键位，状态行始终保留，删除提示带 `(!)`。

TUI 复用同一 SQLite、校验、同步、Doctor、loader 与 Shell 适配器；保存会写数据库并在 `runtime.auto_sync` 开启时后台同步受影响的 Shell，同步后仍需用户手动执行显示的 reload 命令。首次启动提供 Shell 集成向导，后续启动只做失效检查；添加/编辑前严格检查目标 Shell 的启用状态与 loader。详情区区分四层状态：DB 已写入 / 生成文件已更新 / loader 已安装 / 当前终端是否已加载（未知）。环境变量值默认显示为 `***`，生成预览在渲染前即脱敏。

完整快捷键、目标类型语义与限制见 [docs/tui.md](docs/tui.md)。
## 构建 GUI（预发布）

```bash
cd crates/aliasmgr-gui/ui
npm ci
npm run build
cd ../..
cargo build --release --manifest-path crates/aliasmgr-gui/src-tauri/Cargo.toml
```

Windows 需要 WebView2 Runtime；Linux 需要 WebKitGTK 4.1 等原生依赖。GUI 的真实窗口、视觉与交互验收仍属预发布阶段，不在当前 CLI 发布门禁内。

Windows 安装包构建（`cargo tauri build --bundles nsis,msi`）会通过 `crates/aliasmgr-gui/src-tauri/tauri.conf.json` 引入 `installer-hooks.nsh`（NSIS `installerHooks`）与 `uninstall.wxs`（WiX `fragmentPaths` + `componentGroupRefs`）。无头卸载 helper 与 hook 契约可用 `scripts/verify-installer-uninstall.ps1 -HelperPath <aliasmgr-gui.exe>`（PowerShell 5.1/7，隔离临时根目录，不运行安装器）验证；不得在开发机真实用户 profile 上运行安装器/卸载器。

## 命令

`add`、`remove`、`update`、`rename`、`get`、`find`、`list`、`enable`、`disable`、`sync`、`reload`、`doctor`、`tui`、`shell detect`、`shell enable`、`shell disable`、`shell install`、`shell uninstall`、`import`、`export`、`uninstall`、`language`。

完整参数与退出码见 [docs/cli-commands.md](docs/cli-commands.md) 和 [docs/exit-codes.md](docs/exit-codes.md)。

## 安全边界

- 普通生成路径不使用 `eval`、`Invoke-Expression` 或整行字符串求值；参数以数组形式传递
- 高级 Shell 模式与 `RawShellCommand` 被拒绝
- loader 只操作 `# >>> Alias Manager >>>` / `# <<< Alias Manager <<<` 之间的内容；标记不成对/重复/顺序错误时报错且不重写；移除 loader 只删除标记块，保留其他 profile 内容、数据库、生成文件与备份，不删除任何用户目标文件
- 导入/导出过滤 `PASSWORD`、`TOKEN`、`SECRET`、`API_KEY` 等敏感环境变量
- 卸载不会删除被引用的 EXE/BAT/CMD/PY/PS1/SH/JAR 目标文件

详见 [docs/security.md](docs/security.md)。

## 文档

- [docs/cli-commands.md](docs/cli-commands.md)：CLI 命令契约
- [docs/exit-codes.md](docs/exit-codes.md)：退出码
- [docs/limitations.md](docs/limitations.md)：已知限制
- [docs/security.md](docs/security.md)：安全边界
- [docs/restrictions.md](docs/restrictions.md)：限行（执行目录限制）语义与限制
- [docs/uninstall.md](docs/uninstall.md)：卸载语义
- [docs/architecture.md](docs/architecture.md)：架构说明
- [docs/tui.md](docs/tui.md)：TUI 使用说明、快捷键、目标类型语义与限制

## 许可

MIT，见 [LICENSE](LICENSE)。
