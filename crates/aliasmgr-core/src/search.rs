use crate::model::AliasRecord;

pub const EXACT_WEIGHT: i32 = 1000;
pub const PREFIX_WEIGHT: i32 = 800;
pub const SUBSTRING_WEIGHT: i32 = 600;
pub const FUZZY_WEIGHT: i32 = 400;
pub const TAG_WEIGHT: i32 = 350;
pub const FIELD_WEIGHT: i32 = 200;
pub const EDIT_DISTANCE_WEIGHT: i32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchField {
    All,
    Name,
    Target,
    Description,
    Tags,
    Shells,
    TargetType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortField {
    Name,
    UpdatedAt,
    CreatedAt,
    TargetType,
    Enabled,
}

#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub query: String,
    pub fuzzy: bool,
    pub field: SearchField,
    pub limit: usize,
    pub sort: SortField,
    pub descending: bool,
    pub tag_filter: Vec<String>,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            fuzzy: false,
            field: SearchField::All,
            limit: 50,
            sort: SortField::Name,
            descending: false,
            tag_filter: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub alias: AliasRecord,
    pub score: i32,
}

pub fn score(alias: &AliasRecord, query: &str) -> i32 {
    score_field(alias, query, SearchField::All, false)
}

pub fn search(aliases: &[AliasRecord], query: &SearchQuery) -> Vec<SearchResult> {
    let mut results: Vec<_> = aliases
        .iter()
        .filter_map(|alias| {
            let tags_match = query.tag_filter.iter().all(|wanted| {
                alias
                    .tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(wanted))
            });
            if !tags_match {
                return None;
            }
            let score = score_field(alias, &query.query, query.field, query.fuzzy);
            (query.query.is_empty() || score > 0).then(|| SearchResult {
                alias: alias.clone(),
                score,
            })
        })
        .collect();
    let explicit_sort = query.query.is_empty();
    results.sort_by(|left, right| {
        // Without a query the selected sort field is primary. With a query,
        // relevance stays primary and the selected sort orders equal-score
        // matches, so search, tag filters and sorting combine deterministically
        // without changing the CLI/GUI `find` relevance order (their default
        // sort is name ascending, which matches the tie-break).
        let relevance = if explicit_sort {
            std::cmp::Ordering::Equal
        } else {
            right.score.cmp(&left.score)
        };
        let ordering = match query.sort {
            SortField::Name => left.alias.name.cmp(&right.alias.name),
            SortField::UpdatedAt => left.alias.updated_at.cmp(&right.alias.updated_at),
            SortField::CreatedAt => left.alias.created_at.cmp(&right.alias.created_at),
            SortField::TargetType => format!("{:?}", left.alias.target_type)
                .cmp(&format!("{:?}", right.alias.target_type)),
            SortField::Enabled => left.alias.enabled.cmp(&right.alias.enabled),
        };
        let ordering = if query.descending {
            ordering.reverse()
        } else {
            ordering
        };
        relevance
            .then(ordering)
            .then_with(|| left.alias.name.cmp(&right.alias.name))
            .then_with(|| right.alias.updated_at.cmp(&left.alias.updated_at))
    });
    if query.limit > 0 {
        results.truncate(query.limit);
    }
    results
}

fn score_field(alias: &AliasRecord, query: &str, field: SearchField, fuzzy: bool) -> i32 {
    let query = query.to_lowercase();
    if query.is_empty() {
        return 0;
    }
    let name = alias.name.to_lowercase();
    let name_score = if name == query {
        EXACT_WEIGHT
    } else if name.starts_with(&query) {
        PREFIX_WEIGHT
    } else if name.contains(&query) {
        SUBSTRING_WEIGHT
    } else if fuzzy && is_subsequence(&query, &name) {
        FUZZY_WEIGHT
    } else {
        0
    };
    if matches!(field, SearchField::Name) {
        return name_score;
    }
    if matches!(field, SearchField::All) && name_score > 0 {
        // A name match always outranks a non-name field match: name tiers
        // score 1000/800/600/400, above field exact (350) and substring (200).
        return name_score;
    }
    let raw_fields = match field {
        SearchField::Target => vec![alias.executable.to_lowercase()],
        SearchField::Description => vec![alias.description.to_lowercase()],
        SearchField::Tags => alias.tags.iter().map(|tag| tag.to_lowercase()).collect(),
        // `all` searches every documented field: name (above), target,
        // description, tags, shells and target type. Shell and target-type
        // spellings are handled separately below.
        SearchField::All => {
            let mut values = vec![
                alias.executable.to_lowercase(),
                alias.description.to_lowercase(),
            ];
            values.extend(alias.tags.iter().map(|tag| tag.to_lowercase()));
            values
        }
        SearchField::Name | SearchField::Shells | SearchField::TargetType => Vec::new(),
    };
    let mut best = raw_fields
        .iter()
        .map(|value| field_value_score(value, &query, fuzzy))
        .max()
        .unwrap_or(0);
    if matches!(field, SearchField::Shells | SearchField::All) {
        best = best.max(enum_field_score(&shell_search_values(alias), &query, fuzzy));
    }
    if matches!(field, SearchField::TargetType | SearchField::All) {
        best = best.max(enum_field_score(
            &target_type_search_values(alias),
            &query,
            fuzzy,
        ));
    }
    best
}

fn field_value_score(value: &str, query: &str, fuzzy: bool) -> i32 {
    if value == query {
        TAG_WEIGHT
    } else if value.contains(query) {
        FIELD_WEIGHT
    } else if fuzzy && is_subsequence(query, value) {
        EDIT_DISTANCE_WEIGHT
    } else {
        0
    }
}

/// Target-type search text: CLI/user snake_case (`powershell_script`),
/// serde/JSON snake_case (`power_shell_script`) and the legacy Debug lowercase
/// spelling (`powershellscript`), so existing queries and documented names
/// both match.
fn target_type_search_values(alias: &AliasRecord) -> Vec<String> {
    let mut values = Vec::new();
    for value in [
        alias.target_type.as_str().to_string(),
        alias.target_type.serde_name().to_string(),
        format!("{:?}", alias.target_type).to_lowercase(),
    ] {
        if !values.contains(&value) {
            values.push(value);
        }
    }
    values
}

/// Shell search text: CLI/config (`powershell5`, `posix_sh`), serde/JSON
/// (`power_shell5`, `posix_sh`) and legacy Debug lowercase (`powershell5`,
/// `posixsh`) spellings.
fn shell_search_values(alias: &AliasRecord) -> Vec<String> {
    let mut values = Vec::new();
    for shell in &alias.shells {
        for value in [
            shell.as_str().to_string(),
            shell.serde_name().to_string(),
            format!("{shell:?}").to_lowercase(),
        ] {
            if !values.contains(&value) {
                values.push(value);
            }
        }
    }
    values
}

fn normalize_enum_text(value: &str) -> String {
    value
        .chars()
        .filter(|character| *character != '_' && !character.is_whitespace())
        .collect()
}

/// Enum-field scoring keeps the existing exact/substring/fuzzy weights, and
/// additionally compares separator-normalized text so `python script`,
/// `python_script` and `pythonscript` all match (`posix sh` / `posix_sh` /
/// `posixsh` for shells).
fn enum_field_score(values: &[String], query: &str, fuzzy: bool) -> i32 {
    let normalized_query = normalize_enum_text(query);
    values
        .iter()
        .map(|value| {
            let direct = field_value_score(value, query, fuzzy);
            if direct > 0 {
                return direct;
            }
            // A separator-only query normalizes to an empty string; never
            // let `contains("")` match every enum value. Only the direct
            // substring rule above applies to such queries.
            if !normalized_query.is_empty() && normalized_query != query {
                return field_value_score(&normalize_enum_text(value), &normalized_query, fuzzy);
            }
            0
        })
        .max()
        .unwrap_or(0)
}

fn is_subsequence(query: &str, value: &str) -> bool {
    let mut chars = value.chars();
    query
        .chars()
        .all(|wanted| chars.by_ref().any(|current| current == wanted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AliasRecord;

    fn alias(name: &str, executable: &str) -> AliasRecord {
        AliasRecord {
            name: name.into(),
            executable: executable.into(),
            ..Default::default()
        }
    }

    #[test]
    fn scores_exact_prefix_substring_and_fuzzy_name_matches() {
        assert_eq!(score(&alias("cm", "tool"), "cm"), EXACT_WEIGHT);
        assert_eq!(score(&alias("cm-build", "tool"), "cm"), PREFIX_WEIGHT);
        assert_eq!(score(&alias("build-cm", "tool"), "cm"), SUBSTRING_WEIGHT);
        let query = SearchQuery {
            query: "cb".into(),
            fuzzy: true,
            ..Default::default()
        };
        assert_eq!(
            search(&[alias("copy-build", "tool")], &query)[0].score,
            FUZZY_WEIGHT
        );
    }

    #[test]
    fn searches_target_and_applies_stable_limit() {
        let query = SearchQuery {
            query: "python".into(),
            field: SearchField::Target,
            limit: 1,
            ..Default::default()
        };
        let results = search(
            &[alias("zeta", "python3"), alias("alpha", "python3")],
            &query,
        );
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].alias.name, "alpha");
    }

    #[test]
    fn tag_filter_requires_all_requested_tags() {
        let mut both = alias("both", "tool");
        both.tags = vec!["git".into(), "work".into()];
        let mut one = alias("one", "tool");
        one.tags = vec!["git".into()];
        let query = SearchQuery {
            tag_filter: vec!["git".into(), "work".into()],
            ..Default::default()
        };
        let results = search(&[both, one], &query);
        assert_eq!(
            results
                .iter()
                .map(|result| result.alias.name.as_str())
                .collect::<Vec<_>>(),
            vec!["both"]
        );
    }

    #[test]
    fn explicit_sort_fields_and_descending_are_applied_without_query() {
        let mut old = alias("old", "tool");
        let mut new = alias("new", "tool");
        old.enabled = false;
        new.enabled = true;
        new.created_at = old.created_at + chrono::Duration::seconds(10);
        new.updated_at = old.updated_at + chrono::Duration::seconds(10);
        new.target_type = crate::model::TargetType::PythonScript;
        let records = vec![old, new];
        let names = |query: &SearchQuery| {
            search(&records, query)
                .into_iter()
                .map(|result| result.alias.name)
                .collect::<Vec<_>>()
        };

        let by_name = SearchQuery::default();
        assert_eq!(names(&by_name), vec!["new", "old"], "name ascending");

        let by_updated = SearchQuery {
            sort: SortField::UpdatedAt,
            ..Default::default()
        };
        assert_eq!(names(&by_updated), vec!["old", "new"]);

        let by_updated_desc = SearchQuery {
            sort: SortField::UpdatedAt,
            descending: true,
            ..Default::default()
        };
        assert_eq!(names(&by_updated_desc), vec!["new", "old"]);

        let by_created = SearchQuery {
            sort: SortField::CreatedAt,
            descending: true,
            ..Default::default()
        };
        assert_eq!(names(&by_created), vec!["new", "old"]);

        let by_target_type = SearchQuery {
            sort: SortField::TargetType,
            descending: true,
            ..Default::default()
        };
        // Debug spellings: PythonScript > NativeExecutable.
        assert_eq!(names(&by_target_type), vec!["new", "old"]);

        let by_enabled = SearchQuery {
            sort: SortField::Enabled,
            ..Default::default()
        };
        assert_eq!(names(&by_enabled), vec!["old", "new"]);
        let by_enabled_desc = SearchQuery {
            sort: SortField::Enabled,
            descending: true,
            ..Default::default()
        };
        assert_eq!(names(&by_enabled_desc), vec!["new", "old"]);
    }

    #[test]
    fn equal_sort_keys_break_ties_by_name_then_newest_update() {
        let mut b = alias("b", "tool");
        let mut a = alias("a", "tool");
        b.created_at = a.created_at + chrono::Duration::seconds(10);
        b.updated_at = a.updated_at + chrono::Duration::seconds(10);
        // Same created_at makes the name tie-break decide.
        a.created_at = b.created_at;
        let records = vec![b, a];
        for descending in [false, true] {
            let query = SearchQuery {
                sort: SortField::CreatedAt,
                descending,
                ..Default::default()
            };
            let names = search(&records, &query)
                .into_iter()
                .map(|result| result.alias.name)
                .collect::<Vec<_>>();
            assert_eq!(names, vec!["a", "b"], "descending={descending}");
        }
    }

    #[test]
    fn query_relevance_stays_primary_while_selected_sort_orders_equal_scores() {
        let alpha = alias("alpha", "tool");
        let mut zeta = alias("zeta", "tool");
        zeta.updated_at = alpha.updated_at + chrono::Duration::seconds(30);
        let records = vec![alpha, zeta];
        let query = SearchQuery {
            query: "tool".into(),
            field: SearchField::Target,
            sort: SortField::UpdatedAt,
            descending: true,
            ..Default::default()
        };
        let names = search(&records, &query)
            .into_iter()
            .map(|result| result.alias.name)
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["zeta", "alpha"]);

        let ascending = SearchQuery {
            descending: false,
            ..query.clone()
        };
        let names = search(&records, &ascending)
            .into_iter()
            .map(|result| result.alias.name)
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["alpha", "zeta"]);

        // Default name-ascending sort keeps the CLI `find` tie-break order.
        let default_sort = SearchQuery {
            query: "tool".into(),
            field: SearchField::Target,
            ..Default::default()
        };
        let names = search(&records, &default_sort)
            .into_iter()
            .map(|result| result.alias.name)
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["alpha", "zeta"]);
    }

    #[test]
    fn tag_filter_combines_with_sort_and_query_deterministically() {
        let mut older = alias("older", "tool");
        let mut newer = alias("newer", "tool");
        let mut untagged = alias("untagged", "tool");
        older.tags = vec!["git".into(), "work".into()];
        newer.tags = vec!["git".into(), "work".into()];
        untagged.tags = vec!["git".into()];
        newer.updated_at = older.updated_at + chrono::Duration::seconds(20);
        let records = vec![older, newer, untagged];
        let query = SearchQuery {
            tag_filter: vec!["git".into(), "WORK".into()],
            sort: SortField::UpdatedAt,
            descending: true,
            ..Default::default()
        };
        let results = search(&records, &query);
        assert_eq!(
            results
                .iter()
                .map(|result| result.alias.name.as_str())
                .collect::<Vec<_>>(),
            vec!["newer", "older"]
        );
        // Repeating the same query over the same snapshot is stable.
        let again = search(&records, &query);
        assert_eq!(results.len(), again.len());
        for (left, right) in results.iter().zip(&again) {
            assert_eq!(left.alias.name, right.alias.name);
        }
    }

    fn rich_alias(
        name: &str,
        executable: &str,
        description: &str,
        tags: &[&str],
        shells: &[crate::model::ShellKind],
        target_type: crate::model::TargetType,
    ) -> AliasRecord {
        AliasRecord {
            name: name.into(),
            executable: executable.into(),
            description: description.into(),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
            shells: shells.to_vec(),
            target_type,
            ..Default::default()
        }
    }

    fn rich_aliases() -> Vec<AliasRecord> {
        use crate::model::{ShellKind, TargetType};
        vec![
            rich_alias(
                "a1",
                "/bin/echo",
                "alpha desc",
                &["git", "vcs"],
                &[ShellKind::Bash],
                TargetType::NativeExecutable,
            ),
            rich_alias(
                "a2",
                "/bin/echo",
                "beta desc",
                &["git"],
                &[ShellKind::Bash],
                TargetType::NativeExecutable,
            ),
            rich_alias(
                "a3",
                "python3",
                "gamma",
                &["other"],
                &[ShellKind::Zsh],
                TargetType::PythonScript,
            ),
        ]
    }

    fn names_for(
        records: &[AliasRecord],
        query: &str,
        field: SearchField,
        fuzzy: bool,
    ) -> Vec<String> {
        search(
            records,
            &SearchQuery {
                query: query.into(),
                fuzzy,
                field,
                limit: 0,
                ..Default::default()
            },
        )
        .into_iter()
        .map(|result| result.alias.name)
        .collect()
    }

    #[test]
    fn all_field_matches_description_tags_shells_and_target_type() {
        let records = rich_aliases();
        assert_eq!(
            names_for(&records, "alpha", SearchField::All, false),
            vec!["a1"]
        );
        assert_eq!(
            names_for(&records, "git", SearchField::All, false),
            vec!["a1", "a2"]
        );
        assert_eq!(
            names_for(&records, "vcs", SearchField::All, false),
            vec!["a1"]
        );
        assert_eq!(
            names_for(&records, "zsh", SearchField::All, false),
            vec!["a3"]
        );
        assert_eq!(
            names_for(&records, "powershell", SearchField::All, false),
            Vec::<String>::new(),
            "no alias uses PowerShell"
        );
        assert_eq!(
            names_for(&records, "python", SearchField::All, false),
            vec!["a3"]
        );
        assert_eq!(
            names_for(&records, "pythonscript", SearchField::All, false),
            vec!["a3"]
        );

        // Exact scores: field value == query is TAG_WEIGHT; substring is
        // FIELD_WEIGHT (and name tiers stay above both).
        let score_of = |query: &str| {
            search(
                &records,
                &SearchQuery {
                    query: query.into(),
                    limit: 0,
                    ..Default::default()
                },
            )[0]
            .score
        };
        assert_eq!(score_of("git"), TAG_WEIGHT);
        assert_eq!(score_of("alpha"), FIELD_WEIGHT);
        assert_eq!(score_of("zsh"), TAG_WEIGHT);
        assert_eq!(score_of("pythonscript"), TAG_WEIGHT);
        assert_eq!(score_of("a1"), EXACT_WEIGHT);
    }

    #[test]
    fn fuzzy_all_and_field_queries_match_subsequences_and_keep_name_priority() {
        let records = rich_aliases();
        assert_eq!(
            names_for(&records, "alpa", SearchField::All, false),
            Vec::<String>::new()
        );
        assert_eq!(
            names_for(&records, "alpa", SearchField::All, true),
            vec!["a1"]
        );
        assert_eq!(
            names_for(&records, "gt", SearchField::All, true),
            vec!["a1", "a2"],
            "fuzzy subsequence matches the git tag"
        );
        assert_eq!(
            names_for(&records, "alpa", SearchField::Description, true),
            vec!["a1"]
        );
        assert_eq!(
            names_for(&records, "gma", SearchField::Description, true),
            vec!["a3"]
        );
        assert_eq!(
            names_for(&records, "gt", SearchField::Tags, true),
            vec!["a1", "a2"]
        );
        assert_eq!(
            search(
                &records,
                &SearchQuery {
                    query: "alpa".into(),
                    fuzzy: true,
                    limit: 0,
                    ..Default::default()
                },
            )[0]
            .score,
            EDIT_DISTANCE_WEIGHT,
            "field fuzzy matches rank below field substring matches"
        );

        // Name fuzzy (400) outranks an exact field match (350) on the same alias.
        use crate::model::{ShellKind, TargetType};
        let alias = rich_alias(
            "cbuild",
            "tool",
            "cbd",
            &["cbd"],
            &[ShellKind::Bash],
            TargetType::NativeExecutable,
        );
        assert_eq!(
            search(
                &[alias],
                &SearchQuery {
                    query: "cbd".into(),
                    fuzzy: true,
                    limit: 0,
                    ..Default::default()
                },
            )[0]
            .score,
            FUZZY_WEIGHT,
            "name fuzzy match takes priority over description/tag exact matches"
        );
        let named = rich_alias(
            "git-tool",
            "tool",
            "git",
            &["git"],
            &[ShellKind::Bash],
            TargetType::NativeExecutable,
        );
        assert_eq!(
            search(
                &[named],
                &SearchQuery {
                    query: "git".into(),
                    limit: 0,
                    ..Default::default()
                },
            )[0]
            .score,
            PREFIX_WEIGHT,
            "name prefix match outranks tag exact match"
        );
    }

    #[test]
    fn explicit_field_queries_still_filter_to_their_field() {
        let records = rich_aliases();
        for (field, query, expected) in [
            (SearchField::Name, "a2", vec!["a2"]),
            (SearchField::Target, "/bin/echo", vec!["a1", "a2"]),
            (SearchField::Description, "alpha", vec!["a1"]),
            (SearchField::Tags, "git", vec!["a1", "a2"]),
            (SearchField::Shells, "zsh", vec!["a3"]),
            (SearchField::TargetType, "pythonscript", vec!["a3"]),
        ] {
            assert_eq!(
                names_for(&records, query, field, false),
                expected,
                "{field:?} query {query}"
            );
            for other in [
                SearchField::Name,
                SearchField::Target,
                SearchField::Description,
                SearchField::Tags,
                SearchField::Shells,
                SearchField::TargetType,
            ] {
                if other == field {
                    continue;
                }
                assert_eq!(
                    names_for(&records, query, other, false),
                    Vec::<String>::new(),
                    "{query} must not leak into {other:?} when {field:?} was requested"
                );
            }
        }
        assert_eq!(
            names_for(&records, "alpha", SearchField::Name, false),
            Vec::<String>::new()
        );
        assert_eq!(
            names_for(&records, "git", SearchField::Name, false),
            Vec::<String>::new()
        );
        assert_eq!(
            names_for(&records, "alpha", SearchField::Target, false),
            Vec::<String>::new()
        );
    }

    #[test]
    fn target_type_search_accepts_cli_serde_and_legacy_spellings() {
        use crate::model::{ShellKind, TargetType};
        let cases = [
            (
                TargetType::NativeExecutable,
                "native_executable",
                "native_executable",
                "nativeexecutable",
            ),
            (
                TargetType::PythonScript,
                "python_script",
                "python_script",
                "pythonscript",
            ),
            (
                TargetType::PowerShellScript,
                "powershell_script",
                "power_shell_script",
                "powershellscript",
            ),
            (TargetType::Batch, "batch", "batch", "batch"),
            (
                TargetType::ShellScript,
                "shell_script",
                "shell_script",
                "shellscript",
            ),
            (TargetType::JavaJar, "java_jar", "java_jar", "javajar"),
            (TargetType::Cmdlet, "cmdlet", "cmdlet", "cmdlet"),
            (
                TargetType::ChangeDirectory,
                "change_directory",
                "change_directory",
                "changedirectory",
            ),
            (
                TargetType::RawShellCommand,
                "raw_shell_command",
                "raw_shell_command",
                "rawshellcommand",
            ),
        ];
        for (index, (target_type, cli, serde, legacy)) in cases.into_iter().enumerate() {
            let record = rich_alias(
                &format!("t{index}"),
                "tool",
                "",
                &[],
                &[ShellKind::Bash],
                target_type.clone(),
            );
            let spaced = cli.replace('_', " ");
            for (spelling, expected_score) in [
                (cli, TAG_WEIGHT),
                (serde, TAG_WEIGHT),
                (legacy, TAG_WEIGHT),
                (spaced.as_str(), TAG_WEIGHT),
            ] {
                for field in [SearchField::All, SearchField::TargetType] {
                    let results = search(
                        std::slice::from_ref(&record),
                        &SearchQuery {
                            query: spelling.into(),
                            field,
                            limit: 0,
                            ..Default::default()
                        },
                    );
                    assert_eq!(results.len(), 1, "{target_type:?} {field:?} {spelling}");
                    assert_eq!(results[0].alias.name, record.name);
                    assert_eq!(
                        results[0].score, expected_score,
                        "{target_type:?} {field:?} {spelling}"
                    );
                }
                assert_eq!(
                    names_for(
                        std::slice::from_ref(&record),
                        spelling,
                        SearchField::Description,
                        false
                    ),
                    Vec::<String>::new(),
                    "{target_type:?} must not leak into description search"
                );
            }
        }

        let py = rich_alias(
            "py",
            "tool",
            "",
            &[],
            &[ShellKind::Bash],
            TargetType::PythonScript,
        );
        let sub = search(
            std::slice::from_ref(&py),
            &SearchQuery {
                query: "python".into(),
                limit: 0,
                ..Default::default()
            },
        );
        assert_eq!(sub.len(), 1);
        assert_eq!(
            sub[0].score, FIELD_WEIGHT,
            "python substring still matches python_script"
        );
        assert_eq!(
            names_for(&[py], "python_script", SearchField::All, false),
            vec!["py"]
        );
    }

    #[test]
    fn shell_search_accepts_cli_serde_and_legacy_spellings_with_unchanged_weights() {
        use crate::model::{ShellKind, TargetType};
        let record = rich_alias(
            "sh",
            "tool",
            "",
            &[],
            &[
                ShellKind::Bash,
                ShellKind::PowerShell5,
                ShellKind::PowerShell7,
                ShellKind::PosixSh,
                ShellKind::Fish,
            ],
            TargetType::Cmdlet,
        );
        for (spelling, expected_score) in [
            ("powershell5", TAG_WEIGHT),
            ("power_shell5", TAG_WEIGHT),
            ("powershell 5", TAG_WEIGHT),
            ("powershell7", TAG_WEIGHT),
            ("power_shell7", TAG_WEIGHT),
            ("posix_sh", TAG_WEIGHT),
            ("posixsh", TAG_WEIGHT),
            ("posix sh", TAG_WEIGHT),
            ("bash", TAG_WEIGHT),
            ("powershell", FIELD_WEIGHT),
            ("power_shell", FIELD_WEIGHT),
            ("posix", FIELD_WEIGHT),
        ] {
            for field in [SearchField::All, SearchField::Shells] {
                let results = search(
                    std::slice::from_ref(&record),
                    &SearchQuery {
                        query: spelling.into(),
                        field,
                        limit: 0,
                        ..Default::default()
                    },
                );
                assert_eq!(results.len(), 1, "{field:?} {spelling}");
                assert_eq!(results[0].score, expected_score, "{field:?} {spelling}");
            }
        }
        assert_eq!(
            names_for(
                std::slice::from_ref(&record),
                "pwsh",
                SearchField::All,
                false
            ),
            Vec::<String>::new()
        );
        let fuzzy = search(
            std::slice::from_ref(&record),
            &SearchQuery {
                query: "pwsh".into(),
                fuzzy: true,
                limit: 0,
                ..Default::default()
            },
        );
        assert_eq!(fuzzy.len(), 1);
        assert_eq!(fuzzy[0].score, EDIT_DISTANCE_WEIGHT);
        assert_eq!(
            names_for(
                std::slice::from_ref(&record),
                "posix_sh",
                SearchField::Description,
                false
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn delimiter_only_queries_do_not_match_every_enum_value() {
        use crate::model::{ShellKind, TargetType};
        let records = vec![
            rich_alias(
                "native",
                "tool",
                "",
                &[],
                &[ShellKind::Bash],
                TargetType::NativeExecutable,
            ),
            rich_alias(
                "batch",
                "tool",
                "",
                &[],
                &[ShellKind::Fish],
                TargetType::Batch,
            ),
            rich_alias(
                "cmdlet",
                "tool",
                "",
                &[],
                &[ShellKind::Zsh],
                TargetType::Cmdlet,
            ),
            rich_alias(
                "ps",
                "tool",
                "",
                &[],
                &[ShellKind::PowerShell5],
                TargetType::Batch,
            ),
            rich_alias(
                "posix",
                "tool",
                "",
                &[],
                &[ShellKind::PosixSh],
                TargetType::Batch,
            ),
        ];

        for query in [" ", "___", "	", " _ "] {
            for field in [
                SearchField::All,
                SearchField::TargetType,
                SearchField::Shells,
            ] {
                for fuzzy in [false, true] {
                    assert_eq!(
                        names_for(&records, query, field, fuzzy),
                        Vec::<String>::new(),
                        "separator-only query {query:?} matched {field:?} (fuzzy={fuzzy})"
                    );
                }
            }
        }

        // "_" only matches direct substrings that actually contain "_":
        // native_executable, the serde shell spellings power_shell5/posix_sh.
        assert_eq!(
            names_for(&records, "_", SearchField::TargetType, false),
            vec!["native"]
        );
        assert_eq!(
            names_for(&records, "_", SearchField::Shells, false),
            vec!["posix", "ps"]
        );
        assert_eq!(
            names_for(&records, "_", SearchField::All, false),
            vec!["native", "posix", "ps"]
        );

        // Normalized multi-word enum queries still work.
        let python = rich_alias(
            "py",
            "tool",
            "",
            &[],
            &[ShellKind::Bash],
            TargetType::PythonScript,
        );
        assert_eq!(
            names_for(&[python], "python script", SearchField::All, false),
            vec!["py"]
        );
    }
}
