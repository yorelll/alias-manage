# verify-installer-uninstall.ps1
#
# Script-level verification for the R2.5 installer uninstall helper and the
# NSIS/MSI hook assets. Runs the built GUI binary in headless `--uninstall`
# mode against isolated temporary config roots and user-profile directories.
# Never executes an installer/uninstaller and never touches real user profiles,
# environment variables or the registry.
#
# Compatible with Windows PowerShell 5.1 and PowerShell 7 (pwsh).
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts\verify-installer-uninstall.ps1 `
#     -HelperPath crates\aliasmgr-gui\src-tauri\target\release\aliasmgr-gui.exe
#
# Optional:
#   -MakensisPath <makensis.exe>  Also compile the NSIS hook against a tiny
#                                 syntax harness (compile only, never executed).

param(
    [string]$HelperPath = "",
    [string]$RepoRoot = "",
    [string]$MakensisPath = "",
    [switch]$KeepTemp
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($RepoRoot)) {
    $RepoRoot = Split-Path -Parent $PSScriptRoot
}
if ([string]::IsNullOrWhiteSpace($HelperPath)) {
    Write-Error "HelperPath is required (built aliasmgr-gui.exe)."
    exit 2
}
$HelperPath = [System.IO.Path]::GetFullPath($HelperPath)
if (-not (Test-Path -LiteralPath $HelperPath)) {
    Write-Error "Helper not found: $HelperPath"
    exit 2
}

$SrcTauri = Join-Path $RepoRoot "crates\aliasmgr-gui\src-tauri"
$HookPath = Join-Path $SrcTauri "installer-hooks.nsh"
$WixPath = Join-Path $SrcTauri "uninstall.wxs"
$ConfigPath = Join-Path $SrcTauri "tauri.conf.json"

$TempRoot = Join-Path $env:TEMP ("aliasmgr-installer-verify-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TempRoot | Out-Null

$script:Results = New-Object System.Collections.ArrayList

function Write-Utf8NoBom {
    param([string]$Path, [string]$Content)
    $parent = Split-Path -Parent $Path
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }
    $encoding = New-Object -TypeName System.Text.UTF8Encoding -ArgumentList $false
    [System.IO.File]::WriteAllText($Path, $Content, $encoding)
}

function Read-Text {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return "" }
    return [System.IO.File]::ReadAllText($Path)
}

function Add-Result {
    param([string]$Id, [string]$Status, [string]$Detail)
    [void]$script:Results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail })
    Write-Host ("[{0}] {1}: {2}" -f $Status, $Id, $Detail)
}

function Quote-Arg {
    param([string]$Value)
    if ($Value -eq "") { return '""' }
    if ($Value -match '[\s"]') {
        return '"' + ($Value -replace '"', '\"') + '"'
    }
    return $Value
}

function Invoke-Helper {
    param([string[]]$Arguments)
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $HelperPath
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $quoted = @()
    foreach ($arg in $Arguments) { $quoted += (Quote-Arg $arg) }
    $psi.Arguments = ($quoted -join " ")
    $process = [System.Diagnostics.Process]::Start($psi)
    $stdout = $process.StandardOutput.ReadToEnd()
    $stderr = $process.StandardError.ReadToEnd()
    $process.WaitForExit()
    return [pscustomobject]@{
        ExitCode = $process.ExitCode
        StdOut = $stdout
        StdErr = $stderr
    }
}

function New-Scenario {
    param([string]$Name)
    $base = Join-Path $TempRoot $Name
    $root = Join-Path $base "cfg"
    $HomeDir = Join-Path $base "home"
    New-Item -ItemType Directory -Force -Path (Join-Path $root "generated"), (Join-Path $root "backups\rc"), (Join-Path $root "backups\db"), (Join-Path $root "targets"), $HomeDir | Out-Null
    foreach ($rel in @("generated\bash.sh", "generated\zsh.sh", "generated\powershell5.ps1", "generated\powershell7.ps1")) {
        Write-Utf8NoBom (Join-Path $root $rel) "generated`n"
    }
    Write-Utf8NoBom (Join-Path $root "aliases.db") "db`n"
    Write-Utf8NoBom (Join-Path $root "operation.journal") "state=completed`n"
    Write-Utf8NoBom (Join-Path $root "config.toml") "[runtime]`n"
    Write-Utf8NoBom (Join-Path $root "backups\rc\old.bak") "old backup`n"
    Write-Utf8NoBom (Join-Path $root "backups\db\old.db") "old db`n"
    Write-Utf8NoBom (Join-Path $root "unrelated.txt") "user file`n"
    Write-Utf8NoBom (Join-Path $root "targets\tool.py") "print('keep')`n"
    return [pscustomobject]@{ Base = $base; Root = $root; Home = $HomeDir }
}

function Add-ManagedProfile {
    param([string]$Path, [string]$Before, [string]$After)
    $block = "# >>> Alias Manager >>>`n# managed block, do not edit by hand`nexport ALIASMGR_TEST=1`n# <<< Alias Manager <<<`n"
    Write-Utf8NoBom $Path ($Before + $block + $After)
}

function Add-DefaultProfiles {
    param($Scenario)
    Add-ManagedProfile (Join-Path $Scenario.Home ".bashrc") "user before`n" "user after`n"
    Add-ManagedProfile (Join-Path $Scenario.Home ".zshrc") "zsh user`n" ""
    if ($env:OS -eq "Windows_NT") {
        Add-ManagedProfile (Join-Path $Scenario.Home "Documents\WindowsPowerShell\Microsoft.PowerShell_profile.ps1") "ps5 user`n" ""
        Add-ManagedProfile (Join-Path $Scenario.Home "Documents\PowerShell\Microsoft.PowerShell_profile.ps1") "ps7 user`n" ""
    }
}

function Assert-True {
    param([string]$Id, [bool]$Condition, [string]$Message)
    if (-not $Condition) {
        Add-Result $Id "FAIL" ("assertion failed: " + $Message)
        return $false
    }
    return $true
}

try {
    # ── Static hook / fragment contract ──────────────────────────────────
    $hook = Read-Text $HookPath
    $wix = Read-Text $WixPath
    $config = Read-Text $ConfigPath

    $ok = $true
    $ok = (Assert-True "H-001" ($hook -match '!macro NSIS_HOOK_PREUNINSTALL') "NSIS_HOOK_PREUNINSTALL macro missing") -and $ok
    $ok = (Assert-True "H-002" (($hook -match 'IDNO aliasmgr_purge_data') -and ($hook -match 'IDCANCEL aliasmgr_keep_data') -and ($hook -match 'MB_DEFBUTTON1') -and ($hook -match 'MB_YESNO') -and ($hook -notmatch 'IDYES aliasmgr_')) "NSIS prompt must default to retain with explicit No/cancel branches") -and $ok
    $ok = (Assert-True "H-003" (($hook -match '--uninstall --retain --yes --log-temp') -and ($hook -match '--uninstall --purge-aliases --yes --log-temp')) "NSIS hook must call helper with exact retain/purge flags") -and $ok
    $ok = (Assert-True "H-004" (($hook -match 'nsExec::ExecToLog') -and ($hook -match 'Pop \$AliasMgrCleanupExit')) "NSIS hook must invoke helper and capture exit code") -and $ok
    $ok = (Assert-True "H-005" (($hook -match 'IfNot\} \$\{FileExists\}') -and ($hook -match 'cleanup helper missing') -and ($hook -match '%LOCALAPPDATA%\\alias-manager') -and ($hook -match 'aliases.db, aliases.db.open.lock, generated\\, operation.journal')) "NSIS missing-helper fallback must warn with residual locations") -and $ok
    $ok = (Assert-True "H-006" (($hook -match 'did not finish \(exit code \$AliasMgrCleanupExit\)') -and ($hook -match 'application files will still be removed') -and ($hook -match '%TEMP%\\aliasmgr-uninstall\.log')) "NSIS helper failure must warn with exit code and residuals") -and $ok
    $ok = (Assert-True "H-007" (($hook -match '\$\{Silent\}') -and ($hook -match '\$\{GetOptions\} \$CMDLINE "/P"') -and ($hook -match '\$\{GetOptions\} \$CMDLINE "/UPDATE"') -and ($hook -match '\$AliasMgrIsPassive == "1"') -and ($hook -match '\$AliasMgrIsUpdate == "1"') -and ($hook -match 'skipped during update') -and ($hook -notmatch '\$PassiveMode') -and ($hook -notmatch '\$UpdateMode')) "NSIS silent/passive/update must parse CMDLINE and not prompt/clean silently") -and $ok
    $ok = (Assert-True "H-008" (($hook -match '/ALIASMGR_PURGE=') -and ($hook -notmatch '!macro NSIS_HOOK_POSTUNINSTALL')) "NSIS explicit purge switch or extra hooks must be absent/in place") -and $ok
    $ok = (Assert-True "H-009" (($hook -notmatch 'USERPROFILE') -and ($hook -notmatch 'TOKEN') -and ($hook -notmatch 'PASSWORD') -and ($hook -notmatch 'SECRET')) "NSIS hook must not log secrets/environment dumps") -and $ok
    $ok = (Assert-True "H-010" (($config -match '"installerHooks":\s*"installer-hooks\.nsh"') -and ($config -match '"fragmentPaths":\s*\[\s*"uninstall\.wxs"\s*\]') -and ($config -match '"componentGroupRefs":\s*\[\s*"AliasMgrUninstallActions"\s*\]')) "tauri.conf.json must wire NSIS hook and WiX fragment") -and $ok
    $checkGuard = $hook.IndexOf('!ifmacrodef CheckIfAppIsRunning')
    $checkCall = $hook.IndexOf('!insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"')
    $promptIdx = $hook.IndexOf('MessageBox MB_YESNO')
    $retainIdx = $hook.IndexOf('--uninstall --retain --yes --log-temp')
    $purgeIdx = $hook.IndexOf('--uninstall --purge-aliases --yes --log-temp')
    $ok = (Assert-True "H-012" (($checkGuard -ge 0) -and ($checkCall -gt $checkGuard) -and ($checkCall -lt $promptIdx) -and ($checkCall -lt $retainIdx) -and ($checkCall -lt $purgeIdx)) "NSIS running-app check must precede the data prompt and helper calls") -and $ok
    if ($ok) { Add-Result "HOOK-NSIS" "PASS" "NSIS hook prompt/default/helper/fallback/failure/silent/update/running-app orders static-checked" }

    $m = $true
    $m = (Assert-True "M-001" (($wix -match 'Property Id="ALIASMGR_PURGE" Secure="yes"') -and ($wix -notmatch 'ALIASMGR_PURGE" Secure="yes" Value=')) "MSI must default to retain with explicit ALIASMGR_PURGE property") -and $m
    $m = (Assert-True "M-002" (($wix -match 'Before="RemoveFiles"') -and ($wix -match 'Execute="immediate"') -and ($wix -match 'Impersonate="yes"') -and ($wix -match 'Return="ignore"')) "MSI custom actions must run before RemoveFiles as invoking user and continue on failure") -and $m
    $m = (Assert-True "M-003" (($wix -match '\(REMOVE = "ALL"\) AND NOT UPGRADINGPRODUCTCODE') -and ($wix -match 'NOT \(ALIASMGR_PURGE = "1"\)') -and ($wix -match '\(ALIASMGR_PURGE = "1"\)')) "MSI actions must be uninstall-only, skip upgrades, default retain, property purge") -and $m
    $m = (Assert-True "M-004" (($wix -match '--uninstall --purge-aliases --yes --log-temp') -and ($wix -match '--notify-on-failure') -and ($wix -match 'UILevel >= 4')) "MSI helper invocations and interactive warning condition must be present") -and $m
    $m = (Assert-True "M-005" (($wix -notmatch '<Dialog') -and ($wix -notmatch '<UI ')) "MSI fragment must not claim a custom UI prompt") -and $m
    if ($m) { Add-Result "HOOK-MSI" "PASS" "MSI fragment property/sequence/conditions/limits static-checked" }

    if (-not [string]::IsNullOrWhiteSpace($MakensisPath) -and (Test-Path -LiteralPath $MakensisPath)) {
        $harness = Join-Path $TempRoot "hook-syntax.nsi"
        $harnessContent = @"
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!define MAINBINARYNAME "aliasmgr-gui"
!define PRODUCTNAME "Alias Manager"
!include "$HookPath"
; Defined AFTER the hook include, like Tauri's process.nsh include order:
; the hook's !ifmacrodef must evaluate at macro insertion time.
!macro CheckIfAppIsRunning executablePath productName
  !define ALIASMGR_TEST_APP_CHECK_CALLED
!macroend
Name "HookSyntax"
OutFile "$TempRoot\hook-syntax.exe"
InstallDir "`$LOCALAPPDATA\HookSyntax"
Section Install
SectionEnd
Section Uninstall
  !insertmacro NSIS_HOOK_PREUNINSTALL
SectionEnd
!ifndef ALIASMGR_TEST_APP_CHECK_CALLED
  !error "NSIS_HOOK_PREUNINSTALL did not invoke CheckIfAppIsRunning"
!endif
"@
        Write-Utf8NoBom $harness $harnessContent
        $mkOut = & $MakensisPath /V2 $harness 2>&1
        $mkCode = $LASTEXITCODE
        $mkText = ($mkOut | Out-String)
        if ($mkCode -eq 0 -and ($mkText -notmatch 'warning 6000')) {
            Add-Result "H-011" "PASS" "NSIS hook compiled by makensis with no warning 6000; macrodef/running-app insertion verified (not executed)"
        } else {
            if ($mkText -match 'warning 6000') {
                Add-Result "H-011" "FAIL" "makensis emitted warning 6000 (undeclared/unused template variable)"
            } else {
                Add-Result "H-011" "FAIL" ("makensis exit " + $mkCode)
            }
            Write-Host ($mkOut | Select-Object -Last 10)
        }
    } else {
        Add-Result "H-011" "NOT-APPLICABLE" "MakensisPath not supplied"
    }

    # ── Helper scenarios ─────────────────────────────────────────────────
    $sc = New-Scenario "retain"
    Add-DefaultProfiles $sc
    $target = Join-Path $sc.Root "targets\tool.py"
    $log = Join-Path $sc.Base "uninstall.log"
    $r = Invoke-Helper @("--uninstall", "--retain", "--yes", "--config-dir", $sc.Root, "--user-profile", $sc.Home, "--log", $log)
    $ok = $true
    $ok = ($r.ExitCode -eq 0) -and $ok
    $ok = (Assert-True "I-001" ($r.StdOut -match "event=result mode=retain status=ok") "retain helper result missing") -and $ok
    $ok = (Assert-True "I-001" ($r.StdOut -notmatch [regex]::Escape($sc.Base)) "helper output must not contain temp/user paths") -and $ok
    $ok = (Assert-True "I-001" ((Read-Text (Join-Path $sc.Home ".bashrc")) -eq "user before`nuser after`n") ".bashrc loader not removed cleanly") -and $ok
    $ok = (Assert-True "I-001" ((Read-Text (Join-Path $sc.Home ".zshrc")) -eq "zsh user`n") ".zshrc loader not removed cleanly") -and $ok
    foreach ($rel in @("generated\bash.sh", "generated\zsh.sh", "generated\powershell5.ps1", "generated\powershell7.ps1", "aliases.db", "operation.journal", "config.toml", "backups\rc\old.bak", "backups\db\old.db", "unrelated.txt")) {
        $ok = (Assert-True "I-001" (Test-Path -LiteralPath (Join-Path $sc.Root $rel)) ("retain must keep " + $rel)) -and $ok
    }
    $ok = (Assert-True "I-001" ((Read-Text $target) -eq "print('keep')`n") "retain must not touch target") -and $ok
    $ok = (Assert-True "I-001" (Test-Path -LiteralPath (Join-Path $sc.Home "backups\rc")) "retain must create profile backup") -and $ok
    $logText = Read-Text $log
    $ok = (Assert-True "I-001" (($logText -match "event=result mode=retain status=ok") -and ($logText -notmatch [regex]::Escape($sc.Base)) -and ($logText -notmatch "tool\.py")) "log must match no-secret summary") -and $ok
    if ($ok) { Add-Result "I-001" "PASS" "retain removes loader blocks, backs up profiles, keeps data/config/backups/targets" }

    $sc = New-Scenario "purge"
    Add-DefaultProfiles $sc
    $target = Join-Path $sc.Root "targets\tool.py"
    $r = Invoke-Helper @("--uninstall", "--purge-aliases", "--yes", "--config-dir", $sc.Root, "--user-profile", $sc.Home)
    $ok = $true
    $ok = ($r.ExitCode -eq 0) -and $ok
    foreach ($rel in @("generated\bash.sh", "generated\zsh.sh", "generated\powershell5.ps1", "generated\powershell7.ps1", "aliases.db", "operation.journal")) {
        $ok = (Assert-True "I-002" (-not (Test-Path -LiteralPath (Join-Path $sc.Root $rel))) ("purge must delete " + $rel)) -and $ok
    }
    foreach ($rel in @("config.toml", "backups\rc\old.bak", "backups\db\old.db", "unrelated.txt")) {
        $ok = (Assert-True "I-002" (Test-Path -LiteralPath (Join-Path $sc.Root $rel)) ("purge must keep " + $rel)) -and $ok
    }
    $ok = (Assert-True "I-002" ((Read-Text $target) -eq "print('keep')`n") "purge must never delete target") -and $ok
    $ok = (Assert-True "I-002" (-not (Read-Text (Join-Path $sc.Home ".bashrc")).Contains("# >>> Alias Manager >>>")) "purge must remove loader block") -and $ok
    if ($ok) { Add-Result "I-002" "PASS" "purge deletes only whitelist, keeps backups/config/targets, removes loader blocks" }

    $sc = New-Scenario "default"
    Add-DefaultProfiles $sc
    $r = Invoke-Helper @("--uninstall", "--config-dir", $sc.Root, "--user-profile", $sc.Home)
    $ok = ($r.ExitCode -eq 0) -and ($r.StdOut -match "mode=retain status=ok") -and (Test-Path -LiteralPath (Join-Path $sc.Root "aliases.db")) -and (-not (Read-Text (Join-Path $sc.Home ".bashrc")).Contains("# >>> Alias Manager >>>"))
    if ($ok) { Add-Result "I-003" "PASS" "default mode is retain (no flags needed)" } else { Add-Result "I-003" "FAIL" ("exit " + $r.ExitCode) }

    $sc = New-Scenario "no-yes"
    Add-DefaultProfiles $sc
    $before = Read-Text (Join-Path $sc.Home ".bashrc")
    $r = Invoke-Helper @("--uninstall", "--purge-aliases", "--config-dir", $sc.Root, "--user-profile", $sc.Home)
    $ok = ($r.ExitCode -eq 14) -and ($r.StdOut -match "code=confirmation_required") -and ((Read-Text (Join-Path $sc.Home ".bashrc")) -eq $before) -and (Test-Path -LiteralPath (Join-Path $sc.Root "aliases.db")) -and (Test-Path -LiteralPath (Join-Path $sc.Root "generated\bash.sh"))
    if ($ok) { Add-Result "I-004" "PASS" "purge without --yes exits 14 and changes nothing" } else { Add-Result "I-004" "FAIL" ("exit " + $r.ExitCode) }

    $sc = New-Scenario "malformed"
    Add-DefaultProfiles $sc
    $bash = Join-Path $sc.Home ".bashrc"
    $malformed = "before`n# <<< Alias Manager <<<`nuser`n# >>> Alias Manager >>>`nafter`n"
    Write-Utf8NoBom $bash $malformed
    $r = Invoke-Helper @("--uninstall", "--purge-aliases", "--yes", "--config-dir", $sc.Root, "--user-profile", $sc.Home)
    $ok = ($r.ExitCode -eq 6) -and ($r.StdOut -match "status=blocked code=loader_unsafe exit=6") -and ((Read-Text $bash) -eq $malformed) -and (Test-Path -LiteralPath (Join-Path $sc.Root "aliases.db")) -and (Test-Path -LiteralPath (Join-Path $sc.Root "generated\bash.sh")) -and (-not (Test-Path -LiteralPath (Join-Path $sc.Root "backups\rc\fresh.bak")))
    if ($ok) { Add-Result "I-005" "PASS" "malformed markers block with exit 6 and no writes/purge" } else { Add-Result "I-005" "FAIL" ("exit " + $r.ExitCode) }

    $sc = New-Scenario "bad-args"
    Add-DefaultProfiles $sc
    $r1 = Invoke-Helper @("--uninstall", "--retain", "--purge-aliases")
    $r2 = Invoke-Helper @("--uninstall", "--unknown-flag")
    $r3 = Invoke-Helper @("--uninstall", "--retain", "--config-dir", "relative-cfg", "--user-profile", $sc.Home)
    $ok = ($r1.ExitCode -eq 2) -and ($r2.ExitCode -eq 2) -and ($r3.ExitCode -eq 2) -and (Test-Path -LiteralPath (Join-Path $sc.Root "aliases.db"))
    if ($ok) { Add-Result "I-006" "PASS" "conflicting/unknown/relative arguments exit 2 without cleanup" } else { Add-Result "I-006" "FAIL" ("exits " + $r1.ExitCode + "," + $r2.ExitCode + "," + $r3.ExitCode) }

    $sc = New-Scenario "system"
    Add-DefaultProfiles $sc
    $sysHome = Join-Path $sc.Base "Windows\System32\config\systemprofile"
    Add-ManagedProfile (Join-Path $sysHome ".bashrc") "system`n" ""
    $sysBefore = Read-Text (Join-Path $sysHome ".bashrc")
    $r = Invoke-Helper @("--uninstall", "--retain", "--yes", "--config-dir", $sc.Root, "--user-profile", $sysHome)
    $ok = ($r.ExitCode -eq 12) -and ($r.StdOut -match "code=system_profile_context") -and ((Read-Text (Join-Path $sysHome ".bashrc")) -eq $sysBefore) -and (Test-Path -LiteralPath (Join-Path $sc.Root "aliases.db"))
    if ($ok) { Add-Result "I-007" "PASS" "SYSTEM profile context refused with exit 12 and no changes" } else { Add-Result "I-007" "FAIL" ("exit " + $r.ExitCode) }

    $sc = New-Scenario "isolation"
    Add-DefaultProfiles $sc
    $otherHome = Join-Path $sc.Base "other-home"
    Add-ManagedProfile (Join-Path $otherHome ".bashrc") "other`n" ""
    $r = Invoke-Helper @("--uninstall", "--retain", "--yes", "--config-dir", $sc.Root, "--user-profile", $otherHome)
    $ok = ($r.ExitCode -eq 0) -and (-not (Read-Text (Join-Path $otherHome ".bashrc")).Contains("# >>> Alias Manager >>>")) -and ((Read-Text (Join-Path $sc.Home ".bashrc")).Contains("# >>> Alias Manager >>>"))
    if ($ok) { Add-Result "I-008" "PASS" "--user-profile targets only the explicit home and leaves the other home untouched" } else { Add-Result "I-008" "FAIL" ("exit " + $r.ExitCode) }

    $summary = [pscustomobject]@{
        helper = (Split-Path -Leaf $HelperPath)
        timestamp = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
        sensitive_data_redacted = $true
        results = $script:Results
        overall = $(if (@($script:Results | Where-Object { $_.status -eq "FAIL" }).Count -eq 0) { "PASS" } else { "FAIL" })
    }
    Write-Host ($summary | ConvertTo-Json -Depth 5)
    if ($summary.overall -ne "PASS") { exit 1 }
    exit 0
}
finally {
    if (-not $KeepTemp) {
        try { Remove-Item -Recurse -Force -LiteralPath $TempRoot -ErrorAction SilentlyContinue } catch { }
    } else {
        Write-Host ("Kept temp root: " + $TempRoot)
    }
}
