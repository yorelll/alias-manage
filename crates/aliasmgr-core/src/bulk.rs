//! Bulk alias operations shared by the TUI and available to other front ends.
//!
//! Every item is checked independently against its expected revision through
//! the same `AliasService` checked methods single-item operations use, so a
//! stale target is reported as a conflict and never overwritten silently.
//! Successful items keep the existing validation, checksum, revision and
//! tombstone rules (one transaction per item); a partial failure never rolls
//! back items that already succeeded.

use crate::{
    error::AliasError,
    model::{AliasRecord, ShellKind},
    service::AliasService,
};
use uuid::Uuid;

/// One selected record plus the revision the caller last observed. The name is
/// only used to report rows that no longer exist in the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkTarget {
    pub id: Uuid,
    pub expected_revision: i64,
    pub name: String,
}

impl BulkTarget {
    pub fn new(id: Uuid, expected_revision: i64, name: impl Into<String>) -> Self {
        Self {
            id,
            expected_revision,
            name: name.into(),
        }
    }

    pub fn from_record(record: &AliasRecord) -> Self {
        Self {
            id: record.id,
            expected_revision: record.revision,
            name: record.name.clone(),
        }
    }
}

/// Why a bulk item was left untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkSkipReason {
    AlreadyEnabled,
    AlreadyDisabled,
    TagAlreadyPresent,
    TagNotPresent,
}

/// Per-item outcome of a bulk operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BulkOutcome {
    Updated,
    Skipped(BulkSkipReason),
    Conflict(String),
    NotFound,
    Error(String),
}

impl BulkOutcome {
    pub fn is_updated(&self) -> bool {
        matches!(self, Self::Updated)
    }

    pub fn is_failed(&self) -> bool {
        matches!(self, Self::Conflict(_) | Self::NotFound | Self::Error(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkItemResult {
    pub id: Uuid,
    pub name: String,
    pub outcome: BulkOutcome,
    /// Shells of the stored record at the time of a successful write; empty for
    /// skipped/failed items. Callers use this to sync only affected shells.
    pub shells: Vec<ShellKind>,
}

impl BulkItemResult {
    pub fn is_updated(&self) -> bool {
        self.outcome.is_updated()
    }
}

/// Trims tags, drops blanks and removes exact duplicates while preserving
/// input order. Matches the TUI editor's tag normalization.
pub fn normalize_tags(values: &[String]) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() || result.iter().any(|existing| existing == trimmed) {
            continue;
        }
        result.push(trimmed.to_string());
    }
    result
}

fn item(id: Uuid, name: String, outcome: BulkOutcome, shells: Vec<ShellKind>) -> BulkItemResult {
    BulkItemResult {
        id,
        name,
        outcome,
        shells,
    }
}

fn updated(record: &AliasRecord) -> BulkItemResult {
    item(
        record.id,
        record.name.clone(),
        BulkOutcome::Updated,
        record.shells.clone(),
    )
}

fn error_result(record: &AliasRecord, error: AliasError) -> BulkItemResult {
    let outcome = match error {
        AliasError::AliasConflict(message) => BulkOutcome::Conflict(message),
        AliasError::NotFound(_) => BulkOutcome::NotFound,
        other => BulkOutcome::Error(other.to_string()),
    };
    item(record.id, record.name.clone(), outcome, Vec::new())
}

impl<'a> AliasService<'a> {
    fn load_bulk_target(&self, target: &BulkTarget) -> Result<AliasRecord, BulkItemResult> {
        match self.get(target.id) {
            Ok(Some(current)) if current.revision == target.expected_revision => Ok(current),
            Ok(Some(current)) => Err(item(
                target.id,
                current.name.clone(),
                BulkOutcome::Conflict(format!(
                    "alias {} changed since revision {} (found {})",
                    current.name, target.expected_revision, current.revision
                )),
                Vec::new(),
            )),
            Ok(None) => Err(item(
                target.id,
                target.name.clone(),
                BulkOutcome::NotFound,
                Vec::new(),
            )),
            Err(error) => Err(item(
                target.id,
                target.name.clone(),
                BulkOutcome::Error(error.to_string()),
                Vec::new(),
            )),
        }
    }

    /// Enable or disable each target with its own revision guard. Items
    /// already in the requested state are skipped without bumping revisions.
    pub fn bulk_set_enabled(&self, targets: &[BulkTarget], enabled: bool) -> Vec<BulkItemResult> {
        targets
            .iter()
            .map(|target| {
                let current = match self.load_bulk_target(target) {
                    Ok(current) => current,
                    Err(result) => return result,
                };
                if current.enabled == enabled {
                    let reason = if enabled {
                        BulkSkipReason::AlreadyEnabled
                    } else {
                        BulkSkipReason::AlreadyDisabled
                    };
                    return item(
                        current.id,
                        current.name.clone(),
                        BulkOutcome::Skipped(reason),
                        Vec::new(),
                    );
                }
                match self.set_enabled_checked(&current, enabled, target.expected_revision) {
                    Ok(saved) => updated(&saved),
                    Err(error) => error_result(&current, error),
                }
            })
            .collect()
    }

    /// Delete each target after its revision guard passes. Tombstones are
    /// written per affected shell in the same transaction as each delete, as
    /// in `delete_checked`; a conflict writes neither the delete nor a
    /// tombstone and leaves the record untouched.
    pub fn bulk_delete(&self, targets: &[BulkTarget]) -> Vec<BulkItemResult> {
        targets
            .iter()
            .map(|target| {
                let current = match self.load_bulk_target(target) {
                    Ok(current) => current,
                    Err(result) => return result,
                };
                match self.delete_checked(&current, target.expected_revision) {
                    Ok(true) => updated(&current),
                    Ok(false) => item(
                        current.id,
                        current.name.clone(),
                        BulkOutcome::NotFound,
                        Vec::new(),
                    ),
                    Err(error) => error_result(&current, error),
                }
            })
            .collect()
    }

    /// Append normalized tags to each target. Tags are trimmed, blank values
    /// are dropped and duplicates are removed before comparing with the stored
    /// list; a record whose tags would not change is skipped.
    pub fn bulk_add_tags(&self, targets: &[BulkTarget], tags: &[String]) -> Vec<BulkItemResult> {
        let normalized = normalize_tags(tags);
        targets
            .iter()
            .map(|target| {
                if normalized.is_empty() {
                    return item(
                        target.id,
                        target.name.clone(),
                        BulkOutcome::Error("at least one non-empty tag is required".into()),
                        Vec::new(),
                    );
                }
                let current = match self.load_bulk_target(target) {
                    Ok(current) => current,
                    Err(result) => return result,
                };
                let mut combined = current.tags.clone();
                combined.extend(normalized.iter().cloned());
                let merged = normalize_tags(&combined);
                if merged == current.tags {
                    return item(
                        current.id,
                        current.name.clone(),
                        BulkOutcome::Skipped(BulkSkipReason::TagAlreadyPresent),
                        Vec::new(),
                    );
                }
                let mut edit = current.clone();
                edit.tags = merged;
                match self.update_checked(edit, target.expected_revision) {
                    Ok(saved) => updated(&saved),
                    Err(error) => error_result(&current, error),
                }
            })
            .collect()
    }

    /// Remove normalized tags from each target. A record that contains none of
    /// the requested tags is skipped; remaining tags are normalized and
    /// deduplicated.
    pub fn bulk_remove_tags(&self, targets: &[BulkTarget], tags: &[String]) -> Vec<BulkItemResult> {
        let normalized = normalize_tags(tags);
        targets
            .iter()
            .map(|target| {
                if normalized.is_empty() {
                    return item(
                        target.id,
                        target.name.clone(),
                        BulkOutcome::Error("at least one non-empty tag is required".into()),
                        Vec::new(),
                    );
                }
                let current = match self.load_bulk_target(target) {
                    Ok(current) => current,
                    Err(result) => return result,
                };
                let wanted = |tag: &str| normalized.iter().any(|value| value == tag.trim());
                if !current.tags.iter().any(|tag| wanted(tag)) {
                    return item(
                        current.id,
                        current.name.clone(),
                        BulkOutcome::Skipped(BulkSkipReason::TagNotPresent),
                        Vec::new(),
                    );
                }
                let remaining = current
                    .tags
                    .iter()
                    .filter(|tag| !wanted(tag))
                    .cloned()
                    .collect::<Vec<_>>();
                let merged = normalize_tags(&remaining);
                if merged == current.tags {
                    return item(
                        current.id,
                        current.name.clone(),
                        BulkOutcome::Skipped(BulkSkipReason::TagNotPresent),
                        Vec::new(),
                    );
                }
                let mut edit = current.clone();
                edit.tags = merged;
                match self.update_checked(edit, target.expected_revision) {
                    Ok(saved) => updated(&saved),
                    Err(error) => error_result(&current, error),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::record_checksum, storage::Database};

    fn created(service: &AliasService<'_>, name: &str, shells: Vec<ShellKind>) -> AliasRecord {
        let mut alias = AliasRecord {
            name: name.into(),
            executable: "tool".into(),
            fixed_args: vec!["--flag".into(), "value with space".into()],
            description: "kept".into(),
            shells,
            ..Default::default()
        };
        alias.tags = vec!["base".into()];
        service.create(alias).unwrap()
    }

    fn targets(records: &[AliasRecord]) -> Vec<BulkTarget> {
        records.iter().map(BulkTarget::from_record).collect()
    }

    #[test]
    fn normalize_tags_trims_drops_blanks_and_dedupes_in_order() {
        let tags = vec![
            " work ".to_string(),
            String::new(),
            "   ".to_string(),
            "ops".to_string(),
            "work".to_string(),
            " ops ".to_string(),
            "Work".to_string(),
        ];
        assert_eq!(normalize_tags(&tags), vec!["work", "ops", "Work"]);
        assert!(normalize_tags(&[" ".into(), "".into()]).is_empty());
    }

    #[test]
    fn bulk_enable_disable_updates_skips_and_reports_each_item() {
        let database = Database::open_in_memory().unwrap();
        let service = AliasService::new(&database);
        let a = created(&service, "a", vec![ShellKind::Bash]);
        let b = created(&service, "b", vec![ShellKind::Zsh]);
        let c = created(&service, "c", vec![ShellKind::Bash, ShellKind::PowerShell7]);
        let initial = targets(&[a.clone(), b.clone(), c.clone()]);

        let disabled = service.bulk_set_enabled(&initial, false);
        assert_eq!(disabled.len(), 3);
        for (result, original) in disabled.iter().zip([&a, &b, &c]) {
            assert_eq!(result.id, original.id);
            assert_eq!(result.name, original.name);
            assert_eq!(result.outcome, BulkOutcome::Updated);
            assert_eq!(result.shells, original.shells);
            assert!(result.is_updated());
            let stored = service.get(original.id).unwrap().unwrap();
            assert!(!stored.enabled);
            assert_eq!(stored.revision, original.revision + 1);
            assert_eq!(stored.record_checksum, record_checksum(&stored).unwrap());
        }

        let after_disable = disabled
            .iter()
            .map(|result| {
                let stored = service.get(result.id).unwrap().unwrap();
                BulkTarget::from_record(&stored)
            })
            .collect::<Vec<_>>();
        let skipped = service.bulk_set_enabled(&after_disable, false);
        assert!(skipped
            .iter()
            .all(|result| result.outcome == BulkOutcome::Skipped(BulkSkipReason::AlreadyDisabled)));
        assert_eq!(
            service.get(a.id).unwrap().unwrap().revision,
            a.revision + 1,
            "a skipped item must not bump the revision"
        );

        // Enable one, conflict on a stale revision, and miss a deleted row in
        // one batch; successes commit independently and order is preserved.
        let missing = BulkTarget::new(Uuid::new_v4(), 1, "missing");
        let stale = BulkTarget::new(b.id, b.revision, "b");
        let mixed =
            service.bulk_set_enabled(&[after_disable[0].clone(), stale, missing.clone()], true);
        assert_eq!(mixed[0].id, a.id);
        assert_eq!(mixed[0].outcome, BulkOutcome::Updated);
        assert!(
            matches!(mixed[1].outcome, BulkOutcome::Conflict(ref m) if m.contains("changed since revision"))
        );
        assert_eq!(mixed[2].id, missing.id);
        assert_eq!(mixed[2].outcome, BulkOutcome::NotFound);
        assert_eq!(mixed[2].name, "missing");
        assert!(service.get(a.id).unwrap().unwrap().enabled);
        assert!(!service.get(b.id).unwrap().unwrap().enabled);
        assert_eq!(service.get(b.id).unwrap().unwrap().revision, b.revision + 1);

        let enabled_skip = service.bulk_set_enabled(
            &[BulkTarget::from_record(
                &service.get(a.id).unwrap().unwrap(),
            )],
            true,
        );
        assert_eq!(
            enabled_skip[0].outcome,
            BulkOutcome::Skipped(BulkSkipReason::AlreadyEnabled)
        );
    }

    #[test]
    fn bulk_delete_retires_each_shell_and_never_writes_tombstones_for_conflicts() {
        let database = Database::open_in_memory().unwrap();
        let service = AliasService::new(&database);
        let ok = created(&service, "ok", vec![ShellKind::Bash, ShellKind::Zsh]);
        let stale = created(
            &service,
            "stale",
            vec![ShellKind::PowerShell5, ShellKind::PowerShell7],
        );
        let missing = BulkTarget::new(Uuid::new_v4(), 3, "ghost");

        let mut external = stale.clone();
        external.description = "changed externally".into();
        let external = service.update_checked(external, stale.revision).unwrap();

        let results = service.bulk_delete(&[
            BulkTarget::from_record(&ok),
            BulkTarget::from_record(&stale),
            missing.clone(),
        ]);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].outcome, BulkOutcome::Updated);
        assert_eq!(results[0].shells, vec![ShellKind::Bash, ShellKind::Zsh]);
        assert!(matches!(results[1].outcome, BulkOutcome::Conflict(_)));
        assert_eq!(results[1].name, "stale");
        assert_eq!(results[2].outcome, BulkOutcome::NotFound);
        assert_eq!(results[2].name, "ghost");

        assert!(service.get(ok.id).unwrap().is_none());
        let stored = service.get(stale.id).unwrap().unwrap();
        assert_eq!(stored.description, "changed externally");
        assert_eq!(stored.revision, external.revision);
        for shell in [ShellKind::Bash, ShellKind::Zsh] {
            let names = database.managed_name_set(&shell).unwrap();
            assert!(names.current.is_empty());
            assert_eq!(names.retired, vec!["ok".to_string()]);
        }
        for shell in [ShellKind::PowerShell5, ShellKind::PowerShell7] {
            let names = database.managed_name_set(&shell).unwrap();
            assert_eq!(names.current, vec!["stale".to_string()]);
            assert!(names.retired.is_empty(), "conflict wrote a tombstone");
        }
        assert_eq!(database.max_retired_revision().unwrap(), ok.revision + 1);

        // Repeating the same target reports NotFound now that the row is gone.
        let repeat = service.bulk_delete(&[BulkTarget::from_record(&ok)]);
        assert_eq!(repeat[0].outcome, BulkOutcome::NotFound);
    }

    #[test]
    fn bulk_delete_handles_all_four_supported_shells() {
        let database = Database::open_in_memory().unwrap();
        let service = AliasService::new(&database);
        let shells = vec![
            ShellKind::Bash,
            ShellKind::Zsh,
            ShellKind::PowerShell5,
            ShellKind::PowerShell7,
        ];
        let record = created(&service, "everywhere", shells.clone());
        let results = service.bulk_delete(&targets(std::slice::from_ref(&record)));
        assert_eq!(results[0].outcome, BulkOutcome::Updated);
        assert_eq!(results[0].shells, shells);
        for shell in shells {
            let names = database.managed_name_set(&shell).unwrap();
            assert_eq!(names.retired, vec!["everywhere".to_string()]);
            assert!(!names.current.contains(&"everywhere".to_string()));
        }
    }

    #[test]
    fn bulk_tag_add_and_remove_normalize_dedupe_and_skip() {
        let database = Database::open_in_memory().unwrap();
        let service = AliasService::new(&database);
        let first = created(&service, "first", vec![ShellKind::Bash]);
        let second = created(&service, "second", vec![ShellKind::Zsh]);

        let added = service.bulk_add_tags(
            &targets(&[first.clone(), second.clone()]),
            &[
                " work ".into(),
                "work".into(),
                String::new(),
                "ops".into(),
                "  ".into(),
            ],
        );
        assert_eq!(added.len(), 2);
        assert_eq!(added[0].outcome, BulkOutcome::Updated);
        assert_eq!(added[0].shells, vec![ShellKind::Bash]);
        let stored = service.get(first.id).unwrap().unwrap();
        assert_eq!(stored.tags, vec!["base", "work", "ops"]);
        assert_eq!(stored.revision, first.revision + 1);
        assert_eq!(stored.description, "kept");
        assert_eq!(stored.fixed_args, first.fixed_args);
        assert_eq!(stored.record_checksum, record_checksum(&stored).unwrap());

        // Adding only existing tags (even with whitespace) is a no-op.
        let skipped = service.bulk_add_tags(
            &[BulkTarget::from_record(
                &service.get(second.id).unwrap().unwrap(),
            )],
            &[" ops ".into(), "work".into()],
        );
        assert_eq!(
            skipped[0].outcome,
            BulkOutcome::Skipped(BulkSkipReason::TagAlreadyPresent)
        );
        assert_eq!(
            service.get(second.id).unwrap().unwrap().revision,
            second.revision + 1
        );

        // Remove trims input, drops blanks and leaves unrelated tags in order.
        let removed = service.bulk_remove_tags(
            &[BulkTarget::from_record(&stored)],
            &[" work ".into(), String::new()],
        );
        assert_eq!(removed[0].outcome, BulkOutcome::Updated);
        let stored = service.get(first.id).unwrap().unwrap();
        assert_eq!(stored.tags, vec!["base", "ops"]);

        // Removing a tag that is not present skips without writing.
        let absent = service.bulk_remove_tags(
            &[BulkTarget::from_record(
                &service.get(second.id).unwrap().unwrap(),
            )],
            &["missing".into()],
        );
        assert_eq!(
            absent[0].outcome,
            BulkOutcome::Skipped(BulkSkipReason::TagNotPresent)
        );
        assert_eq!(
            service.get(second.id).unwrap().unwrap().revision,
            second.revision + 1
        );
    }

    #[test]
    fn bulk_tags_reject_empty_input_and_report_stale_conflicts_without_overwrite() {
        let database = Database::open_in_memory().unwrap();
        let service = AliasService::new(&database);
        let record = created(&service, "tags", vec![ShellKind::Bash]);

        let empty = service.bulk_add_tags(
            &targets(std::slice::from_ref(&record)),
            &[" ".into(), String::new()],
        );
        assert!(matches!(empty[0].outcome, BulkOutcome::Error(ref m) if m.contains("tag")));
        assert_eq!(
            service.get(record.id).unwrap().unwrap().revision,
            record.revision
        );
        let empty_remove =
            service.bulk_remove_tags(&targets(std::slice::from_ref(&record)), &[String::new()]);
        assert!(matches!(empty_remove[0].outcome, BulkOutcome::Error(_)));

        // Another writer changes the record after the caller's snapshot.
        let mut external = record.clone();
        external.tags = vec!["external".into()];
        external.description = "external edit".into();
        let external = service.update_checked(external, record.revision).unwrap();

        let stale = targets(std::slice::from_ref(&record));
        let conflict_add = service.bulk_add_tags(&stale, &["new".into()]);
        assert!(matches!(conflict_add[0].outcome, BulkOutcome::Conflict(_)));
        let conflict_remove = service.bulk_remove_tags(&stale, &["external".into()]);
        assert!(matches!(
            conflict_remove[0].outcome,
            BulkOutcome::Conflict(_)
        ));
        let stored = service.get(record.id).unwrap().unwrap();
        assert_eq!(stored.tags, vec!["external"]);
        assert_eq!(stored.description, "external edit");
        assert_eq!(stored.revision, external.revision);
    }

    #[test]
    fn partial_bulk_writes_persist_across_reopen_while_conflicts_do_not_roll_back() {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-bulk-reopen-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("aliases.db");
        let first_id;
        let second_id;
        let first_target;
        let second_target;
        {
            let database = Database::open(&path).unwrap();
            let service = AliasService::new(&database);
            let first = created(&service, "first", vec![ShellKind::Bash]);
            let second = created(&service, "second", vec![ShellKind::Zsh]);
            first_id = first.id;
            second_id = second.id;
            let mut external = second.clone();
            external.description = "external".into();
            service.update_checked(external, second.revision).unwrap();
            first_target = BulkTarget::from_record(&first);
            second_target = BulkTarget::from_record(&second);
            let results = service.bulk_remove_tags(
                &[first_target.clone(), second_target.clone()],
                &["base".into()],
            );
            assert_eq!(results[0].outcome, BulkOutcome::Updated);
            assert!(matches!(results[1].outcome, BulkOutcome::Conflict(_)));
        }
        let reopened = Database::open(&path).unwrap();
        let service = AliasService::new(&reopened);
        let first = service.get(first_id).unwrap().unwrap();
        assert!(first.tags.is_empty());
        let second = service.get(second_id).unwrap().unwrap();
        assert_eq!(second.tags, vec!["base"]);
        assert_eq!(second.description, "external");
        drop(reopened);
        let _ = std::fs::remove_dir_all(root);
    }
}
