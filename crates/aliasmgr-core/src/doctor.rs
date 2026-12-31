//! Read-only diagnostics shared by the CLI and the GUI.
//!
//! Both front ends call [`diagnose`] so they agree on target shells, the
//! monotonic revision floor, loader probing, and finding codes. The helper
//! never repairs anything; actionable findings are surfaced to the UI.

use crate::{
    config::AppPaths,
    detection,
    error::AliasError,
    integration,
    model::{AliasRecord, ShellKind},
    shell_setup,
    shells::common,
    storage::Database,
    sync,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const KNOWN_SHELLS: [ShellKind; 4] = [
    ShellKind::Bash,
    ShellKind::Zsh,
    ShellKind::PowerShell5,
    ShellKind::PowerShell7,
];

/// Action text for a `stale` finding whose shell is still referenced by
/// aliases or tombstones. Part of the cross-crate localization contract: the
/// TUI matches this text when localizing by stable finding code.
pub const STALE_ACTION_SYNC: &str = "执行同步";

/// Action text for a `stale` finding whose shell has no alias/tombstone and
/// therefore can only be fixed by manually removing the leftover file. Part of
/// the same cross-crate localization contract as [`STALE_ACTION_SYNC`].
pub const STALE_ACTION_MANUAL: &str =
    "该 Shell 已无别名；请手动删除对应生成文件，或创建别名后重新同步";

/// One diagnostic finding. `code` is stable and localized by the GUI/TUI;
/// messages stay in the backend for the CLI and unknown-code fallbacks, and
/// stale actions are pinned by [`STALE_ACTION_SYNC`] / [`STALE_ACTION_MANUAL`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorFinding {
    pub shell: Option<ShellKind>,
    pub severity: &'static str,
    pub code: &'static str,
    pub message: String,
    pub action: Option<String>,
    pub detail: Option<String>,
}

fn finding(
    shell: Option<ShellKind>,
    severity: &'static str,
    code: &'static str,
    message: String,
) -> DoctorFinding {
    DoctorFinding {
        shell,
        severity,
        code,
        message,
        action: None,
        detail: None,
    }
}

fn shell_label(shell: &ShellKind) -> String {
    format!("{shell:?}")
}

fn loader_read_finding(shell: &ShellKind, error: &AliasError) -> DoctorFinding {
    let (code, action, suffix) = match error {
        AliasError::Io(io) => match io.kind() {
            std::io::ErrorKind::PermissionDenied => (
                "loader_permission",
                "检查 Shell 配置文件权限后重试",
                "权限不足",
            ),
            std::io::ErrorKind::InvalidData => (
                "loader_unreadable",
                "检查 Shell 配置文件的编码后重试",
                "编码无效",
            ),
            _ => ("loader_io", "检查 Shell 配置文件后重试", "读取失败"),
        },
        AliasError::UnsafePath => (
            "loader_unsafe",
            "修复 Alias Manager 标记后重试",
            "标记不成对或顺序错误",
        ),
        AliasError::Config(_) => ("config_invalid", "修复 config.toml 后重试", "配置文件无效"),
        _ => ("loader_unreadable", "检查 Shell 配置文件后重试", "无法读取"),
    };
    let mut value = finding(
        Some(shell.clone()),
        "warning",
        code,
        format!("Shell {} 加载块{}", shell_label(shell), suffix),
    );
    value.action = Some(action.to_string());
    value.detail = Some(error.to_string());
    value
}

/// Builds every read-only diagnostic finding for one config root.
///
/// `database_path_exists` must be captured before opening the database, since
/// opening creates the file. All other state is read from `database`/`aliases`.
pub fn diagnose(
    config_dir: &Path,
    database_path_exists: bool,
    database: &Database,
    aliases: &[AliasRecord],
) -> Result<Vec<DoctorFinding>, AliasError> {
    let paths = AppPaths {
        root: config_dir.to_path_buf(),
    };
    let mut findings = Vec::new();
    if !database_path_exists {
        let mut value = finding(None, "error", "database_missing", "数据库文件缺失".into());
        value.action = Some("创建或选择配置目录".into());
        findings.push(value);
    }

    // Shared target-shell and revision rules: a revision-0 record is treated
    // as revision 1 by sync, so Doctor must render with the same value.
    let referenced_shells = sync::referenced_shells(database, aliases)?;
    let current_revision = sync::current_revision(database, aliases)?;

    let mut managed_names = BTreeMap::new();
    for kind in KNOWN_SHELLS.iter() {
        managed_names.insert(kind.clone(), database.managed_name_set(kind)?);
    }

    let coordinator = sync::SyncCoordinator::new(config_dir);
    let mut stale_details: BTreeMap<ShellKind, String> = BTreeMap::new();
    for kind in KNOWN_SHELLS.iter() {
        let path = paths.generated_path(kind.as_str());
        // Never invent "missing" findings for shells no alias targets, but do
        // validate a leftover generated file that actually exists.
        if !referenced_shells.contains(kind) && !path.exists() {
            continue;
        }
        if !path.exists() {
            findings.push(finding(
                Some(kind.clone()),
                "warning",
                "generated_missing",
                format!("生成文件缺失: {}", shell_label(kind)),
            ));
            continue;
        }
        let content = match std::fs::read(&path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(content) => content,
                Err(error) => {
                    let mut value = finding(
                        Some(kind.clone()),
                        "warning",
                        "generated_unreadable",
                        format!("生成文件编码无效: {}", shell_label(kind)),
                    );
                    value.detail = Some(error.to_string());
                    findings.push(value);
                    continue;
                }
            },
            Err(error) => {
                let mut value = finding(
                    Some(kind.clone()),
                    "warning",
                    "generated_unreadable",
                    format!("生成文件无法读取: {}", shell_label(kind)),
                );
                value.detail = Some(error.to_string());
                findings.push(value);
                continue;
            }
        };
        let expected = content
            .lines()
            .find_map(|line| line.strip_prefix("# file_checksum: "));
        let actual = sync::content_checksum(&content);
        let mut modified = false;
        match expected {
            Some(expected) if sync::verify_file_checksum(&content, expected) => {}
            Some(expected) => {
                modified = true;
                let mut value = finding(
                    Some(kind.clone()),
                    "warning",
                    "generated_modified",
                    format!(
                        "生成文件校验和不匹配（可能被手工修改）: {}",
                        shell_label(kind)
                    ),
                );
                value.detail = Some(format!("expected {expected}, actual {actual}"));
                findings.push(value);
            }
            None => {
                modified = true;
                let mut value = finding(
                    Some(kind.clone()),
                    "warning",
                    "generated_modified",
                    format!("生成文件缺少校验和标记: {}", shell_label(kind)),
                );
                value.detail = Some(format!("expected <missing>, actual {actual}"));
                findings.push(value);
            }
        }
        if modified {
            continue;
        }
        let Some(names) = managed_names.get(kind) else {
            continue;
        };
        let shell_aliases: Vec<AliasRecord> = aliases
            .iter()
            .filter(|alias| alias.shells.contains(kind))
            .cloned()
            .collect();
        match coordinator.render_shell(&shell_aliases, kind, current_revision, names) {
            Ok(body) => {
                let expected_checksum = sync::content_checksum(&body);
                if expected_checksum != actual {
                    stale_details.insert(
                        kind.clone(),
                        format!("expected checksum {expected_checksum}, actual {actual}"),
                    );
                }
            }
            Err(error) => {
                let mut value = finding(
                    Some(kind.clone()),
                    "warning",
                    "render_failed",
                    format!("无法渲染预期内容: {}", shell_label(kind)),
                );
                value.detail = Some(error.to_string());
                findings.push(value);
            }
        }
    }

    let mut loader_shells: BTreeSet<ShellKind> = referenced_shells.iter().cloned().collect();
    for state in database.shell_states()? {
        loader_shells.insert(state.shell.clone());
        if let Some(error) = &state.last_error {
            let mut value = finding(
                Some(state.shell.clone()),
                "error",
                "sync_failed",
                format!("Shell {} 同步失败", shell_label(&state.shell)),
            );
            value.detail = Some(error.clone());
            findings.push(value);
        }
        if state.applied_revision < current_revision {
            stale_details.entry(state.shell.clone()).or_insert_with(|| {
                format!(
                    "applied revision {}, expected {current_revision}",
                    state.applied_revision
                )
            });
        }
    }

    // Probe real profiles. Shells sharing one profile path are grouped: a
    // block matching any expected loader for that path counts as installed for
    // every shell using it, so Doctor cannot enter an install loop.
    match paths.load_config() {
        Err(error) => {
            let mut value = finding(None, "error", "config_invalid", "配置文件无效".into());
            value.action = Some("修复 config.toml 后重试".into());
            value.detail = Some(error.to_string());
            findings.push(value);
        }
        Ok(config) => {
            // `shells.executables.*` overrides are authoritative for detection,
            // so an override that is missing or not executable must be
            // reported instead of silently leaving the shell "not detected".
            for (name, path) in &config.shells.executables {
                let Some(kind) = ShellKind::parse_supported(name) else {
                    continue;
                };
                if !path.is_file() {
                    let mut value = finding(
                        Some(kind.clone()),
                        "warning",
                        "executable_override_missing",
                        format!(
                            "Shell {} 可执行文件覆盖路径不存在: {}",
                            shell_label(&kind),
                            path.display()
                        ),
                    );
                    value.action = Some("修正或清除 shells.executables 覆盖".into());
                    value.detail = Some(format!("shells.executables.{name} = {}", path.display()));
                    findings.push(value);
                } else if !detection::is_executable_file(path) {
                    let mut value = finding(
                        Some(kind.clone()),
                        "warning",
                        "executable_override_not_executable",
                        format!(
                            "Shell {} 可执行文件覆盖路径不可执行: {}",
                            shell_label(&kind),
                            path.display()
                        ),
                    );
                    value.action = Some("修正文件权限或清除 shells.executables 覆盖".into());
                    value.detail = Some(format!("shells.executables.{name} = {}", path.display()));
                    findings.push(value);
                }
            }
            // Marker blocks left at profiles recorded before an override was
            // cleared or changed are still removable; surface them so users
            // know uninstall will clean the old location too.
            for (name, previous) in &config.shells.previous_profiles {
                let Some(kind) = ShellKind::parse_supported(name) else {
                    continue;
                };
                let current = integration::loader_target(&config, &paths, kind.as_str())
                    .ok()
                    .map(|target| target.path);
                for path in previous {
                    if current.as_deref() == Some(path.as_path()) {
                        continue;
                    }
                    let Ok(content) = std::fs::read_to_string(path) else {
                        continue;
                    };
                    match common::loader_position(&content) {
                        Ok(common::LoaderPosition::Missing) => {}
                        Ok(_) => {
                            let mut value = finding(
                                Some(kind.clone()),
                                "warning",
                                "legacy_loader_block",
                                format!("旧配置位置仍有 Alias Manager 标记块: {}", path.display()),
                            );
                            value.action = Some(
                                "运行 aliasmgr uninstall（或 GUI 设置 → 危险区域 → 卸载）清理旧位置的标记块"
                                    .into(),
                            );
                            value.detail = Some(format!(
                                "shell: {}; profile: {}",
                                kind.as_str(),
                                path.display()
                            ));
                            findings.push(value);
                        }
                        Err(_) => {
                            let mut value = loader_read_finding(&kind, &AliasError::UnsafePath);
                            value.detail = Some(format!("profile: {}", path.display()));
                            findings.push(value);
                        }
                    }
                }
            }
            // Enabled shells are exactly what the startup banner checks: an
            // enabled shell whose loader is invalid or missing must produce a
            // Doctor finding too, even when no alias targets it yet.
            let enabled = shell_setup::enabled_shells(&config);
            let mut probed_shells = loader_shells.clone();
            for kind in &enabled {
                probed_shells.insert(kind.clone());
            }
            let mut groups: BTreeMap<PathBuf, Vec<ShellKind>> = BTreeMap::new();
            for shell in &probed_shells {
                match integration::loader_target(&config, &paths, shell.as_str()) {
                    Ok(target) => groups.entry(target.path).or_default().push(shell.clone()),
                    // No profile exists for this shell on this platform.
                    Err(AliasError::ShellNotInstalled) => {
                        if enabled.contains(shell) {
                            // No executable/profile target exists on this
                            // platform, so an "Install shell integration" button
                            // would always fail; use the unsupported-loader code
                            // (no action) and explain the missing target.
                            let mut value = finding(
                                Some(shell.clone()),
                                "warning",
                                "loader_unsupported",
                                format!(
                                    "Shell {} 未安装，此平台上没有可用的 profile 目标",
                                    shell_label(shell)
                                ),
                            );
                            value.action = Some(
                                "在此平台安装该 Shell，或在 Shell 集成设置中禁用该 Shell".into(),
                            );
                            value.detail = Some(format!(
                                "shell {} has no profile target on this platform",
                                shell_label(shell)
                            ));
                            findings.push(value);
                        }
                    }
                    Err(error) => findings.push(loader_read_finding(shell, &error)),
                }
            }
            for (path, shells) in groups {
                let expected = shells
                    .iter()
                    .filter_map(|shell| {
                        integration::expected_loader(&paths, shell.as_str())
                            .ok()
                            .map(|(_, loader)| loader)
                    })
                    .collect::<Vec<_>>();
                let content = match integration::profile_content(&path) {
                    Ok(content) => content,
                    Err(error) => {
                        for shell in &shells {
                            findings.push(loader_read_finding(shell, &error));
                        }
                        continue;
                    }
                };
                match common::loader_position(&content) {
                    Err(error) => {
                        for shell in &shells {
                            findings.push(loader_read_finding(shell, &error));
                        }
                    }
                    Ok(position) => {
                        let matching = expected
                            .iter()
                            .filter(|loader| integration::block_matches(&content, loader))
                            .count();
                        let installed = path.exists()
                            && position == common::LoaderPosition::AtEnd
                            && matching > 0;
                        if !installed {
                            for shell in &shells {
                                let mut value = finding(
                                    Some(shell.clone()),
                                    "warning",
                                    "loader_missing",
                                    format!("Shell {} 加载块未安装", shell_label(shell)),
                                );
                                value.action = Some("重新安装 Shell 集成".into());
                                value.detail = Some(format!("profile: {}", path.display()));
                                findings.push(value);
                            }
                        } else if shells.len() > 1 && matching < expected.len() {
                            // One block can only source one generated file. A
                            // shared profile therefore cannot load every
                            // shell's aliases; surface that instead of calling
                            // all shells healthy (and without an install button
                            // that would just replace the other shell's block).
                            let names = shells
                                .iter()
                                .map(shell_label)
                                .collect::<Vec<_>>()
                                .join(", ");
                            let mut value = finding(
                                None,
                                "warning",
                                "loader_shared_path",
                                format!(
                                    "Shell 配置路径被多个 Shell 共享，只能加载部分生成文件: {names}"
                                ),
                            );
                            value.detail = Some(format!(
                                "profile: {}; matched {matching} of {} expected loaders",
                                path.display(),
                                expected.len()
                            ));
                            findings.push(value);
                        }
                    }
                }
            }
        }
    }

    for (shell, detail) in stale_details {
        let mut value = finding(
            Some(shell.clone()),
            "warning",
            "stale",
            format!("Shell {} 生成文件过期", shell_label(&shell)),
        );
        // `sync` only targets shells referenced by aliases or tombstones. A
        // leftover file or a shell_state-only shell cannot be cleared by it,
        // so point at the manual remedy instead of an ineffective sync action.
        value.action = Some(if referenced_shells.contains(&shell) {
            STALE_ACTION_SYNC.into()
        } else {
            STALE_ACTION_MANUAL.into()
        });
        value.detail = Some(detail);
        findings.push(value);
    }
    if let Some(error) = database.reliability_error() {
        let mut value = finding(None, "warning", "unreliable_filesystem", error.to_string());
        value.action = Some("改用本地配置目录".into());
        findings.push(value);
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AliasRecord, ShellKind};

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "aliasmgr-doctor-core-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ))
    }

    fn finding_code<'a>(findings: &'a [DoctorFinding], code: &str) -> Option<&'a DoctorFinding> {
        findings.iter().find(|finding| finding.code == code)
    }

    #[test]
    fn orphan_generated_file_is_reported_with_manual_guidance_and_removal_clears_it() {
        let root = temp_root("orphan");
        std::fs::create_dir_all(root.join("generated")).unwrap();
        let database = Database::open(root.join("aliases.db")).unwrap();
        let body = "# Alias Manager\n# revision: 1\nghost() { true; }\n";
        let checksum = sync::content_checksum(body);
        let path = root.join("generated/bash.sh");
        std::fs::write(&path, format!("{body}# file_checksum: {checksum}\n")).unwrap();

        let findings = diagnose(&root, true, &database, &[]).unwrap();
        let stale = findings
            .iter()
            .find(|finding| finding.code == "stale" && finding.shell == Some(ShellKind::Bash))
            .expect("orphan file must be stale");
        let action = stale.action.as_deref().unwrap_or_default();
        assert!(action.contains("删除"), "manual remedy expected: {action}");

        // The documented remedy (manual removal) clears the finding; there is
        // no alias for sync to target.
        std::fs::remove_file(&path).unwrap();
        let findings = diagnose(&root, true, &database, &[]).unwrap();
        assert!(!findings
            .iter()
            .any(|finding| finding.code == "stale" && finding.shell == Some(ShellKind::Bash)));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shared_profile_that_only_covers_one_shell_is_reported() {
        let root = temp_root("shared");
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let shared = root.join("shared.rc");
        let mut config = crate::config::AppConfig::default();
        config.shells.bash_rc_path = Some(shared.clone());
        config.shells.zsh_rc_path = Some(shared.clone());
        config.save(&paths).unwrap();
        let database = Database::open(root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash, ShellKind::Zsh],
                ..Default::default()
            })
            .unwrap();

        // Install the bash loader; the shared path now sources bash.sh only,
        // so a zsh-only alias would never load.
        integration::install_loader(&paths, "bash").unwrap();
        let aliases = database.list_aliases().unwrap();
        let findings = diagnose(&root, true, &database, &aliases).unwrap();
        assert!(
            finding_code(&findings, "loader_shared_path").is_some(),
            "a shared profile covering only one shell must be reported: {findings:?}"
        );
        assert!(
            finding_code(&findings, "loader_missing").is_none(),
            "the shared block itself is not missing: {findings:?}"
        );
        let shared_finding = finding_code(&findings, "loader_shared_path").unwrap();
        assert_eq!(shared_finding.severity, "warning");
        assert!(
            shared_finding.action.is_none(),
            "no install button for shared paths"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_config_and_marker_order_are_reported_distinctly() {
        let root = temp_root("config-marker");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("config.toml"), "not = [valid").unwrap();
        let database = Database::open(root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        let aliases = database.list_aliases().unwrap();
        let findings = diagnose(&root, true, &database, &aliases).unwrap();
        assert!(
            finding_code(&findings, "config_invalid").is_some(),
            "malformed config.toml must be config_invalid, not a profile error: {findings:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn inverted_markers_are_reported_as_loader_unsafe() {
        let root = temp_root("inverted-markers");
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let profile = root.join("bashrc");
        let mut config = crate::config::AppConfig::default();
        config.shells.bash_rc_path = Some(profile.clone());
        config.save(&paths).unwrap();
        std::fs::write(
            &profile,
            format!(
                "before\n{}\nuser middle\n{}\nafter\n",
                common::END_MARKER,
                common::START_MARKER
            ),
        )
        .unwrap();
        let database = Database::open(root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        let aliases = database.list_aliases().unwrap();
        let findings = diagnose(&root, true, &database, &aliases).unwrap();
        assert!(
            finding_code(&findings, "loader_unsafe").is_some(),
            "inverted markers must not be reported as merely missing: {findings:?}"
        );
        assert!(
            finding_code(&findings, "loader_unreadable").is_none()
                && finding_code(&findings, "config_invalid").is_none(),
            "marker errors must have their own headline: {findings:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn enabled_shell_without_a_loader_reports_a_finding_even_without_aliases() {
        let root = temp_root("enabled-no-loader");
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let mut config = crate::config::AppConfig::default();
        config.shells.enabled = vec!["bash".into()];
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config.save(&paths).unwrap();
        let database = Database::open(root.join("aliases.db")).unwrap();
        let findings = diagnose(&root, true, &database, &[]).unwrap();
        let missing = finding_code(&findings, "loader_missing")
            .unwrap_or_else(|| panic!("enabled shell must be diagnosed: {findings:?}"));
        assert_eq!(missing.shell, Some(ShellKind::Bash));
        // The startup banner and Doctor now agree: an enabled shell with an
        // invalid/missing loader is never reported as "No diagnostic findings".
        assert!(findings
            .iter()
            .any(|finding| finding.shell == Some(ShellKind::Bash)));
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(not(windows))]
    #[test]
    fn enabled_shell_without_a_profile_target_is_reported_without_an_install_action() {
        let root = temp_root("enabled-unavailable");
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let mut config = crate::config::AppConfig::default();
        config.shells.enabled = vec!["powershell5".into()];
        config.save(&paths).unwrap();
        let database = Database::open(root.join("aliases.db")).unwrap();
        let findings = diagnose(&root, true, &database, &[]).unwrap();
        let finding = finding_code(&findings, "loader_unsupported")
            .unwrap_or_else(|| panic!("unavailable enabled shell must be diagnosed: {findings:?}"));
        assert_eq!(finding.shell, Some(ShellKind::PowerShell5));
        assert!(
            finding.action.as_deref().unwrap_or("").contains("禁用"),
            "the manual suggestion must not tell the user to install shell integration again"
        );
        assert!(finding.detail.as_deref().unwrap_or("").contains("profile"));
        assert!(
            finding_code(&findings, "loader_missing").is_none(),
            "the unavailable shell must not be reported as a missing loader"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stale_action_constants_are_the_pinned_cross_crate_contract() {
        assert_eq!(STALE_ACTION_SYNC, "执行同步");
        assert_eq!(
            STALE_ACTION_MANUAL,
            "该 Shell 已无别名；请手动删除对应生成文件，或创建别名后重新同步"
        );
        assert!(STALE_ACTION_MANUAL.contains("删除"));
    }

    #[test]
    fn missing_executable_override_is_reported_by_doctor() {
        let root = temp_root("exec-missing");
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let missing = root.join("does-not-exist").join("fakebash");
        let mut config = crate::config::AppConfig::default();
        config
            .shells
            .executables
            .insert("bash".into(), missing.clone());
        config.save(&paths).unwrap();
        let database = Database::open(root.join("aliases.db")).unwrap();
        let findings = diagnose(&root, true, &database, &[]).unwrap();
        let finding = findings
            .iter()
            .find(|finding| finding.code == "executable_override_missing")
            .unwrap_or_else(|| {
                panic!("missing executable override must be reported: {findings:?}")
            });
        assert_eq!(finding.severity, "warning");
        assert_eq!(finding.shell, Some(ShellKind::Bash));
        assert!(finding.message.contains("fakebash"));
        assert!(finding
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("shells.executables.bash"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn non_executable_override_is_reported_and_not_detected() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("exec-no-bit");
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let path = root.join("fakebash");
        std::fs::write(
            &path,
            "#!/bin/sh
",
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut config = crate::config::AppConfig::default();
        config
            .shells
            .executables
            .insert("bash".into(), path.clone());
        config.save(&paths).unwrap();
        assert!(!detection::is_executable_file(&path));
        assert!(!detection::detect_shell(&config, &ShellKind::Bash).detected);
        let database = Database::open(root.join("aliases.db")).unwrap();
        let findings = diagnose(&root, true, &database, &[]).unwrap();
        assert!(
            findings
                .iter()
                .any(|finding| finding.code == "executable_override_not_executable"),
            "{findings:?}"
        );
        // Making it executable clears the finding and detects the shell.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(detection::is_executable_file(&path));
        assert!(detection::detect_shell(&config, &ShellKind::Bash).detected);
        let findings = diagnose(&root, true, &database, &[]).unwrap();
        assert!(!findings
            .iter()
            .any(|finding| finding.code == "executable_override_not_executable"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn legacy_loader_block_at_previous_profile_path_is_reported() {
        let root = temp_root("legacy-block");
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let old = root.join("old-profile.ps1");
        let new = root.join("new-profile.ps1");
        let loader = common::render_loader(&paths.generated_path("powershell7"));
        std::fs::write(
            &old,
            common::install_loader(
                "user
", &loader,
            )
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            &new, "user
",
        )
        .unwrap();
        let mut config = crate::config::AppConfig::default();
        config.shells.powershell7_profile_path = Some(new.clone());
        config
            .shells
            .previous_profiles
            .insert("powershell7".into(), vec![old.clone()]);
        config.save(&paths).unwrap();
        let database = Database::open(root.join("aliases.db")).unwrap();
        let findings = diagnose(&root, true, &database, &[]).unwrap();
        let finding = findings
            .iter()
            .find(|finding| finding.code == "legacy_loader_block")
            .unwrap_or_else(|| panic!("legacy block must be reported: {findings:?}"));
        assert_eq!(finding.severity, "warning");
        assert_eq!(finding.shell, Some(ShellKind::PowerShell7));
        assert!(
            finding
                .action
                .as_deref()
                .unwrap_or_default()
                .contains("危险区域"),
            "action should mention the GUI Danger zone cleanup: {:?}",
            finding.action
        );
        assert!(finding
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("old-profile.ps1"));
        // Once the block is gone (for example after uninstall), the finding clears.
        std::fs::write(
            &old, "user
",
        )
        .unwrap();
        let findings = diagnose(&root, true, &database, &[]).unwrap();
        assert!(!findings
            .iter()
            .any(|finding| finding.code == "legacy_loader_block"));
        let _ = std::fs::remove_dir_all(root);
    }
}
