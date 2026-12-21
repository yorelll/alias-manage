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
    DetailPrint "Alias Manager: uninstall cleanup skipped during update."
    Goto aliasmgr_cleanup_done
  ${EndIf}

  ; Refuse to clean while the app is still running: Tauri's own check may
  ; prompt to kill it or abort on failure/cancel, so running it before the
  ; retain/purge dialog guarantees a cancelled prompt leaves data untouched.
  !ifmacrodef CheckIfAppIsRunning
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !endif

  ClearErrors
  StrCpy $AliasMgrPurgeOption ""
  ${GetOptions} $CMDLINE "/ALIASMGR_PURGE=" $AliasMgrPurgeOption
  ${IfNot} ${Errors}
  ${AndIf} $AliasMgrPurgeOption == "1"
    StrCpy $AliasMgrCleanupMode "purge"
  ${ElseIf} $AliasMgrInteractive == "1"
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON1|MB_TOPMOST "Choose how to handle your Alias Manager data.$\r$\n$\r$\nYes - Keep data (recommended, default)$\r$\nRemoves Alias Manager loader blocks from your shell profiles and KEEPS generated files, aliases.db, aliases.db.open.lock, operation.journal, config.toml and backups. Existing shell aliases keep working.$\r$\n$\r$\nNo - Delete alias data (purge)$\r$\nAlso deletes generated definition files, aliases.db, aliases.db.open.lock and operation.journal. Backups, config.toml and all referenced target files are kept.$\r$\n$\r$\nThe Alias Manager application files are uninstalled either way." IDNO aliasmgr_purge_data IDCANCEL aliasmgr_keep_data
    ; IDYES (default) and any unexpected return keep data.
    Goto aliasmgr_choose_done
  aliasmgr_purge_data:
    StrCpy $AliasMgrCleanupMode "purge"
    Goto aliasmgr_choose_done
  aliasmgr_keep_data:
    StrCpy $AliasMgrCleanupMode "retain"
  ${EndIf}
  aliasmgr_choose_done:

  ${IfNot} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    DetailPrint "Alias Manager cleanup helper missing: no loader blocks or alias data were changed."
    ${If} $AliasMgrInteractive == "1"
      MessageBox MB_OK|MB_ICONEXCLAMATION|MB_TOPMOST "Alias Manager cleanup could not run because the installed helper ($INSTDIR\${MAINBINARYNAME}.exe) is missing.$\r$\n$\r$\nNo loader blocks or alias data were changed. Check your shell profiles for Alias Manager markers and review %LOCALAPPDATA%\alias-manager (aliases.db, aliases.db.open.lock, generated\, operation.journal). config.toml, backups\ and referenced target files were not touched."
    ${EndIf}
    Goto aliasmgr_cleanup_done
  ${EndIf}

  ${If} $AliasMgrCleanupMode == "purge"
    nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --uninstall --purge-aliases --yes --log-temp'
    Pop $AliasMgrCleanupExit
  ${Else}
    nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --uninstall --retain --yes --log-temp'
    Pop $AliasMgrCleanupExit
  ${EndIf}

  StrCmp $AliasMgrCleanupExit "0" aliasmgr_cleanup_ok
    DetailPrint "Alias Manager cleanup failed (exit code $AliasMgrCleanupExit); application files will still be removed."
    ${If} $AliasMgrInteractive == "1"
      MessageBox MB_OK|MB_ICONEXCLAMATION|MB_TOPMOST "Alias Manager cleanup did not finish (exit code $AliasMgrCleanupExit).$\r$\n$\r$\nThe Alias Manager application files will still be removed, but some cleanup may be incomplete:$\r$\n- shell profiles: check Bash/Zsh/PowerShell profile files for leftover Alias Manager markers$\r$\n- alias data: %LOCALAPPDATA%\alias-manager (aliases.db, aliases.db.open.lock, generated\, operation.journal)$\r$\n- kept on purpose: config.toml, backups\ and every referenced target file$\r$\n$\r$\nFix the problem (for example an unreadable or malformed profile) and run the cleanup again, or reinstall Alias Manager and use its Uninstall screen. A summary log may be at %TEMP%\aliasmgr-uninstall.log."
    ${EndIf}
    Goto aliasmgr_cleanup_done

  aliasmgr_cleanup_ok:
    DetailPrint "Alias Manager cleanup completed ($AliasMgrCleanupMode)."

  aliasmgr_cleanup_done:
!macroend

!endif
