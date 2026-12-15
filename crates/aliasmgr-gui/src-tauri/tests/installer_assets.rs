//! Static contract tests for the Windows installer integration assets.
//!
//! These tests do not build or execute installers. They pin the wiring between
//! tauri.conf.json, the NSIS pre-uninstall hook and the WiX uninstall fragment
//! so accidental edits cannot silently drop the prompt/fallback/property
//! contract. Runtime VM acceptance is tracked separately in docs/uninstall.md.

use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(relative: &str) -> String {
    fs::read_to_string(crate_dir().join(relative))
        .unwrap_or_else(|error| panic!("cannot read {relative}: {error}"))
}

#[test]
fn tauri_config_wires_nsis_hook_and_wix_fragment() {
    let raw = read("tauri.conf.json");
    let config: Value = serde_json::from_str(&raw).expect("tauri.conf.json must be valid JSON");
    let windows = &config["bundle"]["windows"];
    assert_eq!(
        windows["nsis"]["installerHooks"],
        Value::String("installer-hooks.nsh".into())
    );
    assert_eq!(
        windows["wix"]["fragmentPaths"],
        Value::Array(vec![Value::String("uninstall.wxs".into())])
    );
    assert_eq!(
        windows["wix"]["componentGroupRefs"],
        Value::Array(vec![Value::String("AliasMgrUninstallActions".into())])
    );
    // No external binary/sidecar is configured: the installed GUI binary is
    // the headless helper itself.
    assert!(config["bundle"]["externalBin"].is_null());
    assert!(config["bundle"]["windows"]["nsis"]["installMode"].is_null());
    assert!(windows["nsis"]["template"].is_null());
    assert!(windows["wix"]["template"].is_null());
}

#[test]
fn nsis_hook_prompt_defaults_to_retain_and_calls_helper_before_removal() {
    let hook = read("installer-hooks.nsh");
    assert!(hook.contains("!macro NSIS_HOOK_PREUNINSTALL"));
    assert!(!hook.contains("!macro NSIS_HOOK_POSTUNINSTALL"));
    assert!(!hook.contains("!macro NSIS_HOOK_PREINSTALL"));
    assert!(!hook.contains("!macro NSIS_HOOK_POSTINSTALL"));

    // Default retain; purge requires either an explicit /ALIASMGR_PURGE=1 or
    // choosing No in the interactive dialog (Yes is the default button).
    let default_retain = hook
        .find("StrCpy $AliasMgrCleanupMode \"retain\"")
        .expect("hook must initialize retain mode");
    let prompt = hook
        .find("MessageBox MB_YESNO")
        .expect("missing choice dialog");
    let yes_label = hook.find("IDYES aliasmgr_keep_data");
    let purge_option = hook
        .find("/ALIASMGR_PURGE=")
        .expect("hook must support /ALIASMGR_PURGE=1");
    let option_purge_set = hook
        .find("StrCpy $AliasMgrCleanupMode \"purge\"")
        .expect("hook must have an explicit purge branch");
    let prompted_purge_set = prompt
        + hook[prompt..]
            .find("StrCpy $AliasMgrCleanupMode \"purge\"")
            .expect("dialog No branch must select purge");
    assert!(default_retain < prompt);
    assert!(
        purge_option < prompt,
        "explicit switch is checked before prompt"
    );
    assert!(option_purge_set < prompt);
    assert!(prompt < prompted_purge_set);
    assert!(
        yes_label.is_some(),
        "dialog must label default Yes as keep data"
    );
    assert!(hook.contains("MB_DEFBUTTON1"));
    assert!(hook.contains("MB_ICONQUESTION"));
    for phrase in [
        "Keep data (recommended, default)",
        "Delete alias data (purge)",
        "Removes Alias Manager loader blocks",
        "KEEPS generated files, aliases.db, operation.journal, config.toml and backups",
        "Backups, config.toml and all referenced target files are kept",
        "uninstalled either way",
    ] {
        assert!(hook.contains(phrase), "dialog must explain: {phrase}");
    }

    // Silent/passive/update paths never prompt or clean silently by surprise.
    assert!(hook.contains("${If} ${Silent}"));
    assert!(hook.contains("$PassiveMode = 1"));
    assert!(hook.contains("${If} $UpdateMode = 1"));
    assert!(hook.contains("skipped during update"));
    assert!(hook.contains("${ElseIf} $AliasMgrInteractive == \"1\""));
    assert!(hook.contains("StrCpy $AliasMgrInteractive \"0\""));

    // Helper invocation happens from PREUNINSTALL (before Tauri deletes files)
    // and uses the exact non-interactive CLI contract with --yes.
    let retain_call = "\"$INSTDIR\\${MAINBINARYNAME}.exe\" --uninstall --retain --yes --log-temp";
    let purge_call =
        "\"$INSTDIR\\${MAINBINARYNAME}.exe\" --uninstall --purge-aliases --yes --log-temp";
    assert!(hook.contains("nsExec::ExecToLog"));
    assert!(hook.contains(retain_call));
    assert!(hook.contains(purge_call));
    assert!(hook.contains("Pop $AliasMgrCleanupExit"));
    assert!(hook.find(retain_call).unwrap() > default_retain);

    // Missing helper: visible interactive warning with residual locations,
    // DetailPrint only when silent/passive, never reported as cleaned.
    assert!(hook.contains("${IfNot} ${FileExists} \"$INSTDIR\\${MAINBINARYNAME}.exe\""));
    assert!(hook.contains("cleanup helper missing"));
    assert!(hook.contains("No loader blocks or alias data were changed"));
    assert!(hook.contains("%LOCALAPPDATA%\\alias-manager"));
    assert!(hook.contains("aliases.db, generated\\, operation.journal"));
    assert!(hook.contains("referenced target files were not touched"));

    // Helper failure (including malformed markers etc.): warning with exit code
    // and residual locations, uninstall continues rather than silently failing.
    assert!(hook.contains("StrCmp $AliasMgrCleanupExit \"0\" aliasmgr_cleanup_ok"));
    assert!(hook.contains("Alias Manager cleanup failed (exit code $AliasMgrCleanupExit)"));
    assert!(hook.contains("Alias Manager cleanup did not finish (exit code $AliasMgrCleanupExit)"));
    assert!(hook.contains("application files will still be removed"));
    assert!(hook.contains("%TEMP%\\aliasmgr-uninstall.log"));
    assert!(
        hook.contains("check Bash/Zsh/PowerShell profile files for leftover Alias Manager markers")
    );
    assert!(hook.contains("config.toml, backups\\ and every referenced target file"));

    // No secret/environment dumps or user target paths are logged.
    for forbidden in [
        "USERPROFILE",
        "PATH=",
        "TOKEN",
        "PASSWORD",
        "SECRET",
        "Get-ChildItem Env",
    ] {
        assert!(
            !hook.contains(forbidden),
            "hook must not log secrets/environment: {forbidden}"
        );
    }
}

#[test]
fn wix_fragment_defaults_to_retain_and_supports_property_purge() {
    let wxs = read("uninstall.wxs");
    assert!(wxs.contains("<Property Id=\"ALIASMGR_PURGE\" Secure=\"yes\" />"));
    assert!(!wxs.contains("Id=\"ALIASMGR_PURGE\" Secure=\"yes\" Value="));
    assert!(wxs.contains("<ComponentGroup Id=\"AliasMgrUninstallActions\" />"));

    // Both modes call the headless helper with --yes before RemoveFiles.
    for command in [
        "--uninstall --retain --yes --log-temp",
        "--uninstall --purge-aliases --yes --log-temp",
        "--uninstall --retain --yes --log-temp --notify-on-failure",
        "--uninstall --purge-aliases --yes --log-temp --notify-on-failure",
    ] {
        assert!(wxs.contains(command), "missing helper command: {command}");
    }
    assert_eq!(wxs.matches("FileKey=\"Path\"").count(), 4);
    assert_eq!(wxs.matches("Execute=\"immediate\"").count(), 4);
    assert_eq!(wxs.matches("Impersonate=\"yes\"").count(), 4);
    assert_eq!(wxs.matches("Return=\"ignore\"").count(), 4);
    assert_eq!(wxs.matches("Before=\"RemoveFiles\"").count(), 4);

    // Uninstall only, never on upgrades; default retain vs explicit purge.
    assert_eq!(
        wxs.matches("(REMOVE = \"ALL\") AND NOT UPGRADINGPRODUCTCODE")
            .count(),
        4
    );
    assert_eq!(
        wxs.matches("AND NOT (ALIASMGR_PURGE = \"1\") AND").count(),
        2
    );
    assert_eq!(wxs.matches("AND (ALIASMGR_PURGE = \"1\") AND").count(), 2);
    assert_eq!(wxs.matches("AND UILevel >= 4]]>").count(), 2);
    assert_eq!(wxs.matches("AND UILevel < 4]]>").count(), 2);

    // Tauri WiX config supports fragments/custom actions but this fragment
    // intentionally authors no UI prompt; MSI selection is property-based.
    assert!(!wxs.contains("<Dialog"));
    assert!(!wxs.contains("<UI "));
    assert!(wxs.contains("MSI uninstalls do not prompt"));
    assert!(wxs.contains("msiexec /x <msi> ALIASMGR_PURGE=1"));
    assert!(!wxs.contains("USERPROFILE"));
    assert!(!wxs.contains("TOKEN"));
}
