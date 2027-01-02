//! Session snapshot/restore and omnibox URL normalization helpers extracted from `main.rs`.

use core::{BrowserState, TabLifecycle, WorkspaceId};

use crate::config::SearchEngine;
use crate::storage::{SessionEssential, SessionSnapshot, SessionTab, SessionWorkspace};
use crate::ui::internal_pages::{parse_internal_url, InternalPage};

/// Parses omnibox quick-search bang prefixes (`@g`, `@yt`, `@gh`, `@ddg`).
/// Returns `Some((engine_label, target_url))` when a bang matches.
#[must_use]
pub(crate) fn parse_search_bang(raw: &str) -> Option<(&'static str, String)> {
    let trimmed = raw.trim();
    let (prefix, rest) = trimmed.split_once(char::is_whitespace)?;
    let query = rest.trim();
    if query.is_empty() {
        return None;
    }
    let encoded = percent_encode_query(query);
    match prefix.to_ascii_lowercase().as_str() {
        "@g" => Some(("Google", format!("https://www.google.com/search?q={encoded}"))),
        "@yt" => Some(("YouTube", format!("https://www.youtube.com/results?search_query={encoded}"))),
        "@gh" => Some(("GitHub", format!("https://github.com/search?q={encoded}"))),
        "@ddg" => Some(("DDG", format!("https://duckduckgo.com/?q={encoded}"))),
        _ => None,
    }
}

pub(crate) fn normalize_or_search_url(raw: &str, engine: SearchEngine) -> String {
    if let Some((_, url)) = parse_search_bang(raw) {
        return url;
    }
    if raw.contains("://") {
        return raw.to_owned();
    }
    if !raw.contains(' ') {
        if raw.starts_with("localhost") || raw.starts_with("127.0.0.1") {
            return format!("http://{raw}");
        }
        if raw.contains('.') {
            return format!("https://{raw}");
        }
    }
    engine.search_url(&percent_encode_query(raw))
}

pub(crate) fn internal_title(url: &str) -> String {
    match parse_internal_url(url) {
        Some(InternalPage::Settings) => "Settings".to_owned(),
        Some(InternalPage::Extensions) => "Extensions".to_owned(),
        Some(InternalPage::Bookmarks) => "Bookmarks".to_owned(),
        Some(InternalPage::History) => "History".to_owned(),
        Some(InternalPage::Downloads) => "Downloads".to_owned(),
        Some(InternalPage::Discards) => "Tab Discards".to_owned(),
        Some(InternalPage::Gpu) => "GPU & System".to_owned(),
        Some(InternalPage::About) => "Internal URLs".to_owned(),
        Some(InternalPage::Updates) => "Updates".to_owned(),
        Some(InternalPage::Welcome) => "Welcome".to_owned(),
        Some(InternalPage::Mods) => "Mods".to_owned(),
        Some(InternalPage::Invaders) => "Invaders".to_owned(),
        None => url.to_owned(),
    }
}

pub(crate) fn percent_encode_query(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

pub(crate) fn display_title_from_url(url: &str) -> String {
    let stripped = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let stripped = stripped.strip_prefix("www.").unwrap_or(stripped);
    let host = stripped.split('/').next().unwrap_or(stripped);
    let name = host.split('.').next().unwrap_or(host);
    if name.is_empty() {
        return stripped.trim_end_matches('/').to_owned();
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(name.len());
    for c in first.to_uppercase() {
        out.push(c);
    }
    out.push_str(chars.as_str());
    out
}

pub(crate) fn active_tab_url(state: &BrowserState) -> String {
    state
        .active_tab_id()
        .and_then(|id| state.tab(id))
        .map(|t| t.url.clone())
        .unwrap_or_default()
}

pub(crate) fn snapshot_from_state(state: &BrowserState, restore_on_startup: bool) -> SessionSnapshot {
    snapshot_from_state_with_clean_exit(state, restore_on_startup, false)
}

pub(crate) fn snapshot_from_state_with_clean_exit(
    state: &BrowserState,
    restore_on_startup: bool,
    clean_exit: bool,
) -> SessionSnapshot {
    let active_ws_id = state.active_workspace_id();
    let mut active_workspace_index = 0;
    let mut workspaces = Vec::new();

    for (idx, ws) in state.workspaces().enumerate() {
        if ws.id == active_ws_id {
            active_workspace_index = idx;
        }
        let mut tabs = Vec::new();
        let mut active_tab_index = None;
        for (t_idx, &tid) in ws.tab_ids.iter().enumerate() {
            if ws.active_tab == Some(tid) {
                active_tab_index = Some(t_idx);
            }
            if let Some(tab) = state.tab(tid) {
                tabs.push(SessionTab {
                    title: tab.title.clone(),
                    url: tab.url.clone(),
                    protected: tab.protection.has_dirty_forms,
                });
            }
        }
        workspaces.push(SessionWorkspace {
            name: ws.name.clone(),
            tabs,
            active_tab_index,
            exempt_from_discard: ws.exempt_from_discard,
        });
    }

    let essentials = state
        .essentials()
        .iter()
        .map(|s| SessionEssential {
            index: s.index,
            title: s.title.clone(),
            url: s.url.clone(),
        })
        .collect();

    SessionSnapshot {
        workspaces,
        active_workspace_index,
        essentials,
        restore_on_startup,
        clean_exit,
    }
}

/// Returns `true` when `snap` contains at least one non-blank tab or multiple tabs worth restoring.
pub(crate) fn snapshot_has_restorable_tabs(snap: &SessionSnapshot) -> bool {
    let total_tabs: usize = snap.workspaces.iter().map(|w| w.tabs.len()).sum();
    if total_tabs > 1 {
        return true;
    }
    snap.workspaces
        .iter()
        .flat_map(|w| w.tabs.iter())
        .any(|t| !t.url.trim().is_empty())
}

/// Returns `true` when the previous run exited uncleanly (crash/kill) with restorable tabs.
pub(crate) fn should_auto_restore_on_crash(snap: &SessionSnapshot) -> bool {
    !snap.clean_exit && snapshot_has_restorable_tabs(snap)
}

/// Restores `snap`'s tabs into `state` (replacing a lone unmodified blank tab if present,
/// or appending into the active workspace otherwise), activating the previously active tab.
pub(crate) fn restore_last_closed_session_into(
    state: &mut BrowserState,
    snap: SessionSnapshot,
) -> bool {
    let flat_tabs: Vec<(SessionTab, bool)> = {
        let active_ws = snap
            .workspaces
            .get(snap.active_workspace_index)
            .or_else(|| snap.workspaces.first());
        let mut out = Vec::new();
        for (ws_idx, ws_snap) in snap.workspaces.iter().enumerate() {
            let is_active_ws = active_ws.is_some_and(|_| ws_idx == snap.active_workspace_index)
                || (snap.active_workspace_index >= snap.workspaces.len() && ws_idx == 0);
            for (t_idx, t_snap) in ws_snap.tabs.iter().enumerate() {
                let is_active = is_active_ws && ws_snap.active_tab_index == Some(t_idx);
                out.push((t_snap.clone(), is_active));
            }
        }
        out
    };
    if flat_tabs.is_empty() {
        return false;
    }

    let only_blank_tab_id = {
        let mut iter = state.tabs();
        match (iter.next(), iter.next()) {
            (Some(only), None) if only.url.trim().is_empty() => Some(only.id),
            _ => None,
        }
    };

    let target_ws = state.active_workspace_id();
    let mut activated_any = false;
    let mut last_opened = None;
    for (t_snap, is_active) in flat_tabs {
        if let Some(tid) = state.open_tab(target_ws, &t_snap.title, &t_snap.url, is_active) {
            if let Some(tab) = state.tab_mut(tid) {
                tab.protection.has_dirty_forms = t_snap.protected;
            }
            if is_active {
                activated_any = true;
            }
            last_opened = Some(tid);
        }
    }
    if !activated_any {
        if let Some(tid) = last_opened {
            state.activate_tab(tid);
        }
    }
    if let Some(blank_id) = only_blank_tab_id {
        state.close_tab(blank_id);
    }
    true
}

/// Reopens the most recently closed same-run tab (LIFO), falling back to consuming
/// and restoring `last_closed_session` once if the same-run stack is empty.
pub(crate) fn reopen_closed_tab_or_session(
    state: &mut BrowserState,
    recently_closed: &mut Vec<(WorkspaceId, String, String)>,
    last_closed_session: &mut Option<SessionSnapshot>,
) -> bool {
    if let Some((ws_id, title, url)) = recently_closed.pop() {
        let target_ws = if state.workspace(ws_id).is_some() {
            ws_id
        } else {
            state.active_workspace_id()
        };
        state.switch_workspace(target_ws);
        state.open_tab(target_ws, title, url, true);
        return true;
    }
    if let Some(snap) = last_closed_session.take() {
        return restore_last_closed_session_into(state, snap);
    }
    false
}

pub(crate) fn restore_state_from_snapshot(snap: SessionSnapshot) -> BrowserState {
    let first_name = snap
        .workspaces
        .first()
        .map_or("Workspace 1", |w| w.name.as_str());
    let mut state = BrowserState::new(first_name);
    let mut ws_ids = vec![state.active_workspace_id()];

    for ws_snap in snap.workspaces.iter().skip(1) {
        ws_ids.push(state.create_workspace(&ws_snap.name));
    }

    for (ws_idx, ws_snap) in snap.workspaces.iter().enumerate() {
        let ws_id = ws_ids[ws_idx];
        if ws_snap.exempt_from_discard {
            state.set_workspace_discard_exempt(ws_id, true);
        }
        for (t_idx, t_snap) in ws_snap.tabs.iter().enumerate() {
            let is_ws_active_tab = ws_snap.active_tab_index == Some(t_idx);
            if let Some(tid) = state.open_tab(ws_id, &t_snap.title, &t_snap.url, is_ws_active_tab) {
                if let Some(tab) = state.tab_mut(tid) {
                    tab.protection.has_dirty_forms = t_snap.protected;
                    // Keep non-active restored tabs lazily Discarded so startup stays instant.
                    if !(ws_idx == snap.active_workspace_index && is_ws_active_tab) {
                        tab.lifecycle = TabLifecycle::Discarded;
                    }
                }
            }
        }
    }

    if let Some(&target_ws) = ws_ids.get(snap.active_workspace_index) {
        state.switch_workspace(target_ws);
    }

    for ess in snap.essentials {
        state.set_essential(ess.index, ess.title, ess.url, None);
    }

    state
}

/// Returns `false` for private tabs or empty/internal URLs so they are excluded from history.
#[must_use]
pub(crate) fn should_record_history_entry(is_private: bool, url: &str) -> bool {
    !is_private && !url.trim().is_empty() && parse_internal_url(url).is_none()
}

/// Removes private/incognito tab URLs from a `SessionSnapshot` so they are never persisted
/// to `session.json` or crash recovery.
pub(crate) fn strip_private_tabs_from_snapshot(
    snap: &mut SessionSnapshot,
    private_urls: &std::collections::HashSet<String>,
) {
    if private_urls.is_empty() {
        return;
    }
    for ws in &mut snap.workspaces {
        ws.tabs.retain(|t| !private_urls.contains(&t.url));
        if ws.tabs.is_empty() {
            ws.active_tab_index = None;
        } else if ws
            .active_tab_index
            .is_some_and(|i| i >= ws.tabs.len())
        {
            ws.active_tab_index = Some(ws.tabs.len() - 1);
        }
    }
}

pub(crate) fn should_use_session_persistence(
    is_incognito: bool,
    is_secondary_window: bool,
) -> bool {
    !is_incognito && !is_secondary_window
}

pub(crate) fn default_new_tab_title(is_incognito: bool) -> &'static str {
    if is_incognito {
        "New Private Tab"
    } else {
        "New Tab"
    }
}

pub(crate) fn clean_initial_state_for_window(is_incognito: bool) -> BrowserState {
    let mut state = BrowserState::new("Workspace 1");
    let ws = state.active_workspace_id();
    state.open_tab(ws, default_new_tab_title(is_incognito), "", true);
    state
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn clean_initial_state() -> BrowserState {
    clean_initial_state_for_window(false)
}
