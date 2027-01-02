//! Pure-Rust browser core state, workspaces, Essentials, and LRU tab discarder.
//!
//! Intentionally has zero CEF or egui dependencies so it compiles and tests
//! in under a second.

pub mod scheduler;
pub mod state;
pub mod types;
pub mod workspace;

pub use scheduler::{DiscardPolicy, LruDiscardScheduler};
pub use state::{BrowserState, DEFAULT_MAX_ESSENTIALS};
pub use types::{EssentialSlot, TabId, TabLifecycle, TabProtectionFlags, TabState, WorkspaceId};
pub use workspace::Workspace;
