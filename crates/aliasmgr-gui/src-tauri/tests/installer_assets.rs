//! Static contract tests for the Windows installer integration assets.
//!
//! These tests do not build or execute installers. They pin the wiring between
//! tauri.conf.json, the NSIS pre-uninstall hook and the WiX uninstall fragment
//! so accidental edits cannot silently drop the prompt/fallback/property
//! contract. Runtime VM acceptance is tracked separately in docs/user-guide.md.

use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Normalizes CRLF/CR line endings so multi-line assertions on template and
/// hook sources behave identically on LF (developer) and CRLF (Windows CI
/// checkout) working trees.
fn normalize_newlines(content: String) -> String {
    content.replace("\r\n", "\n").replace('\r', "\n")
}

fn read(relative: &str) -> String {
    normalize_newlines(
        fs::read_to_string(crate_dir().join(relative))
            .unwrap_or_else(|error| panic!("cannot read {relative}: {error}")),
    )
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
    // A vendored template skips Welcome/Directory when upgrading so the
    // maintenance page is the first screen (Tauri's default template does not).
    assert_eq!(
        windows["nsis"]["template"],
        Value::String("installer.nsi".into())
    );
    assert!(windows["wix"]["template"].is_null());
    assert!(crate_dir().join("installer.nsi").is_file());
}

#[test]
fn nsis_config_declares_simplified_chinese_and_custom_language_files() {
    let raw = read("tauri.conf.json");
    let config: Value = serde_json::from_str(&raw).expect("tauri.conf.json must be valid JSON");
    let nsis = &config["bundle"]["windows"]["nsis"];
    let languages = nsis["languages"]
        .as_array()
        .expect("languages array is required for localized installers");
    let names: Vec<&str> = languages
        .iter()
        .map(|value| value.as_str().expect("language names are strings"))
        .collect();
    assert_eq!(names, vec!["English", "SimpChinese"]);

    let custom = nsis["customLanguageFiles"]
        .as_object()
        .expect("customLanguageFiles must be an object");
    let expected: BTreeSet<String> = [
        "addOrReinstall",
        "alreadyInstalled",
        "alreadyInstalledLong",
        "appRunning",
        "noPermissionToCloseApp",
        "appRunningOkKill",
        "chooseMaintenanceOption",
        "chooseHowToInstall",
        "createDesktop",
        "dontUninstall",
        "dontUninstallDowngrade",
        "failedToKillApp",
        "installingWebview2",
        "newerVersionInstalled",
        "older",
        "olderOrUnknownVersionInstalled",
        "silentDowngrades",
        "unableToUninstall",
        "uninstallApp",
        "uninstallBeforeInstalling",
        "unknown",
        "webview2AbortError",
        "webview2DownloadError",
        "webview2DownloadSuccess",
        "webview2Downloading",
        "webview2InstallError",
        "webview2InstallSuccess",
        "deleteAppData",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    for (language, language_id) in [
        ("English", "${LANG_ENGLISH}"),
        ("SimpChinese", "${LANG_SIMPCHINESE}"),
    ] {
        let relative = custom[language]
            .as_str()
            .unwrap_or_else(|| panic!("missing custom language file for {language}"));
        let path = crate_dir().join(relative);
        let content = normalize_newlines(
            fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {relative}: {error}")),
        );
        let mut declared = BTreeSet::new();
        for line in content
            .lines()
            .filter(|line| line.starts_with("LangString "))
        {
            let mut parts = line.split_whitespace();
            let name = parts
                .nth(1)
                .unwrap_or_else(|| panic!("{relative}: malformed {line}"))
                .to_string();
            assert_eq!(
                parts.next(),
                Some(language_id),
                "{relative}: every LangString must use {language_id}: {line}"
            );
            assert!(
                declared.insert(name),
                "{relative}: duplicate LangString in {line}"
            );
        }
        assert_eq!(
            declared, expected,
            "{relative} must define the complete Tauri LangString set"
        );
        assert_eq!(
            content.matches("${LANG_").count(),
            expected.len(),
            "{relative}: no other language id may appear"
        );
    }
}

#[test]
fn deb_postrm_is_configured_via_native_tauri_setting() {
    let raw = read("tauri.conf.json");
    let config: Value = serde_json::from_str(&raw).expect("tauri.conf.json must be valid JSON");
    let script = config["bundle"]["linux"]["deb"]["postRemoveScript"]
        .as_str()
        .expect("bundle.linux.deb.postRemoveScript must be configured");
    assert_eq!(script, "../../../packaging/deb/postrm");
    // Path is relative to `src-tauri/`, matching the crate directory Tauri
    // pushes as the bundle cwd.
    let source = crate_dir().join(script);
    let content = normalize_newlines(
        fs::read_to_string(&source)
            .unwrap_or_else(|error| panic!("cannot read postrm {}: {error}", source.display())),
    );
    assert!(content.starts_with("#!/bin/sh"));
    assert!(content.contains("NOT deleted"));
    assert!(content.contains("standalone 'aliasmgr' CLI"));
    // No manual dpkg-deb repack workaround remains (it would strip root
    // ownership from every packaged file).
    assert!(!crate_dir()
        .join("../../../scripts/add-deb-postrm.sh")
        .exists());
    let workflow = normalize_newlines(
        fs::read_to_string(crate_dir().join("../../../.github/workflows/prerelease.yml"))
            .expect("prerelease workflow must be readable"),
    );
    assert!(
        !workflow.contains("add-deb-postrm"),
        "the workflow must not repack the deb; postRemoveScript handles it natively"
    );
}

#[test]
fn nsis_template_skips_welcome_and_directory_when_already_installed() {
    let template = read("installer.nsi");
    assert!(template.contains("Var AliasMgrExistingInstall"));
    assert!(template.contains("Function DetectAliasMgrExistingInstall"));
    assert!(template.contains("Function SkipWelcomeIfPassiveOrInstalled"));
    assert!(template.contains("Call DetectAliasMgrExistingInstall"));
    // Welcome, license (if enabled) and directory pages use the skip hook.
    assert_eq!(
        template
            .matches("!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWelcomeIfPassiveOrInstalled")
            .count(),
        3
    );
    assert!(template.contains("!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive"));
    assert!(
        template.contains("tauri-bundler 2.11.1"),
        "template header must record the upstream fork version"
    );
    // Header comments also mention the call; the real call is the last one.
    let detect_call = template
        .rfind("Call DetectAliasMgrExistingInstall")
        .expect("detection call");
    let multiuser_init = template
        .find("!insertmacro MULTIUSER_INIT")
        .expect("MULTIUSER_INIT");
    assert!(
        multiuser_init < detect_call,
        "existing-install detection must run after MULTIUSER_INIT so SHCTX is correct"
    );
    // Uninstall hooks and the upgrade/update semantics survive the template fork.
    assert!(template.contains("!ifmacrodef NSIS_HOOK_PREUNINSTALL"));
    assert!(template.contains("!insertmacro NSIS_HOOK_PREUNINSTALL"));
}

fn lang_string_line<'a>(content: &'a str, name: &str) -> &'a str {
    content
        .lines()
        .find(|line| line.starts_with(&format!("LangString {name} ")))
        .unwrap_or_else(|| panic!("missing LangString {name}"))
}

fn message_body(line: &str) -> &str {
    let open = line.find('"').expect("LangString has quoted text");
    let close = line.rfind('"').expect("LangString has closing quote");
    &line[open + 1..close]
}

/// Flattens explicit `$\r$\n` breaks into spaces so phrasing can be asserted.
fn flattened_message(body: &str) -> String {
    body.replace("$\\r$\\n", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn nsis_language_files_localize_maintenance_copy_and_delete_data_checkbox() {
    let en = read("nsis-languages/English.nsh");
    let zh = read("nsis-languages/SimpChinese.nsh");
    // F2-02: long maintenance paragraphs are explicitly line-broken so the
    // label on the vendored reinstall page never clips them; each visible line
    // stays within a safe width and the line count fits the label height
    // (placeholders are expanded to representative values before measuring).
    let fork = read("nsis-pages/reinstall.nsh");
    let label_line = fork
        .lines()
        .find(|line| line.contains("${NSD_CreateLabel} 0 0 100%"))
        .expect("vendored reinstall label geometry");
    let label_height_u: f64 = label_line
        .split_whitespace()
        .find_map(|token| token.strip_suffix('u')?.parse::<f64>().ok())
        .expect("label height in NSIS units");
    assert_eq!(
        label_height_u, 60.0,
        "vendored label geometry: {label_line}"
    );
    // NSIS units to pixels used for the maintenance-page estimate and the
    // 13px line height of the default UI font.
    const NSIS_UNIT_PX: f64 = 1.625;
    const LINE_HEIGHT_PX: f64 = 13.0;
    let max_lines = (label_height_u * NSIS_UNIT_PX / LINE_HEIGHT_PX).floor() as usize;
    assert_eq!(max_lines, 7, "60u holds seven 13px lines");
    fn visible_len(segment: &str) -> usize {
        segment
            .replace("${PRODUCTNAME}", "Alias Manager")
            .replace("${VERSION}", "0.1.0-ci.20261230-1")
            .replace("$ExistingVersionKind", "unknown")
            .chars()
            .map(|character| if character.is_ascii() { 1 } else { 2 })
            .sum()
    }
    for (label, content, max_visible) in [
        ("English", en.as_str(), 46usize),
        ("SimpChinese", zh.as_str(), 40usize),
    ] {
        for name in ["alreadyInstalledLong", "olderOrUnknownVersionInstalled"] {
            let line = lang_string_line(content, name);
            let body = message_body(line);
            let segments: Vec<&str> = body.split("$\\r$\\n").collect();
            let breaks = segments.len() - 1;
            assert!(
                breaks >= 5,
                "{label} {name}: expected explicit line breaks, got {breaks}: {body}"
            );
            let total_px = segments.len() as f64 * LINE_HEIGHT_PX;
            assert!(
                total_px <= label_height_u * NSIS_UNIT_PX,
                "{label} {name}: {} lines x {LINE_HEIGHT_PX}px = {total_px}px exceeds the {label_height_u}u label ({}px)",
                segments.len(),
                label_height_u * NSIS_UNIT_PX
            );
            assert!(
                segments.len() <= max_lines,
                "{label} {name}: {} lines exceed the {max_lines}-line label: {body}",
                segments.len()
            );
            for segment in segments {
                let trimmed = segment.trim();
                assert!(
                    !trimmed.is_empty(),
                    "{label} {name}: empty segment in {body}"
                );
                assert!(
                    visible_len(trimmed) <= max_visible,
                    "{label} {name}: line too long ({} visible chars): {trimmed}",
                    visible_len(trimmed)
                );
            }
        }
    }
    let en_installed =
        flattened_message(message_body(lang_string_line(&en, "alreadyInstalledLong")));
    let zh_installed =
        message_body(lang_string_line(&zh, "alreadyInstalledLong")).replace("$\\r$\\n", "");
    // Maintenance page explains Add/Reinstall keeps data/loaders and does not
    // run the old cleanup helper (W-R12).
    assert!(en_installed.contains(
        "Add/Reinstall keeps aliases, settings, backups and existing shell loader blocks"
    ));
    assert!(en_installed.contains("uninstall cleanup is NOT run"));
    assert!(zh_installed.contains("“添加/重新安装组件”保留别名、设置、备份和现有 Shell 加载器"));
    assert!(zh_installed.contains("不运行旧版卸载清理"));
    assert!(zh_installed.contains("如需移除 Shell 集成，请先选择“卸载”"));
    // Upgrade/downgrade page radios are Uninstall before installing / Do not
    // uninstall; the copy must name those options and not mention Add/Reinstall.
    let en_upgrade = flattened_message(message_body(lang_string_line(
        &en,
        "olderOrUnknownVersionInstalled",
    )));
    assert!(
        en_upgrade.contains("Uninstall before installing runs the old uninstaller first"),
        "{en_upgrade}"
    );
    assert!(
        en_upgrade.contains("then installs the new one"),
        "{en_upgrade}"
    );
    assert!(
        en_upgrade
            .contains("Do not uninstall keeps aliases, settings, backups and shell loader blocks"),
        "{en_upgrade}"
    );
    assert!(
        en_upgrade.contains("skips the old cleanup helper"),
        "{en_upgrade}"
    );
    assert!(!en_upgrade.contains("Add/Reinstall"), "{en_upgrade}");
    let zh_upgrade = message_body(lang_string_line(&zh, "olderOrUnknownVersionInstalled"))
        .replace("$\\r$\\n", "");
    assert!(
        zh_upgrade.contains("“安装前卸载”：先运行旧版卸载程序"),
        "{zh_upgrade}"
    );
    assert!(zh_upgrade.contains("再安装"), "{zh_upgrade}");
    assert!(
        zh_upgrade.contains("“请勿卸载”：保留别名、设置、备份和现有 Shell 加载器"),
        "{zh_upgrade}"
    );
    assert!(
        zh_upgrade.contains("不运行旧版本的清理程序"),
        "{zh_upgrade}"
    );
    assert!(!zh_upgrade.contains("添加/重新安装"), "{zh_upgrade}");
    // C-W01: the default Tauri checkbox only deletes `com.aliasmanager.app`
    // runtime folders, so its label no longer claims to delete alias data.
    assert!(en.contains("Delete WebView2 runtime cache (aliases, settings and backups are kept)"));
    assert!(zh.contains("删除 WebView2 运行时缓存（别名、设置和备份会保留）"));
    assert!(!en.contains("\"Delete the application data\""));
    assert!(!zh.contains("\"删除应用程序数据\""));
}

#[test]
fn nsis_vendored_reinstall_page_fixes_geometry_and_keeps_radios_on_page() {
    let template = read("installer.nsi");
    let fork_path = crate_dir().join("nsis-pages/reinstall.nsh");
    assert!(
        fork_path.is_file(),
        "vendored reinstall page fork must exist"
    );
    let fork = normalize_newlines(fs::read_to_string(&fork_path).unwrap());
    assert!(fork.contains("Alias Manager fork of tauri-bundler 2.11.1"));
    // F2-02 geometry: 60u message label with the two radios below it.
    assert!(fork.contains("${NSD_CreateLabel} 0 0 100% 60u $ReinstallMessage"));
    assert!(fork.contains("${NSD_CreateRadioButton} 30u 68u -30u 8u $ReinstallFirstOptionText"));
    assert!(fork.contains("${NSD_CreateRadioButton} 30u 88u -30u 8u $ReinstallSecondOptionText"));
    for upstream in ["100% 24u", "30u 50u", "30u 70u"] {
        assert!(
            !fork.contains(upstream),
            "fork must not keep upstream geometry {upstream}"
        );
    }
    // Radios must stay inside the standard nsDialogs 1018 page height. NSIS
    // units are ~1.625px here; the page content area is 140u tall, while the
    // second radio ends at 88u + 8u = 96u.
    const NSIS_UNIT_PX: f64 = 1.625;
    const NSIS_PAGE_HEIGHT_U: f64 = 140.0;
    let second_radio_line = fork
        .lines()
        .find(|line| line.contains("${NSD_CreateRadioButton} 30u 88u"))
        .expect("second radio geometry line");
    assert!(
        second_radio_line.contains("-30u 8u"),
        "second radio keeps its 8u height: {second_radio_line}"
    );
    let (second_radio_y, second_radio_height) = (88.0_f64, 8.0_f64);
    assert!(
        (second_radio_y + second_radio_height) * NSIS_UNIT_PX < NSIS_PAGE_HEIGHT_U * NSIS_UNIT_PX,
        "second radio bottom ({}u) must stay above the page height ({NSIS_PAGE_HEIGHT_U}u)",
        second_radio_y + second_radio_height
    );
    // Template includes the fork only when Tauri provides the crate dir and
    // otherwise keeps upstream's page include.
    let guard = template
        .find("{{#if tauri_dir}}")
        .expect("tauri_dir guard for the fork include");
    let fork_include = template
        .find("!include \"${TAURIDIR}\\nsis-pages\\reinstall.nsh\"")
        .expect("vendored reinstall include");
    let else_at = template[fork_include..]
        .find("{{else}}")
        .map(|offset| fork_include + offset)
        .expect("fork include else branch");
    let end_at = template[else_at..]
        .find("{{/if}}")
        .map(|offset| else_at + offset)
        .expect("fork include endif");
    assert!(guard < fork_include && fork_include < else_at && else_at < end_at);
    assert!(template[else_at..end_at].contains("!include \"pages\\reinstall.nsh\""));
}

#[test]
fn nsis_language_policy_removes_dialogs_and_validates_saved_language() {
    let template = read("installer.nsi");
    // F2-01/F2-11 + language alignment: no language dialog macro is used, and
    // the interactive installer prompt branch is removed so a future
    // displayLanguageSelector flip cannot reintroduce asymmetry.
    assert!(!template.contains("MUI_UNGETLANGUAGE"));
    assert!(!template.contains("MUI_LANGDLL_DISPLAY"));
    assert!(!template.contains("MUI_RESERVEFILE_LANGDLL"));
    assert!(!template.contains("DISPLAYLANGUAGESELECTOR"));
    // The installer does not persist a language: without MUI_LANGDLL_REGISTRY_*
    // MUI_LANGDLL_SAVELANGUAGE writes nothing, and the template has no explicit
    // HKCU Installer Language write. The uninstaller only reads a legacy/manual
    // value, validates it, and falls back to the OS default. Comments explain
    // the removed defines, so inspect only non-comment lines here.
    let template_code = template
        .lines()
        .filter(|line| !line.trim_start().starts_with(';'))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!template_code.contains("MUI_LANGDLL_REGISTRY"));
    assert!(
        !template_code.contains("WriteRegStr HKCU \"${MANUPRODUCTKEY}\" \"Installer Language\"")
    );

    let raw = read("tauri.conf.json");
    let config: Value = serde_json::from_str(&raw).unwrap();
    let nsis = &config["bundle"]["windows"]["nsis"];
    assert!(
        nsis.get("displayLanguageSelector")
            .is_none_or(|value| value == &Value::Bool(false)),
        "displayLanguageSelector must stay disabled: {nsis:?}"
    );

    let un_init = template.rfind("Function un.onInit").expect("un.onInit");
    let un_body = &template[un_init..];
    let passive_at = un_body
        .find("${GetOptions} $InstallerArgs \"/P\"")
        .expect("un /P parse");
    let update_at = un_body
        .find("${GetOptions} $InstallerArgs \"/UPDATE\"")
        .expect("un /UPDATE parse");
    let registry_at = un_body
        .find("ReadRegStr $0 HKCU \"${MANUPRODUCTKEY}\" \"Installer Language\"")
        .expect("saved language lookup");
    assert!(
        passive_at < registry_at && update_at < registry_at,
        "/P and /UPDATE must be parsed before the saved-language lookup"
    );
    let validation = "${If} $0 == \"1033\"\n    StrCpy $LANGUAGE 1033\n  ${ElseIf} $0 == \"2052\"\n    StrCpy $LANGUAGE 2052\n  ${EndIf}";
    assert!(
        un_body.contains(validation),
        "saved Installer Language must be validated against compiled ids 1033/2052: {un_body}"
    );
    assert!(
        !un_body.contains("StrCpy $LANGUAGE $0"),
        "saved registry value must not be copied blindly into $LANGUAGE"
    );
    assert!(!un_body.contains("MUI_UNGETLANGUAGE") && !un_body.contains("MUI_LANGDLL_DISPLAY"));

    let init_at = template.find("Function .onInit").expect(".onInit");
    let un_at = template.find("Function un.onInit").expect("un.onInit");
    let init_body = &template[init_at..un_at];
    assert!(!init_body.contains("MUI_LANGDLL_DISPLAY"));
    assert!(!init_body.contains("DISPLAYLANGUAGESELECTOR"));
}

#[test]
fn nsis_hook_prompts_are_bilingual_for_simplified_chinese() {
    let hook = read("installer-hooks.nsh");
    assert!(hook.contains("$LANGUAGE == 2052"));
    // Chinese Retain/Purge prompt keeps Yes=retain as the default button and
    // the same labels so the branch structure stays testable.
    assert!(hook.contains("选择如何处理 Alias Manager 数据"));
    assert!(hook.contains("保留数据（推荐，默认）"));
    assert!(hook.contains("删除别名数据（清除）"));
    assert!(hook.contains("Alias Manager 清理无法运行"));
    assert!(hook.contains("Alias Manager 清理未完成"));
    for (label, prompt) in [
        (
            "Chinese",
            hook.split("\n")
                .find(|line| line.contains("MessageBox MB_YESNO") && line.contains("选择如何处理"))
                .expect("Chinese purge prompt line"),
        ),
        (
            "English",
            hook.split("\n")
                .find(|line| {
                    line.contains("MessageBox MB_YESNO") && line.contains("Choose how to handle")
                })
                .expect("English purge prompt line"),
        ),
    ] {
        assert!(prompt.contains("MB_DEFBUTTON1"), "{label}: {prompt}");
        assert!(
            prompt.contains("IDNO aliasmgr_purge_data"),
            "{label}: {prompt}"
        );
        assert!(
            prompt.contains("IDCANCEL aliasmgr_keep_data"),
            "{label}: {prompt}"
        );
        assert!(
            !prompt.contains("IDYES"),
            "{label}: Yes must fall through to retain: {prompt}"
        );
    }
    let english_prompt = hook
        .split("\n")
        .find(|line| line.contains("MessageBox MB_YESNO") && line.contains("Choose how to handle"))
        .expect("English purge prompt line");
    assert!(english_prompt.contains("Keep data (recommended, default)"));
    assert!(english_prompt.contains("Delete alias data (purge)"));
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
        .find("StrCpy $AliasMgrMode \"retain\"")
        .expect("hook must initialize retain mode");
    let english_prompt_start = hook
        .find("Choose how to handle your Alias Manager data")
        .expect("missing English choice dialog text");
    let prompt = hook[..english_prompt_start]
        .rfind("MessageBox MB_YESNO")
        .expect("missing English choice dialog");
    let prompt_line_end = hook[prompt..]
        .find('\n')
        .map(|offset| prompt + offset)
        .unwrap_or(hook.len());
    let prompt_line = &hook[prompt..prompt_line_end];
    let purge_option = hook
        .find("/ALIASMGR_PURGE=")
        .expect("hook must support /ALIASMGR_PURGE=1");
    let option_purge_set = hook
        .find("StrCpy $AliasMgrMode \"purge\"")
        .expect("hook must have an explicit purge branch");
    let prompted_purge_set = prompt
        + hook[prompt..]
            .find("StrCpy $AliasMgrMode \"purge\"")
            .expect("dialog No branch must select purge");
    assert!(default_retain < prompt);
    assert!(
        purge_option < prompt,
        "explicit switch is checked before prompt"
    );
    assert!(option_purge_set < prompt);
    assert!(prompt < prompted_purge_set);
    assert!(prompt_line.contains("IDNO aliasmgr_purge_data"));
    assert!(prompt_line.contains("IDCANCEL aliasmgr_keep_data"));
    assert!(
        !prompt_line.contains("IDYES"),
        "Yes must fall through to the retain default instead of a label"
    );
    let purge_label = hook
        .find("aliasmgr_purge_data:")
        .expect("explicit No -> purge label required");
    let keep_label = hook
        .find("aliasmgr_keep_data:")
        .expect("explicit cancel -> keep label required");
    assert!(purge_label > prompt);
    assert!(keep_label > prompt);
    let after_purge = purge_label
        + hook[purge_label..]
            .find("StrCpy $AliasMgrMode \"purge\"")
            .expect("No label must select purge");
    let after_keep = keep_label
        + hook[keep_label..]
            .find("StrCpy $AliasMgrMode \"retain\"")
            .expect("cancel label must select retain");
    assert!(purge_label < after_purge);
    assert!(keep_label < after_keep);
    assert!(hook[prompt_line_end..].contains("Goto aliasmgr_choose_done"));
    assert!(hook.contains("MB_DEFBUTTON1"));
    assert!(hook.contains("MB_ICONQUESTION"));
    for phrase in [
        "Keep data (recommended, default)",
        "Delete alias data (purge)",
        "Removes Alias Manager loader blocks",
        "KEEPS generated files, aliases.db, aliases.db.open.lock, operation.journal, config.toml and backups",
        "Also deletes generated definition files, aliases.db, aliases.db.open.lock and operation.journal",
        "Backups, config.toml and all referenced target files are kept",
        "uninstalled either way",
    ] {
        assert!(hook.contains(phrase), "dialog must explain: {phrase}");
    }

    // Silent/passive/update paths never prompt or clean silently by surprise,
    // and /P and /UPDATE are parsed from $CMDLINE instead of relying on
    // Tauri template-private variables.
    assert!(hook.contains("${If} ${Silent}"));
    assert!(hook.contains("${GetOptions} $CMDLINE \"/P\""));
    assert!(hook.contains("${GetOptions} $CMDLINE \"/UPDATE\""));
    assert!(hook.contains("$AliasMgrIsPassive == \"1\""));
    assert!(hook.contains("$AliasMgrIsUpdate == \"1\""));
    assert!(hook.contains("StrCpy $AliasMgrIsPassive \"0\""));
    assert!(hook.contains("StrCpy $AliasMgrIsUpdate \"0\""));
    assert!(!hook.contains("$PassiveMode"));
    assert!(!hook.contains("$UpdateMode"));
    assert!(hook.contains("cleanup skipped (update)"));
    assert!(hook.contains("${ElseIf} $AliasMgrInteractive == \"1\""));
    assert!(hook.contains("StrCpy $AliasMgrInteractive \"0\""));

    // The running-app check runs before the prompt or any helper call so a
    // cancelled app-running prompt or failed silent kill leaves the app, its
    // loader blocks and data untouched.
    let check_guard = hook
        .find("!ifmacrodef CheckIfAppIsRunning")
        .expect("running-app check must be guarded by macrodef");
    let check_call = hook
        .find("!insertmacro CheckIfAppIsRunning \"$INSTDIR\\${MAINBINARYNAME}.exe\" \"${PRODUCTNAME}\"")
        .expect("hook must run Tauri's CheckIfAppIsRunning with template arguments");
    assert!(check_guard < check_call);
    assert!(
        check_call < prompt,
        "app check must precede the data prompt"
    );
    assert!(check_call < option_purge_set);

    // Helper invocation happens from PREUNINSTALL (before Tauri deletes files)
    // and uses the exact non-interactive CLI contract with --yes.
    let retain_call = "\"$INSTDIR\\${MAINBINARYNAME}.exe\" --uninstall --retain --yes --log-temp";
    let purge_call =
        "\"$INSTDIR\\${MAINBINARYNAME}.exe\" --uninstall --purge-aliases --yes --log-temp";
    let retain_call_pos = hook.find(retain_call).unwrap();
    let purge_call_pos = hook.find(purge_call).unwrap();
    assert!(hook.contains("nsExec::ExecToLog"));
    assert!(hook.contains(retain_call));
    assert!(hook.contains(purge_call));
    assert!(hook.contains("Pop $AliasMgrExit"));
    assert!(retain_call_pos > default_retain);
    assert!(check_call < retain_call_pos);
    assert!(check_call < purge_call_pos);

    // Missing helper: visible interactive warning with residual locations,
    // DetailPrint only when silent/passive, never reported as cleaned.
    assert!(hook.contains("${IfNot} ${FileExists} \"$INSTDIR\\${MAINBINARYNAME}.exe\""));
    assert!(hook.contains("helper missing; nothing changed"));
    assert!(hook.contains("No loader blocks or alias data were changed"));
    assert!(hook.contains("%LOCALAPPDATA%\\alias-manager"));
    assert!(hook.contains("aliases.db, aliases.db.open.lock, generated\\, operation.journal"));
    assert!(hook.contains("referenced target files were not touched"));

    // Helper failure (including malformed markers etc.): warning with exit code
    // and residual locations, uninstall continues rather than silently failing.
    assert!(hook.contains("StrCmp $AliasMgrExit \"0\" aliasmgr_cleanup_ok"));
    assert!(hook.contains("Alias Manager: cleanup failed ($AliasMgrExit)."));
    assert!(hook.contains("Alias Manager cleanup did not finish (exit code $AliasMgrExit)"));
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

    // F2-12: the helper presence check comes before the Retain/Purge choice,
    // and the missing-helper branch is a single OK warning with no choice.
    let helper_check = hook
        .find("${IfNot} ${FileExists} \"$INSTDIR\\${MAINBINARYNAME}.exe\"")
        .expect("helper existence check");
    let chinese_prompt_at = hook
        .find("选择如何处理 Alias Manager 数据")
        .expect("Chinese prompt");
    let choice_yesno_at = hook[..chinese_prompt_at]
        .rfind("MessageBox MB_YESNO")
        .expect("choice prompt line");
    assert!(
        helper_check < choice_yesno_at,
        "F2-12: helper check must precede the Retain/Purge prompt"
    );
    let purge_switch = helper_check
        + hook[helper_check..]
            .find("/ALIASMGR_PURGE=")
            .expect("purge switch");
    assert!(
        purge_switch > helper_check,
        "the missing-helper warning happens before any purge branch"
    );
    let helper_branch_start = hook[helper_check..]
        .find("Goto aliasmgr_cleanup_done")
        .map(|offset| helper_check + offset)
        .expect("missing-helper branch exits to cleanup done");
    let missing_branch = &hook[helper_check..helper_branch_start];
    assert!(
        !missing_branch.contains("MessageBox MB_YESNO"),
        "{missing_branch}"
    );
    assert!(missing_branch.contains("MessageBox MB_OK|MB_ICONEXCLAMATION|MB_TOPMOST"));
    // DetailPrint lines are localized (no English-only progress log on zh-CN).
    for localized_detail in [
        "Alias Manager：更新期间跳过清理。",
        "Alias Manager：缺少清理程序，未更改任何内容。",
        "Alias Manager：清理失败（退出码 $AliasMgrExit）。",
        "Alias Manager：清理完成（$AliasMgrMode）。",
    ] {
        assert!(
            hook.contains(localized_detail),
            "missing localized DetailPrint: {localized_detail}"
        );
    }
    // F2-12 (review): DetailPrint progress lines must fit the ~280px progress
    // log column. English lines stay under 52 columns (~5.4px/glyph); Chinese
    // glyphs count as two columns.
    fn display_columns(text: &str) -> usize {
        text.chars()
            .map(|character| if character.is_ascii() { 1 } else { 2 })
            .sum()
    }
    let detail_lines: Vec<&str> = hook
        .lines()
        .filter_map(|line| line.trim().strip_prefix("DetailPrint \""))
        .filter_map(|rest| rest.strip_suffix('"'))
        .collect();
    assert_eq!(
        detail_lines.len(),
        8,
        "expected four bilingual DetailPrint lines: {detail_lines:?}"
    );
    for line in &detail_lines {
        assert!(
            display_columns(line) <= 52,
            "DetailPrint line too long for the ~280px log column ({} columns): {line}",
            display_columns(line)
        );
    }
    for english in [
        "Alias Manager: cleanup skipped (update).",
        "Alias Manager: helper missing; nothing changed.",
        "Alias Manager: cleanup failed ($AliasMgrExit).",
        "Alias Manager: cleanup done ($AliasMgrMode).",
    ] {
        assert!(
            hook.contains(english),
            "missing English DetailPrint: {english}"
        );
        assert!(
            english.len() <= 52,
            "English DetailPrint is {} chars: {english}",
            english.len()
        );
    }
}

#[test]
fn tauri_config_uses_the_app_icon_for_the_nsis_installer() {
    let raw = read("tauri.conf.json");
    let config: Value = serde_json::from_str(&raw).expect("tauri.conf.json must be valid JSON");
    let nsis = &config["bundle"]["windows"]["nsis"];
    assert_eq!(
        nsis["installerIcon"],
        Value::String("icons/icon.ico".into()),
        "the NSIS setup.exe must use the branded app icon instead of the NSIS default"
    );

    // Every bundle icon entry exists and is non-empty.
    let icons = config["bundle"]["icon"]
        .as_array()
        .expect("bundle.icon must be an array");
    for entry in icons {
        let relative = entry.as_str().expect("icon entries are paths");
        let path = crate_dir().join(relative);
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("missing icon {relative}: {e}"));
        assert!(!bytes.is_empty(), "icon {relative} must not be empty");
    }
    assert!(
        icons.iter().any(|entry| entry == "icons/icon.ico"),
        "the installer icon must also be a bundle icon"
    );
    assert!(
        crate_dir().join("icons/icon.svg").is_file(),
        "icon source SVG must be committed"
    );

    // icon.ico is a valid multi-size icon: 16/32/48 DIB entries plus a 256px
    // PNG entry (PNG-in-ICO), all referenced within the file bounds.
    let ico = fs::read(crate_dir().join("icons/icon.ico")).expect("icons/icon.ico must exist");
    assert!(ico.len() > 6, "icon.ico is too short");
    let u16_le = |offset: usize| u16::from_le_bytes([ico[offset], ico[offset + 1]]);
    let u32_le = |offset: usize| {
        u32::from_le_bytes([
            ico[offset],
            ico[offset + 1],
            ico[offset + 2],
            ico[offset + 3],
        ])
    };
    assert_eq!(u16_le(0), 0, "ICONDIR reserved field");
    assert_eq!(u16_le(2), 1, "ICONDIR type must be 1 (icon)");
    let count = u16_le(4) as usize;
    assert_eq!(count, 4, "expected 16/32/48/256 ICO entries");
    fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
        assert!(bytes.len() >= 24, "PNG header is truncated");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "invalid PNG signature");
        assert_eq!(&bytes[12..16], b"IHDR", "first PNG chunk must be IHDR");
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        assert!(width > 0 && height > 0, "PNG dimensions must be non-zero");
        (width, height)
    }
    let mut sizes = Vec::new();
    for index in 0..count {
        let entry = 6 + index * 16;
        let width = if ico[entry] == 0 {
            256
        } else {
            u16::from(ico[entry])
        };
        let height = if ico[entry + 1] == 0 {
            256
        } else {
            u16::from(ico[entry + 1])
        };
        assert_eq!(width, height, "icon entries must be square");
        let bytes_in_res = u32_le(entry + 8) as usize;
        let offset = u32_le(entry + 12) as usize;
        assert!(bytes_in_res > 0, "empty ICO entry {width}");
        assert!(
            offset + bytes_in_res <= ico.len(),
            "ICO entry {width} points past the end of the file"
        );
        let data = &ico[offset..offset + bytes_in_res];
        if width == 256 {
            assert_eq!(&data[..4], b"\x89PNG", "256px entry should be PNG-in-ICO");
            assert_eq!(png_dimensions(data), (256, 256), "256px ICO PNG dimensions");
        } else {
            assert_eq!(
                u32::from_le_bytes([data[0], data[1], data[2], data[3]]),
                40,
                "small ICO entries use a BITMAPINFOHEADER"
            );
            let bi_width = i32::from_le_bytes([data[4], data[5], data[6], data[7]]);
            let bi_height = i32::from_le_bytes([data[8], data[9], data[10], data[11]]);
            let bit_count = u16::from_le_bytes([data[14], data[15]]);
            assert_eq!(bi_width, i32::from(width), "DIB biWidth for {width}px");
            assert_eq!(
                bi_height,
                i32::from(height) * 2,
                "DIB biHeight includes the AND mask for {width}px"
            );
            assert_eq!(bit_count, 32, "DIB entries are 32bpp for {width}px");
            let mask_row = (width as usize).div_ceil(32) * 4;
            assert_eq!(
                data.len(),
                40 + width as usize * height as usize * 4 + mask_row * height as usize
            );
        }
        sizes.push(width);
    }
    sizes.sort_unstable();
    assert_eq!(sizes, vec![16, 32, 48, 256]);

    // Bundle PNGs carry the expected pixel dimensions and real content.
    for (relative, expected) in [
        ("icons/32x32.png", 32u32),
        ("icons/128x128.png", 128),
        ("icons/128x128@2x.png", 256),
        ("icons/icon.png", 512),
    ] {
        let bytes = fs::read(crate_dir().join(relative))
            .unwrap_or_else(|e| panic!("missing PNG {relative}: {e}"));
        assert_eq!(
            png_dimensions(&bytes),
            (expected, expected),
            "{relative} dimensions"
        );
        assert!(
            bytes.len() > 1024,
            "{relative} looks blank or truncated ({} bytes)",
            bytes.len()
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
