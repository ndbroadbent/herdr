use super::*;
use crate::api::schema::Method;
use crate::config::AgentPanelSortConfig;
use crate::input::{KeybindAction, KeybindMatch};
use crate::metadata_tokens::GROUP_TOKEN;
use crate::raw_input::RawInputEvent;
use crossterm::event::{MouseButton, MouseEventKind};
use std::collections::HashMap;

fn agent(pane_id: &str, group: Option<&str>) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some(pane_id.into()),
        display_agent: None,
        agent: Some("claude".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Idle,
        state_change_seq: 1,
        state_changed_at_unix_ms: None,
        state_labels: Vec::new(),
        tokens: group
            .map(|group| vec![(GROUP_TOKEN.to_string(), group.to_string())])
            .unwrap_or_default(),
        focused: false,
    }
}

fn projected(agents: Vec<ClientShellAgent>) -> ClientShellSnapshot {
    let mut projected = snapshot();
    projected.agents = agents;
    projected
}

/// "alpha" in VisualCI, "bravo" in no group, "charlie" and "delta" in DocSpring (spelt two ways).
fn mixed() -> Vec<ClientShellAgent> {
    vec![
        agent("alpha", Some("VisualCI")),
        agent("bravo", None),
        agent("charlie", Some("DocSpring")),
        agent("delta", Some("docspring")),
    ]
}

fn shell(config: &Config, agents: Vec<ClientShellAgent>) -> (ClientShellState, FrameData) {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(config));
    state.set_snapshot(Box::new(projected(agents)));
    state.set_pane_surface(surface());
    let frame = state.compose(106, 40).expect("sidebar frame").frame;
    (state, frame)
}

fn listed(state: &ClientShellState) -> Vec<&str> {
    state
        .hits
        .agents
        .iter()
        .map(|(_, pane_id)| pane_id.as_str())
        .collect()
}

fn agent_y(state: &ClientShellState, pane_id: &str) -> u16 {
    state
        .hits
        .agents
        .iter()
        .find(|(_, id)| id == pane_id)
        .unwrap_or_else(|| panic!("{pane_id} listed"))
        .0
        .y
}

/// The rows of the frame that hold a heading for `label`.
fn heading_rows(frame: &FrameData, label: &str) -> Vec<u16> {
    let heading = format!(" {label} ─");
    frame_rows(frame)
        .iter()
        .enumerate()
        .filter(|(_, row)| row.contains(&heading))
        .map(|(y, _)| y as u16)
        .collect()
}

fn press(state: &mut ClientShellState, button: MouseButton, x: u16, y: u16) -> ClientShellInput {
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(button),
        column: x,
        row: y,
        modifiers: KeyModifiers::empty(),
    })])
}

fn menu_labels(state: &mut ClientShellState, pane_id: &str) -> Vec<&'static str> {
    let row = state
        .hits
        .agents
        .iter()
        .find(|(_, id)| id == pane_id)
        .expect("agent row")
        .0;
    press(state, MouseButton::Right, row.x + 1, row.y);
    state.compose(106, 40).expect("menu frame");
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        panic!("agent menu");
    };
    menu.items().iter().map(|item| item.label).collect()
}

fn click_menu_item(state: &mut ClientShellState, pane_id: &str, label: &str) -> ClientShellInput {
    let labels = menu_labels(state, pane_id);
    let index = labels
        .iter()
        .position(|item| *item == label)
        .unwrap_or_else(|| panic!("{label} in {labels:?}"));
    let target = state.hits.context_menu_rows[index].0;
    press(state, MouseButton::Left, target.x, target.y)
}

fn reported_group(outcome: &ClientShellInput, pane_id: &str) -> Option<String> {
    let [ClientShellAction::Endpoint { request, .. }] = &outcome.actions[..] else {
        panic!("expected one endpoint request, got {:?}", outcome.actions);
    };
    let Method::PaneReportMetadata(params) = &request.method else {
        panic!("expected pane.report_metadata, got {:?}", request.method);
    };
    assert_eq!(params.pane_id, pane_id);
    assert_eq!(params.ttl_ms, None, "a group has to outlive the server");
    assert_eq!(params.tokens.len(), 1, "touches only the group");
    params
        .tokens
        .get(GROUP_TOKEN)
        .cloned()
        .expect("group token")
}

#[test]
fn with_no_group_set_the_panel_lists_sessions_as_before_with_no_headings() {
    let agents = vec![
        agent("alpha", None),
        agent("bravo", None),
        agent("charlie", None),
    ];
    let (state, frame) = shell(&Config::default(), agents.clone());

    assert_eq!(listed(&state), ["alpha", "bravo", "charlie"]);
    assert!(heading_rows(&frame, "other").is_empty());
    assert_eq!(
        super::super::agent_sidebar::ordered_agent_pane_ids(
            &projected(agents),
            AgentPanelSortConfig::Spaces,
        ),
        ["alpha", "bravo", "charlie"]
    );
}

#[test]
fn grouped_sessions_list_under_a_heading_per_group_alphabetically_with_ungrouped_last() {
    let (state, frame) = shell(&Config::default(), mixed());

    assert_eq!(listed(&state), ["charlie", "delta", "alpha", "bravo"]);
    let docspring = heading_rows(&frame, "DocSpring");
    let visualci = heading_rows(&frame, "VisualCI");
    let other = heading_rows(&frame, "other");
    assert_eq!(
        (docspring.len(), visualci.len(), other.len()),
        (1, 1, 1),
        "one heading per group, case ignored, named as first spelt"
    );
    assert!(heading_rows(&frame, "docspring").is_empty());
    assert!(docspring[0] < agent_y(&state, "charlie"));
    assert!(agent_y(&state, "delta") < visualci[0]);
    assert!(visualci[0] < agent_y(&state, "alpha"));
    assert!(agent_y(&state, "alpha") < other[0]);
    assert!(other[0] < agent_y(&state, "bravo"));
}

#[test]
fn keyboard_agent_order_follows_the_groups() {
    assert_eq!(
        super::super::agent_sidebar::ordered_agent_pane_ids(
            &projected(mixed()),
            AgentPanelSortConfig::Spaces,
        ),
        ["charlie", "delta", "alpha", "bravo"]
    );

    let mut projected = projected(mixed());
    projected.focused_pane_id = Some("delta".into());
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    let mut outcome = ClientShellInput::default();
    state.record_binding(KeybindMatch::Action(KeybindAction::NextAgent), &mut outcome);
    let [ClientShellAction::Endpoint { request, .. }] = &outcome.actions[..] else {
        panic!("expected one endpoint request, got {:?}", outcome.actions);
    };
    let Method::PaneFocus(target) = &request.method else {
        panic!("expected pane.focus, got {:?}", request.method);
    };
    assert_eq!(target.pane_id, "alpha", "after DocSpring comes VisualCI");
}

#[test]
fn priority_sort_ignores_groups_and_draws_no_headings() {
    let config: Config = toml::from_str("[ui]\nagent_panel_sort = \"priority\"\n").expect("config");
    let (_, frame) = shell(&config, mixed());

    for label in ["DocSpring", "VisualCI", "other"] {
        assert!(heading_rows(&frame, label).is_empty(), "{label}");
    }
}

#[test]
fn move_to_group_joins_an_existing_group_as_it_is_spelt() {
    let (mut state, _) = shell(&Config::default(), mixed());
    let labels = menu_labels(&mut state, "bravo");
    assert!(labels.contains(&"Move to group..."), "{labels:?}");
    assert!(!labels.contains(&"Remove from group"), "bravo has no group");
    state.overlay = None;

    let opened = click_menu_item(&mut state, "bravo", "Move to group...");
    assert!(opened.actions.is_empty(), "{:?}", opened.actions);
    let Some(ClientShellOverlay::Rename(prompt)) = state.overlay.as_ref() else {
        panic!("group prompt");
    };
    assert_eq!(prompt.title, "move to group");
    assert_eq!(prompt.input.as_str(), "");

    state.insert_overlay_text("  visualci ");
    let mut outcome = ClientShellInput::default();
    state.save_rename_overlay(&mut outcome);

    assert_eq!(
        reported_group(&outcome, "bravo"),
        Some("VisualCI".to_string())
    );
}

#[test]
fn move_to_group_starts_from_the_current_group_and_a_blank_name_clears_it() {
    let (mut state, _) = shell(&Config::default(), mixed());
    click_menu_item(&mut state, "alpha", "Move to group...");
    let Some(ClientShellOverlay::Rename(prompt)) = state.overlay.as_mut() else {
        panic!("group prompt");
    };
    assert_eq!(prompt.input.as_str(), "VisualCI");
    prompt.input.clear();

    let mut outcome = ClientShellInput::default();
    state.save_rename_overlay(&mut outcome);

    assert_eq!(reported_group(&outcome, "alpha"), None);
}

#[test]
fn remove_from_group_clears_only_the_group() {
    let (mut state, _) = shell(&Config::default(), mixed());
    let outcome = click_menu_item(&mut state, "alpha", "Remove from group");

    assert_eq!(reported_group(&outcome, "alpha"), None);
}

#[test]
fn a_new_group_name_is_kept_as_typed() {
    let method = super::super::session_groups::set_group_method(
        "bravo",
        " Fleetlayer + Quietdeck ",
        &mixed(),
    );
    let Method::PaneReportMetadata(params) = method else {
        panic!("pane.report_metadata");
    };
    assert_eq!(
        params.tokens,
        HashMap::from([(
            GROUP_TOKEN.to_string(),
            Some("Fleetlayer + Quietdeck".to_string())
        )])
    );
}

fn press_binding(state: &mut ClientShellState, action: KeybindAction) -> ClientShellInput {
    let mut outcome = ClientShellInput::default();
    state.record_binding(KeybindMatch::Action(action), &mut outcome);
    outcome
}

#[test]
fn move_to_group_key_opens_the_group_prompt_for_the_focused_session() {
    let mut agents = mixed();
    agents[1].focused = true;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut snapshot = projected(agents);
    snapshot.focused_pane_id = Some("bravo".into());
    state.set_snapshot(Box::new(snapshot));
    state.set_pane_surface(surface());
    state.compose(106, 40).expect("sidebar frame");

    let opened = press_binding(&mut state, KeybindAction::MoveToGroup);
    assert!(opened.actions.is_empty(), "{:?}", opened.actions);
    let Some(ClientShellOverlay::Rename(prompt)) = state.overlay.as_ref() else {
        panic!("group prompt");
    };
    assert_eq!(prompt.title, "move to group");

    state.insert_overlay_text("docspring");
    let mut outcome = ClientShellInput::default();
    state.save_rename_overlay(&mut outcome);
    assert_eq!(
        reported_group(&outcome, "bravo"),
        Some("DocSpring".to_string())
    );
}

#[test]
fn move_to_group_key_does_nothing_when_the_focused_pane_has_no_agent() {
    let (mut state, _) = shell(&Config::default(), mixed());

    let outcome = press_binding(&mut state, KeybindAction::MoveToGroup);

    assert!(outcome.actions.is_empty(), "{:?}", outcome.actions);
    assert!(state.overlay.is_none());
}

#[test]
fn move_to_group_is_prefix_shift_m_by_default() {
    let keybinds = Config::default().keybinds();
    for code in [KeyCode::Char('M'), KeyCode::Char('m')] {
        let key = crate::input::TerminalKey::new(code, KeyModifiers::SHIFT);
        assert!(
            matches!(
                crate::input::resolve_prefix_binding(&keybinds, &key),
                Some(KeybindMatch::Action(KeybindAction::MoveToGroup))
            ),
            "prefix then shift+{code:?}"
        );
    }
}
