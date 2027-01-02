//! Reactive `egui` 0.38.1 UI components and understated finite transition state.

pub mod command_palette;
pub mod downloads_page;
pub mod glance;
pub mod history_page;
pub mod icons;
pub mod internal_pages;
pub mod invaders;
pub mod mods_page;
pub mod qr_popover;
pub mod settings_page;
pub mod sidebar;
pub mod stickers;
pub mod topbar;
pub mod url_bar;
pub mod viewport;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use core::{TabId, WorkspaceId};
use egui::Pos2;

use crate::config::{
    AccentPreset, BookmarksBarMode, GradientTheme, OzonePlatform, SearchEngine, StartupBehavior,
    TabLayout, ThemeMode,
};

/// Fast ease-out cubic curve (`0.0..=1.0` -> `0.0..=1.0`).
#[inline]
#[must_use]
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Advances a finite animation progress toward `target` with `dt_secs` clamped to `<= 0.05s`.
/// Returns `(next_progress, still_active)`. Once settled, `still_active` is `false` so callers
/// stop calling `request_repaint()` immediately (zero idle CPU).
#[inline]
#[must_use]
pub fn step_anim_progress(
    current: f32,
    target: f32,
    dt_secs: f32,
    duration_secs: f32,
) -> (f32, bool) {
    let cur = current.clamp(0.0, 1.0);
    let tgt = target.clamp(0.0, 1.0);
    let dt = dt_secs.clamp(0.0, 0.05);
    let dur = duration_secs.max(0.001);
    let step = dt / dur;
    if (tgt - cur).abs() <= step || step <= 0.0 {
        let settled = if (tgt - cur).abs() <= step { tgt } else { cur };
        (settled, (settled - tgt).abs() > 1e-4)
    } else if tgt > cur {
        let next = (cur + step).min(tgt);
        (next, (next - tgt).abs() > 1e-4)
    } else {
        let next = (cur - step).max(tgt);
        (next, (next - tgt).abs() > 1e-4)
    }
}

/// Finite ~140ms tab-close vertical shrink + fade entry.
#[derive(Clone, Debug)]
pub struct ClosingTabAnim {
    pub title: String,
    pub started_at: Instant,
}

/// Tab row right-click context menu state.
#[derive(Clone, Debug)]
pub struct TabContextMenu {
    pub tab_id: TabId,
    pub screen_pos: Pos2,
}

/// Essentials tile right-click / edit state.
#[derive(Clone, Debug)]
pub struct EssentialEditState {
    pub index: usize,
    pub title: String,
    pub url: String,
    pub screen_pos: Pos2,
}

/// Bookmark row / bar right-click context menu state.
#[derive(Clone, Debug)]
pub struct BookmarkContextMenu {
    pub url: String,
    pub screen_pos: Pos2,
}

/// Modal/popover state for editing an existing bookmark.
#[derive(Clone, Debug)]
pub struct BookmarkEditState {
    pub original_url: String,
    pub title: String,
    pub url: String,
    pub pinned_to_bar: bool,
    pub screen_pos: Option<Pos2>,
}

/// Zen-style colored collapsible tab group.
#[derive(Clone, Debug)]
pub struct TabGroup {
    pub id: u64,
    pub name: String,
    pub color: [u8; 3],
    pub collapsed: bool,
    pub tab_ids: Vec<TabId>,
}

/// Finite UI animation & sidebar interaction state (settles to `ControlFlow::Wait` at rest).
#[derive(Default, Debug)]
pub struct SidebarAnimState {
    pub closing_tabs: Vec<ClosingTabAnim>,
    pub menu_opened_at: Option<Instant>,
    pub menu_anchor: Option<egui::Rect>,
    pub dragging_tab: Option<TabId>,
    pub tab_context_menu: Option<TabContextMenu>,
    pub bookmark_context_menu: Option<BookmarkContextMenu>,
    pub bookmark_edit: Option<BookmarkEditState>,
    pub site_info_open: bool,
    pub site_info_anchor: Option<egui::Rect>,
    pub shields_popover_open: bool,
    pub shields_popover_anchor: Option<egui::Rect>,
    pub essential_edit: Option<EssentialEditState>,
    pub tab_groups: Vec<TabGroup>,
    pub next_group_id: u64,
    pub group_context_menu: Option<(u64, Pos2)>,
    pub group_rename_dialog: Option<(u64, String)>,
    pub extensions_popover_open: bool,
    pub extensions_popover_anchor: Option<egui::Rect>,
    pub extensions_menu_for: Option<String>,
    pub extension_popup_path: Option<String>,
    pub extension_popup_anchor: Option<egui::Rect>,
    pub extension_context_menu: Option<(String, Pos2)>,
    pub extension_confirm_remove: Option<String>,
    pub downloads_popover_open: bool,
    pub downloads_popover_anchor: Option<egui::Rect>,
    pub downloads_unseen_done: bool,
    pub open_bookmark_folder: Option<String>,
    pub bookmark_folder_anchor: Option<egui::Rect>,
    pub bookmark_folder_menu: Option<(Option<String>, Pos2)>,
    pub bookmark_folder_dialog: Option<(Option<String>, String, bool)>,
    pub empty_bookmark_folders: Vec<String>,
    pub dragging_bookmark: Option<String>,
    pub dragging_bookmark_start: Option<Pos2>,
    pub dragging_bookmark_folder: Option<String>,
    pub dragging_text: Option<String>,
    pub qr_popover_url: Option<String>,
    pub split_secondary_tab: Option<TabId>,
    pub split_ratio: f32,
    pub split_preview_side: Option<crate::session::SplitDropSide>,
    pub focused_split_pane: crate::session::SplitPane,
    pub page_errors:
        std::collections::HashMap<TabId, (crate::session::PageErrorKind, String, String)>,
    pub translate: crate::translate::TranslateBubbleState,
    pub last_zoom_change: Option<Instant>,
}

impl SidebarAnimState {
    /// Prunes completed finite animations and returns `true` if any are still active.
    pub fn prune_and_is_active(&mut self, now: Instant) -> bool {
        self.closing_tabs
            .retain(|c| now.duration_since(c.started_at) < Duration::from_millis(140));
        if self
            .menu_opened_at
            .is_some_and(|t| now.duration_since(t) >= Duration::from_millis(100))
        {
            self.menu_opened_at = None;
        }
        !self.closing_tabs.is_empty() || self.menu_opened_at.is_some()
    }
}

/// State for the `Ctrl+F` find-in-page bar.
#[derive(Clone, Debug, Default)]
pub struct FindBarState {
    pub open: bool,
    pub query: String,
    pub focus_requested: bool,
    pub active_match: i32,
    pub total_matches: i32,
}

/// Native right-click context menu popup state.
#[derive(Clone, Debug)]
pub struct ContextMenuPopup {
    pub screen_pos: Pos2,
    pub link_url: String,
    pub src_url: String,
    pub selection_text: String,
    pub is_editable: bool,
    pub page_url: String,
}

/// Pending site permission prompt rendered below the URL bar lock/info icon.
#[derive(Clone, Debug)]
pub struct PermissionPromptPopup {
    pub id: u64,
    pub origin: String,
    pub perm_key: String,
    pub label: String,
}

/// Pending JavaScript alert/confirm/prompt/beforeunload modal.
#[derive(Clone, Debug)]
pub struct JsDialogPopup {
    pub id: u64,
    pub origin: String,
    pub kind: String,
    pub message: String,
    pub input_text: String,
}

/// Pending TLS/SSL certificate error interstitial modal.
#[derive(Clone, Debug)]
pub struct CertErrorPopup {
    pub id: u64,
    pub url: String,
    pub reason: String,
}

/// Pending HTTP Basic/Digest authentication prompt modal.
#[derive(Clone, Debug)]
pub struct AuthPromptPopup {
    pub id: u64,
    pub origin: String,
    pub realm: String,
    pub username: String,
    pub password: String,
}

/// Pure testable core of the same-frame outside-click dismissal guard.
#[must_use]
pub fn popover_outside_click_dismiss(
    opened_frame: u64,
    current_frame: u64,
    primary_clicked: bool,
    click_inside_popup: bool,
    click_inside_trigger: bool,
) -> bool {
    if current_frame <= opened_frame {
        return false;
    }
    primary_clicked && !click_inside_popup && !click_inside_trigger
}

/// Returns `true` when an open popover/modal should close due to an outside primary click.
/// Defers dismissal until the frame *after* opening so the opening click never flashes it closed.
pub fn should_dismiss_outside_click(
    ctx: &egui::Context,
    guard_id: egui::Id,
    is_open: bool,
    popup_rect: egui::Rect,
    trigger_rect: Option<egui::Rect>,
) -> bool {
    let now_frame = ctx.cumulative_frame_nr();
    if !is_open {
        ctx.data_mut(|d| d.remove_temp::<u64>(guard_id));
        return false;
    }
    let opened_frame = ctx.data_mut(|d| {
        if let Some(f) = d.get_temp::<u64>(guard_id) {
            f
        } else {
            d.insert_temp(guard_id, now_frame);
            now_frame
        }
    });
    let (primary_clicked, click_inside_popup, click_inside_trigger) = ctx.input(|i| {
        let clicked = i.pointer.primary_clicked();
        let pos = i.pointer.interact_pos();
        let in_pop = pos.is_some_and(|pt| popup_rect.contains(pt));
        let in_trig = pos.is_some_and(|pt| trigger_rect.is_some_and(|tr| tr.contains(pt)));
        (clicked, in_pop, in_trig)
    });
    let dismiss = popover_outside_click_dismiss(
        opened_frame,
        now_frame,
        primary_clicked,
        click_inside_popup,
        click_inside_trigger,
    );
    if dismiss {
        ctx.data_mut(|d| d.remove_temp::<u64>(guard_id));
    }
    dismiss
}

/// Clears a popover's same-frame open guard when closed via button/Escape/action.
pub fn clear_popover_guard(ctx: &egui::Context, guard_id: egui::Id) {
    ctx.data_mut(|d| d.remove_temp::<u64>(guard_id));
}

/// Clamps a popup top-left position inside `bounds` with an `8px` edge margin.
#[must_use]
pub fn clamp_popup_pos(pos: egui::Pos2, popup_size: egui::Vec2, bounds: egui::Rect) -> egui::Pos2 {
    let max_x = (bounds.right() - popup_size.x - 8.0).max(bounds.left() + 8.0);
    let max_y = (bounds.bottom() - popup_size.y - 8.0).max(bounds.top() + 8.0);
    egui::pos2(
        pos.x.clamp(bounds.left() + 8.0, max_x).round(),
        pos.y.clamp(bounds.top() + 8.0, max_y).round(),
    )
}

/// Actions emitted by the sidebar and viewport to mutate `BrowserState` / `UiConfig` / `AdblockEngine`.
#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    Back,
    Forward,
    Reload,
    ToggleSidebar,
    ToggleLayoutLock,
    SetSidebarWidth(u16),
    NavigateUrl(String),
    ActivateEssential(usize),
    SwitchWorkspace(WorkspaceId),
    CreateWorkspace(String),
    CloseWorkspace(WorkspaceId),
    ToggleWorkspaceDiscardExempt(WorkspaceId),
    ExportSession,
    ImportSession,
    NewTab,
    NewWindow,
    NewIncognitoWindow,
    ReopenClosedTab,
    ActivateTab(TabId),
    CloseTab(TabId),
    ReorderTab {
        tab_id: TabId,
        target_index: usize,
    },
    PinEssential(TabId),
    UnpinEssential(TabId),
    DuplicateTab(TabId),
    ToggleMuteTab(TabId),
    ToggleMediaPlayPause(TabId),
    OpenInternal {
        url: &'static str,
        title: &'static str,
    },
    OpenFind,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleFullscreen,
    MinimizeWindow,
    ToggleMaximizeWindow,
    DragWindow,
    Quit,
    ToggleSiteBlocking,
    UpdateSiteShields {
        host: String,
        shields: crate::config::SiteShields,
        reload: bool,
    },
    ToggleShieldsAdvanced,
    ToggleAdblockDefault,
    ToggleCosmeticFiltering,
    UpdateFilterListsNow,
    ToggleBookmarksBar,
    ToggleBookmarksPanel,
    ToggleAutoUpdate,
    SetBookmarksBarMode(BookmarksBarMode),
    ToggleHomeButton,
    ToggleShowSidebarButton,
    GoHome,
    ToggleAutocompleteEnabled,
    ToggleAutocompleteHistory,
    ToggleAutocompleteBookmarks,
    ToggleAutocompleteOpenTabs,
    ToggleAlwaysShowFullUrls,
    ToggleWideAddressBar,
    SetPreferredLanguage(String),
    SetOzonePlatform(OzonePlatform),
    ToggleBackgroundThrottling,
    LoadUnpackedExtension(String),
    InstallWebstoreExtension(String),
    PickExtensionFolder,
    RemoveUnpackedExtension(String),
    TogglePinExtension(String),
    ToggleEnableExtension(String),
    TriggerExtensionAction(String),
    OpenExtensionPopup {
        popup_url: String,
        anchor_pos: (i32, i32),
    },
    SetMemorySaverMode(crate::config::MemorySaverMode),
    TogglePreloadPages,
    SetCpuPerfTierOverride(crate::config::CpuPerfTierOverride),
    ToggleTabLayout,
    SetTabLayout(TabLayout),
    SetWindowControlsPosition(crate::config::WindowControlsPosition),
    SetWindowControlsStyle(crate::config::WindowControlsStyle),
    ToggleBookmarkCurrent,
    ToggleBookmarkPinned(String),
    ToggleBookmarkIconOnly(String),
    SetTheme(ThemeMode),
    SetAccent(AccentPreset),
    SetCustomAccentHex(String),
    SetRoundingScale(u8),
    SetChromeOpacity(u8),
    SetUiFontFamily(crate::config::UiFontFamily),
    SetUiFontSize(u8),
    SetUiScale(f32),
    SetUiDensity(crate::config::UiDensity),
    ToggleParallelDownloads,
    SetProxyMode(crate::config::ProxyMode),
    SetProxyAddress(String),
    ResetAppearanceDefaults,
    SetGradientTheme(GradientTheme),
    ToggleAdaptiveGradient,
    UpdateCustomGradient(crate::config::CustomGradient),
    LoadFirefoxTheme(String),
    ClearFirefoxTheme,
    SetDefaultZoom(i32),
    #[allow(dead_code)]
    ToggleCompactMode,
    ToggleWindowBlur,
    SetStartupBehavior(StartupBehavior),
    SetStartupUrl(String),
    SetSearchEngine(SearchEngine),
    SetCustomSearchUrl(String),
    ToggleSearchSuggestions,
    #[allow(dead_code)]
    SetLruLimit(usize),
    ToggleMemorySaver,
    #[allow(dead_code)]
    SetAutoDiscardMinutes(u32),
    ToggleDoNotTrack,
    ToggleHttpsFirst,
    ToggleStrictSiteIsolation,
    SetDownloadDir(String),
    ToggleHardwareAccel,
    ToggleExperimentalWebgpu,
    ResetAllSettings,
    EditEssential {
        index: usize,
        title: String,
        url: String,
    },
    RemoveEssential(usize),
    ClearSiteCookiesAndReload(String),
    ClearBrowsingDataSelective {
        history: bool,
        bookmarks: bool,
        downloads: bool,
        favicons: bool,
        cef_cache: bool,
        time_range: crate::storage::ClearDataTimeRange,
    },
    #[allow(dead_code)]
    DiscardIdleNow,
    DiscardTab(TabId),
    ToggleTabProtect(TabId),
    AddBookmark {
        title: String,
        url: String,
    },
    AddBookmarkToFolder {
        title: String,
        url: String,
        folder: Option<String>,
    },
    CreateBookmarkFolder {
        path: String,
    },
    RenameBookmarkFolder {
        old_path: String,
        new_name: String,
    },
    DeleteBookmarkFolder(String),
    ReorderBookmark {
        url: String,
        target_index: usize,
    },
    MoveBookmarkToFolder {
        url: String,
        folder: Option<String>,
    },
    MoveBookmarkToRootAt {
        url: String,
        target_index: usize,
    },
    OpenFolderInNewTabs(String),
    OpenBookmarkBackground(String),
    UpdateBookmark {
        original_url: String,
        title: String,
        url: String,
        pinned_to_bar: bool,
    },
    RemoveBookmark(String),
    OpenNewTabWithUrl(String),
    RemoveDownload(u32),
    DownloadPause(u32),
    DownloadResume(u32),
    DownloadCancel(u32),
    ToggleAskWhereToSave,
    RespondPermissionPrompt {
        id: u64,
        allow: bool,
        remember: bool,
    },
    RevokeSitePermission {
        origin: String,
        key: String,
    },
    SetSitePermission {
        origin: String,
        key: String,
        decision: crate::config::PermissionDecision,
    },
    CloseTabsToRight(TabId),
    CloseOtherTabs(TabId),
    SavePage,
    ClearAllSitePermissions,
    CheckAppUpdate,
    CheckCefUpdate,
    CheckAllUpdates,
    CompleteOnboarding,
    SetNewTabBgPath(String),
    SetNewTabBgDim(u8),
    PickNewTabBgImage,
    AddSticker,
    RemoveSticker(usize),
    UpdateSticker {
        index: usize,
        sticker: crate::config::ChromeSticker,
        persist: bool,
    },
    PersistSettings,
    RespondJsDialog {
        id: u64,
        accept: bool,
        input: String,
    },
    RespondCertError {
        id: u64,
        proceed: bool,
    },
    RespondAuthPrompt {
        id: u64,
        username: String,
        password: String,
        submit: bool,
    },
    ReloadCrashedTab(TabId),
    PrintPage,
    SaveAsPdf,
    CreateQrCode(String),
    TranslateSelection(String),
    TranslatePage(String),
    LaunchInvadersEasterEgg,
    ActivateSplitView {
        secondary_tab: TabId,
        side: crate::session::SplitDropSide,
    },
    #[allow(dead_code)]
    CloseSplitView,
    ReorderBookmarkFolder {
        from: String,
        to: String,
    },
    OpenCurrentInMpv,
    ImportBookmarksHtml,
    ExportBookmarksHtml,
    ImportPasswordsCsv,
    DeleteSavedCredential(usize),
    CopySavedCredentialUsername(usize),
    CopySavedCredentialPassword(usize),
    AddCustomAdblockRule(String),
    RemoveCustomAdblockRule(usize),
    EncryptVault(String),
    UnlockVault(String),
    LockVault,
    AddAdblockExtraList(String),
    RemoveAdblockExtraList(usize),
    SetVaultAutoLockMinutes(u32),
    ExportEncryptedBackup(String),
    ImportEncryptedBackup(String),
    ToggleScratchpad,
    ReopenClosedTabAt(usize),
    ResetSiteZoom(String),
    OpenGlance {
        title: String,
        url: String,
    },
    ToggleMod(String),
    ConfirmExternalProtocol {
        url: String,
        allow: bool,
    },
    ContextSaveImage(String),
    ContextInspect,
    OpenDownloadFile(PathBuf),
    OpenDownloadFolder(PathBuf),
    CreateProfile {
        name: String,
        color_hex: String,
    },
    RenameProfile {
        id: String,
        name: String,
    },
    DeleteProfile(String),
    SwitchProfile(String),
    ClearHistory,
    RemoveHistoryEntries(Vec<usize>),
    ClearDownloads,
    FindQueryChanged,
    FindNext,
    FindPrev,
    FindClose,
    ContextOpenLink(String),
    ContextCopyText(String),
    ContextCut,
    ContextCopySelection,
    ContextPaste,
    ContextSelectAll,
    ContextBookmarkPage,
    RefreshBrowserProfiles,
    ImportFromBrowser {
        profile_idx: usize,
        bookmarks: bool,
        history: bool,
        tabs: bool,
        cookies: bool,
        passwords: bool,
    },
}
