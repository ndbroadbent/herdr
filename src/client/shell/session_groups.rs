//! Session groups: a `group` pane token that lists sessions under a heading in the agents panel's
//! grouped mode, in one list. The server stores it like any other token and only this client draws
//! the headings, so with no group set anywhere the panel looks and behaves as it always has.

use std::collections::HashMap;

use crate::api::schema::{Method, PaneReportMetadataParams};
use crate::metadata_tokens::GROUP_TOKEN;
use crate::protocol::ClientShellAgent;

const GROUP_SOURCE: &str = "herdr:group";
/// The heading over sessions with no group, once at least one session has one.
pub(super) const UNGROUPED_HEADING: &str = "other";

/// An entry in the agents panel: a group heading, or one of the panel's rows.
pub(super) enum AgentListEntry<T> {
    Heading(String),
    Row(T),
}

impl<T> AgentListEntry<T> {
    pub(super) fn row(&self) -> Option<&T> {
        match self {
            Self::Heading(_) => None,
            Self::Row(row) => Some(row),
        }
    }
}

pub(super) fn group_of(agent: &ClientShellAgent) -> Option<&str> {
    agent
        .tokens
        .iter()
        .find(|(key, _)| key == GROUP_TOKEN)
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

/// Groups in alphabetical order, ignoring case, and sessions with no group last.
pub(super) fn group_sort_key(group: Option<&str>) -> (bool, String) {
    (
        group.is_none(),
        group.map(str::to_lowercase).unwrap_or_default(),
    )
}

/// Moves each row under its group, keeping the rows' order within a group (the sort is stable).
/// Does nothing when no row has a group.
pub(super) fn sort_by_group<T>(rows: &mut [T], group: impl Fn(&T) -> Option<&str>) {
    if rows.iter().any(|row| group(row).is_some()) {
        rows.sort_by_cached_key(|row| group_sort_key(group(row)));
    }
}

/// The rows under a heading for each group, groups alphabetically and sessions with no group last
/// under "other". With no group set on any row, the rows come back as they were, with no headings.
pub(super) fn with_group_headings<T>(
    mut rows: Vec<T>,
    group: impl Fn(&T) -> Option<&str>,
) -> Vec<AgentListEntry<T>> {
    if !rows.iter().any(|row| group(row).is_some()) {
        return rows.into_iter().map(AgentListEntry::Row).collect();
    }
    sort_by_group(&mut rows, &group);
    let mut entries = Vec::with_capacity(rows.len() + 8);
    let mut current: Option<Option<String>> = None;
    for row in rows {
        let key = group(&row).map(str::to_lowercase);
        if current.as_ref() != Some(&key) {
            entries.push(AgentListEntry::Heading(
                group(&row).unwrap_or(UNGROUPED_HEADING).to_owned(),
            ));
            current = Some(key);
        }
        entries.push(AgentListEntry::Row(row));
    }
    entries
}

/// The request that puts the session in `pane_id` in a group, or takes it out of its group when
/// `input` is blank. A name matching an existing group but for case joins that group as spelled.
pub(super) fn set_group_method<'a>(
    pane_id: &str,
    input: &str,
    agents: impl IntoIterator<Item = &'a ClientShellAgent>,
) -> Method {
    let input = input.trim();
    let group = (!input.is_empty()).then(|| {
        agents
            .into_iter()
            .filter_map(group_of)
            .find(|existing| existing.to_lowercase() == input.to_lowercase())
            .unwrap_or(input)
            .to_owned()
    });
    Method::PaneReportMetadata(PaneReportMetadataParams {
        pane_id: pane_id.to_owned(),
        source: GROUP_SOURCE.to_string(),
        agent: None,
        applies_to_source: None,
        title: None,
        display_agent: None,
        state_labels: HashMap::new(),
        tokens: HashMap::from([(GROUP_TOKEN.to_string(), group)]),
        clear_title: false,
        clear_display_agent: false,
        clear_state_labels: false,
        seq: None,
        ttl_ms: None,
    })
}
