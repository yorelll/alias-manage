# Alias Manager

跨平台命令别名管理器，支持 Linux 与 Windows，统一管理 **Bash、Zsh、PowerShell 5.1、PowerShell 7** 的别名。提供命令行（CLI）、终端界面（TUI）与图形界面（GUI）三个入口，共用同一个 SQLite 数据库与配置根。

- SQLite（`<config-root>/aliases.db`）是唯一事实来源；各 Shell 的生成脚本是可重建的派生文件。
- 普通执行路径使用结构化 argv，不使用整行字符串求值；用户 RC/Profile 只写入一个带标记的 loader 块。
- 保存别名后自动同步生成文件；首次使用通过交互式 `doctor` 或 TUI/GUI 首次引导启用 Shell 并安装 loader。

## 功能概览

- 别名增删改查、启用/禁用、重命名、精确/模糊搜索、标签过滤、排序、描述/备注
- 限行（执行目录限制）：白名单/黑名单，为每个别名生成目录守卫
- 结构化参数、工作目录、环境变量、`{{args}}` 占位符
- 保存即完成（auto-sync）；统一 `reload` 命令提示
- 首次 Shell 集成：交互式 `doctor`、TUI/GUI 引导、loader 状态检测/安装/修复/移除
- 统一 JSON/TOML 导入/导出，敏感环境变量过滤，跨 Shell 迁移
- TUI：列表/搜索/标签/排序、编辑、批量操作、预览、同步、Doctor、导入导出、设置、卸载
- GUI（Tauri 2）：别名管理、向导、同步、Doctor、Shell 设置、导入、卸载；含 NSIS/MSI 卸载集成
- 共享语言模式：默认英文，可在 CLI/TUI/GUI 切换为中文
- 保留式（retain，默认）/清除式（purge）卸载；从不删除用户引用的目标文件

## 下载与安装

预发布构建发布在 GitHub Releases（`v*-prerelease` tag），包含：

- CLI：`aliasmgr-linux-x86_64-<version>`、`aliasmgr-windows-x86_64-<version>.exe`
- GUI：Linux `.AppImage` / `.deb`、Windows `-setup.exe`（NSIS）/ `.msi`
- `SHA256SUMS`、`manifest.json`

下载后请用 `SHA256SUMS` 校验；当前产物未签名。

> **卸载与数据保留（Windows MSI / NSIS）**：卸载默认 **Retain**——只移除 Shell 配置中的 Alias Manager 标记块，保留 `aliases.db`、生成文件、设置与备份。NSIS `setup.exe` 交互卸载会询问 Keep data（默认）/ Delete alias data；**MSI 卸载不弹选择框**（系统默认 Retain）。要彻底删除别名数据，请运行 `msiexec /x <msi> ALIASMGR_PURGE=1`，或卸载后在 GUI（Settings → Danger zone → Delete everything）/ TUI（`U` 后选 Purge）/ CLI 执行 `aliasmgr uninstall --purge-aliases --yes`。详见用户指南第 9 节。
>
> NSIS 安装/卸载界面支持简体中文与英文；Linux `.deb` 的 `postrm` 仅打印提示，不会自动修改 Shell 配置；`.deb` 只包含 `aliasmgr-gui`，卸载后需从同一发布获取独立的 `aliasmgr` CLI 并运行 `aliasmgr uninstall`（或手动移除 Shell 配置中的 Alias Manager 标记块）来清理 Shell 集成。别名数据默认位于 `~/.config/alias-manager`。

## 快速开始

```bash
# 首次使用：检测并启用需要的 Shell（交互式；非交互环境请看用户指南）
aliasmgr doctor

# 添加别名（保存后自动同步；默认会检查目标 Shell 已启用且 loader 有效）
aliasmgr add gs --exec git --arg status --shell bash --shell zsh --tag git

aliasmgr list
aliasmgr find gs
aliasmgr reload --print --shell bash   # 在当前 Shell 手动加载生成文件
aliasmgr tui                           # 打开终端界面
```

GUI：首次启动会显示可跳过的 Shell 集成引导，之后在别名页面管理别名。TUI/GUI 首次引导、loader 管理、批量操作、导入导出与卸载等完整说明见用户指南。

已打开的父 Shell 不会被 CLI 子进程自动更新：执行显示的 `reload` 命令（PowerShell 使用点源 `. '...ps1'`，Bash/Zsh 使用 `source '...sh'`）或重新打开终端后生效。新终端会通过已安装的 loader 自动加载。

## 配置根

优先级：`--config-dir <PATH>` → `ALIASMGR_CONFIG_DIR`（非空）→ 平台默认（Windows：`%LOCALAPPDATA%\alias-manager`，其次 `%APPDATA%\alias-manager`；Linux：`$XDG_CONFIG_HOME/alias-manager`，其次 `$HOME/.config/alias-manager`）。

CLI、TUI、GUI 始终读写同一个 `<config-root>/aliases.db`；配置目录在应用启动时固定，不能在 GUI 内修改。

## 文档

- **[用户指南](docs/user-guide.md)**：安装、首次 Shell 集成、CLI/TUI/GUI 使用、配置、导入导出、限行、语言、卸载、安全边界与故障排查。

## 从源码构建

需要 Rust stable（版本见 `rust-toolchain.toml`）；Windows 下 `rusqlite` 使用 bundled SQLite，需要 MinGW-w64 `gcc` 在 `PATH` 中（Git Bash 可 `export PATH="/d/mingw64/bin:$PATH"`）。

```bash
cargo build --release -p aliasmgr-cli              # 含 TUI
cargo build --release -p aliasmgr-cli --no-default-features  # 纯 CLI
```

GUI 构建需要 Node.js 18+ 及对应平台的 Tauri 原生依赖，详见用户指南的“从源码构建”。

## 许可

MIT，见 [LICENSE](LICENSE)。
