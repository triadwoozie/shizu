use core::{BrowserState, DiscardPolicy, TabLifecycle, DEFAULT_MAX_ESSENTIALS};

#[test]
fn lru_ordering_evicts_oldest_accessed_tabs_first() {
    let mut state = BrowserState::new("Personal");
    let ws = state.active_workspace_id();

    let t1 = state
        .open_tab(ws, "Tab 1", "https://one.example", true)
        .unwrap();
    let t2 = state
        .open_tab(ws, "Tab 2", "https://two.example", true)
        .unwrap();
    let t3 = state
        .open_tab(ws, "Tab 3", "https://three.example", true)
        .unwrap();
    let t4 = state
        .open_tab(ws, "Tab 4", "https://four.example", true)
        .unwrap();

    // Touch t1 so access order (oldest -> newest) becomes: t2, t3, t4, t1.
    assert!(state.activate_tab(t1));

    let policy = DiscardPolicy {
        max_live_tabs: 2,
        max_discards_per_pass: None,
        protect_muted_audio: false,
    };
    let discarded = state.run_discard_pass(policy);

    assert_eq!(discarded, vec![t2, t3]);
    assert!(state.tab(t2).unwrap().is_discarded());
    assert!(state.tab(t3).unwrap().is_discarded());
    assert_eq!(state.tab(t4).unwrap().lifecycle, TabLifecycle::Live);
    assert_eq!(state.tab(t1).unwrap().lifecycle, TabLifecycle::Live);

    // Re-activating a discarded tab restores it to Live.
    assert!(state.activate_tab(t2));
    assert_eq!(state.tab(t2).unwrap().lifecycle, TabLifecycle::Live);
}

#[test]
fn protection_flags_skip_protected_tabs_and_allow_muted_audio() {
    let mut state = BrowserState::new("Work");
    let ws = state.active_workspace_id();

    let t_audio = state
        .open_tab(ws, "Music", "https://music.example", false)
        .unwrap();
    let t_muted = state
        .open_tab(ws, "Muted Video", "https://vid.example", false)
        .unwrap();
    let t_loading = state
        .open_tab(ws, "Loading", "https://load.example", false)
        .unwrap();
    let t_webrtc = state
        .open_tab(ws, "Call", "https://meet.example", false)
        .unwrap();
    let t_download = state
        .open_tab(ws, "ISO", "https://dl.example", false)
        .unwrap();
    let t_dirty = state
        .open_tab(ws, "Form", "https://form.example", false)
        .unwrap();
    let t_plain = state
        .open_tab(ws, "Docs", "https://docs.example", false)
        .unwrap();
    let t_active = state
        .open_tab(ws, "Active", "https://active.example", true)
        .unwrap();

    state.tab_mut(t_audio).unwrap().protection.playing_audio = true;

    {
        let muted = state.tab_mut(t_muted).unwrap();
        muted.protection.playing_audio = true;
        muted.protection.is_muted = true;
    }
    state.tab_mut(t_loading).unwrap().protection.is_loading = true;
    state.tab_mut(t_webrtc).unwrap().protection.has_webrtc = true;
    state
        .tab_mut(t_download)
        .unwrap()
        .protection
        .has_active_downloads = true;
    state.tab_mut(t_dirty).unwrap().protection.has_dirty_forms = true;

    let policy = DiscardPolicy {
        max_live_tabs: 1,
        max_discards_per_pass: None,
        protect_muted_audio: false,
    };
    let discarded = state.run_discard_pass(policy);

    // Only muted audio and plain unprotected tab should be evicted, in LRU order.
    assert_eq!(discarded, vec![t_muted, t_plain]);
    assert!(state.tab(t_muted).unwrap().is_discarded());
    assert!(state.tab(t_plain).unwrap().is_discarded());

    for protected in [t_audio, t_loading, t_webrtc, t_download, t_dirty, t_active] {
        assert_eq!(
            state.tab(protected).unwrap().lifecycle,
            TabLifecycle::Live,
            "protected tab {protected:?} should remain Live"
        );
    }
}

#[test]
fn workspace_switching_updates_active_protection_and_restores_discarded_tab() {
    let mut state = BrowserState::new("Personal");
    let ws_personal = state.active_workspace_id();
    let ws_work = state.create_workspace("Work");

    let p_tab = state
        .open_tab(ws_personal, "Mail", "https://mail.example", true)
        .unwrap();
    assert!(state.tab(p_tab).unwrap().protection.is_active);

    assert!(state.switch_workspace(ws_work));
    assert_eq!(state.active_workspace_id(), ws_work);
    assert!(!state.tab(p_tab).unwrap().protection.is_active);

    let w_tab = state
        .open_tab(ws_work, "Repo", "https://git.example", true)
        .unwrap();
    assert!(state.tab(w_tab).unwrap().protection.is_active);

    // Discard personal tab while in Work workspace.
    let discarded = state.run_discard_pass(DiscardPolicy {
        max_live_tabs: 1,
        max_discards_per_pass: None,
        protect_muted_audio: false,
    });
    assert_eq!(discarded, vec![p_tab]);
    assert!(state.tab(p_tab).unwrap().is_discarded());

    // Switching back to Personal restores p_tab and transfers is_active.
    assert!(state.switch_workspace(ws_personal));
    assert!(!state.tab(w_tab).unwrap().protection.is_active);
    assert!(state.tab(p_tab).unwrap().protection.is_active);
    assert_eq!(state.tab(p_tab).unwrap().lifecycle, TabLifecycle::Live);
}

#[test]
fn essentials_slots_bind_activate_and_unbind_on_close() {
    let mut state = BrowserState::new("Personal");

    assert!(state.set_essential(0, "Calendar", "https://cal.example", None));
    assert!(state.set_essential(2, "Notes", "https://notes.example", None));
    assert!(!state.set_essential(
        DEFAULT_MAX_ESSENTIALS,
        "OutOfBounds",
        "https://x.example",
        None
    ));

    // Activating an unbound Essential opens and binds a new tab.
    let cal_tab = state.activate_essential(0).unwrap();
    assert_eq!(state.essentials()[0].tab_id, Some(cal_tab));
    assert_eq!(state.active_tab_id(), Some(cal_tab));

    // Activating again reuses the same bound tab rather than opening a duplicate.
    let notes_tab = state.activate_essential(2).unwrap();
    assert_ne!(cal_tab, notes_tab);
    assert_eq!(state.activate_essential(0), Some(cal_tab));

    // Closing the bound tab clears the Essential's tab_id while preserving the slot.
    assert!(state.close_tab(cal_tab).is_some());
    assert_eq!(state.essentials()[0].tab_id, None);
    assert_eq!(state.essentials()[0].url, "https://cal.example");
}

#[test]
fn reorder_duplicate_pin_and_user_protection() {
    let mut state = BrowserState::new("Personal");
    let ws = state.active_workspace_id();
    let t1 = state
        .open_tab(ws, "One", "https://one.example", false)
        .unwrap();
    let t2 = state
        .open_tab(ws, "Two", "https://two.example", false)
        .unwrap();
    let t3 = state
        .open_tab(ws, "Three", "https://three.example", true)
        .unwrap();

    assert!(state.reorder_tab(t3, 0));
    assert_eq!(state.active_workspace().tab_ids, vec![t3, t1, t2]);

    let dup = state.duplicate_tab(t1).unwrap();
    assert_eq!(state.active_workspace().tab_ids, vec![t3, t1, dup, t2]);
    assert_eq!(state.active_tab_id(), Some(dup));

    state.tab_mut(t1).unwrap().protection.is_user_protected = true;
    let discarded = state.run_discard_pass(DiscardPolicy {
        max_live_tabs: 1,
        max_discards_per_pass: None,
        protect_muted_audio: false,
    });
    assert!(!discarded.contains(&t1));
    assert!(discarded.contains(&t2));

    let slot = state.pin_tab_to_essentials(t1).unwrap();
    assert!(state.is_pinned_essential(t1));
    assert_eq!(state.essentials()[slot].tab_id, Some(t1));
    assert!(state.unpin_essential_by_tab(t1));
    assert!(!state.is_pinned_essential(t1));
}

#[test]
fn workspace_discard_exemption_and_tab_counts() {
    let mut state = BrowserState::new("Personal");
    let ws1 = state.active_workspace_id();
    let ws2 = state.create_workspace("Work");

    let t1 = state
        .open_tab(ws1, "P1", "https://p1.example", false)
        .unwrap();
    let t2 = state
        .open_tab(ws1, "P2", "https://p2.example", false)
        .unwrap();
    state.switch_workspace(ws2);
    let w1 = state
        .open_tab(ws2, "W1", "https://w1.example", false)
        .unwrap();
    let w2 = state
        .open_tab(ws2, "W2", "https://w2.example", true)
        .unwrap();

    assert!(state.set_workspace_discard_exempt(ws1, true));
    assert_eq!(state.workspace_tab_counts(ws1), (2, 2));
    assert_eq!(state.workspace_tab_counts(ws2), (2, 2));

    let discarded = state.run_discard_pass(DiscardPolicy {
        max_live_tabs: 1,
        max_discards_per_pass: None,
        protect_muted_audio: false,
    });
    assert!(!discarded.contains(&t1));
    assert!(!discarded.contains(&t2));
    assert!(discarded.contains(&w1));
    assert!(!discarded.contains(&w2));

    assert_eq!(state.workspace_tab_counts(ws1), (2, 2));
    assert_eq!(state.workspace_tab_counts(ws2), (1, 2));
}
