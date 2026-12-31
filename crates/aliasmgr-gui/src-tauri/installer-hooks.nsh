; Alias Manager NSIS uninstall hooks for the Tauri `setup.exe`.
;
; Wired through `bundle.windows.nsis.installerHooks` in tauri.conf.json and
; included by Tauri's installer.nsi. Tauri's NSIS template inserts
; NSIS_HOOK_PREUNINSTALL at the top of Section Uninstall, i.e. before it
; deletes the application binary and resources. The hook only calls the
; installed GUI binary's headless uninstall helper; all marker, backup, purge
; whitelist and blocker logic stays in aliasmgr-core via the helper.
;
; Policy:
; - Default is retain (remove loader blocks, keep database/generated files).
; - The cleanup helper is checked BEFORE any Retain/Purge prompt: when it is
;   missing the user gets a single localized warning (no meaningless choice)
;   and nothing is changed (F2-12).
; - Interactive uninstallers ask with a Yes/No dialog; Yes (default) = retain,
;   No = purge. Cancelling on the earlier confirmation page never reaches this
;   section, so nothing is cleaned.
; - Silent (`/S`) and passive (`/P`) uninstallers never prompt and default to
;   retain. `/ALIASMGR_PURGE=1` explicitly selects purge (also skips the
;   prompt in interactive mode). `/P` and `/UPDATE` are parsed from `$CMDLINE`
;   rather than relying on internal Tauri template variables.
; - `/UPDATE` skips cleanup so updater-driven updates do not remove loaders.
; - Tauri's running-app check runs before any prompt or cleanup, so cancelling
;   that prompt (or a failed silent kill) leaves both the app and all loader
;   blocks/alias data untouched. The template's later check observes no running
;   process after this one.
; - Missing helper or non-zero helper exit shows a warning with residual
;   locations in interactive mode (DetailPrint only when silent/passive) and
;   the uninstall continues. No user paths or environment values are logged.
; - Interaction prompts AND DetailPrint lines are bilingual: `$LANGUAGE == 2052`
;   (SimpChinese) shows Simplified Chinese, everything else shows English. The
;   installer declares `languages: ["English", "SimpChinese"]` so built-in NSIS
;   pages localize too.

!ifndef ALIASMGR_INSTALLER_HOOKS_INCLUDED
!define ALIASMGR_INSTALLER_HOOKS_INCLUDED

Var AliasMgrCleanupMode
Var AliasMgrPurgeOption
Var AliasMgrCmdOption
Var AliasMgrCleanupExit
Var AliasMgrInteractive
Var AliasMgrIsPassive
Var AliasMgrIsUpdate

!macro NSIS_HOOK_PREUNINSTALL
  StrCpy $AliasMgrCleanupMode "retain"
  StrCpy $AliasMgrCleanupExit "0"

  ; Parse /P and /UPDATE from the command line directly. These are the same
  ; switches Tauri's template accepts, without depending on its private
  ; passive/update variables.
  StrCpy $AliasMgrIsPassive "0"
  ClearErrors
  StrCpy $AliasMgrCmdOption ""
  ${GetOptions} $CMDLINE "/P" $AliasMgrCmdOption
  ${IfNot} ${Errors}
    StrCpy $AliasMgrIsPassive "1"
  ${EndIf}

  StrCpy $AliasMgrIsUpdate "0"
  ClearErrors
  StrCpy $AliasMgrCmdOption ""
  ${GetOptions} $CMDLINE "/UPDATE" $AliasMgrCmdOption
  ${IfNot} ${Errors}
    StrCpy $AliasMgrIsUpdate "1"
  ${EndIf}

  StrCpy $AliasMgrInteractive "1"
  ${If} ${Silent}
  ${OrIf} $AliasMgrIsPassive == "1"
    StrCpy $AliasMgrInteractive "0"
  ${EndIf}

  ; Updater-driven uninstall: skip cleanup entirely.
  ${If} $AliasMgrIsUpdate == "1"
    ${If} $LANGUAGE == 2052
      DetailPrint "Alias Manager：更新期间跳过卸载清理。"
    ${Else}
      DetailPrint "Alias Manager: uninstall cleanup skipped during update."
    ${EndIf}
    Goto aliasmgr_cleanup_done
  ${EndIf}

  ; Refuse to clean while the app is still running: Tauri's own check may
  ; prompt to kill it or abort on failure/cancel, so running it before any
  ; cleanup guarantees a cancelled prompt leaves data untouched.
  !ifmacrodef CheckIfAppIsRunning
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !endif

  ; F2-12: check the cleanup helper before asking Retain/Purge. A missing
  ; helper means no choice could take effect, so show one localized warning and
  ; leave the profiles/data untouched.
  ${IfNot} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    ${If} $LANGUAGE == 2052
      DetailPrint "Alias Manager：缺少清理程序，未更改加载器或数据。"
    ${Else}
      DetailPrint "Alias Manager: cleanup helper missing; no loader blocks or alias data were changed."
    ${EndIf}
    ${If} $AliasMgrInteractive == "1"
      ${If} $LANGUAGE == 2052
        MessageBox MB_OK|MB_ICONEXCLAMATION|MB_TOPMOST "Alias Manager 清理无法运行，因为已安装的清理程序（$INSTDIR\${MAINBINARYNAME}.exe）缺失。$\r$\n$\r$\n未更改任何加载器片段或别名数据。请检查 Shell 配置文件是否残留 Alias Manager 标记，并查看 %LOCALAPPDATA%\alias-manager（aliases.db、aliases.db.open.lock、generated\、operation.journal）。config.toml、backups\ 和被引用的目标文件未被改动。"
      ${Else}
        MessageBox MB_OK|MB_ICONEXCLAMATION|MB_TOPMOST "Alias Manager cleanup could not run because the installed helper ($INSTDIR\${MAINBINARYNAME}.exe) is missing.$\r$\n$\r$\nNo loader blocks or alias data were changed. Check your shell profiles for Alias Manager markers and review %LOCALAPPDATA%\alias-manager (aliases.db, aliases.db.open.lock, generated\, operation.journal). config.toml, backups\ and referenced target files were not touched."
      ${EndIf}
    ${EndIf}
    Goto aliasmgr_cleanup_done
  ${EndIf}

  ClearErrors
  StrCpy $AliasMgrPurgeOption ""
  ${GetOptions} $CMDLINE "/ALIASMGR_PURGE=" $AliasMgrPurgeOption
  ${IfNot} ${Errors}
  ${AndIf} $AliasMgrPurgeOption == "1"
    StrCpy $AliasMgrCleanupMode "purge"
  ${ElseIf} $AliasMgrInteractive == "1"
    ; zh-CN (Simplified Chinese, language id 2052) gets a Chinese prompt so the
    ; Retain/Purge decision is never presented only in English.
    ${If} $LANGUAGE == 2052
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON1|MB_TOPMOST "选择如何处理 Alias Manager 数据。$\r$\n$\r$\n“是” - 保留数据（推荐，默认）$\r$\n从 Shell 配置文件中移除 Alias Manager 加载器片段，并保留生成文件、aliases.db、aliases.db.open.lock、operation.journal、config.toml 和备份。现有 Shell 别名继续可用。$\r$\n$\r$\n“否” - 删除别名数据（清除）$\r$\n还会删除生成的别名定义文件、aliases.db、aliases.db.open.lock 和 operation.journal。备份、config.toml 以及所有被引用的目标文件都会保留。$\r$\n$\r$\n无论选择哪项，Alias Manager 程序文件都会被卸载。" IDNO aliasmgr_purge_data IDCANCEL aliasmgr_keep_data
    ${Else}
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON1|MB_TOPMOST "Choose how to handle your Alias Manager data.$\r$\n$\r$\nYes - Keep data (recommended, default)$\r$\nRemoves Alias Manager loader blocks from your shell profiles and KEEPS generated files, aliases.db, aliases.db.open.lock, operation.journal, config.toml and backups. Existing shell aliases keep working.$\r$\n$\r$\nNo - Delete alias data (purge)$\r$\nAlso deletes generated definition files, aliases.db, aliases.db.open.lock and operation.journal. Backups, config.toml and all referenced target files are kept.$\r$\n$\r$\nThe Alias Manager application files are uninstalled either way." IDNO aliasmgr_purge_data IDCANCEL aliasmgr_keep_data
    ${EndIf}
    ; IDYES (default) and any unexpected return keep data.
    Goto aliasmgr_choose_done
  aliasmgr_purge_data:
    StrCpy $AliasMgrCleanupMode "purge"
    Goto aliasmgr_choose_done
  aliasmgr_keep_data:
    StrCpy $AliasMgrCleanupMode "retain"
  ${EndIf}
  aliasmgr_choose_done:

  ${If} $AliasMgrCleanupMode == "purge"
    nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --uninstall --purge-aliases --yes --log-temp'
    Pop $AliasMgrCleanupExit
  ${Else}
    nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --uninstall --retain --yes --log-temp'
    Pop $AliasMgrCleanupExit
  ${EndIf}

  StrCmp $AliasMgrCleanupExit "0" aliasmgr_cleanup_ok
    ${If} $LANGUAGE == 2052
      DetailPrint "Alias Manager 清理失败（退出代码 $AliasMgrCleanupExit）；程序文件仍会被移除。"
    ${Else}
      DetailPrint "Alias Manager cleanup failed (exit code $AliasMgrCleanupExit); application files will still be removed."
    ${EndIf}
    ${If} $AliasMgrInteractive == "1"
      ${If} $LANGUAGE == 2052
        MessageBox MB_OK|MB_ICONEXCLAMATION|MB_TOPMOST "Alias Manager 清理未完成（退出代码 $AliasMgrCleanupExit）。$\r$\n$\r$\nAlias Manager 程序文件仍会被移除，但部分清理可能不完整：$\r$\n- Shell 配置文件：检查 Bash/Zsh/PowerShell 配置文件中是否有残留的 Alias Manager 标记$\r$\n- 别名数据：%LOCALAPPDATA%\alias-manager（aliases.db、aliases.db.open.lock、generated\、operation.journal）$\r$\n- 有意保留：config.toml、backups\ 和所有被引用的目标文件$\r$\n$\r$\n修复问题（例如配置文件不可读或格式错误）后重新运行清理，或重新安装 Alias Manager 并使用其卸载界面。摘要日志可能位于 %TEMP%\aliasmgr-uninstall.log。"
      ${Else}
        MessageBox MB_OK|MB_ICONEXCLAMATION|MB_TOPMOST "Alias Manager cleanup did not finish (exit code $AliasMgrCleanupExit).$\r$\n$\r$\nThe Alias Manager application files will still be removed, but some cleanup may be incomplete:$\r$\n- shell profiles: check Bash/Zsh/PowerShell profile files for leftover Alias Manager markers$\r$\n- alias data: %LOCALAPPDATA%\alias-manager (aliases.db, aliases.db.open.lock, generated\, operation.journal)$\r$\n- kept on purpose: config.toml, backups\ and every referenced target file$\r$\n$\r$\nFix the problem (for example an unreadable or malformed profile) and run the cleanup again, or reinstall Alias Manager and use its Uninstall screen. A summary log may be at %TEMP%\aliasmgr-uninstall.log."
      ${EndIf}
    ${EndIf}
    Goto aliasmgr_cleanup_done

  aliasmgr_cleanup_ok:
    ${If} $LANGUAGE == 2052
      DetailPrint "Alias Manager 清理完成（$AliasMgrCleanupMode）。"
    ${Else}
      DetailPrint "Alias Manager cleanup completed ($AliasMgrCleanupMode)."
    ${EndIf}

  aliasmgr_cleanup_done:
!macroend

!endif
