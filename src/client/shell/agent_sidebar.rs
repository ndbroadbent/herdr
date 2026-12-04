use std::collections::HashMap;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Paragraph, Widget},
};

use super::session_groups::AgentListEntry;
use super::*;

pub(super) struct AgentRow {
    pub(super) pane_id: String,
    /// Set when this entry stands for a tab with no agent rather than for an agent.
    pub(super) tab_id: Option<String>,
    pub(super) status: crate::api::schema::AgentStatus,
    pub(super) inactive: bool,
    pub(super) muted: bool,
    /// The session's group, which the grouped panel lists it under.
    pub(super) group: Option<String>,
    pub(super) focused: bool,
    pub(super) rows: Vec<Vec<crate::ui::ResolvedToken>>,
    /// Finished within the last minute, so its dot can stand out from older done agents.
    pub(super) recent_done: bool,
    /// When this entry next looks different as it ages (its `changed` label or its recent dot).
    pub(super) repaint_at_unix_ms: Option<u64>,
}

pub(super) fn ordered_agent_pane_ids(
    snapshot: &ClientShellSnapshot,
    sort: crate::config::AgentPanelSortConfig,
) -> Vec<String> {
    if snapshot.agent_view_label.is_some() {
        return snapshot
            .agent_order
            .iter()
            .filter(|pane_id| {
                snapshot
                    .agents
                    .iter()
                    .any(|agent| agent.pane_id == pane_id.as_str())
            })
            .cloned()
            .collect();
    }
    let mut agents = snapshot.agents.iter().collect::<Vec<_>>();
    if sort == crate::config::AgentPanelSortConfig::Priority {
        agents.sort_by_key(|agent| {
            (
                std::cmp::Reverse(status_priority(agent.agent_status)),
                super::attention::is_marked_inactive(agent),
                std::cmp::Reverse(agent.state_change_seq),
            )
        });
    } else {
        super::session_groups::sort_by_group(&mut agents, |agent| {
            super::session_groups::group_of(agent)
        });
    }
    agents
        .into_iter()
        .map(|agent| agent.pane_id.clone())
        .collect()
}

pub(super) fn render_agent_panel(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
) {
    if !render_agent_panel_header(
        buffer,
        area,
        snapshot.agent_view_label.as_deref(),
        config,
        hits,
    ) {
        return;
    }

    let rows = agent_and_tab_rows(snapshot, config);
    render_agent_list(
        buffer,
        area,
        &rows,
        snapshot
            .agent_view_label
            .as_ref()
            .map(|_| " no matching agents"),
        config,
        agent_scroll,
        hits,
        |entry| entry.row().map_or(1, |row| row.rows.len()),
        |buffer, rect, entry, hits| {
            let row = match entry {
                AgentListEntry::Heading(label) => {
                    render_group_heading(buffer, rect, label, config);
                    return;
                }
                AgentListEntry::Row(row) => row,
            };
            match &row.tab_id {
                Some(tab_id) => hits.agent_tabs.push((rect, tab_id.clone())),
                None => hits.agents.push((rect, row.pane_id.clone())),
            }
            render_agent_row(buffer, rect, row, config, hits);
        },
    );
}

pub(super) fn render_agent_panel_header(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    config: &ClientShellConfig,
    hits: &mut ShellHitMap,
) -> bool {
    if area.height == 0 {
        return false;
    }
    put_text(
        buffer,
        area.x,
        area.y,
        area.width,
        &"─".repeat(area.width as usize),
        Style::default().fg(config.palette.surface_dim),
    );
    if area.height < 2 {
        return false;
    }
    put_text(
        buffer,
        area.x,
        area.y + 1,
        area.width,
        " agents",
        Style::default()
            .fg(config.palette.overlay0)
            .add_modifier(Modifier::BOLD),
    );
    let sort_label = agent_view_label.unwrap_or(match config.agent_panel_sort {
        crate::config::AgentPanelSortConfig::Spaces => "grouped",
        crate::config::AgentPanelSortConfig::Priority => "priority",
    });
    let sort_width = display_width(sort_label).min(area.width as usize) as u16;
    let sort_rect = Rect::new(
        area.right().saturating_sub(sort_width),
        area.y + 1,
        sort_width,
        1,
    );
    hits.agent_sort_toggle = if config.mouse_capture && agent_view_label.is_none() {
        sort_rect
    } else {
        Rect::default()
    };
    put_text(
        buffer,
        sort_rect.x,
        sort_rect.y,
        sort_rect.width,
        sort_label,
        Style::default()
            .fg(if agent_view_label.is_some() {
                config.palette.accent
            } else {
                config.palette.overlay0
            })
            .add_modifier(Modifier::BOLD),
    );
    true
}

pub(super) fn render_agent_list<T>(
    buffer: &mut Buffer,
    area: Rect,
    rows: &[T],
    empty_message: Option<&str>,
    config: &ClientShellConfig,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
    row_lines: impl Fn(&T) -> usize,
    mut render_row: impl FnMut(&mut Buffer, Rect, &T, &mut ShellHitMap),
) {
    let body = Rect::new(
        area.x,
        area.y.saturating_add(3),
        area.width,
        area.height.saturating_sub(3),
    );
    hits.agent_body = body;
    if body.is_empty() || rows.is_empty() {
        *agent_scroll = 0;
        if let Some(message) = empty_message.filter(|_| !body.is_empty()) {
            put_text(
                buffer,
                body.x,
                body.y,
                body.width,
                message,
                Style::default()
                    .fg(config.palette.overlay0)
                    .add_modifier(Modifier::DIM),
            );
        }
        return;
    }

    let row_heights = rows
        .iter()
        .map(|row| row_lines(row).max(1).min(u16::MAX as usize) as u16)
        .collect::<Vec<_>>();
    let gaps = rows
        .iter()
        .enumerate()
        .map(|(index, _)| {
            if index + 1 < rows.len() {
                config.agents.row_gap
            } else {
                0
            }
        })
        .collect::<Vec<_>>();
    let metrics =
        super::scroll::list_scroll_metrics(&row_heights, &gaps, body.height, *agent_scroll);
    hits.agent_max_scroll = metrics.max_offset_from_bottom;
    hits.agent_scroll_metrics = Some(metrics);
    *agent_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);
    let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
    let content_width = body.width.saturating_sub(u16::from(show_scrollbar));
    let mut y = body.y;
    for (index, row) in rows.iter().enumerate().skip(*agent_scroll) {
        let height = row_heights[index].min(body.height);
        if y.saturating_add(height) > body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, content_width, height);
        render_row(buffer, rect, row, hits);
        y = y
            .saturating_add(height)
            .saturating_add(if index + 1 < rows.len() {
                config.agents.row_gap
            } else {
                0
            });
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.agent_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, &config.palette);
    }
}

pub(super) fn agent_rows(
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
    machine: Option<&str>,
) -> Vec<AgentRow> {
    ordered_agent_pane_ids(snapshot, config.agent_panel_sort)
        .into_iter()
        .filter_map(|pane_id| agent_row(snapshot, &pane_id, config, machine))
        .collect()
}

pub(super) fn agent_row(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    config: &ClientShellConfig,
    machine: Option<&str>,
) -> Option<AgentRow> {
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane_id)?;
    let workspace = snapshot
        .workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == agent.workspace_id)?;
    let tab = snapshot.tabs.iter().find(|tab| tab.tab_id == agent.tab_id);
    let pane = snapshot
        .panes
        .iter()
        .find(|pane| pane.pane_id == agent.pane_id);
    let tab_count = snapshot
        .tabs
        .iter()
        .filter(|candidate| candidate.workspace_id == agent.workspace_id)
        .count();
    let tab_label = tab
        .filter(|tab| tab_count > 1 || tab.custom_label)
        .map(|tab| tab.label.as_str());
    let agent_label = agent
        .display_agent
        .as_deref()
        .or(agent.name.as_deref())
        .or(agent.agent.as_deref())
        .or(agent.title.as_deref());
    let labels = agent
        .state_labels
        .iter()
        .cloned()
        .collect::<HashMap<_, _>>();
    let tokens = agent.tokens.iter().cloned().collect::<HashMap<_, _>>();
    let state_text = labels
        .get(status_text(agent.agent_status))
        .map(String::as_str)
        .unwrap_or_else(|| sidebar_status_text(agent.agent_status));
    // Say so, so a muted session isn't mistaken for one that is simply quiet.
    let muted_state_text;
    let state_text = if super::attention::is_muted(agent) {
        muted_state_text = format!("{state_text} · muted");
        muted_state_text.as_str()
    } else {
        state_text
    };
    let canonical_agent = agent
        .agent
        .as_deref()
        .and_then(crate::detect::parse_agent_label);
    let age = agent_age(agent, config);
    let rows = crate::ui::sidebar_agent_rows(
        &config.agents,
        crate::ui::AgentTokenContext {
            machine,
            workspace: &workspace.label,
            tab: tab_label,
            pane: agent
                .title
                .as_deref()
                .or_else(|| pane.and_then(|pane| pane.label.as_deref())),
            agent_label,
            terminal_title: agent.terminal_title.as_deref(),
            terminal_title_stripped: agent.terminal_title_stripped.as_deref(),
            canonical_agent,
            tokens: &tokens,
            changed: age.label.as_deref(),
        },
        state_text,
    );
    Some(AgentRow {
        pane_id: agent.pane_id.clone(),
        tab_id: None,
        status: agent.agent_status,
        inactive: super::attention::is_marked_inactive(agent),
        muted: super::attention::is_muted(agent),
        group: super::session_groups::group_of(agent).map(str::to_owned),
        focused: agent.focused,
        rows,
        recent_done: age.recent_done,
        repaint_at_unix_ms: age.repaint_at_unix_ms,
    })
}

#[derive(Default)]
struct AgentAge {
    label: Option<String>,
    recent_done: bool,
    repaint_at_unix_ms: Option<u64>,
}

/// Only worked out when the sidebar shows it, so nothing repaints for an age nobody can see.
fn agent_age(agent: &crate::protocol::ClientShellAgent, config: &ClientShellConfig) -> AgentAge {
    use super::agent_age::{label, now_unix_ms, until_next_label, RECENT_MS};
    let Some(changed_at) = agent.state_changed_at_unix_ms else {
        return AgentAge::default();
    };
    // An unknown state has no meaningful change time. A session marked inactive keeps its age,
    // which shows how long it has been left alone.
    let unknown = agent.agent_status == crate::api::schema::AgentStatus::Unknown;
    let shows_label = config.agents.shows_changed() && !unknown;
    let tracks_recent = config.agents.recent_done_color.is_some()
        && agent.agent_status == crate::api::schema::AgentStatus::Done;
    if !shows_label && !tracks_recent {
        return AgentAge::default();
    }
    let now = now_unix_ms();
    let age = now.saturating_sub(changed_at);
    let recent_done = tracks_recent && age < RECENT_MS;
    let repaint_after = [
        shows_label.then(|| until_next_label(age)),
        recent_done.then(|| RECENT_MS - age),
    ]
    .into_iter()
    .flatten()
    .min();
    AgentAge {
        label: shows_label.then(|| label(age)),
        recent_done,
        repaint_at_unix_ms: repaint_after.map(|after| now + after),
    }
}

/// The agents, plus the tabs with no agent when the sidebar is set to list them. Grouped, every
/// entry takes its tab's place in the tab bar order, under a heading for its session group once
/// any session has one; by priority, the tabs follow the agents.
fn agent_and_tab_rows(
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
) -> Vec<AgentListEntry<AgentRow>> {
    let rows = agent_and_tab_rows_in_order(snapshot, config);
    if config.agent_panel_sort == crate::config::AgentPanelSortConfig::Spaces
        && snapshot.agent_view_label.is_none()
    {
        super::session_groups::with_group_headings(rows, |row| row.group.as_deref())
    } else {
        rows.into_iter().map(AgentListEntry::Row).collect()
    }
}

fn agent_and_tab_rows_in_order(
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
) -> Vec<AgentRow> {
    let mut rows = agent_rows(snapshot, config, None);
    let tabs = tab_rows_without_agents(snapshot, config);
    if tabs.is_empty() {
        return rows;
    }
    rows.extend(tabs);
    if config.agent_panel_sort == crate::config::AgentPanelSortConfig::Spaces {
        let tab_positions = snapshot
            .tabs
            .iter()
            .enumerate()
            .map(|(position, tab)| (tab.tab_id.as_str(), position))
            .collect::<HashMap<_, _>>();
        let agent_tabs = snapshot
            .agents
            .iter()
            .map(|agent| (agent.pane_id.as_str(), agent.tab_id.as_str()))
            .collect::<HashMap<_, _>>();
        // Stable, so agents sharing a tab keep their order.
        rows.sort_by_key(|row| {
            let tab_id = row
                .tab_id
                .as_deref()
                .or_else(|| agent_tabs.get(row.pane_id.as_str()).copied());
            tab_id
                .and_then(|tab_id| tab_positions.get(tab_id).copied())
                .unwrap_or(usize::MAX)
        });
    }
    rows
}

/// Tabs where nothing has an agent, in tab order, when the sidebar is set to list them. A filtered
/// agent view only lists the agents it matched.
fn tab_rows_without_agents(
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
) -> Vec<AgentRow> {
    if !config.agents.show_tabs_without_agents || snapshot.agent_view_label.is_some() {
        return Vec::new();
    }
    snapshot
        .tabs
        .iter()
        .filter(|tab| {
            !snapshot
                .agents
                .iter()
                .any(|agent| agent.tab_id == tab.tab_id)
        })
        .map(|tab| AgentRow {
            pane_id: String::new(),
            tab_id: Some(tab.tab_id.clone()),
            status: crate::api::schema::AgentStatus::Unknown,
            inactive: false,
            muted: false,
            group: None,
            focused: tab.focused,
            rows: crate::ui::sidebar_tab_rows(&config.agents, &tab.label),
            recent_done: false,
            repaint_at_unix_ms: None,
        })
        .collect()
}

/// A group's heading: its name, then a rule to the edge of the panel.
pub(super) fn render_group_heading(
    buffer: &mut Buffer,
    rect: Rect,
    label: &str,
    config: &ClientShellConfig,
) {
    let label = format!(" {label} ");
    let label_width = display_width(&label).min(rect.width as usize) as u16;
    put_text(
        buffer,
        rect.x,
        rect.y,
        rect.width,
        &label,
        Style::default()
            .fg(config.palette.overlay1)
            .add_modifier(Modifier::BOLD),
    );
    let rule_width = rect.width.saturating_sub(label_width);
    put_text(
        buffer,
        rect.x + label_width,
        rect.y,
        rule_width,
        &"─".repeat(rule_width as usize),
        Style::default().fg(config.palette.surface_dim),
    );
}

pub(super) fn render_agent_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    config: &ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    let row_style = if row.focused {
        Style::default().bg(palette.active_row_bg)
    } else {
        Style::default()
    };
    let name_style = if row.focused {
        Style::default()
            .fg(palette.text)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(palette.subtext0)
            .add_modifier(Modifier::BOLD)
    };
    if let Some(at) = row.repaint_at_unix_ms {
        hits.agent_age_repaint_at_unix_ms = Some(
            hits.agent_age_repaint_at_unix_ms
                .map_or(at, |soonest| soonest.min(at)),
        );
    }
    let status_style = Style::default().fg(status_color(row.status, palette));
    let secondary = Style::default().fg(palette.overlay0);
    // A tab with no agent keeps the icon's column so its name lines up with the agents'.
    let icon = if row.tab_id.is_some() {
        (" ", Style::default())
    } else {
        let color = row
            .recent_done
            .then_some(config.agents.recent_done_color.as_deref())
            .flatten()
            .map_or_else(
                || agent_status_color(row.status, row.inactive, row.muted, palette),
                crate::config::parse_color,
            );
        (
            status_icon(row.status, config.status_indicators),
            Style::default().fg(color),
        )
    };
    let rows = if row.rows.is_empty() {
        vec![vec![crate::ui::ResolvedToken {
            kind: crate::ui::ResolvedTokenKind::StateIcon,
            style: Default::default(),
            link: None,
        }]]
    } else {
        row.rows.clone()
    };
    for (index, tokens) in rows.iter().take(rect.height as usize).enumerate() {
        let indent = if index == 0 { 1 } else { 3 };
        let line_y = rect.y + index as u16;
        let mut spans = vec![ratatui::text::Span::raw(" ".repeat(indent))];
        let (token_spans, links) = crate::ui::resolved_token_spans_with_links(
            tokens,
            icon,
            status_style,
            name_style,
            secondary,
            secondary,
            palette,
            rect.width.saturating_sub(indent as u16) as usize,
        );
        spans.extend(token_spans);
        Paragraph::new(Line::from(spans))
            .style(row_style)
            .render(Rect::new(rect.x, line_y, rect.width, 1), buffer);
        for link in links {
            hits.agent_links.push((
                Rect::new(rect.x + indent as u16 + link.offset, line_y, link.width, 1),
                link.url,
            ));
        }
    }
}

fn put_text(buffer: &mut Buffer, x: u16, y: u16, width: u16, text: &str, style: Style) {
    for (offset, character) in text.chars().take(width as usize).enumerate() {
        if let Some(cell) = buffer.cell_mut((x + offset as u16, y)) {
            cell.set_char(character).set_style(style);
        }
    }
}

fn display_width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

fn sidebar_status_text(status: crate::api::schema::AgentStatus) -> &'static str {
    use crate::api::schema::AgentStatus;
    match status {
        AgentStatus::Blocked => "blocked",
        AgentStatus::Done => "done",
        AgentStatus::Working => "working",
        AgentStatus::Idle | AgentStatus::Unknown => "idle",
    }
}
