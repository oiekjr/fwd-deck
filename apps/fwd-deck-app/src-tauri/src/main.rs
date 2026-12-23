use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    env,
    ffi::{OsStr, OsString},
    fs,
    future::Future,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use fwd_deck_core::{
    ConfigEditError, ConfigLoadError, ConfigPaths, ConfigSource, ConfigSourceKind, EffectiveConfig,
    ProcessState, ResolvedTimeoutConfig, ResolvedTunnelConfig, SshImportWarning, StartedTunnel,
    StoppedTunnel, TimeoutConfig, TunnelConfig, TunnelConfigOverride, TunnelRuntimeError,
    TunnelRuntimeStatus, ValidationReport, add_tunnel_to_config_file, add_tunnels_to_config_file,
    default_global_config_path, default_local_config_path, default_state_file_path,
    format_path_for_display, load_effective_config, normalize_runtime_source_path,
    parse_ssh_command, remove_tunnel_and_override_from_config_files,
    remove_tunnel_override_from_config_file, runtime_id_for_resolved_tunnel,
    start_tunnels as start_tunnels_core, start_tunnels_with_progress,
    stop_tunnels_with_progress as stop_tunnels_with_progress_core, tag_is_valid, tunnel_runtime_id,
    tunnel_runtime_id_from_normalized_source_path, tunnel_statuses,
    tunnel_statuses_for_state_files, update_tunnel_and_override_name_in_config_files,
    upsert_tunnel_override_in_config_file, validate_config,
};
#[cfg(target_os = "macos")]
use objc2::MainThreadMarker;
#[cfg(target_os = "macos")]
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle, NSApp,
    NSControlStateValueOn, NSImage,
};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSData, NSProcessInfo, NSString};
use serde::{Deserialize, Deserializer, Serialize};
#[cfg(target_os = "macos")]
use tauri::menu::AboutMetadata;
use tauri::{
    Emitter, Manager,
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{TrayIcon, TrayIconBuilder},
};
#[cfg(any(not(target_os = "macos"), test))]
use tauri_plugin_dialog::MessageDialogResult;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use thiserror::Error;

const APP_PREFERENCES_FILE_NAME: &str = "preferences.toml";
const APP_PREFERENCES_VERSION: u32 = 8;
const WORKSPACE_HISTORY_LIMIT: usize = 10;
const WORKSPACE_STATES_DIR: &str = "workspace-states";
const STATE_FILE_NAME: &str = "state.toml";
const START_TUNNELS_PARALLELISM: usize = 4;
const BACKGROUND_COMMAND_QUEUE_CAPACITY: usize = 64;
const BACKGROUND_COMMAND_QUITTING: &str = "終了確認中のため操作を開始できません";
const AUTO_RECOVER_INTERVAL_SECONDS: u64 = 5;
const AUTO_RECOVER_CONFIRMATION_SECONDS: u64 = 10;
const AUTO_RECOVER_FIRST_BACKOFF_SECONDS: u64 = 5;
const AUTO_RECOVER_SECOND_BACKOFF_SECONDS: u64 = 30;
const AUTO_RECOVER_MAX_BACKOFF_SECONDS: u64 = 300;
const AUTO_RECOVER_SYSTEM_FAILURE_ID: &str = "auto-recover";
const OPERATION_PROGRESS_EVENT: &str = "operation-progress";
const TRAY_OPERATION_RESULT_EVENT: &str = "tray-operation-result";
const OPEN_SETTINGS_EVENT: &str = "open-settings";
const MAIN_WINDOW_LABEL: &str = "main";
const APP_MENU_SETTINGS: &str = "app-settings";
const APP_MENU_QUIT: &str = "app-quit";
const TRAY_ID: &str = "main-tray";
const TRAY_ICON_IDLE_BYTES: &[u8] = include_bytes!("../icons/tray-idle-template.png");
const TRAY_ICON_ACTIVE_BYTES: &[u8] = include_bytes!("../icons/tray-active-template.png");
const EXAMPLE_GLOBAL_CONFIG_CONTENT: &str = include_str!("../../../../fwd-deck.example.toml");
const TRAY_MENU_SHOW: &str = "tray-show";
const TRAY_MENU_HIDE: &str = "tray-hide";
const TRAY_MENU_SETTINGS: &str = "tray-settings";
const TRAY_MENU_HIDE_DOCK_WHEN_HIDDEN: &str = "tray-hide-dock-when-hidden";
const TRAY_MENU_REFRESH: &str = "tray-refresh";
const TRAY_MENU_QUIT: &str = "tray-quit";
const TRAY_MENU_CURRENT_WORKSPACE: &str = "tray-current-workspace";
const TRAY_MENU_WORKSPACE_BROWSE: &str = "tray-workspace-browse";
const TRAY_LABEL_FAVORITES: &str = "Favorites";
const TRAY_LABEL_LOCAL_TUNNELS: &str = "Local Tunnels";
const TRAY_LABEL_WORKSPACES: &str = "Workspaces";
const TRAY_LABEL_GLOBAL_TUNNELS: &str = "Global Tunnels";
const TRAY_LABEL_REFRESH_STATUS: &str = "Refresh Status";
const TRAY_LABEL_SETTINGS: &str = "Settings...";
const TRAY_LABEL_OPEN: &str = "Open Fwd Deck";
const TRAY_LABEL_QUIT: &str = "Quit";
const TRAY_MENU_NO_FAVORITE_TUNNELS: &str = "tray-no-favorite-tunnels";
const TRAY_MENU_NO_GLOBAL_TUNNELS: &str = "tray-no-global-tunnels";
const TRAY_MENU_NO_LOCAL_TUNNELS: &str = "tray-no-local-tunnels";
const TRAY_MENU_INVALID_GLOBAL_CONFIG: &str = "tray-invalid-global-config";
const TRAY_MENU_INVALID_LOCAL_CONFIG: &str = "tray-invalid-local-config";
const TRAY_MENU_GLOBAL_START_ALL: &str = "tray-global-start-all";
const TRAY_MENU_GLOBAL_STOP_ALL: &str = "tray-global-stop-all";
const TRAY_MENU_LOCAL_START_ALL: &str = "tray-local-start-all";
const TRAY_MENU_LOCAL_STOP_ALL: &str = "tray-local-stop-all";
const TRAY_GLOBAL_TUNNEL_ITEM_PREFIX: &str = "tray-global-tunnel-";
const TRAY_LOCAL_TUNNEL_ITEM_PREFIX: &str = "tray-local-tunnel-";
const TRAY_FAVORITE_TUNNEL_ITEM_PREFIX: &str = "tray-favorite-tunnel-";
const TRAY_WORKSPACE_ITEM_PREFIX: &str = "tray-workspace-";
const TRAY_OPERATION_ID: &str = "tray";
const APP_DISPLAY_NAME: &str = "Fwd Deck";
const QUIT_DIALOG_TITLE: &str = "Fwd Deck を終了";
const QUIT_DIALOG_STOP_LABEL: &str = "停止して終了";
const QUIT_DIALOG_KEEP_LABEL: &str = "停止せず終了";
const QUIT_DIALOG_CANCEL_LABEL: &str = "キャンセル";
#[cfg(target_os = "macos")]
const QUIT_DIALOG_SUPPRESSION_LABEL: &str = "次回から確認しない";
const QUIT_ERROR_TITLE: &str = "ポートフォワーディングを停止できませんでした";
const QUIT_PREFERENCE_ERROR_TITLE: &str = "終了時確認設定を保存できませんでした";
const QUIT_STALE_CLEANUP_ERROR_TITLE: &str = "stale 状態を削除できませんでした";
const CLI_INSTALL_LINK_PATH: &str = "/usr/local/bin/fwd-deck";
const HOMEBREW_CLI_PATHS: [&str; 2] = ["/opt/homebrew/bin/fwd-deck", "/usr/local/bin/fwd-deck"];
const CLI_INTEGRATION_INSTALLED_MESSAGE: &str = "Terminal から fwd-deck を実行できます";
const FWD_DECK_APP_OPEN_WORKSPACE_ARG: &str = "--fwd-deck-open-workspace";

/// Tauri アプリを起動する
fn main() -> ExitCode {
    if should_run_cli_from_env() {
        return fwd_deck_cli::run_from_env();
    }

    set_runtime_application_name();

    let commands = BackgroundCommandState::default();
    let quit_state = commands.quit_state.clone();
    let pending_workspace_open =
        workspace_open_request_payload_from_args(std::env::args_os().skip(1));
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(
            handle_single_instance_launch,
        ))
        .plugin(tauri_plugin_dialog::init())
        .manage(OperationLockState::default())
        .manage(commands)
        .manage(AutoRecoverState::default())
        .manage(DashboardConfigCacheState::default())
        .manage(DashboardPollState::default())
        .manage(TrayState::default())
        .menu(build_app_menu)
        .on_menu_event(handle_app_menu_event)
        .setup(|app| {
            set_runtime_dock_icon();
            initialize_tray(app.handle())
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error>)?;
            start_auto_recover_worker(app.handle().clone());
            Ok(())
        })
        .invoke_handler(handle_app_invoke)
        .build(tauri::generate_context!())
        .expect("error while running Fwd Deck application");

    if let Some(payload) = pending_workspace_open {
        handle_workspace_open_request(app.handle(), payload);
    }

    app.run(move |app, event| {
        handle_quit_confirmation_event(app, event, quit_state.clone());
    });

    ExitCode::SUCCESS
}

/// IPC の受信時に実行順を確定し、同期 command の応答まで共通キューで処理する
fn handle_app_invoke(invoke: tauri::ipc::Invoke) -> bool {
    let app = invoke.message.webview().app_handle().clone();
    let resolver = invoke.resolver.clone();
    let result = run_app_command(app, move |app| {
        let resolver = invoke.resolver.clone();
        let command = invoke.message.command().to_owned();
        // 手動操作や再読み込みの後は画面側が保持する表示と再同期する。
        if command != "poll_dashboard" {
            app.state::<DashboardPollState>()
                .0
                .lock()
                .expect("dashboard poll state should not be poisoned")
                .take();
        }

        // command を async にすると、ハンドラーの復帰時点で次の要求が実行される
        let handler: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![
            load_dashboard,
            poll_dashboard,
            switch_workspace,
            start_tunnels,
            stop_tunnels,
            add_tunnel_entry,
            add_tunnel_entries,
            parse_ssh_import_command,
            duplicate_tunnel_entry,
            update_tunnel_entry,
            remove_tunnel_entry,
            remove_tunnel_override_entry,
            set_tunnel_favorite,
            set_tunnel_auto_recover,
            remove_workspace_history_entry,
            load_version_status,
            load_cli_integration,
            install_cli_integration,
            remove_cli_integration,
            refresh_tray_menu
        ];
        if !handler(invoke) {
            resolver.reject(format!("Command {command} not found"));
        }
        Ok(())
    });

    tauri::async_runtime::spawn(async move {
        if let Err(error) = result.await {
            resolver.reject(error);
        }
    });

    true
}

/// 実行環境から CLI 起動として扱うかを判定する
#[cfg(target_os = "macos")]
fn should_run_cli_from_env() -> bool {
    use std::io::IsTerminal as _;

    let mut args = std::env::args_os();
    let argv0 = args.next().map(PathBuf::from);
    let cli_args = args.collect::<Vec<_>>();
    let current_exe = std::env::current_exe().ok();

    should_run_cli_mode(
        argv0.as_deref(),
        current_exe.as_deref(),
        &cli_args,
        std::io::stdout().is_terminal(),
    )
}

/// macOS 以外では GUI binary を CLI として扱わない
#[cfg(not(target_os = "macos"))]
fn should_run_cli_from_env() -> bool {
    false
}

/// macOS の起動文脈から CLI mode を判定する
#[cfg(any(test, target_os = "macos"))]
fn should_run_cli_mode(
    argv0: Option<&Path>,
    current_exe: Option<&Path>,
    args: &[OsString],
    stdout_is_terminal: bool,
) -> bool {
    if args_have_explicit_cli_arguments(args) {
        return true;
    }

    if !stdout_is_terminal {
        return false;
    }

    let Some(current_exe) = current_exe else {
        return false;
    };

    if !is_app_bundle_executable_path(current_exe) {
        return false;
    }

    argv0.is_some_and(|path| !is_app_bundle_executable_path(path))
}

/// Finder 起動時に付与される macOS process serial 引数かを判定する
#[cfg(any(test, target_os = "macos"))]
fn is_macos_process_serial_arg(arg: &std::ffi::OsStr) -> bool {
    arg.to_string_lossy().starts_with("-psn_")
}

/// アプリ内部引数以外の CLI 引数が含まれるかを判定する
#[cfg(any(test, target_os = "macos"))]
fn args_have_explicit_cli_arguments(args: &[OsString]) -> bool {
    let mut index = 0;

    while index < args.len() {
        let arg = args[index].as_os_str();

        if is_macos_process_serial_arg(arg) {
            index += 1;
            continue;
        }

        if is_open_workspace_arg(arg) {
            index += 2;
            continue;
        }

        return true;
    }

    false
}

/// Workspace open 用のアプリ内部引数かを判定する
fn is_open_workspace_arg(arg: &OsStr) -> bool {
    arg == OsStr::new(FWD_DECK_APP_OPEN_WORKSPACE_ARG)
}

/// パスが app bundle 内の実行ファイルを指すかを判定する
#[cfg(any(test, target_os = "macos"))]
fn is_app_bundle_executable_path(path: &Path) -> bool {
    path.to_string_lossy().contains(".app/Contents/MacOS/")
}

/// 開発実行時の macOS 表示名を設定する
#[cfg(target_os = "macos")]
fn set_runtime_application_name() {
    NSProcessInfo::processInfo().setProcessName(&NSString::from_str(APP_DISPLAY_NAME));
}

/// 開発実行時の macOS 表示名を設定する
#[cfg(not(target_os = "macos"))]
fn set_runtime_application_name() {}

/// start / stop 操作の同時実行を防ぐ状態を保持する
#[derive(Debug, Default)]
struct OperationLockState(Mutex<()>);

/// 画面、メニュー、終了処理の受け付け順を共有する
#[derive(Clone)]
struct BackgroundCommandState {
    sender: tauri::async_runtime::Sender<BackgroundCommand>,
    quit_state: QuitConfirmationStateHandle,
}

/// 共通キューが順番に実行する同期処理を表現する
type BackgroundCommand = Box<dyn FnOnce() + Send>;

impl Default for BackgroundCommandState {
    /// 待機中はスレッドを占有しない上限付き実行キューを初期化する
    fn default() -> Self {
        let (sender, mut receiver) =
            tauri::async_runtime::channel::<BackgroundCommand>(BACKGROUND_COMMAND_QUEUE_CAPACITY);

        tauri::async_runtime::spawn(async move {
            while let Some(command) = receiver.recv().await {
                // 呼び出し元の中断や処理の panic によって後続の順序を崩さない
                let _ = tauri::async_runtime::spawn_blocking(command).await;
            }
        });

        Self {
            sender,
            quit_state: QuitConfirmationStateHandle::default(),
        }
    }
}

impl BackgroundCommandState {
    /// Future の poll を待たずに通常操作を受け付ける
    fn run<T, F>(
        &self,
        command: F,
    ) -> impl Future<Output = Result<T, String>> + Send + 'static + use<T, F>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, AppError> + Send + 'static,
    {
        self.enqueue(command, false)
    }

    /// 終了確認中も終了対象の収集処理を受け付ける
    fn run_quit<T, F>(
        &self,
        command: F,
    ) -> impl Future<Output = Result<T, String>> + Send + 'static + use<T, F>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, AppError> + Send + 'static,
    {
        self.enqueue(command, true)
    }

    /// 終了状態の確認とキューへの投入を同じ排他区間で行う
    fn enqueue<T, F>(
        &self,
        command: F,
        allow_quitting: bool,
    ) -> impl Future<Output = Result<T, String>> + Send + 'static + use<T, F>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, AppError> + Send + 'static,
    {
        let (sender, mut receiver) = tauri::async_runtime::channel(1);
        let submitted = {
            let quit_state = self
                .quit_state
                .0
                .lock()
                .expect("quit confirmation state should not be poisoned");

            if !allow_quitting && *quit_state != QuitConfirmationState::Idle {
                Err(BACKGROUND_COMMAND_QUITTING.to_owned())
            } else {
                self.sender
                    .try_send(Box::new(move || {
                        let _ = sender.try_send(command_result(command()));
                    }))
                    .map_err(|_| {
                        "操作の待機キューが利用できません。少し待って再試行してください".to_owned()
                    })
            }
        };

        async move {
            submitted?;
            receiver
                .recv()
                .await
                .ok_or_else(|| "バックグラウンド処理を完了できませんでした".to_owned())?
        }
    }
}

/// 自動復旧 worker の実行状態を保持する
#[derive(Debug, Default)]
struct AutoRecoverState(Mutex<AutoRecoverWorkerState>);

/// ダッシュボード用の設定読込結果を保持する
#[derive(Debug, Default)]
struct DashboardConfigCacheState(Mutex<Option<DashboardConfigCache>>);

/// トレイアイコンと動的メニュー操作を保持する
#[derive(Default)]
struct TrayState {
    icon: Mutex<Option<TrayIcon>>,
    icon_kind: Mutex<Option<TrayIconKind>>,
    tunnel_actions: Mutex<HashMap<String, TrayTunnelAction>>,
    workspace_actions: Mutex<HashMap<String, TrayWorkspaceAction>>,
    tunnel_items: Mutex<HashMap<String, TrayTunnelMenuItemHandle>>,
    bulk_items: Mutex<HashMap<String, TrayBulkMenuItemHandle>>,
    favorite_submenu: Mutex<Option<Submenu<tauri::Wry>>>,
    favorite_refresh_sequence: AtomicU64,
    menu_revision: AtomicU64,
}

impl TrayState {
    /// トレイアイコンを保存する
    fn set_icon(&self, icon: TrayIcon) {
        *self
            .icon
            .lock()
            .expect("tray icon state should not be poisoned") = Some(icon);
    }

    /// トレイアイコンを取得する
    fn icon(&self) -> Option<TrayIcon> {
        self.icon
            .lock()
            .expect("tray icon state should not be poisoned")
            .clone()
    }

    /// トレイアイコン種別を保存する
    fn set_icon_kind(&self, icon_kind: TrayIconKind) {
        *self
            .icon_kind
            .lock()
            .expect("tray icon kind state should not be poisoned") = Some(icon_kind);
    }

    /// トレイアイコン種別を取得する
    fn icon_kind(&self) -> Option<TrayIconKind> {
        *self
            .icon_kind
            .lock()
            .expect("tray icon kind state should not be poisoned")
    }

    /// トレイメニューの動的操作を差し替える
    fn set_tunnel_actions(&self, tunnel_actions: HashMap<String, TrayTunnelAction>) {
        *self
            .tunnel_actions
            .lock()
            .expect("tray action state should not be poisoned") = tunnel_actions;
    }

    /// トレイメニューの動的操作を差し替える
    fn set_actions(&self, actions: TrayMenuActions) {
        self.set_tunnel_actions(actions.tunnel_actions);
        *self
            .workspace_actions
            .lock()
            .expect("tray workspace action state should not be poisoned") =
            actions.workspace_actions;
    }

    /// トレイメニューの動的項目ハンドルを差し替える
    fn set_item_handles(&self, item_handles: TrayMenuItemHandles) {
        *self
            .tunnel_items
            .lock()
            .expect("tray item state should not be poisoned") = item_handles.tunnel_items;
        *self
            .bulk_items
            .lock()
            .expect("tray bulk item state should not be poisoned") = item_handles.bulk_items;
        *self
            .favorite_submenu
            .lock()
            .expect("tray submenu state should not be poisoned") = item_handles.favorite_submenu;
    }

    /// Favorites メニュー更新の世代を進める
    fn next_favorite_refresh_sequence(&self) -> u64 {
        self.favorite_refresh_sequence
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    /// Favorites メニュー更新の世代が最新か判定する
    fn favorite_refresh_sequence_is_latest(&self, sequence: u64) -> bool {
        self.favorite_refresh_sequence.load(Ordering::Relaxed) == sequence
    }

    /// 既存のトンネル項目へ状態を反映する
    fn update_tunnel_items_in_place(
        &self,
        items: &[TrayTunnelMenuItem],
        bulk_items: &[TrayBulkMenuItem],
    ) -> Result<TrayInPlaceMenuUpdate, AppError> {
        let mut item_handles = self
            .tunnel_items
            .lock()
            .expect("tray item state should not be poisoned");
        let item_ids = item_handles.keys().cloned().collect();

        if tray_in_place_menu_update(item_ids, items) == TrayInPlaceMenuUpdate::RebuildRequired {
            return Ok(TrayInPlaceMenuUpdate::RebuildRequired);
        }

        let mut bulk_item_handles = self
            .bulk_items
            .lock()
            .expect("tray bulk item state should not be poisoned");
        let bulk_item_ids = bulk_item_handles.keys().cloned().collect();

        if tray_in_place_bulk_menu_update(bulk_item_ids, bulk_items)
            == TrayInPlaceMenuUpdate::RebuildRequired
        {
            return Ok(TrayInPlaceMenuUpdate::RebuildRequired);
        }

        for item in items {
            if let Some(cached) = item_handles.get_mut(&item.menu_id) {
                // チェック状態はクリック時に OS 側でも変わるため、毎回取得する
                let current = TrayTunnelMenuItemDisplayState {
                    label: cached.label.clone(),
                    enabled: cached.enabled,
                    checked: cached.handle.is_checked()?,
                };
                let changes = tray_tunnel_menu_item_changes(&current, item);

                if changes.label_changed {
                    cached.handle.set_text(&item.label)?;
                    cached.label.clone_from(&item.label);
                }

                if changes.enabled_changed {
                    cached.handle.set_enabled(item.enabled)?;
                    cached.enabled = item.enabled;
                }

                if changes.checked_changed {
                    cached.handle.set_checked(item.checked)?;
                }
            }
        }

        for item in bulk_items {
            if let Some(cached) = bulk_item_handles.get_mut(&item.menu_id)
                && tray_bulk_menu_item_enabled_changed(cached.enabled, item)
            {
                cached.handle.set_enabled(item.enabled)?;
                cached.enabled = item.enabled;
            }
        }

        self.upsert_tunnel_actions(items);

        Ok(TrayInPlaceMenuUpdate::Apply)
    }

    /// Favorites サブメニューのトンネル項目だけを差し替える
    fn replace_favorite_tunnel_items_in_place(
        &self,
        app: &tauri::AppHandle,
        items: Vec<TrayTunnelMenuItem>,
    ) -> Result<TrayInPlaceMenuUpdate, AppError> {
        let submenu = self
            .favorite_submenu
            .lock()
            .expect("tray submenu state should not be poisoned")
            .clone();
        let Some(submenu) = submenu else {
            return Ok(TrayInPlaceMenuUpdate::RebuildRequired);
        };

        remove_submenu_items(&submenu)?;
        let mut next_item_handles = HashMap::new();
        let mut next_actions = HashMap::new();

        if items.is_empty() {
            let empty = MenuItem::with_id(
                app,
                TRAY_MENU_NO_FAVORITE_TUNNELS,
                "No favorite tunnels",
                false,
                None::<&str>,
            )?;
            submenu.append(&empty)?;
        } else {
            for item in items {
                let label = item.label.clone();
                let menu_item = CheckMenuItem::with_id(
                    app,
                    item.menu_id.clone(),
                    item.label,
                    item.enabled,
                    item.checked,
                    None::<&str>,
                )?;
                next_actions.insert(item.menu_id.clone(), item.action);
                next_item_handles.insert(
                    item.menu_id,
                    TrayTunnelMenuItemHandle {
                        handle: menu_item.clone(),
                        label,
                        enabled: item.enabled,
                    },
                );
                submenu.append(&menu_item)?;
            }
        }

        self.replace_tunnel_item_handles_by_prefix(
            TRAY_FAVORITE_TUNNEL_ITEM_PREFIX,
            next_item_handles,
        );
        self.replace_tunnel_actions_by_prefix(TRAY_FAVORITE_TUNNEL_ITEM_PREFIX, next_actions);

        Ok(TrayInPlaceMenuUpdate::Apply)
    }

    /// 指定 prefix のトンネル項目ハンドルを差し替える
    fn replace_tunnel_item_handles_by_prefix(
        &self,
        menu_id_prefix: &str,
        next_item_handles: HashMap<String, TrayTunnelMenuItemHandle>,
    ) {
        let mut item_handles = self
            .tunnel_items
            .lock()
            .expect("tray item state should not be poisoned");

        item_handles.retain(|menu_id, _| !menu_id.starts_with(menu_id_prefix));
        item_handles.extend(next_item_handles);
    }

    /// 指定 prefix のトレイ操作を差し替える
    fn replace_tunnel_actions_by_prefix(
        &self,
        menu_id_prefix: &str,
        next_actions: HashMap<String, TrayTunnelAction>,
    ) {
        let mut actions = self
            .tunnel_actions
            .lock()
            .expect("tray action state should not be poisoned");

        actions.retain(|menu_id, _| !menu_id.starts_with(menu_id_prefix));
        actions.extend(next_actions);
    }

    /// 既存のトレイ操作へ指定項目の操作だけを反映する
    fn upsert_tunnel_actions(&self, items: &[TrayTunnelMenuItem]) {
        let mut actions = self
            .tunnel_actions
            .lock()
            .expect("tray action state should not be poisoned");

        for item in items {
            if actions.get(&item.menu_id) != Some(&item.action) {
                actions.insert(item.menu_id.clone(), item.action.clone());
            }
        }
    }

    /// トレイメニュー ID に対応する操作を取得する
    fn tunnel_action(&self, menu_id: &str) -> Option<TrayTunnelAction> {
        self.tunnel_actions
            .lock()
            .expect("tray action state should not be poisoned")
            .get(menu_id)
            .cloned()
    }

    /// トレイメニュー ID に対応するワークスペース操作を取得する
    fn workspace_action(&self, menu_id: &str) -> Option<TrayWorkspaceAction> {
        self.workspace_actions
            .lock()
            .expect("tray workspace action state should not be poisoned")
            .get(menu_id)
            .cloned()
    }
}

/// トレイから実行するトンネル操作を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayTunnelAction {
    id: String,
    runtime_id: Option<String>,
    runtime_scope: Option<RuntimeScope>,
    operation: TrayTunnelOperation,
}

/// トレイから実行する start / stop を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayTunnelOperation {
    Start { source_kind: ConfigSourceKind },
    Stop,
    StartAll { source_kind: ConfigSourceKind },
    StopAll { source_kind: ConfigSourceKind },
}

/// トレイメニューへ表示するトンネル項目を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayTunnelMenuItem {
    menu_id: String,
    label: String,
    checked: bool,
    enabled: bool,
    action: TrayTunnelAction,
}

/// 適用済みトレイトンネル項目の表示値を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayTunnelMenuItemDisplayState {
    label: String,
    checked: bool,
    enabled: bool,
}

/// トレイメニューへ表示する一括操作項目を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayBulkMenuItem {
    menu_id: String,
    enabled: bool,
}

/// トレイメニューの動的操作対応表を表現する
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct TrayMenuActions {
    tunnel_actions: HashMap<String, TrayTunnelAction>,
    workspace_actions: HashMap<String, TrayWorkspaceAction>,
}

/// トレイメニューの動的項目ハンドルを保持する
#[derive(Clone, Default)]
struct TrayMenuItemHandles {
    tunnel_items: HashMap<String, TrayTunnelMenuItemHandle>,
    bulk_items: HashMap<String, TrayBulkMenuItemHandle>,
    favorite_submenu: Option<Submenu<tauri::Wry>>,
}

/// アプリが設定したラベルと有効状態を項目ハンドルと共に保持する
#[derive(Clone)]
struct TrayTunnelMenuItemHandle {
    handle: CheckMenuItem<tauri::Wry>,
    label: String,
    enabled: bool,
}

/// 一括操作項目の適用済み有効状態をハンドルと共に保持する
#[derive(Clone)]
struct TrayBulkMenuItemHandle {
    handle: MenuItem<tauri::Wry>,
    enabled: bool,
}

/// トレイ項目ラベルへ設定スコープを含めるかを表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayTunnelLabelStyle {
    WithSource,
    NameOnly,
}

/// スコープ別一括操作の有効状態を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrayScopeBulkState {
    start_enabled: bool,
    stop_enabled: bool,
}

/// トレイアイコンへ反映する接続状態を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayIconKind {
    Idle,
    Active,
}

/// トレイメニューのインプレース更新可否を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayInPlaceMenuUpdate {
    Apply,
    RebuildRequired,
}

/// トレイトンネル項目で更新が必要な表示フィールドを表現する
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TrayTunnelMenuItemChanges {
    label_changed: bool,
    enabled_changed: bool,
    checked_changed: bool,
}

/// トレイから実行するワークスペース操作を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayWorkspaceAction {
    workspace_path: PathBuf,
}

/// トレイメニューへ表示するワークスペース項目を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayWorkspaceMenuItem {
    menu_id: String,
    label: String,
    checked: bool,
    enabled: bool,
    action: Option<TrayWorkspaceAction>,
}

/// トレイメニュー生成に必要な表示モデルを保持する
#[derive(Debug, Clone)]
struct TrayMenuModel {
    global_tunnel_items: Vec<TrayTunnelMenuItem>,
    local_tunnel_items: Vec<TrayTunnelMenuItem>,
    favorite_tunnel_items: Vec<TrayTunnelMenuItem>,
    workspace_items: Vec<TrayWorkspaceMenuItem>,
    icon_kind: TrayIconKind,
    global_config_is_valid: bool,
    local_config_is_valid: bool,
    global_start_all_enabled: bool,
    local_start_all_enabled: bool,
    global_stop_all_enabled: bool,
    local_stop_all_enabled: bool,
}

/// トレイ操作結果をフロントエンドへ通知する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TrayOperationResultEvent {
    kind: String,
    summary: String,
    detail: Option<String>,
}

/// CLI から要求された Workspace open をアプリ内部で扱う payload
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct WorkspaceOpenRequestPayload {
    workspace_path: Option<String>,
    error: Option<String>,
}

/// アプリ上部メニューの操作種別を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppMenuAction {
    OpenSettings,
    Quit,
}

/// アプリ上部メニューを作成する
fn build_app_menu(app: &tauri::AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;

    #[cfg(target_os = "macos")]
    if let Some(app_submenu) = menu
        .items()?
        .first()
        .and_then(|item| item.as_submenu().cloned())
    {
        let about = PredefinedMenuItem::about(app, None, Some(app_about_metadata(app)?))?;
        let settings = MenuItem::with_id(
            app,
            APP_MENU_SETTINGS,
            "Settings...",
            true,
            Some("CmdOrCtrl+,"),
        )?;
        let quit = MenuItem::with_id(
            app,
            APP_MENU_QUIT,
            format!("Quit {APP_DISPLAY_NAME}"),
            true,
            Some("CmdOrCtrl+Q"),
        )?;
        let separator = PredefinedMenuItem::separator(app)?;

        let _ = app_submenu.remove_at(0)?;
        app_submenu.insert(&about, 0)?;
        app_submenu.insert(&settings, 2)?;
        app_submenu.insert(&separator, 3)?;

        let item_count = app_submenu.items()?.len();
        if item_count > 0 {
            let _ = app_submenu.remove_at(item_count - 1)?;
        }
        app_submenu.append(&quit)?;
    }

    Ok(menu)
}

/// About パネルへ表示するアプリ情報を生成する
#[cfg(target_os = "macos")]
fn app_about_metadata(app: &tauri::AppHandle) -> tauri::Result<AboutMetadata<'static>> {
    let package_info = app.package_info();
    let config = app.config();
    let icon_bytes = include_bytes!("../icons/128x128@2x.png");

    Ok(AboutMetadata {
        name: Some(package_info.name.clone()),
        version: Some(package_info.version.to_string()),
        copyright: config.bundle.copyright.clone(),
        authors: config
            .bundle
            .publisher
            .clone()
            .map(|publisher| vec![publisher]),
        icon: Some(Image::from_bytes(icon_bytes)?.to_owned()),
        ..Default::default()
    })
}

/// アプリ上部メニューの選択を処理する
fn handle_app_menu_event(app: &tauri::AppHandle, event: tauri::menu::MenuEvent) {
    match app_menu_action(event.id().as_ref()) {
        Some(AppMenuAction::OpenSettings) => open_settings_window(app),
        Some(AppMenuAction::Quit) => app.exit(0),
        None => {}
    }
}

/// アプリ上部メニュー ID を操作種別へ変換する
fn app_menu_action(menu_id: &str) -> Option<AppMenuAction> {
    match menu_id {
        APP_MENU_SETTINGS => Some(AppMenuAction::OpenSettings),
        APP_MENU_QUIT => Some(AppMenuAction::Quit),
        _ => None,
    }
}

/// Settings 表示をフロントエンドへ要求する
fn open_settings_window(app: &tauri::AppHandle) {
    let _ = show_main_window(app);
    let _ = app.emit(OPEN_SETTINGS_EVENT, ());
}

/// 2回目以降のアプリ起動要求を既存インスタンスへ反映する
fn handle_single_instance_launch(app: &tauri::AppHandle, args: Vec<String>, _cwd: String) {
    let payload = workspace_open_request_payload_from_args(args.into_iter().map(OsString::from));

    let _ = show_main_window(app);

    if let Some(payload) = payload {
        handle_workspace_open_request(app, payload);
    }
}

/// CLI から受け取った Workspace open 要求を処理する
fn handle_workspace_open_request(app: &tauri::AppHandle, payload: WorkspaceOpenRequestPayload) {
    spawn_background_app_action(app, move |app| {
        execute_workspace_open_request(app, payload);
        Ok(())
    });
}

/// CLI からの Workspace open 結果をトレイと画面へ反映する
fn execute_workspace_open_request(app: &tauri::AppHandle, payload: WorkspaceOpenRequestPayload) {
    let _ = rebuild_tray_menu(app);

    match apply_workspace_open_request(app, payload) {
        Ok((workspace_path, stopped_count)) => {
            let _ = rebuild_tray_menu(app);
            let _ = app.emit(
                TRAY_OPERATION_RESULT_EVENT,
                TrayOperationResultEvent {
                    kind: "success".to_owned(),
                    summary: workspace_open_success_summary(stopped_count).to_owned(),
                    detail: Some(format_path_for_display(&workspace_path)),
                },
            );
        }
        Err(error) => emit_tray_operation_error(app, error.to_string()),
    }
}

/// CLI から受け取った Workspace open 要求を既存の切替処理へ適用する
fn apply_workspace_open_request(
    app: &tauri::AppHandle,
    payload: WorkspaceOpenRequestPayload,
) -> Result<(PathBuf, usize), AppError> {
    if let Some(error) = payload.error {
        return Err(AppError::InvalidInput(error));
    }

    let workspace_path = payload
        .workspace_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| AppError::InvalidInput("Workspace を開くパスが空です".to_owned()))?;
    let selection = workspace_selection_for_path(&workspace_path)?;
    let operation_lock = app.state::<OperationLockState>();
    let (runtime_paths, stopped_count) = with_operation_lock(&operation_lock, || {
        switch_workspace_runtime_paths_for_app(app, selection)
    })?;
    let workspace_path = runtime_paths
        .preferences
        .active_workspace_path
        .unwrap_or(workspace_path);

    Ok((workspace_path, stopped_count))
}

/// Workspace open 成功時の通知文を生成する
fn workspace_open_success_summary(stopped_count: usize) -> &'static str {
    if stopped_count > 0 {
        "旧 Workspace のポートフォワーディングを停止して開きました"
    } else {
        "Workspace を開きました"
    }
}

/// CLI から渡された Workspace open 要求 payload を生成する
fn workspace_open_request_payload_from_args<I>(args: I) -> Option<WorkspaceOpenRequestPayload>
where
    I: IntoIterator<Item = OsString>,
{
    match workspace_open_path_from_args(args) {
        Ok(Some(path)) => Some(WorkspaceOpenRequestPayload {
            workspace_path: Some(display_path(&path)),
            error: None,
        }),
        Ok(None) => None,
        Err(error) => Some(WorkspaceOpenRequestPayload {
            workspace_path: None,
            error: Some(error),
        }),
    }
}

/// CLI から渡された Workspace path 引数を抽出する
fn workspace_open_path_from_args<I>(args: I) -> Result<Option<PathBuf>, String>
where
    I: IntoIterator<Item = OsString>,
{
    let args = args.into_iter().collect::<Vec<_>>();
    let Some(index) = args
        .iter()
        .position(|arg| is_open_workspace_arg(arg.as_os_str()))
    else {
        return Ok(None);
    };
    let Some(path) = args.get(index + 1) else {
        return Err("Workspace を開く要求にパスが含まれていません".to_owned());
    };
    let Some(path) = path.to_str().map(str::trim).filter(|path| !path.is_empty()) else {
        return Err("Workspace を開く要求のパスが不正です".to_owned());
    };

    Ok(Some(PathBuf::from(path)))
}

/// 開発実行時も Dock にアプリのアイコンを表示する
#[cfg(target_os = "macos")]
fn set_runtime_dock_icon() {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };

    let icon_bytes = include_bytes!("../icons/128x128@2x.png");
    let data =
        unsafe { NSData::dataWithBytes_length(icon_bytes.as_ptr().cast(), icon_bytes.len()) };
    let Some(image) = NSImage::initWithData(main_thread.alloc(), &data) else {
        return;
    };

    unsafe {
        NSApp(main_thread).setApplicationIconImage(Some(&image));
    }
}

/// Dock アイコン復元を行わずに処理を完了する
#[cfg(not(target_os = "macos"))]
fn set_runtime_dock_icon() {}

/// トレイアイコンと初期メニューを作成する
fn initialize_tray(app: &tauri::AppHandle) -> Result<(), AppError> {
    let (menu, actions, item_handles, icon_kind) = build_tray_menu(app)?;
    let tray_icon_image = tray_icon_image(icon_kind)?;
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .icon_templated(tray_icon_image)
        .tooltip(APP_DISPLAY_NAME)
        .show_menu_on_left_click(true)
        .on_menu_event(handle_tray_menu_event);

    let tray_icon = builder.build(app)?;
    let tray_state = app.state::<TrayState>();
    tray_state.set_actions(actions);
    tray_state.set_item_handles(item_handles);
    tray_state.set_icon_kind(icon_kind);
    tray_state.set_icon(tray_icon);

    Ok(())
}

/// トレイメニューの選択を実行する
fn handle_tray_menu_event(app: &tauri::AppHandle, event: tauri::menu::MenuEvent) {
    let menu_id = event.id().as_ref();
    // OS がチェック状態を切り替えるため、操作に失敗した場合も次の監視で照合する。
    app.state::<TrayState>()
        .menu_revision
        .fetch_add(1, Ordering::Relaxed);

    match menu_id {
        TRAY_MENU_SHOW => handle_tray_result(app, show_main_window(app)),
        TRAY_MENU_HIDE => handle_tray_result(app, hide_window_to_tray(app, MAIN_WINDOW_LABEL)),
        TRAY_MENU_SETTINGS => open_settings_window(app),
        TRAY_MENU_HIDE_DOCK_WHEN_HIDDEN => spawn_background_app_action(app, |app| {
            handle_tray_dock_visibility_toggle(app);
            Ok(())
        }),
        TRAY_MENU_REFRESH => spawn_background_app_action(app, rebuild_tray_menu),
        TRAY_MENU_WORKSPACE_BROWSE => handle_tray_workspace_browse(app),
        TRAY_MENU_QUIT => app.exit(0),
        _ => {
            let tray_state = app.state::<TrayState>();
            if let Some(action) = tray_state.tunnel_action(menu_id) {
                handle_tray_tunnel_action(app, action);
            } else if let Some(action) = tray_state.workspace_action(menu_id) {
                handle_tray_workspace_action(app, action);
            }
        }
    }
}

/// トレイからのトンネル操作をバックグラウンドへ委譲する
fn handle_tray_tunnel_action(app: &tauri::AppHandle, action: TrayTunnelAction) {
    spawn_background_app_action(app, move |app| {
        execute_tray_tunnel_action(app, action);
        Ok(())
    });
}

/// トレイからのトンネル操作を実行して結果を通知する
fn execute_tray_tunnel_action(app: &tauri::AppHandle, action: TrayTunnelAction) {
    let operation_lock = app.state::<OperationLockState>();
    let result = with_operation_lock(&operation_lock, || run_tray_tunnel_action(app, action));

    let _ = refresh_tray_menu_in_place_or_rebuild(app);

    match result {
        Ok(report) => emit_tray_operation_report(app, report),
        Err(error) => emit_tray_operation_error(app, error.to_string()),
    }
}

/// トレイのトンネル操作を既存 start / stop 処理へ委譲する
fn run_tray_tunnel_action(
    app: &tauri::AppHandle,
    action: TrayTunnelAction,
) -> Result<OperationReport, AppError> {
    match action.operation {
        TrayTunnelOperation::Start { source_kind } => start_tunnels_inner_for_source(
            app,
            None,
            vec![tray_single_operation_target(&action)],
            TRAY_OPERATION_ID,
            Some(source_kind),
        ),
        TrayTunnelOperation::Stop => stop_tunnels_inner(
            app,
            None,
            vec![tray_single_operation_target(&action)],
            TRAY_OPERATION_ID,
        ),
        TrayTunnelOperation::StartAll { source_kind } => {
            let targets = tray_configured_tunnel_targets_for_source(app, source_kind)?;
            start_tunnels_inner_for_source(app, None, targets, TRAY_OPERATION_ID, Some(source_kind))
        }
        TrayTunnelOperation::StopAll { source_kind } => {
            let targets = tray_tracked_tunnel_targets_for_source(app, source_kind)?;
            stop_tunnels_inner(app, None, targets, TRAY_OPERATION_ID)
        }
    }
}

/// 単体トレイ操作を既存操作入力へ変換する
fn tray_single_operation_target(action: &TrayTunnelAction) -> OperationTargetInput {
    OperationTargetInput {
        id: action.id.clone(),
        runtime_id: action.runtime_id.clone(),
        runtime_scope: action.runtime_scope,
    }
}

/// 指定スコープの設定済みトンネルを一括開始対象へ変換する
fn tray_configured_tunnel_targets_for_source(
    app: &tauri::AppHandle,
    source_kind: ConfigSourceKind,
) -> Result<Vec<OperationTargetInput>, AppError> {
    let runtime_paths = resolve_runtime_paths(app, None)?;
    let config = load_config_with_validation(app, &runtime_paths)?.config;

    Ok(configured_tunnel_targets_for_source(&config, source_kind))
}

/// 指定スコープの追跡中トンネルを一括停止対象へ変換する
fn tray_tracked_tunnel_targets_for_source(
    app: &tauri::AppHandle,
    source_kind: ConfigSourceKind,
) -> Result<Vec<OperationTargetInput>, AppError> {
    let runtime_paths = resolve_runtime_paths(app, None)?;
    let statuses = load_scoped_runtime_statuses(&runtime_paths)?;

    Ok(tracked_tunnel_targets_for_source(&statuses, source_kind))
}

/// トレイからのワークスペース切り替えを実行する
fn handle_tray_workspace_action(app: &tauri::AppHandle, action: TrayWorkspaceAction) {
    spawn_background_app_action(app, move |app| {
        let result = switch_tray_workspace(app, action.workspace_path);
        emit_tray_workspace_result(app, result);
        Ok(())
    });
}

/// トレイからワークスペース選択ダイアログを表示する
fn handle_tray_workspace_browse(app: &tauri::AppHandle) {
    let dialog = app.dialog().file().set_title("Select Workspace");
    let dialog = match tray_workspace_dialog_directory(app) {
        Ok(Some(path)) => dialog.set_directory(path),
        Ok(None) => dialog,
        Err(error) => {
            emit_tray_operation_error(app, error.to_string());
            return;
        }
    };
    let app = app.clone();

    dialog.pick_folder(move |workspace_path| {
        let Some(workspace_path) = workspace_path else {
            return;
        };

        spawn_background_app_action(&app, move |app| {
            let result = workspace_path
                .into_path()
                .map_err(|error| {
                    AppError::InvalidInput(format!(
                        "ワークスペースパスを解決できませんでした: {error}"
                    ))
                })
                .and_then(|workspace_path| switch_tray_workspace(app, workspace_path));

            emit_tray_workspace_result(app, result);
            Ok(())
        });
    });
}

/// ワークスペース切り替え結果をメニューとフロントエンドへ反映する
fn emit_tray_workspace_result(app: &tauri::AppHandle, result: Result<PathBuf, AppError>) {
    let _ = rebuild_tray_menu(app);

    match result {
        Ok(workspace_path) => {
            let _ = app.emit(
                TRAY_OPERATION_RESULT_EVENT,
                TrayOperationResultEvent {
                    kind: "success".to_owned(),
                    summary: "Workspace を切り替えました".to_owned(),
                    detail: Some(format_path_for_display(&workspace_path)),
                },
            );
        }
        Err(error) => emit_tray_operation_error(app, error.to_string()),
    }
}

/// トレイ操作からワークスペース設定を保存する
fn switch_tray_workspace(
    app: &tauri::AppHandle,
    workspace_path: PathBuf,
) -> Result<PathBuf, AppError> {
    let selection = workspace_selection_for_path(&workspace_path)?;
    let operation_lock = app.state::<OperationLockState>();
    let (runtime_paths, _) = with_operation_lock(&operation_lock, || {
        switch_workspace_runtime_paths_for_app(app, selection)
    })?;

    Ok(runtime_paths
        .preferences
        .active_workspace_path
        .unwrap_or(workspace_path))
}

/// ワークスペース選択ダイアログの開始ディレクトリを決定する
fn tray_workspace_dialog_directory(app: &tauri::AppHandle) -> Result<Option<PathBuf>, AppError> {
    let app_config_dir = app_config_dir(app)?;
    let preferences_path = preferences_path_from_app_config_dir(&app_config_dir);
    let mut preferences = read_preferences_file(&preferences_path)?;

    normalize_loaded_preferences(&mut preferences);

    Ok(preferences
        .active_workspace_path
        .or_else(|| preferences.workspace_history.first().cloned()))
}

/// Path をワークスペース選択入力へ変換する
fn workspace_selection_for_path(path: &Path) -> Result<WorkspaceSelection, AppError> {
    let Some(workspace_path) = path.to_str() else {
        return Err(AppError::InvalidInput(
            "ワークスペースパスに非 UTF-8 文字が含まれています".to_owned(),
        ));
    };

    Ok(WorkspaceSelection {
        workspace_path: Some(workspace_path.to_owned()),
        ..WorkspaceSelection::default()
    })
}

/// トレイ操作の成功・失敗をフロントエンドへ通知する
fn emit_tray_operation_report(app: &tauri::AppHandle, report: OperationReport) {
    if let Some(event) = tray_operation_event_from_report(report) {
        if event.kind == "error" {
            let _ = show_main_window(app);
        }

        let _ = app.emit(TRAY_OPERATION_RESULT_EVENT, event);
    }
}

/// トレイ操作の失敗をフロントエンドへ通知する
fn emit_tray_operation_error(app: &tauri::AppHandle, message: String) {
    let _ = show_main_window(app);
    let _ = app.emit(
        TRAY_OPERATION_RESULT_EVENT,
        TrayOperationResultEvent {
            kind: "error".to_owned(),
            summary: message,
            detail: None,
        },
    );
}

/// トレイから Dock 表示設定を切り替える
fn handle_tray_dock_visibility_toggle(app: &tauri::AppHandle) {
    match toggle_hidden_window_dock_preference(app) {
        Ok(should_show) => {
            let _ = rebuild_tray_menu(app);
            let summary = if should_show {
                "ウィンドウ非表示中も Dock アイコンを表示します"
            } else {
                "ウィンドウ非表示中は Dock アイコンを隠します"
            };

            let _ = app.emit(
                TRAY_OPERATION_RESULT_EVENT,
                TrayOperationResultEvent {
                    kind: "success".to_owned(),
                    summary: summary.to_owned(),
                    detail: None,
                },
            );
        }
        Err(error) => emit_tray_operation_error(app, error.to_string()),
    }
}

/// トレイ操作結果を通知イベントへ変換する
fn tray_operation_event_from_report(report: OperationReport) -> Option<TrayOperationResultEvent> {
    let success_count = report.succeeded.len();
    let failure_count = report.failed.len();

    if success_count == 0 && failure_count == 0 {
        return None;
    }

    if failure_count == 0 {
        return Some(TrayOperationResultEvent {
            kind: "success".to_owned(),
            summary: format!("{success_count} 件の操作が完了しました"),
            detail: None,
        });
    }

    Some(TrayOperationResultEvent {
        kind: if success_count > 0 {
            "warning"
        } else {
            "error"
        }
        .to_owned(),
        summary: format!("{success_count} 件成功、{failure_count} 件失敗しました"),
        detail: Some(
            report
                .failed
                .into_iter()
                .map(|failure| format!("{}: {}", failure.id, failure.message))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    })
}

/// トレイ操作の補助処理結果を通知する
fn handle_tray_result(app: &tauri::AppHandle, result: Result<(), AppError>) {
    if let Err(error) = result {
        emit_tray_operation_error(app, error.to_string());
    }
}

/// トレイメニューを現在の設定と状態で再構築する
#[tauri::command]
fn refresh_tray_menu(app: tauri::AppHandle) -> Result<(), String> {
    command_result(rebuild_tray_menu(&app))
}

/// GitHub Releases に基づくバージョン確認結果を取得する
#[tauri::command]
fn load_version_status() -> fwd_deck_cli::VersionStatus {
    fwd_deck_cli::load_version_status()
}

/// CLI integration の現在状態を取得する
#[tauri::command]
fn load_cli_integration() -> CliIntegrationView {
    cli_integration_view(&resolve_cli_integration_paths())
}

/// CLI integration の symlink を作成する
#[tauri::command]
fn install_cli_integration() -> CliIntegrationView {
    install_cli_integration_for_paths(&resolve_cli_integration_paths())
}

/// CLI integration の symlink を削除する
#[tauri::command]
fn remove_cli_integration() -> CliIntegrationView {
    remove_cli_integration_for_paths(&resolve_cli_integration_paths())
}

/// CLI integration の操作対象パスを解決する
fn resolve_cli_integration_paths() -> CliIntegrationPaths {
    CliIntegrationPaths {
        install_path: PathBuf::from(CLI_INSTALL_LINK_PATH),
        target_path: resolve_cli_integration_target_path(),
        external_cli_path: resolve_external_cli_path(),
    }
}

/// CLI integration の symlink 先を解決する
#[cfg(target_os = "macos")]
fn resolve_cli_integration_target_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .filter(|path| is_app_bundle_executable_path(path))
}

/// macOS 以外では CLI integration の symlink 先を提供しない
#[cfg(not(target_os = "macos"))]
fn resolve_cli_integration_target_path() -> Option<PathBuf> {
    None
}

/// CLI integration の表示状態を構築する
fn cli_integration_view(paths: &CliIntegrationPaths) -> CliIntegrationView {
    cli_integration_view_from_check(paths, cli_integration_check(paths))
}

/// CLI integration の表示状態を指定値から構築する
fn cli_integration_view_from_parts(
    paths: &CliIntegrationPaths,
    status: CliIntegrationStatus,
    message: String,
    manual_install_command: Option<String>,
    manual_remove_command: Option<String>,
) -> CliIntegrationView {
    cli_integration_view_from_check(
        paths,
        CliIntegrationCheck {
            status,
            install_path: paths.install_path.clone(),
            message,
            can_install: matches!(status, CliIntegrationStatus::Missing),
            can_remove: matches!(status, CliIntegrationStatus::Installed),
            manual_install_command: manual_install_command.or_else(|| {
                if matches!(
                    status,
                    CliIntegrationStatus::Missing | CliIntegrationStatus::PermissionDenied
                ) {
                    cli_manual_install_command(paths)
                } else {
                    None
                }
            }),
            manual_remove_command: manual_remove_command.or_else(|| {
                if matches!(status, CliIntegrationStatus::Installed) {
                    Some(format!("sudo rm {}", shell_quote_path(&paths.install_path)))
                } else {
                    None
                }
            }),
        },
    )
}

/// CLI integration の表示状態を判定結果から構築する
fn cli_integration_view_from_check(
    paths: &CliIntegrationPaths,
    check: CliIntegrationCheck,
) -> CliIntegrationView {
    CliIntegrationView {
        status: check.status,
        install_path: format_path_for_display(&check.install_path),
        target_path: paths
            .target_path
            .as_deref()
            .map(format_path_for_display)
            .unwrap_or_default(),
        message: check.message,
        can_install: check.can_install,
        can_remove: check.can_remove,
        manual_install_command: check.manual_install_command,
        manual_remove_command: check.manual_remove_command,
    }
}

/// CLI integration の現在状態を判定する
fn cli_integration_check(paths: &CliIntegrationPaths) -> CliIntegrationCheck {
    let target_path = paths
        .target_path
        .as_deref()
        .filter(|target_path| is_executable_file(target_path));

    match fs::symlink_metadata(&paths.install_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            match fs::read_link(&paths.install_path) {
                Ok(link_target)
                    if target_path.is_some_and(|target_path| {
                        symlink_points_to_target(&paths.install_path, &link_target, target_path)
                    }) =>
                {
                    cli_integration_managed_installed_check(paths)
                }
                Ok(_) => cli_integration_existing_external_or_conflict_check(
                    paths,
                    format!(
                        "{} は別の symlink を指しています",
                        format_path_for_display(&paths.install_path)
                    ),
                ),
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                    cli_integration_default_check(
                        paths,
                        CliIntegrationStatus::PermissionDenied,
                        "CLI integration の symlink を読み取る権限がありません".to_owned(),
                    )
                }
                Err(error) => cli_integration_existing_external_or_conflict_check(
                    paths,
                    format!(
                        "{} を symlink として読み取れませんでした: {error}",
                        format_path_for_display(&paths.install_path)
                    ),
                ),
            }
        }
        Ok(_) => cli_integration_existing_external_or_conflict_check(
            paths,
            format!(
                "{} には既存のファイルがあります",
                format_path_for_display(&paths.install_path)
            ),
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if let Some(external_cli_path) = paths.external_cli_path.as_deref()
                && is_executable_file(external_cli_path)
            {
                return cli_integration_external_installed_check(external_cli_path);
            }

            if target_path.is_none() {
                return cli_integration_target_unavailable_check(paths);
            }

            cli_integration_default_check(
                paths,
                CliIntegrationStatus::Missing,
                "Terminal 用の fwd-deck コマンドは未設定です".to_owned(),
            )
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            cli_integration_default_check(
                paths,
                CliIntegrationStatus::PermissionDenied,
                "CLI integration の設置先を確認する権限がありません".to_owned(),
            )
        }
        Err(error) => cli_integration_default_check(
            paths,
            CliIntegrationStatus::Unavailable,
            format!(
                "{} の状態を確認できませんでした: {error}",
                format_path_for_display(&paths.install_path)
            ),
        ),
    }
}

/// CLI integration の symlink 先が使えない場合の判定結果を構築する
fn cli_integration_target_unavailable_check(paths: &CliIntegrationPaths) -> CliIntegrationCheck {
    let message = if paths.target_path.is_some() {
        "アプリ本体を確認できないため、CLIコマンドを追加できません".to_owned()
    } else {
        "現在の起動状態では CLIコマンドを追加できません。Fwd Deck を開き直してからもう一度お試しください"
            .to_owned()
    };

    cli_integration_default_check(paths, CliIntegrationStatus::Unavailable, message)
}

/// 既存の外部 CLI を優先してから conflict として扱う
fn cli_integration_existing_external_or_conflict_check(
    paths: &CliIntegrationPaths,
    conflict_message: String,
) -> CliIntegrationCheck {
    if let Some(external_cli_path) = paths.external_cli_path.as_deref()
        && is_executable_file(external_cli_path)
    {
        return cli_integration_external_installed_check(external_cli_path);
    }

    cli_integration_default_check(paths, CliIntegrationStatus::Conflict, conflict_message)
}

/// 管理 symlink が設定済みの場合の判定結果を構築する
fn cli_integration_managed_installed_check(paths: &CliIntegrationPaths) -> CliIntegrationCheck {
    CliIntegrationCheck {
        status: CliIntegrationStatus::Installed,
        install_path: paths.install_path.clone(),
        message: CLI_INTEGRATION_INSTALLED_MESSAGE.to_owned(),
        can_install: false,
        can_remove: true,
        manual_install_command: None,
        manual_remove_command: Some(format!("sudo rm {}", shell_quote_path(&paths.install_path))),
    }
}

/// 外部 CLI が設定済みの場合の判定結果を構築する
fn cli_integration_external_installed_check(external_cli_path: &Path) -> CliIntegrationCheck {
    CliIntegrationCheck {
        status: CliIntegrationStatus::Installed,
        install_path: external_cli_path.to_path_buf(),
        message: CLI_INTEGRATION_INSTALLED_MESSAGE.to_owned(),
        can_install: false,
        can_remove: false,
        manual_install_command: None,
        manual_remove_command: None,
    }
}

/// 標準的な CLI integration 判定結果を構築する
fn cli_integration_default_check(
    paths: &CliIntegrationPaths,
    status: CliIntegrationStatus,
    message: String,
) -> CliIntegrationCheck {
    CliIntegrationCheck {
        status,
        install_path: paths.install_path.clone(),
        message,
        can_install: matches!(status, CliIntegrationStatus::Missing),
        can_remove: false,
        manual_install_command: if matches!(
            status,
            CliIntegrationStatus::Missing | CliIntegrationStatus::PermissionDenied
        ) {
            cli_manual_install_command(paths)
        } else {
            None
        },
        manual_remove_command: None,
    }
}

/// CLI integration の symlink を作成する
fn install_cli_integration_for_paths(paths: &CliIntegrationPaths) -> CliIntegrationView {
    let check = cli_integration_check(paths);
    if !matches!(check.status, CliIntegrationStatus::Missing) {
        return cli_integration_view_from_check(paths, check);
    }

    let Some(target_path) = &paths.target_path else {
        return cli_integration_view(paths);
    };

    if let Some(parent) = paths.install_path.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        return cli_integration_permission_denied_view(
            paths,
            format!(
                "{} を作成できませんでした: {error}",
                format_path_for_display(parent)
            ),
            Some(cli_manual_install_command_for_paths(
                target_path,
                &paths.install_path,
            )),
            None,
        );
    }

    match create_cli_symlink(target_path, &paths.install_path) {
        Ok(()) => cli_integration_view(paths),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            cli_integration_permission_denied_view(
                paths,
                "CLI integration の symlink を作成する権限がありません".to_owned(),
                Some(cli_manual_install_command_for_paths(
                    target_path,
                    &paths.install_path,
                )),
                None,
            )
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            cli_integration_view(paths)
        }
        Err(error) => cli_integration_view_from_parts(
            paths,
            CliIntegrationStatus::Unavailable,
            format!(
                "{} を作成できませんでした: {error}",
                format_path_for_display(&paths.install_path)
            ),
            None,
            None,
        ),
    }
}

/// CLI integration の symlink を削除する
fn remove_cli_integration_for_paths(paths: &CliIntegrationPaths) -> CliIntegrationView {
    let check = cli_integration_check(paths);
    if !matches!(check.status, CliIntegrationStatus::Installed) || !check.can_remove {
        return cli_integration_view_from_check(paths, check);
    }

    match fs::remove_file(&paths.install_path) {
        Ok(()) => cli_integration_view(paths),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            cli_integration_permission_denied_view(
                paths,
                "CLI integration の symlink を削除する権限がありません".to_owned(),
                None,
                Some(format!("sudo rm {}", shell_quote_path(&paths.install_path))),
            )
        }
        Err(error) => cli_integration_view_from_parts(
            paths,
            CliIntegrationStatus::Unavailable,
            format!(
                "{} を削除できませんでした: {error}",
                format_path_for_display(&paths.install_path)
            ),
            None,
            None,
        ),
    }
}

/// 権限不足時の CLI integration 表示状態を構築する
fn cli_integration_permission_denied_view(
    paths: &CliIntegrationPaths,
    message: String,
    manual_install_command: Option<String>,
    manual_remove_command: Option<String>,
) -> CliIntegrationView {
    cli_integration_view_from_parts(
        paths,
        CliIntegrationStatus::PermissionDenied,
        message,
        manual_install_command,
        manual_remove_command,
    )
}

/// CLI integration の手動 install コマンドを生成する
fn cli_manual_install_command(paths: &CliIntegrationPaths) -> Option<String> {
    paths
        .target_path
        .as_deref()
        .map(|target_path| cli_manual_install_command_for_paths(target_path, &paths.install_path))
}

/// 指定パス向けの手動 install コマンドを生成する
fn cli_manual_install_command_for_paths(target_path: &Path, install_path: &Path) -> String {
    format!(
        "sudo ln -s {} {}",
        shell_quote_path(target_path),
        shell_quote_path(install_path)
    )
}

/// 実行可能な外部 CLI パスを解決する
fn resolve_external_cli_path() -> Option<PathBuf> {
    let path_candidates = std::env::var_os("PATH")
        .as_deref()
        .map(cli_path_candidates)
        .unwrap_or_default();

    find_external_cli_path(
        path_candidates
            .into_iter()
            .chain(HOMEBREW_CLI_PATHS.map(PathBuf::from)),
    )
}

/// PATH 環境変数から CLI 候補パスを生成する
fn cli_path_candidates(path_env: &std::ffi::OsStr) -> Vec<PathBuf> {
    std::env::split_paths(path_env)
        .map(|path| path.join("fwd-deck"))
        .collect()
}

/// CLI 候補から最初の実行可能ファイルを取得する
fn find_external_cli_path(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates
        .into_iter()
        .find(|candidate| is_executable_file(candidate))
}

/// shell に貼り付けるための単一引用符表現を生成する
fn shell_quote_path(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// symlink の参照先が期待するファイルかを判定する
fn symlink_points_to_target(install_path: &Path, link_target: &Path, target_path: &Path) -> bool {
    let resolved_link_target = if link_target.is_absolute() {
        link_target.to_path_buf()
    } else {
        install_path
            .parent()
            .map(|parent| parent.join(link_target))
            .unwrap_or_else(|| link_target.to_path_buf())
    };

    paths_refer_to_same_file(&resolved_link_target, target_path)
}

/// 実行可能ファイルかを判定する
#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    path.metadata()
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// 実行可能ファイルかを判定する
#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

/// CLI integration の symlink を作成する
#[cfg(unix)]
fn create_cli_symlink(target_path: &Path, install_path: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target_path, install_path)
}

/// CLI integration の symlink を作成する
#[cfg(not(unix))]
fn create_cli_symlink(_target_path: &Path, _install_path: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "symlink is unsupported on this platform",
    ))
}

/// トレイメニューを現在の設定と状態で再構築する
fn rebuild_tray_menu(app: &tauri::AppHandle) -> Result<(), AppError> {
    let (menu, actions, item_handles, icon_kind) = build_tray_menu(app)?;
    let tray_state = app.state::<TrayState>();
    tray_state.set_actions(actions);
    tray_state.set_item_handles(item_handles);
    tray_state.menu_revision.fetch_add(1, Ordering::Relaxed);

    if let Some(icon) = tray_state.icon() {
        icon.set_menu(Some(menu))?;
        update_tray_icon_if_changed(app, icon_kind)?;
    }

    Ok(())
}

/// トレイメニューと動的項目の対応表を生成する
fn build_tray_menu(
    app: &tauri::AppHandle,
) -> Result<
    (
        Menu<tauri::Wry>,
        TrayMenuActions,
        TrayMenuItemHandles,
        TrayIconKind,
    ),
    AppError,
> {
    let model = load_tray_menu_model(app)?;
    let icon_kind = model.icon_kind;
    let mut item_handles = TrayMenuItemHandles::default();
    let mut actions = TrayMenuActions::default();
    let menu = Menu::new(app)?;
    let show = MenuItem::with_id(app, TRAY_MENU_SHOW, TRAY_LABEL_OPEN, true, None::<&str>)?;
    let settings = MenuItem::with_id(
        app,
        TRAY_MENU_SETTINGS,
        TRAY_LABEL_SETTINGS,
        true,
        Some("CmdOrCtrl+,"),
    )?;
    let refresh = MenuItem::with_id(
        app,
        TRAY_MENU_REFRESH,
        TRAY_LABEL_REFRESH_STATUS,
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, TRAY_MENU_QUIT, TRAY_LABEL_QUIT, true, None::<&str>)?;
    let favorites = Submenu::new(app, TRAY_LABEL_FAVORITES, true)?;
    let global_tunnels = Submenu::new(app, TRAY_LABEL_GLOBAL_TUNNELS, true)?;
    let local_tunnels = Submenu::new(app, TRAY_LABEL_LOCAL_TUNNELS, true)?;
    let workspaces = Submenu::new(app, TRAY_LABEL_WORKSPACES, true)?;

    item_handles.favorite_submenu = Some(favorites.clone());

    append_tray_tunnel_menu_items(
        app,
        &favorites,
        &mut actions,
        &mut item_handles,
        model.favorite_tunnel_items,
        TRAY_MENU_NO_FAVORITE_TUNNELS,
        "No favorite tunnels",
    )?;
    append_tray_scope_bulk_menu_items(
        app,
        &local_tunnels,
        &mut actions,
        &mut item_handles,
        ConfigSourceKind::Local,
        model.local_start_all_enabled,
        model.local_stop_all_enabled,
    )?;
    append_tray_tunnel_menu_items(
        app,
        &local_tunnels,
        &mut actions,
        &mut item_handles,
        model.local_tunnel_items,
        TRAY_MENU_NO_LOCAL_TUNNELS,
        "No local tunnels",
    )?;

    if !model.local_config_is_valid {
        append_tray_config_error_item(app, &local_tunnels, TRAY_MENU_INVALID_LOCAL_CONFIG)?;
    }

    append_tray_scope_bulk_menu_items(
        app,
        &global_tunnels,
        &mut actions,
        &mut item_handles,
        ConfigSourceKind::Global,
        model.global_start_all_enabled,
        model.global_stop_all_enabled,
    )?;
    append_tray_tunnel_menu_items(
        app,
        &global_tunnels,
        &mut actions,
        &mut item_handles,
        model.global_tunnel_items,
        TRAY_MENU_NO_GLOBAL_TUNNELS,
        "No global tunnels",
    )?;

    if !model.global_config_is_valid {
        append_tray_config_error_item(app, &global_tunnels, TRAY_MENU_INVALID_GLOBAL_CONFIG)?;
    }

    for item in model.workspace_items {
        let menu_item = CheckMenuItem::with_id(
            app,
            item.menu_id.clone(),
            item.label,
            item.enabled,
            item.checked,
            None::<&str>,
        )?;

        if let Some(action) = item.action {
            actions.workspace_actions.insert(item.menu_id, action);
        }

        workspaces.append(&menu_item)?;
    }

    let browse_workspace = MenuItem::with_id(
        app,
        TRAY_MENU_WORKSPACE_BROWSE,
        "Browse Workspace...",
        true,
        None::<&str>,
    )?;
    workspaces.append(&PredefinedMenuItem::separator(app)?)?;
    workspaces.append(&browse_workspace)?;

    menu.append(&favorites)?;
    menu.append(&global_tunnels)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&local_tunnels)?;
    menu.append(&workspaces)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&refresh)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&settings)?;
    menu.append(&show)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&quit)?;

    Ok((menu, actions, item_handles, icon_kind))
}

/// トレイメニューのトップレベル表示順を取得する
#[cfg(test)]
fn tray_top_level_menu_label_order() -> [&'static str; 8] {
    [
        TRAY_LABEL_FAVORITES,
        TRAY_LABEL_GLOBAL_TUNNELS,
        TRAY_LABEL_LOCAL_TUNNELS,
        TRAY_LABEL_WORKSPACES,
        TRAY_LABEL_REFRESH_STATUS,
        TRAY_LABEL_SETTINGS,
        TRAY_LABEL_OPEN,
        TRAY_LABEL_QUIT,
    ]
}

/// トレイメニュー生成に必要な表示モデルを読み込む
fn load_tray_menu_model(app: &tauri::AppHandle) -> Result<TrayMenuModel, AppError> {
    let runtime_paths = resolve_runtime_paths(app, None)?;
    let config_with_validation = load_config_with_validation(app, &runtime_paths)?;
    let statuses = load_scoped_runtime_statuses(&runtime_paths)?;

    Ok(build_tray_menu_model(
        &runtime_paths,
        &config_with_validation,
        &statuses,
    ))
}

/// 同じ監視周期で読み込んだ設定と状態からトレイ表示モデルを生成する
fn build_tray_menu_model(
    runtime_paths: &RuntimePaths,
    config_with_validation: &ConfigWithValidation,
    statuses: &[ScopedRuntimeStatus],
) -> TrayMenuModel {
    let config = config_with_validation.config.as_ref();
    let validation = config_with_validation.validation.as_ref();
    let status_lookup = RuntimeStatusLookup::new(statuses);
    let global_tunnel_items = tray_tunnel_menu_items_for_scope(
        config,
        &status_lookup,
        validation,
        ConfigSourceKind::Global,
    );
    let local_tunnel_items = tray_tunnel_menu_items_for_scope(
        config,
        &status_lookup,
        validation,
        ConfigSourceKind::Local,
    );
    let favorite_tunnel_items = tray_favorite_tunnel_menu_items(
        config,
        &status_lookup,
        validation,
        &runtime_paths.preferences,
    );
    let workspace_items = tray_workspace_menu_items(&runtime_paths.preferences);
    let icon_kind = tray_icon_kind(statuses);
    let global_config_is_valid =
        validation_is_valid_for_source(validation, ConfigSourceKind::Global);
    let local_config_is_valid = validation_is_valid_for_source(validation, ConfigSourceKind::Local);
    let global_bulk_state =
        tray_scope_bulk_state(config, statuses, validation, ConfigSourceKind::Global);
    let local_bulk_state =
        tray_scope_bulk_state(config, statuses, validation, ConfigSourceKind::Local);

    TrayMenuModel {
        global_start_all_enabled: global_bulk_state.start_enabled,
        local_start_all_enabled: local_bulk_state.start_enabled,
        global_stop_all_enabled: global_bulk_state.stop_enabled,
        local_stop_all_enabled: local_bulk_state.stop_enabled,
        global_tunnel_items,
        local_tunnel_items,
        favorite_tunnel_items,
        workspace_items,
        icon_kind,
        global_config_is_valid,
        local_config_is_valid,
    }
}

/// トレイメニューの表示中に変更可能な状態だけを反映する
fn refresh_tray_menu_in_place(app: &tauri::AppHandle) -> Result<TrayInPlaceMenuUpdate, AppError> {
    let model = load_tray_menu_model(app)?;

    refresh_tray_menu_in_place_from_model(app, &model)
}

/// 読み込み済みモデルの状態をトレイへ反映する
fn refresh_tray_menu_in_place_from_model(
    app: &tauri::AppHandle,
    model: &TrayMenuModel,
) -> Result<TrayInPlaceMenuUpdate, AppError> {
    let tunnel_items = tray_menu_model_tunnel_items(model);
    let bulk_items = tray_menu_model_bulk_items(model);

    update_tray_icon_if_changed(app, model.icon_kind)?;
    app.state::<TrayState>()
        .update_tunnel_items_in_place(&tunnel_items, &bulk_items)
}

/// インプレース更新できない場合だけトレイメニュー全体を再構築する
fn refresh_tray_menu_in_place_or_rebuild(app: &tauri::AppHandle) -> Result<(), AppError> {
    match refresh_tray_menu_in_place(app)? {
        TrayInPlaceMenuUpdate::Apply => Ok(()),
        TrayInPlaceMenuUpdate::RebuildRequired => rebuild_tray_menu(app),
    }
}

/// Favorites 項目更新を command の応答後に実行する
fn refresh_tray_favorite_items_in_background(app: tauri::AppHandle) {
    let sequence = app.state::<TrayState>().next_favorite_refresh_sequence();

    let _ = thread::Builder::new()
        .name("tray-favorites-refresh".to_owned())
        .spawn(move || {
            let _ = refresh_latest_tray_favorite_items_in_place_or_rebuild(&app, sequence);
        });
}

/// 最新の Favorites 項目更新だけをトレイへ反映する
fn refresh_latest_tray_favorite_items_in_place_or_rebuild(
    app: &tauri::AppHandle,
    sequence: u64,
) -> Result<(), AppError> {
    let items = load_tray_favorite_tunnel_items(app)?;
    let tray_state = app.state::<TrayState>();

    if !tray_state.favorite_refresh_sequence_is_latest(sequence) {
        return Ok(());
    }

    match tray_state.replace_favorite_tunnel_items_in_place(app, items)? {
        TrayInPlaceMenuUpdate::Apply => Ok(()),
        TrayInPlaceMenuUpdate::RebuildRequired => rebuild_tray_menu(app),
    }
}

/// Favorites サブメニューに必要な項目だけを読み込む
fn load_tray_favorite_tunnel_items(
    app: &tauri::AppHandle,
) -> Result<Vec<TrayTunnelMenuItem>, AppError> {
    let runtime_paths = resolve_runtime_paths(app, None)?;
    let config_with_validation = load_config_with_validation(app, &runtime_paths)?;
    let statuses = load_scoped_runtime_statuses(&runtime_paths)?;
    let config = config_with_validation.config;
    let validation = config_with_validation.validation;
    let status_lookup = RuntimeStatusLookup::new(&statuses);

    Ok(tray_favorite_tunnel_menu_items(
        &config,
        &status_lookup,
        &validation,
        &runtime_paths.preferences,
    ))
}

/// 必要な場合だけトレイアイコン画像を差し替える
fn update_tray_icon_if_changed(
    app: &tauri::AppHandle,
    next_icon_kind: TrayIconKind,
) -> Result<(), AppError> {
    let tray_state = app.state::<TrayState>();
    if tray_icon_update(tray_state.icon_kind(), next_icon_kind).is_none() {
        return Ok(());
    }

    if let Some(icon) = tray_state.icon() {
        icon.set_icon_templated(Some(tray_icon_image(next_icon_kind)?))?;
    }

    tray_state.set_icon_kind(next_icon_kind);

    Ok(())
}

/// トレイアイコン差し替えが必要な場合だけ次の種別を返す
fn tray_icon_update(
    current_icon_kind: Option<TrayIconKind>,
    next_icon_kind: TrayIconKind,
) -> Option<TrayIconKind> {
    if current_icon_kind == Some(next_icon_kind) {
        None
    } else {
        Some(next_icon_kind)
    }
}

/// トレイメニューのトンネル関連項目を表示順でまとめる
fn tray_menu_model_tunnel_items(model: &TrayMenuModel) -> Vec<TrayTunnelMenuItem> {
    model
        .favorite_tunnel_items
        .iter()
        .chain(model.global_tunnel_items.iter())
        .chain(model.local_tunnel_items.iter())
        .cloned()
        .collect()
}

/// トレイメニューの一括操作項目を表示順でまとめる
fn tray_menu_model_bulk_items(model: &TrayMenuModel) -> Vec<TrayBulkMenuItem> {
    vec![
        TrayBulkMenuItem {
            menu_id: TRAY_MENU_GLOBAL_START_ALL.to_owned(),
            enabled: model.global_start_all_enabled,
        },
        TrayBulkMenuItem {
            menu_id: TRAY_MENU_GLOBAL_STOP_ALL.to_owned(),
            enabled: model.global_stop_all_enabled,
        },
        TrayBulkMenuItem {
            menu_id: TRAY_MENU_LOCAL_START_ALL.to_owned(),
            enabled: model.local_start_all_enabled,
        },
        TrayBulkMenuItem {
            menu_id: TRAY_MENU_LOCAL_STOP_ALL.to_owned(),
            enabled: model.local_stop_all_enabled,
        },
    ]
}

/// 適用済みトレイトンネル項目と次の表示値から変更フィールドを判定する
fn tray_tunnel_menu_item_changes(
    current: &TrayTunnelMenuItemDisplayState,
    next: &TrayTunnelMenuItem,
) -> TrayTunnelMenuItemChanges {
    TrayTunnelMenuItemChanges {
        label_changed: current.label != next.label,
        enabled_changed: current.enabled != next.enabled,
        checked_changed: current.checked != next.checked,
    }
}

/// 適用済み一括操作項目と次の表示値から有効状態の変更有無を判定する
fn tray_bulk_menu_item_enabled_changed(current_enabled: bool, next: &TrayBulkMenuItem) -> bool {
    current_enabled != next.enabled
}

/// 既存メニュー構造のまま項目を更新できるか判定する
fn tray_in_place_menu_update(
    current_item_ids: HashSet<String>,
    next_items: &[TrayTunnelMenuItem],
) -> TrayInPlaceMenuUpdate {
    let next_item_ids = next_items
        .iter()
        .map(|item| item.menu_id.clone())
        .collect::<HashSet<_>>();

    if current_item_ids == next_item_ids {
        TrayInPlaceMenuUpdate::Apply
    } else {
        TrayInPlaceMenuUpdate::RebuildRequired
    }
}

/// 既存メニュー構造のまま一括操作項目を更新できるか判定する
fn tray_in_place_bulk_menu_update(
    current_item_ids: HashSet<String>,
    next_items: &[TrayBulkMenuItem],
) -> TrayInPlaceMenuUpdate {
    let next_item_ids = next_items
        .iter()
        .map(|item| item.menu_id.clone())
        .collect::<HashSet<_>>();

    if current_item_ids == next_item_ids {
        TrayInPlaceMenuUpdate::Apply
    } else {
        TrayInPlaceMenuUpdate::RebuildRequired
    }
}

/// サブメニュー内の現在項目をすべて削除する
fn remove_submenu_items(submenu: &Submenu<tauri::Wry>) -> Result<(), AppError> {
    let item_count = submenu.items()?.len();

    for _ in 0..item_count {
        let _ = submenu.remove_at(0)?;
    }

    Ok(())
}

/// トレイのトンネルサブメニューへ項目を追加する
fn append_tray_tunnel_menu_items(
    app: &tauri::AppHandle,
    submenu: &Submenu<tauri::Wry>,
    actions: &mut TrayMenuActions,
    item_handles: &mut TrayMenuItemHandles,
    items: Vec<TrayTunnelMenuItem>,
    empty_menu_id: &str,
    empty_label: &str,
) -> Result<(), AppError> {
    if items.is_empty() {
        let empty = MenuItem::with_id(app, empty_menu_id, empty_label, false, None::<&str>)?;
        submenu.append(&empty)?;
        return Ok(());
    }

    for item in items {
        let label = item.label.clone();
        let menu_item = CheckMenuItem::with_id(
            app,
            item.menu_id.clone(),
            item.label,
            item.enabled,
            item.checked,
            None::<&str>,
        )?;
        actions
            .tunnel_actions
            .insert(item.menu_id.clone(), item.action);
        item_handles.tunnel_items.insert(
            item.menu_id,
            TrayTunnelMenuItemHandle {
                handle: menu_item.clone(),
                label,
                enabled: item.enabled,
            },
        );
        submenu.append(&menu_item)?;
    }

    Ok(())
}

/// スコープ別トンネルメニューへ一括操作項目を追加する
fn append_tray_scope_bulk_menu_items(
    app: &tauri::AppHandle,
    submenu: &Submenu<tauri::Wry>,
    actions: &mut TrayMenuActions,
    item_handles: &mut TrayMenuItemHandles,
    source_kind: ConfigSourceKind,
    start_enabled: bool,
    stop_enabled: bool,
) -> Result<(), AppError> {
    let start = MenuItem::with_id(
        app,
        tray_start_all_menu_id_for_source(source_kind),
        "Start All",
        start_enabled,
        None::<&str>,
    )?;
    let stop = MenuItem::with_id(
        app,
        tray_stop_all_menu_id_for_source(source_kind),
        "Stop All",
        stop_enabled,
        None::<&str>,
    )?;

    actions.tunnel_actions.insert(
        tray_start_all_menu_id_for_source(source_kind).to_owned(),
        tray_bulk_action(source_kind, TrayTunnelOperation::StartAll { source_kind }),
    );
    actions.tunnel_actions.insert(
        tray_stop_all_menu_id_for_source(source_kind).to_owned(),
        tray_bulk_action(source_kind, TrayTunnelOperation::StopAll { source_kind }),
    );
    item_handles.bulk_items.insert(
        tray_start_all_menu_id_for_source(source_kind).to_owned(),
        TrayBulkMenuItemHandle {
            handle: start.clone(),
            enabled: start_enabled,
        },
    );
    item_handles.bulk_items.insert(
        tray_stop_all_menu_id_for_source(source_kind).to_owned(),
        TrayBulkMenuItemHandle {
            handle: stop.clone(),
            enabled: stop_enabled,
        },
    );

    submenu.append(&start)?;
    submenu.append(&stop)?;
    submenu.append(&PredefinedMenuItem::separator(app)?)?;

    Ok(())
}

/// スコープ別トンネルメニューへ設定エラー表示を追加する
fn append_tray_config_error_item(
    app: &tauri::AppHandle,
    submenu: &Submenu<tauri::Wry>,
    menu_id: &str,
) -> Result<(), AppError> {
    let invalid = MenuItem::with_id(app, menu_id, "Config has errors", false, None::<&str>)?;

    submenu.append(&PredefinedMenuItem::separator(app)?)?;
    submenu.append(&invalid)?;

    Ok(())
}

/// 接続状態からトレイアイコン種別を決定する
fn tray_icon_kind(statuses: &[ScopedRuntimeStatus]) -> TrayIconKind {
    if statuses
        .iter()
        .any(|status| status.status.process_state == ProcessState::Running)
    {
        TrayIconKind::Active
    } else {
        TrayIconKind::Idle
    }
}

/// トレイアイコン種別に対応する画像を読み込む
fn tray_icon_image(kind: TrayIconKind) -> Result<Image<'static>, AppError> {
    let bytes = match kind {
        TrayIconKind::Idle => TRAY_ICON_IDLE_BYTES,
        TrayIconKind::Active => TRAY_ICON_ACTIVE_BYTES,
    };

    Ok(Image::from_bytes(bytes)?.to_owned())
}

/// スコープ別の通常トンネル項目を生成する
fn tray_tunnel_menu_items_for_scope(
    config: &EffectiveConfig,
    status_lookup: &RuntimeStatusLookup<'_>,
    validation: &ValidationReport,
    source_kind: ConfigSourceKind,
) -> Vec<TrayTunnelMenuItem> {
    tray_tunnel_menu_items_matching(
        config,
        status_lookup,
        validation,
        tray_tunnel_menu_id_prefix_for_source(source_kind),
        TrayTunnelLabelStyle::NameOnly,
        |resolved, _runtime_id| resolved.source.kind == source_kind,
    )
}

/// お気に入りトンネルをトレイメニュー項目へ変換する
fn tray_favorite_tunnel_menu_items(
    config: &EffectiveConfig,
    status_lookup: &RuntimeStatusLookup<'_>,
    validation: &ValidationReport,
    preferences: &AppPreferences,
) -> Vec<TrayTunnelMenuItem> {
    let favorite_runtime_ids = preferences
        .favorite_tunnel_runtime_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();

    tray_tunnel_menu_items_matching(
        config,
        status_lookup,
        validation,
        TRAY_FAVORITE_TUNNEL_ITEM_PREFIX,
        TrayTunnelLabelStyle::WithSource,
        |_resolved, runtime_id| favorite_runtime_ids.contains(runtime_id),
    )
}

/// 条件に一致する設定済みトンネルをトレイメニュー項目へ変換する
fn tray_tunnel_menu_items_matching<F>(
    config: &EffectiveConfig,
    status_lookup: &RuntimeStatusLookup<'_>,
    validation: &ValidationReport,
    menu_id_prefix: &str,
    label_style: TrayTunnelLabelStyle,
    include_tunnel: F,
) -> Vec<TrayTunnelMenuItem>
where
    F: Fn(&ResolvedTunnelConfig, &str) -> bool,
{
    let global_can_start = validation_is_valid_for_source(validation, ConfigSourceKind::Global);
    let local_can_start = validation_is_valid_for_source(validation, ConfigSourceKind::Local);
    let mut runtime_id_cache = RuntimeIdCache::default();
    let mut items = config
        .tunnels
        .iter()
        .enumerate()
        .filter_map(|(index, resolved)| {
            let runtime_id = runtime_id_cache.runtime_id_for_resolved_tunnel(resolved);
            if !include_tunnel(resolved, &runtime_id) {
                return None;
            }

            let status = status_lookup.for_resolved_tunnel(resolved, &runtime_id);
            let can_start = match resolved.source.kind {
                ConfigSourceKind::Global => global_can_start,
                ConfigSourceKind::Local => local_can_start,
            };
            let sort_key = tray_tunnel_sort_key(resolved, &runtime_id);
            let item = tray_tunnel_menu_item(
                menu_id_prefix,
                index,
                resolved,
                &runtime_id,
                status,
                can_start,
                label_style,
            );

            Some((sort_key, item))
        })
        .collect::<Vec<_>>();

    items.sort_by(|left, right| left.0.cmp(&right.0));
    items.into_iter().map(|(_, item)| item).collect()
}

/// 保存済みワークスペースをトレイメニュー項目へ変換する
fn tray_workspace_menu_items(preferences: &AppPreferences) -> Vec<TrayWorkspaceMenuItem> {
    let mut items = Vec::new();

    items.push(match &preferences.active_workspace_path {
        Some(workspace_path) => TrayWorkspaceMenuItem {
            menu_id: TRAY_MENU_CURRENT_WORKSPACE.to_owned(),
            label: format!(
                "Current workspace: {}",
                format_path_for_display(workspace_path)
            ),
            checked: true,
            enabled: false,
            action: None,
        },
        None => TrayWorkspaceMenuItem {
            menu_id: TRAY_MENU_CURRENT_WORKSPACE.to_owned(),
            label: "No workspace selected".to_owned(),
            checked: false,
            enabled: false,
            action: None,
        },
    });

    let mut index = 0;
    for workspace_path in &preferences.workspace_history {
        if preferences.active_workspace_path.as_ref() == Some(workspace_path) {
            continue;
        }

        items.push(TrayWorkspaceMenuItem {
            menu_id: format!("{TRAY_WORKSPACE_ITEM_PREFIX}{index}"),
            label: format_path_for_display(workspace_path),
            checked: false,
            enabled: true,
            action: Some(TrayWorkspaceAction {
                workspace_path: workspace_path.clone(),
            }),
        });
        index += 1;
    }

    items
}

/// 1 件のトンネルをトレイメニュー項目へ変換する
fn tray_tunnel_menu_item(
    menu_id_prefix: &str,
    index: usize,
    resolved: &ResolvedTunnelConfig,
    runtime_id: &str,
    status: Option<&ScopedRuntimeStatus>,
    can_start: bool,
    label_style: TrayTunnelLabelStyle,
) -> TrayTunnelMenuItem {
    let is_running = status
        .map(|status| status.status.process_state == ProcessState::Running)
        .unwrap_or(false);
    let is_stale = status
        .map(|status| status.status.process_state == ProcessState::Stale)
        .unwrap_or(false);
    let operation = if is_running {
        TrayTunnelOperation::Stop
    } else {
        TrayTunnelOperation::Start {
            source_kind: resolved.source.kind,
        }
    };
    let runtime_scope = match operation {
        TrayTunnelOperation::Start { .. } => None,
        TrayTunnelOperation::Stop => status.map(|status| status.runtime_scope),
        TrayTunnelOperation::StartAll { .. } | TrayTunnelOperation::StopAll { .. } => None,
    };

    TrayTunnelMenuItem {
        menu_id: format!("{menu_id_prefix}{index}"),
        label: tray_tunnel_label(
            &resolved.tunnel.name,
            resolved.source.kind,
            is_stale,
            label_style,
        ),
        checked: is_running,
        enabled: is_running || can_start,
        action: TrayTunnelAction {
            id: resolved.tunnel.name.clone(),
            runtime_id: Some(runtime_id.to_owned()),
            runtime_scope,
            operation,
        },
    }
}

/// トレイのトンネル項目の表示順キーを生成する
fn tray_tunnel_sort_key(
    resolved: &ResolvedTunnelConfig,
    runtime_id: &str,
) -> (String, String, String) {
    (
        resolved.tunnel.name.clone(),
        resolved.source.kind.to_string(),
        runtime_id.to_owned(),
    )
}

/// スコープ別トンネル項目の prefix を取得する
fn tray_tunnel_menu_id_prefix_for_source(source_kind: ConfigSourceKind) -> &'static str {
    match source_kind {
        ConfigSourceKind::Global => TRAY_GLOBAL_TUNNEL_ITEM_PREFIX,
        ConfigSourceKind::Local => TRAY_LOCAL_TUNNEL_ITEM_PREFIX,
    }
}

/// スコープ別一括開始項目の menu ID を取得する
fn tray_start_all_menu_id_for_source(source_kind: ConfigSourceKind) -> &'static str {
    match source_kind {
        ConfigSourceKind::Global => TRAY_MENU_GLOBAL_START_ALL,
        ConfigSourceKind::Local => TRAY_MENU_LOCAL_START_ALL,
    }
}

/// スコープ別一括停止項目の menu ID を取得する
fn tray_stop_all_menu_id_for_source(source_kind: ConfigSourceKind) -> &'static str {
    match source_kind {
        ConfigSourceKind::Global => TRAY_MENU_GLOBAL_STOP_ALL,
        ConfigSourceKind::Local => TRAY_MENU_LOCAL_STOP_ALL,
    }
}

/// スコープ別一括操作を生成する
fn tray_bulk_action(
    source_kind: ConfigSourceKind,
    operation: TrayTunnelOperation,
) -> TrayTunnelAction {
    TrayTunnelAction {
        id: source_kind.to_string(),
        runtime_id: None,
        runtime_scope: None,
        operation,
    }
}

/// 指定スコープに検証エラーが存在しないか判定する
fn validation_is_valid_for_source(
    validation: &ValidationReport,
    source_kind: ConfigSourceKind,
) -> bool {
    validation
        .errors
        .iter()
        .all(|error| error.source.kind != source_kind)
}

/// スコープ別一括操作の有効状態を生成する
fn tray_scope_bulk_state(
    config: &EffectiveConfig,
    statuses: &[ScopedRuntimeStatus],
    validation: &ValidationReport,
    source_kind: ConfigSourceKind,
) -> TrayScopeBulkState {
    TrayScopeBulkState {
        start_enabled: validation_is_valid_for_source(validation, source_kind)
            && configured_tunnel_count_for_source(config, source_kind) > 0,
        stop_enabled: tracked_tunnel_count_for_source(statuses, source_kind) > 0,
    }
}

/// 指定スコープの設定済みトンネル件数を取得する
fn configured_tunnel_count_for_source(
    config: &EffectiveConfig,
    source_kind: ConfigSourceKind,
) -> usize {
    config
        .tunnels
        .iter()
        .filter(|resolved| resolved.source.kind == source_kind)
        .count()
}

/// 指定スコープの追跡中トンネル件数を取得する
fn tracked_tunnel_count_for_source(
    statuses: &[ScopedRuntimeStatus],
    source_kind: ConfigSourceKind,
) -> usize {
    statuses
        .iter()
        .filter(|status| status.status.state.source_kind == source_kind)
        .count()
}

/// 指定スコープの設定済みトンネルを操作対象へ変換する
fn configured_tunnel_targets_for_source(
    config: &EffectiveConfig,
    source_kind: ConfigSourceKind,
) -> Vec<OperationTargetInput> {
    let mut runtime_id_cache = RuntimeIdCache::default();

    config
        .tunnels
        .iter()
        .filter(|resolved| resolved.source.kind == source_kind)
        .map(|resolved| OperationTargetInput {
            id: resolved.tunnel.name.clone(),
            runtime_id: Some(runtime_id_cache.runtime_id_for_resolved_tunnel(resolved)),
            runtime_scope: None,
        })
        .collect()
}

/// 指定スコープの追跡中トンネルを操作対象へ変換する
fn tracked_tunnel_targets_for_source(
    statuses: &[ScopedRuntimeStatus],
    source_kind: ConfigSourceKind,
) -> Vec<OperationTargetInput> {
    statuses
        .iter()
        .filter(|status| status.status.state.source_kind == source_kind)
        .map(|status| OperationTargetInput {
            id: status.status.state.name.clone(),
            runtime_id: Some(status.status.state.runtime_id.clone()),
            runtime_scope: Some(status.runtime_scope),
        })
        .collect()
}

/// トレイ表示用のトンネル名を生成する
fn tray_tunnel_label(
    id: &str,
    source: ConfigSourceKind,
    is_stale: bool,
    style: TrayTunnelLabelStyle,
) -> String {
    match (style, is_stale) {
        (TrayTunnelLabelStyle::WithSource, true) => format!("{id} ({source}, stale)"),
        (TrayTunnelLabelStyle::WithSource, false) => format!("{id} ({source})"),
        (TrayTunnelLabelStyle::NameOnly, true) => format!("{id} (stale)"),
        (TrayTunnelLabelStyle::NameOnly, false) => id.to_owned(),
    }
}

/// start / stop 操作を直列化して実行する
fn with_operation_lock<T, F>(
    operation_lock: &OperationLockState,
    operation: F,
) -> Result<T, AppError>
where
    F: FnOnce() -> Result<T, AppError>,
{
    let _guard = operation_lock
        .0
        .lock()
        .expect("operation lock should not be poisoned");

    operation()
}

/// メインウィンドウを表示する
fn show_main_window(app: &tauri::AppHandle) -> Result<(), AppError> {
    set_dock_visibility(app, true)?;

    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        window.unminimize()?;
        window.show()?;
        window.set_focus()?;
    }

    Ok(())
}

/// メインウィンドウをトレイへ隠す
fn hide_window_to_tray(app: &tauri::AppHandle, label: &str) -> Result<(), AppError> {
    if let Some(window) = app.get_webview_window(label) {
        window.hide()?;
    }

    apply_hidden_window_dock_visibility(app)
}

/// 非表示中の Dock 表示設定を反映する
fn apply_hidden_window_dock_visibility(app: &tauri::AppHandle) -> Result<(), AppError> {
    let runtime_paths = resolve_runtime_paths(app, None)?;
    set_dock_visibility(
        app,
        runtime_paths.preferences.show_dock_icon_when_window_hidden,
    )
}

/// 非表示中の Dock 表示設定を保存して現在状態へ反映する
fn toggle_hidden_window_dock_preference(app: &tauri::AppHandle) -> Result<bool, AppError> {
    let app_config_dir = app_config_dir(app)?;
    let preferences_path = preferences_path_from_app_config_dir(&app_config_dir);
    let mut preferences = read_preferences_file(&preferences_path)?;

    normalize_loaded_preferences(&mut preferences);
    preferences.show_dock_icon_when_window_hidden = !preferences.show_dock_icon_when_window_hidden;

    let runtime_paths = runtime_paths_from_preferences(&app_config_dir, preferences)?;
    write_preferences_file(&preferences_path, &runtime_paths.preferences)?;
    apply_window_state_dock_visibility(
        app,
        runtime_paths.preferences.show_dock_icon_when_window_hidden,
    )?;

    Ok(runtime_paths.preferences.show_dock_icon_when_window_hidden)
}

/// 現在のウィンドウ表示状態に応じて Dock 表示設定を反映する
fn apply_window_state_dock_visibility(
    app: &tauri::AppHandle,
    show_when_window_hidden: bool,
) -> Result<(), AppError> {
    let is_window_visible = app
        .get_webview_window(MAIN_WINDOW_LABEL)
        .map(|window| window.is_visible())
        .transpose()?
        .unwrap_or(false);

    set_dock_visibility(app, is_window_visible || show_when_window_hidden)
}

/// Dock 表示状態を切り替える
#[cfg(target_os = "macos")]
fn set_dock_visibility(app: &tauri::AppHandle, visible: bool) -> Result<(), AppError> {
    app.set_dock_visibility(visible)?;
    if visible {
        restore_runtime_dock_icon(app)?;
    }

    Ok(())
}

/// Dock 再表示後に実行時アイコンを復元する
#[cfg(target_os = "macos")]
fn restore_runtime_dock_icon(app: &tauri::AppHandle) -> Result<(), AppError> {
    app.run_on_main_thread(set_runtime_dock_icon)?;

    // Dock の再表示は macOS 側で非同期に完了するため、完了後にもアイコンを再適用する
    let app = app.clone();
    let _ = thread::Builder::new()
        .name("dock-icon-restore".to_owned())
        .spawn(move || {
            thread::sleep(Duration::from_millis(250));
            let _ = app.run_on_main_thread(set_runtime_dock_icon);
        });

    Ok(())
}

/// Dock 表示状態を切り替える
#[cfg(not(target_os = "macos"))]
fn set_dock_visibility(_app: &tauri::AppHandle, _visible: bool) -> Result<(), AppError> {
    Ok(())
}

/// 終了確認の状態を共有する
#[derive(Debug, Clone, Default)]
struct QuitConfirmationStateHandle(Arc<Mutex<QuitConfirmationState>>);

impl QuitConfirmationStateHandle {
    /// 終了確認の状態を取得する
    fn get(&self) -> QuitConfirmationState {
        *self
            .0
            .lock()
            .expect("quit confirmation state should not be poisoned")
    }

    /// 終了確認の状態を更新する
    fn set(&self, state: QuitConfirmationState) {
        *self
            .0
            .lock()
            .expect("quit confirmation state should not be poisoned") = state;
    }
}

/// 終了確認の進行状態を表現する
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum QuitConfirmationState {
    #[default]
    Idle,
    Prompting,
    Proceeding,
}

/// ユーザーが要求した終了種別を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
enum QuitRequest {
    AppExit,
}

/// 終了確認ダイアログの選択結果を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuitDialogAction {
    StopAndQuit,
    QuitOnly,
    Cancel,
}

/// 終了時に停止または削除するトンネルを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct QuitTunnelTarget {
    id: String,
    runtime_id: String,
    runtime_scope: RuntimeScope,
    state_path: PathBuf,
    process_state: ProcessState,
}

impl QuitTunnelTarget {
    /// 終了処理の表示用 ID を生成する
    fn display_id(&self) -> String {
        runtime_status_key(self.runtime_scope, &self.id)
    }
}

/// 終了時停止処理の失敗を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct QuitStopFailure {
    id: String,
    message: String,
}

/// runtime 停止処理の失敗を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct RuntimeStopFailure {
    id: String,
    message: String,
}

/// 終了時に扱うトンネルを状態別に保持する
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct QuitTunnelTargets {
    running: Vec<QuitTunnelTarget>,
    stale: Vec<QuitTunnelTarget>,
}

/// 終了時に起動中トンネルを扱う方針を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuitRunningTunnelsAction {
    StopAndQuit,
    QuitOnly,
    Prompt,
}

/// 終了時の対象とアプリ設定を保持する
#[derive(Debug, Clone, PartialEq, Eq)]
struct QuitTunnelContext {
    targets: QuitTunnelTargets,
    running_action: QuitRunningTunnelsAction,
}

/// 終了イベントに応じて停止確認を制御する
fn handle_quit_confirmation_event(
    app: &tauri::AppHandle,
    event: tauri::RunEvent,
    quit_state: QuitConfirmationStateHandle,
) {
    match event {
        tauri::RunEvent::ExitRequested { api, .. } => {
            handle_exit_requested(app, api, quit_state);
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } => {
            handle_close_requested(app, api, &label);
        }
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => {
            handle_reopen_requested(app);
        }
        _ => {}
    }
}

/// アプリ再起動要求に応じてメインウィンドウを復帰する
#[cfg(target_os = "macos")]
fn handle_reopen_requested(app: &tauri::AppHandle) {
    let _ = show_main_window(app);
}

/// アプリ終了要求に対する停止確認を開始する
fn handle_exit_requested(
    app: &tauri::AppHandle,
    api: tauri::ExitRequestApi,
    quit_state: QuitConfirmationStateHandle,
) {
    if should_prevent_quit(app, quit_state, QuitRequest::AppExit) {
        api.prevent_exit();
    }
}

/// ウィンドウ終了要求に対する停止確認を開始する
fn handle_close_requested(app: &tauri::AppHandle, api: tauri::CloseRequestApi, label: &str) {
    api.prevent_close();
    let _ = hide_window_to_tray(app, label);
}

/// 終了を一時停止して確認を出す必要があるか判定する
fn should_prevent_quit(
    app: &tauri::AppHandle,
    quit_state: QuitConfirmationStateHandle,
    request: QuitRequest,
) -> bool {
    match quit_state.get() {
        QuitConfirmationState::Proceeding => return false,
        QuitConfirmationState::Prompting => return true,
        QuitConfirmationState::Idle => quit_state.set(QuitConfirmationState::Prompting),
    }

    let worker_app = app.clone();
    let worker_quit_state = quit_state.clone();
    let result = app.state::<BackgroundCommandState>().run_quit(move || {
        let app = &worker_app;
        let operation_lock = app.state::<OperationLockState>();
        // 受付済みの起動と実行中の自動復旧が状態を保存してから終了対象を収集する
        let context = with_operation_lock(&operation_lock, || collect_quit_tunnel_context(app))?;
        if !handle_collected_quit_context(app, worker_quit_state.clone(), request.clone(), context)
        {
            perform_confirmed_quit(app.clone(), worker_quit_state, request);
        }
        Ok(())
    });

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = result.await {
            show_quit_error_dialog(
                app,
                quit_state,
                QUIT_ERROR_TITLE,
                format!("終了前の状態確認に失敗しました。\n\n{error}"),
            );
        }
    });

    true
}

/// 収集した終了対象と設定に応じて自動掃除、停止、確認を行う
fn handle_collected_quit_context(
    app: &tauri::AppHandle,
    quit_state: QuitConfirmationStateHandle,
    request: QuitRequest,
    context: QuitTunnelContext,
) -> bool {
    let targets = context.targets;

    if let Err(failure) = stop_quit_tunnel_targets(&targets.stale) {
        show_quit_error_dialog(
            app.clone(),
            quit_state,
            QUIT_STALE_CLEANUP_ERROR_TITLE,
            quit_stale_cleanup_failure_message(&failure),
        );
        return true;
    }

    if targets.running.is_empty() {
        return false;
    }

    match context.running_action {
        QuitRunningTunnelsAction::StopAndQuit => match stop_quit_tunnel_targets(&targets.running) {
            Ok(()) => perform_confirmed_quit(app.clone(), quit_state, request),
            Err(failure) => show_quit_error_dialog(
                app.clone(),
                quit_state,
                QUIT_ERROR_TITLE,
                quit_stop_failure_message(&failure),
            ),
        },
        QuitRunningTunnelsAction::QuitOnly => {
            perform_confirmed_quit(app.clone(), quit_state, request)
        }
        QuitRunningTunnelsAction::Prompt => {
            show_quit_confirmation_dialog(app.clone(), quit_state, request, targets.running);
        }
    }

    true
}

/// 終了時に停止または削除する対象と設定を収集する
fn collect_quit_tunnel_context(app: &tauri::AppHandle) -> Result<QuitTunnelContext, AppError> {
    let runtime_paths = resolve_runtime_paths(app, None)?;
    let targets = collect_visible_quit_tunnel_targets(&runtime_paths)?;
    let running_action = quit_running_tunnels_action(&runtime_paths.preferences);

    Ok(QuitTunnelContext {
        targets,
        running_action,
    })
}

/// アプリ設定から終了時の起動中トンネル処理を決定する
fn quit_running_tunnels_action(preferences: &AppPreferences) -> QuitRunningTunnelsAction {
    if preferences.confirm_running_tunnels_on_quit {
        return QuitRunningTunnelsAction::Prompt;
    }

    match preferences.running_tunnels_on_quit_default_action {
        RunningTunnelsOnQuitDefaultAction::Stop => QuitRunningTunnelsAction::StopAndQuit,
        RunningTunnelsOnQuitDefaultAction::Keep => QuitRunningTunnelsAction::QuitOnly,
    }
}

/// 表示中スコープの tracked tunnel を終了処理対象へ変換する
fn collect_visible_quit_tunnel_targets(
    paths: &RuntimePaths,
) -> Result<QuitTunnelTargets, AppError> {
    let statuses = load_scoped_runtime_statuses(paths)?;
    quit_tunnel_targets_from_statuses(paths, &statuses)
}

/// runtime 状態を終了処理対象へ変換する
fn quit_tunnel_targets_from_statuses(
    paths: &RuntimePaths,
    statuses: &[ScopedRuntimeStatus],
) -> Result<QuitTunnelTargets, AppError> {
    let mut targets = QuitTunnelTargets::default();

    for status in statuses {
        let state_path = state_path_for_runtime_scope(paths, status.runtime_scope)?;
        let target = QuitTunnelTarget {
            id: status.status.state.name.clone(),
            runtime_id: status.status.state.runtime_id.clone(),
            runtime_scope: status.runtime_scope,
            state_path: state_path.to_path_buf(),
            process_state: status.status.process_state,
        };

        match status.status.process_state {
            ProcessState::Running => targets.running.push(target),
            ProcessState::Stale => targets.stale.push(target),
        }
    }

    Ok(targets)
}

/// 終了確認ダイアログを表示する
#[cfg(target_os = "macos")]
fn show_quit_confirmation_dialog(
    app: tauri::AppHandle,
    quit_state: QuitConfirmationStateHandle,
    request: QuitRequest,
    targets: Vec<QuitTunnelTarget>,
) {
    let app_for_callback = app.clone();
    let quit_state_for_callback = quit_state.clone();

    let result = app.run_on_main_thread(move || {
        let dialog_result = show_quit_confirmation_ns_alert();
        handle_quit_dialog_result(
            app_for_callback,
            quit_state_for_callback,
            request,
            targets,
            dialog_result.action,
            dialog_result.suppress_confirmation,
        );
    });

    if let Err(error) = result {
        show_quit_error_dialog(
            app,
            quit_state,
            QUIT_ERROR_TITLE,
            format!("終了確認ダイアログを表示できませんでした。\n\n{error}"),
        );
    }
}

/// 終了確認ダイアログを表示する
#[cfg(not(target_os = "macos"))]
fn show_quit_confirmation_dialog(
    app: tauri::AppHandle,
    quit_state: QuitConfirmationStateHandle,
    request: QuitRequest,
    targets: Vec<QuitTunnelTarget>,
) {
    let app_for_callback = app.clone();

    app.dialog()
        .message(quit_confirmation_message())
        .title(QUIT_DIALOG_TITLE)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            QUIT_DIALOG_STOP_LABEL.to_owned(),
            QUIT_DIALOG_KEEP_LABEL.to_owned(),
            QUIT_DIALOG_CANCEL_LABEL.to_owned(),
        ))
        .show_with_result(move |result| {
            handle_quit_dialog_result(
                app_for_callback,
                quit_state,
                request,
                targets,
                quit_dialog_action(&result),
                false,
            );
        });
}

/// 終了確認ダイアログの結果を保持する
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QuitConfirmationDialogResult {
    action: QuitDialogAction,
    suppress_confirmation: bool,
}

/// macOS 標準の抑止チェックボックス付き終了確認を表示する
#[cfg(target_os = "macos")]
fn show_quit_confirmation_ns_alert() -> QuitConfirmationDialogResult {
    let Some(main_thread) = MainThreadMarker::new() else {
        return QuitConfirmationDialogResult {
            action: QuitDialogAction::Cancel,
            suppress_confirmation: false,
        };
    };

    let alert = NSAlert::new(main_thread);
    alert.setMessageText(&NSString::from_str(QUIT_DIALOG_TITLE));
    alert.setInformativeText(&NSString::from_str(quit_confirmation_message()));
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.addButtonWithTitle(&NSString::from_str(QUIT_DIALOG_STOP_LABEL));
    alert.addButtonWithTitle(&NSString::from_str(QUIT_DIALOG_KEEP_LABEL));
    alert.addButtonWithTitle(&NSString::from_str(QUIT_DIALOG_CANCEL_LABEL));
    alert.setShowsSuppressionButton(true);

    if let Some(button) = alert.suppressionButton() {
        button.setTitle(&NSString::from_str(QUIT_DIALOG_SUPPRESSION_LABEL));
    }

    let action = quit_dialog_action_from_ns_alert_response(alert.runModal());
    let suppress_confirmation = alert
        .suppressionButton()
        .is_some_and(|button| button.state() == NSControlStateValueOn);

    QuitConfirmationDialogResult {
        action,
        suppress_confirmation,
    }
}

/// macOS 標準ダイアログの戻り値を内部アクションへ変換する
#[cfg(target_os = "macos")]
fn quit_dialog_action_from_ns_alert_response(
    response: objc2_app_kit::NSModalResponse,
) -> QuitDialogAction {
    if response == NSAlertFirstButtonReturn {
        return QuitDialogAction::StopAndQuit;
    }

    if response == NSAlertSecondButtonReturn {
        return QuitDialogAction::QuitOnly;
    }

    QuitDialogAction::Cancel
}

/// 終了確認ダイアログの本文を生成する
fn quit_confirmation_message() -> &'static str {
    "起動中のポートフォワーディングがあります。\n停止して終了しますか？"
}

/// 終了確認ダイアログの結果を内部処理へ変換する
#[cfg(any(not(target_os = "macos"), test))]
fn quit_dialog_action(result: &MessageDialogResult) -> QuitDialogAction {
    match result {
        MessageDialogResult::Yes => QuitDialogAction::StopAndQuit,
        MessageDialogResult::No => QuitDialogAction::QuitOnly,
        MessageDialogResult::Custom(label) if label == QUIT_DIALOG_STOP_LABEL => {
            QuitDialogAction::StopAndQuit
        }
        MessageDialogResult::Custom(label) if label == QUIT_DIALOG_KEEP_LABEL => {
            QuitDialogAction::QuitOnly
        }
        _ => QuitDialogAction::Cancel,
    }
}

/// 終了確認ダイアログの選択結果を実行する
fn handle_quit_dialog_result(
    app: tauri::AppHandle,
    quit_state: QuitConfirmationStateHandle,
    request: QuitRequest,
    targets: Vec<QuitTunnelTarget>,
    action: QuitDialogAction,
    suppress_confirmation: bool,
) {
    if let Some(default_action) =
        quit_dialog_default_action_preference(action, suppress_confirmation)
        && let Err(error) = persist_quit_confirmation_preference(&app, default_action)
    {
        show_quit_error_dialog(
            app,
            quit_state,
            QUIT_PREFERENCE_ERROR_TITLE,
            format!("終了時確認設定の保存に失敗しました。\n\n{error}"),
        );
        return;
    }

    match action {
        QuitDialogAction::StopAndQuit => match stop_quit_tunnel_targets(&targets) {
            Ok(()) => perform_confirmed_quit(app, quit_state, request),
            Err(failure) => show_quit_error_dialog(
                app,
                quit_state,
                QUIT_ERROR_TITLE,
                quit_stop_failure_message(&failure),
            ),
        },
        QuitDialogAction::QuitOnly => perform_confirmed_quit(app, quit_state, request),
        QuitDialogAction::Cancel => quit_state.set(QuitConfirmationState::Idle),
    }
}

/// ダイアログ結果から保存する終了時既定動作を取得する
fn quit_dialog_default_action_preference(
    action: QuitDialogAction,
    suppress_confirmation: bool,
) -> Option<RunningTunnelsOnQuitDefaultAction> {
    if !suppress_confirmation {
        return None;
    }

    match action {
        QuitDialogAction::StopAndQuit => Some(RunningTunnelsOnQuitDefaultAction::Stop),
        QuitDialogAction::QuitOnly => Some(RunningTunnelsOnQuitDefaultAction::Keep),
        QuitDialogAction::Cancel => None,
    }
}

/// 終了確認を次回から省略する設定を保存する
fn persist_quit_confirmation_preference(
    app: &tauri::AppHandle,
    default_action: RunningTunnelsOnQuitDefaultAction,
) -> Result<(), AppError> {
    let app_config_dir = app_config_dir(app)?;
    let preferences_path = preferences_path_from_app_config_dir(&app_config_dir);
    let mut preferences = read_preferences_file(&preferences_path)?;
    let original_preferences = preferences.clone();

    normalize_loaded_preferences(&mut preferences);
    preferences.confirm_running_tunnels_on_quit = false;
    preferences.running_tunnels_on_quit_default_action = default_action;

    write_preferences_file_if_changed(&preferences_path, &original_preferences, &preferences)
}

/// 終了前に対象トンネルを停止または stale 削除する
fn stop_quit_tunnel_targets(targets: &[QuitTunnelTarget]) -> Result<(), QuitStopFailure> {
    stop_runtime_targets_in_state_file_batches(
        targets,
        |target| target.runtime_id.as_str(),
        |target| target.state_path.as_path(),
        QuitTunnelTarget::display_id,
    )
    .map(|_| ())
    .map_err(|failure| QuitStopFailure {
        id: failure.id,
        message: failure.message,
    })
}

/// 停止失敗時の表示メッセージを生成する
fn quit_stop_failure_message(failure: &QuitStopFailure) -> String {
    format!(
        "{} の停止に失敗したため、終了を中止しました。\n\n{}",
        failure.id, failure.message
    )
}

/// stale 掃除失敗時の表示メッセージを生成する
fn quit_stale_cleanup_failure_message(failure: &QuitStopFailure) -> String {
    format!(
        "{} の stale 状態を削除できなかったため、終了を中止しました。\n\n{}",
        failure.id, failure.message
    )
}

/// 確認済みの終了要求を再実行する
fn perform_confirmed_quit(
    app: tauri::AppHandle,
    quit_state: QuitConfirmationStateHandle,
    request: QuitRequest,
) {
    quit_state.set(QuitConfirmationState::Proceeding);

    match request {
        QuitRequest::AppExit => app.exit(0),
    }
}

/// 終了処理のエラーダイアログを表示する
fn show_quit_error_dialog(
    app: tauri::AppHandle,
    quit_state: QuitConfirmationStateHandle,
    title: &str,
    message: String,
) {
    app.dialog()
        .message(message)
        .title(title)
        .kind(MessageDialogKind::Error)
        .buttons(MessageDialogButtons::Ok)
        .show(move |_| {
            quit_state.set(QuitConfirmationState::Idle);
        });
}

/// フロントエンドから指定するワークスペース選択を表現する
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceSelection {
    workspace_path: Option<String>,
    global_config_path: Option<String>,
    use_global: Option<bool>,
    show_dock_icon_when_window_hidden: Option<bool>,
    confirm_running_tunnels_on_quit: Option<bool>,
    running_tunnels_on_quit_default_action: Option<RunningTunnelsOnQuitDefaultAction>,
    show_tracked_runtime_bar: Option<bool>,
}

/// 確認を省略した終了時の起動中トンネル処理を表現する
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum RunningTunnelsOnQuitDefaultAction {
    #[default]
    Stop,
    Keep,
}

/// アプリ固有の設定を表現する
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct AppPreferences {
    version: u32,
    active_workspace_path: Option<PathBuf>,
    workspace_history: Vec<PathBuf>,
    use_global: bool,
    global_config_path: Option<PathBuf>,
    show_dock_icon_when_window_hidden: bool,
    confirm_running_tunnels_on_quit: bool,
    running_tunnels_on_quit_default_action: RunningTunnelsOnQuitDefaultAction,
    show_tracked_runtime_bar: bool,
    favorite_tunnel_runtime_ids: Vec<String>,
    auto_recover_tunnel_runtime_ids: Vec<String>,
}

/// preferences.toml の新旧キーを読み込むための中間表現を保持する
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AppPreferencesFile {
    version: u32,
    active_workspace_path: Option<PathBuf>,
    workspace_history: Vec<PathBuf>,
    use_global: bool,
    global_config_path: Option<PathBuf>,
    show_dock_icon_when_window_hidden: Option<bool>,
    hide_dock_icon_when_window_hidden: Option<bool>,
    confirm_running_tunnels_on_quit: Option<bool>,
    auto_stop_tunnels_on_quit: Option<bool>,
    running_tunnels_on_quit_default_action: Option<RunningTunnelsOnQuitDefaultAction>,
    show_tracked_runtime_bar: Option<bool>,
    hide_tracked_runtime_bar: Option<bool>,
    favorite_tunnel_runtime_ids: Vec<String>,
    auto_recover_tunnel_runtime_ids: Vec<String>,
}

impl Default for AppPreferences {
    /// 既定のアプリ設定を初期化する
    fn default() -> Self {
        Self {
            version: APP_PREFERENCES_VERSION,
            active_workspace_path: None,
            workspace_history: Vec::new(),
            use_global: true,
            global_config_path: None,
            show_dock_icon_when_window_hidden: true,
            confirm_running_tunnels_on_quit: true,
            running_tunnels_on_quit_default_action: RunningTunnelsOnQuitDefaultAction::Stop,
            show_tracked_runtime_bar: true,
            favorite_tunnel_runtime_ids: Vec::new(),
            auto_recover_tunnel_runtime_ids: Vec::new(),
        }
    }
}

impl Default for AppPreferencesFile {
    /// 既定の読み込み用 preferences を初期化する
    fn default() -> Self {
        Self {
            version: APP_PREFERENCES_VERSION,
            active_workspace_path: None,
            workspace_history: Vec::new(),
            use_global: true,
            global_config_path: None,
            show_dock_icon_when_window_hidden: None,
            hide_dock_icon_when_window_hidden: None,
            confirm_running_tunnels_on_quit: None,
            auto_stop_tunnels_on_quit: None,
            running_tunnels_on_quit_default_action: None,
            show_tracked_runtime_bar: None,
            hide_tracked_runtime_bar: None,
            favorite_tunnel_runtime_ids: Vec::new(),
            auto_recover_tunnel_runtime_ids: Vec::new(),
        }
    }
}

impl From<AppPreferencesFile> for AppPreferences {
    /// 読み込み用 preferences を実効設定へ変換する
    fn from(file: AppPreferencesFile) -> Self {
        Self {
            version: file.version,
            active_workspace_path: file.active_workspace_path,
            workspace_history: file.workspace_history,
            use_global: file.use_global,
            global_config_path: file.global_config_path,
            show_dock_icon_when_window_hidden: file
                .show_dock_icon_when_window_hidden
                .unwrap_or_else(|| {
                    file.hide_dock_icon_when_window_hidden
                        .map(|should_hide| !should_hide)
                        .unwrap_or(true)
                }),
            confirm_running_tunnels_on_quit: file.confirm_running_tunnels_on_quit.unwrap_or_else(
                || {
                    file.auto_stop_tunnels_on_quit
                        .map(|should_auto_stop| !should_auto_stop)
                        .unwrap_or(true)
                },
            ),
            running_tunnels_on_quit_default_action: file
                .running_tunnels_on_quit_default_action
                .unwrap_or_default(),
            show_tracked_runtime_bar: file.show_tracked_runtime_bar.unwrap_or_else(|| {
                file.hide_tracked_runtime_bar
                    .map(|should_hide| !should_hide)
                    .unwrap_or(true)
            }),
            favorite_tunnel_runtime_ids: file.favorite_tunnel_runtime_ids,
            auto_recover_tunnel_runtime_ids: file.auto_recover_tunnel_runtime_ids,
        }
    }
}

impl<'de> Deserialize<'de> for AppPreferences {
    /// 旧キーを含む preferences を肯定形設定へ読み込む
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        AppPreferencesFile::deserialize(deserializer).map(AppPreferences::from)
    }
}

/// 解決済みの実行時パスを表現する
#[derive(Debug, Clone)]
struct RuntimePaths {
    preferences: AppPreferences,
    config_paths: ConfigPaths,
    local_config_path: Option<PathBuf>,
    global_config_display_path: Option<PathBuf>,
    global_state_path: PathBuf,
    workspace_state_path: Option<PathBuf>,
}

/// フロントエンドへ返す解決済みパスを表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PathView {
    workspace_path: String,
    workspace_history: Vec<String>,
    local_config_path: String,
    local_override_config_path: String,
    global_config_path: String,
    use_global: bool,
    global_state_path: String,
    workspace_state_path: String,
    global_state_exists: bool,
    workspace_state_exists: bool,
    show_dock_icon_when_window_hidden: bool,
    confirm_running_tunnels_on_quit: bool,
    running_tunnels_on_quit_default_action: RunningTunnelsOnQuitDefaultAction,
    show_tracked_runtime_bar: bool,
}

/// CLI integration の状態種別を表現する
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum CliIntegrationStatus {
    Installed,
    Missing,
    Conflict,
    Unavailable,
    PermissionDenied,
}

/// CLI integration の表示状態を表現する
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct CliIntegrationView {
    status: CliIntegrationStatus,
    install_path: String,
    target_path: String,
    message: String,
    can_install: bool,
    can_remove: bool,
    manual_install_command: Option<String>,
    manual_remove_command: Option<String>,
}

/// CLI integration が操作するパスを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct CliIntegrationPaths {
    install_path: PathBuf,
    target_path: Option<PathBuf>,
    external_cli_path: Option<PathBuf>,
}

/// CLI integration の内部判定結果を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct CliIntegrationCheck {
    status: CliIntegrationStatus,
    install_path: PathBuf,
    message: String,
    can_install: bool,
    can_remove: bool,
    manual_install_command: Option<String>,
    manual_remove_command: Option<String>,
}

/// ダッシュボード表示に必要な状態を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DashboardState {
    paths: PathView,
    has_config: bool,
    validation: ValidationView,
    tunnels: Vec<TunnelView>,
    tracked_tunnels: Vec<TrackedTunnelView>,
}

/// 設定読込結果と検証結果をまとめて保持する
#[derive(Debug, Clone)]
struct ConfigWithValidation {
    config: Arc<EffectiveConfig>,
    validation: Arc<ValidationReport>,
}

/// ダッシュボード用に再利用可能な設定読込結果を保持する
#[derive(Debug, Clone)]
struct DashboardConfigCache {
    key: DashboardConfigCacheKey,
    value: ConfigWithValidation,
}

/// 設定読込結果の再利用可否を判定するキーを保持する
#[derive(Debug, Clone, PartialEq, Eq)]
struct DashboardConfigCacheKey {
    config_paths: ConfigPaths,
    files: Vec<DashboardConfigFileSnapshot>,
}

/// 設定ファイルの観測済み状態を保持する
#[derive(Debug, Clone, PartialEq, Eq)]
struct DashboardConfigFileSnapshot {
    path: PathBuf,
    state: DashboardConfigFileState,
}

/// 設定ファイルの存在状態と更新情報を保持する
#[derive(Debug, Clone, PartialEq, Eq)]
enum DashboardConfigFileState {
    Missing,
    Present {
        len: u64,
        modified: SystemTime,
        #[cfg(unix)]
        inode: u64,
        #[cfg(unix)]
        changed: (i64, i64),
    },
    Unknown,
}

impl DashboardConfigCacheState {
    /// キャッシュキーが一致する設定読込結果を取得する
    fn get(&self, key: &DashboardConfigCacheKey) -> Option<ConfigWithValidation> {
        self.0
            .lock()
            .expect("dashboard config cache should not be poisoned")
            .as_ref()
            .filter(|cache| &cache.key == key)
            .map(|cache| cache.value.clone())
    }

    /// 設定読込結果をキャッシュへ保存する
    fn set(&self, key: DashboardConfigCacheKey, value: ConfigWithValidation) {
        *self
            .0
            .lock()
            .expect("dashboard config cache should not be poisoned") =
            Some(DashboardConfigCache { key, value });
    }

    /// 保存済みの設定読込結果を破棄する
    fn clear(&self) {
        *self
            .0
            .lock()
            .expect("dashboard config cache should not be poisoned") = None;
    }
}

/// ワークスペース切り替え結果を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceSwitchResult {
    dashboard: DashboardState,
    stopped_count: usize,
}

/// 設定検証結果の表示情報を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ValidationView {
    is_valid: bool,
    errors: Vec<ValidationIssueView>,
    warnings: Vec<ValidationIssueView>,
}

/// 設定検証で検出した問題の表示情報を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ValidationIssueView {
    source: String,
    path: String,
    tunnel_name: Option<String>,
    message: String,
}

/// 設定済みトンネルの表示情報を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TunnelView {
    id: String,
    runtime_id: String,
    enabled: bool,
    is_overridden: bool,
    override_path: Option<String>,
    is_favorite: bool,
    auto_recover_enabled: bool,
    description: Option<String>,
    tags: Vec<String>,
    local_host: String,
    local_port: u16,
    local: String,
    remote_host: String,
    remote_port: u16,
    remote: String,
    ssh_user: String,
    ssh_host: String,
    ssh_port: Option<u16>,
    ssh: String,
    identity_file: Option<String>,
    source: String,
    source_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    shared: Option<TunnelDefinitionView>,
    timeouts: TimeoutView,
    status: Option<RuntimeStatusView>,
}

/// トンネル本体の編集可能な値を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TunnelDefinitionView {
    enabled: bool,
    description: Option<String>,
    tags: Vec<String>,
    local_host: String,
    local_port: u16,
    remote_host: String,
    remote_port: u16,
    ssh_user: String,
    ssh_host: String,
    ssh_port: Option<u16>,
    identity_file: Option<String>,
}

/// 起動中または stale なトンネル状態の表示情報を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TrackedTunnelView {
    id: String,
    runtime_id: String,
    runtime_scope: RuntimeScope,
    runtime_key: String,
    local: String,
    remote: String,
    ssh: String,
    status: RuntimeStatusView,
}

/// runtime 状態の表示情報を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeStatusView {
    runtime_id: String,
    runtime_scope: RuntimeScope,
    runtime_key: String,
    pid: u32,
    state: String,
    source: String,
    source_path: String,
    started_at_unix_seconds: u64,
}

/// タイムアウト設定の表示情報を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TimeoutView {
    connect_timeout_seconds: u32,
    server_alive_interval_seconds: u32,
    server_alive_count_max: u32,
    start_grace_milliseconds: u64,
}

/// トンネル操作結果を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationReport {
    succeeded: Vec<OperationSuccessView>,
    failed: Vec<OperationFailureView>,
}

/// トンネル操作結果と更新後ダッシュボード状態を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationCommandResult {
    report: OperationReport,
    dashboard: Option<DashboardState>,
}

/// 成功したトンネル操作を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationSuccessView {
    id: String,
    message: String,
}

/// 失敗したトンネル操作を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationFailureView {
    id: String,
    message: String,
}

/// フロントエンドへ通知する一括操作の進捗を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationProgressEvent {
    operation_id: String,
    completed_count: usize,
    total_count: usize,
}

/// 設定編集対象のスコープを表現する
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ConfigScopeInput {
    Global,
    Local,
}

impl From<ConfigScopeInput> for ConfigSourceKind {
    /// フロントエンド入力を設定ファイル種別へ変換する
    fn from(scope: ConfigScopeInput) -> Self {
        match scope {
            ConfigScopeInput::Global => Self::Global,
            ConfigScopeInput::Local => Self::Local,
        }
    }
}

/// アプリから編集する設定レイヤーを表現する
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum ConfigEditLayerInput {
    Shared,
    Override,
}

/// runtime 状態ファイルのスコープを表現する
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "lowercase")]
enum RuntimeScope {
    Global,
    Workspace,
}

impl std::fmt::Display for RuntimeScope {
    /// runtime scope の表示用文字列を生成する
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Global => formatter.write_str("global"),
            Self::Workspace => formatter.write_str("workspace"),
        }
    }
}

/// トンネル操作対象を表現する
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OperationTargetInput {
    id: String,
    runtime_id: Option<String>,
    runtime_scope: Option<RuntimeScope>,
}

/// 一括操作の進捗通知を送信する
struct OperationProgressEmitter<'a> {
    app: &'a tauri::AppHandle,
    operation_id: &'a str,
    total_count: usize,
    completed_count: usize,
}

impl<'a> OperationProgressEmitter<'a> {
    /// 一括操作の進捗通知を初期化する
    fn new(app: &'a tauri::AppHandle, operation_id: &'a str, total_count: usize) -> Self {
        Self {
            app,
            operation_id,
            total_count,
            completed_count: 0,
        }
    }

    /// 完了件数を 1 件進めて通知する
    fn advance(&mut self) {
        self.completed_count = self.completed_count.saturating_add(1).min(self.total_count);
        self.emit_current();
    }

    /// 現在の進捗をフロントエンドへ通知する
    fn emit_current(&self) {
        let _ = self.app.emit(
            OPERATION_PROGRESS_EVENT,
            OperationProgressEvent {
                operation_id: self.operation_id.to_owned(),
                completed_count: self.completed_count,
                total_count: self.total_count,
            },
        );
    }
}

/// 開始対象の入力順と解決済み設定を保持する
#[derive(Debug, Clone)]
struct StartOperationTarget {
    index: usize,
    target: OperationTargetInput,
    tunnel: ResolvedTunnelConfig,
}

/// 同一 state file に対する開始対象を保持する
#[derive(Debug, Clone)]
struct StartOperationGroup {
    state_path: PathBuf,
    targets: Vec<StartOperationTarget>,
}

/// 停止対象の入力順と runtime ID を保持する
#[derive(Debug, Clone)]
struct StopOperationTarget {
    index: usize,
    target: OperationTargetInput,
    runtime_id: String,
}

/// 同一 state file に対する停止対象を保持する
#[derive(Debug, Clone)]
struct StopOperationGroup {
    state_path: PathBuf,
    targets: Vec<StopOperationTarget>,
}

/// 一括操作 1 件の結果を保持する
#[derive(Debug, Clone)]
enum OperationOutcome {
    Succeeded(OperationSuccessView),
    Failed(OperationFailureView),
    Skipped,
}

/// 自動復旧 worker の監視状態を保持する
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct AutoRecoverWorkerState {
    notification: AutoRecoverNotificationState,
    pending_confirmations: HashMap<String, AutoRecoverPendingConfirmation>,
    backoffs: HashMap<String, AutoRecoverBackoff>,
}

impl AutoRecoverWorkerState {
    /// 指定 runtime ID の確認待ち、バックオフ、通知抑制を破棄する
    fn reset_runtime(&mut self, runtime_id: &str) {
        self.pending_confirmations.remove(runtime_id);
        self.backoffs.remove(runtime_id);
        self.notification.clear_failure_notifications(runtime_id);
    }
}

/// 自動復旧の重複失敗通知を抑制する状態を保持する
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct AutoRecoverNotificationState {
    notified_failure_keys: HashSet<String>,
}

impl AutoRecoverNotificationState {
    /// 失敗通知が未通知の場合のみ記録する
    fn insert_failure_notification(&mut self, failure: &AutoRecoverOperationFailure) -> bool {
        self.notified_failure_keys
            .insert(auto_recover_failure_key(failure))
    }

    /// 復旧済み runtime ID の過去失敗通知を再通知可能に戻す
    fn clear_failure_notifications(&mut self, runtime_id: &str) {
        self.notified_failure_keys
            .remove(&auto_recover_runtime_failure_key(runtime_id));
    }
}

/// 自動復旧後の状態確認待ちを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct AutoRecoverPendingConfirmation {
    id: String,
    runtime_scope: RuntimeScope,
    confirm_after_unix_seconds: u64,
}

/// 自動復旧の再試行待ちを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct AutoRecoverBackoff {
    failure_count: u32,
    retry_after_unix_seconds: u64,
}

/// 自動復旧で再起動する stale トンネルを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct AutoRecoverTarget {
    id: String,
    runtime_id: String,
    runtime_scope: RuntimeScope,
    state_path: PathBuf,
    tunnel: ResolvedTunnelConfig,
}

/// 自動復旧 worker の操作結果を表現する
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct AutoRecoverReport {
    succeeded: Vec<AutoRecoverOperationSuccess>,
    failed: Vec<AutoRecoverOperationFailure>,
}

impl AutoRecoverReport {
    /// 別レポートの結果を末尾へ追加する
    fn extend(&mut self, other: Self) {
        self.succeeded.extend(other.succeeded);
        self.failed.extend(other.failed);
    }
}

/// 確認済みの自動復旧成功を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct AutoRecoverOperationSuccess {
    id: String,
    runtime_id: String,
    message: String,
}

/// 自動復旧の失敗を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct AutoRecoverOperationFailure {
    id: String,
    runtime_id: String,
    message: String,
}

/// runtime scope を付与したトンネル状態を表現する
#[derive(Debug, Clone)]
struct ScopedRuntimeStatus {
    runtime_scope: RuntimeScope,
    status: TunnelRuntimeStatus,
}

/// ワークスペース切り替え前に停止するトンネルを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkspaceSwitchStopTarget {
    id: String,
    runtime_id: String,
    runtime_scope: RuntimeScope,
    state_path: PathBuf,
}

impl WorkspaceSwitchStopTarget {
    /// 表示用 ID を生成する
    fn display_id(&self) -> String {
        runtime_status_key(self.runtime_scope, &self.id)
    }
}

/// 設定追加フォームから受け取るトンネル入力を表現する
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TunnelInput {
    id: String,
    #[serde(default = "default_enabled_input")]
    enabled: bool,
    description: Option<String>,
    tags: Vec<String>,
    local_host: String,
    local_port: u16,
    remote_host: String,
    remote_port: u16,
    ssh_user: String,
    ssh_host: String,
    ssh_port: Option<u16>,
    identity_file: Option<String>,
    #[serde(default)]
    timeouts: Option<TunnelTimeoutInput>,
}

impl TunnelInput {
    /// 入力値を中核機能のトンネル設定へ変換する
    fn into_tunnel_config(self) -> TunnelConfig {
        TunnelConfig {
            name: trimmed_required(self.id),
            enabled: self.enabled,
            description: trimmed_optional(self.description),
            tags: self.tags.into_iter().map(trimmed_required).collect(),
            local_host: Some(trimmed_required(self.local_host)),
            local_port: self.local_port,
            remote_host: trimmed_required(self.remote_host),
            remote_port: self.remote_port,
            ssh_user: trimmed_required(self.ssh_user),
            ssh_host: trimmed_required(self.ssh_host),
            ssh_port: self.ssh_port,
            identity_file: trimmed_identity_file(self.identity_file),
            timeouts: self
                .timeouts
                .map(TunnelTimeoutInput::into_timeout_config)
                .unwrap_or_default(),
        }
    }
}

/// 旧フロントエンド入力の enabled 既定値を返す
fn default_enabled_input() -> bool {
    true
}

/// 設定追加入力から受け取るタイムアウト上書きを表現する
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TunnelTimeoutInput {
    connect_timeout_seconds: Option<u32>,
    server_alive_interval_seconds: Option<u32>,
    server_alive_count_max: Option<u32>,
    start_grace_milliseconds: Option<u64>,
}

impl TunnelTimeoutInput {
    /// 入力値を中核機能のタイムアウト設定へ変換する
    fn into_timeout_config(self) -> TimeoutConfig {
        TimeoutConfig {
            connect_timeout_seconds: self.connect_timeout_seconds,
            server_alive_interval_seconds: self.server_alive_interval_seconds,
            server_alive_count_max: self.server_alive_count_max,
            start_grace_milliseconds: self.start_grace_milliseconds,
        }
    }
}

/// SSHコマンド取り込みプレビューを表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SshImportPreview {
    forwards: Vec<SshImportForwardPreview>,
    ssh_user: String,
    ssh_host: String,
    ssh_port: Option<u16>,
    identity_file: Option<String>,
    timeouts: SshImportTimeoutPreview,
    warnings: Vec<SshImportWarningView>,
}

/// SSHコマンド取り込みプレビューのローカルフォワードを表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SshImportForwardPreview {
    local_host: String,
    local_port: u16,
    remote_host: String,
    remote_port: u16,
}

/// SSHコマンド取り込みプレビューのタイムアウト設定を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SshImportTimeoutPreview {
    connect_timeout_seconds: Option<u32>,
    server_alive_interval_seconds: Option<u32>,
    server_alive_count_max: Option<u32>,
    start_grace_milliseconds: Option<u64>,
}

/// SSHコマンド取り込み時の警告を表現する
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SshImportWarningView {
    option: String,
    message: String,
}

/// 複製フォームから受け取る差し替え対象のトンネル入力を表現する
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DuplicateTunnelInput {
    id: String,
    description: Option<String>,
    tags: Vec<String>,
    local_host: String,
    local_port: u16,
    remote_host: String,
    remote_port: u16,
    ssh_user: String,
    ssh_host: String,
    ssh_port: Option<u16>,
    identity_file: Option<String>,
}

impl DuplicateTunnelInput {
    /// 複製元設定へ入力値を適用したトンネル設定を生成する
    fn into_tunnel_config(self, mut source: TunnelConfig) -> TunnelConfig {
        source.name = trimmed_required(self.id);
        source.description = trimmed_optional(self.description);
        source.tags = self.tags.into_iter().map(trimmed_required).collect();
        source.local_host = Some(trimmed_required(self.local_host));
        source.local_port = self.local_port;
        source.remote_host = trimmed_required(self.remote_host);
        source.remote_port = self.remote_port;
        source.ssh_user = trimmed_required(self.ssh_user);
        source.ssh_host = trimmed_required(self.ssh_host);
        source.ssh_port = self.ssh_port;
        source.identity_file = trimmed_identity_file(self.identity_file);

        source
    }
}

/// Tauri command の失敗理由を表現する
#[derive(Debug, Error)]
enum AppError {
    #[error("アプリ設定ディレクトリを解決できませんでした: {0}")]
    AppConfigDir(tauri::Error),
    #[error("HOME が未設定のため、グローバル設定ファイルの既定パスを解決できません")]
    MissingGlobalConfigPath,
    #[error("HOME が未設定のため、状態ファイルの既定パスを解決できません")]
    MissingStatePath,
    #[error("local 設定を操作するにはワークスペースを選択してください")]
    MissingWorkspace,
    #[error(
        "ワークスペースディレクトリが存在しません: {}",
        format_path_for_display(.path)
    )]
    WorkspaceNotFound { path: PathBuf },
    #[error(
        "アプリ設定を読み込めませんでした: {}: {source}",
        format_path_for_display(.path)
    )]
    PreferencesRead {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "アプリ設定を解析できませんでした: {}: {source}",
        format_path_for_display(.path)
    )]
    PreferencesParse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error(
        "アプリ設定をシリアライズできませんでした: {}: {source}",
        format_path_for_display(.path)
    )]
    PreferencesSerialize {
        path: PathBuf,
        source: toml::ser::Error,
    },
    #[error(
        "アプリ設定ディレクトリを作成できませんでした: {}: {source}",
        format_path_for_display(.path)
    )]
    PreferencesCreateDir {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "アプリ設定を書き込めませんでした: {}: {source}",
        format_path_for_display(.path)
    )]
    PreferencesWrite {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "初回起動用のグローバル設定ディレクトリを作成できませんでした: {}: {source}",
        format_path_for_display(.path)
    )]
    InitialGlobalConfigCreateDir {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "初回起動用のグローバル設定を書き込めませんでした: {}: {source}",
        format_path_for_display(.path)
    )]
    InitialGlobalConfigWrite {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("入力が不正です: {0}")]
    InvalidInput(String),
    #[error("設定にエラーがあります: {0}")]
    InvalidConfig(String),
    #[error("旧ワークスペースのポートフォワーディングを停止できませんでした: {id}: {message}")]
    WorkspaceSwitchStop { id: String, message: String },
    #[error("アプリ操作に失敗しました: {0}")]
    Tauri(#[from] tauri::Error),
    #[error(transparent)]
    ConfigLoad(#[from] ConfigLoadError),
    #[error(transparent)]
    ConfigEdit(#[from] ConfigEditError),
    #[error(transparent)]
    Runtime(#[from] TunnelRuntimeError),
}

/// 定期更新で前回と同じ表示を利用できる条件を保持する。
/// ファイルが同じでもプロセスは終了し得るため、待ち受けは毎回確認する。
#[derive(Debug)]
struct MonitorSnapshot {
    files: Vec<DashboardConfigFileSnapshot>,
    listeners: Vec<(u32, u16)>,
}

impl MonitorSnapshot {
    fn capture(preferences: DashboardConfigFileSnapshot, paths: &RuntimePaths) -> Self {
        let mut files = dashboard_config_file_snapshots(&paths.config_paths);
        files.push(preferences);
        files.push(dashboard_config_file_snapshot(&paths.global_state_path));
        if let Some(path) = &paths.workspace_state_path {
            files.push(dashboard_config_file_snapshot(path));
        }

        Self {
            files,
            listeners: Vec::new(),
        }
    }

    /// stale の再確認や復旧処理を省略しない。
    fn with_statuses(mut self, statuses: &[ScopedRuntimeStatus]) -> Option<Self> {
        for scoped in statuses {
            if scoped.status.process_state != ProcessState::Running {
                return None;
            }

            let state = &scoped.status.state;
            self.listeners.push((state.pid, state.local_port));
        }

        Some(self)
    }

    fn unchanged(&self) -> bool {
        for file in &self.files {
            if matches!(file.state, DashboardConfigFileState::Unknown)
                || dashboard_config_file_state(&file.path) != file.state
            {
                return false;
            }
        }

        #[cfg(target_os = "macos")]
        {
            self.listeners
                .iter()
                .all(|&(pid, port)| fwd_deck_core::tunnel::macos_has_listener(pid, port))
        }

        #[cfg(not(target_os = "macos"))]
        {
            self.listeners.is_empty()
        }
    }
}

/// 設定の読み取り中に変更があれば次の監視周期で再取得できるよう、先に更新情報を保存する。
fn monitor_paths(app: &tauri::AppHandle) -> Result<(RuntimePaths, MonitorSnapshot), AppError> {
    let preferences = dashboard_config_file_snapshot(&preferences_path_from_app_config_dir(
        &app_config_dir(app)?,
    ));
    let paths = resolve_runtime_paths(app, None)?;
    let snapshot = MonitorSnapshot::capture(preferences, &paths);
    Ok((paths, snapshot))
}

/// 画面の定期更新でのみ前回の表示を再利用する。
#[derive(Default)]
struct DashboardPollState(Mutex<Option<MonitorSnapshot>>);

#[tauri::command]
fn poll_dashboard(app: tauri::AppHandle) -> Result<Option<DashboardState>, String> {
    command_result(poll_dashboard_inner(&app))
}

fn poll_dashboard_inner(app: &tauri::AppHandle) -> Result<Option<DashboardState>, AppError> {
    let state = app.state::<DashboardPollState>();
    {
        let mut previous = state
            .0
            .lock()
            .expect("dashboard poll state should not be poisoned");
        if previous.as_ref().is_some_and(MonitorSnapshot::unchanged) {
            return Ok(None);
        }

        *previous = None;
    }

    let (paths, snapshot) = monitor_paths(app)?;
    bootstrap_initial_global_config_for_app(app, &paths)?;
    let (config, statuses) = load_dashboard_inputs(app, &paths)?;
    let next = snapshot.with_statuses(&statuses);
    let dashboard = build_dashboard_state(paths, &config.config, statuses, &config.validation);

    *state
        .0
        .lock()
        .expect("dashboard poll state should not be poisoned") = next;
    Ok(Some(dashboard))
}

/// ダッシュボード表示に必要な情報を取得する
#[tauri::command]
fn load_dashboard(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
) -> Result<DashboardState, String> {
    command_result(load_dashboard_inner(&app, paths))
}

/// ワークスペースを切り替えて旧ワークスペース由来のトンネルを停止する
#[tauri::command]
fn switch_workspace(
    app: tauri::AppHandle,
    operation_lock: tauri::State<'_, OperationLockState>,
    paths: WorkspaceSelection,
) -> Result<WorkspaceSwitchResult, String> {
    let result = with_operation_lock(&operation_lock, || switch_workspace_inner(&app, paths));
    let _ = rebuild_tray_menu(&app);

    command_result(result)
}

/// 指定トンネルを開始する
#[tauri::command]
fn start_tunnels(
    app: tauri::AppHandle,
    operation_lock: tauri::State<'_, OperationLockState>,
    paths: Option<WorkspaceSelection>,
    targets: Vec<OperationTargetInput>,
    operation_id: String,
) -> Result<OperationCommandResult, String> {
    let result = with_operation_lock(&operation_lock, || {
        start_tunnels_with_dashboard_inner(&app, paths, targets, &operation_id)
    });
    finish_tunnel_operation(&app, result)
}

/// 指定トンネルを停止する
#[tauri::command]
fn stop_tunnels(
    app: tauri::AppHandle,
    operation_lock: tauri::State<'_, OperationLockState>,
    paths: Option<WorkspaceSelection>,
    targets: Vec<OperationTargetInput>,
    operation_id: String,
) -> Result<OperationCommandResult, String> {
    let result = with_operation_lock(&operation_lock, || {
        stop_tunnels_with_dashboard_inner(&app, paths, targets, &operation_id)
    });
    finish_tunnel_operation(&app, result)
}

/// 設定ファイルへトンネルを追加する
#[tauri::command]
fn add_tunnel_entry(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    scope: ConfigScopeInput,
    tunnel: TunnelInput,
) -> Result<DashboardState, String> {
    let result = add_tunnel_entry_inner(&app, paths, scope, tunnel);
    let _ = rebuild_tray_menu(&app);

    command_result(result)
}

/// 設定ファイルへ複数トンネルを追加する
#[tauri::command]
fn add_tunnel_entries(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    scope: ConfigScopeInput,
    tunnels: Vec<TunnelInput>,
) -> Result<DashboardState, String> {
    let result = add_tunnel_entries_inner(&app, paths, scope, tunnels);
    let _ = rebuild_tray_menu(&app);

    command_result(result)
}

/// SSHコマンドを解析して取り込みプレビューを返す
#[tauri::command]
fn parse_ssh_import_command(command: String) -> Result<SshImportPreview, String> {
    command_result(parse_ssh_import_command_inner(&command))
}

/// 既存トンネルを複製して設定ファイルへ追加する
#[tauri::command]
fn duplicate_tunnel_entry(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    source_scope: ConfigScopeInput,
    target_scope: ConfigScopeInput,
    source_id: String,
    duplicate: DuplicateTunnelInput,
) -> Result<DashboardState, String> {
    let result = duplicate_tunnel_entry_inner(
        &app,
        paths,
        source_scope,
        target_scope,
        &source_id,
        duplicate,
    );
    let _ = rebuild_tray_menu(&app);

    command_result(result)
}

/// 設定ファイル内の既存トンネルを更新する
#[tauri::command]
fn update_tunnel_entry(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    scope: ConfigScopeInput,
    layer: ConfigEditLayerInput,
    id: String,
    tunnel: TunnelInput,
) -> Result<DashboardState, String> {
    let result = update_tunnel_entry_inner(&app, paths, scope, layer, &id, tunnel);
    let _ = rebuild_tray_menu(&app);

    command_result(result)
}

/// 設定ファイルからトンネルを削除する
#[tauri::command]
fn remove_tunnel_entry(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    scope: ConfigScopeInput,
    id: String,
) -> Result<DashboardState, String> {
    let result = remove_tunnel_entry_inner(&app, paths, scope, &id);
    let _ = rebuild_tray_menu(&app);

    command_result(result)
}

/// local override からトンネル上書きを解除する
#[tauri::command]
fn remove_tunnel_override_entry(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    id: String,
) -> Result<DashboardState, String> {
    let result = remove_tunnel_override_entry_inner(&app, paths, &id);
    let _ = rebuild_tray_menu(&app);

    command_result(result)
}

/// トンネルのお気に入り状態を保存する
#[tauri::command]
fn set_tunnel_favorite(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    runtime_id: String,
    is_favorite: bool,
) -> Result<PathView, String> {
    let result = set_tunnel_favorite_inner(&app, paths, &runtime_id, is_favorite);
    if result.is_ok() {
        refresh_tray_favorite_items_in_background(app.clone());
    }

    command_result(result)
}

/// トンネルの自動復旧状態を保存する
#[tauri::command]
fn set_tunnel_auto_recover(
    app: tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    runtime_id: String,
    enabled: bool,
) -> Result<PathView, String> {
    let result = set_tunnel_auto_recover_inner(&app, paths, &runtime_id, enabled);
    if result.is_ok() {
        let _ = refresh_tray_menu_in_place_or_rebuild(&app);
    }

    command_result(result)
}

/// ワークスペース履歴から指定パスを削除する
#[tauri::command]
fn remove_workspace_history_entry(
    app: tauri::AppHandle,
    workspace_path: String,
) -> Result<PathView, String> {
    command_result(remove_workspace_history_entry_inner(&app, &workspace_path))
}

/// アプリの同期コマンドを直列化したバックグラウンド処理へ委譲する
fn run_app_command<T, F>(
    app: tauri::AppHandle,
    command: F,
) -> impl Future<Output = Result<T, String>> + Send + 'static
where
    T: Send + 'static,
    F: FnOnce(&tauri::AppHandle) -> Result<T, AppError> + Send + 'static,
{
    let state = app.state::<BackgroundCommandState>().inner().clone();

    state.run(move || command(&app))
}

/// ネイティブメニュー操作もコマンドと同じ実行境界で直列化する
fn spawn_background_app_action<F>(app: &tauri::AppHandle, action: F)
where
    F: FnOnce(&tauri::AppHandle) -> Result<(), AppError> + Send + 'static,
{
    let app = app.clone();
    let result = run_app_command(app.clone(), action);
    tauri::async_runtime::spawn(async move {
        if let Err(error) = result.await {
            emit_tray_operation_error(&app, error);
        }
    });
}

/// command の内部エラーをフロントエンド用文字列へ変換する
fn command_result<T>(result: Result<T, AppError>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

/// 指定 runtime ID の自動復旧 worker 状態を初期化する
fn reset_auto_recover_runtime_state(app: &tauri::AppHandle, runtime_id: &str) {
    if let Some(state) = app.try_state::<AutoRecoverState>() {
        state
            .0
            .lock()
            .expect("auto recover state should not be poisoned")
            .reset_runtime(runtime_id);
    }
}

/// 指定 runtime ID 一覧の自動復旧 worker 状態を初期化する
fn reset_auto_recover_runtime_states<I>(app: &tauri::AppHandle, runtime_ids: I)
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    for runtime_id in runtime_ids {
        reset_auto_recover_runtime_state(app, runtime_id.as_ref());
    }
}

/// ダッシュボード状態を組み立てる
fn load_dashboard_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
) -> Result<DashboardState, AppError> {
    let runtime_paths = resolve_runtime_paths(app, paths)?;

    bootstrap_initial_global_config_for_app(app, &runtime_paths)?;
    load_dashboard_from_runtime_paths(app, runtime_paths)
}

/// 解決済みパスからダッシュボード状態を組み立てる
fn load_dashboard_from_runtime_paths(
    app: &tauri::AppHandle,
    runtime_paths: RuntimePaths,
) -> Result<DashboardState, AppError> {
    let (config, statuses) = load_dashboard_inputs(app, &runtime_paths)?;
    Ok(build_dashboard_state(
        runtime_paths,
        &config.config,
        statuses,
        &config.validation,
    ))
}

fn load_dashboard_inputs(
    app: &tauri::AppHandle,
    paths: &RuntimePaths,
) -> Result<(ConfigWithValidation, Vec<ScopedRuntimeStatus>), AppError> {
    let (config_with_validation, statuses) = thread::scope(|scope| {
        let statuses_handle = scope.spawn(|| load_scoped_runtime_statuses(paths));
        let config_with_validation = load_config_with_validation(app, paths);
        let statuses = statuses_handle
            .join()
            .expect("runtime status worker should not panic");

        (config_with_validation, statuses)
    });
    Ok((config_with_validation?, statuses?))
}

/// 設定読込結果と検証結果をキャッシュから取得または再生成する
fn load_config_with_validation(
    app: &tauri::AppHandle,
    runtime_paths: &RuntimePaths,
) -> Result<ConfigWithValidation, AppError> {
    let cache_key = dashboard_config_cache_key(&runtime_paths.config_paths);

    if let Some(cache_key) = cache_key.as_ref()
        && let Some(cache_state) = app.try_state::<DashboardConfigCacheState>()
        && let Some(cached) = cache_state.get(cache_key)
    {
        return Ok(cached);
    }

    let config = Arc::new(load_effective_config(&runtime_paths.config_paths)?);
    let validation = Arc::new(validate_config(&config));
    let value = ConfigWithValidation { config, validation };

    if let Some(cache_key) = cache_key
        && let Some(cache_state) = app.try_state::<DashboardConfigCacheState>()
    {
        cache_state.set(cache_key, value.clone());
    }

    Ok(value)
}

/// 設定ファイルの現在状態からキャッシュキーを生成する
fn dashboard_config_cache_key(config_paths: &ConfigPaths) -> Option<DashboardConfigCacheKey> {
    let files = dashboard_config_file_snapshots(config_paths);

    if files
        .iter()
        .any(|file| matches!(file.state, DashboardConfigFileState::Unknown))
    {
        return None;
    }

    Some(DashboardConfigCacheKey {
        config_paths: config_paths.clone(),
        files,
    })
}

/// 読込対象の設定ファイル状態を収集する
fn dashboard_config_file_snapshots(config_paths: &ConfigPaths) -> Vec<DashboardConfigFileSnapshot> {
    let mut files = Vec::new();

    if let Some(global_path) = config_paths.global.as_deref() {
        files.push(dashboard_config_file_snapshot(global_path));
    }

    files.push(dashboard_config_file_snapshot(&config_paths.local));
    files.push(dashboard_config_file_snapshot(&config_paths.local_override));

    files
}

/// 設定ファイル 1 件の現在状態を取得する
fn dashboard_config_file_snapshot(path: &Path) -> DashboardConfigFileSnapshot {
    DashboardConfigFileSnapshot {
        path: path.to_path_buf(),
        state: dashboard_config_file_state(path),
    }
}

fn dashboard_config_file_state(path: &Path) -> DashboardConfigFileState {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    match fs::metadata(path) {
        Ok(metadata) => {
            let Ok(modified) = metadata.modified() else {
                return DashboardConfigFileState::Unknown;
            };

            DashboardConfigFileState::Present {
                len: metadata.len(),
                modified,
                #[cfg(unix)]
                inode: metadata.ino(),
                #[cfg(unix)]
                changed: (metadata.ctime(), metadata.ctime_nsec()),
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            DashboardConfigFileState::Missing
        }
        Err(_) => DashboardConfigFileState::Unknown,
    }
}

/// 保存済みの設定読込結果を破棄する
fn clear_dashboard_config_cache(app: &tauri::AppHandle) {
    if let Some(cache_state) = app.try_state::<DashboardConfigCacheState>() {
        cache_state.clear();
    }
}

/// 操作直後の検査結果からダッシュボードとトレイの両方を生成する。
fn operation_views(
    paths: RuntimePaths,
    config: ConfigWithValidation,
    report: OperationReport,
) -> (OperationCommandResult, Option<TrayMenuModel>) {
    let Ok(statuses) = load_scoped_runtime_statuses(&paths) else {
        return (
            OperationCommandResult {
                report,
                dashboard: None,
            },
            None,
        );
    };

    let tray = build_tray_menu_model(&paths, &config, &statuses);
    let dashboard = build_dashboard_state(paths, &config.config, statuses, &config.validation);
    (
        OperationCommandResult {
            report,
            dashboard: Some(dashboard),
        },
        Some(tray),
    )
}

/// 操作ロックの解放後にネイティブメニューを反映する。
fn finish_tunnel_operation(
    app: &tauri::AppHandle,
    result: Result<(OperationCommandResult, Option<TrayMenuModel>), AppError>,
) -> Result<OperationCommandResult, String> {
    match result {
        Ok((response, Some(model))) => {
            if matches!(
                refresh_tray_menu_in_place_from_model(app, &model),
                Ok(TrayInPlaceMenuUpdate::RebuildRequired)
            ) {
                let _ = rebuild_tray_menu(app);
            }
            Ok(response)
        }
        other => {
            let _ = refresh_tray_menu_in_place_or_rebuild(app);
            command_result(other.map(|(response, _)| response))
        }
    }
}

/// ワークスペース切り替え処理を実行する
fn switch_workspace_inner(
    app: &tauri::AppHandle,
    selection: WorkspaceSelection,
) -> Result<WorkspaceSwitchResult, AppError> {
    let (runtime_paths, stopped_count) = switch_workspace_runtime_paths_for_app(app, selection)?;
    let dashboard = load_dashboard_from_runtime_paths(app, runtime_paths)?;

    Ok(WorkspaceSwitchResult {
        dashboard,
        stopped_count,
    })
}

/// トンネル開始処理を任意の検証スコープで実行する
fn start_tunnels_inner_for_source(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    targets: Vec<OperationTargetInput>,
    operation_id: &str,
    validation_source_kind: Option<ConfigSourceKind>,
) -> Result<OperationReport, AppError> {
    let (runtime_paths, config) = load_tunnel_operation_context(app, paths)?;

    run_start_tunnels_for_config(
        app,
        &runtime_paths,
        &config,
        targets,
        operation_id,
        validation_source_kind,
    )
}

/// トンネル開始結果と更新後ダッシュボード状態を取得する
fn start_tunnels_with_dashboard_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    targets: Vec<OperationTargetInput>,
    operation_id: &str,
) -> Result<(OperationCommandResult, Option<TrayMenuModel>), AppError> {
    let (runtime_paths, config) = load_tunnel_operation_context(app, paths)?;
    let report =
        run_start_tunnels_for_config(app, &runtime_paths, &config, targets, operation_id, None)?;
    Ok(operation_views(runtime_paths, config, report))
}

/// トンネル停止処理を実行する
fn stop_tunnels_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    targets: Vec<OperationTargetInput>,
    operation_id: &str,
) -> Result<OperationReport, AppError> {
    let (runtime_paths, config) = load_tunnel_operation_context(app, paths)?;

    run_stop_tunnels_for_config(app, &runtime_paths, &config.config, targets, operation_id)
}

/// トンネル停止結果と更新後ダッシュボード状態を取得する
fn stop_tunnels_with_dashboard_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    targets: Vec<OperationTargetInput>,
    operation_id: &str,
) -> Result<(OperationCommandResult, Option<TrayMenuModel>), AppError> {
    let (runtime_paths, config) = load_tunnel_operation_context(app, paths)?;
    let report =
        run_stop_tunnels_for_config(app, &runtime_paths, &config.config, targets, operation_id)?;
    Ok(operation_views(runtime_paths, config, report))
}

/// トンネル操作に必要なパスと設定を読み込む
fn load_tunnel_operation_context(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
) -> Result<(RuntimePaths, ConfigWithValidation), AppError> {
    let runtime_paths = resolve_runtime_paths(app, paths)?;
    let config = load_config_with_validation(app, &runtime_paths)?;

    Ok((runtime_paths, config))
}

/// 読み込み済み設定を使ってトンネル開始処理を実行する
fn run_start_tunnels_for_config(
    app: &tauri::AppHandle,
    runtime_paths: &RuntimePaths,
    config: &ConfigWithValidation,
    targets: Vec<OperationTargetInput>,
    operation_id: &str,
    validation_source_kind: Option<ConfigSourceKind>,
) -> Result<OperationReport, AppError> {
    ensure_valid_report_for_source(&config.validation, validation_source_kind)?;
    let lookup = ConfiguredTunnelLookup::new(&config.config);
    let mut progress = OperationProgressEmitter::new(app, operation_id, targets.len());
    let report = run_start_tunnel_operations(runtime_paths, &lookup, &targets, &mut progress)?;
    let reset_runtime_ids = auto_recover_runtime_ids_for_operation_targets(&lookup, &targets);
    reset_auto_recover_runtime_states(app, reset_runtime_ids);

    Ok(report)
}

/// 読み込み済み設定を使ってトンネル停止処理を実行する
fn run_stop_tunnels_for_config(
    app: &tauri::AppHandle,
    runtime_paths: &RuntimePaths,
    config: &EffectiveConfig,
    targets: Vec<OperationTargetInput>,
    operation_id: &str,
) -> Result<OperationReport, AppError> {
    let lookup = ConfiguredTunnelLookup::new(config);
    let mut progress = OperationProgressEmitter::new(app, operation_id, targets.len());

    let (report, reset_runtime_ids) =
        run_stop_tunnel_operations(runtime_paths, &lookup, &targets, &mut progress)?;
    reset_auto_recover_runtime_states(app, reset_runtime_ids);

    Ok(report)
}

/// トンネル追加処理を実行する
fn add_tunnel_entry_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    scope: ConfigScopeInput,
    tunnel: TunnelInput,
) -> Result<DashboardState, AppError> {
    let runtime_paths = resolve_runtime_paths(app, paths.clone())?;
    let config = load_config_with_validation(app, &runtime_paths)?.config;
    let tunnel = tunnel.into_tunnel_config();

    let kind = ConfigSourceKind::from(scope);
    validate_new_tunnel(&config, kind, &tunnel)?;
    let path = config_path_for_scope(&runtime_paths, kind)?;
    add_tunnel_to_config_file(&path, kind, tunnel)?;
    clear_dashboard_config_cache(app);
    load_dashboard_inner(app, paths)
}

/// 複数トンネル追加処理を実行する
fn add_tunnel_entries_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    scope: ConfigScopeInput,
    tunnels: Vec<TunnelInput>,
) -> Result<DashboardState, AppError> {
    if tunnels.is_empty() {
        return Err(AppError::InvalidInput(
            "追加するトンネルが選択されていません".to_owned(),
        ));
    }

    let runtime_paths = resolve_runtime_paths(app, paths.clone())?;
    let config = load_config_with_validation(app, &runtime_paths)?.config;
    let tunnels = tunnels
        .into_iter()
        .map(TunnelInput::into_tunnel_config)
        .collect::<Vec<_>>();
    let kind = ConfigSourceKind::from(scope);

    validate_new_tunnels(&config, kind, &tunnels)?;
    let path = config_path_for_scope(&runtime_paths, kind)?;
    add_tunnels_to_config_file(&path, kind, tunnels)?;
    clear_dashboard_config_cache(app);
    load_dashboard_inner(app, paths)
}

/// SSHコマンド取り込みプレビューを生成する
fn parse_ssh_import_command_inner(command: &str) -> Result<SshImportPreview, AppError> {
    let import =
        parse_ssh_command(command).map_err(|error| AppError::InvalidInput(error.to_string()))?;
    let forwards = import
        .forwards
        .into_iter()
        .map(|forward| SshImportForwardPreview {
            local_host: forward.local_host,
            local_port: forward.local_port,
            remote_host: forward.remote_host,
            remote_port: forward.remote_port,
        })
        .collect();
    let warnings = import
        .warnings
        .into_iter()
        .map(SshImportWarningView::from)
        .collect();

    Ok(SshImportPreview {
        forwards,
        ssh_user: import.ssh_user,
        ssh_host: import.ssh_host,
        ssh_port: import.ssh_port,
        identity_file: import.identity_file,
        timeouts: SshImportTimeoutPreview {
            connect_timeout_seconds: import.timeouts.connect_timeout_seconds,
            server_alive_interval_seconds: import.timeouts.server_alive_interval_seconds,
            server_alive_count_max: import.timeouts.server_alive_count_max,
            start_grace_milliseconds: import.timeouts.start_grace_milliseconds,
        },
        warnings,
    })
}

impl From<SshImportWarning> for SshImportWarningView {
    /// 中核機能の警告を表示用へ変換する
    fn from(warning: SshImportWarning) -> Self {
        Self {
            option: warning.option,
            message: warning.message,
        }
    }
}

/// 複製元トンネルをもとに設定追加処理を実行する
fn duplicate_tunnel_entry_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    source_scope: ConfigScopeInput,
    target_scope: ConfigScopeInput,
    source_id: &str,
    duplicate: DuplicateTunnelInput,
) -> Result<DashboardState, AppError> {
    let runtime_paths = resolve_runtime_paths(app, paths.clone())?;
    let config = load_config_with_validation(app, &runtime_paths)?.config;
    let source_kind = ConfigSourceKind::from(source_scope);
    let target_kind = ConfigSourceKind::from(target_scope);
    let tunnel = duplicate_tunnel_config(&config, source_kind, source_id, duplicate)?;

    validate_new_tunnel(&config, target_kind, &tunnel)?;
    let path = config_path_for_scope(&runtime_paths, target_kind)?;
    add_tunnel_to_config_file(&path, target_kind, tunnel)?;
    clear_dashboard_config_cache(app);
    load_dashboard_inner(app, paths)
}

/// トンネル更新処理を実行する
fn update_tunnel_entry_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    scope: ConfigScopeInput,
    layer: ConfigEditLayerInput,
    id: &str,
    tunnel: TunnelInput,
) -> Result<DashboardState, AppError> {
    let mut runtime_paths = resolve_runtime_paths(app, paths.clone())?;
    let config = load_config_with_validation(app, &runtime_paths)?.config;
    let kind = ConfigSourceKind::from(scope);
    let path = config_path_for_scope(&runtime_paths, kind)?;
    let previous_runtime_id = configured_tunnel_runtime_id(&config, kind, id);
    let next_runtime_id = match layer {
        ConfigEditLayerInput::Shared => {
            let base = source_tunnels_for_scope(&config, kind)
                .into_iter()
                .find(|resolved| resolved.tunnel.name == id)
                .ok_or_else(|| {
                    AppError::InvalidInput(format!("編集対象トンネルが見つかりません: {id}"))
                })?;
            let mut tunnel = tunnel.into_tunnel_config();
            tunnel.timeouts = base.tunnel.timeouts.clone();
            validate_updated_tunnel(&config, kind, id, &tunnel)?;
            let effective_tunnel = if kind == ConfigSourceKind::Local {
                config
                    .local_override
                    .as_ref()
                    .and_then(|file| {
                        file.tunnels
                            .iter()
                            .find(|candidate| candidate.name == id && candidate.has_overrides())
                    })
                    .map(|tunnel_override| tunnel_override.apply_to(&tunnel))
                    .unwrap_or_else(|| tunnel.clone())
            } else {
                tunnel.clone()
            };
            validate_updated_effective_tunnel(&config, kind, id, &effective_tunnel)?;
            let next_runtime_id = tunnel_runtime_id(kind, &path, &tunnel.name);
            update_tunnel_and_override_name_in_config_files(
                &path,
                &runtime_paths.config_paths.local_override,
                kind,
                id,
                tunnel,
            )?;

            next_runtime_id
        }
        ConfigEditLayerInput::Override => {
            if kind != ConfigSourceKind::Local {
                return Err(AppError::InvalidInput(
                    "global 設定には override を適用できません".to_owned(),
                ));
            }

            let base = source_tunnels_for_scope(&config, kind)
                .into_iter()
                .find(|resolved| resolved.tunnel.name == id)
                .ok_or_else(|| {
                    AppError::InvalidInput(format!("編集対象トンネルが見つかりません: {id}"))
                })?;
            let effective = config
                .configured_tunnels
                .iter()
                .find(|resolved| resolved.source.kind == kind && resolved.tunnel.name == id)
                .ok_or_else(|| {
                    AppError::InvalidInput(format!("編集対象トンネルが見つかりません: {id}"))
                })?;
            let mut tunnel = tunnel.into_tunnel_config();
            if tunnel.name != id {
                return Err(AppError::InvalidInput(
                    "override では name を変更できません".to_owned(),
                ));
            }
            tunnel.timeouts = effective.tunnel.timeouts.clone();
            validate_updated_effective_tunnel(&config, kind, id, &tunnel)?;
            let existing_override = config
                .local_override
                .as_ref()
                .and_then(|file| file.tunnels.iter().find(|candidate| candidate.name == id));
            let tunnel_override =
                tunnel_override_from_form(base.tunnel, &tunnel, existing_override);
            upsert_tunnel_override_in_config_file(
                &runtime_paths.config_paths.local_override,
                tunnel_override,
            )?;

            tunnel_runtime_id(kind, &path, id)
        }
    };
    clear_dashboard_config_cache(app);

    if let Some(previous_runtime_id) = previous_runtime_id {
        let mut preferences_changed = false;
        preferences_changed |= replace_favorite_tunnel_runtime_id(
            &mut runtime_paths.preferences,
            &previous_runtime_id,
            next_runtime_id.clone(),
        );
        preferences_changed |= replace_auto_recover_tunnel_runtime_id(
            &mut runtime_paths.preferences,
            &previous_runtime_id,
            next_runtime_id.clone(),
        );

        if preferences_changed {
            write_app_preferences(app, &runtime_paths.preferences)?;
        }

        reset_auto_recover_runtime_state(app, &previous_runtime_id);
    }

    reset_auto_recover_runtime_state(app, &next_runtime_id);

    load_dashboard_inner(app, paths)
}

/// トンネル削除処理を実行する
fn remove_tunnel_entry_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    scope: ConfigScopeInput,
    id: &str,
) -> Result<DashboardState, AppError> {
    let mut runtime_paths = resolve_runtime_paths(app, paths.clone())?;
    let config = load_config_with_validation(app, &runtime_paths)?.config;
    let kind = ConfigSourceKind::from(scope);
    let path = config_path_for_scope(&runtime_paths, kind)?;
    let runtime_id = configured_tunnel_runtime_id(&config, kind, id);

    remove_tunnel_and_override_from_config_files(
        &path,
        &runtime_paths.config_paths.local_override,
        kind,
        id,
    )?;
    clear_dashboard_config_cache(app);

    if let Some(runtime_id) = runtime_id {
        let mut preferences_changed = false;
        preferences_changed |=
            remove_favorite_tunnel_runtime_id(&mut runtime_paths.preferences, &runtime_id);
        preferences_changed |=
            remove_auto_recover_tunnel_runtime_id(&mut runtime_paths.preferences, &runtime_id);

        if preferences_changed {
            write_app_preferences(app, &runtime_paths.preferences)?;
        }

        reset_auto_recover_runtime_state(app, &runtime_id);
    }

    load_dashboard_inner(app, paths)
}

/// local override のトンネル上書きを解除する
fn remove_tunnel_override_entry_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    id: &str,
) -> Result<DashboardState, AppError> {
    let runtime_paths = resolve_runtime_paths(app, paths.clone())?;
    remove_tunnel_override_from_config_file(&runtime_paths.config_paths.local_override, id)?;
    clear_dashboard_config_cache(app);

    if let Some(runtime_id) = configured_tunnel_runtime_id(
        &load_effective_config(&runtime_paths.config_paths)?,
        ConfigSourceKind::Local,
        id,
    ) {
        reset_auto_recover_runtime_state(app, &runtime_id);
    }

    load_dashboard_inner(app, paths)
}

/// トンネルのお気に入り状態を保存してダッシュボードを再構築する
fn set_tunnel_favorite_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    runtime_id: &str,
    is_favorite: bool,
) -> Result<PathView, AppError> {
    let app_config_dir = app_config_dir(app)?;

    set_tunnel_favorite_for_app_config_dir(&app_config_dir, paths, runtime_id, is_favorite)
}

/// アプリ設定ディレクトリを起点にトンネルのお気に入り状態を保存する
fn set_tunnel_favorite_for_app_config_dir(
    app_config_dir: &Path,
    paths: Option<WorkspaceSelection>,
    runtime_id: &str,
    is_favorite: bool,
) -> Result<PathView, AppError> {
    update_tunnel_runtime_preference_for_app_config_dir(
        app_config_dir,
        paths,
        runtime_id,
        TunnelPreferenceTarget::Configured,
        |preferences| {
            set_favorite_tunnel_runtime_id(preferences, runtime_id, is_favorite);
        },
    )
}

/// トンネルの自動復旧状態を保存して解決済みパスを返す
fn set_tunnel_auto_recover_inner(
    app: &tauri::AppHandle,
    paths: Option<WorkspaceSelection>,
    runtime_id: &str,
    enabled: bool,
) -> Result<PathView, AppError> {
    let app_config_dir = app_config_dir(app)?;

    let paths =
        set_tunnel_auto_recover_for_app_config_dir(&app_config_dir, paths, runtime_id, enabled)?;
    reset_auto_recover_runtime_state(app, runtime_id);

    Ok(paths)
}

/// アプリ設定ディレクトリを起点にトンネルの自動復旧状態を保存する
fn set_tunnel_auto_recover_for_app_config_dir(
    app_config_dir: &Path,
    paths: Option<WorkspaceSelection>,
    runtime_id: &str,
    enabled: bool,
) -> Result<PathView, AppError> {
    update_tunnel_runtime_preference_for_app_config_dir(
        app_config_dir,
        paths,
        runtime_id,
        TunnelPreferenceTarget::Enabled,
        |preferences| {
            set_auto_recover_tunnel_runtime_id(preferences, runtime_id, enabled);
        },
    )
}

/// トンネル単位のアプリ設定を保存して解決済みパスを返す
fn update_tunnel_runtime_preference_for_app_config_dir<F>(
    app_config_dir: &Path,
    paths: Option<WorkspaceSelection>,
    runtime_id: &str,
    target: TunnelPreferenceTarget,
    update_preference: F,
) -> Result<PathView, AppError>
where
    F: FnOnce(&mut AppPreferences),
{
    let preferences_path = preferences_path_from_app_config_dir(app_config_dir);
    let mut preferences = read_preferences_file(&preferences_path)?;
    let original_preferences = preferences.clone();

    normalize_loaded_preferences(&mut preferences);
    if let Some(selection) = paths {
        apply_workspace_selection(&mut preferences, selection)?;
    }

    let mut runtime_paths = runtime_paths_from_preferences(app_config_dir, preferences)?;
    let config = load_effective_config(&runtime_paths.config_paths)?;
    let tunnels = match target {
        TunnelPreferenceTarget::Configured => &config.configured_tunnels,
        TunnelPreferenceTarget::Enabled => &config.tunnels,
    };

    ensure_runtime_id_in_tunnels(tunnels, runtime_id)?;
    update_preference(&mut runtime_paths.preferences);
    write_preferences_file_if_changed(
        &preferences_path,
        &original_preferences,
        &runtime_paths.preferences,
    )?;

    Ok(path_view(&runtime_paths))
}

/// トンネル単位設定で許可する対象範囲を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TunnelPreferenceTarget {
    Configured,
    Enabled,
}

/// ワークスペース履歴の削除結果を表示用パスとして返す
fn remove_workspace_history_entry_inner(
    app: &tauri::AppHandle,
    workspace_path: &str,
) -> Result<PathView, AppError> {
    let app_config_dir = app_config_dir(app)?;
    let preferences_path = preferences_path_from_app_config_dir(&app_config_dir);
    let mut preferences = read_preferences_file(&preferences_path)?;

    normalize_loaded_preferences(&mut preferences);
    remove_workspace_history_entry_from_preferences(&mut preferences, workspace_path)?;

    let runtime_paths = runtime_paths_from_preferences(&app_config_dir, preferences)?;
    write_preferences_file(&preferences_path, &runtime_paths.preferences)?;

    Ok(path_view(&runtime_paths))
}

/// アプリ設定ディレクトリに基づいてワークスペース切り替え後のパスを解決する
fn switch_workspace_runtime_paths_for_app(
    app: &tauri::AppHandle,
    selection: WorkspaceSelection,
) -> Result<(RuntimePaths, usize), AppError> {
    let app_config_dir = app_config_dir(app)?;
    let preferences_path = preferences_path_from_app_config_dir(&app_config_dir);

    switch_workspace_runtime_paths(&app_config_dir, &preferences_path, selection)
}

/// 旧ワークスペース由来のトンネルを停止してから設定を保存する
fn switch_workspace_runtime_paths(
    app_config_dir: &Path,
    preferences_path: &Path,
    selection: WorkspaceSelection,
) -> Result<(RuntimePaths, usize), AppError> {
    apply_workspace_switch_with_stop(
        app_config_dir,
        preferences_path,
        selection,
        stop_previous_workspace_tunnels,
    )
}

/// 停止処理を注入してワークスペース設定を切り替える
fn apply_workspace_switch_with_stop<F>(
    app_config_dir: &Path,
    preferences_path: &Path,
    selection: WorkspaceSelection,
    stop_previous_workspace: F,
) -> Result<(RuntimePaths, usize), AppError>
where
    F: FnOnce(&RuntimePaths) -> Result<usize, AppError>,
{
    let mut preferences = read_preferences_file(preferences_path)?;
    let original_preferences = preferences.clone();

    normalize_loaded_preferences(&mut preferences);

    let previous_preferences = preferences.clone();
    let mut next_preferences = preferences;
    apply_workspace_selection(&mut next_preferences, selection)?;

    let stopped_count = if workspace_path_changed(&previous_preferences, &next_preferences) {
        let previous_runtime_paths =
            runtime_paths_from_preferences(app_config_dir, previous_preferences)?;
        stop_previous_workspace(&previous_runtime_paths)?
    } else {
        0
    };

    let runtime_paths = runtime_paths_from_preferences(app_config_dir, next_preferences)?;
    write_preferences_file_if_changed(
        preferences_path,
        &original_preferences,
        &runtime_paths.preferences,
    )?;

    Ok((runtime_paths, stopped_count))
}

/// active workspace の変更有無を判定する
fn workspace_path_changed(previous: &AppPreferences, next: &AppPreferences) -> bool {
    previous.active_workspace_path != next.active_workspace_path
}

/// アプリ設定と入力から実行時パスを解決する
fn resolve_runtime_paths(
    app: &tauri::AppHandle,
    selection: Option<WorkspaceSelection>,
) -> Result<RuntimePaths, AppError> {
    let app_config_dir = app_config_dir(app)?;
    let preferences_path = preferences_path_from_app_config_dir(&app_config_dir);
    let mut preferences = read_preferences_file(&preferences_path)?;
    let original_preferences = preferences.clone();

    normalize_loaded_preferences(&mut preferences);

    if let Some(selection) = selection {
        apply_workspace_selection(&mut preferences, selection)?;
    }

    let runtime_paths = runtime_paths_from_preferences(&app_config_dir, preferences)?;
    write_preferences_file_if_changed(
        &preferences_path,
        &original_preferences,
        &runtime_paths.preferences,
    )?;

    Ok(runtime_paths)
}

/// アプリ初回起動時に example global 設定を必要に応じて作成する
fn bootstrap_initial_global_config_for_app(
    app: &tauri::AppHandle,
    runtime_paths: &RuntimePaths,
) -> Result<(), AppError> {
    let app_config_dir = app_config_dir(app)?;
    let preferences_path = preferences_path_from_app_config_dir(&app_config_dir);

    bootstrap_initial_global_config(
        &preferences_path,
        &runtime_paths.preferences,
        runtime_paths.config_paths.global.as_deref(),
    )
}

/// preferences 未作成時だけ example global 設定と既定 preferences を作成する
fn bootstrap_initial_global_config(
    preferences_path: &Path,
    preferences: &AppPreferences,
    global_config_path: Option<&Path>,
) -> Result<(), AppError> {
    if preferences_path.exists() {
        return Ok(());
    }

    if let Some(global_config_path) = global_config_path {
        write_example_global_config_if_missing(global_config_path)?;
    }

    write_preferences_file(preferences_path, preferences)?;

    Ok(())
}

/// example global 設定を既存ファイルを上書きせずに作成する
fn write_example_global_config_if_missing(path: &Path) -> Result<bool, AppError> {
    if path.exists() {
        return Ok(false);
    }

    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|source| AppError::InitialGlobalConfigCreateDir {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let mut file = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(file) => file,
        Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(source) => {
            return Err(AppError::InitialGlobalConfigWrite {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    file.write_all(EXAMPLE_GLOBAL_CONFIG_CONTENT.as_bytes())
        .map_err(|source| AppError::InitialGlobalConfigWrite {
            path: path.to_path_buf(),
            source,
        })?;

    Ok(true)
}

/// アプリ設定から実行時パスを組み立てる
fn runtime_paths_from_preferences(
    app_config_dir: &Path,
    preferences: AppPreferences,
) -> Result<RuntimePaths, AppError> {
    let global = resolve_global_config_path(&preferences)?;
    let global_config_display_path = preferences
        .global_config_path
        .clone()
        .or_else(default_global_config_path);
    let local_config_path = preferences
        .active_workspace_path
        .as_deref()
        .map(default_local_config_path);
    let config_local_path = local_config_path
        .clone()
        .unwrap_or_else(|| no_workspace_local_config_path(app_config_dir));
    let global_state_path = default_state_file_path().ok_or(AppError::MissingStatePath)?;
    let workspace_state_path = preferences
        .active_workspace_path
        .as_deref()
        .map(|workspace| workspace_state_file_path(app_config_dir, workspace));

    Ok(RuntimePaths {
        preferences,
        config_paths: ConfigPaths::new(global, config_local_path),
        local_config_path,
        global_config_display_path,
        global_state_path,
        workspace_state_path,
    })
}

/// Tauri の app config directory を取得する
fn app_config_dir(app: &tauri::AppHandle) -> Result<PathBuf, AppError> {
    app.path().app_config_dir().map_err(AppError::AppConfigDir)
}

/// アプリ設定ファイルのパスを生成する
fn preferences_path_from_app_config_dir(app_config_dir: &Path) -> PathBuf {
    app_config_dir.join(APP_PREFERENCES_FILE_NAME)
}

/// アプリ設定ファイルを読み込む
fn read_preferences_file(path: &Path) -> Result<AppPreferences, AppError> {
    if !path.exists() {
        return Ok(AppPreferences::default());
    }

    let content = fs::read_to_string(path).map_err(|source| AppError::PreferencesRead {
        path: path.to_path_buf(),
        source,
    })?;

    toml::from_str::<AppPreferences>(&content).map_err(|source| AppError::PreferencesParse {
        path: path.to_path_buf(),
        source,
    })
}

/// アプリ設定ファイルを書き込む
fn write_preferences_file(path: &Path, preferences: &AppPreferences) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| AppError::PreferencesCreateDir {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let content =
        toml::to_string_pretty(preferences).map_err(|source| AppError::PreferencesSerialize {
            path: path.to_path_buf(),
            source,
        })?;

    fs::write(path, content).map_err(|source| AppError::PreferencesWrite {
        path: path.to_path_buf(),
        source,
    })
}

/// アプリ設定ファイルへ現在の preferences を保存する
fn write_app_preferences(
    app: &tauri::AppHandle,
    preferences: &AppPreferences,
) -> Result<(), AppError> {
    let app_config_dir = app_config_dir(app)?;
    let preferences_path = preferences_path_from_app_config_dir(&app_config_dir);

    write_preferences_file(&preferences_path, preferences)
}

/// 変更がある場合だけアプリ設定ファイルを書き込む
fn write_preferences_file_if_changed(
    path: &Path,
    original: &AppPreferences,
    next: &AppPreferences,
) -> Result<(), AppError> {
    if original == next {
        return Ok(());
    }

    write_preferences_file(path, next)
}

/// 保存済み設定の実行不能な値を取り除く
fn normalize_loaded_preferences(preferences: &mut AppPreferences) {
    preferences.version = APP_PREFERENCES_VERSION;
    preferences.active_workspace_path = preferences
        .active_workspace_path
        .as_deref()
        .and_then(canonical_workspace_path_if_available);
    preferences.workspace_history = preferences
        .workspace_history
        .iter()
        .filter_map(|path| canonical_workspace_path_if_available(path))
        .fold(Vec::<PathBuf>::new(), |mut history, path| {
            if !history.contains(&path) {
                history.push(path);
            }
            history
        });
    preferences
        .workspace_history
        .truncate(WORKSPACE_HISTORY_LIMIT);
    normalize_stored_tunnel_runtime_ids(&mut preferences.favorite_tunnel_runtime_ids);
    normalize_stored_tunnel_runtime_ids(&mut preferences.auto_recover_tunnel_runtime_ids);
}

/// 保存済み runtime ID の空値と重複を取り除く
fn normalize_stored_tunnel_runtime_ids(runtime_ids: &mut Vec<String>) {
    let mut seen = HashSet::new();

    runtime_ids
        .retain(|runtime_id| !runtime_id.trim().is_empty() && seen.insert(runtime_id.clone()));
}

/// ワークスペース選択をアプリ設定へ反映する
fn apply_workspace_selection(
    preferences: &mut AppPreferences,
    selection: WorkspaceSelection,
) -> Result<(), AppError> {
    if let Some(workspace_path) = selection.workspace_path {
        let workspace_path = workspace_path.trim();
        let previous_workspace_path = preferences.active_workspace_path.clone();
        preferences.active_workspace_path = if workspace_path.is_empty() {
            None
        } else {
            Some(canonical_workspace_path(Path::new(workspace_path))?)
        };

        if preferences.active_workspace_path != previous_workspace_path
            && let Some(workspace_path) = preferences.active_workspace_path.clone()
        {
            remember_workspace_path(preferences, workspace_path);
        }
    }

    if let Some(use_global) = selection.use_global {
        preferences.use_global = use_global;
    }

    if let Some(global_config_path) = selection.global_config_path {
        preferences.global_config_path = non_empty_path(Some(global_config_path));
    }

    if let Some(show_dock_icon_when_window_hidden) = selection.show_dock_icon_when_window_hidden {
        preferences.show_dock_icon_when_window_hidden = show_dock_icon_when_window_hidden;
    }

    if let Some(confirm_running_tunnels_on_quit) = selection.confirm_running_tunnels_on_quit {
        preferences.confirm_running_tunnels_on_quit = confirm_running_tunnels_on_quit;
    }

    if let Some(running_tunnels_on_quit_default_action) =
        selection.running_tunnels_on_quit_default_action
    {
        preferences.running_tunnels_on_quit_default_action = running_tunnels_on_quit_default_action;
    }

    if let Some(show_tracked_runtime_bar) = selection.show_tracked_runtime_bar {
        preferences.show_tracked_runtime_bar = show_tracked_runtime_bar;
    }

    Ok(())
}

/// 指定したワークスペースを履歴から削除する
fn remove_workspace_history_entry_from_preferences(
    preferences: &mut AppPreferences,
    workspace_path: &str,
) -> Result<(), AppError> {
    let workspace_path = workspace_path.trim();
    if workspace_path.is_empty() {
        return Err(AppError::InvalidInput(
            "削除対象のワークスペースパスが空です".to_owned(),
        ));
    }

    if let Some(workspace_path) = canonical_workspace_path_if_available(Path::new(workspace_path)) {
        preferences
            .workspace_history
            .retain(|existing| existing != &workspace_path);
    }

    Ok(())
}

/// ワークスペース履歴を更新する
fn remember_workspace_path(preferences: &mut AppPreferences, workspace_path: PathBuf) {
    preferences
        .workspace_history
        .retain(|existing| existing != &workspace_path);
    preferences.workspace_history.insert(0, workspace_path);
    preferences
        .workspace_history
        .truncate(WORKSPACE_HISTORY_LIMIT);
}

/// 存在するワークスペースの正規パスを取得する
fn canonical_workspace_path(path: &Path) -> Result<PathBuf, AppError> {
    let canonical = fs::canonicalize(path).map_err(|_| AppError::WorkspaceNotFound {
        path: path.to_path_buf(),
    })?;

    if !canonical.is_dir() {
        return Err(AppError::WorkspaceNotFound {
            path: path.to_path_buf(),
        });
    }

    Ok(canonical)
}

/// 利用可能なワークスペースだけを正規化する
fn canonical_workspace_path_if_available(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path)
        .ok()
        .filter(|canonical| canonical.is_dir())
}

/// ワークスペース未選択時に読み込まれない local 設定パスを生成する
fn no_workspace_local_config_path(app_config_dir: &Path) -> PathBuf {
    app_config_dir.join("no-workspace").join("fwd-deck.toml")
}

/// ワークスペース用の状態ファイルパスを生成する
fn workspace_state_file_path(app_config_dir: &Path, workspace_path: &Path) -> PathBuf {
    app_config_dir
        .join(WORKSPACE_STATES_DIR)
        .join(workspace_key(workspace_path))
        .join(STATE_FILE_NAME)
}

/// ワークスペースパスから安定した lower-hex key を生成する
fn workspace_key(workspace_path: &Path) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;

    for byte in workspace_path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }

    format!("{hash:016x}")
}

/// グローバル設定ファイルのパスを解決する
fn resolve_global_config_path(preferences: &AppPreferences) -> Result<Option<PathBuf>, AppError> {
    if !preferences.use_global {
        return Ok(None);
    }

    preferences
        .global_config_path
        .clone()
        .or_else(default_global_config_path)
        .map(Some)
        .ok_or(AppError::MissingGlobalConfigPath)
}

/// 空文字列を除外して PathBuf へ変換する
fn non_empty_path(path: Option<String>) -> Option<PathBuf> {
    path.map(|path| path.trim().to_owned())
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// 対象スコープの設定ファイルパスを取得する
fn config_path_for_scope(
    paths: &RuntimePaths,
    kind: ConfigSourceKind,
) -> Result<PathBuf, AppError> {
    match kind {
        ConfigSourceKind::Global => paths
            .config_paths
            .global
            .clone()
            .ok_or(AppError::MissingGlobalConfigPath),
        ConfigSourceKind::Local => paths
            .local_config_path
            .clone()
            .ok_or(AppError::MissingWorkspace),
    }
}

/// 設定ファイル種別に対応する状態ファイルパスを取得する
fn state_path_for_source(paths: &RuntimePaths, kind: ConfigSourceKind) -> Result<&Path, AppError> {
    state_path_for_runtime_scope(paths, runtime_scope_for_source(kind))
}

/// runtime scope に対応する状態ファイルパスを取得する
fn state_path_for_runtime_scope(
    paths: &RuntimePaths,
    scope: RuntimeScope,
) -> Result<&Path, AppError> {
    match scope {
        RuntimeScope::Global => Ok(&paths.global_state_path),
        RuntimeScope::Workspace => paths
            .workspace_state_path
            .as_deref()
            .ok_or(AppError::MissingWorkspace),
    }
}

/// 旧ワークスペース由来のトンネルを停止する
fn stop_previous_workspace_tunnels(paths: &RuntimePaths) -> Result<usize, AppError> {
    let targets = collect_workspace_switch_stop_targets(paths)?;

    stop_workspace_switch_targets(&targets)
}

/// 旧ワークスペース由来の停止対象を収集する
fn collect_workspace_switch_stop_targets(
    paths: &RuntimePaths,
) -> Result<Vec<WorkspaceSwitchStopTarget>, AppError> {
    let Some(local_config_path) = &paths.local_config_path else {
        return Ok(Vec::new());
    };
    let mut targets = collect_workspace_switch_stop_targets_from_state(
        &paths.global_state_path,
        RuntimeScope::Global,
        local_config_path,
    )?;

    if let Some(workspace_state_path) = &paths.workspace_state_path {
        targets.extend(collect_workspace_switch_stop_targets_from_state(
            workspace_state_path,
            RuntimeScope::Workspace,
            local_config_path,
        )?);
    }

    Ok(targets)
}

/// 指定 state から旧ワークスペース local 設定由来の停止対象を収集する
fn collect_workspace_switch_stop_targets_from_state(
    state_path: &Path,
    runtime_scope: RuntimeScope,
    local_config_path: &Path,
) -> Result<Vec<WorkspaceSwitchStopTarget>, AppError> {
    let local_config_match = PathMatchTarget::new(local_config_path);

    Ok(tunnel_statuses(state_path)?
        .into_iter()
        .filter(|status| status.state.source_kind == ConfigSourceKind::Local)
        .filter(|status| local_config_match.matches(&status.state.source_path))
        .map(|status| WorkspaceSwitchStopTarget {
            id: status.state.name,
            runtime_id: status.state.runtime_id,
            runtime_scope,
            state_path: state_path.to_path_buf(),
        })
        .collect())
}

/// 旧ワークスペース切り替え対象を停止する
fn stop_workspace_switch_targets(targets: &[WorkspaceSwitchStopTarget]) -> Result<usize, AppError> {
    stop_runtime_targets_in_state_file_batches(
        targets,
        |target| target.runtime_id.as_str(),
        |target| target.state_path.as_path(),
        WorkspaceSwitchStopTarget::display_id,
    )
    .map_err(|failure| AppError::WorkspaceSwitchStop {
        id: failure.id,
        message: failure.message,
    })
}

/// 同一 state file の停止対象を一括処理する
fn stop_runtime_targets_in_state_file_batches<T, RuntimeId, StatePath, DisplayId>(
    targets: &[T],
    runtime_id_for_target: RuntimeId,
    state_path_for_target: StatePath,
    display_id_for_target: DisplayId,
) -> Result<usize, RuntimeStopFailure>
where
    RuntimeId: Fn(&T) -> &str,
    StatePath: Fn(&T) -> &Path,
    DisplayId: Fn(&T) -> String,
{
    let mut stopped_count = 0;
    let mut start_index = 0;

    while start_index < targets.len() {
        let state_path = state_path_for_target(&targets[start_index]).to_path_buf();
        let mut end_index = start_index + 1;

        while end_index < targets.len()
            && state_path_for_target(&targets[end_index]) == state_path.as_path()
        {
            end_index += 1;
        }

        let batch = &targets[start_index..end_index];
        let runtime_ids = batch
            .iter()
            .map(|target| runtime_id_for_target(target).to_owned())
            .collect::<Vec<_>>();

        match stop_tunnels_with_progress_core(&runtime_ids, &state_path, |_index, _result| {}) {
            Ok(results) => {
                for (target, result) in batch.iter().zip(results) {
                    stop_tunnel_result_for_app(result).map_err(|error| RuntimeStopFailure {
                        id: display_id_for_target(target),
                        message: error.to_string(),
                    })?;
                    stopped_count += 1;
                }
            }
            Err(error) => {
                return Err(RuntimeStopFailure {
                    id: display_id_for_target(&targets[start_index]),
                    message: AppError::Runtime(error).to_string(),
                });
            }
        }

        start_index = end_index;
    }

    Ok(stopped_count)
}

/// 設定ファイル種別に対応する runtime scope を取得する
fn runtime_scope_for_source(kind: ConfigSourceKind) -> RuntimeScope {
    match kind {
        ConfigSourceKind::Global => RuntimeScope::Global,
        ConfigSourceKind::Local => RuntimeScope::Workspace,
    }
}

/// runtime 状態ファイルから追跡中トンネルを読み込む
fn load_scoped_runtime_statuses(
    paths: &RuntimePaths,
) -> Result<Vec<ScopedRuntimeStatus>, AppError> {
    let local_config_match = paths.local_config_path.as_deref().map(PathMatchTarget::new);
    let mut state_files = vec![(RuntimeScope::Global, paths.global_state_path.as_path())];

    if let Some(workspace_state_path) = paths.workspace_state_path.as_deref() {
        state_files.push((RuntimeScope::Workspace, workspace_state_path));
    }

    let state_paths = state_files
        .iter()
        .map(|(_scope, state_path)| *state_path)
        .collect::<Vec<_>>();
    let statuses_by_file = tunnel_statuses_for_state_files(&state_paths)?;
    let mut statuses = Vec::new();

    for ((runtime_scope, _state_path), file_statuses) in
        state_files.into_iter().zip(statuses_by_file)
    {
        for status in file_statuses {
            let is_visible = match runtime_scope {
                RuntimeScope::Global => {
                    global_state_status_is_visible(local_config_match.as_ref(), &status)
                }
                RuntimeScope::Workspace => status.state.source_kind == ConfigSourceKind::Local,
            };

            if is_visible {
                statuses.push(ScopedRuntimeStatus {
                    runtime_scope,
                    status,
                });
            }
        }
    }

    Ok(statuses)
}

/// 既定 state に保存された状態を現在の表示対象へ含めるか判定する
fn global_state_status_is_visible(
    local_config_match: Option<&PathMatchTarget>,
    status: &TunnelRuntimeStatus,
) -> bool {
    match status.state.source_kind {
        ConfigSourceKind::Global => true,
        ConfigSourceKind::Local => local_state_matches_active_workspace(local_config_match, status),
    }
}

/// local state が現在のワークスペース設定に由来するか判定する
fn local_state_matches_active_workspace(
    local_config_match: Option<&PathMatchTarget>,
    status: &TunnelRuntimeStatus,
) -> bool {
    let Some(local_config_match) = local_config_match else {
        return false;
    };

    local_config_match.matches(&status.state.source_path)
}

/// 2 つのパスが同じファイルを指すか比較する
fn paths_refer_to_same_file(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }

    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// 繰り返し比較する基準パスの正規化結果を保持する
#[derive(Debug, Clone)]
struct PathMatchTarget {
    original: PathBuf,
    normalized: PathBuf,
    normalized_candidates: RefCell<HashMap<PathBuf, PathBuf>>,
}

impl PathMatchTarget {
    /// 基準パスを比較用に初期化する
    fn new(path: &Path) -> Self {
        Self {
            original: path.to_path_buf(),
            normalized: comparable_path(path),
            normalized_candidates: RefCell::new(HashMap::new()),
        }
    }

    /// 指定パスが基準パスと同じファイルを指すか判定する
    fn matches(&self, candidate: &Path) -> bool {
        self.original == candidate
            || self.normalized == candidate
            || self.normalized == self.comparable_candidate_path(candidate)
    }

    /// 比較対象パスの正規化結果を取得する
    fn comparable_candidate_path(&self, candidate: &Path) -> PathBuf {
        let candidate = candidate.to_path_buf();
        if let Some(normalized) = self.normalized_candidates.borrow().get(&candidate) {
            return normalized.clone();
        }

        let normalized = comparable_path(&candidate);
        self.normalized_candidates
            .borrow_mut()
            .insert(candidate, normalized.clone());

        normalized
    }
}

/// パス同一性比較に使う正規化済みパスを取得する
fn comparable_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// runtime ID 生成で使う設定ファイルパスの正規化結果を保持する
#[derive(Debug, Default)]
struct RuntimeIdCache {
    normalized_source_paths: HashMap<PathBuf, PathBuf>,
}

impl RuntimeIdCache {
    /// 解決済みトンネル設定から runtime ID を生成する
    fn runtime_id_for_resolved_tunnel(&mut self, resolved: &ResolvedTunnelConfig) -> String {
        tunnel_runtime_id_from_normalized_source_path(
            resolved.source.kind,
            self.normalized_source_path(&resolved.source.path),
            &resolved.tunnel.name,
        )
    }

    /// 設定ファイルパスの正規化結果を取得する
    fn normalized_source_path(&mut self, source_path: &Path) -> &Path {
        self.normalized_source_paths
            .entry(source_path.to_path_buf())
            .or_insert_with(|| normalize_runtime_source_path(source_path))
            .as_path()
    }
}

/// 設定済みトンネルを runtime ID と name から高速に参照する
#[derive(Debug)]
struct ConfiguredTunnelLookup<'a> {
    by_runtime_id: HashMap<String, &'a ResolvedTunnelConfig>,
    local_by_name: HashMap<&'a str, &'a ResolvedTunnelConfig>,
    global_by_name: HashMap<&'a str, &'a ResolvedTunnelConfig>,
}

impl<'a> ConfiguredTunnelLookup<'a> {
    /// 統合済み設定からトンネル検索用 index を初期化する
    fn new(config: &'a EffectiveConfig) -> Self {
        let mut runtime_id_cache = RuntimeIdCache::default();
        let mut by_runtime_id = HashMap::with_capacity(config.tunnels.len());
        let mut local_by_name = HashMap::new();
        let mut global_by_name = HashMap::new();

        for resolved in &config.tunnels {
            by_runtime_id.insert(
                runtime_id_cache.runtime_id_for_resolved_tunnel(resolved),
                resolved,
            );

            match resolved.source.kind {
                ConfigSourceKind::Local => {
                    local_by_name
                        .entry(resolved.tunnel.name.as_str())
                        .or_insert(resolved);
                }
                ConfigSourceKind::Global => {
                    global_by_name
                        .entry(resolved.tunnel.name.as_str())
                        .or_insert(resolved);
                }
            }
        }

        Self {
            by_runtime_id,
            local_by_name,
            global_by_name,
        }
    }

    /// runtime ID に対応する設定済みトンネルを取得する
    fn by_runtime_id(&self, runtime_id: &str) -> Option<&'a ResolvedTunnelConfig> {
        self.by_runtime_id.get(runtime_id).copied()
    }

    /// bare name 指定時の優先順位に従って設定済みトンネルを取得する
    fn by_name(&self, name: &str) -> Option<&'a ResolvedTunnelConfig> {
        self.local_by_name
            .get(name)
            .copied()
            .or_else(|| self.global_by_name.get(name).copied())
    }
}

/// runtime 状態を表示用キーで高速に参照する
#[derive(Debug)]
struct RuntimeStatusLookup<'a> {
    by_key: HashMap<(RuntimeScope, &'a str), &'a ScopedRuntimeStatus>,
}

impl<'a> RuntimeStatusLookup<'a> {
    /// runtime 状態一覧から検索用 index を初期化する
    fn new(statuses: &'a [ScopedRuntimeStatus]) -> Self {
        let mut by_key = HashMap::with_capacity(statuses.len());

        for status in statuses {
            by_key.insert(runtime_status_lookup_key(status), status);
        }

        Self { by_key }
    }

    /// 解決済みトンネルに対応する runtime 状態を取得する
    fn for_resolved_tunnel(
        &self,
        resolved: &ResolvedTunnelConfig,
        runtime_id: &str,
    ) -> Option<&'a ScopedRuntimeStatus> {
        self.by_key
            .get(&(runtime_scope_for_source(resolved.source.kind), runtime_id))
            .copied()
    }
}

/// Path の表示用文字列を生成済み結果から再利用する
#[derive(Debug, Default)]
struct DisplayPathCache {
    values: HashMap<PathBuf, String>,
}

impl DisplayPathCache {
    /// Path の表示用文字列をキャッシュして取得する
    fn display_path(&mut self, path: &Path) -> String {
        if let Some(value) = self.values.get(path) {
            return value.clone();
        }

        let value = display_path(path);
        self.values.insert(path.to_path_buf(), value.clone());

        value
    }
}

/// ダッシュボード状態へ変換する
fn build_dashboard_state(
    runtime_paths: RuntimePaths,
    config: &EffectiveConfig,
    statuses: Vec<ScopedRuntimeStatus>,
    validation: &ValidationReport,
) -> DashboardState {
    let favorite_runtime_ids = runtime_paths
        .preferences
        .favorite_tunnel_runtime_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let auto_recover_runtime_ids = runtime_paths
        .preferences
        .auto_recover_tunnel_runtime_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let mut display_path_cache = DisplayPathCache::default();
    let status_lookup = RuntimeStatusLookup::new(&statuses);
    let mut runtime_id_cache = RuntimeIdCache::default();
    let shared_tunnel_lookup = build_shared_tunnel_lookup(config);
    let mut tunnels = config
        .configured_tunnels
        .iter()
        .filter(|resolved| {
            resolved.tunnel.enabled || resolved.source.kind == ConfigSourceKind::Local
        })
        .map(|resolved| {
            let runtime_id = runtime_id_cache.runtime_id_for_resolved_tunnel(resolved);
            let shared_tunnel = resolved.is_overridden().then(|| {
                shared_tunnel_lookup
                    .get(&(resolved.source.kind, resolved.tunnel.name.as_str()))
                    .copied()
                    .unwrap_or(&resolved.tunnel)
            });
            tunnel_view(
                resolved,
                shared_tunnel,
                &runtime_id,
                favorite_runtime_ids.contains(runtime_id.as_str()),
                auto_recover_runtime_ids.contains(runtime_id.as_str()),
                status_lookup.for_resolved_tunnel(resolved, &runtime_id),
                &mut display_path_cache,
            )
        })
        .collect::<Vec<_>>();
    let mut tracked_statuses = statuses.iter().collect::<Vec<_>>();

    tunnels.sort_by(|left, right| {
        left.id
            .cmp(&right.id)
            .then_with(|| left.source.cmp(&right.source))
            .then_with(|| left.runtime_id.cmp(&right.runtime_id))
    });
    tracked_statuses.sort_by(|left, right| {
        runtime_process_state_sort_rank(left.status.process_state)
            .cmp(&runtime_process_state_sort_rank(right.status.process_state))
            .then_with(|| left.status.state.name.cmp(&right.status.state.name))
            .then_with(|| {
                left.status
                    .state
                    .runtime_id
                    .cmp(&right.status.state.runtime_id)
            })
            .then_with(|| left.runtime_scope.cmp(&right.runtime_scope))
    });
    let tracked_tunnels = tracked_statuses
        .into_iter()
        .map(|status| tracked_tunnel_view(status, &mut display_path_cache))
        .collect::<Vec<_>>();

    DashboardState {
        paths: path_view_with_cache(&runtime_paths, &mut display_path_cache),
        has_config: config.has_sources(),
        validation: validation_view(validation, &mut display_path_cache),
        tunnels,
        tracked_tunnels,
    }
}

/// override 適用時だけ必要な共有トンネル設定を name で検索できる形式へ変換する
fn build_shared_tunnel_lookup(
    config: &EffectiveConfig,
) -> HashMap<(ConfigSourceKind, &str), &TunnelConfig> {
    if config.local_override.is_none()
        || !config
            .configured_tunnels
            .iter()
            .any(ResolvedTunnelConfig::is_overridden)
    {
        return HashMap::new();
    }

    let local_tunnel_count = config
        .sources
        .iter()
        .filter(|file| file.source.kind == ConfigSourceKind::Local)
        .map(|file| file.tunnels.len())
        .sum();
    let mut lookup = HashMap::with_capacity(local_tunnel_count);

    for file in &config.sources {
        if file.source.kind != ConfigSourceKind::Local {
            continue;
        }

        for tunnel in &file.tunnels {
            lookup.insert((file.source.kind, tunnel.name.as_str()), tunnel);
        }
    }

    lookup
}

/// お気に入り runtime ID を追加または削除する
fn set_favorite_tunnel_runtime_id(
    preferences: &mut AppPreferences,
    runtime_id: &str,
    is_favorite: bool,
) -> bool {
    set_stored_tunnel_runtime_id(
        &mut preferences.favorite_tunnel_runtime_ids,
        runtime_id,
        is_favorite,
    )
}

/// お気に入り runtime ID を削除する
fn remove_favorite_tunnel_runtime_id(preferences: &mut AppPreferences, runtime_id: &str) -> bool {
    remove_stored_tunnel_runtime_id(&mut preferences.favorite_tunnel_runtime_ids, runtime_id)
}

/// お気に入り runtime ID を新しい値へ引き継ぐ
fn replace_favorite_tunnel_runtime_id(
    preferences: &mut AppPreferences,
    previous_runtime_id: &str,
    next_runtime_id: String,
) -> bool {
    replace_stored_tunnel_runtime_id(
        &mut preferences.favorite_tunnel_runtime_ids,
        previous_runtime_id,
        next_runtime_id,
    )
}

/// 自動復旧 runtime ID を追加または削除する
fn set_auto_recover_tunnel_runtime_id(
    preferences: &mut AppPreferences,
    runtime_id: &str,
    enabled: bool,
) -> bool {
    set_stored_tunnel_runtime_id(
        &mut preferences.auto_recover_tunnel_runtime_ids,
        runtime_id,
        enabled,
    )
}

/// 自動復旧 runtime ID を削除する
fn remove_auto_recover_tunnel_runtime_id(
    preferences: &mut AppPreferences,
    runtime_id: &str,
) -> bool {
    remove_stored_tunnel_runtime_id(&mut preferences.auto_recover_tunnel_runtime_ids, runtime_id)
}

/// 自動復旧 runtime ID を新しい値へ引き継ぐ
fn replace_auto_recover_tunnel_runtime_id(
    preferences: &mut AppPreferences,
    previous_runtime_id: &str,
    next_runtime_id: String,
) -> bool {
    replace_stored_tunnel_runtime_id(
        &mut preferences.auto_recover_tunnel_runtime_ids,
        previous_runtime_id,
        next_runtime_id,
    )
}

/// 保存済み runtime ID が存在するかを判定する
fn stored_tunnel_runtime_id_exists(runtime_ids: &[String], runtime_id: &str) -> bool {
    runtime_ids.iter().any(|existing| existing == runtime_id)
}

/// 保存済み runtime ID を追加または削除する
fn set_stored_tunnel_runtime_id(
    runtime_ids: &mut Vec<String>,
    runtime_id: &str,
    enabled: bool,
) -> bool {
    if enabled {
        if stored_tunnel_runtime_id_exists(runtime_ids, runtime_id) {
            return false;
        }

        runtime_ids.push(runtime_id.to_owned());
        return true;
    }

    remove_stored_tunnel_runtime_id(runtime_ids, runtime_id)
}

/// 保存済み runtime ID を削除する
fn remove_stored_tunnel_runtime_id(runtime_ids: &mut Vec<String>, runtime_id: &str) -> bool {
    let original_len = runtime_ids.len();
    runtime_ids.retain(|existing| existing != runtime_id);

    runtime_ids.len() != original_len
}

/// 保存済み runtime ID を新しい値へ引き継ぐ
fn replace_stored_tunnel_runtime_id(
    runtime_ids: &mut Vec<String>,
    previous_runtime_id: &str,
    next_runtime_id: String,
) -> bool {
    if !remove_stored_tunnel_runtime_id(runtime_ids, previous_runtime_id) {
        return false;
    }

    set_stored_tunnel_runtime_id(runtime_ids, &next_runtime_id, true)
        || previous_runtime_id != next_runtime_id
}

/// 設定済みトンネルに対応する runtime ID を取得する
fn configured_tunnel_runtime_id(
    config: &EffectiveConfig,
    kind: ConfigSourceKind,
    name: &str,
) -> Option<String> {
    let mut runtime_id_cache = RuntimeIdCache::default();

    config
        .configured_tunnels
        .iter()
        .find(|resolved| resolved.source.kind == kind && resolved.tunnel.name == name)
        .map(|resolved| runtime_id_cache.runtime_id_for_resolved_tunnel(resolved))
}

/// runtime ID が現在の設定済みトンネルに存在することを検証する
fn ensure_runtime_id_in_tunnels(
    tunnels: &[ResolvedTunnelConfig],
    runtime_id: &str,
) -> Result<(), AppError> {
    let mut runtime_id_cache = RuntimeIdCache::default();

    if tunnels
        .iter()
        .any(|resolved| runtime_id_cache.runtime_id_for_resolved_tunnel(resolved) == runtime_id)
    {
        return Ok(());
    }

    Err(AppError::InvalidInput(format!(
        "未定義の runtime ID です: {runtime_id}"
    )))
}

/// runtime 状態を HashMap 検索用の借用キーへ変換する
fn runtime_status_lookup_key(status: &ScopedRuntimeStatus) -> (RuntimeScope, &str) {
    (
        runtime_scope_for_source(status.status.state.source_kind),
        status.status.state.runtime_id.as_str(),
    )
}

/// runtime 状態表示の並び順を取得する
fn runtime_process_state_sort_rank(process_state: ProcessState) -> u8 {
    match process_state {
        ProcessState::Running => 0,
        ProcessState::Stale => 1,
    }
}

/// 解決済みパスを表示用へ変換する
fn path_view(paths: &RuntimePaths) -> PathView {
    let mut display_path_cache = DisplayPathCache::default();

    path_view_with_cache(paths, &mut display_path_cache)
}

/// 解決済みパスをキャッシュ済み表示パスで表示用へ変換する
fn path_view_with_cache(paths: &RuntimePaths, display_paths: &mut DisplayPathCache) -> PathView {
    PathView {
        workspace_path: paths
            .preferences
            .active_workspace_path
            .as_deref()
            .map(|path| display_paths.display_path(path))
            .unwrap_or_default(),
        workspace_history: paths
            .preferences
            .workspace_history
            .iter()
            .map(|path| display_paths.display_path(path))
            .collect(),
        local_config_path: paths
            .local_config_path
            .as_deref()
            .map(|path| display_paths.display_path(path))
            .unwrap_or_default(),
        local_override_config_path: paths
            .local_config_path
            .as_ref()
            .map(|_| display_paths.display_path(&paths.config_paths.local_override))
            .unwrap_or_default(),
        global_config_path: paths
            .global_config_display_path
            .as_deref()
            .map(|path| display_paths.display_path(path))
            .unwrap_or_default(),
        use_global: paths.preferences.use_global,
        global_state_path: display_paths.display_path(&paths.global_state_path),
        workspace_state_path: paths
            .workspace_state_path
            .as_deref()
            .map(|path| display_paths.display_path(path))
            .unwrap_or_default(),
        global_state_exists: paths.global_state_path.exists(),
        workspace_state_exists: paths
            .workspace_state_path
            .as_deref()
            .is_some_and(Path::exists),
        show_dock_icon_when_window_hidden: paths.preferences.show_dock_icon_when_window_hidden,
        confirm_running_tunnels_on_quit: paths.preferences.confirm_running_tunnels_on_quit,
        running_tunnels_on_quit_default_action: paths
            .preferences
            .running_tunnels_on_quit_default_action,
        show_tracked_runtime_bar: paths.preferences.show_tracked_runtime_bar,
    }
}

/// 設定検証結果を表示用へ変換する
fn validation_view(
    report: &ValidationReport,
    display_paths: &mut DisplayPathCache,
) -> ValidationView {
    ValidationView {
        is_valid: report.is_valid(),
        errors: report
            .errors
            .iter()
            .map(|issue| ValidationIssueView {
                source: issue.source.kind.to_string(),
                path: display_paths.display_path(&issue.source.path),
                tunnel_name: issue.tunnel_name.clone(),
                message: issue.message.clone(),
            })
            .collect(),
        warnings: report
            .warnings
            .iter()
            .map(|issue| ValidationIssueView {
                source: issue.source.kind.to_string(),
                path: display_paths.display_path(&issue.source.path),
                tunnel_name: issue.tunnel_name.clone(),
                message: issue.message.clone(),
            })
            .collect(),
    }
}

/// 設定済みトンネルを表示用へ変換する
fn tunnel_view(
    resolved: &ResolvedTunnelConfig,
    shared_tunnel: Option<&TunnelConfig>,
    runtime_id: &str,
    is_favorite: bool,
    auto_recover_enabled: bool,
    status: Option<&ScopedRuntimeStatus>,
    display_paths: &mut DisplayPathCache,
) -> TunnelView {
    let tunnel = &resolved.tunnel;

    TunnelView {
        id: tunnel.name.clone(),
        runtime_id: runtime_id.to_owned(),
        enabled: tunnel.enabled,
        is_overridden: resolved.is_overridden(),
        override_path: resolved
            .override_source
            .as_ref()
            .map(|source| display_paths.display_path(&source.path)),
        is_favorite,
        auto_recover_enabled,
        description: tunnel.description.clone(),
        tags: tunnel.tags.clone(),
        local_host: tunnel.effective_local_host().to_owned(),
        local_port: tunnel.local_port,
        local: format_local_endpoint(tunnel),
        remote_host: tunnel.remote_host.clone(),
        remote_port: tunnel.remote_port,
        remote: format_remote_endpoint(tunnel),
        ssh_user: tunnel.ssh_user.clone(),
        ssh_host: tunnel.ssh_host.clone(),
        ssh_port: tunnel.ssh_port,
        ssh: format_ssh_endpoint(tunnel),
        identity_file: tunnel.identity_file.clone(),
        source: resolved.source.kind.to_string(),
        source_path: display_paths.display_path(&resolved.source.path),
        shared: shared_tunnel.map(tunnel_definition_view),
        timeouts: timeout_view(resolved.timeouts),
        status: status.map(|status| runtime_status_view(status, display_paths)),
    }
}

/// トンネル本体を編集表示用へ変換する
fn tunnel_definition_view(tunnel: &TunnelConfig) -> TunnelDefinitionView {
    TunnelDefinitionView {
        enabled: tunnel.enabled,
        description: tunnel.description.clone(),
        tags: tunnel.tags.clone(),
        local_host: tunnel.effective_local_host().to_owned(),
        local_port: tunnel.local_port,
        remote_host: tunnel.remote_host.clone(),
        remote_port: tunnel.remote_port,
        ssh_user: tunnel.ssh_user.clone(),
        ssh_host: tunnel.ssh_host.clone(),
        ssh_port: tunnel.ssh_port,
        identity_file: tunnel.identity_file.clone(),
    }
}

/// 追跡中トンネルを表示用へ変換する
fn tracked_tunnel_view(
    status: &ScopedRuntimeStatus,
    display_paths: &mut DisplayPathCache,
) -> TrackedTunnelView {
    let runtime_key = runtime_status_key(status.runtime_scope, &status.status.state.runtime_id);

    TrackedTunnelView {
        id: status.status.state.name.clone(),
        runtime_id: status.status.state.runtime_id.clone(),
        runtime_scope: status.runtime_scope,
        runtime_key,
        local: format_state_local_endpoint(&status.status),
        remote: format_state_remote_endpoint(&status.status),
        ssh: format_state_ssh_endpoint(&status.status),
        status: runtime_status_view(status, display_paths),
    }
}

/// runtime 状態を表示用へ変換する
fn runtime_status_view(
    status: &ScopedRuntimeStatus,
    display_paths: &mut DisplayPathCache,
) -> RuntimeStatusView {
    RuntimeStatusView {
        runtime_id: status.status.state.runtime_id.clone(),
        runtime_scope: status.runtime_scope,
        runtime_key: runtime_status_key(status.runtime_scope, &status.status.state.runtime_id),
        pid: status.status.state.pid,
        state: match status.status.process_state {
            ProcessState::Running => "running".to_owned(),
            ProcessState::Stale => "stale".to_owned(),
        },
        source: status.status.state.source_kind.to_string(),
        source_path: display_paths.display_path(&status.status.state.source_path),
        started_at_unix_seconds: status.status.state.started_at_unix_seconds,
    }
}

/// runtime 状態の一意なキーを生成する
fn runtime_status_key(scope: RuntimeScope, id: &str) -> String {
    format!("{scope}:{id}")
}

/// タイムアウト設定を表示用へ変換する
fn timeout_view(timeouts: ResolvedTimeoutConfig) -> TimeoutView {
    TimeoutView {
        connect_timeout_seconds: timeouts.connect_timeout_seconds,
        server_alive_interval_seconds: timeouts.server_alive_interval_seconds,
        server_alive_count_max: timeouts.server_alive_count_max,
        start_grace_milliseconds: timeouts.start_grace_milliseconds,
    }
}

/// 検証結果が指定スコープで開始可能な状態かを判定する
fn ensure_valid_report_for_source(
    report: &ValidationReport,
    source_kind: Option<ConfigSourceKind>,
) -> Result<(), AppError> {
    let errors = report
        .errors
        .iter()
        .filter(|error| {
            source_kind
                .map(|source_kind| error.source.kind == source_kind)
                .unwrap_or(true)
        })
        .map(|error| error.message.clone())
        .collect::<Vec<_>>();

    if errors.is_empty() {
        return Ok(());
    }

    Err(AppError::InvalidConfig(errors.join(", ")))
}

/// 追加対象トンネルの意味的な不備を検証する
fn validate_new_tunnel(
    config: &EffectiveConfig,
    kind: ConfigSourceKind,
    tunnel: &TunnelConfig,
) -> Result<(), AppError> {
    validate_tunnel_fields(tunnel)?;

    let index = ScopedTunnelValidationIndex::new(config, kind);
    validate_new_tunnel_against_index(&index, tunnel)
}

/// 追加対象の複数トンネルに意味的な不備がないことを検証する
fn validate_new_tunnels(
    config: &EffectiveConfig,
    kind: ConfigSourceKind,
    tunnels: &[TunnelConfig],
) -> Result<(), AppError> {
    let index = ScopedTunnelValidationIndex::new(config, kind);
    let mut names = HashSet::new();
    let mut local_ports = HashMap::<u16, String>::new();

    for tunnel in tunnels {
        validate_tunnel_fields(tunnel)?;
        validate_new_tunnel_against_index(&index, tunnel)?;

        if !names.insert(tunnel.name.clone()) {
            return Err(AppError::InvalidInput(format!(
                "追加候補内で name が重複しています: {}",
                tunnel.name
            )));
        }

        if let Some(existing_name) = local_ports.insert(tunnel.local_port, tunnel.name.clone()) {
            return Err(AppError::InvalidInput(format!(
                "追加候補内で local_port が重複しています: {} ({existing_name})",
                tunnel.local_port
            )));
        }
    }

    Ok(())
}

/// 追加検証用に同一 scope の既存トンネルを索引化する
#[derive(Debug)]
struct ScopedTunnelValidationIndex<'a> {
    by_name: HashMap<&'a str, ScopedTunnelRef<'a>>,
    by_local_port: HashMap<u16, ScopedTunnelRef<'a>>,
}

impl<'a> ScopedTunnelValidationIndex<'a> {
    /// raw 設定から指定 scope の検証索引を初期化する
    fn new(config: &'a EffectiveConfig, kind: ConfigSourceKind) -> Self {
        let mut by_name = HashMap::new();
        let mut by_local_port = HashMap::new();

        for resolved in source_tunnels_for_scope(config, kind) {
            by_name
                .entry(resolved.tunnel.name.as_str())
                .or_insert(resolved);
            by_local_port
                .entry(resolved.tunnel.local_port)
                .or_insert(resolved);
        }

        Self {
            by_name,
            by_local_port,
        }
    }
}

/// スコープ付きの raw トンネル設定参照を保持する
#[derive(Debug, Clone, Copy)]
struct ScopedTunnelRef<'a> {
    source: &'a ConfigSource,
    tunnel: &'a TunnelConfig,
}

/// 指定スコープに含まれる raw トンネル設定を取得する
fn source_tunnels_for_scope(
    config: &EffectiveConfig,
    kind: ConfigSourceKind,
) -> Vec<ScopedTunnelRef<'_>> {
    if config.sources.is_empty() {
        return config
            .tunnels
            .iter()
            .filter(|resolved| resolved.source.kind == kind)
            .map(|resolved| ScopedTunnelRef {
                source: &resolved.source,
                tunnel: &resolved.tunnel,
            })
            .collect();
    }

    config
        .sources
        .iter()
        .filter(|file| file.source.kind == kind)
        .flat_map(|file| {
            file.tunnels.iter().map(|tunnel| ScopedTunnelRef {
                source: &file.source,
                tunnel,
            })
        })
        .collect()
}

/// 追加候補が既存トンネルと競合しないことを検証する
fn validate_new_tunnel_against_index(
    index: &ScopedTunnelValidationIndex<'_>,
    tunnel: &TunnelConfig,
) -> Result<(), AppError> {
    if let Some(existing) = index.by_name.get(tunnel.name.as_str()) {
        return Err(AppError::InvalidInput(format!(
            "同じ name のトンネルが既に存在します: {} ({})",
            existing.tunnel.name,
            format_path_for_display(&existing.source.path)
        )));
    }

    if let Some(existing) = index.by_local_port.get(&tunnel.local_port) {
        return Err(AppError::InvalidInput(format!(
            "local_port は既存トンネルと重複しています: {} ({})",
            tunnel.local_port, existing.tunnel.name
        )));
    }

    Ok(())
}

/// 複製元トンネルへ入力値を適用した追加候補を生成する
fn duplicate_tunnel_config(
    config: &EffectiveConfig,
    kind: ConfigSourceKind,
    source_id: &str,
    duplicate: DuplicateTunnelInput,
) -> Result<TunnelConfig, AppError> {
    let source = config
        .configured_tunnels
        .iter()
        .find(|resolved| resolved.source.kind == kind && resolved.tunnel.name == source_id)
        .ok_or_else(|| {
            AppError::InvalidInput(format!("複製元トンネルが見つかりません: {source_id}"))
        })?;

    Ok(duplicate.into_tunnel_config(source.tunnel.clone()))
}

/// 更新対象トンネルの意味的な不備を検証する
fn validate_updated_tunnel(
    config: &EffectiveConfig,
    kind: ConfigSourceKind,
    current_id: &str,
    tunnel: &TunnelConfig,
) -> Result<(), AppError> {
    validate_tunnel_fields(tunnel)?;

    let mut existing_id = None;
    let mut existing_local_port = None;

    for resolved in source_tunnels_for_scope(config, kind) {
        if resolved.tunnel.name == current_id {
            continue;
        }

        if existing_id.is_none() && resolved.tunnel.name == tunnel.name {
            existing_id = Some(resolved);
        }

        if existing_local_port.is_none() && resolved.tunnel.local_port == tunnel.local_port {
            existing_local_port = Some(resolved);
        }

        if existing_id.is_some() && existing_local_port.is_some() {
            break;
        }
    }

    if let Some(existing) = existing_id {
        return Err(AppError::InvalidInput(format!(
            "同じ name のトンネルが既に存在します: {} ({})",
            existing.tunnel.name,
            format_path_for_display(&existing.source.path)
        )));
    }

    if let Some(existing) = existing_local_port {
        return Err(AppError::InvalidInput(format!(
            "local_port は既存トンネルと重複しています: {} ({})",
            tunnel.local_port, existing.tunnel.name
        )));
    }

    Ok(())
}

/// override 更新後の実効トンネルに意味的な不備がないことを検証する
fn validate_updated_effective_tunnel(
    config: &EffectiveConfig,
    kind: ConfigSourceKind,
    current_id: &str,
    tunnel: &TunnelConfig,
) -> Result<(), AppError> {
    validate_tunnel_fields(tunnel)?;

    if let Some(existing) = config.configured_tunnels.iter().find(|resolved| {
        resolved.source.kind == kind
            && resolved.tunnel.name != current_id
            && resolved.tunnel.local_port == tunnel.local_port
    }) {
        return Err(AppError::InvalidInput(format!(
            "local_port は既存トンネルと重複しています: {} ({})",
            tunnel.local_port, existing.tunnel.name
        )));
    }

    Ok(())
}

/// アプリ入力と共有設定の差分から local override を生成する
fn tunnel_override_from_form(
    base: &TunnelConfig,
    tunnel: &TunnelConfig,
    existing_override: Option<&TunnelConfigOverride>,
) -> TunnelConfigOverride {
    let mut tunnel_override = TunnelConfigOverride::new(base.name.clone());
    tunnel_override.enabled = (tunnel.enabled != base.enabled).then_some(tunnel.enabled);
    tunnel_override.description = concrete_optional_string_override(
        base.description.as_deref(),
        tunnel.description.as_deref(),
    );
    tunnel_override.tags = (tunnel.tags != base.tags).then(|| tunnel.tags.clone());
    tunnel_override.local_host = (tunnel.effective_local_host() != base.effective_local_host())
        .then(|| tunnel.effective_local_host().to_owned());
    tunnel_override.local_port =
        (tunnel.local_port != base.local_port).then_some(tunnel.local_port);
    tunnel_override.remote_host =
        (tunnel.remote_host != base.remote_host).then(|| tunnel.remote_host.clone());
    tunnel_override.remote_port =
        (tunnel.remote_port != base.remote_port).then_some(tunnel.remote_port);
    tunnel_override.ssh_user = (tunnel.ssh_user != base.ssh_user).then(|| tunnel.ssh_user.clone());
    tunnel_override.ssh_host = (tunnel.ssh_host != base.ssh_host).then(|| tunnel.ssh_host.clone());
    tunnel_override.ssh_port = tunnel
        .ssh_port
        .filter(|ssh_port| Some(*ssh_port) != base.ssh_port);
    tunnel_override.identity_file = concrete_optional_string_override(
        base.identity_file.as_deref(),
        tunnel.identity_file.as_deref(),
    );
    tunnel_override.timeouts = existing_override
        .map(|existing| existing.timeouts.clone())
        .unwrap_or_default();

    tunnel_override
}

/// 具体値だけを許可する任意文字列の上書きを生成する
fn concrete_optional_string_override(base: Option<&str>, value: Option<&str>) -> Option<String> {
    value
        .filter(|value| Some(*value) != base)
        .map(str::to_owned)
}

/// トンネル入力値の単体制約を検証する
fn validate_tunnel_fields(tunnel: &TunnelConfig) -> Result<(), AppError> {
    ensure_required("name", &tunnel.name)?;
    ensure_required("local_host", tunnel.effective_local_host())?;
    ensure_required("remote_host", &tunnel.remote_host)?;
    ensure_required("ssh_user", &tunnel.ssh_user)?;
    ensure_required("ssh_host", &tunnel.ssh_host)?;

    if tunnel
        .effective_local_host()
        .chars()
        .any(char::is_whitespace)
    {
        return Err(AppError::InvalidInput(
            "local_host に空白文字は使用できません".to_owned(),
        ));
    }

    for tag in &tunnel.tags {
        if !tag_is_valid(tag) {
            return Err(AppError::InvalidInput(format!(
                "tag は小文字 ASCII、数字、'-'、'_'、'.'、'/' のみ使用できます: {tag}"
            )));
        }
    }

    Ok(())
}

/// 必須入力が空でないことを検証する
fn ensure_required(name: &str, value: &str) -> Result<(), AppError> {
    if value.trim().is_empty() {
        return Err(AppError::InvalidInput(format!("{name} は必須です")));
    }

    Ok(())
}

/// アプリの一括開始操作としてトンネルを開始する
fn run_start_tunnel_operations(
    paths: &RuntimePaths,
    lookup: &ConfiguredTunnelLookup<'_>,
    targets: &[OperationTargetInput],
    progress: &mut OperationProgressEmitter<'_>,
) -> Result<OperationReport, AppError> {
    ensure_operation_targets_selected(targets)?;

    let mut outcomes = (0..targets.len()).map(|_| None).collect::<Vec<_>>();
    let mut groups = Vec::new();

    for (index, target) in targets.iter().enumerate() {
        match resolve_start_operation_target(paths, lookup, index, target) {
            Ok((state_path, operation_target)) => {
                push_start_operation_group(&mut groups, state_path, operation_target);
            }
            Err(error) => {
                outcomes[index] = Some(operation_failure_outcome(target, error.to_string()));
                progress.advance();
            }
        }
    }

    for group in groups {
        let tunnels = group
            .targets
            .iter()
            .map(|target| target.tunnel.clone())
            .collect::<Vec<_>>();
        let mut reported_count = 0;

        match start_tunnels_with_progress(
            &tunnels,
            &group.state_path,
            START_TUNNELS_PARALLELISM,
            |_index, _result| {
                reported_count += 1;
                progress.advance();
            },
        ) {
            Ok(results) => {
                for (target, result) in group.targets.into_iter().zip(results) {
                    outcomes[target.index] =
                        Some(start_operation_result_outcome(&target.target, result));
                }
            }
            Err(error) => {
                let message = AppError::Runtime(error).to_string();
                let remaining_count = group.targets.len().saturating_sub(reported_count);
                for target in group.targets {
                    outcomes[target.index] =
                        Some(operation_failure_outcome(&target.target, message.clone()));
                }
                for _ in 0..remaining_count {
                    progress.advance();
                }
            }
        }
    }

    Ok(operation_report_from_outcomes(outcomes))
}

/// 開始操作の入力を状態ファイル単位の実行対象へ変換する
fn resolve_start_operation_target(
    paths: &RuntimePaths,
    lookup: &ConfiguredTunnelLookup<'_>,
    index: usize,
    target: &OperationTargetInput,
) -> Result<(PathBuf, StartOperationTarget), AppError> {
    let tunnel = resolve_configured_tunnel_target(lookup, target)?;
    let state_path = state_path_for_source(paths, tunnel.source.kind)?.to_path_buf();

    Ok((
        state_path,
        StartOperationTarget {
            index,
            target: target.clone(),
            tunnel: (*tunnel).clone(),
        },
    ))
}

/// 操作対象から設定済みトンネルを解決する
fn resolve_configured_tunnel_target<'a>(
    lookup: &ConfiguredTunnelLookup<'a>,
    target: &OperationTargetInput,
) -> Result<&'a ResolvedTunnelConfig, AppError> {
    if let Some(runtime_id) = target.runtime_id.as_deref() {
        return lookup.by_runtime_id(runtime_id).ok_or_else(|| {
            AppError::InvalidInput(format!("未定義の runtime ID です: {runtime_id}"))
        });
    }

    lookup
        .by_name(&target.id)
        .ok_or_else(|| AppError::InvalidInput(format!("未定義のトンネル name です: {}", target.id)))
}

/// 手動開始対象に対応する runtime ID を取得する
fn auto_recover_runtime_ids_for_operation_targets(
    lookup: &ConfiguredTunnelLookup<'_>,
    targets: &[OperationTargetInput],
) -> Vec<String> {
    let mut runtime_id_cache = RuntimeIdCache::default();

    targets
        .iter()
        .filter_map(|target| {
            if let Some(runtime_id) = target.runtime_id.clone() {
                return Some(runtime_id);
            }

            resolve_configured_tunnel_target(lookup, target)
                .ok()
                .map(|resolved| runtime_id_cache.runtime_id_for_resolved_tunnel(resolved))
        })
        .collect()
}

/// 停止操作対象から runtime ID と state path を解決する
fn resolve_stop_operation_target(
    paths: &RuntimePaths,
    lookup: &ConfiguredTunnelLookup<'_>,
    target: &OperationTargetInput,
) -> Result<(String, PathBuf), AppError> {
    if let Some(runtime_id) = target.runtime_id.clone() {
        let state_path = match target.runtime_scope {
            Some(scope) => state_path_for_runtime_scope(paths, scope)?.to_path_buf(),
            None => {
                let tunnel = resolve_configured_tunnel_target(lookup, target)?;
                state_path_for_source(paths, tunnel.source.kind)?.to_path_buf()
            }
        };

        return Ok((runtime_id, state_path));
    }

    if let Some(scope) = target.runtime_scope {
        let state_path = state_path_for_runtime_scope(paths, scope)?.to_path_buf();
        let runtime_id = tunnel_statuses(&state_path)?
            .into_iter()
            .find(|status| status.state.name == target.id)
            .map(|status| status.state.runtime_id)
            .ok_or_else(|| {
                AppError::InvalidInput(format!(
                    "追跡中のトンネル name ではありません: {}",
                    target.id
                ))
            })?;

        return Ok((runtime_id, state_path));
    }

    let tunnel = resolve_configured_tunnel_target(lookup, target)?;
    let state_path = state_path_for_source(paths, tunnel.source.kind)?.to_path_buf();

    Ok((runtime_id_for_resolved_tunnel(tunnel), state_path))
}

/// 同一 state file の開始対象を同じ実行グループへ追加する
fn push_start_operation_group(
    groups: &mut Vec<StartOperationGroup>,
    state_path: PathBuf,
    target: StartOperationTarget,
) {
    if let Some(group) = groups
        .iter_mut()
        .find(|group| group.state_path == state_path)
    {
        group.targets.push(target);
        return;
    }

    groups.push(StartOperationGroup {
        state_path,
        targets: vec![target],
    });
}

/// 開始結果をアプリ表示用の一括操作結果へ変換する
fn start_operation_result_outcome(
    target: &OperationTargetInput,
    result: Result<StartedTunnel, TunnelRuntimeError>,
) -> OperationOutcome {
    match start_tunnel_result_for_app(result) {
        Ok(Some(message)) => OperationOutcome::Succeeded(OperationSuccessView {
            id: operation_target_label(target),
            message,
        }),
        Ok(None) => OperationOutcome::Skipped,
        Err(error) => operation_failure_outcome(target, error.to_string()),
    }
}

/// 単体開始結果をアプリ表示用メッセージへ変換する
fn start_tunnel_result_for_app(
    result: Result<StartedTunnel, TunnelRuntimeError>,
) -> Result<Option<String>, AppError> {
    match result {
        Ok(started) => Ok(Some(start_success_message(started))),
        Err(TunnelRuntimeError::AlreadyRunning { name, pid, .. }) => {
            Ok(Some(start_already_running_message(&name, pid)))
        }
        Err(error) => Err(AppError::Runtime(error)),
    }
}

/// アプリの一括停止操作としてトンネルを停止する
fn run_stop_tunnel_operations(
    paths: &RuntimePaths,
    lookup: &ConfiguredTunnelLookup<'_>,
    targets: &[OperationTargetInput],
    progress: &mut OperationProgressEmitter<'_>,
) -> Result<(OperationReport, Vec<String>), AppError> {
    ensure_operation_targets_selected(targets)?;

    let mut outcomes = (0..targets.len()).map(|_| None).collect::<Vec<_>>();
    let mut groups = Vec::new();
    let mut reset_runtime_ids = Vec::new();

    for (index, target) in targets.iter().enumerate() {
        match resolve_stop_operation_target(paths, lookup, target) {
            Ok((runtime_id, state_path)) => {
                reset_runtime_ids.push(runtime_id.clone());
                push_stop_operation_group(
                    &mut groups,
                    state_path,
                    StopOperationTarget {
                        index,
                        target: target.clone(),
                        runtime_id,
                    },
                );
            }
            Err(error) => {
                outcomes[index] = Some(operation_failure_outcome(target, error.to_string()));
                progress.advance();
            }
        }
    }

    for group in groups {
        let runtime_ids = group
            .targets
            .iter()
            .map(|target| target.runtime_id.clone())
            .collect::<Vec<_>>();
        let mut reported_count = 0;

        match stop_tunnels_with_progress_core(&runtime_ids, &group.state_path, |_index, _result| {
            reported_count += 1;
            progress.advance();
        }) {
            Ok(results) => {
                for (target, result) in group.targets.into_iter().zip(results) {
                    outcomes[target.index] = Some(stop_operation_result_outcome(
                        &target.target,
                        stop_tunnel_result_for_app(result),
                    ));
                }
            }
            Err(error) => {
                let message = AppError::Runtime(error).to_string();
                let remaining_count = group.targets.len().saturating_sub(reported_count);
                for target in group.targets {
                    outcomes[target.index] =
                        Some(operation_failure_outcome(&target.target, message.clone()));
                }
                for _ in 0..remaining_count {
                    progress.advance();
                }
            }
        }
    }

    Ok((operation_report_from_outcomes(outcomes), reset_runtime_ids))
}

/// 停止結果をアプリ表示用の一括操作結果へ変換する
fn stop_operation_result_outcome(
    target: &OperationTargetInput,
    result: Result<Option<String>, AppError>,
) -> OperationOutcome {
    match result {
        Ok(Some(message)) => OperationOutcome::Succeeded(OperationSuccessView {
            id: operation_target_label(target),
            message,
        }),
        Ok(None) => OperationOutcome::Skipped,
        Err(error) => operation_failure_outcome(target, error.to_string()),
    }
}

/// 同一 state file の停止対象を同じ実行グループへ追加する
fn push_stop_operation_group(
    groups: &mut Vec<StopOperationGroup>,
    state_path: PathBuf,
    target: StopOperationTarget,
) {
    if let Some(group) = groups
        .iter_mut()
        .find(|group| group.state_path == state_path)
    {
        group.targets.push(target);
        return;
    }

    groups.push(StopOperationGroup {
        state_path,
        targets: vec![target],
    });
}

/// 自動復旧 worker をバックグラウンドで開始する
fn start_auto_recover_worker(app: tauri::AppHandle) {
    thread::spawn(move || {
        let interval = Duration::from_secs(AUTO_RECOVER_INTERVAL_SECONDS);

        let mut previous = None;
        loop {
            thread::sleep(interval);
            run_auto_recover_worker_cycle(&app, &mut previous);
        }
    });
}

/// 自動復旧 worker の監視周期 1 回分を実行する
fn run_auto_recover_worker_cycle(
    app: &tauri::AppHandle,
    previous: &mut Option<(u64, MonitorSnapshot)>,
) {
    let revision = app
        .state::<TrayState>()
        .menu_revision
        .load(Ordering::Relaxed);
    if previous
        .as_ref()
        .is_some_and(|(last, snapshot)| *last == revision && snapshot.unchanged())
    {
        return;
    }

    *previous = None;
    let operation_lock = app.state::<OperationLockState>();
    let auto_recover_state = app.state::<AutoRecoverState>();
    let commands = app.state::<BackgroundCommandState>();
    let now = current_unix_seconds_for_app();
    let result = run_auto_recover_if_active(&operation_lock, &commands.quit_state, || {
        let mut worker_state = auto_recover_state
            .0
            .lock()
            .expect("auto recover state should not be poisoned");

        auto_recover_current_stale_tunnels(app, &mut worker_state, now)
    });

    let (result, tray_model, snapshot) = match result.map(Option::flatten) {
        Ok(Some(cycle)) => (Ok(cycle.report), cycle.tray_model, cycle.snapshot),
        Ok(None) => return,
        Err(error) => (Err(error), None, None),
    };

    let update = match tray_model {
        Some(model) => refresh_tray_menu_in_place_from_model(app, &model),
        None => refresh_tray_menu_in_place(app),
    };
    match update {
        Ok(TrayInPlaceMenuUpdate::Apply) => *previous = snapshot.map(|value| (revision, value)),
        Ok(TrayInPlaceMenuUpdate::RebuildRequired) => {
            let _ = rebuild_tray_menu(app);
        }
        Err(_) => {}
    }

    let mut worker_state = auto_recover_state
        .0
        .lock()
        .expect("auto recover state should not be poisoned");
    let event = match result {
        Ok(report) => auto_recover_notification_event(&mut worker_state, report),
        Err(error) => auto_recover_error_notification_event(&mut worker_state, error.to_string()),
    };

    if let Some(event) = event {
        let _ = app.emit(TRAY_OPERATION_RESULT_EVENT, event);
    }
}

/// 終了時の状態収集と排他し、終了確認中の自動復旧を抑止する
fn run_auto_recover_if_active<T, F>(
    operation_lock: &OperationLockState,
    quit_state: &QuitConfirmationStateHandle,
    operation: F,
) -> Result<Option<T>, AppError>
where
    F: FnOnce() -> Result<T, AppError>,
{
    with_operation_lock(operation_lock, || {
        if quit_state.get() != QuitConfirmationState::Idle {
            return Ok(None);
        }

        operation().map(Some)
    })
}

struct MonitorCycle {
    report: AutoRecoverReport,
    tray_model: Option<TrayMenuModel>,
    snapshot: Option<MonitorSnapshot>,
}

/// 自動復旧を行わない周期の読み込み失敗は復旧エラーとして通知せず、次の周期で再取得する。
fn auto_recover_current_stale_tunnels(
    app: &tauri::AppHandle,
    worker_state: &mut AutoRecoverWorkerState,
    now: u64,
) -> Result<Option<MonitorCycle>, AppError> {
    let (paths, observed) = monitor_paths(app)?;
    let config = load_config_with_validation(app, &paths);
    monitor_tunnels(&paths, observed, config, worker_state, now)
}

fn monitor_tunnels(
    paths: &RuntimePaths,
    observed: MonitorSnapshot,
    config: Result<ConfigWithValidation, AppError>,
    worker_state: &mut AutoRecoverWorkerState,
    now: u64,
) -> Result<Option<MonitorCycle>, AppError> {
    let tray_only = auto_recover_scan_can_be_skipped(paths, worker_state);
    let config = match config {
        Err(_) if tray_only => return Ok(None),
        result => result?,
    };
    let tray_only = tray_only || !config.config.has_sources();
    if !tray_only {
        ensure_valid_report_for_source(&config.validation, None)?;
    }

    let statuses = match load_scoped_runtime_statuses(paths) {
        Err(_) if tray_only => return Ok(None),
        result => result?,
    };
    let (report, tray_model) = if tray_only {
        let model = build_tray_menu_model(paths, &config, &statuses);
        (AutoRecoverReport::default(), Some(model))
    } else {
        auto_recover_from_loaded_statuses(
            paths,
            &config,
            &statuses,
            worker_state,
            now,
            start_auto_recover_targets,
        )?
    };

    let snapshot = if tray_model.is_some() && worker_state.pending_confirmations.is_empty() {
        observed.with_statuses(&statuses)
    } else {
        None
    };
    Ok(Some(MonitorCycle {
        report,
        tray_model,
        snapshot,
    }))
}

/// 復旧操作が不要な周期では検査済み状態をトレイ表示にも再利用する
fn auto_recover_from_loaded_statuses<F>(
    runtime_paths: &RuntimePaths,
    config_with_validation: &ConfigWithValidation,
    statuses: &[ScopedRuntimeStatus],
    worker_state: &mut AutoRecoverWorkerState,
    now: u64,
    start_targets: F,
) -> Result<(AutoRecoverReport, Option<TrayMenuModel>), AppError>
where
    F: FnOnce(&[AutoRecoverTarget], &mut AutoRecoverWorkerState, u64) -> AutoRecoverReport,
{
    let mut report = AutoRecoverReport::default();
    let mut targets = auto_recover_targets_from_statuses(
        runtime_paths,
        &config_with_validation.config,
        statuses,
        &mut report,
    )?;

    // 再試行中に接続設定が変わった場合は以前の失敗通知と区別し、手動起動の案内を一度だけ表示する。
    for paused in &report.failed {
        let id = &paused.runtime_id;
        if worker_state.backoffs.contains_key(id)
            || worker_state.pending_confirmations.contains_key(id)
        {
            worker_state.reset_runtime(id);
        }
    }

    report.extend(confirm_auto_recover_pending(worker_state, statuses, now));
    targets.retain(|target| auto_recover_target_is_retryable(worker_state, target, now));

    if targets.is_empty() {
        return Ok((
            report,
            Some(build_tray_menu_model(
                runtime_paths,
                config_with_validation,
                statuses,
            )),
        ));
    }

    report.extend(start_targets(&targets, worker_state, now));

    // 失敗時もプロセス状態が変わり得るため、復旧を試みた周期では再検査する
    Ok((report, None))
}

/// 自動復旧スキャンを省略できるか判定する
fn auto_recover_scan_can_be_skipped(
    paths: &RuntimePaths,
    worker_state: &AutoRecoverWorkerState,
) -> bool {
    paths.preferences.auto_recover_tunnel_runtime_ids.is_empty()
        && worker_state.pending_confirmations.is_empty()
}

/// 現在の state から watched stale トンネルを収集する
#[cfg(test)]
fn collect_auto_recover_targets(
    paths: &RuntimePaths,
    config: &EffectiveConfig,
) -> Result<Vec<AutoRecoverTarget>, AppError> {
    let statuses = load_scoped_runtime_statuses(paths)?;

    auto_recover_targets_from_statuses(paths, config, &statuses, &mut AutoRecoverReport::default())
}

/// runtime 状態一覧から自動復旧対象だけを抽出する
fn auto_recover_targets_from_statuses(
    paths: &RuntimePaths,
    config: &EffectiveConfig,
    statuses: &[ScopedRuntimeStatus],
    report: &mut AutoRecoverReport,
) -> Result<Vec<AutoRecoverTarget>, AppError> {
    let watched_runtime_ids = paths
        .preferences
        .auto_recover_tunnel_runtime_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();

    if watched_runtime_ids.is_empty() {
        return Ok(Vec::new());
    }

    let lookup = ConfiguredTunnelLookup::new(config);
    let mut targets = Vec::new();
    for status in statuses {
        if status.status.process_state != ProcessState::Stale {
            continue;
        }

        let runtime_id = status.status.state.runtime_id.as_str();
        if !watched_runtime_ids.contains(runtime_id) {
            continue;
        }

        let Some(tunnel) = lookup.by_runtime_id(runtime_id) else {
            continue;
        };

        if !status.status.state.allows_auto_recovery(tunnel) {
            report.failed.push(AutoRecoverOperationFailure {
                id: runtime_status_key(status.runtime_scope, &status.status.state.name),
                runtime_id: runtime_id.to_owned(),
                message: "前回の接続設定と照合できません。設定を確認して手動で起動してください。"
                    .to_owned(),
            });
            continue;
        }

        targets.push(AutoRecoverTarget {
            id: status.status.state.name.clone(),
            runtime_id: runtime_id.to_owned(),
            runtime_scope: status.runtime_scope,
            state_path: state_path_for_runtime_scope(paths, status.runtime_scope)?.to_path_buf(),
            tunnel: tunnel.clone(),
        });
    }

    Ok(targets)
}

impl AutoRecoverTarget {
    /// 通知用 ID を生成する
    fn display_id(&self) -> String {
        runtime_status_key(self.runtime_scope, &self.id)
    }
}

/// 確認待ちの自動復旧結果を確定する
fn confirm_auto_recover_pending(
    worker_state: &mut AutoRecoverWorkerState,
    statuses: &[ScopedRuntimeStatus],
    now: u64,
) -> AutoRecoverReport {
    let due_runtime_ids = worker_state
        .pending_confirmations
        .iter()
        .filter(|(_runtime_id, pending)| pending.confirm_after_unix_seconds <= now)
        .map(|(runtime_id, _pending)| runtime_id.clone())
        .collect::<Vec<_>>();
    let mut report = AutoRecoverReport::default();

    for runtime_id in due_runtime_ids {
        let Some(pending) = worker_state.pending_confirmations.remove(&runtime_id) else {
            continue;
        };
        let status = find_scoped_runtime_status(statuses, pending.runtime_scope, &runtime_id);

        match status.map(|status| status.status.process_state) {
            Some(ProcessState::Running) => {
                worker_state.backoffs.remove(&runtime_id);
                worker_state
                    .notification
                    .clear_failure_notifications(&runtime_id);
                report.succeeded.push(AutoRecoverOperationSuccess {
                    id: pending.display_id(),
                    runtime_id,
                    message: status
                        .map(auto_recover_confirmation_success_message)
                        .unwrap_or_else(|| "running を確認しました".to_owned()),
                });
            }
            Some(ProcessState::Stale) => {
                let backoff_seconds = schedule_auto_recover_backoff(worker_state, &runtime_id, now);
                report.failed.push(AutoRecoverOperationFailure {
                    id: pending.display_id(),
                    runtime_id,
                    message: auto_recover_confirmation_failure_message(
                        "起動後の確認で stale のままでした",
                        backoff_seconds,
                    ),
                });
            }
            None => {
                let backoff_seconds = schedule_auto_recover_backoff(worker_state, &runtime_id, now);
                report.failed.push(AutoRecoverOperationFailure {
                    id: pending.display_id(),
                    runtime_id,
                    message: auto_recover_confirmation_failure_message(
                        "起動後の状態を確認できませんでした",
                        backoff_seconds,
                    ),
                });
            }
        }
    }

    report
}

impl AutoRecoverPendingConfirmation {
    /// 通知用 ID を生成する
    fn display_id(&self) -> String {
        runtime_status_key(self.runtime_scope, &self.id)
    }
}

/// 自動復旧対象が再試行可能か判定する
fn auto_recover_target_is_retryable(
    worker_state: &AutoRecoverWorkerState,
    target: &AutoRecoverTarget,
    now: u64,
) -> bool {
    if worker_state
        .pending_confirmations
        .contains_key(&target.runtime_id)
    {
        return false;
    }

    worker_state
        .backoffs
        .get(&target.runtime_id)
        .map(|backoff| backoff.retry_after_unix_seconds <= now)
        .unwrap_or(true)
}

/// 自動復旧対象を現在の設定で再起動し、確認待ちへ移行する
fn start_auto_recover_targets(
    targets: &[AutoRecoverTarget],
    worker_state: &mut AutoRecoverWorkerState,
    now: u64,
) -> AutoRecoverReport {
    let mut report = AutoRecoverReport::default();

    for group in targets.chunk_by(|a, b| a.state_path == b.state_path) {
        for batch in group.chunks(START_TUNNELS_PARALLELISM) {
            let tunnels = batch
                .iter()
                .map(|target| target.tunnel.clone())
                .collect::<Vec<_>>();
            let results =
                start_tunnels_core(&tunnels, &batch[0].state_path, START_TUNNELS_PARALLELISM);
            for (index, target) in batch.iter().enumerate() {
                let result = match &results {
                    Ok(results) => results[index].as_ref(),
                    Err(error) => Err(error),
                };
                match result {
                    Ok(_) | Err(TunnelRuntimeError::AlreadyRunning { .. }) => {
                        mark_auto_recover_confirmation_pending(worker_state, target, now);
                    }
                    Err(error) => {
                        let backoff_seconds =
                            schedule_auto_recover_backoff(worker_state, &target.runtime_id, now);
                        report.failed.push(AutoRecoverOperationFailure {
                            id: target.display_id(),
                            runtime_id: target.runtime_id.clone(),
                            message: auto_recover_confirmation_failure_message(
                                &error.to_string(),
                                backoff_seconds,
                            ),
                        });
                    }
                }
            }
        }
    }

    report
}

/// 自動復旧後の状態確認待ちを登録する
fn mark_auto_recover_confirmation_pending(
    worker_state: &mut AutoRecoverWorkerState,
    target: &AutoRecoverTarget,
    now: u64,
) {
    worker_state.pending_confirmations.insert(
        target.runtime_id.clone(),
        AutoRecoverPendingConfirmation {
            id: target.id.clone(),
            runtime_scope: target.runtime_scope,
            confirm_after_unix_seconds: now + AUTO_RECOVER_CONFIRMATION_SECONDS,
        },
    );
}

/// 自動復旧のバックオフを更新して待機秒数を返す
fn schedule_auto_recover_backoff(
    worker_state: &mut AutoRecoverWorkerState,
    runtime_id: &str,
    now: u64,
) -> u64 {
    let failure_count = worker_state
        .backoffs
        .get(runtime_id)
        .map(|backoff| backoff.failure_count.saturating_add(1))
        .unwrap_or(1);
    let backoff_seconds = auto_recover_backoff_seconds(failure_count);

    worker_state.backoffs.insert(
        runtime_id.to_owned(),
        AutoRecoverBackoff {
            failure_count,
            retry_after_unix_seconds: now + backoff_seconds,
        },
    );

    backoff_seconds
}

/// 自動復旧の失敗回数に対応するバックオフ秒数を返す
fn auto_recover_backoff_seconds(failure_count: u32) -> u64 {
    match failure_count {
        0 | 1 => AUTO_RECOVER_FIRST_BACKOFF_SECONDS,
        2 => AUTO_RECOVER_SECOND_BACKOFF_SECONDS,
        _ => AUTO_RECOVER_MAX_BACKOFF_SECONDS,
    }
}

/// runtime ID と scope に一致する状態を検索する
fn find_scoped_runtime_status<'a>(
    statuses: &'a [ScopedRuntimeStatus],
    runtime_scope: RuntimeScope,
    runtime_id: &str,
) -> Option<&'a ScopedRuntimeStatus> {
    statuses.iter().find(|status| {
        status.runtime_scope == runtime_scope && status.status.state.runtime_id == runtime_id
    })
}

/// 自動復旧確認成功の詳細文を生成する
fn auto_recover_confirmation_success_message(status: &ScopedRuntimeStatus) -> String {
    format!("running を確認しました (pid: {})", status.status.state.pid)
}

/// 自動復旧確認失敗の詳細文を生成する
fn auto_recover_confirmation_failure_message(message: &str, backoff_seconds: u64) -> String {
    format!("{message}。{backoff_seconds}秒後に再試行します")
}

/// 自動復旧結果を重複抑制済みの通知イベントへ変換する
fn auto_recover_notification_event(
    worker_state: &mut AutoRecoverWorkerState,
    report: AutoRecoverReport,
) -> Option<TrayOperationResultEvent> {
    for success in &report.succeeded {
        worker_state.reset_runtime(&success.runtime_id);
    }

    let new_failures = report
        .failed
        .into_iter()
        .filter(|failure| {
            worker_state
                .notification
                .insert_failure_notification(failure)
        })
        .collect::<Vec<_>>();
    let success_count = report.succeeded.len();
    let failure_count = new_failures.len();

    if success_count == 0 && failure_count == 0 {
        return None;
    }

    if failure_count == 0 {
        return Some(TrayOperationResultEvent {
            kind: "success".to_owned(),
            summary: format!("Auto recover で {success_count} 件を復旧しました"),
            detail: Some(auto_recover_success_detail(&report.succeeded)),
        });
    }

    Some(TrayOperationResultEvent {
        kind: if success_count > 0 {
            "warning"
        } else {
            "error"
        }
        .to_owned(),
        summary: if success_count > 0 {
            format!("Auto recover で {success_count} 件復旧、{failure_count} 件失敗しました")
        } else {
            format!("Auto recover で {failure_count} 件の復旧に失敗しました")
        },
        detail: Some(auto_recover_failure_detail(&new_failures)),
    })
}

/// 自動復旧全体の失敗を重複抑制済みの通知イベントへ変換する
fn auto_recover_error_notification_event(
    worker_state: &mut AutoRecoverWorkerState,
    message: String,
) -> Option<TrayOperationResultEvent> {
    auto_recover_notification_event(
        worker_state,
        AutoRecoverReport {
            succeeded: Vec::new(),
            failed: vec![AutoRecoverOperationFailure {
                id: AUTO_RECOVER_SYSTEM_FAILURE_ID.to_owned(),
                runtime_id: AUTO_RECOVER_SYSTEM_FAILURE_ID.to_owned(),
                message,
            }],
        },
    )
}

/// 自動復旧の成功詳細を生成する
fn auto_recover_success_detail(successes: &[AutoRecoverOperationSuccess]) -> String {
    successes
        .iter()
        .map(|success| format!("{}: {}", success.id, success.message))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 自動復旧の失敗詳細を生成する
fn auto_recover_failure_detail(failures: &[AutoRecoverOperationFailure]) -> String {
    failures
        .iter()
        .map(|failure| format!("{}: {}", failure.id, failure.message))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 自動復旧の失敗通知キーを生成する
fn auto_recover_failure_key(failure: &AutoRecoverOperationFailure) -> String {
    if failure.runtime_id == AUTO_RECOVER_SYSTEM_FAILURE_ID {
        return format!("system\0{}", failure.message);
    }

    auto_recover_runtime_failure_key(&failure.runtime_id)
}

/// runtime ID に対応する失敗通知キーを生成する
fn auto_recover_runtime_failure_key(runtime_id: &str) -> String {
    format!("runtime\0{runtime_id}")
}

/// 現在時刻を UNIX 秒で取得する
fn current_unix_seconds_for_app() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

/// アプリの停止操作としてトンネルを停止する
#[cfg(test)]
fn stop_tunnel_for_app(id: &str, state_path: &Path) -> Result<Option<String>, AppError> {
    stop_tunnel_result_for_app(fwd_deck_core::stop_tunnel(id, state_path))
}

/// 単体停止結果をアプリ表示用メッセージへ変換する
fn stop_tunnel_result_for_app(
    result: Result<StoppedTunnel, TunnelRuntimeError>,
) -> Result<Option<String>, AppError> {
    match result {
        Ok(stopped) => Ok(Some(stop_success_message(stopped))),
        Err(TunnelRuntimeError::NotTracked { runtime_id }) => {
            Ok(Some(stop_already_stopped_message(&runtime_id)))
        }
        Err(error) => Err(AppError::Runtime(error)),
    }
}

/// 複数トンネルに対する操作を順次実行して結果確定時に通知する
#[cfg(test)]
fn run_tunnel_operations_with_progress<F, G>(
    targets: &[OperationTargetInput],
    mut operation: F,
    mut on_result: G,
) -> Result<OperationReport, AppError>
where
    F: FnMut(&OperationTargetInput) -> Result<Option<String>, AppError>,
    G: FnMut(&OperationTargetInput),
{
    ensure_operation_targets_selected(targets)?;

    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    for target in targets {
        match operation(target) {
            Ok(Some(message)) => succeeded.push(OperationSuccessView {
                id: operation_target_label(target),
                message,
            }),
            Ok(None) => {}
            Err(error) => failed.push(OperationFailureView {
                id: operation_target_label(target),
                message: error.to_string(),
            }),
        }

        on_result(target);
    }

    Ok(OperationReport { succeeded, failed })
}

/// 操作対象が空でないことを検証する
fn ensure_operation_targets_selected(targets: &[OperationTargetInput]) -> Result<(), AppError> {
    if targets.is_empty() {
        return Err(AppError::InvalidInput(
            "操作対象のトンネルが選択されていません".to_owned(),
        ));
    }

    Ok(())
}

/// 失敗した操作結果を生成する
fn operation_failure_outcome(target: &OperationTargetInput, message: String) -> OperationOutcome {
    OperationOutcome::Failed(OperationFailureView {
        id: operation_target_label(target),
        message,
    })
}

/// 入力順を維持して一括操作レポートへ変換する
fn operation_report_from_outcomes(outcomes: Vec<Option<OperationOutcome>>) -> OperationReport {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    for outcome in outcomes.into_iter().flatten() {
        match outcome {
            OperationOutcome::Succeeded(success) => succeeded.push(success),
            OperationOutcome::Failed(failure) => failed.push(failure),
            OperationOutcome::Skipped => {}
        }
    }

    OperationReport { succeeded, failed }
}

/// 操作対象の表示名を生成する
fn operation_target_label(target: &OperationTargetInput) -> String {
    match target.runtime_scope {
        Some(scope) => format!("{} ({scope})", target.id),
        None => target.id.clone(),
    }
}

/// 開始成功時のメッセージを生成する
fn start_success_message(started: StartedTunnel) -> String {
    format!(
        "{} を開始しました (pid: {})",
        started.state.name, started.state.pid
    )
}

/// 開始済みの場合の成功メッセージを生成する
fn start_already_running_message(id: &str, pid: u32) -> String {
    format!("{id} はすでに開始済みです (pid: {pid})")
}

/// 停止成功時のメッセージを生成する
fn stop_success_message(stopped: StoppedTunnel) -> String {
    match stopped.previous_state {
        ProcessState::Running => format!(
            "{} を停止しました (pid: {})",
            stopped.state.name, stopped.state.pid
        ),
        ProcessState::Stale => format!(
            "{} の stale 状態を削除しました (pid: {})",
            stopped.state.name, stopped.state.pid
        ),
    }
}

/// 停止済みの場合の成功メッセージを生成する
fn stop_already_stopped_message(id: &str) -> String {
    format!("{id} はすでに停止済みです")
}

/// トンネル設定の local endpoint を生成する
fn format_local_endpoint(tunnel: &TunnelConfig) -> String {
    format!("{}:{}", tunnel.effective_local_host(), tunnel.local_port)
}

/// トンネル設定の remote endpoint を生成する
fn format_remote_endpoint(tunnel: &TunnelConfig) -> String {
    format!("{}:{}", tunnel.remote_host, tunnel.remote_port)
}

/// トンネル設定の SSH endpoint を生成する
fn format_ssh_endpoint(tunnel: &TunnelConfig) -> String {
    match tunnel.ssh_port {
        Some(port) => format!("{}@{}:{}", tunnel.ssh_user, tunnel.ssh_host, port),
        None => format!("{}@{}", tunnel.ssh_user, tunnel.ssh_host),
    }
}

/// 状態ファイルの local endpoint を生成する
fn format_state_local_endpoint(status: &TunnelRuntimeStatus) -> String {
    format!("{}:{}", status.state.local_host, status.state.local_port)
}

/// 状態ファイルの remote endpoint を生成する
fn format_state_remote_endpoint(status: &TunnelRuntimeStatus) -> String {
    format!("{}:{}", status.state.remote_host, status.state.remote_port)
}

/// 状態ファイルの SSH endpoint を生成する
fn format_state_ssh_endpoint(status: &TunnelRuntimeStatus) -> String {
    match status.state.ssh_port {
        Some(port) => format!(
            "{}@{}:{}",
            status.state.ssh_user, status.state.ssh_host, port
        ),
        None => format!("{}@{}", status.state.ssh_user, status.state.ssh_host),
    }
}

/// Path を表示用文字列へ変換する
fn display_path(path: &Path) -> String {
    path.display().to_string()
}

/// 必須入力の前後空白を除去する
fn trimmed_required(value: String) -> String {
    value.trim().to_owned()
}

/// 任意入力の前後空白を除去し、空文字列を未指定として扱う
fn trimmed_optional(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// identity_file の前後空白を除去し、HOME配下のパスをチルダ形式へ短縮する
fn trimmed_identity_file(value: Option<String>) -> Option<String> {
    trimmed_optional(value).map(|value| shorten_home_path_for_config(&value))
}

/// 設定保存用にHOME配下のパスをチルダ形式へ短縮する
fn shorten_home_path_for_config(path: &str) -> String {
    let Some(home) = env::var_os("HOME").map(PathBuf::from) else {
        return path.to_owned();
    };

    shorten_home_path_for_config_with_home(path, Some(home.as_path()))
}

/// 指定されたホームディレクトリを基準に設定保存用パスを短縮する
fn shorten_home_path_for_config_with_home(path: &str, home: Option<&Path>) -> String {
    let Some(home) = home.filter(|home| !home.as_os_str().is_empty()) else {
        return path.to_owned();
    };

    let path_ref = Path::new(path);
    let Ok(relative_path) = path_ref.strip_prefix(home) else {
        return path.to_owned();
    };

    if relative_path.as_os_str().is_empty() {
        return "~".to_owned();
    }

    format!("~/{}", relative_path.display())
}

#[cfg(test)]
mod tests {
    use std::{net::TcpListener, path::Path, sync::mpsc};

    use fwd_deck_core::{
        ConfigSource, LoadedConfigFile, TunnelState, TunnelStateFile,
        state::{read_state_file, write_state_file},
    };
    use tempfile::TempDir;

    use super::*;

    /// コマンドの処理結果を呼び出し元とは異なるスレッドから返すことを検証する
    #[test]
    fn background_command_runs_off_the_calling_thread() {
        let commands = BackgroundCommandState::default();
        let caller = thread::current().id();

        let worker = tauri::async_runtime::block_on(commands.run(|| Ok(thread::current().id())))
            .expect("run background command");

        assert_ne!(worker, caller);
    }

    /// 応答の await 順序によらず起動後の切り替えが最終状態になることを検証する
    #[test]
    fn background_commands_preserve_admission_order_before_polling() {
        let commands = BackgroundCommandState::default();
        let state = Arc::new(Mutex::new(("A", false)));
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let version = commands.run(move || {
            started_tx.send(()).expect("signal start");
            release_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("wait for release");
            Ok(())
        });
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("wait for version check");
        let start_state = state.clone();
        let start = commands.run(move || {
            *start_state.lock().expect("lock state") = ("A", true);
            Ok(())
        });
        let switch_state = state.clone();
        let switch = commands.run(move || {
            *switch_state.lock().expect("lock state") = ("B", false);
            Ok(())
        });

        release_tx.send(()).expect("release version check");
        tauri::async_runtime::block_on(switch).expect("switch workspace");
        tauri::async_runtime::block_on(start).expect("start tunnel");
        tauri::async_runtime::block_on(version).expect("complete version check");

        assert_eq!(*state.lock().expect("lock state"), ("B", false));
    }

    /// 応答の待機を中断しても起動状態の保存前に後続処理が実行されないことを検証する
    #[test]
    fn background_command_cancellation_keeps_running_operation_ordered() {
        let commands = BackgroundCommandState::default();
        let saved = Arc::new(Mutex::new(false));
        let worker_saved = saved.clone();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let command = commands.run(move || {
            started_tx.send(()).expect("signal start");
            release_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("wait for release");
            *worker_saved.lock().expect("lock saved") = true;
            Ok(())
        });
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("wait for start");

        drop(command);
        let next = commands.run(move || Ok(*saved.lock().expect("lock saved")));
        release_tx.send(()).expect("release cancelled command");
        let was_saved = tauri::async_runtime::block_on(next).expect("run next command");

        assert!(was_saved);
    }

    /// 終了前に受け付けた起動を停止対象に含め、後から届いた起動を拒否することを検証する
    #[test]
    fn background_quit_drains_admitted_starts_and_rejects_late_starts() {
        let commands = BackgroundCommandState::default();
        let running = Arc::new(Mutex::new(vec!["existing"]));
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let version = commands.run(move || {
            started_tx.send(()).expect("signal start");
            release_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("wait for release");
            Ok(())
        });
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("wait for version check");
        let start_running = running.clone();
        let start = commands.run(move || {
            start_running.lock().expect("lock running").push("new");
            Ok(())
        });

        commands.quit_state.set(QuitConfirmationState::Prompting);
        let quit_running = running.clone();
        let quit =
            commands.run_quit(move || Ok(quit_running.lock().expect("lock running").clone()));
        let late_running = running.clone();
        let late = commands.run(move || {
            late_running.lock().expect("lock running").push("late");
            Ok(())
        });
        release_tx.send(()).expect("release version check");
        let targets = tauri::async_runtime::block_on(quit).expect("collect quit targets");
        let late_result = tauri::async_runtime::block_on(late);
        tauri::async_runtime::block_on(start).expect("complete start");
        tauri::async_runtime::block_on(version).expect("complete version check");

        assert_eq!(targets, ["existing", "new"]);
        assert_eq!(late_result, Err(BACKGROUND_COMMAND_QUITTING.to_owned()));
        assert_eq!(*running.lock().expect("lock running"), ["existing", "new"]);
    }

    /// 対象収集が完了しても終了確認中は操作を受け付けないことを検証する
    #[test]
    fn background_commands_stay_closed_after_quit_collection() {
        let commands = BackgroundCommandState::default();
        commands.quit_state.set(QuitConfirmationState::Prompting);
        tauri::async_runtime::block_on(commands.run_quit(|| Ok(()))).expect("collect targets");

        let result =
            tauri::async_runtime::block_on(commands.run(|| panic!("must not start during prompt")));

        assert_eq!(result, Err::<(), _>(BACKGROUND_COMMAND_QUITTING.to_owned()));
    }

    /// 終了確定後も終了イベント処理前に新規操作を開始しないことを検証する
    #[test]
    fn background_commands_stay_closed_while_exiting() {
        let commands = BackgroundCommandState::default();
        commands.quit_state.set(QuitConfirmationState::Proceeding);

        let result =
            tauri::async_runtime::block_on(commands.run(|| panic!("must not start while exiting")));

        assert_eq!(result, Err::<(), _>(BACKGROUND_COMMAND_QUITTING.to_owned()));
    }

    /// 終了キャンセルまたは終了失敗から Idle に戻ると操作を再開できることを検証する
    #[test]
    fn background_commands_resume_after_quit_is_cancelled() {
        let commands = BackgroundCommandState::default();
        commands.quit_state.set(QuitConfirmationState::Prompting);
        tauri::async_runtime::block_on(commands.run_quit(|| Ok(()))).expect("collect targets");

        commands.quit_state.set(QuitConfirmationState::Idle);
        let result = tauri::async_runtime::block_on(commands.run(|| Ok("started")));

        assert_eq!(result, Ok("started"));
    }

    /// キュー上限を超えた要求を拒否して受け付け済みの要求を最後まで処理することを検証する
    #[test]
    fn background_queue_rejects_overflow_without_losing_admitted_commands() {
        let commands = BackgroundCommandState::default();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let first = commands.run(move || {
            started_tx.send(()).expect("signal start");
            release_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("wait for release");
            Ok(())
        });
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("wait for start");
        let pending = (0..BACKGROUND_COMMAND_QUEUE_CAPACITY)
            .map(|index| commands.run(move || Ok(index)))
            .collect::<Vec<_>>();

        let overflow = tauri::async_runtime::block_on(
            commands.run(|| -> Result<(), AppError> { panic!("overflow must not execute") }),
        );
        release_tx.send(()).expect("release first command");
        let completed = pending
            .into_iter()
            .map(|command| {
                tauri::async_runtime::block_on(command).expect("complete admitted command")
            })
            .collect::<Vec<_>>();
        tauri::async_runtime::block_on(first).expect("complete first command");

        assert!(overflow.is_err());
        assert_eq!(
            completed,
            (0..BACKGROUND_COMMAND_QUEUE_CAPACITY).collect::<Vec<_>>()
        );
    }

    /// 処理が panic しても失敗を返して後続の操作を実行することを検証する
    #[test]
    fn background_command_panic_does_not_block_following_commands() {
        let commands = BackgroundCommandState::default();

        let failure = tauri::async_runtime::block_on(
            commands.run(|| -> Result<(), AppError> { panic!("test panic") }),
        );
        let next = tauri::async_runtime::block_on(commands.run(|| Ok("completed")));

        assert!(failure.is_err());
        assert_eq!(next, Ok("completed"));
    }

    /// コマンド失敗後も後続の操作を実行できることを検証する
    #[test]
    fn background_command_error_does_not_block_following_commands() {
        let commands = BackgroundCommandState::default();

        let failure = tauri::async_runtime::block_on(
            commands.run(|| Err::<(), _>(AppError::InvalidInput("test failure".to_owned()))),
        );
        let next = tauri::async_runtime::block_on(commands.run(|| Ok("completed")));

        assert_eq!(failure, Err("入力が不正です: test failure".to_owned()));
        assert_eq!(next, Ok("completed"));
    }

    /// 終了確認中と終了確定後は自動復旧を開始しないことを検証する
    #[test]
    fn auto_recover_is_suppressed_while_quitting() {
        let operation_lock = OperationLockState::default();
        let quit_state = QuitConfirmationStateHandle::default();

        for state in [
            QuitConfirmationState::Prompting,
            QuitConfirmationState::Proceeding,
        ] {
            quit_state.set(state);
            let result = run_auto_recover_if_active(
                &operation_lock,
                &quit_state,
                || -> Result<(), AppError> {
                    panic!("must not recover while quitting");
                },
            );

            assert_eq!(result.expect("skip recovery"), None);
        }
    }

    /// 終了をキャンセルすると自動復旧を再開できることを検証する
    #[test]
    fn auto_recover_resumes_after_quit_is_cancelled() {
        let operation_lock = OperationLockState::default();
        let quit_state = QuitConfirmationStateHandle::default();
        quit_state.set(QuitConfirmationState::Prompting);

        quit_state.set(QuitConfirmationState::Idle);
        let result = run_auto_recover_if_active(&operation_lock, &quit_state, || Ok("recovered"));

        assert_eq!(result.expect("resume recovery"), Some("recovered"));
    }

    /// 終了前から実行中の自動復旧が保存した状態も終了対象に含めることを検証する
    #[test]
    fn quit_collection_waits_for_in_flight_auto_recovery() {
        let commands = BackgroundCommandState::default();
        let operation_lock = Arc::new(OperationLockState::default());
        let saved = Arc::new(Mutex::new(false));
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let worker_lock = operation_lock.clone();
        let worker_saved = saved.clone();
        let worker_quit_state = commands.quit_state.clone();
        let recovery = thread::spawn(move || {
            run_auto_recover_if_active(&worker_lock, &worker_quit_state, || {
                started_tx.send(()).expect("signal recovery start");
                release_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("wait for release");
                *worker_saved.lock().expect("lock saved") = true;
                Ok(())
            })
        });
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("wait for recovery start");

        commands.quit_state.set(QuitConfirmationState::Prompting);
        let quit = commands.run_quit(move || {
            with_operation_lock(&operation_lock, || Ok(*saved.lock().expect("lock saved")))
        });
        release_tx.send(()).expect("release recovery");
        let was_saved = tauri::async_runtime::block_on(quit).expect("collect quit state");
        recovery
            .join()
            .expect("join recovery")
            .expect("complete recovery");

        assert!(was_saved);
    }

    /// 正常な監視結果から再検査せず running のトレイ表示を生成することを検証する
    #[test]
    fn auto_recover_reuses_running_statuses_for_tray() {
        let (paths, config, statuses) = auto_recover_snapshot_for_test(ProcessState::Running);
        let mut worker = AutoRecoverWorkerState::default();

        let (report, model) = auto_recover_from_loaded_statuses(
            &paths,
            &config,
            &statuses,
            &mut worker,
            100,
            |_, _, _| panic!("running tunnels must not restart"),
        )
        .expect("inspect running tunnels");

        let model = model.expect("reuse inspected statuses");
        assert_eq!(report, AutoRecoverReport::default());
        assert!(model.local_tunnel_items[0].checked);
        assert_eq!(model.icon_kind, TrayIconKind::Active);
    }

    #[test]
    fn auto_recover_requires_manual_start_after_connection_change() {
        let (paths, config, mut statuses) = auto_recover_snapshot_for_test(ProcessState::Stale);
        statuses[0].status.state.ssh_host = "previous.example.com".to_owned();
        let mut worker = AutoRecoverWorkerState::default();

        let (report, model) = auto_recover_from_loaded_statuses(
            &paths,
            &config,
            &statuses,
            &mut worker,
            100,
            |_, _, _| panic!("unapproved connection must not restart"),
        )
        .unwrap();

        assert!(model.is_some());
        assert!(worker.backoffs.is_empty());
        assert_eq!(report.failed.len(), 1);
        assert!(report.failed[0].message.contains("手動で起動"));
        assert!(auto_recover_notification_event(&mut worker, report.clone()).is_some());
        assert!(auto_recover_notification_event(&mut worker, report).is_none());

        statuses[0].status.state =
            TunnelState::from_resolved_tunnel(&config.config.tunnels[0], 1000, 2);
        let targets = auto_recover_targets_from_statuses(
            &paths,
            &config.config,
            &statuses,
            &mut AutoRecoverReport::default(),
        )
        .unwrap();
        assert_eq!(targets.len(), 1);
    }

    #[test]
    fn changed_connection_supersedes_retry_notification_and_pending_check() {
        let (paths, config, mut statuses) = auto_recover_snapshot_for_test(ProcessState::Stale);
        let mut worker = AutoRecoverWorkerState::default();
        let id = statuses[0].status.state.runtime_id.clone();
        let previous = AutoRecoverOperationFailure {
            id: "workspace:db".to_owned(),
            runtime_id: id.clone(),
            message: "retry scheduled".to_owned(),
        };
        worker.notification.insert_failure_notification(&previous);
        schedule_auto_recover_backoff(&mut worker, &id, 100);
        let target = auto_recover_targets_from_statuses(
            &paths,
            &config.config,
            &statuses,
            &mut AutoRecoverReport::default(),
        )
        .unwrap()
        .remove(0);
        mark_auto_recover_confirmation_pending(&mut worker, &target, 200);
        statuses[0].status.state.remote_port += 1;

        let (report, _) = auto_recover_from_loaded_statuses(
            &paths,
            &config,
            &statuses,
            &mut worker,
            210,
            |_, _, _| panic!("changed connection must remain paused"),
        )
        .unwrap();

        assert!(worker.pending_confirmations.is_empty());
        assert!(worker.backoffs.is_empty());
        assert_eq!(report.failed.len(), 1);
        let event = auto_recover_notification_event(&mut worker, report.clone()).unwrap();
        assert!(event.detail.unwrap().contains("手動で起動"));
        assert!(auto_recover_notification_event(&mut worker, report).is_none());
    }

    /// バックオフ中は復旧を行わず同じ stale 状態をトレイへ渡すことを検証する
    #[test]
    fn auto_recover_reuses_stale_statuses_during_backoff() {
        let (paths, config, statuses) = auto_recover_snapshot_for_test(ProcessState::Stale);
        let mut worker = AutoRecoverWorkerState::default();
        worker.backoffs.insert(
            statuses[0].status.state.runtime_id.clone(),
            AutoRecoverBackoff {
                failure_count: 1,
                retry_after_unix_seconds: 105,
            },
        );

        let (report, model) = auto_recover_from_loaded_statuses(
            &paths,
            &config,
            &statuses,
            &mut worker,
            100,
            |_, _, _| panic!("backoff must suppress restart"),
        )
        .expect("inspect backoff");

        let model = model.expect("reuse stale statuses");
        assert_eq!(report, AutoRecoverReport::default());
        assert!(!model.local_tunnel_items[0].checked);
        assert_eq!(model.icon_kind, TrayIconKind::Idle);
    }

    /// 復旧成功直後は再検査を要求し従来の確認待ちと通知条件を維持することを検証する
    #[test]
    fn auto_recover_requests_fresh_tray_statuses_after_restart() {
        let (paths, config, statuses) = auto_recover_snapshot_for_test(ProcessState::Stale);
        let runtime_id = statuses[0].status.state.runtime_id.clone();
        let mut worker = AutoRecoverWorkerState::default();

        let (report, model) = auto_recover_from_loaded_statuses(
            &paths,
            &config,
            &statuses,
            &mut worker,
            100,
            |targets, worker, now| {
                assert_eq!(targets.len(), 1);
                mark_auto_recover_confirmation_pending(worker, &targets[0], now);
                AutoRecoverReport::default()
            },
        )
        .expect("restart stale tunnel");

        assert!(model.is_none());
        assert_eq!(
            worker.pending_confirmations[&runtime_id].confirm_after_unix_seconds,
            110
        );
        assert!(auto_recover_notification_event(&mut worker, report).is_none());
    }

    /// 復旧失敗時にも古い状態を再利用せず失敗レポートを維持することを検証する
    #[test]
    fn auto_recover_requests_fresh_tray_statuses_after_failed_restart() {
        let (paths, config, statuses) = auto_recover_snapshot_for_test(ProcessState::Stale);
        let mut worker = AutoRecoverWorkerState::default();
        let failure = AutoRecoverOperationFailure {
            id: "workspace:db".to_owned(),
            runtime_id: statuses[0].status.state.runtime_id.clone(),
            message: "restart failed".to_owned(),
        };
        let expected = failure.clone();

        let (report, model) = auto_recover_from_loaded_statuses(
            &paths,
            &config,
            &statuses,
            &mut worker,
            100,
            |_, _, _| AutoRecoverReport {
                succeeded: Vec::new(),
                failed: vec![failure],
            },
        )
        .expect("report failed restart");

        assert!(model.is_none());
        assert_eq!(report.failed, [expected]);
    }

    /// 自動復旧とトレイ表示を検証するための監視状態を生成する
    fn auto_recover_snapshot_for_test(
        process_state: ProcessState,
    ) -> (RuntimePaths, ConfigWithValidation, Vec<ScopedRuntimeStatus>) {
        let tunnel = resolved_tunnel_with_port("db", PathBuf::from("fwd-deck.toml"), 15432);
        let status = scoped_runtime_status(&tunnel, RuntimeScope::Workspace, process_state);
        let mut paths = runtime_paths_with_preferences(AppPreferences {
            auto_recover_tunnel_runtime_ids: vec![status.status.state.runtime_id.clone()],
            ..AppPreferences::default()
        });
        paths.workspace_state_path = Some(PathBuf::from("workspace-state.toml"));
        let config = Arc::new(EffectiveConfig::new(Vec::new(), vec![tunnel]));
        let validation = Arc::new(validate_config(&config));

        (
            paths,
            ConfigWithValidation { config, validation },
            vec![status],
        )
    }

    /// HOME配下の identity_file をチルダ形式へ短縮することを検証する
    #[test]
    fn shorten_home_path_for_config_with_home_shortens_home_child() {
        let home = Path::new("/Users/example");

        let result =
            shorten_home_path_for_config_with_home("/Users/example/.ssh/id_ed25519", Some(home));

        assert_eq!(result, "~/.ssh/id_ed25519");
    }

    /// HOME自身の identity_file をチルダへ短縮することを検証する
    #[test]
    fn shorten_home_path_for_config_with_home_shortens_home_itself() {
        let home = Path::new("/Users/example");

        let result = shorten_home_path_for_config_with_home("/Users/example", Some(home));

        assert_eq!(result, "~");
    }

    /// HOMEと同じ接頭辞を持つ別パスを短縮しないことを検証する
    #[test]
    fn shorten_home_path_for_config_with_home_keeps_sibling_path() {
        let home = Path::new("/Users/example");

        let result = shorten_home_path_for_config_with_home(
            "/Users/example-work/.ssh/id_ed25519",
            Some(home),
        );

        assert_eq!(result, "/Users/example-work/.ssh/id_ed25519");
    }

    /// 既にチルダ形式の identity_file を変更しないことを検証する
    #[test]
    fn shorten_home_path_for_config_with_home_keeps_existing_tilde_path() {
        let home = Path::new("/Users/example");

        let result = shorten_home_path_for_config_with_home("~/.ssh/id_ed25519", Some(home));

        assert_eq!(result, "~/.ssh/id_ed25519");
    }

    /// HOMEを解決できない場合に入力パスを維持することを検証する
    #[test]
    fn shorten_home_path_for_config_with_home_keeps_path_without_home() {
        let result = shorten_home_path_for_config_with_home("/Users/example/.ssh/id_ed25519", None);

        assert_eq!(result, "/Users/example/.ssh/id_ed25519");
    }

    /// preferences 未作成時の既定値を検証する
    #[test]
    fn missing_preferences_returns_defaults() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");

        let preferences = read_preferences_file(&path).expect("read missing preferences");

        assert_eq!(preferences, AppPreferences::default());
    }

    /// 未変更の preferences 書き込みがファイル作成を省略することを検証する
    #[test]
    fn unchanged_preferences_write_is_skipped() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");
        let preferences = AppPreferences::default();

        write_preferences_file_if_changed(&path, &preferences, &preferences)
            .expect("skip unchanged preferences write");

        assert!(!path.exists());
    }

    /// 変更済みの preferences が従来どおり保存されることを検証する
    #[test]
    fn changed_preferences_write_is_persisted() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");
        let original = AppPreferences::default();
        let next = AppPreferences {
            use_global: false,
            ..AppPreferences::default()
        };

        write_preferences_file_if_changed(&path, &original, &next)
            .expect("write changed preferences");
        let persisted = read_preferences_file(&path).expect("read persisted preferences");

        assert_eq!(persisted, next);
    }

    #[test]
    fn tray_only_read_error_is_not_reported_as_a_recovery_failure() {
        let (mut paths, _, _) = auto_recover_snapshot_for_test(ProcessState::Running);
        let mut worker = AutoRecoverWorkerState::default();
        let run = |paths: &RuntimePaths, worker: &mut AutoRecoverWorkerState| {
            let snapshot = MonitorSnapshot {
                files: vec![],
                listeners: vec![],
            };
            let error = AppError::InvalidConfig("invalid config".to_owned());
            monitor_tunnels(paths, snapshot, Err(error), worker, 100)
        };

        assert!(run(&paths, &mut worker).is_err());
        paths.preferences.auto_recover_tunnel_runtime_ids.clear();
        assert!(run(&paths, &mut worker).unwrap().is_none());
    }

    #[test]
    fn idle_monitor_detects_preferences_config_and_state_file_changes() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        let preferences = root.join("preferences.toml");
        let mut paths = runtime_paths_for_state_paths(
            Some(root.join("fwd-deck.toml")),
            root.join("global-state.toml"),
            Some(root.join("workspace-state.toml")),
        );
        paths.config_paths.global = Some(root.join("global.toml"));

        for path in [
            &preferences,
            paths.config_paths.global.as_ref().unwrap(),
            &paths.config_paths.local,
            &paths.config_paths.local_override,
            &paths.global_state_path,
            paths.workspace_state_path.as_ref().unwrap(),
        ] {
            let capture =
                || MonitorSnapshot::capture(dashboard_config_file_snapshot(&preferences), &paths);
            let missing = capture();
            assert!(missing.unchanged());

            fs::write(path, "tunnels = []").unwrap();
            assert!(!missing.unchanged());
            let present = capture();
            assert!(present.unchanged());

            fs::write(path, "tunnels = [ ]").unwrap();
            assert!(!present.unchanged());
            let updated = capture();

            fs::remove_file(path).unwrap();
            assert!(!updated.unchanged());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn monitor_rechecks_listener_even_when_state_file_does_not_change() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (_, _, mut statuses) = auto_recover_snapshot_for_test(ProcessState::Running);
        statuses[0].status.state.pid = std::process::id();
        statuses[0].status.state.local_port = listener.local_addr().unwrap().port();
        let snapshot = MonitorSnapshot {
            files: vec![],
            listeners: vec![],
        }
        .with_statuses(&statuses)
        .unwrap();

        assert!(snapshot.unchanged());
        drop(listener);
        assert!(!snapshot.unchanged());
    }

    #[test]
    fn monitor_does_not_cache_stale_tunnels_or_unreadable_files() {
        let (_, _, statuses) = auto_recover_snapshot_for_test(ProcessState::Stale);
        let snapshot = MonitorSnapshot {
            files: vec![DashboardConfigFileSnapshot {
                path: PathBuf::from("unreadable"),
                state: DashboardConfigFileState::Unknown,
            }],
            listeners: vec![],
        };

        assert!(!snapshot.unchanged());
        assert!(snapshot.with_statuses(&statuses).is_none());
    }

    #[test]
    fn auto_recovery_isolates_state_files_and_preserves_individual_results() {
        let dir = TempDir::new().unwrap();
        let mut active = auto_recover_target_for_test("active");
        let mut busy = auto_recover_target_for_test("busy");
        let mut invalid = auto_recover_target_for_test("invalid");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        active.tunnel.tunnel.local_port = port;
        busy.tunnel.tunnel.local_port = port;
        active.state_path = dir.path().join("local.toml");
        busy.state_path = active.state_path.clone();
        invalid.state_path = dir.path().join("global.toml");
        invalid.runtime_scope = RuntimeScope::Global;
        let running = TunnelState::from_resolved_tunnel(&active.tunnel, std::process::id(), 1);
        write_state_file(&active.state_path, &state_file(vec![running])).unwrap();
        fs::write(&invalid.state_path, "[").unwrap();
        let mut worker = AutoRecoverWorkerState::default();

        let report = start_auto_recover_targets(
            &[active.clone(), busy.clone(), invalid.clone()],
            &mut worker,
            100,
        );

        assert_eq!(report.failed.len(), 2);
        assert_eq!(report.failed[0].runtime_id, busy.runtime_id);
        assert_eq!(report.failed[1].runtime_id, invalid.runtime_id);
        assert!(
            worker
                .pending_confirmations
                .contains_key(&active.runtime_id)
        );
        assert!(worker.backoffs.contains_key(&busy.runtime_id));
        assert!(worker.backoffs.contains_key(&invalid.runtime_id));
    }

    /// 設定ファイルの作成と更新がキャッシュキーへ反映されることを検証する
    #[test]
    fn dashboard_config_cache_key_tracks_config_file_changes() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let config_path = temp_dir.path().join("fwd-deck.toml");
        let config_paths = ConfigPaths::new(None, config_path.clone());

        let missing_key =
            dashboard_config_cache_key(&config_paths).expect("create missing cache key");

        fs::write(&config_path, "[[tunnels]]\nname = \"db\"\n").expect("write config");
        let created_key =
            dashboard_config_cache_key(&config_paths).expect("create present cache key");

        fs::write(
            &config_path,
            "[[tunnels]]\nname = \"db\"\ndescription = \"changed\"\n",
        )
        .expect("update config");
        let updated_key =
            dashboard_config_cache_key(&config_paths).expect("create updated cache key");

        fs::write(
            &config_paths.local_override,
            "[[tunnels]]\nname = \"db\"\nenabled = false\n",
        )
        .expect("write local override");
        let override_key =
            dashboard_config_cache_key(&config_paths).expect("create override cache key");

        assert_ne!(missing_key, created_key);
        assert_ne!(created_key, updated_key);
        assert_ne!(updated_key, override_key);
    }

    /// ダッシュボード設定キャッシュが一致キーだけを返すことを検証する
    #[test]
    fn dashboard_config_cache_state_returns_matching_value_only() {
        let cache_state = DashboardConfigCacheState::default();
        let key = DashboardConfigCacheKey {
            config_paths: ConfigPaths::new(None, PathBuf::from("fwd-deck.toml")),
            files: Vec::new(),
        };
        let other_key = DashboardConfigCacheKey {
            config_paths: ConfigPaths::new(None, PathBuf::from("other.toml")),
            files: Vec::new(),
        };
        let value = ConfigWithValidation {
            config: Arc::new(EffectiveConfig::new(Vec::new(), Vec::new())),
            validation: Arc::new(ValidationReport::valid()),
        };

        cache_state.set(key.clone(), value.clone());

        let cached = cache_state.get(&key).expect("matching value exists");
        assert!(Arc::ptr_eq(&cached.config, &value.config));
        assert!(Arc::ptr_eq(&cached.validation, &value.validation));
        assert!(cache_state.get(&other_key).is_none());

        cache_state.clear();

        assert!(cache_state.get(&key).is_none());
    }

    /// 初回起動時に example global 設定と preferences が作成されることを検証する
    #[test]
    fn initial_global_config_bootstrap_writes_example_and_preferences_when_missing() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let preferences_path = temp_dir.path().join("app").join("preferences.toml");
        let global_config_path = temp_dir.path().join("global").join("config.toml");
        let preferences = AppPreferences::default();

        bootstrap_initial_global_config(&preferences_path, &preferences, Some(&global_config_path))
            .expect("bootstrap initial global config");
        let global_content =
            fs::read_to_string(&global_config_path).expect("read generated global config");
        let persisted_preferences =
            read_preferences_file(&preferences_path).expect("read generated preferences");

        assert_eq!(global_content, EXAMPLE_GLOBAL_CONFIG_CONTENT);
        assert_eq!(persisted_preferences, preferences);
    }

    /// preferences 作成済みの場合に example global 設定が作成されないことを検証する
    #[test]
    fn initial_global_config_bootstrap_skips_when_preferences_exists() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let preferences_path = temp_dir.path().join("app").join("preferences.toml");
        let global_config_path = temp_dir.path().join("global").join("config.toml");
        let preferences = AppPreferences::default();
        write_preferences_file(&preferences_path, &preferences).expect("write preferences");

        bootstrap_initial_global_config(&preferences_path, &preferences, Some(&global_config_path))
            .expect("skip initial global config bootstrap");

        assert!(!global_config_path.exists());
    }

    /// 既存 global 設定が上書きされないことを検証する
    #[test]
    fn initial_global_config_bootstrap_keeps_existing_global_config() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let preferences_path = temp_dir.path().join("app").join("preferences.toml");
        let global_config_path = temp_dir.path().join("global").join("config.toml");
        let existing_content = "[timeouts]\nconnect_timeout_seconds = 99\n";
        fs::create_dir_all(global_config_path.parent().expect("global config parent"))
            .expect("create global config directory");
        fs::write(&global_config_path, existing_content).expect("write existing global config");

        bootstrap_initial_global_config(
            &preferences_path,
            &AppPreferences::default(),
            Some(&global_config_path),
        )
        .expect("keep existing global config");
        let global_content =
            fs::read_to_string(&global_config_path).expect("read existing global config");
        let persisted_preferences =
            read_preferences_file(&preferences_path).expect("read generated preferences");

        assert_eq!(global_content, existing_content);
        assert_eq!(persisted_preferences, AppPreferences::default());
    }

    /// global 設定無効時に example global 設定が作成されないことを検証する
    #[test]
    fn initial_global_config_bootstrap_skips_when_global_is_disabled() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let preferences_path = temp_dir.path().join("app").join("preferences.toml");
        let global_config_path = temp_dir.path().join("global").join("config.toml");
        let preferences = AppPreferences {
            use_global: false,
            ..AppPreferences::default()
        };

        bootstrap_initial_global_config(&preferences_path, &preferences, None)
            .expect("skip disabled global config bootstrap");
        let persisted_preferences =
            read_preferences_file(&preferences_path).expect("read generated preferences");

        assert!(!global_config_path.exists());
        assert_eq!(persisted_preferences, preferences);
    }

    /// CLI 引数がある場合に CLI mode として扱うことを検証する
    #[test]
    fn cli_mode_detects_explicit_cli_arguments() {
        let current_exe = Path::new("/Applications/Fwd Deck.app/Contents/MacOS/fwd-deck");
        let args = vec![std::ffi::OsString::from("--help")];

        let should_run_cli =
            should_run_cli_mode(Some(current_exe), Some(current_exe), &args, false);

        assert!(should_run_cli);
    }

    /// Finder の process serial 引数だけでは GUI mode として扱うことを検証する
    #[test]
    fn cli_mode_ignores_finder_process_serial_argument() {
        let current_exe = Path::new("/Applications/Fwd Deck.app/Contents/MacOS/fwd-deck");
        let args = vec![std::ffi::OsString::from("-psn_0_12345")];

        let should_run_cli =
            should_run_cli_mode(Some(current_exe), Some(current_exe), &args, false);

        assert!(!should_run_cli);
    }

    /// app bundle 外の symlink から Terminal 実行された場合に CLI mode として扱うことを検証する
    #[test]
    fn cli_mode_detects_terminal_symlink_launch() {
        let argv0 = Path::new(CLI_INSTALL_LINK_PATH);
        let current_exe = Path::new("/Applications/Fwd Deck.app/Contents/MacOS/fwd-deck");
        let args = Vec::new();

        let should_run_cli = should_run_cli_mode(Some(argv0), Some(current_exe), &args, true);

        assert!(should_run_cli);
    }

    /// Workspace open 用の内部引数は GUI mode として扱うことを検証する
    #[test]
    fn cli_mode_keeps_workspace_open_argument_as_gui() {
        let current_exe = Path::new("/Applications/Fwd Deck.app/Contents/MacOS/fwd-deck");
        let args = vec![
            OsString::from(FWD_DECK_APP_OPEN_WORKSPACE_ARG),
            OsString::from("/tmp/project-a"),
        ];

        let should_run_cli =
            should_run_cli_mode(Some(current_exe), Some(current_exe), &args, false);

        assert!(!should_run_cli);
    }

    /// 開発実行時の引数なし起動を GUI mode として扱うことを検証する
    #[test]
    fn cli_mode_keeps_dev_binary_launch_as_gui() {
        let argv0 = Path::new("target/debug/fwd-deck");
        let current_exe = Path::new("/tmp/fwd-deck/target/debug/fwd-deck");
        let args = Vec::new();

        let should_run_cli = should_run_cli_mode(Some(argv0), Some(current_exe), &args, true);

        assert!(!should_run_cli);
    }

    /// Workspace open 用の内部引数からパスを抽出することを検証する
    #[test]
    fn workspace_open_path_from_args_extracts_path() {
        let path = workspace_open_path_from_args(vec![
            OsString::from(FWD_DECK_APP_OPEN_WORKSPACE_ARG),
            OsString::from("/tmp/project-a"),
        ])
        .expect("parse workspace open args");

        assert_eq!(path, Some(PathBuf::from("/tmp/project-a")));
    }

    /// Workspace open 用の内部引数が不完全な場合に拒否することを検証する
    #[test]
    fn workspace_open_path_from_args_rejects_missing_path() {
        let result =
            workspace_open_path_from_args(vec![OsString::from(FWD_DECK_APP_OPEN_WORKSPACE_ARG)]);

        assert!(result.is_err());
    }

    /// CLI integration が管理済み symlink を installed として扱うことを検証する
    #[cfg(unix)]
    #[test]
    fn cli_integration_reports_installed_for_managed_symlink() {
        let fixture = CliIntegrationFixture::new();
        fixture.create_install_symlink_to_target();

        let view = cli_integration_view(&fixture.paths());

        assert_eq!(view.status, CliIntegrationStatus::Installed);
        assert_eq!(view.message, CLI_INTEGRATION_INSTALLED_MESSAGE);
        assert!(view.can_remove);
        assert!(!view.can_install);
    }

    /// CLI integration が Homebrew 形式の外部 symlink を installed として扱うことを検証する
    #[cfg(unix)]
    #[test]
    fn cli_integration_reports_installed_for_external_homebrew_symlink() {
        let fixture = CliIntegrationFixture::new();
        let external_cli_path = fixture.create_external_homebrew_symlink();

        let view =
            cli_integration_view(&fixture.paths_with_external_cli(Some(external_cli_path.clone())));

        assert_eq!(view.status, CliIntegrationStatus::Installed);
        assert_eq!(
            view.install_path,
            format_path_for_display(&external_cli_path)
        );
        assert!(!view.can_install);
        assert!(!view.can_remove);
        assert!(view.manual_install_command.is_none());
        assert!(view.manual_remove_command.is_none());
        assert_eq!(view.message, CLI_INTEGRATION_INSTALLED_MESSAGE);
    }

    /// CLI integration が既存ファイルを conflict として扱うことを検証する
    #[cfg(unix)]
    #[test]
    fn cli_integration_reports_conflict_for_existing_file() {
        let fixture = CliIntegrationFixture::new();
        fs::write(&fixture.install_path, "existing").expect("write existing file");

        let view = cli_integration_view(&fixture.paths());

        assert_eq!(view.status, CliIntegrationStatus::Conflict);
        assert!(!view.can_install);
        assert!(!view.can_remove);
    }

    /// 外部 CLI 検出が候補順を優先することを検証する
    #[cfg(unix)]
    #[test]
    fn cli_integration_external_cli_detection_prefers_candidate_order() {
        let fixture = CliIntegrationFixture::new();
        let first_cli_path = fixture.create_executable_file("first-bin/fwd-deck");
        let second_cli_path = fixture.create_executable_file("second-bin/fwd-deck");

        let detected = find_external_cli_path(vec![first_cli_path.clone(), second_cli_path]);

        assert_eq!(detected, Some(first_cli_path));
    }

    /// CLI integration install が symlink を作成することを検証する
    #[cfg(unix)]
    #[test]
    fn cli_integration_install_creates_symlink() {
        let fixture = CliIntegrationFixture::new();

        let view = install_cli_integration_for_paths(&fixture.paths());

        assert_eq!(view.status, CliIntegrationStatus::Installed);
        assert!(symlink_points_to_target(
            &fixture.install_path,
            &fs::read_link(&fixture.install_path).expect("read symlink"),
            &fixture.target_path
        ));
    }

    /// CLI integration remove が管理済み symlink だけを削除することを検証する
    #[cfg(unix)]
    #[test]
    fn cli_integration_remove_deletes_managed_symlink() {
        let fixture = CliIntegrationFixture::new();
        fixture.create_install_symlink_to_target();

        let view = remove_cli_integration_for_paths(&fixture.paths());

        assert_eq!(view.status, CliIntegrationStatus::Missing);
        assert!(fs::symlink_metadata(&fixture.install_path).is_err());
    }

    /// CLI integration remove が外部 CLI を削除しないことを検証する
    #[cfg(unix)]
    #[test]
    fn cli_integration_remove_keeps_external_cli() {
        let fixture = CliIntegrationFixture::new();
        let external_cli_path = fixture.create_external_homebrew_symlink();

        let view = remove_cli_integration_for_paths(
            &fixture.paths_with_external_cli(Some(external_cli_path.clone())),
        );

        assert_eq!(view.status, CliIntegrationStatus::Installed);
        assert!(!view.can_remove);
        assert!(fs::symlink_metadata(&external_cli_path).is_ok());
        assert!(fs::symlink_metadata(&fixture.install_path).is_err());
    }

    /// version 1 の preferences が現在の肯定形既定値で補完されることを検証する
    #[test]
    fn version_one_preferences_are_normalized_to_current_defaults() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");
        fs::write(
            &path,
            r#"
version = 1
workspace_history = []
use_global = true
"#,
        )
        .expect("write legacy preferences");
        let mut preferences = read_preferences_file(&path).expect("read legacy preferences");

        normalize_loaded_preferences(&mut preferences);

        assert_eq!(preferences.version, APP_PREFERENCES_VERSION);
        assert!(preferences.show_dock_icon_when_window_hidden);
        assert!(preferences.confirm_running_tunnels_on_quit);
        assert_eq!(
            preferences.running_tunnels_on_quit_default_action,
            RunningTunnelsOnQuitDefaultAction::Stop
        );
        assert!(preferences.show_tracked_runtime_bar);
        assert!(preferences.favorite_tunnel_runtime_ids.is_empty());
        assert!(preferences.auto_recover_tunnel_runtime_ids.is_empty());
    }

    /// 旧否定形キーが肯定形設定へ反転して読み込まれることを検証する
    #[test]
    fn legacy_negative_application_preferences_are_inverted() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");
        fs::write(
            &path,
            r#"
version = 6
workspace_history = []
use_global = true
hide_dock_icon_when_window_hidden = true
auto_stop_tunnels_on_quit = true
hide_tracked_runtime_bar = true
"#,
        )
        .expect("write legacy preferences");

        let preferences = read_preferences_file(&path).expect("read legacy preferences");

        assert!(!preferences.show_dock_icon_when_window_hidden);
        assert!(!preferences.confirm_running_tunnels_on_quit);
        assert_eq!(
            preferences.running_tunnels_on_quit_default_action,
            RunningTunnelsOnQuitDefaultAction::Stop
        );
        assert!(!preferences.show_tracked_runtime_bar);
    }

    /// 新旧キーが混在する場合は肯定形キーを優先することを検証する
    #[test]
    fn positive_application_preferences_take_precedence_over_legacy_keys() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");
        fs::write(
            &path,
            r#"
version = 7
workspace_history = []
use_global = true
show_dock_icon_when_window_hidden = true
hide_dock_icon_when_window_hidden = true
confirm_running_tunnels_on_quit = true
auto_stop_tunnels_on_quit = true
running_tunnels_on_quit_default_action = "keep"
show_tracked_runtime_bar = true
hide_tracked_runtime_bar = true
"#,
        )
        .expect("write mixed preferences");

        let preferences = read_preferences_file(&path).expect("read mixed preferences");

        assert!(preferences.show_dock_icon_when_window_hidden);
        assert!(preferences.confirm_running_tunnels_on_quit);
        assert_eq!(
            preferences.running_tunnels_on_quit_default_action,
            RunningTunnelsOnQuitDefaultAction::Keep
        );
        assert!(preferences.show_tracked_runtime_bar);
    }

    /// Application設定が肯定形キーだけで preferences に保存されることを検証する
    #[test]
    fn application_preferences_are_persisted_with_positive_keys() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");
        let preferences = AppPreferences {
            show_dock_icon_when_window_hidden: false,
            confirm_running_tunnels_on_quit: false,
            running_tunnels_on_quit_default_action: RunningTunnelsOnQuitDefaultAction::Keep,
            show_tracked_runtime_bar: false,
            ..AppPreferences::default()
        };

        write_preferences_file(&path, &preferences).expect("write preferences");
        let persisted = read_preferences_file(&path).expect("read preferences");
        let content = fs::read_to_string(&path).expect("read persisted preferences content");

        assert!(!persisted.show_dock_icon_when_window_hidden);
        assert!(!persisted.confirm_running_tunnels_on_quit);
        assert_eq!(
            persisted.running_tunnels_on_quit_default_action,
            RunningTunnelsOnQuitDefaultAction::Keep
        );
        assert!(!persisted.show_tracked_runtime_bar);
        assert!(content.contains("show_dock_icon_when_window_hidden = false"));
        assert!(content.contains("confirm_running_tunnels_on_quit = false"));
        assert!(content.contains("running_tunnels_on_quit_default_action = \"keep\""));
        assert!(content.contains("show_tracked_runtime_bar = false"));
        assert!(!content.contains("hide_dock_icon_when_window_hidden"));
        assert!(!content.contains("auto_stop_tunnels_on_quit"));
        assert!(!content.contains("hide_tracked_runtime_bar"));
    }

    /// お気に入り runtime ID が preferences に保存されることを検証する
    #[test]
    fn favorite_tunnel_runtime_ids_preference_is_persisted() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");
        let preferences = AppPreferences {
            favorite_tunnel_runtime_ids: vec!["local:/workspace/fwd-deck.toml:db".to_owned()],
            ..AppPreferences::default()
        };

        write_preferences_file(&path, &preferences).expect("write preferences");
        let persisted = read_preferences_file(&path).expect("read preferences");

        assert_eq!(
            persisted.favorite_tunnel_runtime_ids,
            vec!["local:/workspace/fwd-deck.toml:db".to_owned()]
        );
    }

    /// 自動復旧 runtime ID が preferences に保存されることを検証する
    #[test]
    fn auto_recover_tunnel_runtime_ids_preference_is_persisted() {
        let temp_dir = TempDir::new().expect("create a temporary directory");
        let path = temp_dir.path().join("preferences.toml");
        let preferences = AppPreferences {
            auto_recover_tunnel_runtime_ids: vec!["local:/workspace/fwd-deck.toml:db".to_owned()],
            ..AppPreferences::default()
        };

        write_preferences_file(&path, &preferences).expect("write preferences");
        let persisted = read_preferences_file(&path).expect("read preferences");

        assert_eq!(
            persisted.auto_recover_tunnel_runtime_ids,
            vec!["local:/workspace/fwd-deck.toml:db".to_owned()]
        );
    }

    /// 保存済み runtime ID の空値と重複が正規化されることを検証する
    #[test]
    fn stored_tunnel_runtime_ids_are_normalized_without_duplicates() {
        let mut preferences = AppPreferences {
            favorite_tunnel_runtime_ids: vec![
                "local:/workspace/fwd-deck.toml:db".to_owned(),
                "".to_owned(),
                "local:/workspace/fwd-deck.toml:db".to_owned(),
                "global:/home/user/config.toml:cache".to_owned(),
            ],
            auto_recover_tunnel_runtime_ids: vec![
                "local:/workspace/fwd-deck.toml:db".to_owned(),
                "local:/workspace/fwd-deck.toml:db".to_owned(),
                "".to_owned(),
            ],
            ..AppPreferences::default()
        };

        normalize_loaded_preferences(&mut preferences);

        assert_eq!(
            preferences.favorite_tunnel_runtime_ids,
            vec![
                "local:/workspace/fwd-deck.toml:db".to_owned(),
                "global:/home/user/config.toml:cache".to_owned()
            ]
        );
        assert_eq!(
            preferences.auto_recover_tunnel_runtime_ids,
            vec!["local:/workspace/fwd-deck.toml:db".to_owned()]
        );
    }

    /// ワークスペース選択入力から Dock 表示設定が反映されることを検証する
    #[test]
    fn workspace_selection_updates_dock_visibility_preference() {
        let mut preferences = AppPreferences::default();

        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: None,
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: Some(true),
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("apply dock visibility preference");

        assert!(preferences.show_dock_icon_when_window_hidden);
    }

    /// ワークスペース選択入力から終了時確認設定が反映されることを検証する
    #[test]
    fn workspace_selection_updates_confirm_running_tunnels_on_quit_preference() {
        let mut preferences = AppPreferences::default();

        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: None,
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: Some(true),
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("apply quit confirmation preference");

        assert!(preferences.confirm_running_tunnels_on_quit);
    }

    /// ワークスペース選択入力から終了時既定動作設定が反映されることを検証する
    #[test]
    fn workspace_selection_updates_running_tunnels_on_quit_default_action() {
        let mut preferences = AppPreferences::default();

        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: None,
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: Some(
                    RunningTunnelsOnQuitDefaultAction::Keep,
                ),
                show_tracked_runtime_bar: None,
            },
        )
        .expect("apply quit default action preference");

        assert_eq!(
            preferences.running_tunnels_on_quit_default_action,
            RunningTunnelsOnQuitDefaultAction::Keep
        );
    }

    /// ワークスペース選択入力から Tracked runtimeバー表示設定が反映されることを検証する
    #[test]
    fn workspace_selection_updates_tracked_runtime_bar_preference() {
        let mut preferences = AppPreferences::default();

        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: None,
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: Some(true),
            },
        )
        .expect("apply tracked runtime bar preference");

        assert!(preferences.show_tracked_runtime_bar);
    }

    /// ワークスペース選択時に履歴が先頭へ移動し重複しないことを検証する
    #[test]
    fn workspace_selection_updates_history_without_duplicates() {
        let first = TempDir::new().expect("create first workspace");
        let second = TempDir::new().expect("create second workspace");
        let mut preferences = AppPreferences::default();

        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: Some(first.path().display().to_string()),
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("select first workspace");
        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: Some(second.path().display().to_string()),
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("select second workspace");
        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: Some(first.path().display().to_string()),
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("select first workspace again");

        assert_eq!(
            preferences.active_workspace_path.as_deref(),
            Some(
                fs::canonicalize(first.path())
                    .expect("canonical first")
                    .as_path()
            )
        );
        assert_eq!(preferences.workspace_history.len(), 2);
        assert_eq!(
            preferences.workspace_history[0],
            fs::canonicalize(first.path()).expect("canonical first")
        );
    }

    /// ワークスペース履歴が上限件数に制限されることを検証する
    #[test]
    fn workspace_history_is_limited_to_ten_entries() {
        let workspaces = (0..12)
            .map(|_| TempDir::new().expect("create workspace"))
            .collect::<Vec<_>>();
        let mut preferences = AppPreferences::default();

        for workspace in &workspaces {
            apply_workspace_selection(
                &mut preferences,
                WorkspaceSelection {
                    workspace_path: Some(workspace.path().display().to_string()),
                    global_config_path: None,
                    use_global: None,
                    show_dock_icon_when_window_hidden: None,
                    confirm_running_tunnels_on_quit: None,
                    running_tunnels_on_quit_default_action: None,
                    show_tracked_runtime_bar: None,
                },
            )
            .expect("select workspace");
        }

        assert_eq!(preferences.workspace_history.len(), WORKSPACE_HISTORY_LIMIT);
    }

    /// active workspace と同じ履歴行を削除しても active 設定が残ることを検証する
    #[test]
    fn workspace_history_removal_keeps_active_workspace() {
        let active = TempDir::new().expect("create active workspace");
        let other = TempDir::new().expect("create other workspace");
        let active_path = fs::canonicalize(active.path()).expect("canonical active workspace");
        let other_path = fs::canonicalize(other.path()).expect("canonical other workspace");
        let mut preferences = AppPreferences {
            active_workspace_path: Some(active_path.clone()),
            workspace_history: vec![active_path.clone(), other_path.clone()],
            ..AppPreferences::default()
        };
        let workspace_path = active.path().display().to_string();

        remove_workspace_history_entry_from_preferences(&mut preferences, &workspace_path)
            .expect("remove active workspace from history");

        assert_eq!(
            preferences.active_workspace_path.as_deref(),
            Some(active_path.as_path())
        );
        assert_eq!(preferences.workspace_history, vec![other_path]);
    }

    /// 未変更の active workspace 適用で削除済み履歴が復元されないことを検証する
    #[test]
    fn unchanged_workspace_selection_does_not_restore_removed_history_entry() {
        let workspace = TempDir::new().expect("create workspace");
        let workspace_path = workspace.path().display().to_string();
        let canonical_path = fs::canonicalize(workspace.path()).expect("canonical workspace");
        let mut preferences = AppPreferences::default();

        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: Some(workspace_path.clone()),
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("select workspace");
        remove_workspace_history_entry_from_preferences(&mut preferences, &workspace_path)
            .expect("remove workspace from history");
        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: Some(workspace_path),
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("apply unchanged workspace");

        assert_eq!(
            preferences.active_workspace_path.as_deref(),
            Some(canonical_path.as_path())
        );
        assert!(preferences.workspace_history.is_empty());
    }

    /// 別 workspace の選択で履歴が従来どおり更新されることを検証する
    #[test]
    fn changed_workspace_selection_remembers_workspace_after_history_removal() {
        let first = TempDir::new().expect("create first workspace");
        let second = TempDir::new().expect("create second workspace");
        let first_path = first.path().display().to_string();
        let second_path = second.path().display().to_string();
        let canonical_second = fs::canonicalize(second.path()).expect("canonical second workspace");
        let mut preferences = AppPreferences::default();

        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: Some(first_path.clone()),
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("select first workspace");
        remove_workspace_history_entry_from_preferences(&mut preferences, &first_path)
            .expect("remove first workspace from history");
        apply_workspace_selection(
            &mut preferences,
            WorkspaceSelection {
                workspace_path: Some(second_path),
                global_config_path: None,
                use_global: None,
                show_dock_icon_when_window_hidden: None,
                confirm_running_tunnels_on_quit: None,
                running_tunnels_on_quit_default_action: None,
                show_tracked_runtime_bar: None,
            },
        )
        .expect("select second workspace");

        assert_eq!(preferences.workspace_history, vec![canonical_second]);
    }

    /// local 設定未作成のワークスペースでも local パスが解決されることを検証する
    #[test]
    fn workspace_local_config_path_does_not_require_existing_file() {
        let workspace = TempDir::new().expect("create workspace");

        let local_config_path = default_local_config_path(workspace.path());

        assert_eq!(local_config_path, workspace.path().join("fwd-deck.toml"));
        assert!(!local_config_path.exists());
    }

    /// お気に入り設定コマンドが保存内容と解決済みパスを更新することを検証する
    #[test]
    fn set_tunnel_favorite_persists_preference_and_returns_paths() {
        let app_config_dir = TempDir::new().expect("create app config directory");
        let workspace = TempDir::new().expect("create workspace");
        let local_config_path = default_local_config_path(workspace.path());
        add_tunnel_to_config_file(
            &local_config_path,
            ConfigSourceKind::Local,
            tunnel_config("db", 15432),
        )
        .expect("write local tunnel");
        let runtime_id = tunnel_runtime_id(ConfigSourceKind::Local, &local_config_path, "db");
        let mut selection =
            workspace_selection_for_path(workspace.path()).expect("select workspace");
        selection.use_global = Some(false);

        let paths = set_tunnel_favorite_for_app_config_dir(
            app_config_dir.path(),
            Some(selection),
            &runtime_id,
            true,
        )
        .expect("set favorite");
        let preferences =
            read_preferences_file(&app_config_dir.path().join(APP_PREFERENCES_FILE_NAME))
                .expect("read preferences");

        assert_eq!(preferences.favorite_tunnel_runtime_ids, vec![runtime_id]);
        let workspace_path = fs::canonicalize(workspace.path()).expect("canonical workspace");
        let expected_local_config_path = default_local_config_path(&workspace_path);
        assert_eq!(paths.workspace_path, display_path(&workspace_path));
        assert_eq!(
            paths.local_config_path,
            display_path(&expected_local_config_path)
        );
    }

    /// override で無効化したトンネルもお気に入り設定を変更できることを検証する
    #[test]
    fn set_tunnel_favorite_accepts_tunnel_disabled_by_override() {
        let app_config_dir = TempDir::new().expect("create app config directory");
        let workspace = TempDir::new().expect("create workspace");
        let local_config_path = default_local_config_path(workspace.path());
        let config_paths = ConfigPaths::new(None, local_config_path.clone());
        add_tunnel_to_config_file(
            &local_config_path,
            ConfigSourceKind::Local,
            tunnel_config("db", 15432),
        )
        .expect("write local tunnel");
        let mut tunnel_override = TunnelConfigOverride::new("db".to_owned());
        tunnel_override.enabled = Some(false);
        upsert_tunnel_override_in_config_file(&config_paths.local_override, tunnel_override)
            .expect("disable local tunnel");
        let runtime_id = tunnel_runtime_id(ConfigSourceKind::Local, &local_config_path, "db");
        let mut selection =
            workspace_selection_for_path(workspace.path()).expect("select workspace");
        selection.use_global = Some(false);

        set_tunnel_favorite_for_app_config_dir(
            app_config_dir.path(),
            Some(selection),
            &runtime_id,
            true,
        )
        .expect("set favorite");
        let preferences =
            read_preferences_file(&app_config_dir.path().join(APP_PREFERENCES_FILE_NAME))
                .expect("read preferences");

        assert_eq!(preferences.favorite_tunnel_runtime_ids, vec![runtime_id]);
    }

    /// 自動復旧設定コマンドが保存内容と解決済みパスを更新することを検証する
    #[test]
    fn set_tunnel_auto_recover_persists_preference_and_returns_paths() {
        let app_config_dir = TempDir::new().expect("create app config directory");
        let workspace = TempDir::new().expect("create workspace");
        let local_config_path = default_local_config_path(workspace.path());
        add_tunnel_to_config_file(
            &local_config_path,
            ConfigSourceKind::Local,
            tunnel_config("db", 15432),
        )
        .expect("write local tunnel");
        let runtime_id = tunnel_runtime_id(ConfigSourceKind::Local, &local_config_path, "db");
        let mut selection =
            workspace_selection_for_path(workspace.path()).expect("select workspace");
        selection.use_global = Some(false);

        let paths = set_tunnel_auto_recover_for_app_config_dir(
            app_config_dir.path(),
            Some(selection),
            &runtime_id,
            true,
        )
        .expect("set auto recover");
        let preferences =
            read_preferences_file(&app_config_dir.path().join(APP_PREFERENCES_FILE_NAME))
                .expect("read preferences");

        assert_eq!(
            preferences.auto_recover_tunnel_runtime_ids,
            vec![runtime_id]
        );
        let workspace_path = fs::canonicalize(workspace.path()).expect("canonical workspace");
        let expected_local_config_path = default_local_config_path(&workspace_path);
        assert_eq!(paths.workspace_path, display_path(&workspace_path));
        assert_eq!(
            paths.local_config_path,
            display_path(&expected_local_config_path)
        );
    }

    /// 未定義 runtime ID の自動復旧設定が拒否されることを検証する
    #[test]
    fn set_tunnel_auto_recover_rejects_unknown_runtime_id() {
        let app_config_dir = TempDir::new().expect("create app config directory");
        let workspace = TempDir::new().expect("create workspace");
        let local_config_path = default_local_config_path(workspace.path());
        add_tunnel_to_config_file(
            &local_config_path,
            ConfigSourceKind::Local,
            tunnel_config("db", 15432),
        )
        .expect("write local tunnel");
        let mut selection =
            workspace_selection_for_path(workspace.path()).expect("select workspace");
        selection.use_global = Some(false);

        let result = set_tunnel_auto_recover_for_app_config_dir(
            app_config_dir.path(),
            Some(selection),
            "local:/workspace/fwd-deck.toml:missing",
            true,
        );

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("未定義"))
        );
    }

    /// override で無効化したトンネルの自動復旧有効化が拒否されることを検証する
    #[test]
    fn set_tunnel_auto_recover_rejects_tunnel_disabled_by_override() {
        let app_config_dir = TempDir::new().expect("create app config directory");
        let workspace = TempDir::new().expect("create workspace");
        let local_config_path = default_local_config_path(workspace.path());
        let config_paths = ConfigPaths::new(None, local_config_path.clone());
        add_tunnel_to_config_file(
            &local_config_path,
            ConfigSourceKind::Local,
            tunnel_config("db", 15432),
        )
        .expect("write local tunnel");
        let mut tunnel_override = TunnelConfigOverride::new("db".to_owned());
        tunnel_override.enabled = Some(false);
        upsert_tunnel_override_in_config_file(&config_paths.local_override, tunnel_override)
            .expect("disable local tunnel");
        let runtime_id = tunnel_runtime_id(ConfigSourceKind::Local, &local_config_path, "db");
        let mut selection =
            workspace_selection_for_path(workspace.path()).expect("select workspace");
        selection.use_global = Some(false);

        let result = set_tunnel_auto_recover_for_app_config_dir(
            app_config_dir.path(),
            Some(selection),
            &runtime_id,
            true,
        );

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("未定義"))
        );
    }

    /// お気に入り状態がトンネル一覧の名前順に影響しないことを検証する
    #[test]
    fn dashboard_tunnels_keep_name_sort_when_favorite_exists() {
        let favorite = resolved_tunnel_with_port("zzz-db", PathBuf::from("fwd-deck.toml"), 15432);
        let regular = resolved_tunnel_with_port("aaa-cache", PathBuf::from("fwd-deck.toml"), 16379);
        let favorite_runtime_id = runtime_id_for_resolved_tunnel(&favorite);
        let paths = runtime_paths_with_preferences(AppPreferences {
            favorite_tunnel_runtime_ids: vec![favorite_runtime_id],
            ..AppPreferences::default()
        });

        let dashboard = build_dashboard_state(
            paths,
            &EffectiveConfig::new(Vec::new(), vec![regular, favorite]),
            Vec::new(),
            &ValidationReport::valid(),
        );

        assert_eq!(dashboard.tunnels[0].id, "aaa-cache");
        assert!(!dashboard.tunnels[0].is_favorite);
        assert_eq!(dashboard.tunnels[1].id, "zzz-db");
        assert!(dashboard.tunnels[1].is_favorite);
        assert!(
            dashboard
                .tunnels
                .iter()
                .all(|tunnel| tunnel.shared.is_none())
        );
    }

    /// 自動復旧状態がトンネル一覧の名前順に影響しないことを検証する
    #[test]
    fn dashboard_tunnels_include_auto_recover_enabled_state() {
        let watched = resolved_tunnel_with_port("zzz-db", PathBuf::from("fwd-deck.toml"), 15432);
        let regular = resolved_tunnel_with_port("aaa-cache", PathBuf::from("fwd-deck.toml"), 16379);
        let watched_runtime_id = runtime_id_for_resolved_tunnel(&watched);
        let paths = runtime_paths_with_preferences(AppPreferences {
            auto_recover_tunnel_runtime_ids: vec![watched_runtime_id],
            ..AppPreferences::default()
        });

        let dashboard = build_dashboard_state(
            paths,
            &EffectiveConfig::new(Vec::new(), vec![regular, watched]),
            Vec::new(),
            &ValidationReport::valid(),
        );

        assert_eq!(dashboard.tunnels[0].id, "aaa-cache");
        assert!(!dashboard.tunnels[0].auto_recover_enabled);
        assert_eq!(dashboard.tunnels[1].id, "zzz-db");
        assert!(dashboard.tunnels[1].auto_recover_enabled);
    }

    /// local override で無効化したトンネルが Dashboard に差分情報付きで残ることを検証する
    #[test]
    fn dashboard_keeps_local_tunnel_disabled_by_override() {
        let workspace = TempDir::new().expect("create workspace");
        let local_config_path = workspace.path().join("fwd-deck.toml");
        let paths = ConfigPaths::new(None, local_config_path.clone());
        let mut shared = tunnel_config("db", 15432);
        shared.description = Some("Shared database".to_owned());
        add_tunnel_to_config_file(&local_config_path, ConfigSourceKind::Local, shared)
            .expect("write local tunnel");
        let mut tunnel_override = TunnelConfigOverride::new("db".to_owned());
        tunnel_override.enabled = Some(false);
        tunnel_override.description = Some("My database".to_owned());
        upsert_tunnel_override_in_config_file(&paths.local_override, tunnel_override)
            .expect("write local override");
        let config = load_effective_config(&paths).expect("load effective configuration");

        let dashboard = build_dashboard_state(
            runtime_paths_for_local_config(local_config_path),
            &config,
            Vec::new(),
            &ValidationReport::valid(),
        );

        assert_eq!(dashboard.tunnels.len(), 1);
        assert!(!dashboard.tunnels[0].enabled);
        assert!(dashboard.tunnels[0].is_overridden);
        assert_eq!(
            dashboard.tunnels[0].description.as_deref(),
            Some("My database")
        );
        assert_eq!(
            dashboard.tunnels[0]
                .shared
                .as_ref()
                .and_then(|shared| shared.description.as_deref()),
            Some("Shared database")
        );
        assert_eq!(
            dashboard.tunnels[0].override_path.as_deref(),
            Some(display_path(&paths.local_override).as_str())
        );
    }

    /// 編集フォームの共有値との差分だけが local override として生成されることを検証する
    #[test]
    fn tunnel_override_from_form_keeps_only_personal_differences() {
        let mut base = tunnel_config("db", 15432);
        base.description = Some("Shared database".to_owned());
        base.tags = vec!["shared".to_owned()];
        let mut edited = base.clone();
        edited.enabled = false;
        edited.description = Some("My database".to_owned());
        edited.tags.clear();
        let mut existing = TunnelConfigOverride::new("db".to_owned());
        existing.timeouts.connect_timeout_seconds = Some(5);

        let tunnel_override = tunnel_override_from_form(&base, &edited, Some(&existing));

        assert_eq!(tunnel_override.enabled, Some(false));
        assert_eq!(tunnel_override.description.as_deref(), Some("My database"));
        assert_eq!(tunnel_override.tags, Some(Vec::new()));
        assert_eq!(tunnel_override.local_port, None);
        assert_eq!(tunnel_override.remote_host, None);
        assert_eq!(tunnel_override.timeouts.connect_timeout_seconds, Some(5));
    }

    /// 編集時にお気に入り runtime ID が新しい ID へ引き継がれることを検証する
    #[test]
    fn favorite_runtime_id_is_replaced_for_updated_tunnel() {
        let mut preferences = AppPreferences {
            favorite_tunnel_runtime_ids: vec!["local:/workspace/fwd-deck.toml:db".to_owned()],
            ..AppPreferences::default()
        };

        let changed = replace_favorite_tunnel_runtime_id(
            &mut preferences,
            "local:/workspace/fwd-deck.toml:db",
            "local:/workspace/fwd-deck.toml:renamed-db".to_owned(),
        );

        assert!(changed);
        assert_eq!(
            preferences.favorite_tunnel_runtime_ids,
            vec!["local:/workspace/fwd-deck.toml:renamed-db".to_owned()]
        );
    }

    /// 編集時に自動復旧 runtime ID が新しい ID へ引き継がれることを検証する
    #[test]
    fn auto_recover_runtime_id_is_replaced_for_updated_tunnel() {
        let mut preferences = AppPreferences {
            auto_recover_tunnel_runtime_ids: vec!["local:/workspace/fwd-deck.toml:db".to_owned()],
            ..AppPreferences::default()
        };

        let changed = replace_auto_recover_tunnel_runtime_id(
            &mut preferences,
            "local:/workspace/fwd-deck.toml:db",
            "local:/workspace/fwd-deck.toml:renamed-db".to_owned(),
        );

        assert!(changed);
        assert_eq!(
            preferences.auto_recover_tunnel_runtime_ids,
            vec!["local:/workspace/fwd-deck.toml:renamed-db".to_owned()]
        );
    }

    /// 削除時にお気に入り runtime ID が削除されることを検証する
    #[test]
    fn favorite_runtime_id_is_removed_for_deleted_tunnel() {
        let mut preferences = AppPreferences {
            favorite_tunnel_runtime_ids: vec![
                "local:/workspace/fwd-deck.toml:db".to_owned(),
                "local:/workspace/fwd-deck.toml:cache".to_owned(),
            ],
            ..AppPreferences::default()
        };

        let changed = remove_favorite_tunnel_runtime_id(
            &mut preferences,
            "local:/workspace/fwd-deck.toml:db",
        );

        assert!(changed);
        assert_eq!(
            preferences.favorite_tunnel_runtime_ids,
            vec!["local:/workspace/fwd-deck.toml:cache".to_owned()]
        );
    }

    /// 削除時に自動復旧 runtime ID が削除されることを検証する
    #[test]
    fn auto_recover_runtime_id_is_removed_for_deleted_tunnel() {
        let mut preferences = AppPreferences {
            auto_recover_tunnel_runtime_ids: vec![
                "local:/workspace/fwd-deck.toml:db".to_owned(),
                "local:/workspace/fwd-deck.toml:cache".to_owned(),
            ],
            ..AppPreferences::default()
        };

        let changed = remove_auto_recover_tunnel_runtime_id(
            &mut preferences,
            "local:/workspace/fwd-deck.toml:db",
        );

        assert!(changed);
        assert_eq!(
            preferences.auto_recover_tunnel_runtime_ids,
            vec!["local:/workspace/fwd-deck.toml:cache".to_owned()]
        );
    }

    /// 起動済みトンネルがアプリ操作では成功扱いになることを検証する
    #[test]
    fn start_tunnel_result_for_app_reports_already_running_tunnel_as_success() {
        let temp_dir = TempDir::new().expect("create state directory");
        let state_path = temp_dir.path().join("state.toml");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let local_port = listener.local_addr().expect("read listener address").port();
        let tunnel =
            resolved_tunnel_with_port("db", temp_dir.path().join("fwd-deck.toml"), local_port);
        let pid = std::process::id();
        let mut state_file = TunnelStateFile::new();
        state_file.upsert(TunnelState::from_resolved_tunnel(
            &tunnel,
            pid,
            1_700_000_000,
        ));
        write_state_file(&state_path, &state_file).expect("write state file");

        let result = fwd_deck_core::start_tunnel(&tunnel, &state_path);
        let message = start_tunnel_result_for_app(result).expect("report already running tunnel");

        assert_eq!(
            message,
            Some(format!("db はすでに開始済みです (pid: {pid})"))
        );
    }

    /// 未追跡の停止対象がアプリ操作では成功扱いになることを検証する
    #[test]
    fn stop_tunnel_for_app_reports_untracked_tunnel_as_success() {
        let temp_dir = TempDir::new().expect("create state directory");
        let state_path = temp_dir.path().join("state.toml");

        let message =
            stop_tunnel_for_app("missing", &state_path).expect("report already stopped tunnel");

        assert_eq!(message, Some("missing はすでに停止済みです".to_owned()));
    }

    /// ワークスペース切り替えが旧 local state と CLI 互換 state の local 状態を停止することを検証する
    #[test]
    fn workspace_switch_stops_old_workspace_local_state() {
        let workspace = TempDir::new().expect("create workspace");
        let temp_dir = TempDir::new().expect("create state directory");
        let local_config_path = workspace.path().join("fwd-deck.toml");
        let global_state_path = temp_dir.path().join("global-state.toml");
        let workspace_state_path = temp_dir.path().join("workspace-state.toml");
        let mut child = TestChild::sleep();
        fs::write(&local_config_path, "").expect("write local config");
        write_state_file(
            &global_state_path,
            &state_file(vec![tunnel_state(
                "cli-db",
                ConfigSourceKind::Local,
                local_config_path.clone(),
                u32::MAX,
            )]),
        )
        .expect("write global state");
        write_state_file(
            &workspace_state_path,
            &state_file(vec![tunnel_state(
                "app-db",
                ConfigSourceKind::Local,
                local_config_path.clone(),
                child.pid(),
            )]),
        )
        .expect("write workspace state");
        let paths = runtime_paths_for_state_paths(
            Some(local_config_path),
            global_state_path.clone(),
            Some(workspace_state_path.clone()),
        );

        let stopped_count =
            stop_previous_workspace_tunnels(&paths).expect("stop old workspace tunnels");
        child.wait_for_exit();
        let global_state = read_state_file(&global_state_path).expect("read global state");
        let workspace_state = read_state_file(&workspace_state_path).expect("read workspace state");

        assert_eq!(stopped_count, 2);
        assert!(global_state.tunnels.is_empty());
        assert!(workspace_state.tunnels.is_empty());
    }

    /// ワークスペース切り替えが global 設定由来の状態を停止対象から除外することを検証する
    #[test]
    fn workspace_switch_keeps_global_source_state() {
        let workspace = TempDir::new().expect("create workspace");
        let temp_dir = TempDir::new().expect("create state directory");
        let local_config_path = workspace.path().join("fwd-deck.toml");
        let global_config_path = temp_dir.path().join("global-fwd-deck.toml");
        let global_state_path = temp_dir.path().join("global-state.toml");
        fs::write(&local_config_path, "").expect("write local config");
        write_state_file(
            &global_state_path,
            &state_file(vec![tunnel_state(
                "global-db",
                ConfigSourceKind::Global,
                global_config_path,
                u32::MAX,
            )]),
        )
        .expect("write global state");
        let paths = runtime_paths_for_state_paths(Some(local_config_path), global_state_path, None);

        let stopped_count =
            stop_previous_workspace_tunnels(&paths).expect("stop old workspace tunnels");
        let global_state = read_state_file(&paths.global_state_path).expect("read global state");

        assert_eq!(stopped_count, 0);
        assert_eq!(global_state.tunnels.len(), 1);
        assert_eq!(global_state.tunnels[0].name, "global-db");
    }

    /// 停止失敗時に新しいワークスペース設定が保存されないことを検証する
    #[test]
    fn workspace_switch_stop_failure_keeps_previous_preferences() {
        let app_config_dir = TempDir::new().expect("create app config directory");
        let previous_workspace = TempDir::new().expect("create previous workspace");
        let next_workspace = TempDir::new().expect("create next workspace");
        let preferences_path = app_config_dir.path().join("preferences.toml");
        let previous_workspace_path =
            fs::canonicalize(previous_workspace.path()).expect("canonical previous workspace");
        let preferences = AppPreferences {
            active_workspace_path: Some(previous_workspace_path.clone()),
            workspace_history: vec![previous_workspace_path],
            ..AppPreferences::default()
        };
        write_preferences_file(&preferences_path, &preferences).expect("write preferences");
        let selection =
            workspace_selection_for_path(next_workspace.path()).expect("build workspace selection");

        let result = apply_workspace_switch_with_stop(
            app_config_dir.path(),
            &preferences_path,
            selection,
            |_paths| {
                Err(AppError::WorkspaceSwitchStop {
                    id: "workspace:db".to_owned(),
                    message: "stop failed".to_owned(),
                })
            },
        );
        let persisted = read_preferences_file(&preferences_path).expect("read preferences");

        assert!(result.is_err());
        assert_eq!(persisted, preferences);
    }

    /// スキップされた操作対象が成功件数と失敗件数に含まれないことを検証する
    #[test]
    fn run_tunnel_operations_omits_skipped_targets() {
        let targets = vec![OperationTargetInput {
            id: "missing".to_owned(),
            runtime_id: None,
            runtime_scope: None,
        }];

        let report = run_tunnel_operations_with_progress(
            &targets,
            |_target| Ok::<Option<String>, AppError>(None),
            |_target| {},
        )
        .expect("run operation");

        assert!(report.succeeded.is_empty());
        assert!(report.failed.is_empty());
    }

    /// start / stop 操作が排他ロック内で実行されることを検証する
    #[test]
    fn operation_lock_runs_operation_while_locked() {
        let operation_lock = OperationLockState::default();
        let mut operation_ran = false;

        with_operation_lock(&operation_lock, || {
            assert!(operation_lock.0.try_lock().is_err());
            operation_ran = true;
            Ok::<(), AppError>(())
        })
        .expect("run operation with lock");

        assert!(operation_ran);
    }

    /// アプリ上部メニュー ID が終了確認へ進む操作を含むことを検証する
    #[test]
    fn app_menu_action_maps_settings_and_quit_items() {
        assert_eq!(
            app_menu_action(APP_MENU_SETTINGS),
            Some(AppMenuAction::OpenSettings)
        );
        assert_eq!(app_menu_action(APP_MENU_QUIT), Some(AppMenuAction::Quit));
        assert_eq!(app_menu_action("unknown"), None);
    }

    /// トレイメニューのトップレベル順序が Global、Local、Other の区分を表すことを検証する
    #[test]
    fn tray_top_level_menu_order_groups_global_local_and_other() {
        assert_eq!(
            tray_top_level_menu_label_order(),
            [
                "Favorites",
                "Global Tunnels",
                "Local Tunnels",
                "Workspaces",
                "Refresh Status",
                "Settings...",
                "Open Fwd Deck",
                "Quit"
            ]
        );
    }

    /// スコープ別トレイメニュー項目が runtime 状態に応じた toggle 操作を表現することを検証する
    #[test]
    fn tray_menu_items_reflect_running_and_stale_tunnels() {
        let running =
            resolved_tunnel_with_port("running-db", PathBuf::from("fwd-deck.toml"), 15432);
        let stale = resolved_tunnel_with_port("stale-db", PathBuf::from("fwd-deck.toml"), 15433);
        let idle = resolved_tunnel_with_port("idle-db", PathBuf::from("fwd-deck.toml"), 15434);
        let global = resolved_tunnel_with_source_and_port(
            "global-db",
            ConfigSourceKind::Global,
            PathBuf::from("global-fwd-deck.toml"),
            15435,
        );
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![running.clone(), stale.clone(), idle.clone(), global.clone()],
        );
        let statuses = vec![
            scoped_runtime_status(&running, RuntimeScope::Workspace, ProcessState::Running),
            scoped_runtime_status(&stale, RuntimeScope::Workspace, ProcessState::Stale),
        ];
        let validation = validate_config(&config);
        let status_lookup = RuntimeStatusLookup::new(&statuses);

        let local_items = tray_tunnel_menu_items_for_scope(
            &config,
            &status_lookup,
            &validation,
            ConfigSourceKind::Local,
        );
        let global_items = tray_tunnel_menu_items_for_scope(
            &config,
            &status_lookup,
            &validation,
            ConfigSourceKind::Global,
        );

        let running_item = tray_item_by_id(&local_items, "running-db");
        assert_eq!(running_item.label, "running-db");
        assert!(running_item.checked);
        assert!(running_item.enabled);
        assert_eq!(running_item.action.operation, TrayTunnelOperation::Stop);
        assert_eq!(
            running_item.action.runtime_scope,
            Some(RuntimeScope::Workspace)
        );

        let stale_item = tray_item_by_id(&local_items, "stale-db");
        assert_eq!(stale_item.label, "stale-db (stale)");
        assert!(!stale_item.checked);
        assert!(stale_item.enabled);
        assert_eq!(
            stale_item.action.operation,
            TrayTunnelOperation::Start {
                source_kind: ConfigSourceKind::Local
            }
        );

        let idle_item = tray_item_by_id(&local_items, "idle-db");
        assert_eq!(idle_item.label, "idle-db");
        assert!(!idle_item.checked);
        assert!(idle_item.enabled);
        assert_eq!(
            idle_item.action.operation,
            TrayTunnelOperation::Start {
                source_kind: ConfigSourceKind::Local
            }
        );

        let global_item = tray_item_by_id(&global_items, "global-db");
        assert_eq!(global_item.label, "global-db");
        assert!(
            local_items
                .iter()
                .all(|item| item.menu_id.starts_with(TRAY_LOCAL_TUNNEL_ITEM_PREFIX))
        );
        assert!(
            global_items
                .iter()
                .all(|item| item.menu_id.starts_with(TRAY_GLOBAL_TUNNEL_ITEM_PREFIX))
        );
    }

    /// スコープ別メニューが同名トンネルを runtime ID で一意に扱うことを検証する
    #[test]
    fn tray_menu_items_keep_same_names_separate_by_scope() {
        let local = resolved_tunnel_with_port("same-db", PathBuf::from("fwd-deck.toml"), 15432);
        let global = resolved_tunnel_with_source_and_port(
            "same-db",
            ConfigSourceKind::Global,
            PathBuf::from("global-fwd-deck.toml"),
            25432,
        );
        let config = EffectiveConfig::new(Vec::new(), vec![local.clone(), global.clone()]);
        let statuses = vec![scoped_runtime_status(
            &global,
            RuntimeScope::Global,
            ProcessState::Running,
        )];
        let validation = validate_config(&config);
        let status_lookup = RuntimeStatusLookup::new(&statuses);

        let local_items = tray_tunnel_menu_items_for_scope(
            &config,
            &status_lookup,
            &validation,
            ConfigSourceKind::Local,
        );
        let global_items = tray_tunnel_menu_items_for_scope(
            &config,
            &status_lookup,
            &validation,
            ConfigSourceKind::Global,
        );

        let local_item = tray_item_by_id(&local_items, "same-db");
        let global_item = tray_item_by_id(&global_items, "same-db");
        assert_eq!(local_item.label, "same-db");
        assert_eq!(global_item.label, "same-db");
        assert_ne!(local_item.action.runtime_id, global_item.action.runtime_id);
        assert_eq!(
            local_item.action.operation,
            TrayTunnelOperation::Start {
                source_kind: ConfigSourceKind::Local
            }
        );
        assert_eq!(global_item.action.operation, TrayTunnelOperation::Stop);
    }

    /// スコープ別メニュー項目が対象スコープなしの場合に空になることを検証する
    #[test]
    fn tray_menu_items_are_empty_for_missing_scope() {
        let local = resolved_tunnel_with_port("local-db", PathBuf::from("fwd-deck.toml"), 15432);
        let config = EffectiveConfig::new(Vec::new(), vec![local]);
        let statuses = Vec::new();
        let validation = validate_config(&config);
        let status_lookup = RuntimeStatusLookup::new(&statuses);

        let global_items = tray_tunnel_menu_items_for_scope(
            &config,
            &status_lookup,
            &validation,
            ConfigSourceKind::Global,
        );

        assert!(global_items.is_empty());
    }

    /// スコープ別一括開始対象が設定済みトンネルを対象スコープに限定することを検証する
    #[test]
    fn configured_tunnel_targets_for_source_include_only_target_scope() {
        let local = resolved_tunnel_with_port("local-db", PathBuf::from("fwd-deck.toml"), 15432);
        let global = resolved_tunnel_with_source_and_port(
            "global-db",
            ConfigSourceKind::Global,
            PathBuf::from("global-fwd-deck.toml"),
            25432,
        );
        let config = EffectiveConfig::new(Vec::new(), vec![local.clone(), global.clone()]);
        let global_runtime_id = runtime_id_for_resolved_tunnel(&global);

        let targets = configured_tunnel_targets_for_source(&config, ConfigSourceKind::Global);

        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].id, "global-db");
        assert_eq!(
            targets[0].runtime_id.as_deref(),
            Some(global_runtime_id.as_str())
        );
        assert_eq!(targets[0].runtime_scope, None);
    }

    /// スコープ別一括停止対象が追跡中トンネルだけを対象にすることを検証する
    #[test]
    fn tracked_tunnel_targets_for_source_include_only_tracked_scope() {
        let local_running =
            resolved_tunnel_with_port("local-running", PathBuf::from("fwd-deck.toml"), 15432);
        let local_idle =
            resolved_tunnel_with_port("local-idle", PathBuf::from("fwd-deck.toml"), 15433);
        let global_running = resolved_tunnel_with_source_and_port(
            "global-running",
            ConfigSourceKind::Global,
            PathBuf::from("global-fwd-deck.toml"),
            25432,
        );
        let statuses = vec![
            scoped_runtime_status(
                &local_running,
                RuntimeScope::Workspace,
                ProcessState::Running,
            ),
            scoped_runtime_status(&global_running, RuntimeScope::Global, ProcessState::Running),
        ];
        let local_runtime_id = runtime_id_for_resolved_tunnel(&local_running);

        let targets = tracked_tunnel_targets_for_source(&statuses, ConfigSourceKind::Local);

        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].id, "local-running");
        assert_eq!(
            targets[0].runtime_id.as_deref(),
            Some(local_runtime_id.as_str())
        );
        assert_eq!(targets[0].runtime_scope, Some(RuntimeScope::Workspace));
        assert!(
            targets
                .iter()
                .all(|target| target.id != local_idle.tunnel.name)
        );
    }

    /// 一括操作の有効状態が設定件数、追跡状態、スコープ別検証結果を反映することを検証する
    #[test]
    fn tray_scope_bulk_state_reflects_scope_config_and_status() {
        let local_running =
            resolved_tunnel_with_port("local-running", PathBuf::from("fwd-deck.toml"), 15432);
        let mut local_invalid =
            resolved_tunnel_with_port("local-invalid", PathBuf::from("fwd-deck.toml"), 15433);
        let global = resolved_tunnel_with_source_and_port(
            "global-db",
            ConfigSourceKind::Global,
            PathBuf::from("global-fwd-deck.toml"),
            25432,
        );
        local_invalid.tunnel.remote_host.clear();
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![local_running.clone(), local_invalid, global],
        );
        let statuses = vec![scoped_runtime_status(
            &local_running,
            RuntimeScope::Workspace,
            ProcessState::Running,
        )];
        let validation = validate_config(&config);

        let local_state =
            tray_scope_bulk_state(&config, &statuses, &validation, ConfigSourceKind::Local);
        let global_state =
            tray_scope_bulk_state(&config, &statuses, &validation, ConfigSourceKind::Global);

        assert_eq!(
            local_state,
            TrayScopeBulkState {
                start_enabled: false,
                stop_enabled: true
            }
        );
        assert_eq!(
            global_state,
            TrayScopeBulkState {
                start_enabled: true,
                stop_enabled: false
            }
        );
    }

    /// 一括操作項目が Global、Local の順序と有効状態を保持することを検証する
    #[test]
    fn tray_menu_model_bulk_items_reflect_scope_order_and_enabled_state() {
        let model = TrayMenuModel {
            global_tunnel_items: Vec::new(),
            local_tunnel_items: Vec::new(),
            favorite_tunnel_items: Vec::new(),
            workspace_items: Vec::new(),
            icon_kind: TrayIconKind::Idle,
            global_config_is_valid: true,
            local_config_is_valid: true,
            global_start_all_enabled: true,
            local_start_all_enabled: false,
            global_stop_all_enabled: false,
            local_stop_all_enabled: true,
        };

        let items = tray_menu_model_bulk_items(&model);

        assert_eq!(
            items,
            vec![
                TrayBulkMenuItem {
                    menu_id: TRAY_MENU_GLOBAL_START_ALL.to_owned(),
                    enabled: true
                },
                TrayBulkMenuItem {
                    menu_id: TRAY_MENU_GLOBAL_STOP_ALL.to_owned(),
                    enabled: false
                },
                TrayBulkMenuItem {
                    menu_id: TRAY_MENU_LOCAL_START_ALL.to_owned(),
                    enabled: false
                },
                TrayBulkMenuItem {
                    menu_id: TRAY_MENU_LOCAL_STOP_ALL.to_owned(),
                    enabled: true
                }
            ]
        );
    }

    /// 開始前検証が対象スコープ以外の設定エラーを無視できることを検証する
    #[test]
    fn scoped_start_validation_ignores_other_scope_errors() {
        let mut local_invalid =
            resolved_tunnel_with_port("local-invalid", PathBuf::from("fwd-deck.toml"), 15432);
        let global = resolved_tunnel_with_source_and_port(
            "global-db",
            ConfigSourceKind::Global,
            PathBuf::from("global-fwd-deck.toml"),
            25432,
        );
        local_invalid.tunnel.remote_host.clear();
        let config = EffectiveConfig::new(Vec::new(), vec![local_invalid, global]);

        let report = validate_config(&config);
        assert!(ensure_valid_report_for_source(&report, Some(ConfigSourceKind::Global)).is_ok());
        assert!(ensure_valid_report_for_source(&report, Some(ConfigSourceKind::Local)).is_err());
        assert!(ensure_valid_report_for_source(&report, None).is_err());
    }

    /// トレイのお気に入り項目が保存済み runtime ID だけを表示順どおりに抽出することを検証する
    #[test]
    fn tray_favorite_menu_items_include_only_favorites_in_display_order() {
        let favorite_local =
            resolved_tunnel_with_port("same-db", PathBuf::from("fwd-deck.toml"), 15432);
        let regular = resolved_tunnel_with_port("aaa-cache", PathBuf::from("fwd-deck.toml"), 16379);
        let favorite_global = resolved_tunnel_with_source_and_port(
            "same-db",
            ConfigSourceKind::Global,
            PathBuf::from("global-fwd-deck.toml"),
            25432,
        );
        let favorite_late =
            resolved_tunnel_with_port("zzz-search", PathBuf::from("fwd-deck.toml"), 15434);
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                favorite_local.clone(),
                regular,
                favorite_global.clone(),
                favorite_late.clone(),
            ],
        );
        let statuses = vec![scoped_runtime_status(
            &favorite_global,
            RuntimeScope::Global,
            ProcessState::Running,
        )];
        let validation = validate_config(&config);
        let status_lookup = RuntimeStatusLookup::new(&statuses);
        let preferences = AppPreferences {
            favorite_tunnel_runtime_ids: vec![
                runtime_id_for_resolved_tunnel(&favorite_late),
                runtime_id_for_resolved_tunnel(&favorite_local),
                runtime_id_for_resolved_tunnel(&favorite_global),
            ],
            ..AppPreferences::default()
        };

        let items =
            tray_favorite_tunnel_menu_items(&config, &status_lookup, &validation, &preferences);

        let labels = items
            .iter()
            .map(|item| item.label.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            vec!["same-db (global)", "same-db (local)", "zzz-search (local)"]
        );
        assert!(
            items
                .iter()
                .all(|item| item.menu_id.starts_with(TRAY_FAVORITE_TUNNEL_ITEM_PREFIX))
        );
        assert!(items.iter().all(|item| item.action.id != "aaa-cache"));
        assert_eq!(
            tray_item_by_id(&items, "same-db").action.operation,
            TrayTunnelOperation::Stop
        );
    }

    /// 部分成功したトレイ操作が警告通知になることを検証する
    #[test]
    fn tray_operation_event_from_report_marks_partial_success_as_warning() {
        let event = tray_operation_event_from_report(OperationReport {
            succeeded: vec![OperationSuccessView {
                id: "workspace:db".to_owned(),
                message: "started".to_owned(),
            }],
            failed: vec![OperationFailureView {
                id: "workspace:cache".to_owned(),
                message: "port is busy".to_owned(),
            }],
        })
        .expect("partial report should emit notification");

        assert_eq!(event.kind, "warning");
        assert_eq!(event.summary, "1 件成功、1 件失敗しました");
    }

    /// トレイアイコン種別が起動中トンネルの有無に追従することを検証する
    #[test]
    fn tray_icon_kind_reflects_running_tunnels() {
        let running =
            resolved_tunnel_with_port("running-db", PathBuf::from("fwd-deck.toml"), 15432);
        let stale = resolved_tunnel_with_port("stale-db", PathBuf::from("fwd-deck.toml"), 15433);
        let stale_status =
            scoped_runtime_status(&stale, RuntimeScope::Workspace, ProcessState::Stale);
        let running_status =
            scoped_runtime_status(&running, RuntimeScope::Workspace, ProcessState::Running);

        assert_eq!(tray_icon_kind(&[]), TrayIconKind::Idle);
        assert_eq!(tray_icon_kind(&[stale_status]), TrayIconKind::Idle);
        assert_eq!(tray_icon_kind(&[running_status]), TrayIconKind::Active);
    }

    /// トレイアイコン種別が変わる場合だけ更新対象になることを検証する
    #[test]
    fn tray_icon_update_skips_unchanged_kind() {
        assert_eq!(
            tray_icon_update(None, TrayIconKind::Idle),
            Some(TrayIconKind::Idle)
        );
        assert_eq!(
            tray_icon_update(Some(TrayIconKind::Idle), TrayIconKind::Idle),
            None
        );
        assert_eq!(
            tray_icon_update(Some(TrayIconKind::Idle), TrayIconKind::Active),
            Some(TrayIconKind::Active)
        );
    }

    /// 周期更新が同一構造のトレイ項目だけをインプレース更新対象にすることを検証する
    #[test]
    fn tray_in_place_menu_update_requires_same_item_ids() {
        let running =
            resolved_tunnel_with_port("running-db", PathBuf::from("fwd-deck.toml"), 15432);
        let extra = resolved_tunnel_with_port("extra-db", PathBuf::from("fwd-deck.toml"), 15433);
        let config = EffectiveConfig::new(Vec::new(), vec![running.clone()]);
        let expanded_config = EffectiveConfig::new(Vec::new(), vec![running.clone(), extra]);
        let validation = validate_config(&config);
        let expanded_validation = validate_config(&expanded_config);
        let idle_statuses = Vec::new();
        let idle_status_lookup = RuntimeStatusLookup::new(&idle_statuses);
        let running_statuses = vec![scoped_runtime_status(
            &running,
            RuntimeScope::Workspace,
            ProcessState::Running,
        )];
        let running_status_lookup = RuntimeStatusLookup::new(&running_statuses);
        let expanded_statuses = Vec::new();
        let expanded_status_lookup = RuntimeStatusLookup::new(&expanded_statuses);
        let idle_items = tray_tunnel_menu_items_for_scope(
            &config,
            &idle_status_lookup,
            &validation,
            ConfigSourceKind::Local,
        );
        let running_items = tray_tunnel_menu_items_for_scope(
            &config,
            &running_status_lookup,
            &validation,
            ConfigSourceKind::Local,
        );
        let expanded_items = tray_tunnel_menu_items_for_scope(
            &expanded_config,
            &expanded_status_lookup,
            &expanded_validation,
            ConfigSourceKind::Local,
        );

        assert_eq!(
            tray_in_place_menu_update(tray_item_ids(&idle_items), &running_items),
            TrayInPlaceMenuUpdate::Apply
        );
        assert_eq!(
            tray_in_place_menu_update(tray_item_ids(&idle_items), &expanded_items),
            TrayInPlaceMenuUpdate::RebuildRequired
        );
    }

    /// 周期更新が同一構造の一括操作項目だけをインプレース更新対象にすることを検証する
    #[test]
    fn tray_in_place_bulk_menu_update_requires_same_item_ids() {
        let bulk_items = vec![
            TrayBulkMenuItem {
                menu_id: TRAY_MENU_LOCAL_START_ALL.to_owned(),
                enabled: true,
            },
            TrayBulkMenuItem {
                menu_id: TRAY_MENU_LOCAL_STOP_ALL.to_owned(),
                enabled: false,
            },
        ];
        let same_ids = bulk_items
            .iter()
            .map(|item| item.menu_id.clone())
            .collect::<HashSet<_>>();
        let mut missing_ids = same_ids.clone();
        missing_ids.remove(TRAY_MENU_LOCAL_STOP_ALL);

        assert_eq!(
            tray_in_place_bulk_menu_update(same_ids, &bulk_items),
            TrayInPlaceMenuUpdate::Apply
        );
        assert_eq!(
            tray_in_place_bulk_menu_update(missing_ids, &bulk_items),
            TrayInPlaceMenuUpdate::RebuildRequired
        );
    }

    /// 未変更のトレイトンネル項目で表示フィールド更新を省略することを検証する
    #[test]
    fn tray_tunnel_menu_item_changes_skips_unchanged_fields() {
        let next = tray_tunnel_menu_item_for_test();
        let current = tray_tunnel_menu_item_display_state_for_test(&next);

        let changes = tray_tunnel_menu_item_changes(&current, &next);

        assert_eq!(changes, TrayTunnelMenuItemChanges::default());
    }

    /// ラベル変更時にラベルだけを更新対象にすることを検証する
    #[test]
    fn tray_tunnel_menu_item_changes_detects_label_only() {
        let mut next = tray_tunnel_menu_item_for_test();
        let current = tray_tunnel_menu_item_display_state_for_test(&next);
        next.label = "db (stale)".to_owned();

        let changes = tray_tunnel_menu_item_changes(&current, &next);

        assert_eq!(
            changes,
            TrayTunnelMenuItemChanges {
                label_changed: true,
                ..TrayTunnelMenuItemChanges::default()
            }
        );
    }

    /// 有効状態変更時に有効状態だけを更新対象にすることを検証する
    #[test]
    fn tray_tunnel_menu_item_changes_detects_enabled_only() {
        let mut next = tray_tunnel_menu_item_for_test();
        let current = tray_tunnel_menu_item_display_state_for_test(&next);
        next.enabled = !current.enabled;

        let changes = tray_tunnel_menu_item_changes(&current, &next);

        assert_eq!(
            changes,
            TrayTunnelMenuItemChanges {
                enabled_changed: true,
                ..TrayTunnelMenuItemChanges::default()
            }
        );
    }

    /// 選択状態変更時に選択状態だけを更新対象にすることを検証する
    #[test]
    fn tray_tunnel_menu_item_changes_detects_checked_only() {
        let mut next = tray_tunnel_menu_item_for_test();
        let current = tray_tunnel_menu_item_display_state_for_test(&next);
        next.checked = !current.checked;

        let changes = tray_tunnel_menu_item_changes(&current, &next);

        assert_eq!(
            changes,
            TrayTunnelMenuItemChanges {
                checked_changed: true,
                ..TrayTunnelMenuItemChanges::default()
            }
        );
    }

    /// 操作変更だけでは表示フィールドを更新対象にしないことを検証する
    #[test]
    fn tray_tunnel_menu_item_changes_ignores_action_only() {
        let mut next = tray_tunnel_menu_item_for_test();
        let current = tray_tunnel_menu_item_display_state_for_test(&next);
        next.action.operation = TrayTunnelOperation::Stop;

        let changes = tray_tunnel_menu_item_changes(&current, &next);

        assert_eq!(changes, TrayTunnelMenuItemChanges::default());
    }

    /// 一括操作項目の有効状態変更を更新対象にすることを検証する
    #[test]
    fn tray_bulk_menu_item_enabled_changed_detects_change() {
        let current = TrayBulkMenuItem {
            menu_id: TRAY_MENU_LOCAL_START_ALL.to_owned(),
            enabled: true,
        };
        let next = TrayBulkMenuItem {
            enabled: false,
            ..current.clone()
        };

        let enabled_changed = tray_bulk_menu_item_enabled_changed(current.enabled, &next);

        assert!(enabled_changed);
    }

    /// 設定エラー時は該当スコープの開始系トレイ項目だけが無効化されることを検証する
    #[test]
    fn tray_menu_items_disable_start_actions_when_config_is_invalid() {
        let running =
            resolved_tunnel_with_port("running-db", PathBuf::from("fwd-deck.toml"), 15432);
        let mut invalid =
            resolved_tunnel_with_port("idle-db", PathBuf::from("fwd-deck.toml"), 15433);
        let global = resolved_tunnel_with_source_and_port(
            "global-db",
            ConfigSourceKind::Global,
            PathBuf::from("global-fwd-deck.toml"),
            15435,
        );
        invalid.tunnel.remote_host.clear();
        let config =
            EffectiveConfig::new(Vec::new(), vec![running.clone(), invalid.clone(), global]);
        let statuses = vec![scoped_runtime_status(
            &running,
            RuntimeScope::Workspace,
            ProcessState::Running,
        )];
        let validation = validate_config(&config);
        let status_lookup = RuntimeStatusLookup::new(&statuses);

        let local_items = tray_tunnel_menu_items_for_scope(
            &config,
            &status_lookup,
            &validation,
            ConfigSourceKind::Local,
        );
        let global_items = tray_tunnel_menu_items_for_scope(
            &config,
            &status_lookup,
            &validation,
            ConfigSourceKind::Global,
        );

        assert!(tray_item_by_id(&local_items, "running-db").enabled);
        assert!(!tray_item_by_id(&local_items, "idle-db").enabled);
        assert!(tray_item_by_id(&global_items, "global-db").enabled);
        assert!(!validation_is_valid_for_source(
            &validation,
            ConfigSourceKind::Local
        ));
        assert!(validation_is_valid_for_source(
            &validation,
            ConfigSourceKind::Global
        ));
    }

    /// トレイのワークスペース項目が現在値と履歴を分けて表現することを検証する
    #[test]
    fn tray_workspace_menu_items_reflect_current_and_history() {
        let active = PathBuf::from("/tmp/fwd-deck-active");
        let recent = PathBuf::from("/tmp/fwd-deck-recent");
        let preferences = AppPreferences {
            active_workspace_path: Some(active.clone()),
            workspace_history: vec![active.clone(), recent.clone()],
            ..AppPreferences::default()
        };

        let items = tray_workspace_menu_items(&preferences);

        let current = &items[0];
        assert_eq!(current.menu_id, TRAY_MENU_CURRENT_WORKSPACE);
        assert!(current.label.contains(&display_path(&active)));
        assert!(current.checked);
        assert!(!current.enabled);
        assert!(current.action.is_none());

        let recent_item = workspace_item_by_path(&items, &recent);
        assert_eq!(recent_item.label, display_path(&recent));
        assert!(!recent_item.checked);
        assert!(recent_item.enabled);
    }

    /// 終了時対象収集が global state の起動中トンネルを含めることを検証する
    #[test]
    fn collect_visible_quit_targets_includes_running_global_state() {
        let temp_dir = TempDir::new().expect("create state directory");
        let global_state_path = temp_dir.path().join("global-state.toml");
        let global_config_path = temp_dir.path().join("global-fwd-deck.toml");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let local_port = listener.local_addr().expect("read listener address").port();
        write_state_file(
            &global_state_path,
            &state_file(vec![tunnel_state_with_port(
                "db",
                ConfigSourceKind::Global,
                global_config_path,
                std::process::id(),
                local_port,
            )]),
        )
        .expect("write global state");
        let paths = runtime_paths_for_state_paths(None, global_state_path.clone(), None);

        let targets = collect_visible_quit_tunnel_targets(&paths).expect("collect quit targets");

        assert_eq!(targets.running.len(), 1);
        assert!(targets.stale.is_empty());
        assert_eq!(targets.running[0].id, "db");
        assert_eq!(targets.running[0].runtime_scope, RuntimeScope::Global);
        assert_eq!(targets.running[0].state_path, global_state_path);
        assert_eq!(targets.running[0].process_state, ProcessState::Running);
    }

    /// 終了時対象収集が stale state を確認対象から分離することを検証する
    #[test]
    fn collect_visible_quit_targets_separates_stale_state() {
        let temp_dir = TempDir::new().expect("create state directory");
        let global_state_path = temp_dir.path().join("global-state.toml");
        let global_config_path = temp_dir.path().join("global-fwd-deck.toml");
        write_state_file(
            &global_state_path,
            &state_file(vec![tunnel_state(
                "db",
                ConfigSourceKind::Global,
                global_config_path,
                u32::MAX,
            )]),
        )
        .expect("write global state");
        let paths = runtime_paths_for_state_paths(None, global_state_path, None);

        let targets = collect_visible_quit_tunnel_targets(&paths).expect("collect quit targets");

        assert!(targets.running.is_empty());
        assert_eq!(targets.stale.len(), 1);
        assert_eq!(targets.stale[0].process_state, ProcessState::Stale);
    }

    /// 終了時対象収集が別ワークスペース由来の state を除外することを検証する
    #[test]
    fn collect_visible_quit_targets_excludes_other_workspace_state() {
        let active_workspace = TempDir::new().expect("create active workspace");
        let other_workspace = TempDir::new().expect("create other workspace");
        let temp_dir = TempDir::new().expect("create state directory");
        let active_config_path = active_workspace.path().join("fwd-deck.toml");
        let other_config_path = other_workspace.path().join("fwd-deck.toml");
        let global_state_path = temp_dir.path().join("global-state.toml");
        fs::write(&active_config_path, "").expect("write active config");
        fs::write(&other_config_path, "").expect("write other config");
        write_state_file(
            &global_state_path,
            &state_file(vec![tunnel_state(
                "db",
                ConfigSourceKind::Local,
                other_config_path,
                std::process::id(),
            )]),
        )
        .expect("write global state");
        let paths =
            runtime_paths_for_state_paths(Some(active_config_path), global_state_path, None);

        let targets = collect_visible_quit_tunnel_targets(&paths).expect("collect quit targets");

        assert!(targets.running.is_empty());
        assert!(targets.stale.is_empty());
    }

    /// 終了時対象収集が workspace state のパスを保持することを検証する
    #[test]
    fn collect_visible_quit_targets_uses_workspace_state_path() {
        let workspace = TempDir::new().expect("create workspace");
        let temp_dir = TempDir::new().expect("create state directory");
        let local_config_path = workspace.path().join("fwd-deck.toml");
        let global_state_path = temp_dir.path().join("global-state.toml");
        let workspace_state_path = temp_dir.path().join("workspace-state.toml");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let local_port = listener.local_addr().expect("read listener address").port();
        fs::write(&local_config_path, "").expect("write local config");
        write_state_file(
            &workspace_state_path,
            &state_file(vec![tunnel_state_with_port(
                "db",
                ConfigSourceKind::Local,
                local_config_path.clone(),
                std::process::id(),
                local_port,
            )]),
        )
        .expect("write workspace state");
        let paths = runtime_paths_for_state_paths(
            Some(local_config_path),
            global_state_path,
            Some(workspace_state_path.clone()),
        );

        let targets = collect_visible_quit_tunnel_targets(&paths).expect("collect quit targets");

        assert_eq!(targets.running.len(), 1);
        assert_eq!(targets.running[0].runtime_scope, RuntimeScope::Workspace);
        assert_eq!(targets.running[0].state_path, workspace_state_path);
    }

    /// stale state が確認なしの掃除対象として削除されることを検証する
    #[test]
    fn stop_quit_tunnel_targets_removes_stale_state() {
        let temp_dir = TempDir::new().expect("create state directory");
        let state_path = temp_dir.path().join("state.toml");
        write_state_file(
            &state_path,
            &state_file(vec![tunnel_state(
                "db",
                ConfigSourceKind::Global,
                temp_dir.path().join("fwd-deck.toml"),
                u32::MAX,
            )]),
        )
        .expect("write state");
        let target = QuitTunnelTarget {
            id: "db".to_owned(),
            runtime_id: fwd_deck_core::tunnel_runtime_id(
                ConfigSourceKind::Global,
                &temp_dir.path().join("fwd-deck.toml"),
                "db",
            ),
            runtime_scope: RuntimeScope::Global,
            state_path: state_path.clone(),
            process_state: ProcessState::Stale,
        };

        stop_quit_tunnel_targets(&[target]).expect("remove stale state");
        let state = read_state_file(&state_path).expect("read state");

        assert!(state.tunnels.is_empty());
    }

    /// 同一 state file の stale state を一括停止でまとめて削除できることを検証する
    #[test]
    fn stop_quit_tunnel_targets_removes_multiple_stale_states_from_same_file() {
        let temp_dir = TempDir::new().expect("create state directory");
        let state_path = temp_dir.path().join("state.toml");
        let config_path = temp_dir.path().join("fwd-deck.toml");
        write_state_file(
            &state_path,
            &state_file(vec![
                tunnel_state_with_port(
                    "db",
                    ConfigSourceKind::Global,
                    config_path.clone(),
                    u32::MAX,
                    15432,
                ),
                tunnel_state_with_port(
                    "cache",
                    ConfigSourceKind::Global,
                    config_path.clone(),
                    u32::MAX,
                    16379,
                ),
            ]),
        )
        .expect("write state");
        let targets = ["db", "cache"]
            .into_iter()
            .map(|id| QuitTunnelTarget {
                id: id.to_owned(),
                runtime_id: fwd_deck_core::tunnel_runtime_id(
                    ConfigSourceKind::Global,
                    &config_path,
                    id,
                ),
                runtime_scope: RuntimeScope::Global,
                state_path: state_path.clone(),
                process_state: ProcessState::Stale,
            })
            .collect::<Vec<_>>();

        stop_quit_tunnel_targets(&targets).expect("remove stale states");
        let state = read_state_file(&state_path).expect("read state");

        assert!(state.tunnels.is_empty());
    }

    /// 終了確認メッセージがダイアログ内で折り返されにくい短い文言であることを検証する
    #[test]
    fn quit_confirmation_message_uses_compact_text() {
        let message = quit_confirmation_message();

        assert_eq!(
            message,
            "起動中のポートフォワーディングがあります。\n停止して終了しますか？"
        );
    }

    /// 終了確認ダイアログのカスタムボタン結果を内部アクションへ変換できることを検証する
    #[test]
    fn quit_dialog_action_maps_custom_buttons() {
        assert_eq!(
            quit_dialog_action(&MessageDialogResult::Custom(
                QUIT_DIALOG_STOP_LABEL.to_owned()
            )),
            QuitDialogAction::StopAndQuit
        );
        assert_eq!(
            quit_dialog_action(&MessageDialogResult::Custom(
                QUIT_DIALOG_KEEP_LABEL.to_owned()
            )),
            QuitDialogAction::QuitOnly
        );
        assert_eq!(
            quit_dialog_action(&MessageDialogResult::Cancel),
            QuitDialogAction::Cancel
        );
    }

    /// 抑止チェック付きダイアログ結果が保存対象の終了時既定動作へ変換されることを検証する
    #[test]
    fn quit_dialog_default_action_preference_reflects_suppressed_action() {
        assert_eq!(
            quit_dialog_default_action_preference(QuitDialogAction::StopAndQuit, true),
            Some(RunningTunnelsOnQuitDefaultAction::Stop)
        );
        assert_eq!(
            quit_dialog_default_action_preference(QuitDialogAction::QuitOnly, true),
            Some(RunningTunnelsOnQuitDefaultAction::Keep)
        );
        assert_eq!(
            quit_dialog_default_action_preference(QuitDialogAction::Cancel, true),
            None
        );
        assert_eq!(
            quit_dialog_default_action_preference(QuitDialogAction::StopAndQuit, false),
            None
        );
    }

    /// 終了時確認設定と既定動作が起動中トンネルの扱いを切り替えることを検証する
    #[test]
    fn quit_running_tunnels_action_reflects_confirmation_preference() {
        let prompt_preferences = AppPreferences::default();
        let auto_stop_preferences = AppPreferences {
            confirm_running_tunnels_on_quit: false,
            ..AppPreferences::default()
        };
        let quit_only_preferences = AppPreferences {
            confirm_running_tunnels_on_quit: false,
            running_tunnels_on_quit_default_action: RunningTunnelsOnQuitDefaultAction::Keep,
            ..AppPreferences::default()
        };

        assert_eq!(
            quit_running_tunnels_action(&prompt_preferences),
            QuitRunningTunnelsAction::Prompt
        );
        assert_eq!(
            quit_running_tunnels_action(&auto_stop_preferences),
            QuitRunningTunnelsAction::StopAndQuit
        );
        assert_eq!(
            quit_running_tunnels_action(&quit_only_preferences),
            QuitRunningTunnelsAction::QuitOnly
        );
    }

    /// 設定ファイル種別に応じて runtime scope が分かれることを検証する
    #[test]
    fn runtime_scope_matches_config_source_kind() {
        assert_eq!(
            runtime_scope_for_source(ConfigSourceKind::Global),
            RuntimeScope::Global
        );
        assert_eq!(
            runtime_scope_for_source(ConfigSourceKind::Local),
            RuntimeScope::Workspace
        );
    }

    /// runtime key が scope と ID で一意化されることを検証する
    #[test]
    fn runtime_status_key_includes_scope_and_id() {
        assert_eq!(runtime_status_key(RuntimeScope::Global, "db"), "global:db");
        assert_eq!(
            runtime_status_key(RuntimeScope::Workspace, "db"),
            "workspace:db"
        );
    }

    /// watched かつ stale のトンネルだけが自動復旧対象になることを検証する
    #[test]
    fn auto_recover_targets_include_only_watched_stale_tunnels() {
        let watched_stale =
            resolved_tunnel_with_port("watched-stale", PathBuf::from("fwd-deck.toml"), 15432);
        let watched_running =
            resolved_tunnel_with_port("watched-running", PathBuf::from("fwd-deck.toml"), 15433);
        let unwatched_stale =
            resolved_tunnel_with_port("unwatched-stale", PathBuf::from("fwd-deck.toml"), 15434);
        let paths = runtime_paths_for_state_paths(
            Some(PathBuf::from("fwd-deck.toml")),
            PathBuf::from("global-state.toml"),
            Some(PathBuf::from("workspace-state.toml")),
        );
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                watched_stale.clone(),
                watched_running.clone(),
                unwatched_stale.clone(),
            ],
        );
        let mut paths = paths;
        paths.preferences.auto_recover_tunnel_runtime_ids = vec![
            runtime_id_for_resolved_tunnel(&watched_stale),
            runtime_id_for_resolved_tunnel(&watched_running),
        ];
        let statuses = vec![
            scoped_runtime_status(&watched_stale, RuntimeScope::Workspace, ProcessState::Stale),
            scoped_runtime_status(
                &watched_running,
                RuntimeScope::Workspace,
                ProcessState::Running,
            ),
            scoped_runtime_status(
                &unwatched_stale,
                RuntimeScope::Workspace,
                ProcessState::Stale,
            ),
        ];

        let targets = auto_recover_targets_from_statuses(
            &paths,
            &config,
            &statuses,
            &mut AutoRecoverReport::default(),
        )
        .expect("collect targets");

        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].id, "watched-stale");
        assert_eq!(targets[0].runtime_scope, RuntimeScope::Workspace);
        assert_eq!(targets[0].state_path, PathBuf::from("workspace-state.toml"));
    }

    /// 自動復旧対象収集が現在の Workspace と global state に限定されることを検証する
    #[test]
    fn auto_recover_targets_exclude_other_workspace_state() {
        let active_workspace = TempDir::new().expect("create active workspace");
        let other_workspace = TempDir::new().expect("create other workspace");
        let temp_dir = TempDir::new().expect("create state directory");
        let active_config_path = active_workspace.path().join("fwd-deck.toml");
        let other_config_path = other_workspace.path().join("fwd-deck.toml");
        let global_config_path = temp_dir.path().join("global-fwd-deck.toml");
        let global_state_path = temp_dir.path().join("global-state.toml");
        let workspace_state_path = temp_dir.path().join("workspace-state.toml");
        fs::write(&active_config_path, "").expect("write active config");
        fs::write(&other_config_path, "").expect("write other config");
        let active = resolved_tunnel_with_source_and_port(
            "active-db",
            ConfigSourceKind::Local,
            active_config_path.clone(),
            15432,
        );
        let global = resolved_tunnel_with_source_and_port(
            "global-db",
            ConfigSourceKind::Global,
            global_config_path.clone(),
            25432,
        );
        write_state_file(
            &global_state_path,
            &state_file(vec![
                tunnel_state(
                    "other-db",
                    ConfigSourceKind::Local,
                    other_config_path,
                    u32::MAX,
                ),
                TunnelState::from_resolved_tunnel(&global, u32::MAX, 1),
            ]),
        )
        .expect("write global state");
        write_state_file(
            &workspace_state_path,
            &state_file(vec![TunnelState::from_resolved_tunnel(
                &active,
                u32::MAX,
                1,
            )]),
        )
        .expect("write workspace state");
        let mut paths = runtime_paths_for_state_paths(
            Some(active_config_path),
            global_state_path,
            Some(workspace_state_path),
        );
        paths.preferences.auto_recover_tunnel_runtime_ids = vec![
            runtime_id_for_resolved_tunnel(&active),
            runtime_id_for_resolved_tunnel(&global),
            fwd_deck_core::tunnel_runtime_id(
                ConfigSourceKind::Local,
                other_workspace.path().join("fwd-deck.toml").as_path(),
                "other-db",
            ),
        ];
        let config = EffectiveConfig::new(Vec::new(), vec![active, global]);

        let targets = collect_auto_recover_targets(&paths, &config).expect("collect targets");
        let ids = targets
            .iter()
            .map(|target| target.id.as_str())
            .collect::<Vec<_>>();

        assert_eq!(ids, vec!["global-db", "active-db"]);
    }

    /// 自動復旧対象も確認待ちもない場合にスキャン省略可能と判定することを検証する
    #[test]
    fn auto_recover_scan_can_be_skipped_without_watched_tunnels_or_pending_confirmations() {
        let paths = runtime_paths_with_preferences(AppPreferences::default());
        let worker_state = AutoRecoverWorkerState::default();

        assert!(auto_recover_scan_can_be_skipped(&paths, &worker_state));
    }

    /// 自動復旧対象がある場合にスキャンを省略しないことを検証する
    #[test]
    fn auto_recover_scan_cannot_be_skipped_with_watched_tunnels() {
        let preferences = AppPreferences {
            auto_recover_tunnel_runtime_ids: vec!["local:fwd-deck.toml:db".to_owned()],
            ..AppPreferences::default()
        };
        let paths = runtime_paths_with_preferences(preferences);
        let worker_state = AutoRecoverWorkerState::default();

        assert!(!auto_recover_scan_can_be_skipped(&paths, &worker_state));
    }

    /// 確認待ちがある場合にスキャンを省略しないことを検証する
    #[test]
    fn auto_recover_scan_cannot_be_skipped_with_pending_confirmations() {
        let runtime_id = "local:fwd-deck.toml:db".to_owned();
        let paths = runtime_paths_with_preferences(AppPreferences::default());
        let mut worker_state = AutoRecoverWorkerState::default();
        worker_state.pending_confirmations.insert(
            runtime_id,
            AutoRecoverPendingConfirmation {
                id: "db".to_owned(),
                runtime_scope: RuntimeScope::Workspace,
                confirm_after_unix_seconds: 100,
            },
        );

        assert!(!auto_recover_scan_can_be_skipped(&paths, &worker_state));
    }

    /// 確認待ちの自動復旧が running 確認後に成功になることを検証する
    #[test]
    fn auto_recover_pending_confirmation_reports_success_when_still_running() {
        let resolved = resolved_tunnel_with_port("db", PathBuf::from("fwd-deck.toml"), 15432);
        let runtime_id = runtime_id_for_resolved_tunnel(&resolved);
        let mut worker_state = AutoRecoverWorkerState::default();
        worker_state.pending_confirmations.insert(
            runtime_id.clone(),
            AutoRecoverPendingConfirmation {
                id: "db".to_owned(),
                runtime_scope: RuntimeScope::Workspace,
                confirm_after_unix_seconds: 100,
            },
        );
        worker_state.backoffs.insert(
            runtime_id.clone(),
            AutoRecoverBackoff {
                failure_count: 2,
                retry_after_unix_seconds: 200,
            },
        );
        let statuses = vec![scoped_runtime_status(
            &resolved,
            RuntimeScope::Workspace,
            ProcessState::Running,
        )];

        let report = confirm_auto_recover_pending(&mut worker_state, &statuses, 100);

        assert_eq!(report.succeeded.len(), 1);
        assert_eq!(report.succeeded[0].runtime_id, runtime_id);
        assert!(report.failed.is_empty());
        assert!(worker_state.pending_confirmations.is_empty());
        assert!(worker_state.backoffs.is_empty());
    }

    /// 確認待ちの自動復旧が stale 継続時に失敗とバックオフになることを検証する
    #[test]
    fn auto_recover_pending_confirmation_reports_failure_when_stale_again() {
        let resolved = resolved_tunnel_with_port("db", PathBuf::from("fwd-deck.toml"), 15432);
        let runtime_id = runtime_id_for_resolved_tunnel(&resolved);
        let mut worker_state = AutoRecoverWorkerState::default();
        worker_state.pending_confirmations.insert(
            runtime_id.clone(),
            AutoRecoverPendingConfirmation {
                id: "db".to_owned(),
                runtime_scope: RuntimeScope::Workspace,
                confirm_after_unix_seconds: 100,
            },
        );
        let statuses = vec![scoped_runtime_status(
            &resolved,
            RuntimeScope::Workspace,
            ProcessState::Stale,
        )];

        let report = confirm_auto_recover_pending(&mut worker_state, &statuses, 100);

        assert!(report.succeeded.is_empty());
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].runtime_id, runtime_id);
        assert!(report.failed[0].message.contains("stale"));
        assert_eq!(
            worker_state
                .backoffs
                .get(&runtime_id)
                .map(|backoff| backoff.retry_after_unix_seconds),
            Some(105)
        );
    }

    /// 自動復旧のバックオフが失敗回数に応じて伸長することを検証する
    #[test]
    fn auto_recover_backoff_seconds_escalates_by_failure_count() {
        assert_eq!(auto_recover_backoff_seconds(1), 5);
        assert_eq!(auto_recover_backoff_seconds(2), 30);
        assert_eq!(auto_recover_backoff_seconds(3), 300);
        assert_eq!(auto_recover_backoff_seconds(10), 300);
    }

    /// 自動復旧対象が確認待ちまたはバックオフ中に再試行されないことを検証する
    #[test]
    fn auto_recover_targets_skip_pending_and_backoff_until_retry_time() {
        let target = auto_recover_target_for_test("db");
        let mut worker_state = AutoRecoverWorkerState::default();
        worker_state.pending_confirmations.insert(
            target.runtime_id.clone(),
            AutoRecoverPendingConfirmation {
                id: target.id.clone(),
                runtime_scope: target.runtime_scope,
                confirm_after_unix_seconds: 110,
            },
        );

        assert!(!auto_recover_target_is_retryable(
            &worker_state,
            &target,
            100
        ));

        worker_state.pending_confirmations.clear();
        worker_state.backoffs.insert(
            target.runtime_id.clone(),
            AutoRecoverBackoff {
                failure_count: 1,
                retry_after_unix_seconds: 130,
            },
        );

        assert!(!auto_recover_target_is_retryable(
            &worker_state,
            &target,
            120
        ));
        assert!(auto_recover_target_is_retryable(
            &worker_state,
            &target,
            130
        ));
    }

    /// 起動直後の自動復旧は成功通知を出さず確認待ちへ移行することを検証する
    #[test]
    fn auto_recover_started_target_waits_for_confirmation_before_success_notification() {
        let target = auto_recover_target_for_test("db");
        let mut worker_state = AutoRecoverWorkerState::default();

        mark_auto_recover_confirmation_pending(&mut worker_state, &target, 100);
        let event =
            auto_recover_notification_event(&mut worker_state, AutoRecoverReport::default());

        assert!(event.is_none());
        assert_eq!(
            worker_state
                .pending_confirmations
                .get(&target.runtime_id)
                .map(|pending| pending.confirm_after_unix_seconds),
            Some(110)
        );
    }

    /// 自動復旧の同一失敗通知が成功まで抑制されることを検証する
    #[test]
    fn auto_recover_notifications_suppress_repeated_failures_until_success() {
        let mut worker_state = AutoRecoverWorkerState::default();
        let runtime_id = "local:fwd-deck.toml:db".to_owned();
        let failure = AutoRecoverOperationFailure {
            id: "workspace:db".to_owned(),
            runtime_id: runtime_id.clone(),
            message: "start failed".to_owned(),
        };
        let changed_failure = AutoRecoverOperationFailure {
            id: "workspace:db".to_owned(),
            runtime_id: runtime_id.clone(),
            message: "still stale".to_owned(),
        };
        let failed_report = AutoRecoverReport {
            succeeded: Vec::new(),
            failed: vec![failure.clone()],
        };

        let first = auto_recover_notification_event(&mut worker_state, failed_report.clone());
        let second = auto_recover_notification_event(
            &mut worker_state,
            AutoRecoverReport {
                succeeded: Vec::new(),
                failed: vec![changed_failure],
            },
        );

        assert!(first.is_some());
        assert!(second.is_none());

        let success = AutoRecoverReport {
            succeeded: vec![AutoRecoverOperationSuccess {
                id: "workspace:db".to_owned(),
                runtime_id,
                message: "running を確認しました (pid: 1000)".to_owned(),
            }],
            failed: Vec::new(),
        };
        let after_success =
            auto_recover_notification_event(&mut worker_state, success).expect("success");
        let after_reset = auto_recover_notification_event(
            &mut worker_state,
            AutoRecoverReport {
                succeeded: Vec::new(),
                failed: vec![failure],
            },
        );

        assert_eq!(after_success.kind, "success");
        assert!(after_reset.is_some());
    }

    /// 部分成功した自動復旧が警告通知になることを検証する
    #[test]
    fn auto_recover_notification_event_marks_partial_success_as_warning() {
        let mut worker_state = AutoRecoverWorkerState::default();
        let event = auto_recover_notification_event(
            &mut worker_state,
            AutoRecoverReport {
                succeeded: vec![AutoRecoverOperationSuccess {
                    id: "workspace:db".to_owned(),
                    runtime_id: "local:fwd-deck.toml:db".to_owned(),
                    message: "running を確認しました (pid: 1000)".to_owned(),
                }],
                failed: vec![AutoRecoverOperationFailure {
                    id: "workspace:cache".to_owned(),
                    runtime_id: "local:fwd-deck.toml:cache".to_owned(),
                    message: "start failed".to_owned(),
                }],
            },
        )
        .expect("partial report should emit notification");

        assert_eq!(event.kind, "warning");
        assert_eq!(event.summary, "Auto recover で 1 件復旧、1 件失敗しました");
    }

    /// 手動リセットにより自動復旧のバックオフと通知抑制が解除されることを検証する
    #[test]
    fn auto_recover_worker_state_reset_clears_backoff_and_notification() {
        let runtime_id = "local:fwd-deck.toml:db";
        let mut worker_state = AutoRecoverWorkerState::default();
        worker_state.backoffs.insert(
            runtime_id.to_owned(),
            AutoRecoverBackoff {
                failure_count: 2,
                retry_after_unix_seconds: 200,
            },
        );
        worker_state
            .notification
            .notified_failure_keys
            .insert(auto_recover_runtime_failure_key(runtime_id));

        worker_state.reset_runtime(runtime_id);

        assert!(worker_state.backoffs.is_empty());
        assert!(worker_state.notification.notified_failure_keys.is_empty());
    }

    /// 複製時に編集可能項目を差し替え、非表示設定を保持することを検証する
    #[test]
    fn duplicate_tunnel_config_overrides_editable_fields_and_keeps_timeout_settings() {
        let source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml"));
        let mut base = tunnel_config("db", 15432);
        base.description = Some("Database".to_owned());
        base.tags = vec!["dev".to_owned(), "project-a".to_owned()];
        base.ssh_user = "deploy".to_owned();
        base.ssh_host = "bastion.internal".to_owned();
        base.ssh_port = Some(2222);
        base.identity_file = Some("~/.ssh/id_ed25519".to_owned());
        base.timeouts.connect_timeout_seconds = Some(7);
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![ResolvedTunnelConfig::new(source, base.clone())],
        );

        let duplicated = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Local,
            "db",
            DuplicateTunnelInput {
                id: "db-copy".to_owned(),
                description: Some("Copied database".to_owned()),
                tags: vec!["staging".to_owned()],
                local_host: "0.0.0.0".to_owned(),
                local_port: 25432,
                remote_host: "db-copy.internal".to_owned(),
                remote_port: 15432,
                ssh_user: "operator".to_owned(),
                ssh_host: "copy-bastion.internal".to_owned(),
                ssh_port: Some(2200),
                identity_file: Some("~/.ssh/id_copy".to_owned()),
            },
        )
        .expect("duplicate tunnel config");

        assert_eq!(duplicated.name, "db-copy");
        assert_eq!(duplicated.local_host.as_deref(), Some("0.0.0.0"));
        assert_eq!(duplicated.local_port, 25432);
        assert_eq!(duplicated.remote_host, "db-copy.internal");
        assert_eq!(duplicated.remote_port, 15432);
        assert_eq!(duplicated.description.as_deref(), Some("Copied database"));
        assert_eq!(duplicated.tags, vec!["staging".to_owned()]);
        assert_eq!(duplicated.ssh_user, "operator");
        assert_eq!(duplicated.ssh_host, "copy-bastion.internal");
        assert_eq!(duplicated.ssh_port, Some(2200));
        assert_eq!(duplicated.identity_file.as_deref(), Some("~/.ssh/id_copy"));
        assert_eq!(duplicated.timeouts, base.timeouts);
    }

    /// global 由来の複製を local 設定向けに検証できることを確認する
    #[test]
    fn duplicate_tunnel_config_allows_global_source_for_local_target() {
        let global_source =
            ConfigSource::new(ConfigSourceKind::Global, PathBuf::from("global.toml"));
        let local_source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("local.toml"));
        let mut source_tunnel = tunnel_config("db", 15432);
        source_tunnel.timeouts.connect_timeout_seconds = Some(7);
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                ResolvedTunnelConfig::new(global_source, source_tunnel.clone()),
                ResolvedTunnelConfig::new(local_source, tunnel_config("cache", 16379)),
            ],
        );

        let duplicated = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Global,
            "db",
            duplicate_input("db", 15432),
        )
        .expect("duplicate global tunnel config");

        assert_eq!(duplicated.timeouts, source_tunnel.timeouts);
        validate_new_tunnel(&config, ConfigSourceKind::Local, &duplicated)
            .expect("same name and local_port across scopes should be valid");
    }

    /// local 由来の複製を global 設定向けに検証できることを確認する
    #[test]
    fn duplicate_tunnel_config_allows_local_source_for_global_target() {
        let global_source =
            ConfigSource::new(ConfigSourceKind::Global, PathBuf::from("global.toml"));
        let local_source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("local.toml"));
        let mut source_tunnel = tunnel_config("db", 15432);
        source_tunnel.timeouts.connect_timeout_seconds = Some(11);
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                ResolvedTunnelConfig::new(global_source, tunnel_config("cache", 16379)),
                ResolvedTunnelConfig::new(local_source, source_tunnel.clone()),
            ],
        );

        let duplicated = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Local,
            "db",
            duplicate_input("db", 15432),
        )
        .expect("duplicate local tunnel config");

        assert_eq!(duplicated.timeouts, source_tunnel.timeouts);
        validate_new_tunnel(&config, ConfigSourceKind::Global, &duplicated)
            .expect("same name and local_port across scopes should be valid");
    }

    /// 同名設定がある場合に複製元 scope だけから取得することを確認する
    #[test]
    fn duplicate_tunnel_config_selects_source_scope_when_names_overlap() {
        let global_source =
            ConfigSource::new(ConfigSourceKind::Global, PathBuf::from("global.toml"));
        let local_source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("local.toml"));
        let mut global_tunnel = tunnel_config("db", 15432);
        global_tunnel.timeouts.connect_timeout_seconds = Some(7);
        let mut local_tunnel = tunnel_config("db", 25432);
        local_tunnel.timeouts.connect_timeout_seconds = Some(11);
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                ResolvedTunnelConfig::new(global_source, global_tunnel.clone()),
                ResolvedTunnelConfig::new(local_source, local_tunnel.clone()),
            ],
        );

        let duplicated_global = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Global,
            "db",
            duplicate_input("db-global-copy", 35432),
        )
        .expect("duplicate global tunnel config");
        let duplicated_local = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Local,
            "db",
            duplicate_input("db-local-copy", 45432),
        )
        .expect("duplicate local tunnel config");

        assert_eq!(duplicated_global.timeouts, global_tunnel.timeouts);
        assert_eq!(duplicated_local.timeouts, local_tunnel.timeouts);
    }

    /// 複製先 scope 内の name 重複が拒否されることを確認する
    #[test]
    fn duplicate_tunnel_config_rejects_duplicate_name_in_target_scope() {
        let global_source =
            ConfigSource::new(ConfigSourceKind::Global, PathBuf::from("global.toml"));
        let local_source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("local.toml"));
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                ResolvedTunnelConfig::new(global_source, tunnel_config("db", 15432)),
                ResolvedTunnelConfig::new(local_source, tunnel_config("cache", 16379)),
            ],
        );
        let duplicated = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Global,
            "db",
            duplicate_input("cache", 25432),
        )
        .expect("duplicate tunnel config");

        let result = validate_new_tunnel(&config, ConfigSourceKind::Local, &duplicated);

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("同じ name"))
        );
    }

    /// 複製先 scope 内の local_port 重複が拒否されることを確認する
    #[test]
    fn duplicate_tunnel_config_rejects_duplicate_local_port_in_target_scope() {
        let global_source =
            ConfigSource::new(ConfigSourceKind::Global, PathBuf::from("global.toml"));
        let local_source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("local.toml"));
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                ResolvedTunnelConfig::new(global_source, tunnel_config("db", 15432)),
                ResolvedTunnelConfig::new(local_source, tunnel_config("cache", 16379)),
            ],
        );
        let duplicated = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Global,
            "db",
            duplicate_input("db-copy", 16379),
        )
        .expect("duplicate tunnel config");

        let result = validate_new_tunnel(&config, ConfigSourceKind::Local, &duplicated);

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("local_port"))
        );
    }

    /// 複製後 name の重複が既存検証で拒否されることを検証する
    #[test]
    fn duplicate_tunnel_config_rejects_duplicate_name_with_existing_validation() {
        let source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml"));
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                ResolvedTunnelConfig::new(source.clone(), tunnel_config("db", 15432)),
                ResolvedTunnelConfig::new(source, tunnel_config("cache", 16379)),
            ],
        );
        let duplicated = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Local,
            "db",
            DuplicateTunnelInput {
                id: "cache".to_owned(),
                description: None,
                tags: Vec::new(),
                local_host: "127.0.0.1".to_owned(),
                local_port: 25432,
                remote_host: "db.internal".to_owned(),
                remote_port: 5432,
                ssh_user: "user".to_owned(),
                ssh_host: "bastion.example.com".to_owned(),
                ssh_port: None,
                identity_file: None,
            },
        )
        .expect("duplicate tunnel config");

        let result = validate_new_tunnel(&config, ConfigSourceKind::Local, &duplicated);

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("同じ name"))
        );
    }

    /// 複製後 local_port の重複が既存検証で拒否されることを検証する
    #[test]
    fn duplicate_tunnel_config_rejects_duplicate_local_port_with_existing_validation() {
        let source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml"));
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![
                ResolvedTunnelConfig::new(source.clone(), tunnel_config("db", 15432)),
                ResolvedTunnelConfig::new(source, tunnel_config("cache", 16379)),
            ],
        );
        let duplicated = duplicate_tunnel_config(
            &config,
            ConfigSourceKind::Local,
            "db",
            DuplicateTunnelInput {
                id: "db-copy".to_owned(),
                description: None,
                tags: Vec::new(),
                local_host: "127.0.0.1".to_owned(),
                local_port: 16379,
                remote_host: "db.internal".to_owned(),
                remote_port: 5432,
                ssh_user: "user".to_owned(),
                ssh_host: "bastion.example.com".to_owned(),
                ssh_port: None,
                identity_file: None,
            },
        )
        .expect("duplicate tunnel config");

        let result = validate_new_tunnel(&config, ConfigSourceKind::Local, &duplicated);

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("local_port"))
        );
    }

    /// 複数追加時に既存 name 重複が一括検証で拒否されることを検証する
    #[test]
    fn validate_new_tunnels_rejects_existing_duplicate_name() {
        let source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml"));
        let config = EffectiveConfig::new(
            Vec::new(),
            vec![ResolvedTunnelConfig::new(
                source,
                tunnel_config("db", 15432),
            )],
        );
        let tunnels = vec![tunnel_config("cache", 16379), tunnel_config("db", 25432)];

        let result = validate_new_tunnels(&config, ConfigSourceKind::Local, &tunnels);

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("同じ name"))
        );
    }

    /// disabled な既存 name との重複が追加検証で拒否されることを検証する
    #[test]
    fn validate_new_tunnel_rejects_disabled_existing_duplicate_name() {
        let source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml"));
        let mut disabled = tunnel_config("db", 15432);
        disabled.enabled = false;
        let config = EffectiveConfig::new(
            vec![LoadedConfigFile::new(source, vec![disabled])],
            Vec::new(),
        );

        let result = validate_new_tunnel(
            &config,
            ConfigSourceKind::Local,
            &tunnel_config("db", 25432),
        );

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("同じ name"))
        );
    }

    /// disabled な既存 local_port との重複が更新検証で拒否されることを検証する
    #[test]
    fn validate_updated_tunnel_rejects_disabled_existing_duplicate_local_port() {
        let source = ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml"));
        let mut disabled = tunnel_config("disabled-db", 16379);
        disabled.enabled = false;
        let config = EffectiveConfig::new(
            vec![LoadedConfigFile::new(
                source.clone(),
                vec![tunnel_config("db", 15432), disabled],
            )],
            vec![ResolvedTunnelConfig::new(
                source,
                tunnel_config("db", 15432),
            )],
        );

        let result = validate_updated_tunnel(
            &config,
            ConfigSourceKind::Local,
            "db",
            &tunnel_config("db", 16379),
        );

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("local_port"))
        );
    }

    /// 複数追加時に候補内 local_port 重複が拒否されることを検証する
    #[test]
    fn validate_new_tunnels_rejects_candidate_duplicate_local_port() {
        let config = EffectiveConfig::new(Vec::new(), Vec::new());
        let tunnels = vec![tunnel_config("db", 15432), tunnel_config("cache", 15432)];

        let result = validate_new_tunnels(&config, ConfigSourceKind::Local, &tunnels);

        assert!(
            matches!(result, Err(AppError::InvalidInput(message)) if message.contains("追加候補内で local_port"))
        );
    }

    /// tracked runtime が起動中状態を優先して表示されることを検証する
    #[test]
    fn dashboard_tracked_runtime_prioritizes_running_status() {
        let running_z =
            resolved_tunnel_with_port("zzz-running", PathBuf::from("fwd-deck.toml"), 15432);
        let running_a =
            resolved_tunnel_with_port("aaa-running", PathBuf::from("fwd-deck.toml"), 15433);
        let stale_a = resolved_tunnel_with_port("aaa-stale", PathBuf::from("fwd-deck.toml"), 15434);
        let stale_b = resolved_tunnel_with_port("bbb-stale", PathBuf::from("fwd-deck.toml"), 15435);
        let paths = runtime_paths_for_state_paths(None, PathBuf::from("global-state.toml"), None);
        let statuses = vec![
            scoped_runtime_status(&stale_a, RuntimeScope::Workspace, ProcessState::Stale),
            scoped_runtime_status(&running_z, RuntimeScope::Workspace, ProcessState::Running),
            scoped_runtime_status(&running_a, RuntimeScope::Workspace, ProcessState::Running),
            scoped_runtime_status(&running_a, RuntimeScope::Global, ProcessState::Running),
            scoped_runtime_status(&stale_b, RuntimeScope::Workspace, ProcessState::Stale),
        ];

        let dashboard = build_dashboard_state(
            paths,
            &EffectiveConfig::new(Vec::new(), Vec::new()),
            statuses,
            &ValidationReport::valid(),
        );

        let runtime_keys = dashboard
            .tracked_tunnels
            .iter()
            .map(|tunnel| tunnel.runtime_key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            runtime_keys,
            vec![
                "global:local:fwd-deck.toml:aaa-running",
                "workspace:local:fwd-deck.toml:aaa-running",
                "workspace:local:fwd-deck.toml:zzz-running",
                "workspace:local:fwd-deck.toml:aaa-stale",
                "workspace:local:fwd-deck.toml:bbb-stale",
            ]
        );
    }

    /// CLI 既定 state の local 状態が現在のワークスペース表示に含まれることを検証する
    #[test]
    fn global_state_local_status_is_visible_for_active_workspace() {
        let workspace = TempDir::new().expect("create workspace");
        let local_config_path = workspace.path().join("fwd-deck.toml");
        fs::write(&local_config_path, "").expect("write local config");
        let paths = runtime_paths_for_local_config(local_config_path.clone());
        let local_config_match = paths.local_config_path.as_deref().map(PathMatchTarget::new);
        let status = runtime_status(ConfigSourceKind::Local, local_config_path);

        assert!(global_state_status_is_visible(
            local_config_match.as_ref(),
            &status
        ));
    }

    /// 別ワークスペース由来の local 状態が表示対象から除外されることを検証する
    #[test]
    fn global_state_local_status_is_hidden_for_other_workspace() {
        let active_workspace = TempDir::new().expect("create active workspace");
        let other_workspace = TempDir::new().expect("create other workspace");
        let active_config_path = active_workspace.path().join("fwd-deck.toml");
        let other_config_path = other_workspace.path().join("fwd-deck.toml");
        fs::write(&active_config_path, "").expect("write active config");
        fs::write(&other_config_path, "").expect("write other config");
        let paths = runtime_paths_for_local_config(active_config_path);
        let local_config_match = paths.local_config_path.as_deref().map(PathMatchTarget::new);
        let status = runtime_status(ConfigSourceKind::Local, other_config_path);

        assert!(!global_state_status_is_visible(
            local_config_match.as_ref(),
            &status
        ));
    }

    /// 状態の関連付けキーが設定ファイル種別に従うことを検証する
    #[test]
    fn runtime_status_lookup_key_uses_config_source_kind() {
        let status = ScopedRuntimeStatus {
            runtime_scope: RuntimeScope::Global,
            status: runtime_status(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml")),
        };

        assert_eq!(
            runtime_status_lookup_key(&status),
            (RuntimeScope::Workspace, "local:fwd-deck.toml:db")
        );
    }

    /// ワークスペース state path が app config directory 配下に生成されることを検証する
    #[test]
    fn workspace_state_path_uses_stable_lower_hex_key() {
        let app_config = TempDir::new().expect("create app config");
        let workspace = TempDir::new().expect("create workspace");

        let state_path = workspace_state_file_path(app_config.path(), workspace.path());
        let key = state_path
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .expect("state path should contain workspace key");

        assert_eq!(key.len(), 16);
        assert!(key.chars().all(|character| character.is_ascii_hexdigit()));
        assert!(key.chars().all(|character| !character.is_ascii_uppercase()));
        assert!(state_path.ends_with(STATE_FILE_NAME));
    }

    /// テスト用の runtime paths を生成する
    fn runtime_paths_for_local_config(local_config_path: PathBuf) -> RuntimePaths {
        RuntimePaths {
            preferences: AppPreferences::default(),
            config_paths: ConfigPaths::new(None, local_config_path.clone()),
            local_config_path: Some(local_config_path),
            global_config_display_path: None,
            global_state_path: PathBuf::from("global-state.toml"),
            workspace_state_path: None,
        }
    }

    /// テスト用の preferences 指定 runtime paths を生成する
    fn runtime_paths_with_preferences(preferences: AppPreferences) -> RuntimePaths {
        RuntimePaths {
            preferences,
            config_paths: ConfigPaths::new(None, PathBuf::from("fwd-deck.toml")),
            local_config_path: Some(PathBuf::from("fwd-deck.toml")),
            global_config_display_path: None,
            global_state_path: PathBuf::from("global-state.toml"),
            workspace_state_path: None,
        }
    }

    /// テスト用の runtime paths を state path 指定で生成する
    fn runtime_paths_for_state_paths(
        local_config_path: Option<PathBuf>,
        global_state_path: PathBuf,
        workspace_state_path: Option<PathBuf>,
    ) -> RuntimePaths {
        RuntimePaths {
            preferences: AppPreferences::default(),
            config_paths: ConfigPaths::new(
                None,
                local_config_path
                    .clone()
                    .unwrap_or_else(|| PathBuf::from("fwd-deck.toml")),
            ),
            local_config_path,
            global_config_display_path: None,
            global_state_path,
            workspace_state_path,
        }
    }

    /// テスト用の状態ファイルを生成する
    fn state_file(tunnels: Vec<TunnelState>) -> TunnelStateFile {
        TunnelStateFile { tunnels }
    }

    /// テスト用の tunnel state を生成する
    fn tunnel_state(
        id: &str,
        source_kind: ConfigSourceKind,
        source_path: PathBuf,
        pid: u32,
    ) -> TunnelState {
        tunnel_state_with_port(id, source_kind, source_path, pid, 15432)
    }

    /// テスト用の local port 指定 tunnel state を生成する
    fn tunnel_state_with_port(
        id: &str,
        source_kind: ConfigSourceKind,
        source_path: PathBuf,
        pid: u32,
        local_port: u16,
    ) -> TunnelState {
        let runtime_id = fwd_deck_core::tunnel_runtime_id(source_kind, &source_path, id);

        TunnelState {
            runtime_id,
            name: id.to_owned(),
            pid,
            local_host: "127.0.0.1".to_owned(),
            local_port,
            remote_host: "127.0.0.1".to_owned(),
            remote_port: 5432,
            ssh_user: "user".to_owned(),
            ssh_host: "bastion.example.com".to_owned(),
            ssh_port: None,
            source_kind,
            source_path,
            started_at_unix_seconds: 1_700_000_000,
            launch: None,
        }
    }

    /// テスト用の runtime status を生成する
    fn runtime_status(source_kind: ConfigSourceKind, source_path: PathBuf) -> TunnelRuntimeStatus {
        TunnelRuntimeStatus {
            state: tunnel_state("db", source_kind, source_path, 1000),
            process_state: ProcessState::Running,
        }
    }

    /// テスト用の scoped runtime status を生成する
    fn scoped_runtime_status(
        resolved: &ResolvedTunnelConfig,
        runtime_scope: RuntimeScope,
        process_state: ProcessState,
    ) -> ScopedRuntimeStatus {
        ScopedRuntimeStatus {
            runtime_scope,
            status: TunnelRuntimeStatus {
                state: TunnelState::from_resolved_tunnel(resolved, 1000, 1_700_000_000),
                process_state,
            },
        }
    }

    /// テスト用の自動復旧対象を生成する
    fn auto_recover_target_for_test(id: &str) -> AutoRecoverTarget {
        let tunnel = resolved_tunnel_with_port(id, PathBuf::from("fwd-deck.toml"), 15432);

        AutoRecoverTarget {
            id: id.to_owned(),
            runtime_id: runtime_id_for_resolved_tunnel(&tunnel),
            runtime_scope: RuntimeScope::Workspace,
            state_path: PathBuf::from("workspace-state.toml"),
            tunnel,
        }
    }

    /// テスト用のトレイ項目を ID で取得する
    fn tray_item_by_id<'a>(items: &'a [TrayTunnelMenuItem], id: &str) -> &'a TrayTunnelMenuItem {
        items
            .iter()
            .find(|item| item.action.id == id)
            .expect("tray item should exist")
    }

    /// テスト用のトレイ項目 ID セットを生成する
    fn tray_item_ids(items: &[TrayTunnelMenuItem]) -> HashSet<String> {
        items.iter().map(|item| item.menu_id.clone()).collect()
    }

    /// 表示差分テスト用のトレイトンネル項目を生成する
    fn tray_tunnel_menu_item_for_test() -> TrayTunnelMenuItem {
        TrayTunnelMenuItem {
            menu_id: format!("{TRAY_LOCAL_TUNNEL_ITEM_PREFIX}0"),
            label: "db".to_owned(),
            checked: false,
            enabled: true,
            action: TrayTunnelAction {
                id: "db".to_owned(),
                runtime_id: Some("local:fwd-deck.toml:db".to_owned()),
                runtime_scope: None,
                operation: TrayTunnelOperation::Start {
                    source_kind: ConfigSourceKind::Local,
                },
            },
        }
    }

    /// トレイトンネル項目から表示差分テスト用の適用済み状態を生成する
    fn tray_tunnel_menu_item_display_state_for_test(
        item: &TrayTunnelMenuItem,
    ) -> TrayTunnelMenuItemDisplayState {
        TrayTunnelMenuItemDisplayState {
            label: item.label.clone(),
            checked: item.checked,
            enabled: item.enabled,
        }
    }

    /// テスト用のワークスペース項目を path で取得する
    fn workspace_item_by_path<'a>(
        items: &'a [TrayWorkspaceMenuItem],
        path: &Path,
    ) -> &'a TrayWorkspaceMenuItem {
        items
            .iter()
            .find(|item| {
                item.action
                    .as_ref()
                    .map(|action| action.workspace_path.as_path() == path)
                    .unwrap_or(false)
            })
            .expect("workspace item should exist")
    }

    /// テスト用のトンネル設定を生成する
    fn tunnel_config(id: &str, local_port: u16) -> TunnelConfig {
        TunnelConfig {
            name: id.to_owned(),
            enabled: true,
            description: None,
            tags: Vec::new(),
            local_host: None,
            local_port,
            remote_host: "127.0.0.1".to_owned(),
            remote_port: 5432,
            ssh_user: "user".to_owned(),
            ssh_host: "bastion.example.com".to_owned(),
            ssh_port: None,
            identity_file: None,
            timeouts: TimeoutConfig::default(),
        }
    }

    /// テスト用の複製入力を生成する
    fn duplicate_input(id: &str, local_port: u16) -> DuplicateTunnelInput {
        DuplicateTunnelInput {
            id: id.to_owned(),
            description: None,
            tags: Vec::new(),
            local_host: "127.0.0.1".to_owned(),
            local_port,
            remote_host: "db.internal".to_owned(),
            remote_port: 5432,
            ssh_user: "user".to_owned(),
            ssh_host: "bastion.example.com".to_owned(),
            ssh_port: None,
            identity_file: None,
        }
    }

    /// テスト用の local port 指定 resolved tunnel を生成する
    fn resolved_tunnel_with_port(
        id: &str,
        source_path: PathBuf,
        local_port: u16,
    ) -> ResolvedTunnelConfig {
        resolved_tunnel_with_source_and_port(id, ConfigSourceKind::Local, source_path, local_port)
    }

    /// テスト用の設定ソースと local port 指定 resolved tunnel を生成する
    fn resolved_tunnel_with_source_and_port(
        id: &str,
        source_kind: ConfigSourceKind,
        source_path: PathBuf,
        local_port: u16,
    ) -> ResolvedTunnelConfig {
        ResolvedTunnelConfig::new(
            ConfigSource::new(source_kind, source_path),
            tunnel_config(id, local_port),
        )
    }

    /// CLI integration テスト用のファイル構成を保持する
    #[cfg(unix)]
    struct CliIntegrationFixture {
        _temp_dir: TempDir,
        install_path: PathBuf,
        target_path: PathBuf,
    }

    #[cfg(unix)]
    impl CliIntegrationFixture {
        /// CLI integration テスト用のファイル構成を初期化する
        fn new() -> Self {
            let temp_dir = TempDir::new().expect("create a temporary directory");
            let install_dir = temp_dir.path().join("bin");
            let target_dir = temp_dir
                .path()
                .join("Fwd Deck.app")
                .join("Contents")
                .join("MacOS");
            let install_path = install_dir.join("fwd-deck");
            let target_path = target_dir.join("fwd-deck");

            fs::create_dir_all(&install_dir).expect("create install directory");
            fs::create_dir_all(&target_dir).expect("create target directory");
            fs::write(&target_path, "#!/bin/sh\n").expect("write target executable");
            set_executable_permission(&target_path);

            Self {
                _temp_dir: temp_dir,
                install_path,
                target_path,
            }
        }

        /// CLI integration テスト用の path セットを生成する
        fn paths(&self) -> CliIntegrationPaths {
            CliIntegrationPaths {
                install_path: self.install_path.clone(),
                target_path: Some(self.target_path.clone()),
                external_cli_path: None,
            }
        }

        /// 外部 CLI path を含む CLI integration テスト用の path セットを生成する
        fn paths_with_external_cli(
            &self,
            external_cli_path: Option<PathBuf>,
        ) -> CliIntegrationPaths {
            CliIntegrationPaths {
                install_path: self.install_path.clone(),
                target_path: Some(self.target_path.clone()),
                external_cli_path,
            }
        }

        /// install path に target への symlink を作成する
        fn create_install_symlink_to_target(&self) {
            std::os::unix::fs::symlink(&self.target_path, &self.install_path)
                .expect("create install symlink");
        }

        /// Homebrew 形式の外部 CLI symlink を作成する
        fn create_external_homebrew_symlink(&self) -> PathBuf {
            let homebrew_prefix = self._temp_dir.path().join("homebrew");
            let homebrew_bin_dir = homebrew_prefix.join("bin");
            let cellar_bin_dir = homebrew_prefix
                .join("Cellar")
                .join("fwd-deck")
                .join("0.3.5")
                .join("bin");
            let cellar_cli_path = cellar_bin_dir.join("fwd-deck");
            let homebrew_cli_path = homebrew_bin_dir.join("fwd-deck");

            fs::create_dir_all(&homebrew_bin_dir).expect("create homebrew bin directory");
            fs::create_dir_all(&cellar_bin_dir).expect("create homebrew cellar directory");
            fs::write(&cellar_cli_path, "#!/bin/sh\n").expect("write homebrew cli executable");
            set_executable_permission(&cellar_cli_path);

            std::os::unix::fs::symlink(
                Path::new("../Cellar/fwd-deck/0.3.5/bin/fwd-deck"),
                &homebrew_cli_path,
            )
            .expect("create homebrew cli symlink");

            homebrew_cli_path
        }

        /// テスト用の実行可能ファイルを作成する
        fn create_executable_file(&self, relative_path: &str) -> PathBuf {
            let path = self._temp_dir.path().join(relative_path);
            let parent = path.parent().expect("test executable should have parent");

            fs::create_dir_all(parent).expect("create executable parent directory");
            fs::write(&path, "#!/bin/sh\n").expect("write executable file");
            set_executable_permission(&path);

            path
        }
    }

    /// テスト用ファイルに実行権限を付与する
    #[cfg(unix)]
    fn set_executable_permission(path: &Path) {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(path)
            .expect("read executable metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).expect("set executable mode");
    }

    /// テスト用の短命な子プロセスを保持する
    struct TestChild {
        child: Option<std::process::Child>,
    }

    impl TestChild {
        /// sleep プロセスを起動する
        fn sleep() -> Self {
            let child = std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .expect("spawn sleep process");

            Self { child: Some(child) }
        }

        /// 子プロセスの PID を取得する
        fn pid(&self) -> u32 {
            self.child.as_ref().expect("child should be running").id()
        }

        /// 子プロセスの終了を待機する
        fn wait_for_exit(&mut self) {
            if let Some(mut child) = self.child.take() {
                let _ = child.wait();
            }
        }
    }

    impl Drop for TestChild {
        /// 残存プロセスを終了する
        fn drop(&mut self) {
            if let Some(mut child) = self.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}
