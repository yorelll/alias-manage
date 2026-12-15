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
        return name_score;
    }
    let fields = match field {
        SearchField::Target | SearchField::All => vec![alias.executable.to_lowercase()],
        SearchField::Description => vec![alias.description.to_lowercase()],
        SearchField::Tags => alias.tags.iter().map(|tag| tag.to_lowercase()).collect(),
        SearchField::Shells => alias
            .shells
            .iter()
            .map(|shell| format!("{shell:?}").to_lowercase())
            .collect(),
        SearchField::TargetType => vec![format!("{:?}", alias.target_type).to_lowercase()],
        SearchField::Name => Vec::new(),
    };
    fields
        .into_iter()
        .map(|value| {
            if value == query {
                TAG_WEIGHT
            } else if value.contains(&query) {
                FIELD_WEIGHT
            } else {
                0
            }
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
}
