//! Proactive LRU tab discard scheduler.

use crate::state::BrowserState;
use crate::types::{TabId, TabLifecycle};

/// Policy parameters controlling when and how many tabs are discarded.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DiscardPolicy {
    /// Target maximum number of simultaneously live (non-discarded) tabs.
    pub max_live_tabs: usize,
    /// Optional cap on how many tabs to discard in a single scheduler pass.
    pub max_discards_per_pass: Option<usize>,
    /// Whether muted audio tabs should still be protected from discarding.
    pub protect_muted_audio: bool,
}

impl Default for DiscardPolicy {
    fn default() -> Self {
        Self {
            max_live_tabs: 8,
            max_discards_per_pass: None,
            protect_muted_audio: false,
        }
    }
}

/// Selects least-recently-used live tabs for eviction while skipping protected tabs.
pub struct LruDiscardScheduler;

impl LruDiscardScheduler {
    /// Returns ordered eviction candidates (oldest access first) to bring live tabs
    /// down toward `policy.max_live_tabs`, skipping all protected tabs.
    #[must_use]
    pub fn select_candidates(state: &BrowserState, policy: DiscardPolicy) -> Vec<TabId> {
        let live_count = state
            .tabs()
            .filter(|tab| tab.lifecycle == TabLifecycle::Live)
            .count();

        if live_count <= policy.max_live_tabs {
            return Vec::new();
        }

        let excess = live_count - policy.max_live_tabs;
        let limit = policy
            .max_discards_per_pass
            .map_or(excess, |cap| excess.min(cap));
        if limit == 0 {
            return Vec::new();
        }

        let mut eligible: Vec<_> = state
            .tabs()
            .filter(|tab| {
                tab.lifecycle == TabLifecycle::Live
                    && !tab.protection.is_protected(policy.protect_muted_audio)
                    && !state
                        .workspace(tab.workspace_id)
                        .is_some_and(|ws| ws.exempt_from_discard)
            })
            .collect();

        if eligible.len() > limit {
            eligible.select_nth_unstable_by_key(limit, |tab| (tab.last_accessed_seq, tab.id));
            eligible.truncate(limit);
        }
        eligible.sort_unstable_by_key(|tab| (tab.last_accessed_seq, tab.id));

        eligible.into_iter().map(|tab| tab.id).collect()
    }
}
