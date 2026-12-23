import {
  Alert,
  Button as HeroButton,
  Card,
  Checkbox,
  Chip,
  Dropdown,
  Input as HeroInput,
  Label as HeroLabel,
  Modal,
  ProgressBar,
  Switch,
  Table,
  TextField as HeroTextField,
  Tooltip,
} from "./components/ui/shadcn-compat";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { homeDir, join } from "@tauri-apps/api/path";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  CirclePlus,
  CircleStop,
  Clock3,
  Copy,
  FileDiff,
  FolderOpen,
  Gauge,
  KeyRound,
  LayoutGrid,
  Link2,
  ListChecks,
  ListFilter,
  ListX,
  Loader2,
  Monitor,
  Pencil,
  Play,
  RefreshCw,
  RotateCcw,
  Rows3,
  Save,
  Search,
  Server,
  Settings2,
  Star,
  Trash2,
  Terminal,
  Unlink,
  X,
} from "lucide-react";
import {
  StrictMode,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ChangeEvent, FormEvent, ReactElement, ReactNode, RefObject } from "react";
import { createRoot } from "react-dom/client";
import { createCommandDispatcher } from "./lib/command-dispatcher";
import "./styles.css";

type ConfigScope = "local" | "global";

type ConfigEditLayer = "shared" | "override";

type RuntimeState = "running" | "stale";

type RuntimeScope = "global" | "workspace";

type TunnelStatus = RuntimeState | "idle" | "disabled";

type TagFilterMode = "any" | "all";

type AppView = "dashboard" | "add";

type TunnelDisplayMode = "card" | "slim";

type AddTunnelMode = "manual" | "ssh-command";

type RunningTunnelsOnQuitDefaultAction = "stop" | "keep";

type HeroButtonVariant =
  | "danger"
  | "danger-soft"
  | "ghost"
  | "outline"
  | "primary"
  | "secondary"
  | "tertiary";

type HeroButtonSize = "lg" | "md" | "sm";

type AlertStatus = "accent" | "danger" | "success" | "warning";

type CliIntegrationStatus =
  | "installed"
  | "missing"
  | "conflict"
  | "unavailable"
  | "permissionDenied";

type AppCommand =
  | "load_dashboard"
  | "poll_dashboard"
  | "switch_workspace"
  | "start_tunnels"
  | "stop_tunnels"
  | "add_tunnel_entry"
  | "add_tunnel_entries"
  | "parse_ssh_import_command"
  | "duplicate_tunnel_entry"
  | "update_tunnel_entry"
  | "remove_tunnel_entry"
  | "remove_tunnel_override_entry"
  | "set_tunnel_favorite"
  | "set_tunnel_auto_recover"
  | "remove_workspace_history_entry"
  | "load_version_status"
  | "load_cli_integration"
  | "install_cli_integration"
  | "remove_cli_integration"
  | "refresh_tray_menu";

interface WorkspaceSelection {
  workspacePath: string;
  workspaceHistory: string[];
  localConfigPath: string;
  localOverrideConfigPath: string;
  globalConfigPath: string;
  useGlobal: boolean;
  globalStatePath: string;
  workspaceStatePath: string;
  globalStateExists: boolean;
  workspaceStateExists: boolean;
  showDockIconWhenWindowHidden: boolean;
  confirmRunningTunnelsOnQuit: boolean;
  runningTunnelsOnQuitDefaultAction: RunningTunnelsOnQuitDefaultAction;
  showTrackedRuntimeBar: boolean;
}

interface WorkspaceSelectionInput {
  workspacePath: string;
  globalConfigPath: string;
  useGlobal: boolean;
  showDockIconWhenWindowHidden: boolean;
  confirmRunningTunnelsOnQuit: boolean;
  runningTunnelsOnQuitDefaultAction: RunningTunnelsOnQuitDefaultAction;
  showTrackedRuntimeBar: boolean;
}

type ApplicationSettingsDefaults = Pick<
  WorkspaceSelection,
  | "showDockIconWhenWindowHidden"
  | "confirmRunningTunnelsOnQuit"
  | "runningTunnelsOnQuitDefaultAction"
  | "showTrackedRuntimeBar"
>;

interface OperationTarget {
  id: string;
  runtimeId?: string;
  runtimeScope?: RuntimeScope;
}

interface DashboardState {
  paths: WorkspaceSelection;
  hasConfig: boolean;
  validation: ValidationView;
  tunnels: TunnelView[];
  trackedTunnels: TrackedTunnelView[];
}

interface WorkspaceSwitchResult {
  dashboard: DashboardState;
  stoppedCount: number;
}

interface CliIntegrationState {
  status: CliIntegrationStatus;
  installPath: string;
  targetPath: string;
  message: string;
  canInstall: boolean;
  canRemove: boolean;
  manualInstallCommand: string | null;
  manualRemoveCommand: string | null;
}

interface VersionStatusView {
  currentVersion: string;
  latestVersion: string | null;
  releaseUrl: string | null;
  updateAvailable: boolean;
  checked: boolean;
  message: string;
}

interface ValidationView {
  isValid: boolean;
  errors: ValidationIssueView[];
  warnings: ValidationIssueView[];
}

interface ValidationIssueView {
  source: string;
  path: string;
  tunnelName: string | null;
  message: string;
}

interface TunnelView {
  id: string;
  runtimeId: string;
  enabled: boolean;
  isOverridden: boolean;
  overridePath: string | null;
  isFavorite: boolean;
  autoRecoverEnabled: boolean;
  description: string | null;
  tags: string[];
  localHost: string;
  localPort: number;
  local: string;
  remoteHost: string;
  remotePort: number;
  remote: string;
  sshUser: string;
  sshHost: string;
  sshPort: number | null;
  ssh: string;
  identityFile: string | null;
  source: ConfigScope;
  sourcePath: string;
  shared?: TunnelDefinitionView;
  timeouts: TimeoutView;
  status: RuntimeStatusView | null;
}

interface TunnelDefinitionView {
  enabled: boolean;
  description: string | null;
  tags: string[];
  localHost: string;
  localPort: number;
  remoteHost: string;
  remotePort: number;
  sshUser: string;
  sshHost: string;
  sshPort: number | null;
  identityFile: string | null;
}

interface TrackedTunnelView {
  id: string;
  runtimeId: string;
  runtimeScope: RuntimeScope;
  runtimeKey: string;
  local: string;
  remote: string;
  ssh: string;
  status: RuntimeStatusView;
}

interface RuntimeStatusView {
  runtimeId: string;
  runtimeScope: RuntimeScope;
  runtimeKey: string;
  pid: number;
  state: RuntimeState;
  source: ConfigScope;
  sourcePath: string;
  startedAtUnixSeconds: number;
}

interface TimeoutView {
  connectTimeoutSeconds: number;
  serverAliveIntervalSeconds: number;
  serverAliveCountMax: number;
  startGraceMilliseconds: number;
}

interface OperationReport {
  succeeded: OperationSuccessView[];
  failed: OperationFailureView[];
}

interface OperationCommandResult {
  report: OperationReport;
  dashboard: DashboardState | null;
}

interface OperationSuccessView {
  id: string;
  message: string;
}

interface OperationFailureView {
  id: string;
  message: string;
}

interface TunnelFormState {
  scope: ConfigScope;
  id: string;
  enabled: boolean;
  description: string;
  tags: string;
  localHost: string;
  localPort: string;
  remoteHost: string;
  remotePort: string;
  sshUser: string;
  sshHost: string;
  sshPort: string;
  identityFile: string;
}

interface TunnelInput {
  id: string;
  enabled: boolean;
  description: string | null;
  tags: string[];
  localHost: string;
  localPort: number;
  remoteHost: string;
  remotePort: number;
  sshUser: string;
  sshHost: string;
  sshPort: number | null;
  identityFile: string | null;
  timeouts?: TunnelTimeoutInput;
}

interface TunnelTimeoutInput {
  connectTimeoutSeconds: number | null;
  serverAliveIntervalSeconds: number | null;
  serverAliveCountMax: number | null;
  startGraceMilliseconds: number | null;
}

interface SshImportFormState {
  scope: ConfigScope;
  command: string;
  tags: string;
  includeImportTag: boolean;
}

interface SshImportPreview {
  forwards: SshImportForwardPreview[];
  sshUser: string;
  sshHost: string;
  sshPort: number | null;
  identityFile: string | null;
  timeouts: TunnelTimeoutInput;
  warnings: SshImportWarningView[];
}

interface SshImportForwardPreview {
  localHost: string;
  localPort: number;
  remoteHost: string;
  remotePort: number;
}

interface SshImportWarningView {
  option: string;
  message: string;
}

interface TunnelImportDraft {
  id: string;
  description: string;
  tags: string;
  localHost: string;
  localPort: string;
  remoteHost: string;
  remotePort: string;
  sshUser: string;
  sshHost: string;
  sshPort: string;
  identityFile: string;
  timeouts: TunnelTimeoutInput;
}

type DuplicateTunnelFormState = TunnelFormState;
type DuplicateTunnelInput = Omit<TunnelInput, "enabled" | "timeouts">;
type DuplicateTunnelEditableField = Exclude<keyof DuplicateTunnelFormState, "enabled">;
type SshImportFormField = keyof SshImportFormState;
type TunnelImportDraftEditableField = Exclude<keyof TunnelImportDraft, "timeouts">;

type AppMessageKind = "success" | "error" | "info";
type OperationToastKind = AppMessageKind | "warning";
type OperationToastStatus = "visible" | "exiting";

interface AppMessage {
  kind: AppMessageKind;
  text: string;
}

interface OperationToastMessage {
  id: number;
  kind: OperationToastKind;
  summary: string;
  detail?: string;
}

type OperationToastInput = Omit<OperationToastMessage, "id">;

interface OperationToastItem extends OperationToastMessage {
  status: OperationToastStatus;
}

interface OperationToastState {
  queue: OperationToastItem[];
  toasts: OperationToastItem[];
}

type TunnelOperationCommand = "start_tunnels" | "stop_tunnels";

/**
 * トンネル操作後の画面反映方法を指定する
 */
interface RunOperationOptions {
  /** 成功した操作対象を選択状態から除外するか */
  clearSucceededSelections?: boolean;
  /** Bulk actions 内の操作進捗を表示するか */
  showSelectionProgress?: boolean;
}

interface OperationProgress {
  operationId: string;
  command: TunnelOperationCommand;
  completedCount: number;
  totalCount: number;
}

interface OperationProgressEventPayload {
  operationId: string;
  completedCount: number;
  totalCount: number;
}

interface TrayOperationResultPayload {
  kind: AppMessageKind;
  summary: string;
  detail: string | null;
}

interface RefreshDashboardOptions {
  silent?: boolean;
  persistPaths?: boolean;
}

interface PathSelectionApplyResult {
  dashboard: DashboardState;
  stoppedCount: number;
}

interface TauriRuntimeWindow extends Window {
  __TAURI_INTERNALS__?: {
    invoke?: unknown;
  };
}

interface TunnelFilters {
  query: string;
  statuses: TunnelStatus[];
  scopes: ConfigScope[];
  tags: string[];
  tagMode: TagFilterMode;
  favoritesOnly: boolean;
}

interface HighlightedTextPart {
  text: string;
  isMatch: boolean;
}

interface RuntimeDisplayInfo {
  value: string;
  title: string;
  ariaLabel: string;
}

type TunnelSearchIndex = ReadonlyMap<string, readonly string[]>;

type TunnelLookup = ReadonlyMap<string, TunnelView>;

interface ViewportScrollSnapshot {
  left: number;
  top: number;
}

interface VisibleTunnelSelectionSummary {
  ids: string[];
  selectedCount: number;
}

const defaultApplicationSettings: ApplicationSettingsDefaults = {
  showDockIconWhenWindowHidden: true,
  confirmRunningTunnelsOnQuit: true,
  runningTunnelsOnQuitDefaultAction: "stop",
  showTrackedRuntimeBar: true,
};

const initialPaths: WorkspaceSelection = {
  workspacePath: "",
  workspaceHistory: [],
  localConfigPath: "",
  localOverrideConfigPath: "",
  globalConfigPath: "",
  useGlobal: true,
  globalStatePath: "",
  workspaceStatePath: "",
  globalStateExists: false,
  workspaceStateExists: false,
  ...defaultApplicationSettings,
};

const initialForm: TunnelFormState = {
  scope: "local",
  id: "",
  enabled: true,
  description: "",
  tags: "",
  localHost: "127.0.0.1",
  localPort: "",
  remoteHost: "",
  remotePort: "",
  sshUser: "",
  sshHost: "",
  sshPort: "22",
  identityFile: "",
};

const initialSshImportForm: SshImportFormState = {
  scope: "local",
  command: "",
  tags: "",
  includeImportTag: true,
};

const initialDuplicateForm: DuplicateTunnelFormState = initialForm;
const emptyTunnelViews: readonly TunnelView[] = [];
const emptyTunnelSearchIndex: TunnelSearchIndex = new Map();

const allStatusFilters = [
  "running",
  "stale",
  "idle",
  "disabled",
] as const satisfies ReadonlyArray<TunnelStatus>;
const allScopeFilters = ["local", "global"] as const satisfies ReadonlyArray<ConfigScope>;

const initialFilters: TunnelFilters = {
  query: "",
  statuses: [],
  scopes: [],
  tags: [],
  tagMode: "any",
  favoritesOnly: false,
};

const searchDebounceMilliseconds = 200;
const autoRefreshIntervalMilliseconds = 2_000;
const maxOperationToastCount = 3;
const operationToastDismissMilliseconds = 4_000;
const operationToastExitFallbackMilliseconds = 260;
const millisecondsPerSecond = 1_000;
const secondsPerMinute = 60;
const secondsPerHour = secondsPerMinute * 60;
const secondsPerDay = secondsPerHour * 24;
const runtimeAgeMinuteKeyOffset = 1_000_000;
const runtimeAgeHourKeyOffset = 2_000_000;
const runtimeAgeDayKeyOffset = 3_000_000;

const initialOperationToastState: OperationToastState = {
  queue: [],
  toasts: [],
};

const runtimeStartTimestampFormatter = new Intl.DateTimeFormat(undefined, {
  year: "numeric",
  month: "short",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  timeZoneName: "short",
});
const operationProgressEventName = "operation-progress";
const trayOperationResultEventName = "tray-operation-result";
const openSettingsEventName = "open-settings";
const missingTauriRuntimeMessage =
  "Tauri 実行環境が見つかりません。アプリの操作確認は npm run tauri dev またはビルド済みアプリから実行してください";

type StableEventHandler<Arguments extends unknown[], Result> = (...args: Arguments) => Result;

/**
 * 最新の処理を参照する安定イベント関数を生成する
 */
function useStableEvent<Arguments extends unknown[], Result>(
  handler: StableEventHandler<Arguments, Result>,
): StableEventHandler<Arguments, Result> {
  const handlerRef = useRef(handler);

  useLayoutEffect(() => {
    handlerRef.current = handler;
  });

  return useCallback((...args: Arguments) => handlerRef.current(...args), []);
}

const statusFilterOptions: ReadonlyArray<{ value: TunnelStatus; label: string }> = [
  { value: "running", label: "Running" },
  { value: "stale", label: "Stale" },
  { value: "idle", label: "Idle" },
  { value: "disabled", label: "Disabled" },
];

const scopeFilterOptions: ReadonlyArray<{ value: ConfigScope; label: string }> = [
  { value: "local", label: "Local" },
  { value: "global", label: "Global" },
];

const tagFilterModeOptions: ReadonlyArray<{ value: TagFilterMode; label: string }> = [
  { value: "any", label: "Any" },
  { value: "all", label: "All" },
];

/**
 * アプリ全体の UI を描画する
 */
function App(): ReactElement {
  const [dashboard, setDashboard] = useState<DashboardState | null>(null);
  const [paths, setPaths] = useState<WorkspaceSelection>(initialPaths);
  const [form, setForm] = useState<TunnelFormState>(initialForm);
  const [addTunnelMode, setAddTunnelMode] = useState<AddTunnelMode>("manual");
  const [sshImportForm, setSshImportForm] = useState<SshImportFormState>(initialSshImportForm);
  const [sshImportDrafts, setSshImportDrafts] = useState<TunnelImportDraft[]>([]);
  const [sshImportWarnings, setSshImportWarnings] = useState<SshImportWarningView[]>([]);
  const [filters, setFilters] = useState<TunnelFilters>(initialFilters);
  const [queryInput, setQueryInput] = useState<string>(initialFilters.query);
  const [activeView, setActiveView] = useState<AppView>("dashboard");
  const [tunnelDisplayMode, setTunnelDisplayMode] = useState<TunnelDisplayMode>("slim");
  const [homePath, setHomePath] = useState<string | null>(null);
  const [settingsDraft, setSettingsDraft] = useState<WorkspaceSelection | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [deleteTarget, setDeleteTarget] = useState<TunnelView | null>(null);
  const [editTarget, setEditTarget] = useState<TunnelView | null>(null);
  const [editLayer, setEditLayer] = useState<ConfigEditLayer>("override");
  const [editForm, setEditForm] = useState<TunnelFormState>(initialForm);
  const [duplicateTarget, setDuplicateTarget] = useState<TunnelView | null>(null);
  const [duplicateForm, setDuplicateForm] =
    useState<DuplicateTunnelFormState>(initialDuplicateForm);
  const [formFeedback, setFormFeedback] = useState<AppMessage | null>(null);
  const [sshImportFeedback, setSshImportFeedback] = useState<AppMessage | null>(null);
  const [editFormFeedback, setEditFormFeedback] = useState<AppMessage | null>(null);
  const [duplicateFormFeedback, setDuplicateFormFeedback] = useState<AppMessage | null>(null);
  const [message, setMessage] = useState<AppMessage | null>(null);
  const [operationToastState, setOperationToastState] = useState<OperationToastState>(
    initialOperationToastState,
  );
  const [versionStatus, setVersionStatus] = useState<VersionStatusView | null>(null);
  const [cliIntegration, setCliIntegration] = useState<CliIntegrationState | null>(null);
  const [operationProgress, setOperationProgress] = useState<OperationProgress | null>(null);
  const [runtimeNowUnixSeconds, setRuntimeNowUnixSeconds] = useState<number>(0);
  const [favoriteUpdatingIds, setFavoriteUpdatingIds] = useState<Set<string>>(new Set());
  const [autoRecoverUpdatingIds, setAutoRecoverUpdatingIds] = useState<Set<string>>(new Set());
  const [isVersionStatusBusy, setIsVersionStatusBusy] = useState<boolean>(false);
  const [isCliIntegrationBusy, setIsCliIntegrationBusy] = useState<boolean>(false);
  const [isBusy, setIsBusy] = useState<boolean>(false);
  const [hasCompletedInitialLoad, setHasCompletedInitialLoad] = useState<boolean>(false);
  const autoRefreshInFlightRef = useRef<boolean>(false);
  const operationInFlightRef = useRef<boolean>(false);
  const activeOperationIdRef = useRef<string | null>(null);
  const operationSequenceRef = useRef<number>(0);
  const operationToastIdRef = useRef<number>(0);
  const resultScrollSnapshotRef = useRef<ViewportScrollSnapshot | null>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  const dashboardTunnels = dashboard?.tunnels ?? emptyTunnelViews;
  const stats = useMemo<DashboardStats>(() => calculateStats(dashboard), [dashboard]);
  const selectedIdList = useMemo<string[]>(() => Array.from(selectedIds), [selectedIds]);
  const hasAppliedSearchQuery = filters.query.trim().length > 0;
  const availableTags = useMemo<string[]>(
    () => collectAvailableTags(dashboardTunnels),
    [dashboardTunnels],
  );
  const tunnelSearchIndex = useMemo<TunnelSearchIndex>(
    () =>
      hasAppliedSearchQuery
        ? buildTunnelSearchIndex(dashboardTunnels, homePath)
        : emptyTunnelSearchIndex,
    [dashboardTunnels, hasAppliedSearchQuery, homePath],
  );
  const tunnelByRuntimeId = useMemo<TunnelLookup>(
    () => buildTunnelLookup(dashboardTunnels),
    [dashboardTunnels],
  );
  const filteredTunnels = useMemo<readonly TunnelView[]>(
    () => filterTunnels(dashboardTunnels, filters, tunnelSearchIndex, homePath),
    [dashboardTunnels, filters, tunnelSearchIndex, homePath],
  );
  const visibleSelectionSummary = useMemo<VisibleTunnelSelectionSummary>(
    () => summarizeVisibleTunnelSelection(filteredTunnels, selectedIds),
    [filteredTunnels, selectedIds],
  );
  const filteredTunnelIds = visibleSelectionSummary.ids;
  const selectedVisibleCount = visibleSelectionSummary.selectedCount;
  const selectableVisibleCount = filteredTunnelIds.length;
  const hasActiveFilters = useMemo<boolean>(
    () => hasActiveTunnelFilters(filters) || queryInput.trim().length > 0,
    [filters, queryInput],
  );

  /**
   * 操作結果トーストを表示する
   */
  const showOperationToast = useCallback((message: OperationToastInput): void => {
    operationToastIdRef.current += 1;
    const toast: OperationToastItem = {
      ...message,
      id: operationToastIdRef.current,
      status: "visible",
    };

    setMessage(null);
    setOperationToastState((current) => appendOperationToast(current, toast));
  }, []);

  /**
   * 指定した操作結果トーストを閉じる
   */
  const dismissOperationToast = useCallback((id: number): void => {
    setOperationToastState((current) => dismissOperationToastById(current, id));
  }, []);

  /**
   * 退出アニメーションが完了した操作結果トーストを破棄する
   */
  const removeOperationToast = useCallback((id: number): void => {
    setOperationToastState((current) => removeOperationToastById(current, id));
  }, []);

  /**
   * 表示中の操作結果トーストをすべて閉じる
   */
  const dismissOperationToasts = useCallback((): void => {
    setOperationToastState(dismissAllOperationToasts);
  }, []);

  /**
   * GitHub Releases に基づくバージョン確認結果を読み込む
   */
  const loadVersionStatus = useCallback(
    async (silent = false): Promise<VersionStatusView | null> => {
      if (!isTauriRuntimeAvailable()) {
        return null;
      }

      if (!silent) {
        setIsVersionStatusBusy(true);
      }

      try {
        const loaded = await invokeCommand<VersionStatusView>("load_version_status", {});
        setVersionStatus(loaded);
        return loaded;
      } catch (error) {
        if (!silent) {
          showOperationToast({ kind: "error", summary: stringifyError(error) });
        }

        return null;
      } finally {
        if (!silent) {
          setIsVersionStatusBusy(false);
        }
      }
    },
    [showOperationToast],
  );

  /**
   * CLI integration の状態を読み込む
   */
  const loadCliIntegration = useCallback(
    async (silent = false): Promise<CliIntegrationState | null> => {
      if (!isTauriRuntimeAvailable()) {
        return null;
      }

      if (!silent) {
        setIsCliIntegrationBusy(true);
      }

      try {
        const loaded = await invokeCommand<CliIntegrationState>("load_cli_integration", {});
        setCliIntegration(loaded);
        return loaded;
      } catch (error) {
        if (!silent) {
          showOperationToast({ kind: "error", summary: stringifyError(error) });
        }

        return null;
      } finally {
        if (!silent) {
          setIsCliIntegrationBusy(false);
        }
      }
    },
    [showOperationToast],
  );

  /**
   * CLI integration の変更操作を実行する
   */
  const runCliIntegrationCommand = useCallback(
    async (command: "install_cli_integration" | "remove_cli_integration"): Promise<void> => {
      if (!isTauriRuntimeAvailable() || isCliIntegrationBusy) {
        return;
      }

      setIsCliIntegrationBusy(true);

      try {
        const loaded = await invokeCommand<CliIntegrationState>(command, {});
        setCliIntegration(loaded);

        if (loaded.status === "permissionDenied") {
          showOperationToast({ kind: "info", summary: loaded.message });
        } else if (loaded.status === "conflict" || loaded.status === "unavailable") {
          showOperationToast({ kind: "error", summary: loaded.message });
        } else {
          showOperationToast({ kind: "success", summary: loaded.message });
        }
      } catch (error) {
        showOperationToast({ kind: "error", summary: stringifyError(error) });
      } finally {
        setIsCliIntegrationBusy(false);
      }
    },
    [isCliIntegrationBusy, showOperationToast],
  );

  /**
   * CLI integration の手動コマンドをクリップボードへコピーする
   */
  const copyCliIntegrationCommand = useCallback(
    async (command: string): Promise<void> => {
      try {
        await navigator.clipboard.writeText(command);
        showOperationToast({ kind: "success", summary: "CLIコマンドをコピーしました" });
      } catch (error) {
        showOperationToast({ kind: "error", summary: stringifyError(error) });
      }
    },
    [showOperationToast],
  );

  /**
   * release URL をクリップボードへコピーする
   */
  const copyReleaseUrl = useCallback(
    async (releaseUrl: string): Promise<void> => {
      try {
        await navigator.clipboard.writeText(releaseUrl);
        showOperationToast({ kind: "success", summary: "Release URL をコピーしました" });
      } catch (error) {
        showOperationToast({ kind: "error", summary: stringifyError(error) });
      }
    },
    [showOperationToast],
  );

  const captureResultScrollPosition = useCallback((): void => {
    resultScrollSnapshotRef.current = createViewportScrollSnapshot();
  }, []);

  /**
   * runtime 経過表示が変化する場合だけ現在時刻を更新する
   */
  const updateRuntimeNowForDashboard = useCallback((loaded: DashboardState): void => {
    setRuntimeNowUnixSeconds((current) =>
      nextRuntimeNowUnixSeconds(current, currentUnixSeconds(), loaded),
    );
  }, []);

  /**
   * 読み込んだダッシュボード状態を画面へ反映する
   */
  const applyLoadedDashboard = useCallback(
    (loaded: DashboardState): void => {
      if (hasActiveTunnelFilters(filters)) {
        captureResultScrollPosition();
      }

      setDashboard((current) => reconcileDashboardState(current, loaded));
      updateRuntimeNowForDashboard(loaded);
      setPaths((current) => reconcileWorkspaceSelection(current, loaded.paths));
      setSelectedIds((current) => keepExistingSelections(current, loaded.tunnels));
    },
    [captureResultScrollPosition, filters, updateRuntimeNowForDashboard],
  );

  useLayoutEffect(() => {
    const snapshot = resultScrollSnapshotRef.current;
    if (snapshot === null) {
      return;
    }

    resultScrollSnapshotRef.current = null;

    if (activeView !== "dashboard") {
      return;
    }

    restoreViewportScroll(snapshot);
  });

  useEffect(() => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }

    let isDisposed = false;

    void homeDir()
      .then((path) => {
        if (!isDisposed) {
          setHomePath(path);
        }
      })
      .catch(() => {});

    return () => {
      isDisposed = true;
    };
  }, []);

  useEffect(() => {
    const timeoutId = window.setTimeout(() => {
      if (filters.query === queryInput) {
        return;
      }

      captureResultScrollPosition();

      setFilters((current) => {
        if (current.query === queryInput) {
          return current;
        }

        return { ...current, query: queryInput };
      });
    }, searchDebounceMilliseconds);

    return () => window.clearTimeout(timeoutId);
  }, [captureResultScrollPosition, filters.query, queryInput]);

  useEffect(() => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }

    let isDisposed = false;
    let unlisten: (() => void) | null = null;

    void listen<OperationProgressEventPayload>(operationProgressEventName, (event) => {
      const payload = event.payload;

      if (payload.operationId !== activeOperationIdRef.current) {
        return;
      }

      setOperationProgress((current) => {
        if (current === null || current.operationId !== payload.operationId) {
          return current;
        }

        return {
          ...current,
          completedCount: clampCompletedCount(payload.completedCount, payload.totalCount),
          totalCount: payload.totalCount,
        };
      });
    })
      .then((nextUnlisten) => {
        if (isDisposed) {
          nextUnlisten();
          return;
        }

        unlisten = nextUnlisten;
      })
      .catch(() => {});

    return () => {
      isDisposed = true;
      unlisten?.();
    };
  }, []);

  const handleOpenSettingsEvent = useStableEvent((): void => {
    setSettingsDraft((current) => current ?? paths);
    void loadVersionStatus(true);
    void loadCliIntegration(true);
  });

  useEffect(() => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }

    let isDisposed = false;
    let unlisten: (() => void) | null = null;

    void listen<void>(openSettingsEventName, () => {
      handleOpenSettingsEvent();
    })
      .then((nextUnlisten) => {
        if (isDisposed) {
          nextUnlisten();
          return;
        }

        unlisten = nextUnlisten;
      })
      .catch(() => {});

    return () => {
      isDisposed = true;
      unlisten?.();
    };
  }, [handleOpenSettingsEvent]);

  /**
   * 現在のパス設定に基づいてダッシュボードを再取得する
   */
  const refreshDashboard = useCallback(
    async (
      nextPaths: WorkspaceSelection = paths,
      options: RefreshDashboardOptions = {},
    ): Promise<boolean> => {
      const isSilent = options.silent === true;
      const shouldPersistPaths = options.persistPaths !== false;

      if (!isSilent) {
        setIsBusy(true);
      }

      try {
        const loaded = await invokeCommand<DashboardState>("load_dashboard", {
          paths: shouldPersistPaths ? normalizeWorkspaceSelection(nextPaths) : null,
        });

        applyLoadedDashboard(loaded);

        if (!isSilent) {
          setMessage(null);
        }

        return true;
      } catch (error) {
        if (!isSilent) {
          setMessage({ kind: "error", text: stringifyError(error) });
        }

        return false;
      } finally {
        if (!isSilent) {
          setIsBusy(false);
        }
      }
    },
    [applyLoadedDashboard, paths],
  );

  const handleGlobalKeyDown = useStableEvent((event: KeyboardEvent): void => {
    if (isSettingsKeyboardShortcut(event)) {
      event.preventDefault();
      setSettingsDraft((current) => current ?? paths);
      void loadVersionStatus(true);
      void loadCliIntegration(true);
      return;
    }

    if (isRefreshKeyboardShortcut(event)) {
      event.preventDefault();

      if (!isBusy) {
        void refreshDashboard();
      }

      return;
    }

    if (
      isSearchKeyboardShortcut(event) &&
      activeView === "dashboard" &&
      settingsDraft === null &&
      deleteTarget === null &&
      editTarget === null
    ) {
      event.preventDefault();
      searchInputRef.current?.focus();
      searchInputRef.current?.select();
      return;
    }

    if (event.key === "Escape" && !isBusy) {
      setSettingsDraft(null);
    }
  });

  useEffect(() => {
    window.addEventListener("keydown", handleGlobalKeyDown);

    return () => window.removeEventListener("keydown", handleGlobalKeyDown);
  }, [handleGlobalKeyDown]);

  const handleTrayOperationResult = useStableEvent((payload: TrayOperationResultPayload): void => {
    void refreshDashboard(paths, { persistPaths: false, silent: true });
    showOperationToast({
      kind: payload.kind,
      summary: payload.summary,
      detail: payload.detail ?? undefined,
    });

    if (payload.kind === "error") {
      setActiveView("dashboard");
    }
  });

  useEffect(() => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }

    let isDisposed = false;
    let unlisten: (() => void) | null = null;

    void listen<TrayOperationResultPayload>(trayOperationResultEventName, (event) => {
      handleTrayOperationResult(event.payload);
    })
      .then((nextUnlisten) => {
        if (isDisposed) {
          nextUnlisten();
          return;
        }

        unlisten = nextUnlisten;
      })
      .catch(() => {});

    return () => {
      isDisposed = true;
      unlisten?.();
    };
  }, [handleTrayOperationResult]);

  useEffect(() => {
    async function loadInitialDashboard(): Promise<void> {
      setIsBusy(true);

      try {
        const loaded = await invokeCommand<DashboardState>("load_dashboard", {
          paths: null,
        });

        setDashboard((current) => reconcileDashboardState(current, loaded));
        updateRuntimeNowForDashboard(loaded);
        setPaths((current) => reconcileWorkspaceSelection(current, loaded.paths));
        setSelectedIds((current) => keepExistingSelections(current, loaded.tunnels));
        setMessage(null);
      } catch (error) {
        setMessage({ kind: "error", text: stringifyError(error) });
      } finally {
        setIsBusy(false);
        setHasCompletedInitialLoad(true);
      }
    }

    void loadInitialDashboard();
  }, [updateRuntimeNowForDashboard]);

  const runAutoRefresh = useStableEvent((): void => {
    if (
      document.visibilityState !== "visible" ||
      autoRefreshInFlightRef.current ||
      operationInFlightRef.current
    ) {
      return;
    }

    autoRefreshInFlightRef.current = true;
    void invokeCommand<DashboardState | null>("poll_dashboard", {})
      .then((loaded) => {
        if (loaded !== null) {
          applyLoadedDashboard(loaded);
        } else if (dashboard !== null) {
          updateRuntimeNowForDashboard(dashboard);
        }
      })
      .catch(() => {})
      .finally(() => {
        autoRefreshInFlightRef.current = false;
      });
  });

  useEffect(() => {
    if (!hasCompletedInitialLoad) {
      return;
    }

    let intervalId: number | undefined;

    function syncRefreshTimer(): void {
      window.clearInterval(intervalId);
      if (document.visibilityState === "visible") {
        intervalId = window.setInterval(runAutoRefresh, autoRefreshIntervalMilliseconds);
      }
    }

    function refreshWhenVisible(): void {
      syncRefreshTimer();
      runAutoRefresh();
    }

    syncRefreshTimer();
    window.addEventListener("focus", runAutoRefresh);
    document.addEventListener("visibilitychange", refreshWhenVisible);

    return () => {
      window.clearInterval(intervalId);
      window.removeEventListener("focus", runAutoRefresh);
      document.removeEventListener("visibilitychange", refreshWhenVisible);
    };
  }, [hasCompletedInitialLoad, runAutoRefresh]);

  /**
   * 指定 name のトンネルを開始する
   */
  async function startSelected(ids: string[], options: RunOperationOptions = {}): Promise<void> {
    if (ids.length === 0) {
      showOperationToast({ kind: "info", summary: "開始するトンネルを選択してください" });
      return;
    }

    await runOperation(
      "start_tunnels",
      ids.map((id) => operationTargetForTunnel(id, tunnelByRuntimeId)),
      options,
    );
  }

  /**
   * 指定 name のトンネルを停止する
   */
  async function stopSelected(ids: string[], options: RunOperationOptions = {}): Promise<void> {
    if (ids.length === 0) {
      showOperationToast({ kind: "info", summary: "停止するトンネルを選択してください" });
      return;
    }

    await runOperation(
      "stop_tunnels",
      ids.map((id) => operationTargetForStop(id, tunnelByRuntimeId)),
      options,
    );
  }

  /**
   * 追跡中 runtime のトンネルを停止する
   */
  async function stopTracked(target: OperationTarget): Promise<void> {
    await runOperation("stop_tunnels", [target]);
  }

  /**
   * トンネル操作を実行して結果を反映する
   */
  async function runOperation(
    command: TunnelOperationCommand,
    targets: OperationTarget[],
    options: RunOperationOptions = {},
  ): Promise<void> {
    operationSequenceRef.current += 1;
    const operationId = `operation-${operationSequenceRef.current}`;
    const shouldShowSelectionProgress = options.showSelectionProgress === true;

    operationInFlightRef.current = true;
    activeOperationIdRef.current = operationId;
    if (shouldShowSelectionProgress) {
      setOperationProgress({
        operationId,
        command,
        completedCount: 0,
        totalCount: targets.length,
      });
    }
    setIsBusy(true);
    await waitForNextPaint();

    try {
      const result = await invokeCommand<OperationCommandResult>(command, {
        paths: normalizeWorkspaceSelection(paths),
        targets,
        operationId,
      });

      if (result.dashboard !== null) {
        applyLoadedDashboard(result.dashboard);
      }
      if (options.clearSucceededSelections === true && result.report.succeeded.length > 0) {
        setSelectedIds(new Set());
      }

      const message = operationMessage(result.report);
      if (message === null) {
        dismissOperationToasts();
        return;
      }

      showOperationToast(message);
    } catch (error) {
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    } finally {
      operationInFlightRef.current = false;
      activeOperationIdRef.current = null;
      if (shouldShowSelectionProgress) {
        setOperationProgress(null);
      }
      setIsBusy(false);
    }
  }

  /**
   * 設定ファイルへトンネルを追加する
   */
  async function submitTunnel(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();

    if (form.scope === "local" && paths.workspacePath.trim().length === 0) {
      setFormFeedback({
        kind: "error",
        text: "local 設定に追加するにはワークスペースを選択してください",
      });
      return;
    }

    let tunnel: TunnelInput;
    try {
      tunnel = formToTunnelInput(form, homePath);
    } catch (error) {
      setFormFeedback({ kind: "error", text: stringifyError(error) });
      return;
    }

    setFormFeedback(null);
    setIsBusy(true);

    try {
      const loaded = await invokeCommand<DashboardState>("add_tunnel_entry", {
        paths: normalizeWorkspaceSelection(paths),
        scope: form.scope,
        tunnel,
      });

      setDashboard((current) => reconcileDashboardState(current, loaded));
      updateRuntimeNowForDashboard(loaded);
      setPaths((current) => reconcileWorkspaceSelection(current, loaded.paths));
      setForm({ ...initialForm, scope: form.scope });
      setFormFeedback(null);
      showOperationToast({ kind: "success", summary: `${tunnel.id} を設定に追加しました` });
      setActiveView("dashboard");
    } catch (error) {
      setFormFeedback({ kind: "error", text: stringifyError(error) });
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * SSHコマンドを解析して取り込み候補へ反映する
   */
  async function parseSshImportCommand(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();

    setSshImportFeedback(null);
    setSshImportWarnings([]);
    setIsBusy(true);

    try {
      const preview = await invokeCommand<SshImportPreview>("parse_ssh_import_command", {
        command: sshImportForm.command,
      });
      const drafts = buildImportDrafts(
        preview,
        sshImportForm,
        dashboard?.tunnels ?? [],
        sshImportForm.scope,
      );

      setSshImportDrafts(drafts);
      setSshImportWarnings(preview.warnings);
      setSshImportFeedback({
        kind: "success",
        text: `${drafts.length} 件のトンネル候補を解析しました`,
      });
    } catch (error) {
      setSshImportDrafts([]);
      setSshImportFeedback({ kind: "error", text: stringifyError(error) });
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * SSHコマンド取り込み候補を設定ファイルへ追加する
   */
  async function submitImportedTunnels(): Promise<void> {
    if (sshImportForm.scope === "local" && paths.workspacePath.trim().length === 0) {
      setSshImportFeedback({
        kind: "error",
        text: "local 設定に追加するにはワークスペースを選択してください",
      });
      return;
    }

    if (sshImportDrafts.length === 0) {
      setSshImportFeedback({ kind: "error", text: "追加するトンネル候補がありません" });
      return;
    }

    let tunnels: TunnelInput[];
    try {
      tunnels = sshImportDrafts.map((draft) => importDraftToTunnelInput(draft, homePath));
    } catch (error) {
      setSshImportFeedback({ kind: "error", text: stringifyError(error) });
      return;
    }

    setSshImportFeedback(null);
    setIsBusy(true);

    try {
      const loaded = await invokeCommand<DashboardState>("add_tunnel_entries", {
        paths: normalizeWorkspaceSelection(paths),
        scope: sshImportForm.scope,
        tunnels,
      });

      setDashboard((current) => reconcileDashboardState(current, loaded));
      updateRuntimeNowForDashboard(loaded);
      setPaths((current) => reconcileWorkspaceSelection(current, loaded.paths));
      setSshImportForm({ ...initialSshImportForm, scope: sshImportForm.scope });
      setSshImportDrafts([]);
      setSshImportWarnings([]);
      setSshImportFeedback(null);
      showOperationToast({
        kind: "success",
        summary: `${tunnels.length} 件のトンネルを設定に追加しました`,
      });
      setActiveView("dashboard");
    } catch (error) {
      setSshImportFeedback({ kind: "error", text: stringifyError(error) });
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * 既存トンネルを複製して設定ファイルへ追加する
   */
  async function submitDuplicatedTunnel(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();

    if (duplicateTarget === null) {
      return;
    }

    if (duplicateForm.scope === "local" && paths.workspacePath.trim().length === 0) {
      setDuplicateFormFeedback({
        kind: "error",
        text: "local 設定に複製するにはワークスペースを選択してください",
      });
      return;
    }

    let duplicate: DuplicateTunnelInput;
    try {
      duplicate = duplicateFormToInput(duplicateForm, homePath);
    } catch (error) {
      setDuplicateFormFeedback({ kind: "error", text: stringifyError(error) });
      return;
    }

    setDuplicateFormFeedback(null);
    setIsBusy(true);

    try {
      const loaded = await invokeCommand<DashboardState>("duplicate_tunnel_entry", {
        paths: normalizeWorkspaceSelection(paths),
        sourceScope: duplicateTarget.source,
        targetScope: duplicateForm.scope,
        sourceId: duplicateTarget.id,
        duplicate,
      });

      if (hasActiveTunnelFilters(filters)) {
        captureResultScrollPosition();
      }

      setDashboard((current) => reconcileDashboardState(current, loaded));
      setPaths((current) => reconcileWorkspaceSelection(current, loaded.paths));
      setSelectedIds((current) => keepExistingSelections(current, loaded.tunnels));
      setDuplicateTarget(null);
      setDuplicateForm(initialDuplicateForm);
      setDuplicateFormFeedback(null);
      showOperationToast({
        kind: "success",
        summary: `${duplicate.id} を ${duplicateForm.scope} 設定に複製しました`,
      });
    } catch (error) {
      setDuplicateFormFeedback({ kind: "error", text: stringifyError(error) });
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * 設定ファイル内の既存トンネルを更新する
   */
  async function submitEditedTunnel(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();

    if (editTarget === null) {
      return;
    }

    let tunnel: TunnelInput;
    try {
      tunnel = formToTunnelInput(editForm, homePath);
    } catch (error) {
      setEditFormFeedback({ kind: "error", text: stringifyError(error) });
      return;
    }

    setEditFormFeedback(null);
    setIsBusy(true);

    try {
      const loaded = await invokeCommand<DashboardState>("update_tunnel_entry", {
        paths: normalizeWorkspaceSelection(paths),
        scope: editTarget.source,
        layer: editLayer,
        id: editTarget.id,
        tunnel,
      });

      if (hasActiveTunnelFilters(filters)) {
        captureResultScrollPosition();
      }

      setDashboard((current) => reconcileDashboardState(current, loaded));
      updateRuntimeNowForDashboard(loaded);
      setPaths((current) => reconcileWorkspaceSelection(current, loaded.paths));
      setSelectedIds((current) => keepExistingSelections(current, loaded.tunnels));
      setEditTarget(null);
      setEditLayer("override");
      setEditFormFeedback(null);
      showOperationToast({ kind: "success", summary: `${tunnel.id} を設定に反映しました` });
    } catch (error) {
      setEditFormFeedback({ kind: "error", text: stringifyError(error) });
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * 設定ファイルからトンネルを削除する
   */
  async function removeTunnel(tunnel: TunnelView): Promise<void> {
    setDeleteTarget(null);
    setIsBusy(true);

    try {
      const loaded = await invokeCommand<DashboardState>("remove_tunnel_entry", {
        paths: normalizeWorkspaceSelection(paths),
        scope: tunnel.source,
        id: tunnel.id,
      });

      if (hasActiveTunnelFilters(filters)) {
        captureResultScrollPosition();
      }

      setDashboard((current) => reconcileDashboardState(current, loaded));
      updateRuntimeNowForDashboard(loaded);
      setPaths((current) => reconcileWorkspaceSelection(current, loaded.paths));
      setSelectedIds((current) => removeSelection(current, tunnel.runtimeId));
      showOperationToast({ kind: "success", summary: `${tunnel.id} を設定から削除しました` });
    } catch (error) {
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * local override の個人設定を解除する
   */
  async function removeTunnelOverride(tunnel: TunnelView): Promise<void> {
    setEditFormFeedback(null);
    setIsBusy(true);

    try {
      const loaded = await invokeCommand<DashboardState>("remove_tunnel_override_entry", {
        paths: normalizeWorkspaceSelection(paths),
        id: tunnel.id,
      });

      setDashboard((current) => reconcileDashboardState(current, loaded));
      updateRuntimeNowForDashboard(loaded);
      setPaths((current) => reconcileWorkspaceSelection(current, loaded.paths));
      setSelectedIds((current) => keepExistingSelections(current, loaded.tunnels));
      setEditTarget(null);
      setEditLayer("override");
      showOperationToast({ kind: "success", summary: `${tunnel.id} の override を解除しました` });
    } catch (error) {
      setEditFormFeedback({ kind: "error", text: stringifyError(error) });
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * トンネルのお気に入り状態を切り替える
   */
  async function toggleTunnelFavorite(tunnel: TunnelView): Promise<void> {
    if (favoriteUpdatingIds.has(tunnel.runtimeId)) {
      return;
    }

    const nextIsFavorite = !tunnel.isFavorite;

    if (hasActiveTunnelFilters(filters)) {
      captureResultScrollPosition();
    }

    setFavoriteUpdatingIds((current) => addSelections(current, [tunnel.runtimeId]));
    setDashboard((current) =>
      updateTunnelFavoriteInDashboard(current, tunnel.runtimeId, nextIsFavorite),
    );

    try {
      const loadedPaths = await invokeCommand<WorkspaceSelection>("set_tunnel_favorite", {
        paths: normalizeWorkspaceSelection(paths),
        runtimeId: tunnel.runtimeId,
        isFavorite: nextIsFavorite,
      });

      setPaths((current) => reconcileWorkspaceSelection(current, loadedPaths));
    } catch (error) {
      setDashboard((current) =>
        updateTunnelFavoriteInDashboard(current, tunnel.runtimeId, tunnel.isFavorite),
      );
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    } finally {
      setFavoriteUpdatingIds((current) => removeSelection(current, tunnel.runtimeId));
    }
  }

  /**
   * トンネルの自動復旧状態を切り替える
   */
  async function toggleTunnelAutoRecover(tunnel: TunnelView): Promise<void> {
    if (autoRecoverUpdatingIds.has(tunnel.runtimeId)) {
      return;
    }

    const nextEnabled = !tunnel.autoRecoverEnabled;

    setAutoRecoverUpdatingIds((current) => addSelections(current, [tunnel.runtimeId]));
    setDashboard((current) =>
      updateTunnelAutoRecoverInDashboard(current, tunnel.runtimeId, nextEnabled),
    );

    try {
      const loadedPaths = await invokeCommand<WorkspaceSelection>("set_tunnel_auto_recover", {
        paths: normalizeWorkspaceSelection(paths),
        runtimeId: tunnel.runtimeId,
        enabled: nextEnabled,
      });

      setPaths((current) => reconcileWorkspaceSelection(current, loadedPaths));
    } catch (error) {
      setDashboard((current) =>
        updateTunnelAutoRecoverInDashboard(current, tunnel.runtimeId, tunnel.autoRecoverEnabled),
      );
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    } finally {
      setAutoRecoverUpdatingIds((current) => removeSelection(current, tunnel.runtimeId));
    }
  }

  /**
   * ワークスペース履歴の指定行を永続設定から削除する
   */
  async function removeWorkspaceHistoryEntry(workspacePath: string): Promise<void> {
    setIsBusy(true);

    try {
      const nextPaths = await invokeCommand<WorkspaceSelection>("remove_workspace_history_entry", {
        workspacePath,
      });
      const nextHistory = nextPaths.workspaceHistory;

      setPaths((current) => ({ ...current, workspaceHistory: nextHistory }));
      setSettingsDraft((current) =>
        current === null ? current : { ...current, workspaceHistory: nextHistory },
      );
      showOperationToast({ kind: "success", summary: "Recent workspaces から削除しました" });
    } catch (error) {
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * トレイメニューへ現在の設定状態を反映する
   */
  async function refreshTrayMenuFromUi(): Promise<void> {
    try {
      await invokeCommand<void>("refresh_tray_menu", {});
    } catch (error) {
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    }
  }

  /**
   * ツールバーから変更したパス設定を即時保存する
   */
  async function applyToolbarPathSelection(
    nextPaths: WorkspaceSelection,
    successSummary: string,
  ): Promise<void> {
    const result = await applyPathSelectionToDashboard(nextPaths);
    if (result === null) {
      return;
    }

    setSettingsDraft((current) =>
      current === null ? current : { ...current, ...result.dashboard.paths },
    );
    showOperationToast({
      kind: "success",
      summary: workspaceSwitchSuccessSummary(successSummary, result.stoppedCount),
    });
  }

  /**
   * パス設定を保存してダッシュボードへ反映する
   */
  async function applyPathSelectionToDashboard(
    nextPaths: WorkspaceSelection,
  ): Promise<PathSelectionApplyResult | null> {
    const shouldSwitchWorkspace = workspacePathHasChanged(paths, nextPaths);
    setIsBusy(true);

    try {
      const result = shouldSwitchWorkspace
        ? await invokeCommand<WorkspaceSwitchResult>("switch_workspace", {
            paths: normalizeWorkspaceSelection(nextPaths),
          })
        : {
            dashboard: await invokeCommand<DashboardState>("load_dashboard", {
              paths: normalizeWorkspaceSelection(nextPaths),
            }),
            stoppedCount: 0,
          };

      applyLoadedDashboard(result.dashboard);
      setMessage(null);
      if (!shouldSwitchWorkspace) {
        await refreshTrayMenuFromUi();
      }

      return result;
    } catch (error) {
      if (shouldSwitchWorkspace) {
        showOperationToast({ kind: "error", summary: stringifyError(error) });
      } else {
        setMessage({ kind: "error", text: stringifyError(error) });
      }

      return null;
    } finally {
      setIsBusy(false);
    }
  }

  /**
   * 履歴から選択したワークスペースを即時適用する
   */
  async function switchWorkspaceFromToolbar(workspacePath: string): Promise<void> {
    const nextWorkspacePath = workspacePath.trim();
    if (nextWorkspacePath.length === 0 || nextWorkspacePath === paths.workspacePath.trim()) {
      return;
    }

    await applyToolbarPathSelection(
      { ...paths, workspacePath: nextWorkspacePath },
      "Workspace を切り替えました",
    );
  }

  /**
   * フォルダ選択ダイアログからワークスペースを即時適用する
   */
  async function browseWorkspaceFromToolbar(): Promise<void> {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (typeof selected !== "string") {
        return;
      }

      await applyToolbarPathSelection(
        { ...paths, workspacePath: selected },
        "Workspace を切り替えました",
      );
    } catch (error) {
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    }
  }

  /**
   * 設定モーダルを現在の適用済み設定で開く
   */
  function openSettings(): void {
    setSettingsDraft((current) => current ?? paths);
    void loadVersionStatus(true);
    void loadCliIntegration(true);
  }

  /**
   * 設定モーダルを閉じて未適用の変更を破棄する
   */
  function closeSettings(): void {
    setSettingsDraft(null);
  }

  /**
   * 設定モーダルの未適用入力を更新する
   */
  function updateSettingsDraft(field: keyof WorkspaceSelection, value: string | boolean): void {
    setSettingsDraft((current) => {
      if (current === null) {
        return current;
      }

      return { ...current, [field]: value };
    });
  }

  /**
   * Application設定の未適用入力を既定値へ戻す
   */
  function resetApplicationSettingsDraft(): void {
    setSettingsDraft((current) => {
      if (current === null) {
        return current;
      }

      return { ...current, ...defaultApplicationSettings };
    });
  }

  /**
   * フォルダ選択ダイアログの結果を未適用ワークスペースへ反映する
   */
  async function browseWorkspace(): Promise<void> {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (typeof selected !== "string") {
        return;
      }

      updateSettingsDraft("workspacePath", selected);
    } catch (error) {
      setMessage({ kind: "error", text: stringifyError(error) });
    }
  }

  /**
   * ファイル選択ダイアログの結果を未適用グローバル設定へ反映する
   */
  async function browseGlobalConfig(): Promise<void> {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        filters: [{ name: "TOML", extensions: ["toml"] }],
      });

      if (typeof selected !== "string") {
        return;
      }

      updateSettingsDraft("globalConfigPath", selected);
    } catch (error) {
      setMessage({ kind: "error", text: stringifyError(error) });
    }
  }

  /**
   * ファイル選択ダイアログの結果を identity_file 入力へ反映する
   */
  async function browseIdentityFile(): Promise<void> {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        defaultPath: await identityFileDialogDefaultPath(),
      });

      if (typeof selected !== "string") {
        return;
      }

      updateForm(
        "identityFile",
        formatPathForConfig(selected, await homePathForConfigPathShortening(homePath)),
      );
    } catch (error) {
      setMessage({ kind: "error", text: stringifyError(error) });
    }
  }

  /**
   * ファイル選択ダイアログの結果を編集フォームの identity_file 入力へ反映する
   */
  async function browseEditIdentityFile(): Promise<void> {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        defaultPath: await identityFileDialogDefaultPath(),
      });

      if (typeof selected !== "string") {
        return;
      }

      updateEditForm(
        "identityFile",
        formatPathForConfig(selected, await homePathForConfigPathShortening(homePath)),
      );
    } catch (error) {
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    }
  }

  /**
   * ファイル選択ダイアログの結果を複製フォームの identity_file 入力へ反映する
   */
  async function browseDuplicateIdentityFile(): Promise<void> {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        defaultPath: await identityFileDialogDefaultPath(),
      });

      if (typeof selected !== "string") {
        return;
      }

      updateDuplicateForm(
        "identityFile",
        formatPathForConfig(selected, await homePathForConfigPathShortening(homePath)),
      );
    } catch (error) {
      showOperationToast({ kind: "error", summary: stringifyError(error) });
    }
  }

  /**
   * 履歴から選択したワークスペースを未適用入力へ反映する
   */
  function selectWorkspaceFromHistory(workspacePath: string): void {
    updateSettingsDraft("workspacePath", workspacePath);
  }

  /**
   * 設定モーダルの入力を適用してダッシュボードを再読み込みする
   */
  async function applySettings(): Promise<void> {
    if (settingsDraft === null) {
      return;
    }

    const result = await applyPathSelectionToDashboard(settingsDraft);
    if (result !== null) {
      closeSettings();
      if (result.stoppedCount > 0) {
        showOperationToast({
          kind: "success",
          summary: workspaceSwitchSuccessSummary("Workspace を切り替えました", result.stoppedCount),
        });
      }
    }
  }

  /**
   * 追加フォームの変更を反映する
   */
  function updateForm(
    field: keyof TunnelFormState,
    value: TunnelFormState[keyof TunnelFormState],
  ): void {
    setFormFeedback(null);
    setForm((current) => ({ ...current, [field]: value }));
  }

  /**
   * SSH取り込みフォームの変更を反映する
   */
  function updateSshImportForm(field: SshImportFormField, value: string | boolean): void {
    setSshImportFeedback(null);
    setSshImportForm((current) => {
      if (field === "includeImportTag") {
        return { ...current, includeImportTag: Boolean(value) };
      }

      return { ...current, [field]: String(value) };
    });

    if (field === "command") {
      setSshImportDrafts([]);
      setSshImportWarnings([]);
    }
  }

  /**
   * SSH取り込み候補の変更を反映する
   */
  function updateSshImportDraft(
    index: number,
    field: TunnelImportDraftEditableField,
    value: string,
  ): void {
    setSshImportFeedback(null);
    setSshImportDrafts((current) =>
      current.map((draft, draftIndex) =>
        draftIndex === index ? { ...draft, [field]: value } : draft,
      ),
    );
  }

  /**
   * 編集フォームの変更を反映する
   */
  function updateEditForm(
    field: keyof TunnelFormState,
    value: TunnelFormState[keyof TunnelFormState],
  ): void {
    setEditFormFeedback(null);
    setEditForm((current) => ({ ...current, [field]: value }));
  }

  /**
   * 複製フォームの変更を反映する
   */
  function updateDuplicateForm(field: DuplicateTunnelEditableField, value: string): void {
    setDuplicateFormFeedback(null);
    setDuplicateForm((current) => {
      if (field === "scope") {
        if (!isConfigScope(value) || duplicateTarget === null) {
          return current;
        }

        return duplicateFormWithTargetScope(
          current,
          duplicateTarget,
          dashboard?.tunnels ?? [],
          value,
        );
      }

      return { ...current, [field]: value };
    });
  }

  /**
   * 指定トンネルを編集対象として開く
   */
  function openEditTunnel(tunnel: TunnelView): void {
    const layer: ConfigEditLayer = tunnel.source === "local" ? "override" : "shared";
    setEditTarget(tunnel);
    setEditLayer(layer);
    setEditForm(formFromTunnel(tunnel, layer));
    setEditFormFeedback(null);
  }

  /**
   * 編集対象レイヤーを切り替えて対応する初期値を表示する
   */
  function changeEditLayer(layer: ConfigEditLayer): void {
    if (editTarget === null || (editTarget.source === "global" && layer === "override")) {
      return;
    }

    setEditLayer(layer);
    setEditForm(formFromTunnel(editTarget, layer));
    setEditFormFeedback(null);
  }

  /**
   * 指定トンネルを複製対象として開く
   */
  function openDuplicateTunnel(tunnel: TunnelView): void {
    setDuplicateTarget(tunnel);
    setDuplicateForm(duplicateFormFromTunnel(tunnel, dashboard?.tunnels ?? []));
    setDuplicateFormFeedback(null);
  }

  /**
   * トンネル選択状態を切り替える
   */
  function toggleSelection(id: string): void {
    setSelectedIds((current) => toggleId(current, id));
  }

  /**
   * 表示中のトンネルを選択状態へ追加する
   */
  function selectVisibleTunnels(): void {
    setSelectedIds((current) => addSelections(current, filteredTunnelIds));
  }

  /**
   * 表示中のトンネルを選択状態から除外する
   */
  function deselectVisibleTunnels(): void {
    setSelectedIds((current) => removeSelections(current, filteredTunnelIds));
  }

  /**
   * ステータス絞り込みの選択状態を切り替える
   */
  function toggleStatusFilter(status: TunnelStatus): void {
    captureResultScrollPosition();
    setFilters((current) => ({
      ...current,
      statuses: toggleFilterValue(current.statuses, status),
    }));
  }

  /**
   * スコープ絞り込みの選択状態を切り替える
   */
  function toggleScopeFilter(scope: ConfigScope): void {
    captureResultScrollPosition();
    setFilters((current) => ({
      ...current,
      scopes: toggleFilterValue(current.scopes, scope),
    }));
  }

  /**
   * 検索入力値を即時反映し、一覧への適用は遅延させる
   */
  function updateQueryInput(value: string): void {
    captureResultScrollPosition();
    setQueryInput(value);
  }

  /**
   * タグ絞り込みの選択状態を切り替える
   */
  function toggleTagFilter(tag: string): void {
    captureResultScrollPosition();
    setFilters((current) => ({ ...current, tags: toggleTag(current.tags, tag) }));
  }

  /**
   * 一覧の絞り込み条件を初期状態へ戻す
   */
  function resetFilters(): void {
    captureResultScrollPosition();
    setQueryInput(initialFilters.query);
    setFilters((current) => ({
      ...initialFilters,
      statuses: [],
      scopes: [],
      tagMode: current.tagMode,
    }));
  }

  const handleOpenSettings = useStableEvent((): void => {
    openSettings();
  });
  const handleBrowseWorkspaceFromToolbar = useStableEvent((): void => {
    void browseWorkspaceFromToolbar();
  });
  const handleSelectWorkspaceFromToolbar = useStableEvent((workspacePath: string): void => {
    void switchWorkspaceFromToolbar(workspacePath);
  });
  const handleRefreshDashboard = useStableEvent((): void => {
    void refreshDashboard();
  });
  const handleClearSelection = useStableEvent((): void => {
    setSelectedIds(new Set());
  });
  const handleSelectVisibleTunnels = useStableEvent((): void => {
    selectVisibleTunnels();
  });
  const handleDeselectVisibleTunnels = useStableEvent((): void => {
    deselectVisibleTunnels();
  });
  const handleToggleSelection = useStableEvent((id: string): void => {
    toggleSelection(id);
  });
  const handleStartSelected = useStableEvent((): void => {
    void startSelected(selectedIdList, {
      clearSucceededSelections: true,
      showSelectionProgress: true,
    });
  });
  const handleStopSelected = useStableEvent((): void => {
    void stopSelected(selectedIdList, {
      clearSucceededSelections: true,
      showSelectionProgress: true,
    });
  });
  const handleStartTunnel = useStableEvent((id: string): void => {
    void startSelected([id]);
  });
  const handleStopTunnel = useStableEvent((id: string): void => {
    void stopSelected([id]);
  });
  const handleStopTracked = useStableEvent((target: OperationTarget): void => {
    void stopTracked(target);
  });
  const handleToggleFavorite = useStableEvent((tunnel: TunnelView): void => {
    void toggleTunnelFavorite(tunnel);
  });
  const handleToggleAutoRecover = useStableEvent((tunnel: TunnelView): void => {
    void toggleTunnelAutoRecover(tunnel);
  });
  const handleEditTunnel = useStableEvent((tunnel: TunnelView): void => {
    openEditTunnel(tunnel);
  });
  const handleDuplicateTunnel = useStableEvent((tunnel: TunnelView): void => {
    openDuplicateTunnel(tunnel);
  });
  const handleAddTunnel = useStableEvent((): void => {
    setActiveView("add");
  });
  const handleSubmitTunnel = useStableEvent((event: FormEvent<HTMLFormElement>): void => {
    void submitTunnel(event);
  });
  const handleParseSshImportCommand = useStableEvent((event: FormEvent<HTMLFormElement>): void => {
    void parseSshImportCommand(event);
  });
  const handleSubmitImportedTunnels = useStableEvent((): void => {
    void submitImportedTunnels();
  });
  const handleSshImportDraftChange = useStableEvent(
    (index: number, field: TunnelImportDraftEditableField, value: string): void => {
      updateSshImportDraft(index, field, value);
    },
  );
  const handleBrowseIdentityFile = useStableEvent((): void => {
    void browseIdentityFile();
  });
  const handleApplySettings = useStableEvent((): void => {
    void applySettings();
  });
  const handleBrowseWorkspace = useStableEvent((): void => {
    void browseWorkspace();
  });
  const handleBrowseGlobalConfig = useStableEvent((): void => {
    void browseGlobalConfig();
  });
  const handleResetApplicationSettings = useStableEvent((): void => {
    resetApplicationSettingsDraft();
  });
  const handleRemoveWorkspaceHistoryEntry = useStableEvent((workspacePath: string): void => {
    void removeWorkspaceHistoryEntry(workspacePath);
  });
  const handleRefreshVersionStatus = useStableEvent((): void => {
    void loadVersionStatus();
  });
  const handleCopyReleaseUrl = useStableEvent((releaseUrl: string): void => {
    void copyReleaseUrl(releaseUrl);
  });
  const handleRefreshCliIntegration = useStableEvent((): void => {
    void loadCliIntegration();
  });
  const handleInstallCliIntegration = useStableEvent((): void => {
    void runCliIntegrationCommand("install_cli_integration");
  });
  const handleRemoveCliIntegration = useStableEvent((): void => {
    void runCliIntegrationCommand("remove_cli_integration");
  });
  const handleCopyCliIntegrationCommand = useStableEvent((command: string): void => {
    void copyCliIntegrationCommand(command);
  });
  const handleRemoveTunnel = useStableEvent((tunnel: TunnelView): void => {
    void removeTunnel(tunnel);
  });
  const handleSubmitEditedTunnel = useStableEvent((event: FormEvent<HTMLFormElement>): void => {
    void submitEditedTunnel(event);
  });
  const handleChangeEditLayer = useStableEvent((layer: ConfigEditLayer): void => {
    changeEditLayer(layer);
  });
  const handleRemoveTunnelOverride = useStableEvent((tunnel: TunnelView): void => {
    void removeTunnelOverride(tunnel);
  });
  const handleBrowseEditIdentityFile = useStableEvent((): void => {
    void browseEditIdentityFile();
  });
  const handleSubmitDuplicatedTunnel = useStableEvent((event: FormEvent<HTMLFormElement>): void => {
    void submitDuplicatedTunnel(event);
  });
  const handleBrowseDuplicateIdentityFile = useStableEvent((): void => {
    void browseDuplicateIdentityFile();
  });
  const handleQueryInputChange = useStableEvent((value: string): void => {
    updateQueryInput(value);
  });
  const handleFilterChange: TunnelOperationsPanelProps["onFilterChange"] = useStableEvent(
    (field: keyof TunnelFilters, value: TunnelFilters[keyof TunnelFilters]): void => {
      captureResultScrollPosition();
      setFilters((current) => ({ ...current, [field]: value }));
    },
  );
  const handleToggleStatusFilter = useStableEvent((status: TunnelStatus): void => {
    toggleStatusFilter(status);
  });
  const handleToggleScopeFilter = useStableEvent((scope: ConfigScope): void => {
    toggleScopeFilter(scope);
  });
  const handleToggleTagFilter = useStableEvent((tag: string): void => {
    toggleTagFilter(tag);
  });
  const handleResetFilters = useStableEvent((): void => {
    resetFilters();
  });

  return (
    <main className="min-h-screen overflow-x-hidden bg-muted/45 text-foreground">
      <div className="flex min-h-screen min-w-0 flex-col">
        <AppHeader
          stats={stats}
          paths={paths}
          homePath={homePath}
          activeView={activeView}
          isBusy={isBusy}
          onViewChange={setActiveView}
          onOpenSettings={handleOpenSettings}
          onBrowseWorkspace={handleBrowseWorkspaceFromToolbar}
          onSelectWorkspace={handleSelectWorkspaceFromToolbar}
          onRefresh={handleRefreshDashboard}
        />

        <div className="mx-auto flex min-w-0 w-full max-w-[96rem] flex-1 flex-col gap-3 px-3 py-3 sm:px-4 lg:px-5">
          <MessagePanel message={message} />

          {activeView === "dashboard" ? (
            <DashboardView
              dashboard={dashboard}
              hasCompletedInitialLoad={hasCompletedInitialLoad}
              filteredTunnels={filteredTunnels}
              hasActiveFilters={hasActiveFilters}
              homePath={homePath}
              selectedIds={selectedIds}
              selectedCount={selectedIdList.length}
              selectedVisibleCount={selectedVisibleCount}
              selectableVisibleCount={selectableVisibleCount}
              availableTags={availableTags}
              operationProgress={operationProgress}
              runtimeNowUnixSeconds={runtimeNowUnixSeconds}
              favoriteUpdatingIds={favoriteUpdatingIds}
              isBusy={isBusy}
              queryInput={queryInput}
              searchInputRef={searchInputRef}
              filters={filters}
              displayMode={tunnelDisplayMode}
              autoRecoverUpdatingIds={autoRecoverUpdatingIds}
              onQueryInputChange={handleQueryInputChange}
              onFilterChange={handleFilterChange}
              onToggleStatusFilter={handleToggleStatusFilter}
              onToggleScopeFilter={handleToggleScopeFilter}
              onToggleTag={handleToggleTagFilter}
              onResetFilters={handleResetFilters}
              onDisplayModeChange={setTunnelDisplayMode}
              onClearSelection={handleClearSelection}
              onSelectVisible={handleSelectVisibleTunnels}
              onDeselectVisible={handleDeselectVisibleTunnels}
              onToggleSelection={handleToggleSelection}
              onStartSelected={handleStartSelected}
              onStopSelected={handleStopSelected}
              onStartTunnel={handleStartTunnel}
              onStopTunnel={handleStopTunnel}
              onStartTracked={handleStartTunnel}
              onStopTracked={handleStopTracked}
              onToggleFavorite={handleToggleFavorite}
              onToggleAutoRecover={handleToggleAutoRecover}
              onEditTunnel={handleEditTunnel}
              onDuplicateTunnel={handleDuplicateTunnel}
              onRemoveTunnel={setDeleteTarget}
              onAddTunnel={handleAddTunnel}
            />
          ) : activeView === "add" ? (
            <AddTunnelView
              mode={addTunnelMode}
              form={form}
              feedback={formFeedback}
              sshImportForm={sshImportForm}
              sshImportDrafts={sshImportDrafts}
              sshImportWarnings={sshImportWarnings}
              sshImportFeedback={sshImportFeedback}
              canUseLocal={paths.workspacePath.trim().length > 0}
              isBusy={isBusy}
              onModeChange={setAddTunnelMode}
              onChange={updateForm}
              onSubmit={handleSubmitTunnel}
              onSshImportFormChange={updateSshImportForm}
              onSshImportDraftChange={handleSshImportDraftChange}
              onParseSshImportCommand={handleParseSshImportCommand}
              onSubmitImportedTunnels={handleSubmitImportedTunnels}
              onOpenSettings={handleOpenSettings}
              onBrowseIdentityFile={handleBrowseIdentityFile}
            />
          ) : null}
        </div>
      </div>
      <SettingsModal
        isOpen={settingsDraft !== null}
        paths={settingsDraft ?? paths}
        versionStatus={versionStatus}
        cliIntegration={cliIntegration}
        homePath={homePath}
        isBusy={isBusy}
        isVersionStatusBusy={isVersionStatusBusy}
        isCliIntegrationBusy={isCliIntegrationBusy}
        onCancel={closeSettings}
        onApply={handleApplySettings}
        onChange={updateSettingsDraft}
        onBrowseWorkspace={handleBrowseWorkspace}
        onBrowseGlobalConfig={handleBrowseGlobalConfig}
        onResetApplicationSettings={handleResetApplicationSettings}
        onSelectWorkspace={selectWorkspaceFromHistory}
        onRemoveWorkspace={handleRemoveWorkspaceHistoryEntry}
        onRefreshVersionStatus={handleRefreshVersionStatus}
        onCopyReleaseUrl={handleCopyReleaseUrl}
        onRefreshCliIntegration={handleRefreshCliIntegration}
        onInstallCliIntegration={handleInstallCliIntegration}
        onRemoveCliIntegration={handleRemoveCliIntegration}
        onCopyCliIntegrationCommand={handleCopyCliIntegrationCommand}
      />
      <ConfirmRemoveModal
        tunnel={deleteTarget}
        isBusy={isBusy}
        onCancel={() => setDeleteTarget(null)}
        onConfirm={handleRemoveTunnel}
      />
      <EditTunnelModal
        tunnel={editTarget}
        layer={editLayer}
        form={editForm}
        localOverridePath={paths.localOverrideConfigPath}
        homePath={homePath}
        feedback={editFormFeedback}
        isBusy={isBusy}
        onChange={updateEditForm}
        onLayerChange={handleChangeEditLayer}
        onRemoveOverride={handleRemoveTunnelOverride}
        onCancel={() => {
          setEditTarget(null);
          setEditLayer("override");
          setEditFormFeedback(null);
        }}
        onSubmit={handleSubmitEditedTunnel}
        onBrowseIdentityFile={handleBrowseEditIdentityFile}
      />
      <DuplicateTunnelModal
        tunnel={duplicateTarget}
        form={duplicateForm}
        paths={paths}
        homePath={homePath}
        feedback={duplicateFormFeedback}
        canUseLocal={paths.workspacePath.trim().length > 0}
        isBusy={isBusy}
        onChange={updateDuplicateForm}
        onOpenSettings={handleOpenSettings}
        onCancel={() => {
          setDuplicateTarget(null);
          setDuplicateForm(initialDuplicateForm);
          setDuplicateFormFeedback(null);
        }}
        onSubmit={handleSubmitDuplicatedTunnel}
        onBrowseIdentityFile={handleBrowseDuplicateIdentityFile}
      />
      <ToastViewport
        toasts={operationToastState.toasts}
        onDismiss={dismissOperationToast}
        onExited={removeOperationToast}
      />
    </main>
  );
}

interface DashboardStats {
  configured: number;
  running: number;
  stale: number;
}

interface AppHeaderProps {
  stats: DashboardStats;
  paths: WorkspaceSelection;
  homePath: string | null;
  activeView: AppView;
  isBusy: boolean;
  onViewChange: (view: AppView) => void;
  onOpenSettings: () => void;
  onBrowseWorkspace: () => void;
  onSelectWorkspace: (workspacePath: string) => void;
  onRefresh: () => void;
}

/**
 * アプリ全体の操作状況と再読み込み導線を表示する
 */
const AppHeader = memo(function AppHeader({
  stats,
  paths,
  homePath,
  activeView,
  isBusy,
  onViewChange,
  onOpenSettings,
  onBrowseWorkspace,
  onSelectWorkspace,
  onRefresh,
}: AppHeaderProps): ReactElement {
  return (
    <header className="sticky top-0 z-30 border-b border-border bg-card/90 backdrop-blur supports-[backdrop-filter]:bg-card/80">
      <div className="mx-auto grid min-w-0 w-full max-w-[96rem] gap-2 px-3 py-2 sm:px-4 lg:grid-cols-[minmax(0,1fr)_auto] lg:items-center lg:px-5">
        <div className="flex min-w-0 flex-col gap-2 md:flex-row md:items-center">
          <div className="flex min-w-0 items-center gap-2">
            <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-primary text-primary-foreground shadow-sm">
              <Server size={17} />
            </span>
            <div className="min-w-0">
              <div className="truncate text-sm leading-5 font-semibold">Fwd Deck</div>
              <div className="truncate text-[0.7rem] leading-4 text-muted-foreground">
                Port Forwarding Deck
              </div>
            </div>
          </div>
          <WorkspacePill
            paths={paths}
            homePath={homePath}
            isBusy={isBusy}
            onOpenSettings={onOpenSettings}
            onBrowseWorkspace={onBrowseWorkspace}
            onSelectWorkspace={onSelectWorkspace}
          />
        </div>

        <div className="flex min-w-0 flex-col gap-2 md:flex-row md:flex-wrap md:items-center md:justify-end">
          <nav className="grid w-full grid-cols-2 gap-0.5 rounded-lg border border-border bg-muted p-0.5 md:w-72">
            <HeroButton
              type="button"
              variant={activeView === "dashboard" ? "primary" : "ghost"}
              size="sm"
              fullWidth
              onPress={() => onViewChange("dashboard")}
              className="min-w-0 justify-center"
            >
              <ListFilter size={15} />
              Dashboard
            </HeroButton>
            <HeroButton
              type="button"
              variant={activeView === "add" ? "primary" : "ghost"}
              size="sm"
              fullWidth
              onPress={() => onViewChange("add")}
              className="min-w-0 justify-center"
            >
              <CirclePlus size={15} />
              Add tunnel
            </HeroButton>
          </nav>

          <div className="grid min-w-0 grid-cols-[repeat(3,minmax(0,1fr))_auto_auto] gap-1 md:flex md:flex-wrap md:items-center md:justify-end">
            <StatusMetric label="Configured" value={stats.configured} icon={<Gauge size={15} />} />
            <StatusMetric
              label="Running"
              value={stats.running}
              tone="success"
              icon={<Activity size={15} />}
            />
            <StatusMetric
              label="Stale"
              value={stats.stale}
              tone="warning"
              icon={<Clock3 size={15} />}
            />
            <HeroButton
              type="button"
              variant="outline"
              size="sm"
              isIconOnly
              onPress={onOpenSettings}
              aria-label="Settings"
            >
              <Settings2 size={15} />
            </HeroButton>
            <HeroButton
              type="button"
              variant="outline"
              size="sm"
              isIconOnly
              onPress={onRefresh}
              isDisabled={isBusy}
              aria-label="再読み込み"
            >
              {isBusy ? <Loader2 className="animate-spin" size={15} /> : <RefreshCw size={15} />}
            </HeroButton>
          </div>
        </div>
      </div>
    </header>
  );
});

interface WorkspacePillProps {
  paths: WorkspaceSelection;
  homePath: string | null;
  isBusy: boolean;
  onOpenSettings: () => void;
  onBrowseWorkspace: () => void;
  onSelectWorkspace: (workspacePath: string) => void;
}

/**
 * 現在の作業対象ワークスペースをヘッダー内へ表示する
 */
function WorkspacePill({
  paths,
  homePath,
  isBusy,
  onOpenSettings,
  onBrowseWorkspace,
  onSelectWorkspace,
}: WorkspacePillProps): ReactElement {
  const workspacePath = paths.workspacePath.trim();
  const workspaceDisplayPath = formatPathForDisplay(workspacePath, homePath);
  const hasWorkspace = workspacePath.length > 0;
  const recentWorkspaces = paths.workspaceHistory.filter(
    (historyPath) => historyPath.trim() !== "",
  );

  return (
    <div
      className={`grid h-8 min-w-0 grid-cols-[auto_minmax(0,1fr)_auto_auto] items-center gap-1.5 rounded-lg border px-2 shadow-sm md:w-[24rem] ${
        hasWorkspace ? "border-border bg-card/90" : "border-warning/25 bg-card"
      }`}
    >
      <span
        className={`flex size-5 items-center justify-center rounded-sm ${
          hasWorkspace ? "text-foreground/70" : "text-warning"
        }`}
      >
        <FolderOpen size={14} />
      </span>
      <div className="min-w-0">
        <div className="sr-only">Workspace</div>
        <div
          className={`truncate font-mono text-xs ${hasWorkspace ? "text-foreground/85" : "text-warning"}`}
          title={workspacePath || "Not selected"}
        >
          {workspaceDisplayPath || "Not selected"}
        </div>
      </div>
      <Dropdown modal={false}>
        <Dropdown.Trigger
          type="button"
          className="size-7 rounded-sm"
          isDisabled={isBusy}
          aria-label="ワークスペースを切り替え"
        >
          <ChevronDown size={15} />
        </Dropdown.Trigger>
        <Dropdown.Popover placement="bottom end" className="w-[min(24rem,calc(100vw-2rem))]">
          <Dropdown.Menu
            onAction={(key) => {
              if (key === "__browse") {
                onBrowseWorkspace();
                return;
              }

              onSelectWorkspace(String(key));
            }}
          >
            <Dropdown.Item id="__browse" textValue="Browse workspace">
              <FolderOpen size={14} />
              <HeroLabel>Browse workspace...</HeroLabel>
            </Dropdown.Item>
            {recentWorkspaces.length > 0 ? (
              recentWorkspaces.map((historyPath) => (
                <Dropdown.Item
                  id={historyPath}
                  key={historyPath}
                  isDisabled={historyPath === workspacePath}
                  textValue={historyPath}
                >
                  <HeroLabel className="max-w-full truncate font-mono text-xs">
                    {formatPathForDisplay(historyPath, homePath)}
                  </HeroLabel>
                </Dropdown.Item>
              ))
            ) : (
              <Dropdown.Item id="__empty" isDisabled textValue="No recent workspaces">
                <HeroLabel>No recent workspaces</HeroLabel>
              </Dropdown.Item>
            )}
          </Dropdown.Menu>
        </Dropdown.Popover>
      </Dropdown>
      <HeroButton
        type="button"
        variant="ghost"
        size="sm"
        isIconOnly
        className="size-7 rounded-sm"
        onPress={onOpenSettings}
        isDisabled={isBusy}
        aria-label="ワークスペース設定"
      >
        <Settings2 size={15} />
      </HeroButton>
    </div>
  );
}

interface StatusMetricProps {
  label: string;
  value: number;
  icon: ReactNode;
  tone?: "success" | "warning";
}

/**
 * 上部の集計値を表示する
 */
function StatusMetric({ label, value, icon, tone }: StatusMetricProps): ReactElement {
  const textColor = tone === "success" ? "text-success" : tone === "warning" ? "text-warning" : "";

  return (
    <div className="flex h-8 min-w-0 items-center gap-1.5 rounded-lg border border-border bg-card/90 px-2 text-xs shadow-sm">
      <div className="flex min-w-0 items-center gap-1.5 text-muted-foreground">
        <span className={textColor}>{icon}</span>
        <span className="truncate">{label}</span>
      </div>
      <div className={`shrink-0 font-semibold tabular-nums ${textColor}`}>{value}</div>
    </div>
  );
}

interface IconButtonProps {
  label: string;
  variant?: HeroButtonVariant;
  size?: HeroButtonSize;
  className?: string;
  disabled?: boolean;
  children: ReactNode;
  onPress: () => void;
}

/**
 * Tooltip 付きアイコンボタンを表示する
 */
function IconButton({
  label,
  variant = "ghost",
  size = "sm",
  className,
  disabled = false,
  children,
  onPress,
}: IconButtonProps): ReactElement {
  return (
    <Tooltip>
      <HeroButton
        type="button"
        variant={variant}
        size={size}
        isIconOnly
        className={className}
        onPress={onPress}
        isDisabled={disabled}
        aria-label={label}
      >
        {children}
      </HeroButton>
      <Tooltip.Content placement="left" showArrow>
        {label}
      </Tooltip.Content>
    </Tooltip>
  );
}

interface FavoriteButtonProps {
  isFavorite: boolean;
  className?: string;
  disabled: boolean;
  onPress: () => void;
}

/**
 * お気に入り状態を切り替えるアイコンボタンを表示する
 */
function FavoriteButton({
  isFavorite,
  className,
  disabled,
  onPress,
}: FavoriteButtonProps): ReactElement {
  const label = isFavorite ? "お気に入りから解除" : "お気に入りに追加";
  const iconClassName = isFavorite ? "fill-current text-warning" : "fill-transparent";

  return (
    <IconButton
      label={label}
      variant="ghost"
      className={className}
      onPress={onPress}
      disabled={disabled}
    >
      <Star className={iconClassName} size={14} />
    </IconButton>
  );
}

interface SelectionCheckboxProps {
  label: string;
  isSelected: boolean;
  isIndeterminate?: boolean;
  isDisabled?: boolean;
  onChange: () => void;
  className?: string;
}

/**
 * 一覧選択用のチェックボックスを表示する
 */
function SelectionCheckbox({
  label,
  isSelected,
  isIndeterminate = false,
  isDisabled = false,
  onChange,
  className,
}: SelectionCheckboxProps): ReactElement {
  return (
    <Checkbox
      aria-label={label}
      className={className}
      isDisabled={isDisabled}
      isSelected={isIndeterminate ? "indeterminate" : isSelected}
      onChange={onChange}
    >
      <Checkbox.Control>
        <Checkbox.Indicator />
      </Checkbox.Control>
    </Checkbox>
  );
}

/**
 * 有効化された要素の表示高さを監視する
 */
function useMeasuredElementHeight<T extends HTMLElement>(
  isEnabled: boolean,
): [RefObject<T | null>, number] {
  const elementRef = useRef<T | null>(null);
  const [height, setHeight] = useState<number>(0);

  useEffect(() => {
    if (!isEnabled || elementRef.current === null) {
      setHeight(0);
      return;
    }

    const element = elementRef.current;
    const updateHeight = (): void => {
      const nextHeight = Math.ceil(element.getBoundingClientRect().height);
      setHeight((current) => (current === nextHeight ? current : nextHeight));
    };

    updateHeight();

    const resizeObserver = new ResizeObserver(updateHeight);
    resizeObserver.observe(element);
    window.addEventListener("resize", updateHeight);

    return () => {
      resizeObserver.disconnect();
      window.removeEventListener("resize", updateHeight);
    };
  }, [isEnabled]);

  return [elementRef, height];
}

/**
 * 現在のビューポートスクロール位置を記録する
 */
function createViewportScrollSnapshot(): ViewportScrollSnapshot {
  return {
    left: window.scrollX,
    top: window.scrollY,
  };
}

/**
 * 記録済みのビューポートスクロール位置へ復元する
 */
function restoreViewportScroll(snapshot: ViewportScrollSnapshot): void {
  window.scrollTo(snapshot.left, Math.min(snapshot.top, maximumViewportScrollTop()));
}

/**
 * 現在のドキュメントで指定可能な最大スクロール位置を算出する
 */
function maximumViewportScrollTop(): number {
  const scrollHeight = Math.max(document.documentElement.scrollHeight, document.body.scrollHeight);

  return Math.max(0, scrollHeight - window.innerHeight);
}

interface DashboardViewProps {
  dashboard: DashboardState | null;
  hasCompletedInitialLoad: boolean;
  filteredTunnels: readonly TunnelView[];
  hasActiveFilters: boolean;
  homePath: string | null;
  selectedIds: Set<string>;
  selectedCount: number;
  selectedVisibleCount: number;
  selectableVisibleCount: number;
  availableTags: string[];
  operationProgress: OperationProgress | null;
  runtimeNowUnixSeconds: number;
  favoriteUpdatingIds: Set<string>;
  queryInput: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  filters: TunnelFilters;
  displayMode: TunnelDisplayMode;
  autoRecoverUpdatingIds: Set<string>;
  isBusy: boolean;
  onQueryInputChange: (value: string) => void;
  onFilterChange: <K extends keyof TunnelFilters>(field: K, value: TunnelFilters[K]) => void;
  onToggleStatusFilter: (status: TunnelStatus) => void;
  onToggleScopeFilter: (scope: ConfigScope) => void;
  onToggleTag: (tag: string) => void;
  onResetFilters: () => void;
  onDisplayModeChange: (mode: TunnelDisplayMode) => void;
  onClearSelection: () => void;
  onSelectVisible: () => void;
  onDeselectVisible: () => void;
  onToggleSelection: (id: string) => void;
  onStartSelected: () => void;
  onStopSelected: () => void;
  onStartTunnel: (id: string) => void;
  onStopTunnel: (id: string) => void;
  onStartTracked: (id: string) => void;
  onStopTracked: (target: OperationTarget) => void;
  onToggleFavorite: (tunnel: TunnelView) => void;
  onToggleAutoRecover: (tunnel: TunnelView) => void;
  onEditTunnel: (tunnel: TunnelView) => void;
  onDuplicateTunnel: (tunnel: TunnelView) => void;
  onRemoveTunnel: (tunnel: TunnelView) => void;
  onAddTunnel: () => void;
}

/**
 * 運用対象の一覧と実行操作を表示する
 */
const DashboardView = memo(function DashboardView({
  dashboard,
  hasCompletedInitialLoad,
  filteredTunnels,
  hasActiveFilters,
  homePath,
  selectedIds,
  selectedCount,
  selectedVisibleCount,
  selectableVisibleCount,
  availableTags,
  operationProgress,
  runtimeNowUnixSeconds,
  favoriteUpdatingIds,
  queryInput,
  searchInputRef,
  filters,
  displayMode,
  autoRecoverUpdatingIds,
  isBusy,
  onQueryInputChange,
  onFilterChange,
  onToggleStatusFilter,
  onToggleScopeFilter,
  onToggleTag,
  onResetFilters,
  onDisplayModeChange,
  onClearSelection,
  onSelectVisible,
  onDeselectVisible,
  onToggleSelection,
  onStartSelected,
  onStopSelected,
  onStartTunnel,
  onStopTunnel,
  onStartTracked,
  onStopTracked,
  onToggleFavorite,
  onToggleAutoRecover,
  onEditTunnel,
  onDuplicateTunnel,
  onRemoveTunnel,
  onAddTunnel,
}: DashboardViewProps): ReactElement {
  const [isTrackedPanelCollapsed, setIsTrackedPanelCollapsed] = useState<boolean>(true);
  const hasTrackedRuntime = (dashboard?.trackedTunnels.length ?? 0) > 0;
  const shouldShowTrackedPanel =
    (dashboard?.paths.showTrackedRuntimeBar ?? true) && hasTrackedRuntime;
  const hasSelection = selectedCount > 0;
  const shouldShowSelectionActionBar = hasSelection || selectableVisibleCount > 0;
  const [selectionBarRef, selectionBarHeight] = useMeasuredElementHeight<HTMLDivElement>(
    shouldShowSelectionActionBar,
  );
  const [trackedPanelRef, trackedPanelHeight] =
    useMeasuredElementHeight<HTMLDivElement>(shouldShowTrackedPanel);
  const bottomPaddingPixels = dashboardBottomPaddingPixels(trackedPanelHeight, selectionBarHeight);

  return (
    <section className="flex min-w-0 flex-col gap-3" style={{ paddingBottom: bottomPaddingPixels }}>
      <ValidationPanel dashboard={dashboard} />
      <TunnelOperationsPanel
        totalCount={dashboard?.tunnels.length ?? 0}
        visibleCount={filteredTunnels.length}
        availableTags={availableTags}
        queryInput={queryInput}
        searchInputRef={searchInputRef}
        filters={filters}
        displayMode={displayMode}
        hasActiveFilters={hasActiveFilters}
        onQueryInputChange={onQueryInputChange}
        onFilterChange={onFilterChange}
        onToggleStatusFilter={onToggleStatusFilter}
        onToggleScopeFilter={onToggleScopeFilter}
        onToggleTag={onToggleTag}
        onResetFilters={onResetFilters}
        onDisplayModeChange={onDisplayModeChange}
      />
      <TunnelDeck
        dashboard={dashboard}
        hasCompletedInitialLoad={hasCompletedInitialLoad}
        tunnels={filteredTunnels}
        filters={filters}
        displayMode={displayMode}
        hasActiveFilters={hasActiveFilters}
        homePath={homePath}
        selectedIds={selectedIds}
        selectedVisibleCount={selectedVisibleCount}
        selectableVisibleCount={selectableVisibleCount}
        runtimeNowUnixSeconds={runtimeNowUnixSeconds}
        favoriteUpdatingIds={favoriteUpdatingIds}
        autoRecoverUpdatingIds={autoRecoverUpdatingIds}
        isBusy={isBusy}
        onSelectVisible={onSelectVisible}
        onDeselectVisible={onDeselectVisible}
        onToggle={onToggleSelection}
        onStart={onStartTunnel}
        onStop={onStopTunnel}
        onToggleFavorite={onToggleFavorite}
        onToggleAutoRecover={onToggleAutoRecover}
        onEdit={onEditTunnel}
        onDuplicate={onDuplicateTunnel}
        onRemove={onRemoveTunnel}
        onAddTunnel={onAddTunnel}
        onResetFilters={onResetFilters}
      />
      <FloatingPanelStack>
        {shouldShowTrackedPanel ? (
          <TrackedPanel
            dashboard={dashboard}
            runtimeNowUnixSeconds={runtimeNowUnixSeconds}
            isCollapsed={isTrackedPanelCollapsed}
            panelRef={trackedPanelRef}
            isBusy={isBusy}
            onToggleCollapsed={() => setIsTrackedPanelCollapsed((current) => !current)}
            onStart={onStartTracked}
            onStop={onStopTracked}
          />
        ) : null}
        <SelectionActionBar
          isVisible={shouldShowSelectionActionBar}
          selectedCount={selectedCount}
          visibleCount={selectableVisibleCount}
          selectedVisibleCount={selectedVisibleCount}
          panelRef={selectionBarRef}
          operationProgress={operationProgress}
          isBusy={isBusy}
          onSelectVisible={onSelectVisible}
          onDeselectVisible={onDeselectVisible}
          onStart={onStartSelected}
          onStop={onStopSelected}
          onClear={onClearSelection}
        />
      </FloatingPanelStack>
    </section>
  );
});

interface AddTunnelViewProps {
  mode: AddTunnelMode;
  form: TunnelFormState;
  feedback: AppMessage | null;
  sshImportForm: SshImportFormState;
  sshImportDrafts: TunnelImportDraft[];
  sshImportWarnings: SshImportWarningView[];
  sshImportFeedback: AppMessage | null;
  canUseLocal: boolean;
  isBusy: boolean;
  onModeChange: (mode: AddTunnelMode) => void;
  onChange: (field: keyof TunnelFormState, value: TunnelFormState[keyof TunnelFormState]) => void;
  onSubmit: (event: FormEvent<HTMLFormElement>) => void;
  onSshImportFormChange: (field: SshImportFormField, value: string | boolean) => void;
  onSshImportDraftChange: (
    index: number,
    field: TunnelImportDraftEditableField,
    value: string,
  ) => void;
  onParseSshImportCommand: (event: FormEvent<HTMLFormElement>) => void;
  onSubmitImportedTunnels: () => void;
  onOpenSettings: () => void;
  onBrowseIdentityFile: () => void;
}

/**
 * トンネル追加専用の入力画面を表示する
 */
function AddTunnelView({
  mode,
  form,
  feedback,
  sshImportForm,
  sshImportDrafts,
  sshImportWarnings,
  sshImportFeedback,
  canUseLocal,
  isBusy,
  onModeChange,
  onChange,
  onSubmit,
  onSshImportFormChange,
  onSshImportDraftChange,
  onParseSshImportCommand,
  onSubmitImportedTunnels,
  onOpenSettings,
  onBrowseIdentityFile,
}: AddTunnelViewProps): ReactElement {
  return (
    <section className="mx-auto flex w-full max-w-6xl flex-col gap-3">
      <div className="grid w-full grid-cols-2 gap-0.5 self-start rounded-lg border border-border bg-muted p-0.5 sm:w-80">
        <HeroButton
          type="button"
          variant={mode === "manual" ? "primary" : "ghost"}
          size="sm"
          fullWidth
          onPress={() => onModeChange("manual")}
          className="justify-center"
        >
          <Pencil size={14} />
          Manual
        </HeroButton>
        <HeroButton
          type="button"
          variant={mode === "ssh-command" ? "primary" : "ghost"}
          size="sm"
          fullWidth
          onPress={() => onModeChange("ssh-command")}
          className="justify-center"
        >
          <Terminal size={14} />
          SSH command
        </HeroButton>
      </div>

      {mode === "manual" ? (
        <TunnelForm
          form={form}
          feedback={feedback}
          canUseLocal={canUseLocal}
          isBusy={isBusy}
          onChange={onChange}
          onSubmit={onSubmit}
          onOpenSettings={onOpenSettings}
          onBrowseIdentityFile={onBrowseIdentityFile}
        />
      ) : (
        <SshImportForm
          form={sshImportForm}
          drafts={sshImportDrafts}
          warnings={sshImportWarnings}
          feedback={sshImportFeedback}
          canUseLocal={canUseLocal}
          isBusy={isBusy}
          onFormChange={onSshImportFormChange}
          onDraftChange={onSshImportDraftChange}
          onParse={onParseSshImportCommand}
          onSubmit={onSubmitImportedTunnels}
          onOpenSettings={onOpenSettings}
        />
      )}
    </section>
  );
}

interface SshImportFormProps {
  form: SshImportFormState;
  drafts: TunnelImportDraft[];
  warnings: SshImportWarningView[];
  feedback: AppMessage | null;
  canUseLocal: boolean;
  isBusy: boolean;
  onFormChange: (field: SshImportFormField, value: string | boolean) => void;
  onDraftChange: (index: number, field: TunnelImportDraftEditableField, value: string) => void;
  onParse: (event: FormEvent<HTMLFormElement>) => void;
  onSubmit: () => void;
  onOpenSettings: () => void;
}

/**
 * SSHコマンド取り込みフォームを表示する
 */
function SshImportForm({
  form,
  drafts,
  warnings,
  feedback,
  canUseLocal,
  isBusy,
  onFormChange,
  onDraftChange,
  onParse,
  onSubmit,
  onOpenSettings,
}: SshImportFormProps): ReactElement {
  const localUnavailable = !canUseLocal;

  return (
    <form
      className="overflow-hidden rounded-xl border border-border bg-card shadow-sm"
      onSubmit={onParse}
    >
      <div className="flex flex-col gap-3 border-b border-border px-4 py-3 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex items-center gap-2">
          <Terminal className="text-foreground/70" size={16} />
          <h2 className="text-sm font-semibold">Import SSH command</h2>
        </div>

        <div className="grid w-full grid-cols-2 gap-0.5 rounded-lg border border-border bg-muted p-0.5 sm:w-72">
          <HeroButton
            type="button"
            variant={form.scope === "local" ? "primary" : "ghost"}
            size="sm"
            fullWidth
            onPress={() => onFormChange("scope", "local")}
            isDisabled={localUnavailable}
            className="justify-center"
          >
            Local
          </HeroButton>
          <HeroButton
            type="button"
            variant={form.scope === "global" ? "primary" : "ghost"}
            size="sm"
            fullWidth
            onPress={() => onFormChange("scope", "global")}
            className="justify-center"
          >
            Global
          </HeroButton>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-4 bg-muted/25 p-4">
        {localUnavailable && form.scope === "local" ? (
          <AlertMessage kind="warning">
            <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <span>local 設定に追加するには Settings でワークスペースを選択してください。</span>
              <HeroButton
                type="button"
                variant="outline"
                size="sm"
                onPress={onOpenSettings}
                isDisabled={isBusy}
              >
                <Settings2 size={13} />
                Settings
              </HeroButton>
            </div>
          </AlertMessage>
        ) : null}

        <FormFeedback feedback={feedback} />

        <section className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_16rem]">
          <TextAreaField
            label="SSH command"
            value={form.command}
            onChange={(value) => onFormChange("command", value)}
            placeholder="ssh -N -L 15432:db.example.com:5432 ec2-user@bastion.example.com"
            required
          />
          <div className="flex flex-col gap-3 lg:pt-5">
            <Checkbox
              className="items-center gap-3 rounded-lg border border-border bg-card px-3 py-2.5"
              isSelected={form.includeImportTag}
              onChange={(checked) => onFormChange("includeImportTag", checked)}
            >
              <Checkbox.Control>
                <Checkbox.Indicator />
              </Checkbox.Control>
              <Checkbox.Content className="min-w-0">
                <span className="block text-xs font-semibold">Add imported tag</span>
              </Checkbox.Content>
            </Checkbox>
            <TextField
              label="Additional tags"
              value={form.tags}
              onChange={(value) => onFormChange("tags", value)}
              placeholder="dev,project-a"
            />
          </div>
        </section>

        {warnings.length > 0 ? (
          <AlertMessage kind="warning">
            <div className="flex flex-col gap-1">
              {warnings.map((warning, index) => (
                <span className="[overflow-wrap:anywhere]" key={`${warning.option}-${index}`}>
                  {warning.option}: {warning.message}
                </span>
              ))}
            </div>
          </AlertMessage>
        ) : null}

        {drafts.length > 0 ? (
          <section className="flex flex-col gap-3">
            <h3 className="text-xs font-medium text-muted-foreground">Import preview</h3>
            <div className="grid gap-3">
              {drafts.map((draft, index) => (
                <SshImportDraftEditor
                  key={index}
                  index={index}
                  draft={draft}
                  onChange={onDraftChange}
                />
              ))}
            </div>
          </section>
        ) : null}
      </div>

      <div className="flex flex-col gap-2 border-t border-border px-4 py-3 sm:flex-row sm:justify-end">
        <HeroButton type="submit" variant="outline" size="sm" isDisabled={isBusy}>
          <Search size={15} />
          Parse
        </HeroButton>
        <HeroButton
          type="button"
          variant="primary"
          size="sm"
          onPress={onSubmit}
          isDisabled={isBusy || drafts.length === 0 || (localUnavailable && form.scope === "local")}
        >
          <CirclePlus size={16} />
          Add all
        </HeroButton>
      </div>
    </form>
  );
}

interface SshImportDraftEditorProps {
  index: number;
  draft: TunnelImportDraft;
  onChange: (index: number, field: TunnelImportDraftEditableField, value: string) => void;
}

/**
 * SSHコマンド取り込み候補の編集欄を表示する
 */
const SshImportDraftEditor = memo(function SshImportDraftEditor({
  index,
  draft,
  onChange,
}: SshImportDraftEditorProps): ReactElement {
  return (
    <div className="rounded-lg border border-border bg-card p-3">
      <div className="mb-3 flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-muted-foreground">Tunnel {index + 1}</span>
        <Chip size="sm" variant="soft">
          {draft.localPort || "local port"}
        </Chip>
      </div>
      <div className="grid grid-cols-1 gap-3 xl:grid-cols-3">
        <section className="flex flex-col gap-3">
          <TextField
            label="Name"
            value={draft.id}
            onChange={(value) => onChange(index, "id", value)}
            required
          />
          <TextField
            label="Description"
            value={draft.description}
            onChange={(value) => onChange(index, "description", value)}
          />
          <TextField
            label="Tags"
            value={draft.tags}
            onChange={(value) => onChange(index, "tags", value)}
            placeholder="imported,dev"
          />
        </section>

        <section className="flex flex-col gap-3 border-t border-border pt-3 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-3">
          <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
            <TextField
              label="Local host"
              value={draft.localHost}
              onChange={(value) => onChange(index, "localHost", value)}
              required
            />
            <TextField
              label="Local port"
              value={draft.localPort}
              onChange={(value) => onChange(index, "localPort", value)}
              inputMode="numeric"
              required
            />
          </div>
          <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
            <TextField
              label="Remote host"
              value={draft.remoteHost}
              onChange={(value) => onChange(index, "remoteHost", value)}
              required
            />
            <TextField
              label="Remote port"
              value={draft.remotePort}
              onChange={(value) => onChange(index, "remotePort", value)}
              inputMode="numeric"
              required
            />
          </div>
        </section>

        <section className="flex flex-col gap-3 border-t border-border pt-3 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-3">
          <TextField
            label="SSH user"
            value={draft.sshUser}
            onChange={(value) => onChange(index, "sshUser", value)}
            required
          />
          <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
            <TextField
              label="SSH host"
              value={draft.sshHost}
              onChange={(value) => onChange(index, "sshHost", value)}
              required
            />
            <TextField
              label="SSH port"
              value={draft.sshPort}
              onChange={(value) => onChange(index, "sshPort", value)}
              inputMode="numeric"
            />
          </div>
          <TextField
            label="Identity file"
            value={draft.identityFile}
            onChange={(value) => onChange(index, "identityFile", value)}
            placeholder="~/.ssh/id_ed25519"
          />
        </section>
      </div>
    </div>
  );
});

interface SettingsModalProps {
  isOpen: boolean;
  paths: WorkspaceSelection;
  versionStatus: VersionStatusView | null;
  cliIntegration: CliIntegrationState | null;
  homePath: string | null;
  isBusy: boolean;
  isVersionStatusBusy: boolean;
  isCliIntegrationBusy: boolean;
  onChange: (field: keyof WorkspaceSelection, value: string | boolean) => void;
  onApply: () => void;
  onCancel: () => void;
  onBrowseWorkspace: () => void;
  onBrowseGlobalConfig: () => void;
  onResetApplicationSettings: () => void;
  onSelectWorkspace: (workspacePath: string) => void;
  onRemoveWorkspace: (workspacePath: string) => void;
  onRefreshVersionStatus: () => void;
  onCopyReleaseUrl: (releaseUrl: string) => void;
  onRefreshCliIntegration: () => void;
  onInstallCliIntegration: () => void;
  onRemoveCliIntegration: () => void;
  onCopyCliIntegrationCommand: (command: string) => void;
}

/**
 * 設定ファイルと状態ファイルの参照先をモーダルで編集する
 */
function SettingsModal({
  isOpen,
  paths,
  versionStatus,
  cliIntegration,
  homePath,
  isBusy,
  isVersionStatusBusy,
  isCliIntegrationBusy,
  onChange,
  onApply,
  onCancel,
  onBrowseWorkspace,
  onBrowseGlobalConfig,
  onResetApplicationSettings,
  onSelectWorkspace,
  onRemoveWorkspace,
  onRefreshVersionStatus,
  onCopyReleaseUrl,
  onRefreshCliIntegration,
  onInstallCliIntegration,
  onRemoveCliIntegration,
  onCopyCliIntegrationCommand,
}: SettingsModalProps): ReactElement | null {
  if (!isOpen) {
    return null;
  }

  return (
    <Modal
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open && !isBusy) {
          onCancel();
        }
      }}
    >
      <Modal.Backdrop variant="blur" isDismissable={!isBusy}>
        <Modal.Container placement="center" scroll="inside" size="lg" className="px-4 py-4 sm:px-6">
          <Modal.Dialog className="w-full max-w-5xl overflow-hidden p-0">
            <div className="flex items-center justify-between gap-4 border-b border-border px-5 py-4">
              <div className="flex min-w-0 items-center gap-2">
                <span className="text-foreground/70">
                  <Settings2 size={18} />
                </span>
                <h2 className="text-base font-semibold">Settings</h2>
              </div>
              <HeroButton
                type="button"
                slot="close"
                variant="ghost"
                size="sm"
                isIconOnly
                isDisabled={isBusy}
                aria-label="設定を閉じる"
              >
                <X size={17} />
              </HeroButton>
            </div>

            <div className="max-h-[calc(100vh-13rem)] overflow-y-auto bg-muted/25 px-5 py-4">
              <PathPanel
                paths={paths}
                versionStatus={versionStatus}
                cliIntegration={cliIntegration}
                homePath={homePath}
                isBusy={isBusy}
                isVersionStatusBusy={isVersionStatusBusy}
                isCliIntegrationBusy={isCliIntegrationBusy}
                onChange={onChange}
                onBrowseWorkspace={onBrowseWorkspace}
                onBrowseGlobalConfig={onBrowseGlobalConfig}
                onResetApplicationSettings={onResetApplicationSettings}
                onSelectWorkspace={onSelectWorkspace}
                onRemoveWorkspace={onRemoveWorkspace}
                onRefreshVersionStatus={onRefreshVersionStatus}
                onCopyReleaseUrl={onCopyReleaseUrl}
                onRefreshCliIntegration={onRefreshCliIntegration}
                onInstallCliIntegration={onInstallCliIntegration}
                onRemoveCliIntegration={onRemoveCliIntegration}
                onCopyCliIntegrationCommand={onCopyCliIntegrationCommand}
              />
            </div>

            <div className="flex justify-end gap-2 border-t border-border px-5 py-4">
              <HeroButton type="button" slot="close" variant="ghost" size="sm" isDisabled={isBusy}>
                Cancel
              </HeroButton>
              <HeroButton
                type="button"
                variant="primary"
                size="sm"
                onPress={onApply}
                isDisabled={isBusy}
              >
                {isBusy ? <Loader2 className="animate-spin" size={16} /> : <Save size={16} />}
                Apply changes
              </HeroButton>
            </div>
          </Modal.Dialog>
        </Modal.Container>
      </Modal.Backdrop>
    </Modal>
  );
}

interface PathPanelProps {
  paths: WorkspaceSelection;
  versionStatus: VersionStatusView | null;
  cliIntegration: CliIntegrationState | null;
  homePath: string | null;
  isBusy: boolean;
  isVersionStatusBusy: boolean;
  isCliIntegrationBusy: boolean;
  onChange: (field: keyof WorkspaceSelection, value: string | boolean) => void;
  onBrowseWorkspace: () => void;
  onBrowseGlobalConfig: () => void;
  onResetApplicationSettings: () => void;
  onSelectWorkspace: (workspacePath: string) => void;
  onRemoveWorkspace: (workspacePath: string) => void;
  onRefreshVersionStatus: () => void;
  onCopyReleaseUrl: (releaseUrl: string) => void;
  onRefreshCliIntegration: () => void;
  onInstallCliIntegration: () => void;
  onRemoveCliIntegration: () => void;
  onCopyCliIntegrationCommand: (command: string) => void;
}

/**
 * 設定ファイルと状態ファイルの参照先を表示する
 */
function PathPanel({
  paths,
  versionStatus,
  cliIntegration,
  homePath,
  isBusy,
  isVersionStatusBusy,
  isCliIntegrationBusy,
  onChange,
  onBrowseWorkspace,
  onBrowseGlobalConfig,
  onResetApplicationSettings,
  onSelectWorkspace,
  onRemoveWorkspace,
  onRefreshVersionStatus,
  onCopyReleaseUrl,
  onRefreshCliIntegration,
  onInstallCliIntegration,
  onRemoveCliIntegration,
  onCopyCliIntegrationCommand,
}: PathPanelProps): ReactElement {
  return (
    <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
      <Card variant="secondary" className="flex flex-col gap-3 p-4">
        <div className="flex items-center gap-2">
          <FolderOpen className="text-foreground/70" size={17} />
          <h3 className="text-sm font-bold">Workspace</h3>
        </div>
        <div className="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-2">
          <TextField
            label="Workspace directory"
            value={paths.workspacePath}
            onChange={(value) => onChange("workspacePath", value)}
          />
          <HeroButton
            type="button"
            variant="outline"
            size="sm"
            className="mb-0"
            onPress={onBrowseWorkspace}
            isDisabled={isBusy}
          >
            <FolderOpen size={15} />
            Browse
          </HeroButton>
        </div>
        {paths.workspaceHistory.length > 0 ? (
          <div className="rounded-lg border border-border bg-muted/35 px-3 py-2">
            <div className="mb-2 text-xs font-medium text-muted-foreground">Recent workspaces</div>
            <div className="flex max-h-36 flex-col gap-1 overflow-y-auto">
              {paths.workspaceHistory.map((workspacePath) => (
                <div
                  key={workspacePath}
                  className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-1"
                >
                  <HeroButton
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="min-h-8 min-w-0 justify-start font-mono text-xs"
                    onPress={() => onSelectWorkspace(workspacePath)}
                    isDisabled={isBusy}
                  >
                    <span className="truncate">
                      {formatPathForDisplay(workspacePath, homePath)}
                    </span>
                  </HeroButton>
                  <HeroButton
                    type="button"
                    variant="danger-soft"
                    size="sm"
                    isIconOnly
                    onPress={() => onRemoveWorkspace(workspacePath)}
                    isDisabled={isBusy}
                    aria-label="履歴から削除"
                  >
                    <Trash2 size={14} />
                  </HeroButton>
                </div>
              ))}
            </div>
          </div>
        ) : null}
      </Card>

      <Card variant="secondary" className="flex flex-col gap-3 p-4">
        <div className="flex items-center gap-2">
          <Settings2 className="text-foreground/70" size={17} />
          <h3 className="text-sm font-bold">Configuration files</h3>
        </div>
        <ReadonlyPathField label="Local config" value={paths.localConfigPath} homePath={homePath} />
        <ReadonlyPathField
          label="Local override"
          value={paths.localOverrideConfigPath}
          homePath={homePath}
        />
        <div className="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-2">
          <TextField
            label="Global config"
            value={paths.globalConfigPath}
            onChange={(value) => onChange("globalConfigPath", value)}
            disabled={!paths.useGlobal}
          />
          <HeroButton
            type="button"
            variant="outline"
            size="sm"
            className="mb-0"
            onPress={onBrowseGlobalConfig}
            isDisabled={isBusy || !paths.useGlobal}
          >
            <FolderOpen size={15} />
            Browse
          </HeroButton>
        </div>
        <div className="rounded-lg border border-border bg-muted/35 px-3 py-2">
          <Switch
            size="sm"
            isSelected={paths.useGlobal}
            onChange={(selected) => onChange("useGlobal", selected)}
            className="w-full justify-between"
          >
            <Switch.Content>
              <span className="text-sm font-semibold">Use global config</span>
            </Switch.Content>
            <Switch.Control>
              <Switch.Thumb />
            </Switch.Control>
          </Switch>
        </div>
      </Card>

      <Card variant="secondary" className="flex flex-col gap-3 p-4 lg:col-span-2">
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2">
            <Settings2 className="text-foreground/70" size={17} />
            <h3 className="text-sm font-bold">Application</h3>
          </div>
          <HeroButton
            type="button"
            variant="outline"
            size="sm"
            className="shrink-0"
            onPress={onResetApplicationSettings}
            isDisabled={isBusy}
            aria-label="Application設定をデフォルトに戻す"
          >
            <RotateCcw size={14} />
            Restore defaults
          </HeroButton>
        </div>
        <div className="rounded-lg border border-border bg-muted/35 px-3 py-2">
          <Switch
            size="sm"
            isSelected={paths.showDockIconWhenWindowHidden}
            onChange={(selected) => onChange("showDockIconWhenWindowHidden", selected)}
            className="w-full justify-between"
          >
            <Switch.Content>
              <span className="text-sm font-semibold">Show Dock icon while window is hidden</span>
            </Switch.Content>
            <Switch.Control>
              <Switch.Thumb />
            </Switch.Control>
          </Switch>
        </div>
        <div className="rounded-lg border border-border bg-muted/35 px-3 py-2">
          <Switch
            size="sm"
            isSelected={paths.confirmRunningTunnelsOnQuit}
            onChange={(selected) => onChange("confirmRunningTunnelsOnQuit", selected)}
            className="w-full justify-between"
          >
            <Switch.Content>
              <span className="text-sm font-semibold">
                Confirm before quitting with running tunnels
              </span>
            </Switch.Content>
            <Switch.Control>
              <Switch.Thumb />
            </Switch.Control>
          </Switch>
        </div>
        <div className="flex flex-col gap-2 rounded-lg border border-border bg-muted/35 px-3 py-2 sm:flex-row sm:items-center sm:justify-between">
          <span className="text-sm font-semibold">Default quit action without confirmation</span>
          <div className="inline-flex w-full rounded-md border border-border bg-card p-0.5 sm:w-auto">
            <HeroButton
              type="button"
              variant={paths.runningTunnelsOnQuitDefaultAction === "stop" ? "primary" : "ghost"}
              size="sm"
              className="h-7 flex-1 px-2 sm:flex-none"
              onPress={() => onChange("runningTunnelsOnQuitDefaultAction", "stop")}
              aria-pressed={paths.runningTunnelsOnQuitDefaultAction === "stop"}
              isDisabled={isBusy}
            >
              <CircleStop size={14} />
              Stop tunnels
            </HeroButton>
            <HeroButton
              type="button"
              variant={paths.runningTunnelsOnQuitDefaultAction === "keep" ? "primary" : "ghost"}
              size="sm"
              className="h-7 flex-1 px-2 sm:flex-none"
              onPress={() => onChange("runningTunnelsOnQuitDefaultAction", "keep")}
              aria-pressed={paths.runningTunnelsOnQuitDefaultAction === "keep"}
              isDisabled={isBusy}
            >
              <Activity size={14} />
              Keep running
            </HeroButton>
          </div>
        </div>
        <div className="rounded-lg border border-border bg-muted/35 px-3 py-2">
          <Switch
            size="sm"
            isSelected={paths.showTrackedRuntimeBar}
            onChange={(selected) => onChange("showTrackedRuntimeBar", selected)}
            className="w-full justify-between"
          >
            <Switch.Content>
              <span className="text-sm font-semibold">Show Tracked runtime bar</span>
            </Switch.Content>
            <Switch.Control>
              <Switch.Thumb />
            </Switch.Control>
          </Switch>
        </div>
      </Card>

      <CliIntegrationPanel
        state={cliIntegration}
        isBusy={isBusy || isCliIntegrationBusy}
        onRefresh={onRefreshCliIntegration}
        onInstall={onInstallCliIntegration}
        onRemove={onRemoveCliIntegration}
        onCopyCommand={onCopyCliIntegrationCommand}
      />

      <Card variant="secondary" className="flex flex-col gap-3 p-4 lg:col-span-2">
        <div className="flex items-center gap-2">
          <Activity className="text-foreground/70" size={17} />
          <h3 className="text-sm font-bold">Runtime state</h3>
        </div>
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          <PathValue
            label="Shared/CLI state"
            value={paths.globalStatePath}
            homePath={homePath}
            exists={paths.globalStateExists}
          />
          <PathValue
            label="Workspace app state"
            value={paths.workspaceStatePath}
            homePath={homePath}
            exists={paths.workspaceStateExists}
          />
        </div>
      </Card>

      <VersionStatusPanel
        state={versionStatus}
        isBusy={isBusy || isVersionStatusBusy}
        onRefresh={onRefreshVersionStatus}
        onCopyReleaseUrl={onCopyReleaseUrl}
      />
    </div>
  );
}

interface CliIntegrationPanelProps {
  state: CliIntegrationState | null;
  isBusy: boolean;
  onRefresh: () => void;
  onInstall: () => void;
  onRemove: () => void;
  onCopyCommand: (command: string) => void;
}

interface CliIntegrationCommandBoxProps {
  label: string;
  command: string;
  isBusy: boolean;
  onCopy: (command: string) => void;
}

interface VersionStatusPanelProps {
  state: VersionStatusView | null;
  isBusy: boolean;
  onRefresh: () => void;
  onCopyReleaseUrl: (releaseUrl: string) => void;
}

type VersionStatusChipColor = "default" | "success" | "warning";

/**
 * アプリの現在バージョンと更新確認結果を表示する
 */
function VersionStatusPanel({
  state,
  isBusy,
  onRefresh,
  onCopyReleaseUrl,
}: VersionStatusPanelProps): ReactElement {
  const statusLabel = versionStatusLabel(state);
  const statusColor = versionStatusColor(state);
  const message = state?.message ?? "バージョン情報を読み込んでいます";
  const releaseUrl = state?.releaseUrl ?? null;

  return (
    <Card variant="secondary" className="flex flex-col gap-3 p-4 lg:col-span-2">
      <div className="flex items-center gap-2">
        <Gauge className="text-foreground/70" size={17} />
        <h3 className="text-sm font-bold">Version</h3>
      </div>
      <div className="flex flex-col gap-3 lg:flex-row lg:items-start lg:justify-between">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <Chip color={statusColor} size="sm" variant="soft">
              {statusLabel}
            </Chip>
            <span className="font-mono text-sm text-foreground">
              {state?.currentVersion ?? "Loading"}
            </span>
            {state?.latestVersion ? (
              <span className="text-xs text-muted-foreground">Latest {state.latestVersion}</span>
            ) : null}
          </div>
          <p className="mt-1 text-sm text-muted-foreground">{message}</p>
          {releaseUrl ? (
            <p className="mt-1 truncate font-mono text-xs text-foreground/55" title={releaseUrl}>
              {releaseUrl}
            </p>
          ) : null}
        </div>
        <div className="flex flex-wrap gap-2">
          <HeroButton
            type="button"
            variant="ghost"
            size="sm"
            onPress={onRefresh}
            isDisabled={isBusy}
          >
            <RefreshCw size={15} />
            Refresh
          </HeroButton>
          <HeroButton
            type="button"
            variant="ghost"
            size="sm"
            isIconOnly
            onPress={() => {
              if (releaseUrl !== null) {
                onCopyReleaseUrl(releaseUrl);
              }
            }}
            isDisabled={isBusy || releaseUrl === null}
            aria-label="Release URL をコピー"
          >
            <Copy size={15} />
          </HeroButton>
        </div>
      </div>
    </Card>
  );
}

/**
 * バージョン確認状態の表示ラベルを取得する
 */
function versionStatusLabel(status: VersionStatusView | null): string {
  if (status === null) {
    return "Checking";
  }

  if (!status.checked) {
    return "Unavailable";
  }

  return status.updateAvailable ? "Update available" : "Up to date";
}

/**
 * バージョン確認状態の表示色を取得する
 */
function versionStatusColor(status: VersionStatusView | null): VersionStatusChipColor {
  if (status === null) {
    return "default";
  }

  if (!status.checked || status.updateAvailable) {
    return "warning";
  }

  return "success";
}

/**
 * Terminal 用 CLI integration の状態と操作を表示する
 */
function CliIntegrationPanel({
  state,
  isBusy,
  onRefresh,
  onInstall,
  onRemove,
  onCopyCommand,
}: CliIntegrationPanelProps): ReactElement {
  const status = state?.status ?? "unavailable";
  const statusLabel = cliIntegrationStatusLabel(status);
  const statusColor = cliIntegrationStatusColor(status);
  const message = state?.message ?? "CLI integration の状態を読み込んでいます";

  return (
    <Card variant="secondary" className="flex flex-col gap-3 p-4 lg:col-span-2">
      <div className="flex items-center gap-2">
        <Terminal className="text-foreground/70" size={17} />
        <h3 className="text-sm font-bold">CLI Integration</h3>
        <Chip color="warning" size="sm" variant="soft">
          Experimental
        </Chip>
      </div>
      <div className="rounded-lg border border-border bg-muted/35 px-3 py-2">
        <div className="flex flex-col gap-3 lg:flex-row lg:items-start lg:justify-between">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <Chip color={statusColor} size="sm" variant="soft">
                {statusLabel}
              </Chip>
            </div>
            <p className="mt-1 text-sm text-muted-foreground">{message}</p>
            {state?.installPath ? (
              <p
                className="mt-1 truncate font-mono text-xs text-foreground/55"
                title={state.installPath}
              >
                {state.installPath}
              </p>
            ) : null}
          </div>
          <div className="flex flex-wrap gap-2">
            <HeroButton
              type="button"
              variant="ghost"
              size="sm"
              onPress={onRefresh}
              isDisabled={isBusy}
            >
              <RefreshCw size={15} />
              Refresh
            </HeroButton>
            <HeroButton
              type="button"
              variant="outline"
              size="sm"
              onPress={onInstall}
              isDisabled={isBusy || state?.canInstall !== true}
            >
              <Link2 size={15} />
              Install
            </HeroButton>
            <HeroButton
              type="button"
              variant="danger-soft"
              size="sm"
              onPress={onRemove}
              isDisabled={isBusy || state?.canRemove !== true}
            >
              <Unlink size={15} />
              Remove
            </HeroButton>
          </div>
        </div>
        {state?.manualInstallCommand ? (
          <CliIntegrationCommandBox
            label="Manual install"
            command={state.manualInstallCommand}
            isBusy={isBusy}
            onCopy={onCopyCommand}
          />
        ) : null}
        {state?.manualRemoveCommand ? (
          <CliIntegrationCommandBox
            label="Manual remove"
            command={state.manualRemoveCommand}
            isBusy={isBusy}
            onCopy={onCopyCommand}
          />
        ) : null}
      </div>
    </Card>
  );
}

/**
 * CLI integration の手動コマンドを表示する
 */
function CliIntegrationCommandBox({
  label,
  command,
  isBusy,
  onCopy,
}: CliIntegrationCommandBoxProps): ReactElement {
  return (
    <div className="mt-3 grid grid-cols-[minmax(0,1fr)_auto] items-center gap-2 border-t border-border pt-3">
      <div className="min-w-0">
        <div className="text-xs font-medium text-muted-foreground">{label}</div>
        <code className="block truncate rounded-md bg-background px-2 py-1.5 font-mono text-xs text-foreground">
          {command}
        </code>
      </div>
      <HeroButton
        type="button"
        variant="ghost"
        size="sm"
        isIconOnly
        onPress={() => onCopy(command)}
        isDisabled={isBusy}
        aria-label={`${label} をコピー`}
      >
        <Copy size={15} />
      </HeroButton>
    </div>
  );
}

type CliIntegrationChipColor = "danger" | "default" | "success" | "warning";

/**
 * CLI integration 状態の表示ラベルを取得する
 */
function cliIntegrationStatusLabel(status: CliIntegrationStatus): string {
  switch (status) {
    case "installed":
      return "Installed";
    case "missing":
      return "Not installed";
    case "conflict":
      return "Conflict";
    case "permissionDenied":
      return "Permission required";
    case "unavailable":
      return "Unavailable";
  }
}

/**
 * CLI integration 状態の表示色を取得する
 */
function cliIntegrationStatusColor(status: CliIntegrationStatus): CliIntegrationChipColor {
  switch (status) {
    case "installed":
      return "success";
    case "missing":
      return "default";
    case "conflict":
    case "permissionDenied":
      return "warning";
    case "unavailable":
      return "danger";
  }
}

interface PathValueProps {
  label: string;
  value: string;
  homePath: string | null;
  exists?: boolean;
}

/**
 * 読み取り専用パスをフォーム項目として表示する
 */
function ReadonlyPathField({ label, value, homePath }: PathValueProps): ReactElement {
  const displayValue = formatPathForDisplay(value, homePath);

  return (
    <HeroTextField className="w-full gap-1" variant="secondary">
      <HeroLabel className="text-xs font-semibold text-foreground/70">{label}</HeroLabel>
      <HeroInput
        className="h-9 w-full font-mono text-xs text-foreground/85"
        fullWidth
        variant="secondary"
        value={displayValue || "Not selected"}
        title={value}
        readOnly
      />
    </HeroTextField>
  );
}

/**
 * 読み取り専用パスを表示する
 */
function PathValue({ label, value, homePath, exists }: PathValueProps): ReactElement {
  const displayValue = formatPathForDisplay(value, homePath);
  const isMissing = value.trim().length > 0 && exists === false;

  return (
    <div className="rounded-lg border border-border bg-muted/35 px-3 py-2">
      <div className="flex min-h-6 items-center justify-between gap-2">
        <div className="text-xs font-semibold text-foreground/60">{label}</div>
        {isMissing ? (
          <Chip color="warning" size="sm" variant="soft">
            Not created yet
          </Chip>
        ) : null}
      </div>
      <div className="mt-1 min-h-5 truncate font-mono text-xs text-foreground/85" title={value}>
        {displayValue || "Not selected"}
      </div>
    </div>
  );
}

interface ValidationPanelProps {
  dashboard: DashboardState | null;
}

/**
 * 設定検証の結果を表示する
 */
const ValidationPanel = memo(function ValidationPanel({
  dashboard,
}: ValidationPanelProps): ReactElement | null {
  if (dashboard === null) {
    return null;
  }

  if (!dashboard.hasConfig) {
    return (
      <AlertMessage kind="warning">
        設定ファイルが見つかりません。Add tunnel から local設定または global設定を作成できます。
      </AlertMessage>
    );
  }

  if (dashboard.validation.errors.length === 0 && dashboard.validation.warnings.length === 0) {
    return null;
  }

  return (
    <section className="flex flex-col gap-2">
      {dashboard.validation.errors.map((issue) => (
        <IssueRow
          key={`${issue.path}:${issue.tunnelName ?? "file"}:${issue.message}`}
          issue={issue}
          kind="error"
        />
      ))}
      {dashboard.validation.warnings.map((issue) => (
        <IssueRow
          key={`${issue.path}:${issue.tunnelName ?? "file"}:${issue.message}`}
          issue={issue}
          kind="warning"
        />
      ))}
    </section>
  );
});

interface AlertMessageProps {
  kind: "success" | "warning" | "error" | "info";
  children: ReactNode;
}

/**
 * 通知メッセージを状態別の視認性で表示する
 */
function AlertMessage({ kind, children }: AlertMessageProps): ReactElement {
  return (
    <Alert
      status={alertStatus(kind)}
      className="rounded-md"
      role={kind === "error" ? "alert" : "status"}
    >
      <Alert.Indicator>{alertIcon(kind, 18)}</Alert.Indicator>
      <Alert.Content>{children}</Alert.Content>
    </Alert>
  );
}

interface IssueRowProps {
  issue: ValidationIssueView;
  kind: "error" | "warning";
}

/**
 * 設定検証の 1 件を表示する
 */
function IssueRow({ issue, kind }: IssueRowProps): ReactElement {
  return (
    <AlertMessage kind={kind}>
      <span className="[overflow-wrap:anywhere]">
        {issue.tunnelName ? `${issue.tunnelName}: ` : ""}
        {issue.message}
      </span>
    </AlertMessage>
  );
}

interface TunnelOperationsPanelProps {
  totalCount: number;
  visibleCount: number;
  availableTags: string[];
  queryInput: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  filters: TunnelFilters;
  displayMode: TunnelDisplayMode;
  hasActiveFilters: boolean;
  onQueryInputChange: (value: string) => void;
  onFilterChange: <K extends keyof TunnelFilters>(field: K, value: TunnelFilters[K]) => void;
  onToggleStatusFilter: (status: TunnelStatus) => void;
  onToggleScopeFilter: (scope: ConfigScope) => void;
  onToggleTag: (tag: string) => void;
  onResetFilters: () => void;
  onDisplayModeChange: (mode: TunnelDisplayMode) => void;
}

/**
 * 一覧の絞り込み条件を表示する
 */
const TunnelOperationsPanel = memo(function TunnelOperationsPanel({
  totalCount,
  visibleCount,
  availableTags,
  queryInput,
  searchInputRef,
  filters,
  displayMode,
  hasActiveFilters,
  onQueryInputChange,
  onFilterChange,
  onToggleStatusFilter,
  onToggleScopeFilter,
  onToggleTag,
  onResetFilters,
  onDisplayModeChange,
}: TunnelOperationsPanelProps): ReactElement {
  const visibleTags = useMemo(
    () => orderTagsBySelection(availableTags, filters.tags),
    [availableTags, filters.tags],
  );

  return (
    <section className="min-w-0 overflow-hidden rounded-xl border border-border bg-card shadow-sm">
      <div className="flex min-w-0 flex-col gap-3">
        <div className="flex flex-col gap-2 border-b border-border px-3 py-2.5 lg:flex-row lg:items-center lg:justify-between">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <ListFilter className="text-foreground/70" size={16} />
              <h2 className="text-sm leading-5 font-semibold">Tunnels</h2>
              <Chip size="sm" variant="secondary">
                {visibleCount} / {totalCount}
              </Chip>
            </div>
          </div>
          <div className="flex flex-col gap-2 self-start sm:flex-row sm:items-center lg:self-auto">
            <TunnelDisplayModeControl
              displayMode={displayMode}
              onDisplayModeChange={onDisplayModeChange}
            />
            <HeroButton
              type="button"
              variant="ghost"
              size="sm"
              onPress={onResetFilters}
              isDisabled={!hasActiveFilters}
            >
              Reset filters
            </HeroButton>
          </div>
        </div>

        <div className="grid grid-cols-1 gap-2 px-3 pb-3 lg:grid-cols-[minmax(16rem,1fr)_auto_auto_auto] lg:items-center">
          <HeroTextField className="w-full" variant="secondary">
            <HeroLabel className="sr-only">Search tunnels</HeroLabel>
            <div className="relative">
              <Search
                className="pointer-events-none absolute top-1/2 left-3 z-10 -translate-y-1/2 text-foreground/40"
                size={16}
              />
              <HeroInput
                ref={searchInputRef}
                fullWidth
                className="h-9 w-full pr-9 pl-9"
                variant="secondary"
                value={queryInput}
                onChange={(event: ChangeEvent<HTMLInputElement>) =>
                  onQueryInputChange(event.target.value)
                }
                placeholder="Search name, tag, endpoint"
                aria-label="Search tunnels"
              />
              {queryInput.length > 0 ? (
                <HeroButton
                  type="button"
                  variant="ghost"
                  size="sm"
                  isIconOnly
                  className="absolute top-1/2 right-1 z-10 -translate-y-1/2"
                  onPress={() => onQueryInputChange("")}
                  aria-label="検索条件を消去"
                >
                  <X size={14} />
                </HeroButton>
              ) : null}
            </div>
          </HeroTextField>

          <div
            className="grid grid-cols-4 gap-0.5 rounded-lg border border-border bg-muted p-0.5"
            role="group"
            aria-label="Status filters"
          >
            {statusFilterOptions.map((option) => {
              const selected = filters.statuses.includes(option.value);

              return (
                <HeroButton
                  key={option.value}
                  type="button"
                  variant={selected ? "primary" : "ghost"}
                  size="sm"
                  fullWidth
                  onPress={() => onToggleStatusFilter(option.value)}
                  aria-pressed={selected}
                  className="min-w-0 justify-center"
                >
                  {option.label}
                </HeroButton>
              );
            })}
          </div>

          <div
            className="grid grid-cols-2 gap-0.5 rounded-lg border border-border bg-muted p-0.5"
            role="group"
            aria-label="Scope filters"
          >
            {scopeFilterOptions.map((option) => {
              const selected = filters.scopes.includes(option.value);

              return (
                <HeroButton
                  key={option.value}
                  type="button"
                  variant={selected ? "primary" : "ghost"}
                  size="sm"
                  fullWidth
                  onPress={() => onToggleScopeFilter(option.value)}
                  aria-pressed={selected}
                  className="min-w-0 justify-center"
                >
                  {option.label}
                </HeroButton>
              );
            })}
          </div>

          <HeroButton
            type="button"
            variant={filters.favoritesOnly ? "primary" : "outline"}
            size="sm"
            fullWidth
            onPress={() => onFilterChange("favoritesOnly", !filters.favoritesOnly)}
            aria-pressed={filters.favoritesOnly}
            className="min-w-0 justify-center"
          >
            <Star
              className={filters.favoritesOnly ? "fill-current" : "fill-transparent"}
              size={14}
            />
            Favorites
          </HeroButton>
        </div>

        <ActiveFilterChips
          queryInput={queryInput}
          filters={filters}
          onQueryInputChange={onQueryInputChange}
          onFilterChange={onFilterChange}
          onToggleTag={onToggleTag}
        />

        {availableTags.length > 0 ? (
          <div className="flex flex-col gap-2 border-t border-border px-3 py-2">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-xs font-medium text-muted-foreground">Tags</span>
              <div className="flex items-center gap-1.5">
                <span className="text-xs font-medium text-muted-foreground">Match</span>
                <TagFilterModeControl
                  tagMode={filters.tagMode}
                  onTagModeChange={(mode) => onFilterChange("tagMode", mode)}
                />
              </div>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              {visibleTags.map((tag) => {
                const selected = filters.tags.includes(tag);
                return (
                  <HeroButton
                    key={tag}
                    type="button"
                    variant={selected ? "primary" : "outline"}
                    size="sm"
                    onPress={() => onToggleTag(tag)}
                    aria-pressed={selected}
                    className="min-h-7 max-w-full rounded-full px-3"
                  >
                    <span className="truncate">{tag}</span>
                  </HeroButton>
                );
              })}
            </div>
          </div>
        ) : null}
      </div>
    </section>
  );
});

interface TagFilterModeControlProps {
  tagMode: TagFilterMode;
  onTagModeChange: (mode: TagFilterMode) => void;
}

/**
 * タグ条件の照合方法を切り替える操作を表示する
 */
function TagFilterModeControl({
  tagMode,
  onTagModeChange,
}: TagFilterModeControlProps): ReactElement {
  return (
    <div
      className="grid grid-cols-2 gap-0.5 rounded-lg border border-border bg-muted p-0.5"
      role="group"
      aria-label="Tag match mode"
    >
      {tagFilterModeOptions.map((option) => (
        <HeroButton
          key={option.value}
          type="button"
          variant={tagMode === option.value ? "primary" : "ghost"}
          size="sm"
          onPress={() => onTagModeChange(option.value)}
          aria-pressed={tagMode === option.value}
          className="min-h-7 min-w-0 justify-center px-2"
        >
          {option.label}
        </HeroButton>
      ))}
    </div>
  );
}

interface TunnelDisplayModeControlProps {
  displayMode: TunnelDisplayMode;
  onDisplayModeChange: (mode: TunnelDisplayMode) => void;
}

/**
 * 一覧表示モードの切り替え操作を表示する
 */
function TunnelDisplayModeControl({
  displayMode,
  onDisplayModeChange,
}: TunnelDisplayModeControlProps): ReactElement {
  return (
    <div
      className="grid w-full grid-cols-2 gap-0.5 rounded-lg border border-border bg-muted p-0.5 sm:w-auto"
      aria-label="トンネル一覧の表示形式"
    >
      <HeroButton
        type="button"
        variant={displayMode === "slim" ? "primary" : "ghost"}
        size="sm"
        fullWidth
        onPress={() => onDisplayModeChange("slim")}
        aria-pressed={displayMode === "slim"}
        className="min-w-0 justify-center"
      >
        <Rows3 size={14} />
        Slim
      </HeroButton>
      <HeroButton
        type="button"
        variant={displayMode === "card" ? "primary" : "ghost"}
        size="sm"
        fullWidth
        onPress={() => onDisplayModeChange("card")}
        aria-pressed={displayMode === "card"}
        className="min-w-0 justify-center"
      >
        <LayoutGrid size={14} />
        Cards
      </HeroButton>
    </div>
  );
}

interface ActiveFilterChipsProps {
  queryInput: string;
  filters: TunnelFilters;
  onQueryInputChange: (value: string) => void;
  onFilterChange: <K extends keyof TunnelFilters>(field: K, value: TunnelFilters[K]) => void;
  onToggleTag: (tag: string) => void;
}

/**
 * 有効な絞り込み条件を解除可能なチップとして表示する
 */
function ActiveFilterChips({
  queryInput,
  filters,
  onQueryInputChange,
  onFilterChange,
  onToggleTag,
}: ActiveFilterChipsProps): ReactElement | null {
  const query = queryInput.trim();
  const hasStatusFilter = filters.statuses.length > 0;
  const hasScopeFilter = filters.scopes.length > 0;
  const hasTagFilters = filters.tags.length > 0;
  const hasFavoriteFilter = filters.favoritesOnly !== initialFilters.favoritesOnly;

  if (
    query.length === 0 &&
    !hasStatusFilter &&
    !hasScopeFilter &&
    !hasTagFilters &&
    !hasFavoriteFilter
  ) {
    return null;
  }

  return (
    <div className="mx-3 flex flex-wrap items-center gap-1.5 rounded-lg border border-border bg-muted/50 px-2 py-1.5">
      <span className="text-xs font-medium text-muted-foreground">Active</span>
      {query.length > 0 ? (
        <FilterChip label={`query: ${query}`} onRemove={() => onQueryInputChange("")} />
      ) : null}
      {hasStatusFilter ? (
        <FilterChip
          label={`status: ${filterSelectionLabels(filters.statuses, statusFilterOptions)}`}
          onRemove={() => onFilterChange("statuses", [])}
        />
      ) : null}
      {hasScopeFilter ? (
        <FilterChip
          label={`scope: ${filterSelectionLabels(filters.scopes, scopeFilterOptions)}`}
          onRemove={() => onFilterChange("scopes", [])}
        />
      ) : null}
      {hasFavoriteFilter ? (
        <FilterChip
          label="favorites"
          onRemove={() => onFilterChange("favoritesOnly", initialFilters.favoritesOnly)}
        />
      ) : null}
      {filters.tags.map((tag) => (
        <FilterChip key={tag} label={`tag: ${tag}`} onRemove={() => onToggleTag(tag)} />
      ))}
    </div>
  );
}

interface FilterChipProps {
  label: string;
  onRemove: () => void;
}

/**
 * 個別解除できる絞り込み条件を表示する
 */
function FilterChip({ label, onRemove }: FilterChipProps): ReactElement {
  return (
    <HeroButton
      type="button"
      variant="outline"
      size="sm"
      className="max-w-full rounded-full"
      onPress={onRemove}
      aria-label={`${label} を解除`}
    >
      <span className="max-w-52 truncate">{label}</span>
      <X size={12} />
    </HeroButton>
  );
}

interface FloatingPanelStackProps {
  children: ReactNode;
}

/**
 * 下部固定パネルを同一スタック内で重ならない順序に配置する
 */
function FloatingPanelStack({ children }: FloatingPanelStackProps): ReactElement {
  return (
    <section className="pointer-events-none fixed right-4 bottom-4 left-4 z-50 flex max-h-[calc(100vh-2rem)] flex-col gap-3">
      {children}
    </section>
  );
}

interface SelectionActionBarProps {
  isVisible: boolean;
  selectedCount: number;
  visibleCount: number;
  selectedVisibleCount: number;
  panelRef: RefObject<HTMLDivElement | null>;
  operationProgress: OperationProgress | null;
  isBusy: boolean;
  onSelectVisible: () => void;
  onDeselectVisible: () => void;
  onStart: () => void;
  onStop: () => void;
  onClear: () => void;
}

/**
 * 表示中または選択中のトンネルに対する一括操作を横長バーで表示する
 */
function SelectionActionBar({
  isVisible,
  selectedCount,
  visibleCount,
  selectedVisibleCount,
  panelRef,
  operationProgress,
  isBusy,
  onSelectVisible,
  onDeselectVisible,
  onStart,
  onStop,
  onClear,
}: SelectionActionBarProps): ReactElement | null {
  if (!isVisible) {
    return null;
  }

  const hiddenSelectedCount = selectedCount - selectedVisibleCount;
  const selectedCountLabel = formatSelectionActionCount(selectedCount);
  const visibleCountLabel = formatSelectionActionCount(visibleCount);
  const selectedVisibleCountLabel = formatSelectionActionCount(selectedVisibleCount);
  const hiddenSelectedCountLabel = formatSelectionActionCount(hiddenSelectedCount);
  const selectedInViewLabel =
    selectedCount === 0
      ? `${visibleCountLabel} visible results`
      : `${selectedVisibleCountLabel} in current view`;

  return (
    <section className="pointer-events-none relative z-10 min-h-0" aria-live="polite">
      <div
        ref={panelRef}
        className="pointer-events-auto mx-auto flex max-h-[min(16rem,100%)] w-full max-w-[96rem] flex-col gap-2 overflow-auto rounded-xl border border-border bg-card/95 px-3 py-2 shadow-2xl backdrop-blur min-[84rem]:flex-row min-[84rem]:items-center min-[84rem]:justify-between"
      >
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2 min-[84rem]:flex-nowrap">
            <CheckCircle2 className="shrink-0 text-foreground/70" size={16} />
            <h2 className="text-sm leading-6 font-bold whitespace-nowrap">Bulk actions</h2>
            <Chip className="whitespace-nowrap" color="accent" size="sm" variant="primary">
              {selectedCountLabel} total selected
            </Chip>
            <Chip className="whitespace-nowrap" size="sm" variant="secondary">
              {selectedInViewLabel}
            </Chip>
            {hiddenSelectedCount > 0 ? (
              <Chip className="whitespace-nowrap" color="warning" size="sm" variant="soft">
                {hiddenSelectedCountLabel} hidden by filters included
              </Chip>
            ) : null}
          </div>
        </div>

        <div className="flex flex-col gap-2 min-[84rem]:flex-row min-[84rem]:items-center min-[84rem]:justify-end">
          <SelectionOperationProgress progress={operationProgress} />

          <div className="w-full max-w-full overflow-x-auto min-[84rem]:w-auto">
            <div className="grid min-w-max grid-cols-[repeat(5,minmax(max-content,1fr))] items-center gap-2 min-[84rem]:grid-cols-[repeat(5,max-content)]">
              <HeroButton
                type="button"
                variant="primary"
                size="sm"
                fullWidth
                onPress={onStart}
                isDisabled={isBusy || selectedCount === 0}
              >
                <Play size={16} />
                Start selected
              </HeroButton>
              <HeroButton
                type="button"
                variant="danger"
                size="sm"
                fullWidth
                onPress={onStop}
                isDisabled={isBusy || selectedCount === 0}
              >
                <CircleStop size={16} />
                Stop selected
              </HeroButton>
              <HeroButton
                type="button"
                variant="outline"
                size="sm"
                fullWidth
                onPress={onSelectVisible}
                isDisabled={isBusy || visibleCount === 0 || selectedVisibleCount === visibleCount}
              >
                <ListChecks size={16} />
                Select visible
              </HeroButton>
              <HeroButton
                type="button"
                variant="outline"
                size="sm"
                fullWidth
                onPress={onDeselectVisible}
                isDisabled={isBusy || selectedVisibleCount === 0}
              >
                <ListX size={16} />
                Deselect visible
              </HeroButton>
              <HeroButton
                type="button"
                variant="outline"
                size="sm"
                fullWidth
                onPress={onClear}
                isDisabled={isBusy || selectedCount === 0}
              >
                <X size={16} />
                Clear all
              </HeroButton>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

/**
 * Selection バー内の件数表示を安定した幅へ丸める
 */
function formatSelectionActionCount(count: number): string {
  return count > 99 ? "99+" : String(count);
}

/**
 * 固定表示される下部パネルに応じた一覧末尾の余白を算出する
 */
function dashboardBottomPaddingPixels(
  trackedPanelHeight: number,
  selectionBarHeight: number,
): number {
  const viewportMarginPixels = 16;
  const floatingPanelGapPixels = 12;
  const contentMarginPixels = 24;
  const hasTrackedPanel = trackedPanelHeight > 0;
  const hasSelectionBar = selectionBarHeight > 0;
  const interPanelGapPixels = hasTrackedPanel && hasSelectionBar ? floatingPanelGapPixels : 0;
  const floatingPanelsHeight = trackedPanelHeight + selectionBarHeight + interPanelGapPixels;

  if (floatingPanelsHeight === 0) {
    return 0;
  }

  return viewportMarginPixels + floatingPanelsHeight + contentMarginPixels;
}

interface MessagePanelProps {
  message: AppMessage | null;
}

/**
 * ページ全体の状態メッセージを表示する
 */
function MessagePanel({ message }: MessagePanelProps): ReactElement | null {
  if (message === null) {
    return null;
  }

  const kind = message.kind === "error" ? "error" : message.kind === "success" ? "success" : "info";
  return <AlertMessage kind={kind}>{message.text}</AlertMessage>;
}

interface SelectionOperationProgressProps {
  progress: OperationProgress | null;
}

/**
 * Selection バー内に一括操作の進行中状態を表示する
 */
function SelectionOperationProgress({
  progress,
}: SelectionOperationProgressProps): ReactElement | null {
  if (progress === null) {
    return null;
  }

  const label = operationProgressLabel(progress);

  return (
    <div className="min-w-0 rounded-lg border border-border bg-muted/50 px-3 py-2 min-[84rem]:w-64">
      <div className="flex min-w-0 items-center gap-2">
        <Loader2 className="shrink-0 animate-spin text-primary" size={16} />
        <span className="truncate text-xs font-semibold text-foreground">{label}</span>
      </div>
      <ProgressBar
        aria-label={label}
        className="mt-2 w-full"
        color="accent"
        maxValue={progress.totalCount}
        size="sm"
        value={progress.completedCount}
      >
        <ProgressBar.Track>
          <ProgressBar.Fill />
        </ProgressBar.Track>
      </ProgressBar>
    </div>
  );
}

interface ToastViewportProps {
  toasts: OperationToastItem[];
  onDismiss: (id: number) => void;
  onExited: (id: number) => void;
}

/**
 * 操作結果トーストの固定表示領域を描画する
 */
function ToastViewport({ toasts, onDismiss, onExited }: ToastViewportProps): ReactElement | null {
  if (toasts.length === 0) {
    return null;
  }

  return (
    <section className="pointer-events-none fixed top-4 right-4 left-4 z-[60] flex flex-col gap-2 sm:left-auto sm:w-[30rem]">
      {toasts.map((toast) => (
        <OperationToast key={toast.id} toast={toast} onDismiss={onDismiss} onExited={onExited} />
      ))}
    </section>
  );
}

interface OperationToastProps {
  toast: OperationToastItem;
  onDismiss: (id: number) => void;
  onExited: (id: number) => void;
}

/**
 * 操作結果の要約と詳細をトーストとして表示する
 */
function OperationToast({ toast, onDismiss, onExited }: OperationToastProps): ReactElement {
  useEffect(() => {
    if (toast.status !== "visible") {
      return;
    }

    const timeoutId = window.setTimeout(
      () => onDismiss(toast.id),
      operationToastDismissMilliseconds,
    );

    return () => window.clearTimeout(timeoutId);
  }, [onDismiss, toast.id, toast.status]);

  useEffect(() => {
    if (toast.status !== "exiting") {
      return;
    }

    const timeoutId = window.setTimeout(
      () => onExited(toast.id),
      operationToastExitFallbackMilliseconds,
    );

    return () => window.clearTimeout(timeoutId);
  }, [onExited, toast.id, toast.status]);

  return (
    <Alert
      status={alertStatus(toast.kind)}
      className={`operation-toast operation-toast-${toast.status} pointer-events-auto max-h-[min(22rem,calc(100vh-2rem))] w-full overflow-hidden shadow-lg`}
      role={toast.kind === "error" ? "alert" : "status"}
      onAnimationEnd={(event) => {
        if (event.currentTarget !== event.target || toast.status !== "exiting") {
          return;
        }

        onExited(toast.id);
      }}
    >
      <Alert.Indicator>{alertIcon(toast.kind, 20)}</Alert.Indicator>
      <Alert.Content className="min-w-0 flex-1">
        <p className="[overflow-wrap:anywhere] leading-6 font-semibold">{toast.summary}</p>
        {toast.detail ? (
          <p className="mt-1 max-h-52 overflow-auto [overflow-wrap:anywhere] leading-6 whitespace-pre-wrap text-foreground/80">
            {toast.detail}
          </p>
        ) : null}
      </Alert.Content>
      <HeroButton
        type="button"
        variant="ghost"
        size="sm"
        isIconOnly
        className="-mt-1 -mr-2 shrink-0"
        onPress={() => onDismiss(toast.id)}
        aria-label="通知を閉じる"
      >
        <X size={14} />
      </HeroButton>
    </Alert>
  );
}

interface TunnelDeckProps {
  dashboard: DashboardState | null;
  hasCompletedInitialLoad: boolean;
  tunnels: readonly TunnelView[];
  filters: TunnelFilters;
  displayMode: TunnelDisplayMode;
  hasActiveFilters: boolean;
  homePath: string | null;
  selectedIds: Set<string>;
  selectedVisibleCount: number;
  selectableVisibleCount: number;
  runtimeNowUnixSeconds: number;
  favoriteUpdatingIds: Set<string>;
  autoRecoverUpdatingIds: Set<string>;
  isBusy: boolean;
  onSelectVisible: () => void;
  onDeselectVisible: () => void;
  onToggle: (id: string) => void;
  onStart: (id: string) => void;
  onStop: (id: string) => void;
  onToggleFavorite: (tunnel: TunnelView) => void;
  onToggleAutoRecover: (tunnel: TunnelView) => void;
  onEdit: (tunnel: TunnelView) => void;
  onDuplicate: (tunnel: TunnelView) => void;
  onRemove: (tunnel: TunnelView) => void;
  onAddTunnel: () => void;
  onResetFilters: () => void;
}

/**
 * 設定済みトンネルのカード一覧を表示する
 */
const TunnelDeck = memo(function TunnelDeck({
  dashboard,
  hasCompletedInitialLoad,
  tunnels,
  filters,
  displayMode,
  hasActiveFilters,
  homePath,
  selectedIds,
  selectedVisibleCount,
  selectableVisibleCount,
  runtimeNowUnixSeconds,
  favoriteUpdatingIds,
  autoRecoverUpdatingIds,
  isBusy,
  onSelectVisible,
  onDeselectVisible,
  onToggle,
  onStart,
  onStop,
  onToggleFavorite,
  onToggleAutoRecover,
  onEdit,
  onDuplicate,
  onRemove,
  onAddTunnel,
  onResetFilters,
}: TunnelDeckProps): ReactElement {
  if (dashboard === null) {
    if (hasCompletedInitialLoad) {
      return (
        <EmptyState title="Dashboard unavailable">
          アプリ実行環境または設定を確認してから再読み込みしてください。
        </EmptyState>
      );
    }

    return <EmptyState title="Loading tunnels">設定と実行状態を読み込んでいます。</EmptyState>;
  }

  if (dashboard.tunnels.length === 0) {
    return (
      <EmptyState
        title="No configured tunnels"
        action={
          <HeroButton type="button" variant="primary" size="sm" onPress={onAddTunnel}>
            <CirclePlus size={16} />
            Add tunnel
          </HeroButton>
        }
      >
        Add tunnel から新しい接続を追加できます。
      </EmptyState>
    );
  }

  if (tunnels.length === 0 && hasActiveFilters) {
    return (
      <EmptyState
        title="No matching tunnels"
        action={
          <HeroButton type="button" variant="outline" size="sm" onPress={onResetFilters}>
            <X size={16} />
            Reset filters
          </HeroButton>
        }
      >
        検索条件またはフィルターを変更してください。
      </EmptyState>
    );
  }

  if (displayMode === "slim") {
    return (
      <TunnelSlimList
        tunnels={tunnels}
        query={filters.query}
        selectedIds={selectedIds}
        selectedVisibleCount={selectedVisibleCount}
        selectableVisibleCount={selectableVisibleCount}
        runtimeNowUnixSeconds={runtimeNowUnixSeconds}
        favoriteUpdatingIds={favoriteUpdatingIds}
        autoRecoverUpdatingIds={autoRecoverUpdatingIds}
        isBusy={isBusy}
        onSelectVisible={onSelectVisible}
        onDeselectVisible={onDeselectVisible}
        onToggle={onToggle}
        onStart={onStart}
        onStop={onStop}
        onToggleFavorite={onToggleFavorite}
        onToggleAutoRecover={onToggleAutoRecover}
        onEdit={onEdit}
        onDuplicate={onDuplicate}
        onRemove={onRemove}
      />
    );
  }

  return (
    <section className="grid min-w-0 grid-cols-1 gap-4 lg:grid-cols-2">
      {tunnels.map((tunnel) => (
        <TunnelCard
          key={tunnel.runtimeId}
          tunnel={tunnel}
          query={filters.query}
          homePath={homePath}
          runtimeNowUnixSeconds={runtimeNowUnixSeconds}
          isFavoriteUpdating={favoriteUpdatingIds.has(tunnel.runtimeId)}
          isAutoRecoverUpdating={autoRecoverUpdatingIds.has(tunnel.runtimeId)}
          checked={selectedIds.has(tunnel.runtimeId)}
          isBusy={isBusy}
          onToggle={onToggle}
          onStart={onStart}
          onStop={onStop}
          onToggleFavorite={onToggleFavorite}
          onToggleAutoRecover={onToggleAutoRecover}
          onEdit={onEdit}
          onDuplicate={onDuplicate}
          onRemove={onRemove}
        />
      ))}
    </section>
  );
});

interface TunnelSlimListProps {
  tunnels: readonly TunnelView[];
  query: string;
  selectedIds: Set<string>;
  selectedVisibleCount: number;
  selectableVisibleCount: number;
  runtimeNowUnixSeconds: number;
  favoriteUpdatingIds: Set<string>;
  autoRecoverUpdatingIds: Set<string>;
  isBusy: boolean;
  onSelectVisible: () => void;
  onDeselectVisible: () => void;
  onToggle: (id: string) => void;
  onStart: (id: string) => void;
  onStop: (id: string) => void;
  onToggleFavorite: (tunnel: TunnelView) => void;
  onToggleAutoRecover: (tunnel: TunnelView) => void;
  onEdit: (tunnel: TunnelView) => void;
  onDuplicate: (tunnel: TunnelView) => void;
  onRemove: (tunnel: TunnelView) => void;
}

/**
 * 設定済みトンネルを行単位のスリム一覧で表示する
 */
function TunnelSlimList({
  tunnels,
  query,
  selectedIds,
  selectedVisibleCount,
  selectableVisibleCount,
  runtimeNowUnixSeconds,
  favoriteUpdatingIds,
  autoRecoverUpdatingIds,
  isBusy,
  onSelectVisible,
  onDeselectVisible,
  onToggle,
  onStart,
  onStop,
  onToggleFavorite,
  onToggleAutoRecover,
  onEdit,
  onDuplicate,
  onRemove,
}: TunnelSlimListProps): ReactElement {
  const isAllVisibleSelected =
    selectableVisibleCount > 0 && selectedVisibleCount === selectableVisibleCount;
  const isPartiallyVisibleSelected = selectedVisibleCount > 0 && !isAllVisibleSelected;
  const headerSelectionLabel = isAllVisibleSelected
    ? "表示中のトンネル選択を解除"
    : "表示中のトンネルをすべて選択";

  /**
   * 表示中トンネルの選択状態を一括で切り替える
   */
  function toggleVisibleSelection(): void {
    if (isAllVisibleSelected) {
      onDeselectVisible();
      return;
    }

    onSelectVisible();
  }

  return (
    <section className="min-w-0 overflow-hidden rounded-xl border border-border bg-card shadow-sm">
      <Table variant="secondary">
        <Table.ScrollContainer>
          <Table.Content aria-label="Configured tunnels" className="tunnel-slim-table table-fixed">
            <colgroup>
              <col className="tunnel-slim-select-column" />
              <col className="tunnel-slim-name-column" />
              <col className="tunnel-slim-status-column" />
              <col className="tunnel-slim-local-column" />
              <col className="tunnel-slim-remote-column" />
              <col className="tunnel-slim-auto-recover-column" />
              <col className="tunnel-slim-actions-column" />
            </colgroup>
            <Table.Header>
              <Table.Column className="tunnel-slim-sticky-cell tunnel-slim-sticky-select tunnel-slim-select-column">
                <SelectionCheckbox
                  label={headerSelectionLabel}
                  isSelected={isAllVisibleSelected}
                  isIndeterminate={isPartiallyVisibleSelected}
                  isDisabled={isBusy || selectableVisibleCount === 0}
                  onChange={toggleVisibleSelection}
                />
              </Table.Column>
              <Table.Column
                className="tunnel-slim-sticky-cell tunnel-slim-sticky-name tunnel-slim-name-column"
                isRowHeader
              >
                Identity
              </Table.Column>
              <Table.Column className="tunnel-slim-sticky-cell tunnel-slim-sticky-status tunnel-slim-status-column">
                Status
              </Table.Column>
              <Table.Column className="tunnel-slim-local-column">Local</Table.Column>
              <Table.Column>Remote</Table.Column>
              <Table.Column className="tunnel-slim-auto-recover-column px-1 text-center whitespace-nowrap">
                Auto recover
              </Table.Column>
              <Table.Column className="tunnel-slim-actions-column px-2 text-right">
                Actions
              </Table.Column>
            </Table.Header>
            <Table.Body>
              {tunnels.map((tunnel) => (
                <TunnelSlimRow
                  key={tunnel.runtimeId}
                  tunnel={tunnel}
                  query={query}
                  runtimeNowUnixSeconds={runtimeNowUnixSeconds}
                  isFavoriteUpdating={favoriteUpdatingIds.has(tunnel.runtimeId)}
                  isAutoRecoverUpdating={autoRecoverUpdatingIds.has(tunnel.runtimeId)}
                  checked={selectedIds.has(tunnel.runtimeId)}
                  isBusy={isBusy}
                  onToggle={onToggle}
                  onStart={onStart}
                  onStop={onStop}
                  onToggleFavorite={onToggleFavorite}
                  onToggleAutoRecover={onToggleAutoRecover}
                  onEdit={onEdit}
                  onDuplicate={onDuplicate}
                  onRemove={onRemove}
                />
              ))}
            </Table.Body>
          </Table.Content>
        </Table.ScrollContainer>
      </Table>
    </section>
  );
}

interface TunnelSlimRowProps {
  tunnel: TunnelView;
  query: string;
  runtimeNowUnixSeconds: number;
  isFavoriteUpdating: boolean;
  isAutoRecoverUpdating: boolean;
  checked: boolean;
  isBusy: boolean;
  onToggle: (id: string) => void;
  onStart: (id: string) => void;
  onStop: (id: string) => void;
  onToggleFavorite: (tunnel: TunnelView) => void;
  onToggleAutoRecover: (tunnel: TunnelView) => void;
  onEdit: (tunnel: TunnelView) => void;
  onDuplicate: (tunnel: TunnelView) => void;
  onRemove: (tunnel: TunnelView) => void;
}

/**
 * スリム一覧内のトンネル 1 件を表示する
 */
const TunnelSlimRow = memo(function TunnelSlimRow({
  tunnel,
  query,
  runtimeNowUnixSeconds,
  isFavoriteUpdating,
  isAutoRecoverUpdating,
  checked,
  isBusy,
  onToggle,
  onStart,
  onStop,
  onToggleFavorite,
  onToggleAutoRecover,
  onEdit,
  onDuplicate,
  onRemove,
}: TunnelSlimRowProps): ReactElement {
  const running = tunnel.status?.state === "running";
  const status = tunnelStatus(tunnel);
  const runtimeInfo = tunnel.status
    ? runtimeDisplayInfo(tunnel.status, runtimeNowUnixSeconds)
    : null;
  const highlightQuery = query.trim();

  return (
    <Table.Row
      className="tunnel-slim-table-row"
      data-selected={checked ? "true" : undefined}
      id={tunnel.runtimeId}
    >
      <Table.Cell className="tunnel-slim-sticky-cell tunnel-slim-sticky-select">
        <SelectionCheckbox
          label={`${tunnel.id} を選択`}
          isSelected={checked}
          isDisabled={isBusy || !tunnel.enabled}
          onChange={() => onToggle(tunnel.runtimeId)}
        />
      </Table.Cell>
      <Table.Cell className="tunnel-slim-sticky-cell tunnel-slim-sticky-name tunnel-slim-name-column">
        <TunnelSlimIdentity
          id={tunnel.id}
          source={tunnel.source}
          isOverridden={tunnel.isOverridden}
          overridePath={tunnel.overridePath}
          query={highlightQuery}
        />
      </Table.Cell>
      <Table.Cell className="tunnel-slim-sticky-cell tunnel-slim-sticky-status tunnel-slim-status-column">
        <StatusBadge
          status={status}
          title={runtimeInfo ? `${runtimeInfo.value} (${runtimeInfo.title})` : undefined}
          ariaLabel={runtimeInfo?.ariaLabel}
        />
      </Table.Cell>
      <Table.Cell className="tunnel-slim-local-column truncate font-mono text-xs">
        <span title={tunnel.local}>
          <HighlightedText text={tunnel.local} query={highlightQuery} />
        </span>
      </Table.Cell>
      <Table.Cell className="truncate font-mono text-xs">
        <span title={tunnel.remote}>
          <HighlightedText text={tunnel.remote} query={highlightQuery} />
        </span>
      </Table.Cell>
      <Table.Cell className="tunnel-slim-auto-recover-column">
        <AutoRecoverSwitch
          tunnel={tunnel}
          isUpdating={isAutoRecoverUpdating}
          isBusy={isBusy}
          onToggle={onToggleAutoRecover}
          compact
        />
      </Table.Cell>
      <Table.Cell className="tunnel-slim-actions-column px-2">
        <div className="flex min-w-0 items-center justify-start gap-2">
          <FavoriteButton
            isFavorite={tunnel.isFavorite}
            className="size-7"
            onPress={() => onToggleFavorite(tunnel)}
            disabled={isBusy || isFavoriteUpdating}
          />
          <IconButton
            label={`${tunnel.id} を開始`}
            variant={running ? "ghost" : "primary"}
            className="h-7 w-7 gap-1.5 min-[72rem]:w-auto min-[72rem]:px-2"
            onPress={() => onStart(tunnel.runtimeId)}
            disabled={isBusy || running || !tunnel.enabled}
          >
            <Play size={13} />
            <span className="hidden min-[72rem]:inline">Start</span>
          </IconButton>
          <IconButton
            label={`${tunnel.id} を停止`}
            variant={running ? "danger" : "outline"}
            className="h-7 w-7 gap-1.5 min-[72rem]:w-auto min-[72rem]:px-2"
            onPress={() => onStop(tunnel.runtimeId)}
            disabled={isBusy || tunnel.status === null}
          >
            <CircleStop size={13} />
            <span className="hidden min-[72rem]:inline">Stop</span>
          </IconButton>
          <IconButton
            label="設定を編集"
            variant="ghost"
            className="size-7"
            onPress={() => onEdit(tunnel)}
            disabled={isBusy}
          >
            <Pencil size={14} />
          </IconButton>
          <IconButton
            label="設定を複製"
            variant="ghost"
            className="size-7"
            onPress={() => onDuplicate(tunnel)}
            disabled={isBusy}
          >
            <Copy size={14} />
          </IconButton>
          <IconButton
            label="設定から削除"
            variant="danger-soft"
            className="size-7"
            onPress={() => onRemove(tunnel)}
            disabled={isBusy}
          >
            <Trash2 size={14} />
          </IconButton>
        </div>
      </Table.Cell>
    </Table.Row>
  );
}, areTunnelSlimRowPropsEqual);

interface TunnelSlimIdentityProps {
  id: string;
  source: ConfigScope;
  isOverridden: boolean;
  overridePath: string | null;
  query: string;
}

/**
 * スリム一覧内の識別名をホバー時に全文確認できる形で表示する
 */
function TunnelSlimIdentity({
  id,
  source,
  isOverridden,
  overridePath,
  query,
}: TunnelSlimIdentityProps): ReactElement {
  return (
    <div className="tunnel-slim-identity">
      <div className="tunnel-slim-identity-name text-sm leading-5 font-bold">
        <HighlightedText text={id} query={query} />
      </div>
      <div aria-hidden className="tunnel-slim-identity-reveal text-sm leading-5 font-bold">
        <HighlightedText text={id} query={query} />
      </div>
      <div className="mt-1 flex items-center gap-1">
        <span className="inline-flex h-4 max-w-full items-center truncate rounded-sm bg-muted px-1.5 text-[10px] leading-4 font-semibold text-foreground/55">
          <HighlightedText text={source} query={query} />
        </span>
        {isOverridden ? <OverrideBadge overridePath={overridePath} compact /> : null}
      </div>
    </div>
  );
}

interface OverrideBadgeProps {
  overridePath: string | null;
  compact?: boolean;
}

/**
 * local override の適用状態を差分アイコン付きバッジで表示する
 */
function OverrideBadge({ overridePath, compact = false }: OverrideBadgeProps): ReactElement {
  return (
    <Chip
      className={
        compact
          ? "h-4 shrink-0 gap-0.5 rounded-sm border-violet-500/40 bg-violet-500/15 px-1.5 py-0 text-[10px] leading-4 font-semibold text-violet-800"
          : "shrink-0 gap-1 border-violet-500/40 bg-violet-500/15 text-violet-800"
      }
      color="accent"
      size="sm"
      variant="soft"
      title={overridePath ?? undefined}
    >
      <FileDiff aria-hidden size={compact ? 10 : 12} />
      Overridden
    </Chip>
  );
}

interface EmptyStateProps {
  title: string;
  children: ReactNode;
  action?: ReactNode;
}

/**
 * 空状態を表示する
 */
function EmptyState({ title, children, action }: EmptyStateProps): ReactElement {
  return (
    <section className="rounded-xl border border-dashed border-border bg-card/70 shadow-sm">
      <div className="flex min-h-40 flex-col items-center justify-center gap-2 px-5 py-8 text-center">
        <div className="rounded-lg bg-muted p-3 text-foreground/50">
          <ListFilter size={22} />
        </div>
        <h2 className="text-base font-bold">{title}</h2>
        <p className="max-w-md text-sm text-foreground/60">{children}</p>
        {action ? <div className="mt-2">{action}</div> : null}
      </div>
    </section>
  );
}

interface TunnelCardProps {
  tunnel: TunnelView;
  query: string;
  homePath: string | null;
  runtimeNowUnixSeconds: number;
  isFavoriteUpdating: boolean;
  isAutoRecoverUpdating: boolean;
  checked: boolean;
  isBusy: boolean;
  onToggle: (id: string) => void;
  onStart: (id: string) => void;
  onStop: (id: string) => void;
  onToggleFavorite: (tunnel: TunnelView) => void;
  onToggleAutoRecover: (tunnel: TunnelView) => void;
  onEdit: (tunnel: TunnelView) => void;
  onDuplicate: (tunnel: TunnelView) => void;
  onRemove: (tunnel: TunnelView) => void;
}

/**
 * トンネル 1 件の操作カードを表示する
 */
const TunnelCard = memo(function TunnelCard({
  tunnel,
  query,
  homePath,
  runtimeNowUnixSeconds,
  isFavoriteUpdating,
  isAutoRecoverUpdating,
  checked,
  isBusy,
  onToggle,
  onStart,
  onStop,
  onToggleFavorite,
  onToggleAutoRecover,
  onEdit,
  onDuplicate,
  onRemove,
}: TunnelCardProps): ReactElement {
  const running = tunnel.status?.state === "running";
  const status = tunnelStatus(tunnel);
  const highlightQuery = query.trim();
  const sourceDisplayPath = formatPathForDisplay(tunnel.sourcePath, homePath);
  const runtimeInfo = tunnel.status
    ? runtimeDisplayInfo(tunnel.status, runtimeNowUnixSeconds)
    : null;
  const statusBorderClassName =
    status === "running"
      ? "border-l-success"
      : status === "stale"
        ? "border-l-warning"
        : "border-l-default";

  return (
    <Card
      variant="secondary"
      className={`tunnel-card-selection flex h-full flex-col border-l-4 transition ${statusBorderClassName} ${
        checked ? "bg-primary/[0.04]" : "bg-card"
      }`}
      data-selected={checked ? "true" : undefined}
    >
      <div className="flex h-full flex-col gap-3 p-4">
        <div className="flex items-start justify-between gap-3">
          <Checkbox
            className="min-w-0 flex-1 items-start gap-3"
            isSelected={checked}
            isDisabled={isBusy || !tunnel.enabled}
            onChange={() => onToggle(tunnel.runtimeId)}
          >
            <Checkbox.Control className="mt-1">
              <Checkbox.Indicator />
            </Checkbox.Control>
            <Checkbox.Content className="min-w-0">
              <span className="block truncate text-base leading-6 font-bold">
                <HighlightedText text={tunnel.id} query={highlightQuery} />
              </span>
              <span className="mt-0.5 block truncate text-xs text-foreground/50">
                <HighlightedText text={sourceDisplayPath} query={highlightQuery} />
              </span>
            </Checkbox.Content>
          </Checkbox>
          <div className="flex shrink-0 items-center gap-1">
            {tunnel.isOverridden ? <OverrideBadge overridePath={tunnel.overridePath} /> : null}
            <FavoriteButton
              isFavorite={tunnel.isFavorite}
              onPress={() => onToggleFavorite(tunnel)}
              disabled={isBusy || isFavoriteUpdating}
            />
            <StatusBadge status={status} />
          </div>
        </div>

        <p className="min-h-10 text-sm leading-5 text-foreground/60 [overflow-wrap:anywhere]">
          <HighlightedText text={tunnel.description ?? "No description"} query={highlightQuery} />
        </p>

        <TagList tags={tunnel.tags} query={highlightQuery} />
        <EndpointList tunnel={tunnel} query={highlightQuery} />

        <div className="grid grid-cols-2 gap-2 text-xs xl:grid-cols-4">
          <MetaItem label="Source" value={tunnel.source} query={highlightQuery} />
          <MetaItem
            label="Runtime"
            value={runtimeInfo?.value ?? "none"}
            title={runtimeInfo?.title}
            ariaLabel={runtimeInfo?.ariaLabel}
          />
          <MetaItem label="Connect" value={`${tunnel.timeouts.connectTimeoutSeconds}s`} />
          <MetaItem label="Grace" value={`${tunnel.timeouts.startGraceMilliseconds}ms`} />
        </div>

        <AutoRecoverSwitch
          tunnel={tunnel}
          isUpdating={isAutoRecoverUpdating}
          isBusy={isBusy}
          onToggle={onToggleAutoRecover}
        />

        <div className="mt-auto flex items-center justify-end gap-2 pt-1">
          <HeroButton
            type="button"
            variant={running ? "ghost" : "primary"}
            size="sm"
            onPress={() => onStart(tunnel.runtimeId)}
            isDisabled={isBusy || running || !tunnel.enabled}
          >
            <Play size={15} />
            Start
          </HeroButton>
          <HeroButton
            type="button"
            variant={running ? "danger" : "outline"}
            size="sm"
            onPress={() => onStop(tunnel.runtimeId)}
            isDisabled={isBusy || tunnel.status === null}
          >
            <CircleStop size={15} />
            Stop
          </HeroButton>
          <IconButton
            label="設定を編集"
            variant="ghost"
            onPress={() => onEdit(tunnel)}
            disabled={isBusy}
          >
            <Pencil size={16} />
          </IconButton>
          <IconButton
            label="設定を複製"
            variant="ghost"
            onPress={() => onDuplicate(tunnel)}
            disabled={isBusy}
          >
            <Copy size={16} />
          </IconButton>
          <IconButton
            label="設定から削除"
            variant="danger-soft"
            onPress={() => onRemove(tunnel)}
            disabled={isBusy}
          >
            <Trash2 size={16} />
          </IconButton>
        </div>
      </div>
    </Card>
  );
}, areTunnelCardPropsEqual);

interface AutoRecoverSwitchProps {
  tunnel: TunnelView;
  isUpdating: boolean;
  isBusy: boolean;
  onToggle: (tunnel: TunnelView) => void;
  compact?: boolean;
}

/**
 * トンネル単位の自動復旧トグルを表示する
 */
function AutoRecoverSwitch({
  tunnel,
  isUpdating,
  isBusy,
  onToggle,
  compact = false,
}: AutoRecoverSwitchProps): ReactElement {
  const label = `${tunnel.id} の Auto recover を切り替え`;
  const className = compact
    ? "justify-center"
    : "rounded-lg border border-border bg-muted/35 px-2.5 py-2";

  return (
    <Switch
      size="sm"
      isSelected={tunnel.autoRecoverEnabled}
      isDisabled={isBusy || !tunnel.enabled}
      onChange={() => {
        if (!isUpdating) {
          onToggle(tunnel);
        }
      }}
      className={className}
    >
      <Switch.Content className={compact ? "sr-only" : undefined}>
        <span className="text-xs font-semibold text-foreground/70">Auto recover</span>
      </Switch.Content>
      <Switch.Control aria-busy={isUpdating} aria-label={label}>
        <Switch.Thumb />
      </Switch.Control>
    </Switch>
  );
}

interface MetaItemProps {
  label: string;
  value: string;
  query?: string;
  title?: string;
  ariaLabel?: string;
}

/**
 * トンネルカード内の補助情報を一定幅で表示する
 */
function MetaItem({ label, value, query = "", title, ariaLabel }: MetaItemProps): ReactElement {
  return (
    <div className="min-w-0 rounded-lg border border-border bg-muted/35 px-2.5 py-2">
      <div className="font-semibold text-foreground/50">{label}</div>
      <div
        className="mt-1 truncate font-mono text-foreground/80"
        title={title ?? value}
        aria-label={ariaLabel}
      >
        <HighlightedText text={value} query={query} />
      </div>
    </div>
  );
}

interface RuntimeSummaryProps {
  status: RuntimeStatusView;
  nowUnixSeconds: number;
  className?: string;
}

/**
 * runtime の PID と起動経過を短い補助情報として表示する
 */
const RuntimeSummary = memo(function RuntimeSummary({
  status,
  nowUnixSeconds,
  className = "",
}: RuntimeSummaryProps): ReactElement {
  const runtimeInfo = runtimeDisplayInfo(status, nowUnixSeconds);

  return (
    <div className={className} title={runtimeInfo.title} aria-label={runtimeInfo.ariaLabel}>
      {runtimeInfo.value}
    </div>
  );
}, areRuntimeSummaryPropsEqual);

interface StatusBadgeProps {
  ariaLabel?: string;
  status: TunnelStatus;
  title?: string;
}

/**
 * トンネル状態のチップを表示する
 */
const StatusBadge = memo(function StatusBadge({
  ariaLabel,
  status,
  title,
}: StatusBadgeProps): ReactElement {
  const color = status === "running" ? "success" : status === "stale" ? "warning" : "default";

  return (
    <Chip
      color={color}
      size="sm"
      variant={status === "idle" || status === "disabled" ? "secondary" : "soft"}
      title={title}
      aria-label={ariaLabel}
    >
      {status}
    </Chip>
  );
});

interface TagListProps {
  tags: string[];
  query: string;
}

/**
 * タグ一覧を表示する
 */
function TagList({ tags, query }: TagListProps): ReactElement {
  if (tags.length === 0) {
    return <div className="min-h-6 text-xs leading-6 text-foreground/50">No tags</div>;
  }

  return (
    <div className="flex min-h-6 flex-wrap items-center gap-1">
      {tags.map((tag) => (
        <Chip className="min-w-0" color="accent" key={tag} size="sm" variant="soft" title={tag}>
          <span className="block min-w-0 truncate">
            <HighlightedText text={tag} query={query} />
          </span>
        </Chip>
      ))}
    </div>
  );
}

interface EndpointListProps {
  tunnel: TunnelView;
  query: string;
}

/**
 * 接続先情報を表示する
 */
function EndpointList({ tunnel, query }: EndpointListProps): ReactElement {
  return (
    <div className="rounded-lg border border-border bg-muted/35 p-2.5">
      <div className="grid gap-2 xl:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)_auto_minmax(0,1fr)] xl:items-center">
        <EndpointNode
          icon={<Monitor size={15} />}
          label="Local"
          value={tunnel.local}
          query={query}
        />
        <RouteConnector />
        <EndpointNode
          icon={<Server size={15} />}
          label="Remote"
          value={tunnel.remote}
          query={query}
        />
        <RouteConnector />
        <EndpointNode icon={<KeyRound size={15} />} label="SSH" value={tunnel.ssh} query={query} />
      </div>
    </div>
  );
}

interface EndpointNodeProps {
  icon: ReactNode;
  label: string;
  value: string;
  query?: string;
}

/**
 * 接続先情報の 1 区間を表示する
 */
function EndpointNode({ icon, label, value, query = "" }: EndpointNodeProps): ReactElement {
  return (
    <div className="min-w-0 rounded-lg border border-border bg-card px-2.5 py-2">
      <div className="flex min-w-0 items-center gap-2 text-xs font-semibold text-foreground/55">
        <span className="shrink-0">{icon}</span>
        <span className="min-w-0 truncate">{label}</span>
      </div>
      <div className="mt-1 truncate font-mono text-xs text-foreground/90" title={value}>
        <HighlightedText text={value} query={query} />
      </div>
    </div>
  );
}

interface HighlightedTextProps {
  text: string;
  query: string;
}

/**
 * 検索語に一致する部分へ強調表示を適用する
 */
const HighlightedText = memo(function HighlightedText({
  text,
  query,
}: HighlightedTextProps): ReactElement {
  const normalizedQuery = query.trim().toLowerCase();

  if (normalizedQuery.length === 0) {
    return <>{text}</>;
  }

  return (
    <>
      {splitTextBySearchQuery(text, normalizedQuery).map((part, index) =>
        part.isMatch ? (
          <mark
            key={`${part.text}:${index}`}
            className="rounded bg-warning/25 px-0.5 text-foreground"
          >
            {part.text}
          </mark>
        ) : (
          <span key={`${part.text}:${index}`}>{part.text}</span>
        ),
      )}
    </>
  );
});

interface RouteConnectorProps {
  horizontalAt?: "lg" | "xl";
}

/**
 * 接続経路の方向を表示する
 */
function RouteConnector({ horizontalAt = "xl" }: RouteConnectorProps): ReactElement {
  const verticalClassName = horizontalAt === "lg" ? "lg:hidden" : "xl:hidden";
  const horizontalClassName = horizontalAt === "lg" ? "hidden lg:block" : "hidden xl:block";

  return (
    <div className="flex items-center justify-center text-foreground/35 xl:w-5" aria-hidden="true">
      <div className={`h-3 border-l border-foreground/20 ${verticalClassName}`} />
      <ArrowRight className={horizontalClassName} size={15} />
    </div>
  );
}

interface TrackedPanelProps {
  dashboard: DashboardState | null;
  runtimeNowUnixSeconds: number;
  isCollapsed: boolean;
  panelRef: RefObject<HTMLDivElement | null>;
  isBusy: boolean;
  onToggleCollapsed: () => void;
  onStart: (id: string) => void;
  onStop: (target: OperationTarget) => void;
}

/**
 * 状態ファイルで追跡中のトンネルを表示する
 */
function TrackedPanel({
  dashboard,
  runtimeNowUnixSeconds,
  isCollapsed,
  panelRef,
  isBusy,
  onToggleCollapsed,
  onStart,
  onStop,
}: TrackedPanelProps): ReactElement | null {
  if (dashboard === null || dashboard.trackedTunnels.length === 0) {
    return null;
  }

  return (
    <section className="pointer-events-none relative z-0 min-h-0">
      <div
        ref={panelRef}
        className="pointer-events-auto mx-auto flex max-h-full w-full max-w-[96rem] flex-col overflow-hidden rounded-xl border border-foreground/15 bg-card shadow-2xl ring-1 ring-foreground/5 backdrop-blur"
      >
        <HeroButton
          type="button"
          variant="ghost"
          fullWidth
          className="h-auto shrink-0 justify-between gap-3 rounded-none bg-card px-3 py-2.5 text-left hover:bg-muted/60"
          onPress={onToggleCollapsed}
          aria-expanded={!isCollapsed}
        >
          <span className="flex min-w-0 items-center gap-2">
            <span className="rounded-md border border-foreground/10 bg-primary/10 p-1.5 text-foreground shadow-sm">
              <Activity className="shrink-0" size={16} />
            </span>
            <span className="truncate text-sm font-bold text-foreground">Tracked runtime</span>
            <Chip
              className="border border-foreground/10 bg-primary/15 text-foreground"
              color="accent"
              size="sm"
              variant="soft"
            >
              {dashboard.trackedTunnels.length}
            </Chip>
          </span>
          <span className="flex shrink-0 items-center gap-2 rounded-md bg-muted px-2 py-1 text-xs font-semibold text-foreground/75 ring-1 ring-foreground/10">
            {isCollapsed ? "Show" : "Hide"}
            {isCollapsed ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
          </span>
        </HeroButton>

        {!isCollapsed ? (
          <div className="min-h-0 max-h-44 overflow-auto border-t border-border bg-card">
            <Table variant="secondary">
              <Table.ScrollContainer>
                <Table.Content aria-label="Tracked runtime tunnels">
                  <Table.Header>
                    <Table.Column isRowHeader>Name</Table.Column>
                    <Table.Column>Endpoint</Table.Column>
                    <Table.Column>Status</Table.Column>
                    <Table.Column className="text-right">Actions</Table.Column>
                  </Table.Header>
                  <Table.Body>
                    {dashboard.trackedTunnels.map((tracked) => {
                      const isStale = tracked.status.state === "stale";

                      return (
                        <Table.Row id={tracked.runtimeKey} key={tracked.runtimeKey}>
                          <Table.Cell className="max-w-64 font-bold">
                            <div className="truncate" title={tracked.id}>
                              {tracked.id}
                            </div>
                            <div className="text-[0.65rem] font-normal text-foreground/50">
                              {tracked.runtimeScope}
                            </div>
                          </Table.Cell>
                          <Table.Cell className="max-w-md truncate font-mono text-xs">
                            {tracked.local} {" -> "} {tracked.remote}
                          </Table.Cell>
                          <Table.Cell>
                            <div className="flex flex-col items-start gap-1">
                              <StatusBadge status={tracked.status.state} />
                              <RuntimeSummary
                                status={tracked.status}
                                nowUnixSeconds={runtimeNowUnixSeconds}
                                className="max-w-40 truncate font-mono text-[0.65rem] text-foreground/50"
                              />
                            </div>
                          </Table.Cell>
                          <Table.Cell className="text-right">
                            <div className="flex min-w-max items-center justify-end gap-1">
                              {isStale ? (
                                <HeroButton
                                  type="button"
                                  variant="primary"
                                  size="sm"
                                  onPress={() => onStart(tracked.runtimeId)}
                                  isDisabled={isBusy}
                                >
                                  <Play size={13} />
                                  Start
                                </HeroButton>
                              ) : null}
                              <HeroButton
                                type="button"
                                variant="outline"
                                size="sm"
                                onPress={() =>
                                  onStop({
                                    id: tracked.id,
                                    runtimeId: tracked.runtimeId,
                                    runtimeScope: tracked.runtimeScope,
                                  })
                                }
                                isDisabled={isBusy}
                              >
                                <CircleStop size={13} />
                                Stop
                              </HeroButton>
                            </div>
                          </Table.Cell>
                        </Table.Row>
                      );
                    })}
                  </Table.Body>
                </Table.Content>
              </Table.ScrollContainer>
            </Table>
          </div>
        ) : null}
      </div>
    </section>
  );
}

interface TunnelFormProps {
  form: TunnelFormState;
  feedback: AppMessage | null;
  canUseLocal: boolean;
  isBusy: boolean;
  onChange: (field: keyof TunnelFormState, value: TunnelFormState[keyof TunnelFormState]) => void;
  onSubmit: (event: FormEvent<HTMLFormElement>) => void;
  onOpenSettings: () => void;
  onBrowseIdentityFile: () => void;
}

interface FormFeedbackProps {
  feedback: AppMessage | null;
}

/**
 * フォーム送信に紐づくフィードバックを表示する
 */
function FormFeedback({ feedback }: FormFeedbackProps): ReactElement | null {
  if (feedback === null) {
    return null;
  }

  return (
    <div className="xl:col-span-3">
      <AlertMessage kind={feedback.kind}>{feedback.text}</AlertMessage>
    </div>
  );
}

/**
 * 設定追加フォームを表示する
 */
function TunnelForm({
  form,
  feedback,
  canUseLocal,
  isBusy,
  onChange,
  onSubmit,
  onOpenSettings,
  onBrowseIdentityFile,
}: TunnelFormProps): ReactElement {
  const localUnavailable = !canUseLocal;

  return (
    <form
      className="overflow-hidden rounded-xl border border-border bg-card shadow-sm"
      onSubmit={onSubmit}
    >
      <div className="flex flex-col gap-3 border-b border-border px-4 py-3 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex items-center gap-2">
          <CirclePlus className="text-foreground/70" size={16} />
          <h2 className="text-sm font-semibold">Add tunnel</h2>
        </div>

        <div className="grid w-full grid-cols-2 gap-0.5 rounded-lg border border-border bg-muted p-0.5 sm:w-72">
          <HeroButton
            type="button"
            variant={form.scope === "local" ? "primary" : "ghost"}
            size="sm"
            fullWidth
            onPress={() => onChange("scope", "local")}
            isDisabled={localUnavailable}
            className="justify-center"
          >
            Local
          </HeroButton>
          <HeroButton
            type="button"
            variant={form.scope === "global" ? "primary" : "ghost"}
            size="sm"
            fullWidth
            onPress={() => onChange("scope", "global")}
            className="justify-center"
          >
            Global
          </HeroButton>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-4 bg-muted/25 p-4 xl:grid-cols-3">
        {localUnavailable && form.scope === "local" ? (
          <div className="xl:col-span-3">
            <AlertMessage kind="warning">
              <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                <span>local 設定に追加するには Settings でワークスペースを選択してください。</span>
                <HeroButton
                  type="button"
                  variant="outline"
                  size="sm"
                  onPress={onOpenSettings}
                  isDisabled={isBusy}
                >
                  <Settings2 size={13} />
                  Settings
                </HeroButton>
              </div>
            </AlertMessage>
          </div>
        ) : null}
        <FormFeedback feedback={feedback} />
        <TunnelDraftSummary form={form} />
        <section className="flex flex-col gap-3">
          <h3 className="text-xs font-medium text-muted-foreground">Identity</h3>
          <TextField
            label="Name"
            value={form.id}
            onChange={(value) => onChange("id", value)}
            required
          />
          <TextField
            label="Description"
            value={form.description}
            onChange={(value) => onChange("description", value)}
          />
          <TextField
            label="Tags"
            value={form.tags}
            onChange={(value) => onChange("tags", value)}
            placeholder="dev,project-a"
          />
        </section>

        <section className="flex flex-col gap-3 border-t border-border pt-4 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-4">
          <h3 className="text-xs font-medium text-muted-foreground">Routing</h3>
          <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
            <TextField
              label="Local host"
              value={form.localHost}
              onChange={(value) => onChange("localHost", value)}
              required
            />
            <TextField
              label="Local port"
              value={form.localPort}
              onChange={(value) => onChange("localPort", value)}
              inputMode="numeric"
              required
            />
          </div>
          <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
            <TextField
              label="Remote host"
              value={form.remoteHost}
              onChange={(value) => onChange("remoteHost", value)}
              required
            />
            <TextField
              label="Remote port"
              value={form.remotePort}
              onChange={(value) => onChange("remotePort", value)}
              inputMode="numeric"
              required
            />
          </div>
        </section>

        <section className="flex flex-col gap-3 border-t border-border pt-4 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-4">
          <h3 className="text-xs font-medium text-muted-foreground">SSH</h3>
          <TextField
            label="SSH user"
            value={form.sshUser}
            onChange={(value) => onChange("sshUser", value)}
            required
          />
          <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
            <TextField
              label="SSH host"
              value={form.sshHost}
              onChange={(value) => onChange("sshHost", value)}
              required
            />
            <TextField
              label="SSH port"
              value={form.sshPort}
              onChange={(value) => onChange("sshPort", value)}
              inputMode="numeric"
            />
          </div>
          <div className="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-2">
            <TextField
              label="Identity file"
              value={form.identityFile}
              onChange={(value) => onChange("identityFile", value)}
              placeholder="~/.ssh/id_ed25519"
            />
            <HeroButton
              type="button"
              variant="outline"
              size="sm"
              className="mb-0"
              onPress={onBrowseIdentityFile}
              isDisabled={isBusy}
            >
              <FolderOpen size={15} />
              Browse
            </HeroButton>
          </div>
        </section>
      </div>

      <div className="flex justify-end border-t border-border px-4 py-3">
        <HeroButton
          type="submit"
          variant="primary"
          size="sm"
          isDisabled={isBusy || (localUnavailable && form.scope === "local")}
        >
          <CirclePlus size={16} />
          Add tunnel
        </HeroButton>
      </div>
    </form>
  );
}

interface TunnelDraftSummaryProps {
  form: TunnelFormState;
}

/**
 * 追加フォームの入力内容を接続経路として要約する
 */
function TunnelDraftSummary({ form }: TunnelDraftSummaryProps): ReactElement {
  const tunnelName = form.id.trim() || "Untitled tunnel";

  return (
    <section className="rounded-lg border border-border bg-card p-3 xl:col-span-3">
      <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_minmax(22rem,34rem)] lg:items-center">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-xs font-medium text-muted-foreground">Draft route</span>
            <Chip size="sm" variant="soft">
              {form.scope}
            </Chip>
          </div>
          <h3 className="mt-1 truncate text-sm font-semibold" title={tunnelName}>
            {tunnelName}
          </h3>
        </div>
        <div className="grid min-w-0 gap-2 lg:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)_auto_minmax(0,1fr)] lg:items-center">
          <EndpointNode
            icon={<Monitor size={15} />}
            label="Local"
            value={formatDraftEndpoint(form.localHost, form.localPort, "local host:port")}
          />
          <RouteConnector horizontalAt="lg" />
          <EndpointNode
            icon={<Server size={15} />}
            label="Remote"
            value={formatDraftEndpoint(form.remoteHost, form.remotePort, "remote host:port")}
          />
          <RouteConnector horizontalAt="lg" />
          <EndpointNode
            icon={<KeyRound size={15} />}
            label="SSH"
            value={formatDraftEndpoint(form.sshHost, form.sshPort, "ssh host:port")}
          />
        </div>
      </div>
    </section>
  );
}

interface DuplicateTunnelDraftSummaryProps {
  form: DuplicateTunnelFormState;
}

interface DuplicateScopeTransferProps {
  tunnel: TunnelView;
  form: DuplicateTunnelFormState;
  paths: WorkspaceSelection;
  homePath: string | null;
  canUseLocal: boolean;
  onChange: (field: DuplicateTunnelEditableField, value: string) => void;
}

interface DuplicateScopeNodeProps {
  label: "From";
  scope: ConfigScope;
  name: string;
  path: string;
  homePath: string | null;
}

interface DuplicateTargetScopeNodeProps {
  form: DuplicateTunnelFormState;
  path: string;
  homePath: string | null;
  canUseLocal: boolean;
  onChange: (field: DuplicateTunnelEditableField, value: string) => void;
}

/**
 * 複製フォームの入力内容と引き継ぎ先を接続経路として要約する
 */
function DuplicateTunnelDraftSummary({ form }: DuplicateTunnelDraftSummaryProps): ReactElement {
  return (
    <section className="rounded-lg border border-border bg-card p-3 xl:col-span-3">
      <div className="grid min-w-0 gap-2 lg:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)_auto_minmax(0,1fr)] lg:items-center">
        <EndpointNode
          icon={<Monitor size={15} />}
          label="Local"
          value={formatDraftEndpoint(form.localHost, form.localPort, "local host:port")}
        />
        <RouteConnector horizontalAt="lg" />
        <EndpointNode
          icon={<Server size={15} />}
          label="Remote"
          value={formatDraftEndpoint(form.remoteHost, form.remotePort, "remote host:port")}
        />
        <RouteConnector horizontalAt="lg" />
        <EndpointNode
          icon={<KeyRound size={15} />}
          label="SSH"
          value={formatDraftEndpoint(form.sshHost, form.sshPort, "ssh host:port")}
        />
      </div>
    </section>
  );
}

/**
 * 複製元から複製先への保存先を表示する
 */
function DuplicateScopeTransfer({
  tunnel,
  form,
  paths,
  homePath,
  canUseLocal,
  onChange,
}: DuplicateScopeTransferProps): ReactElement {
  const targetPath = configPathForScopeDisplay(paths, form.scope);

  return (
    <section className="rounded-lg border border-border bg-card p-3 xl:col-span-3">
      <div className="grid gap-2 lg:grid-cols-[minmax(0,1fr)_2.5rem_minmax(0,1fr)] lg:items-stretch">
        <DuplicateScopeNode
          label="From"
          scope={tunnel.source}
          name={tunnel.id}
          path={tunnel.sourcePath}
          homePath={homePath}
        />

        <div className="flex items-center justify-center text-foreground/35" aria-hidden="true">
          <ArrowRight className="rotate-90 lg:rotate-0" size={18} />
        </div>

        <DuplicateTargetScopeNode
          form={form}
          path={targetPath}
          homePath={homePath}
          canUseLocal={canUseLocal}
          onChange={onChange}
        />
      </div>
    </section>
  );
}

/**
 * 複製元または複製先の設定ファイル情報を表示する
 */
function DuplicateScopeNode({
  label,
  scope,
  name,
  path,
  homePath,
}: DuplicateScopeNodeProps): ReactElement {
  const displayPath =
    path.trim().length > 0 ? formatPathForDisplay(path, homePath) : "Not selected";

  return (
    <div className="flex min-w-0 flex-col rounded-lg border border-border bg-muted/25 p-3">
      <div className="min-w-0">
        <div className="flex min-h-10 flex-wrap items-center gap-2">
          <span className="text-xs font-medium text-muted-foreground">{label}</span>
          <Chip size="sm" variant="soft">
            {scope}
          </Chip>
        </div>
        <h4 className="mt-3 truncate text-sm font-semibold" title={name}>
          {name}
        </h4>
        <p
          className="mt-1 break-all font-mono text-xs text-foreground/55"
          title={path.trim().length > 0 ? path : displayPath}
        >
          {displayPath}
        </p>
      </div>
    </div>
  );
}

/**
 * 複製先の scope 切替と保存先情報を表示する
 */
function DuplicateTargetScopeNode({
  form,
  path,
  homePath,
  canUseLocal,
  onChange,
}: DuplicateTargetScopeNodeProps): ReactElement {
  const displayPath =
    path.trim().length > 0 ? formatPathForDisplay(path, homePath) : "Not selected";
  const targetName = form.id.trim() || "Untitled tunnel";

  return (
    <div className="flex min-w-0 flex-col rounded-lg border border-accent/35 bg-accent/5 p-3">
      <div className="flex min-h-10 flex-col gap-4 sm:flex-row sm:items-center">
        <span className="text-xs font-medium text-muted-foreground">To</span>
        <div className="grid w-full grid-cols-2 gap-0.5 rounded-lg border border-border bg-muted p-0.5 sm:w-44">
          <HeroButton
            type="button"
            variant={form.scope === "local" ? "primary" : "ghost"}
            size="sm"
            fullWidth
            onPress={() => onChange("scope", "local")}
            isDisabled={!canUseLocal}
            className="justify-center"
          >
            Local
          </HeroButton>
          <HeroButton
            type="button"
            variant={form.scope === "global" ? "primary" : "ghost"}
            size="sm"
            fullWidth
            onPress={() => onChange("scope", "global")}
            className="justify-center"
          >
            Global
          </HeroButton>
        </div>
      </div>
      <div className="mt-3 min-w-0">
        <h4 className="truncate text-sm font-semibold" title={targetName}>
          {targetName}
        </h4>
        <p
          className="mt-1 break-all font-mono text-xs text-foreground/55"
          title={path.trim().length > 0 ? path : displayPath}
        >
          {displayPath}
        </p>
      </div>
    </div>
  );
}

interface TextFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  inputMode?: "text" | "numeric";
  required?: boolean;
  disabled?: boolean;
}

/**
 * ラベル付き入力欄を表示する
 */
function TextField({
  label,
  value,
  onChange,
  placeholder,
  inputMode = "text",
  required = false,
  disabled = false,
}: TextFieldProps): ReactElement {
  return (
    <HeroTextField
      className="w-full gap-1"
      isDisabled={disabled}
      isRequired={required}
      variant="secondary"
    >
      <HeroLabel className="text-xs font-semibold text-foreground/70">{label}</HeroLabel>
      <HeroInput
        className="h-9 w-full"
        fullWidth
        variant="secondary"
        value={value}
        onChange={(event: ChangeEvent<HTMLInputElement>) => onChange(event.target.value)}
        placeholder={placeholder}
        inputMode={inputMode}
        required={required}
        disabled={disabled}
      />
    </HeroTextField>
  );
}

interface TextAreaFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  required?: boolean;
}

/**
 * 複数行のラベル付き入力欄を表示する
 */
function TextAreaField({
  label,
  value,
  onChange,
  placeholder,
  required = false,
}: TextAreaFieldProps): ReactElement {
  return (
    <HeroTextField className="w-full gap-1" isRequired={required} variant="secondary">
      <HeroLabel className="text-xs font-semibold text-foreground/70">{label}</HeroLabel>
      <textarea
        className="min-h-32 w-full resize-y rounded-md border border-input bg-card px-3 py-2 font-mono text-sm shadow-sm transition-[border-color,box-shadow] placeholder:text-muted-foreground focus-visible:border-ring focus-visible:outline-none focus-visible:ring-[3px] focus-visible:ring-ring/20 disabled:cursor-not-allowed disabled:opacity-50"
        value={value}
        onChange={(event: ChangeEvent<HTMLTextAreaElement>) => onChange(event.target.value)}
        placeholder={placeholder}
        required={required}
      />
    </HeroTextField>
  );
}

interface ConfirmRemoveModalProps {
  tunnel: TunnelView | null;
  isBusy: boolean;
  onCancel: () => void;
  onConfirm: (tunnel: TunnelView) => void;
}

interface EditTunnelModalProps {
  tunnel: TunnelView | null;
  layer: ConfigEditLayer;
  form: TunnelFormState;
  localOverridePath: string;
  homePath: string | null;
  feedback: AppMessage | null;
  isBusy: boolean;
  onChange: (field: keyof TunnelFormState, value: TunnelFormState[keyof TunnelFormState]) => void;
  onLayerChange: (layer: ConfigEditLayer) => void;
  onRemoveOverride: (tunnel: TunnelView) => void;
  onCancel: () => void;
  onSubmit: (event: FormEvent<HTMLFormElement>) => void;
  onBrowseIdentityFile: () => void;
}

/**
 * 既存トンネル設定の編集モーダルを表示する
 */
function EditTunnelModal({
  tunnel,
  layer,
  form,
  localOverridePath,
  homePath,
  feedback,
  isBusy,
  onChange,
  onLayerChange,
  onRemoveOverride,
  onCancel,
  onSubmit,
  onBrowseIdentityFile,
}: EditTunnelModalProps): ReactElement | null {
  if (tunnel === null) {
    return null;
  }

  const selectedPath = layer === "override" ? localOverridePath : tunnel.sourcePath;
  const sourceDisplayPath = formatPathForDisplay(selectedPath, homePath);

  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open && !isBusy) {
          onCancel();
        }
      }}
    >
      <Modal.Backdrop variant="blur" isDismissable={!isBusy}>
        <Modal.Container placement="center" scroll="inside" size="lg" className="px-4 py-4 sm:px-6">
          <Modal.Dialog className="w-full max-w-5xl overflow-hidden p-0">
            <form onSubmit={onSubmit}>
              <div className="flex flex-col gap-3 border-b border-border px-5 py-4 sm:flex-row sm:items-center sm:justify-between">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <Pencil className="text-foreground/70" size={18} />
                    <h3 className="text-base font-semibold">Edit tunnel</h3>
                    <Chip color="accent" size="sm" variant="soft">
                      {tunnel.source}
                    </Chip>
                  </div>
                  <p
                    className="mt-1 truncate font-mono text-xs text-foreground/55"
                    title={selectedPath}
                  >
                    {sourceDisplayPath}
                  </p>
                </div>
                {tunnel.source === "local" ? (
                  <div className="grid w-full grid-cols-2 gap-0.5 rounded-lg border border-border bg-muted p-0.5 sm:w-72">
                    <HeroButton
                      type="button"
                      variant={layer === "override" ? "primary" : "ghost"}
                      size="sm"
                      fullWidth
                      onPress={() => onLayerChange("override")}
                      isDisabled={isBusy}
                      className="justify-center"
                    >
                      Personal override
                    </HeroButton>
                    <HeroButton
                      type="button"
                      variant={layer === "shared" ? "primary" : "ghost"}
                      size="sm"
                      fullWidth
                      onPress={() => onLayerChange("shared")}
                      isDisabled={isBusy}
                      className="justify-center"
                    >
                      Shared config
                    </HeroButton>
                  </div>
                ) : null}
              </div>

              <div className="max-h-[calc(100vh-13rem)] overflow-y-auto bg-muted/25 p-4">
                <div className="grid grid-cols-1 gap-4 xl:grid-cols-3">
                  <FormFeedback feedback={feedback} />
                  <TunnelDraftSummary form={form} />
                  <section className="flex flex-col gap-3">
                    <h4 className="text-xs font-medium text-muted-foreground">Identity</h4>
                    <div className="rounded-lg border border-border bg-card px-3 py-2">
                      <Switch
                        size="sm"
                        isSelected={form.enabled}
                        onChange={(selected) => onChange("enabled", selected)}
                        className="w-full justify-between"
                      >
                        <Switch.Content>
                          <span className="text-sm font-semibold">Enabled</span>
                        </Switch.Content>
                        <Switch.Control>
                          <Switch.Thumb />
                        </Switch.Control>
                      </Switch>
                    </div>
                    <TextField
                      label="Name"
                      value={form.id}
                      onChange={(value) => onChange("id", value)}
                      required
                      disabled={layer === "override"}
                    />
                    <TextField
                      label="Description"
                      value={form.description}
                      onChange={(value) => onChange("description", value)}
                    />
                    <TextField
                      label="Tags"
                      value={form.tags}
                      onChange={(value) => onChange("tags", value)}
                      placeholder="dev,project-a"
                    />
                  </section>

                  <section className="flex flex-col gap-3 border-t border-border pt-4 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-4">
                    <h4 className="text-xs font-medium text-muted-foreground">Routing</h4>
                    <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
                      <TextField
                        label="Local host"
                        value={form.localHost}
                        onChange={(value) => onChange("localHost", value)}
                        required
                      />
                      <TextField
                        label="Local port"
                        value={form.localPort}
                        onChange={(value) => onChange("localPort", value)}
                        inputMode="numeric"
                        required
                      />
                    </div>
                    <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
                      <TextField
                        label="Remote host"
                        value={form.remoteHost}
                        onChange={(value) => onChange("remoteHost", value)}
                        required
                      />
                      <TextField
                        label="Remote port"
                        value={form.remotePort}
                        onChange={(value) => onChange("remotePort", value)}
                        inputMode="numeric"
                        required
                      />
                    </div>
                  </section>

                  <section className="flex flex-col gap-3 border-t border-border pt-4 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-4">
                    <h4 className="text-xs font-medium text-muted-foreground">SSH</h4>
                    <TextField
                      label="SSH user"
                      value={form.sshUser}
                      onChange={(value) => onChange("sshUser", value)}
                      required
                    />
                    <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
                      <TextField
                        label="SSH host"
                        value={form.sshHost}
                        onChange={(value) => onChange("sshHost", value)}
                        required
                      />
                      <TextField
                        label="SSH port"
                        value={form.sshPort}
                        onChange={(value) => onChange("sshPort", value)}
                        inputMode="numeric"
                      />
                    </div>
                    <div className="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-2">
                      <TextField
                        label="Identity file"
                        value={form.identityFile}
                        onChange={(value) => onChange("identityFile", value)}
                        placeholder="~/.ssh/id_ed25519"
                      />
                      <HeroButton
                        type="button"
                        variant="outline"
                        size="sm"
                        className="mb-0"
                        onPress={onBrowseIdentityFile}
                        isDisabled={isBusy}
                      >
                        <FolderOpen size={15} />
                        Browse
                      </HeroButton>
                    </div>
                  </section>
                </div>
              </div>

              <div className="flex flex-col-reverse gap-2 border-t border-border px-5 py-4 sm:flex-row sm:items-center sm:justify-between">
                <div>
                  {layer === "override" && tunnel.source === "local" && tunnel.isOverridden ? (
                    <HeroButton
                      type="button"
                      variant="danger-soft"
                      size="sm"
                      onPress={() => onRemoveOverride(tunnel)}
                      isDisabled={isBusy}
                    >
                      Remove override
                    </HeroButton>
                  ) : null}
                </div>
                <div className="flex justify-end gap-2">
                  <HeroButton
                    type="button"
                    variant="ghost"
                    size="sm"
                    onPress={onCancel}
                    isDisabled={isBusy}
                  >
                    Cancel
                  </HeroButton>
                  <HeroButton type="submit" variant="primary" size="sm" isDisabled={isBusy}>
                    <Pencil size={16} />
                    {layer === "override" ? "Save override" : "Save shared config"}
                  </HeroButton>
                </div>
              </div>
            </form>
          </Modal.Dialog>
        </Modal.Container>
      </Modal.Backdrop>
    </Modal>
  );
}

interface DuplicateTunnelModalProps {
  tunnel: TunnelView | null;
  form: DuplicateTunnelFormState;
  paths: WorkspaceSelection;
  homePath: string | null;
  feedback: AppMessage | null;
  canUseLocal: boolean;
  isBusy: boolean;
  onChange: (field: DuplicateTunnelEditableField, value: string) => void;
  onOpenSettings: () => void;
  onCancel: () => void;
  onSubmit: (event: FormEvent<HTMLFormElement>) => void;
  onBrowseIdentityFile: () => void;
}

/**
 * 既存トンネル設定の複製モーダルを表示する
 */
function DuplicateTunnelModal({
  tunnel,
  form,
  paths,
  homePath,
  feedback,
  canUseLocal,
  isBusy,
  onChange,
  onOpenSettings,
  onCancel,
  onSubmit,
  onBrowseIdentityFile,
}: DuplicateTunnelModalProps): ReactElement | null {
  if (tunnel === null) {
    return null;
  }

  const localUnavailable = !canUseLocal;

  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open && !isBusy) {
          onCancel();
        }
      }}
    >
      <Modal.Backdrop variant="blur" isDismissable={!isBusy}>
        <Modal.Container placement="center" scroll="inside" size="lg" className="px-4 py-4 sm:px-6">
          <Modal.Dialog className="w-full max-w-4xl overflow-hidden p-0">
            <form onSubmit={onSubmit}>
              <div className="flex flex-col gap-3 border-b border-border px-5 py-4 sm:flex-row sm:items-center sm:justify-between">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <Copy className="text-foreground/70" size={18} />
                    <h3 className="text-base font-semibold">Duplicate tunnel</h3>
                  </div>
                </div>
              </div>

              <div className="max-h-[calc(100vh-13rem)] overflow-y-auto bg-muted/25 p-4">
                <div className="grid grid-cols-1 gap-4 xl:grid-cols-3">
                  <DuplicateScopeTransfer
                    tunnel={tunnel}
                    form={form}
                    paths={paths}
                    homePath={homePath}
                    canUseLocal={canUseLocal}
                    onChange={onChange}
                  />
                  {localUnavailable && form.scope === "local" ? (
                    <div className="xl:col-span-3">
                      <AlertMessage kind="warning">
                        <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                          <span>
                            local 設定に複製するには Settings でワークスペースを選択してください。
                          </span>
                          <HeroButton
                            type="button"
                            variant="outline"
                            size="sm"
                            onPress={onOpenSettings}
                            isDisabled={isBusy}
                          >
                            <Settings2 size={13} />
                            Settings
                          </HeroButton>
                        </div>
                      </AlertMessage>
                    </div>
                  ) : null}
                  <FormFeedback feedback={feedback} />
                  <DuplicateTunnelDraftSummary form={form} />
                  <section className="flex flex-col gap-3">
                    <h4 className="text-xs font-medium text-muted-foreground">Identity</h4>
                    <TextField
                      label="Name"
                      value={form.id}
                      onChange={(value) => onChange("id", value)}
                      required
                    />
                    <TextField
                      label="Description"
                      value={form.description}
                      onChange={(value) => onChange("description", value)}
                    />
                    <TextField
                      label="Tags"
                      value={form.tags}
                      onChange={(value) => onChange("tags", value)}
                      placeholder="dev,project-a"
                    />
                  </section>

                  <section className="flex flex-col gap-3 border-t border-border pt-4 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-4">
                    <h4 className="text-xs font-medium text-muted-foreground">Routing</h4>
                    <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
                      <TextField
                        label="Local host"
                        value={form.localHost}
                        onChange={(value) => onChange("localHost", value)}
                        required
                      />
                      <TextField
                        label="Local port"
                        value={form.localPort}
                        onChange={(value) => onChange("localPort", value)}
                        inputMode="numeric"
                        required
                      />
                    </div>
                    <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
                      <TextField
                        label="Remote host"
                        value={form.remoteHost}
                        onChange={(value) => onChange("remoteHost", value)}
                        required
                      />
                      <TextField
                        label="Remote port"
                        value={form.remotePort}
                        onChange={(value) => onChange("remotePort", value)}
                        inputMode="numeric"
                        required
                      />
                    </div>
                  </section>

                  <section className="flex flex-col gap-3 border-t border-border pt-4 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-4">
                    <h4 className="text-xs font-medium text-muted-foreground">SSH</h4>
                    <TextField
                      label="SSH user"
                      value={form.sshUser}
                      onChange={(value) => onChange("sshUser", value)}
                      required
                    />
                    <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
                      <TextField
                        label="SSH host"
                        value={form.sshHost}
                        onChange={(value) => onChange("sshHost", value)}
                        required
                      />
                      <TextField
                        label="SSH port"
                        value={form.sshPort}
                        onChange={(value) => onChange("sshPort", value)}
                        inputMode="numeric"
                      />
                    </div>
                    <div className="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-2">
                      <TextField
                        label="Identity file"
                        value={form.identityFile}
                        onChange={(value) => onChange("identityFile", value)}
                        placeholder="~/.ssh/id_ed25519"
                      />
                      <HeroButton
                        type="button"
                        variant="outline"
                        size="sm"
                        className="mb-0"
                        onPress={onBrowseIdentityFile}
                        isDisabled={isBusy}
                      >
                        <FolderOpen size={15} />
                        Browse
                      </HeroButton>
                    </div>
                  </section>
                </div>
              </div>

              <div className="flex justify-end gap-2 border-t border-border px-5 py-4">
                <HeroButton
                  type="button"
                  variant="ghost"
                  size="sm"
                  onPress={onCancel}
                  isDisabled={isBusy}
                >
                  Cancel
                </HeroButton>
                <HeroButton
                  type="submit"
                  variant="primary"
                  size="sm"
                  isDisabled={isBusy || (localUnavailable && form.scope === "local")}
                >
                  <Copy size={16} />
                  Duplicate
                </HeroButton>
              </div>
            </form>
          </Modal.Dialog>
        </Modal.Container>
      </Modal.Backdrop>
    </Modal>
  );
}

/**
 * トンネル設定削除の確認モーダルを表示する
 */
function ConfirmRemoveModal({
  tunnel,
  isBusy,
  onCancel,
  onConfirm,
}: ConfirmRemoveModalProps): ReactElement | null {
  if (tunnel === null) {
    return null;
  }

  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open && !isBusy) {
          onCancel();
        }
      }}
    >
      <Modal.Backdrop variant="blur" isDismissable={!isBusy}>
        <Modal.Container placement="center" size="sm">
          <Modal.Dialog className="w-full max-w-md overflow-hidden p-0">
            <div className="border-b border-border px-5 py-4">
              <h3 className="text-base font-semibold">Remove tunnel</h3>
            </div>
            <div className="px-5 py-4">
              <p className="text-sm leading-6 text-foreground/70 [overflow-wrap:anywhere]">
                <span className="font-semibold">{tunnel.id}</span> を {tunnel.source}{" "}
                設定から削除します。
                {tunnel.source === "local"
                  ? "対応する local override がある場合は、同じ名前の上書きも削除します。"
                  : "local 設定と local override には影響しません。"}
                無効化とは異なり、設定項目そのものを削除します。
              </p>
            </div>
            <div className="flex justify-end gap-2 border-t border-border px-5 py-4">
              <HeroButton type="button" slot="close" variant="ghost" size="sm" isDisabled={isBusy}>
                Cancel
              </HeroButton>
              <HeroButton
                type="button"
                variant="danger"
                size="sm"
                onPress={() => onConfirm(tunnel)}
                isDisabled={isBusy}
              >
                Delete tunnel
              </HeroButton>
            </div>
          </Modal.Dialog>
        </Modal.Container>
      </Modal.Backdrop>
    </Modal>
  );
}

/**
 * スリム行の表示結果が変わらないか判定する
 */
function areTunnelSlimRowPropsEqual(
  previous: Readonly<TunnelSlimRowProps>,
  next: Readonly<TunnelSlimRowProps>,
): boolean {
  return (
    previous.query === next.query &&
    previous.isFavoriteUpdating === next.isFavoriteUpdating &&
    previous.isAutoRecoverUpdating === next.isAutoRecoverUpdating &&
    previous.checked === next.checked &&
    previous.isBusy === next.isBusy &&
    previous.onToggle === next.onToggle &&
    previous.onStart === next.onStart &&
    previous.onStop === next.onStop &&
    previous.onToggleFavorite === next.onToggleFavorite &&
    previous.onToggleAutoRecover === next.onToggleAutoRecover &&
    previous.onEdit === next.onEdit &&
    previous.onDuplicate === next.onDuplicate &&
    previous.onRemove === next.onRemove &&
    tunnelViewEquals(previous.tunnel, next.tunnel) &&
    runtimeSummaryOutputEquals(
      previous.tunnel.status,
      next.tunnel.status,
      previous.runtimeNowUnixSeconds,
      next.runtimeNowUnixSeconds,
    )
  );
}

/**
 * カードの表示結果が変わらないか判定する
 */
function areTunnelCardPropsEqual(
  previous: Readonly<TunnelCardProps>,
  next: Readonly<TunnelCardProps>,
): boolean {
  return (
    previous.query === next.query &&
    previous.homePath === next.homePath &&
    previous.isFavoriteUpdating === next.isFavoriteUpdating &&
    previous.isAutoRecoverUpdating === next.isAutoRecoverUpdating &&
    previous.checked === next.checked &&
    previous.isBusy === next.isBusy &&
    previous.onToggle === next.onToggle &&
    previous.onStart === next.onStart &&
    previous.onStop === next.onStop &&
    previous.onToggleFavorite === next.onToggleFavorite &&
    previous.onToggleAutoRecover === next.onToggleAutoRecover &&
    previous.onEdit === next.onEdit &&
    previous.onDuplicate === next.onDuplicate &&
    previous.onRemove === next.onRemove &&
    tunnelViewEquals(previous.tunnel, next.tunnel) &&
    runtimeSummaryOutputEquals(
      previous.tunnel.status,
      next.tunnel.status,
      previous.runtimeNowUnixSeconds,
      next.runtimeNowUnixSeconds,
    )
  );
}

/**
 * runtime 補助表示の描画結果が変わらないか判定する
 */
function areRuntimeSummaryPropsEqual(
  previous: Readonly<RuntimeSummaryProps>,
  next: Readonly<RuntimeSummaryProps>,
): boolean {
  return (
    previous.className === next.className &&
    runtimeSummaryOutputEquals(
      previous.status,
      next.status,
      previous.nowUnixSeconds,
      next.nowUnixSeconds,
    )
  );
}

/**
 * トンネル表示モデルの値が一致するか判定する
 */
function tunnelViewEquals(left: TunnelView, right: TunnelView): boolean {
  if (left === right) {
    return true;
  }

  return (
    left.id === right.id &&
    left.runtimeId === right.runtimeId &&
    left.enabled === right.enabled &&
    left.isOverridden === right.isOverridden &&
    left.overridePath === right.overridePath &&
    left.isFavorite === right.isFavorite &&
    left.autoRecoverEnabled === right.autoRecoverEnabled &&
    left.description === right.description &&
    stringArraysEqual(left.tags, right.tags) &&
    left.localHost === right.localHost &&
    left.localPort === right.localPort &&
    left.local === right.local &&
    left.remoteHost === right.remoteHost &&
    left.remotePort === right.remotePort &&
    left.remote === right.remote &&
    left.sshUser === right.sshUser &&
    left.sshHost === right.sshHost &&
    left.sshPort === right.sshPort &&
    left.ssh === right.ssh &&
    left.identityFile === right.identityFile &&
    left.source === right.source &&
    left.sourcePath === right.sourcePath &&
    optionalTunnelDefinitionViewEquals(left.shared, right.shared) &&
    timeoutViewEquals(left.timeouts, right.timeouts) &&
    runtimeStatusViewEquals(left.status, right.status)
  );
}

/**
 * 任意のトンネル本体表示モデルの値が一致するか判定する
 */
function optionalTunnelDefinitionViewEquals(
  left: TunnelDefinitionView | undefined,
  right: TunnelDefinitionView | undefined,
): boolean {
  if (left === undefined || right === undefined) {
    return left === right;
  }

  return tunnelDefinitionViewEquals(left, right);
}

/**
 * トンネル本体の編集表示値が一致するか判定する
 */
function tunnelDefinitionViewEquals(
  left: TunnelDefinitionView,
  right: TunnelDefinitionView,
): boolean {
  return (
    left.enabled === right.enabled &&
    left.description === right.description &&
    stringArraysEqual(left.tags, right.tags) &&
    left.localHost === right.localHost &&
    left.localPort === right.localPort &&
    left.remoteHost === right.remoteHost &&
    left.remotePort === right.remotePort &&
    left.sshUser === right.sshUser &&
    left.sshHost === right.sshHost &&
    left.sshPort === right.sshPort &&
    left.identityFile === right.identityFile
  );
}

/**
 * runtime 状態の値が一致するか判定する
 */
function runtimeStatusViewEquals(
  left: RuntimeStatusView | null,
  right: RuntimeStatusView | null,
): boolean {
  if (left === right) {
    return true;
  }

  if (left === null || right === null) {
    return left === right;
  }

  return (
    left.runtimeId === right.runtimeId &&
    left.runtimeScope === right.runtimeScope &&
    left.runtimeKey === right.runtimeKey &&
    left.pid === right.pid &&
    left.state === right.state &&
    left.source === right.source &&
    left.sourcePath === right.sourcePath &&
    left.startedAtUnixSeconds === right.startedAtUnixSeconds
  );
}

/**
 * runtime 補助表示が同じ文字列になるか判定する
 */
function runtimeSummaryOutputEquals(
  previous: RuntimeStatusView | null,
  next: RuntimeStatusView | null,
  previousNowUnixSeconds: number,
  nextNowUnixSeconds: number,
): boolean {
  if (!runtimeStatusViewEquals(previous, next)) {
    return false;
  }

  if (previous === null || next === null) {
    return true;
  }

  return (
    runtimeAgeLabelKey(previous.startedAtUnixSeconds, previousNowUnixSeconds) ===
    runtimeAgeLabelKey(next.startedAtUnixSeconds, nextNowUnixSeconds)
  );
}

/**
 * タイムアウト表示モデルの値が一致するか判定する
 */
function timeoutViewEquals(left: TimeoutView, right: TimeoutView): boolean {
  if (left === right) {
    return true;
  }

  return (
    left.connectTimeoutSeconds === right.connectTimeoutSeconds &&
    left.serverAliveIntervalSeconds === right.serverAliveIntervalSeconds &&
    left.serverAliveCountMax === right.serverAliveCountMax &&
    left.startGraceMilliseconds === right.startGraceMilliseconds
  );
}

/**
 * 文字列配列の内容が一致するか判定する
 */
function stringArraysEqual(left: readonly string[], right: readonly string[]): boolean {
  if (left === right) {
    return true;
  }

  return left.length === right.length && left.every((value, index) => value === right[index]);
}

/**
 * 同じダッシュボード内容では既存参照を再利用する
 */
function reconcileDashboardState(
  current: DashboardState | null,
  next: DashboardState,
): DashboardState {
  if (current === null) {
    return next;
  }

  const paths = reconcileWorkspaceSelection(current.paths, next.paths);
  const validation = reconcileValidationView(current.validation, next.validation);
  const tunnels = reconcileTunnelViews(current.tunnels, next.tunnels);
  const trackedTunnels = reconcileTrackedTunnelViews(current.trackedTunnels, next.trackedTunnels);

  if (
    paths === current.paths &&
    current.hasConfig === next.hasConfig &&
    validation === current.validation &&
    tunnels === current.tunnels &&
    trackedTunnels === current.trackedTunnels
  ) {
    return current;
  }

  return {
    ...next,
    paths,
    validation,
    tunnels,
    trackedTunnels,
  };
}

/**
 * 同じ検証結果では既存参照を再利用する
 */
function reconcileValidationView(current: ValidationView, next: ValidationView): ValidationView {
  if (validationViewEquals(current, next)) {
    return current;
  }

  return next;
}

/**
 * 未変更のトンネル表示モデルでは既存参照を再利用する
 */
function reconcileTunnelViews(current: TunnelView[], next: TunnelView[]): TunnelView[] {
  return reconcileArrayItemsByKey(current, next, (tunnel) => tunnel.runtimeId, tunnelViewEquals);
}

/**
 * 未変更の追跡 runtime 表示モデルでは既存参照を再利用する
 */
function reconcileTrackedTunnelViews(
  current: TrackedTunnelView[],
  next: TrackedTunnelView[],
): TrackedTunnelView[] {
  return reconcileArrayItemsByKey(
    current,
    next,
    (tracked) => tracked.runtimeKey,
    trackedTunnelViewEquals,
  );
}

/**
 * 同じキーで値も一致する配列要素を既存参照へ戻す
 */
function reconcileArrayItemsByKey<Item>(
  current: Item[],
  next: Item[],
  keyForItem: (item: Item) => string,
  itemEquals: (left: Item, right: Item) => boolean,
): Item[] {
  if (current === next) {
    return current;
  }

  if (current.length === next.length) {
    let reconciled: Item[] | null = null;
    let hasSameOrder = true;

    for (let index = 0; index < next.length; index += 1) {
      const currentItem = current[index];
      const nextItem = next[index];

      if (keyForItem(currentItem) !== keyForItem(nextItem)) {
        hasSameOrder = false;
        break;
      }

      const item = itemEquals(currentItem, nextItem) ? currentItem : nextItem;
      if (reconciled === null && item !== currentItem) {
        reconciled = current.slice(0, index);
      }

      reconciled?.push(item);
    }

    if (hasSameOrder) {
      return reconciled ?? current;
    }
  }

  // 並び順が変わった場合だけキー索引で既存要素を探索する
  const currentByKey = new Map<string, Item>();
  current.forEach((item) => currentByKey.set(keyForItem(item), item));

  return next.map((nextItem) => {
    const currentItem = currentByKey.get(keyForItem(nextItem));

    return currentItem !== undefined && itemEquals(currentItem, nextItem) ? currentItem : nextItem;
  });
}

/**
 * 同じパス設定内容では既存参照を再利用する
 */
function reconcileWorkspaceSelection(
  current: WorkspaceSelection,
  next: WorkspaceSelection,
): WorkspaceSelection {
  if (workspaceSelectionEquals(current, next)) {
    return current;
  }

  return next;
}

/**
 * ワークスペース選択表示の値が一致するか判定する
 */
function workspaceSelectionEquals(left: WorkspaceSelection, right: WorkspaceSelection): boolean {
  if (left === right) {
    return true;
  }

  return (
    left.workspacePath === right.workspacePath &&
    stringArraysEqual(left.workspaceHistory, right.workspaceHistory) &&
    left.localConfigPath === right.localConfigPath &&
    left.localOverrideConfigPath === right.localOverrideConfigPath &&
    left.globalConfigPath === right.globalConfigPath &&
    left.useGlobal === right.useGlobal &&
    left.globalStatePath === right.globalStatePath &&
    left.workspaceStatePath === right.workspaceStatePath &&
    left.globalStateExists === right.globalStateExists &&
    left.workspaceStateExists === right.workspaceStateExists &&
    left.showDockIconWhenWindowHidden === right.showDockIconWhenWindowHidden &&
    left.confirmRunningTunnelsOnQuit === right.confirmRunningTunnelsOnQuit &&
    left.runningTunnelsOnQuitDefaultAction === right.runningTunnelsOnQuitDefaultAction &&
    left.showTrackedRuntimeBar === right.showTrackedRuntimeBar
  );
}

/**
 * 設定検証表示の値が一致するか判定する
 */
function validationViewEquals(left: ValidationView, right: ValidationView): boolean {
  if (left === right) {
    return true;
  }

  return (
    left.isValid === right.isValid &&
    arrayItemsEqual(left.errors, right.errors, validationIssueViewEquals) &&
    arrayItemsEqual(left.warnings, right.warnings, validationIssueViewEquals)
  );
}

/**
 * 設定検証項目の値が一致するか判定する
 */
function validationIssueViewEquals(left: ValidationIssueView, right: ValidationIssueView): boolean {
  if (left === right) {
    return true;
  }

  return (
    left.source === right.source &&
    left.path === right.path &&
    left.tunnelName === right.tunnelName &&
    left.message === right.message
  );
}

/**
 * 追跡中 runtime 表示モデルの値が一致するか判定する
 */
function trackedTunnelViewEquals(left: TrackedTunnelView, right: TrackedTunnelView): boolean {
  if (left === right) {
    return true;
  }

  return (
    left.id === right.id &&
    left.runtimeId === right.runtimeId &&
    left.runtimeScope === right.runtimeScope &&
    left.runtimeKey === right.runtimeKey &&
    left.local === right.local &&
    left.remote === right.remote &&
    left.ssh === right.ssh &&
    runtimeStatusViewEquals(left.status, right.status)
  );
}

/**
 * 配列要素の値が順序込みで一致するか判定する
 */
function arrayItemsEqual<Item>(
  left: readonly Item[],
  right: readonly Item[],
  itemEquals: (left: Item, right: Item) => boolean,
): boolean {
  if (left === right) {
    return true;
  }

  return (
    left.length === right.length && left.every((item, index) => itemEquals(item, right[index]))
  );
}

/**
 * トンネル一覧を画面上の絞り込み条件で抽出する
 */
function filterTunnels(
  tunnels: readonly TunnelView[],
  filters: TunnelFilters,
  searchIndex: TunnelSearchIndex,
  homePath: string | null,
): readonly TunnelView[] {
  const query = filters.query.trim().toLowerCase();
  const hasStatusFilter = hasPartialFilterSelection(filters.statuses, allStatusFilters);
  const hasScopeFilter = hasPartialFilterSelection(filters.scopes, allScopeFilters);
  const selectedStatuses = hasStatusFilter ? new Set(filters.statuses) : null;
  const selectedScopes = hasScopeFilter ? new Set(filters.scopes) : null;
  const selectedTags = filters.tags.length > 0 ? new Set(filters.tags) : null;

  if (
    query.length === 0 &&
    selectedStatuses === null &&
    selectedScopes === null &&
    selectedTags === null &&
    !filters.favoritesOnly
  ) {
    return tunnels;
  }

  return tunnels.filter((tunnel) => {
    const status = tunnelStatus(tunnel);

    if (selectedStatuses !== null && !selectedStatuses.has(status)) {
      return false;
    }

    if (selectedScopes !== null && !selectedScopes.has(tunnel.source)) {
      return false;
    }

    if (filters.favoritesOnly && !tunnel.isFavorite) {
      return false;
    }

    if (
      selectedTags !== null &&
      !tunnelMatchesSelectedTags(tunnel, selectedTags, filters.tagMode)
    ) {
      return false;
    }

    return query.length === 0 || tunnelContainsQuery(tunnel, query, searchIndex, homePath);
  });
}

/**
 * 表示中トンネルの ID と選択件数を 1 回の走査で集計する
 */
function summarizeVisibleTunnelSelection(
  tunnels: readonly TunnelView[],
  selectedIds: ReadonlySet<string>,
): VisibleTunnelSelectionSummary {
  const ids: string[] = [];
  let selectedCount = 0;

  tunnels.forEach((tunnel) => {
    if (!tunnel.enabled) {
      return;
    }

    ids.push(tunnel.runtimeId);

    if (selectedIds.has(tunnel.runtimeId)) {
      selectedCount += 1;
    }
  });

  return { ids, selectedCount };
}

/**
 * 複数選択条件の選択状態を切り替える
 */
function toggleFilterValue<Value extends string>(selectedValues: Value[], value: Value): Value[] {
  if (!selectedValues.includes(value)) {
    return [...selectedValues, value];
  }

  return selectedValues.filter((selectedValue) => selectedValue !== value);
}

/**
 * 複数選択条件が全候補を含むか判定する
 */
function hasCompleteFilterSelection<Value extends string>(
  selectedValues: readonly Value[],
  allValues: ReadonlyArray<Value>,
): boolean {
  return (
    uniqueValueCount(selectedValues) === allValues.length &&
    allValues.every((value) => selectedValues.includes(value))
  );
}

/**
 * 配列内の一意な値の件数を取得する
 */
function uniqueValueCount<Value extends string>(values: readonly Value[]): number {
  let count = 0;

  values.forEach((value, index) => {
    if (values.indexOf(value) === index) {
      count += 1;
    }
  });

  return count;
}

/**
 * 複数選択条件が一部候補だけを含むか判定する
 */
function hasPartialFilterSelection<Value extends string>(
  selectedValues: readonly Value[],
  allValues: ReadonlyArray<Value>,
): boolean {
  return selectedValues.length > 0 && !hasCompleteFilterSelection(selectedValues, allValues);
}

/**
 * 複数選択条件の表示ラベルを候補順に生成する
 */
function filterSelectionLabels<Value extends string>(
  selectedValues: readonly Value[],
  options: ReadonlyArray<{ value: Value; label: string }>,
): string {
  return options
    .filter((option) => selectedValues.includes(option.value))
    .map((option) => option.label)
    .join(", ");
}

/**
 * トンネルが選択済みタグの照合方法に一致するか判定する
 */
function tunnelMatchesSelectedTags(
  tunnel: TunnelView,
  selectedTags: Set<string>,
  tagMode: TagFilterMode,
): boolean {
  if (selectedTags.size === 0) {
    return true;
  }

  if (tagMode === "any") {
    return tunnel.tags.some((tag) => selectedTags.has(tag));
  }

  if (tunnel.tags.length < selectedTags.size) {
    return false;
  }

  for (const tag of selectedTags) {
    if (!tunnel.tags.includes(tag)) {
      return false;
    }
  }

  return true;
}

/**
 * 設定済みトンネルから利用可能なタグ一覧を抽出する
 */
function collectAvailableTags(tunnels: readonly TunnelView[]): string[] {
  const tags = new Set<string>();

  tunnels.forEach((tunnel) => {
    tunnel.tags.forEach((tag) => tags.add(tag));
  });

  return Array.from(tags).sort((left, right) => left.localeCompare(right));
}

/**
 * runtime ID からトンネル表示モデルを引ける索引を生成する
 */
function buildTunnelLookup(tunnels: readonly TunnelView[]): TunnelLookup {
  const lookup = new Map<string, TunnelView>();

  tunnels.forEach((tunnel) => {
    lookup.set(tunnel.runtimeId, tunnel);
  });

  return lookup;
}

/**
 * 選択中タグを先頭へ寄せてタグ一覧を並べ替える
 */
function orderTagsBySelection(tags: string[], selectedTags: string[]): string[] {
  const selected = new Set(selectedTags);

  return [...tags].sort((left, right) => {
    const leftSelected = selected.has(left);
    const rightSelected = selected.has(right);

    if (leftSelected !== rightSelected) {
      return leftSelected ? -1 : 1;
    }

    return left.localeCompare(right);
  });
}

/**
 * 絞り込み条件が初期状態から変更されているか判定する
 */
function hasActiveTunnelFilters(filters: TunnelFilters): boolean {
  return (
    filters.query.trim().length > 0 ||
    filters.statuses.length > 0 ||
    filters.scopes.length > 0 ||
    filters.favoritesOnly !== initialFilters.favoritesOnly ||
    filters.tags.length > 0
  );
}

/**
 * トンネルの表示用状態を統一する
 */
function tunnelStatus(tunnel: TunnelView): TunnelStatus {
  if (!tunnel.enabled) {
    return "disabled";
  }

  return tunnel.status?.state ?? "idle";
}

/**
 * 現在時刻を Unix 秒へ丸めて取得する
 */
function currentUnixSeconds(): number {
  return Math.floor(Date.now() / millisecondsPerSecond);
}

/**
 * 表示上の runtime 経過時間が変わる場合だけ次の現在時刻を採用する
 */
function nextRuntimeNowUnixSeconds(
  currentNowUnixSeconds: number,
  nextNowUnixSeconds: number,
  dashboard: DashboardState,
): number {
  if (!Number.isFinite(nextNowUnixSeconds) || nextNowUnixSeconds <= 0) {
    return currentNowUnixSeconds;
  }

  if (!Number.isFinite(currentNowUnixSeconds) || currentNowUnixSeconds <= 0) {
    return nextNowUnixSeconds;
  }

  if (currentNowUnixSeconds === nextNowUnixSeconds) {
    return currentNowUnixSeconds;
  }

  return dashboardRuntimeAgeLabelsChanged(dashboard, currentNowUnixSeconds, nextNowUnixSeconds)
    ? nextNowUnixSeconds
    : currentNowUnixSeconds;
}

/**
 * ダッシュボード内の runtime 経過表示に変化があるか判定する
 */
function dashboardRuntimeAgeLabelsChanged(
  dashboard: DashboardState,
  previousNowUnixSeconds: number,
  nextNowUnixSeconds: number,
): boolean {
  for (const tunnel of dashboard.tunnels) {
    if (
      tunnel.status !== null &&
      runtimeAgeLabelChanged(tunnel.status, previousNowUnixSeconds, nextNowUnixSeconds)
    ) {
      return true;
    }
  }

  return dashboard.trackedTunnels.some((tracked) =>
    runtimeAgeLabelChanged(tracked.status, previousNowUnixSeconds, nextNowUnixSeconds),
  );
}

/**
 * runtime 単位の経過表示に変化があるか判定する
 */
function runtimeAgeLabelChanged(
  status: RuntimeStatusView,
  previousNowUnixSeconds: number,
  nextNowUnixSeconds: number,
): boolean {
  return (
    runtimeAgeLabelKey(status.startedAtUnixSeconds, previousNowUnixSeconds) !==
    runtimeAgeLabelKey(status.startedAtUnixSeconds, nextNowUnixSeconds)
  );
}

/**
 * runtime 状態から PID と起動経過を表示用に整形する
 */
function runtimeDisplayInfo(status: RuntimeStatusView, nowUnixSeconds: number): RuntimeDisplayInfo {
  const age = formatRuntimeAge(status.startedAtUnixSeconds, nowUnixSeconds);
  const startedAt = formatRuntimeStartTimestamp(status.startedAtUnixSeconds);

  return {
    value: `pid ${status.pid} / ${age}`,
    title: `Started at ${startedAt}`,
    ariaLabel: `Runtime pid ${status.pid}, started ${age} (${startedAt})`,
  };
}

/**
 * Unix 秒の起動時刻から経過表示の比較キーを生成する
 */
function runtimeAgeLabelKey(startedAtUnixSeconds: number, nowUnixSeconds: number): number {
  if (
    !Number.isFinite(startedAtUnixSeconds) ||
    startedAtUnixSeconds <= 0 ||
    !Number.isFinite(nowUnixSeconds) ||
    nowUnixSeconds <= 0
  ) {
    return 0;
  }

  const elapsedSeconds = Math.max(0, Math.floor(nowUnixSeconds - startedAtUnixSeconds));

  if (elapsedSeconds < secondsPerMinute) {
    return 0;
  }

  if (elapsedSeconds < secondsPerHour) {
    return runtimeAgeMinuteKeyOffset + Math.floor(elapsedSeconds / secondsPerMinute);
  }

  if (elapsedSeconds < secondsPerDay) {
    return runtimeAgeHourKeyOffset + Math.floor(elapsedSeconds / secondsPerHour);
  }

  return runtimeAgeDayKeyOffset + Math.floor(elapsedSeconds / secondsPerDay);
}

/**
 * Unix 秒の起動時刻から短い相対経過時間を生成する
 */
function formatRuntimeAge(startedAtUnixSeconds: number, nowUnixSeconds: number): string {
  if (
    !Number.isFinite(startedAtUnixSeconds) ||
    startedAtUnixSeconds <= 0 ||
    !Number.isFinite(nowUnixSeconds) ||
    nowUnixSeconds <= 0
  ) {
    return "just now";
  }

  const elapsedSeconds = Math.max(0, Math.floor(nowUnixSeconds - startedAtUnixSeconds));

  if (elapsedSeconds < secondsPerMinute) {
    return "just now";
  }

  if (elapsedSeconds < secondsPerHour) {
    return `${Math.floor(elapsedSeconds / secondsPerMinute)}m ago`;
  }

  if (elapsedSeconds < secondsPerDay) {
    return `${Math.floor(elapsedSeconds / secondsPerHour)}h ago`;
  }

  return `${Math.floor(elapsedSeconds / secondsPerDay)}d ago`;
}

/**
 * Unix 秒の起動時刻から正確な表示用日時を生成する
 */
function formatRuntimeStartTimestamp(startedAtUnixSeconds: number): string {
  if (!Number.isFinite(startedAtUnixSeconds) || startedAtUnixSeconds <= 0) {
    return "Unknown start time";
  }

  const startedAt = new Date(startedAtUnixSeconds * millisecondsPerSecond);
  if (Number.isNaN(startedAt.getTime())) {
    return "Unknown start time";
  }

  return runtimeStartTimestampFormatter.format(startedAt);
}

/**
 * トンネル検索で参照する文字列を事前に正規化する
 */
function buildTunnelSearchIndex(
  tunnels: readonly TunnelView[],
  homePath: string | null,
): TunnelSearchIndex {
  const valuesByRuntimeId = new Map<string, readonly string[]>();

  for (const tunnel of tunnels) {
    valuesByRuntimeId.set(tunnel.runtimeId, buildTunnelSearchValues(tunnel, homePath));
  }

  return valuesByRuntimeId;
}

/**
 * 1件のトンネルから検索対象文字列を抽出する
 */
function buildTunnelSearchValues(tunnel: TunnelView, homePath: string | null): readonly string[] {
  const sourceDisplayPath = formatPathForDisplay(tunnel.sourcePath, homePath);

  return [
    tunnel.id,
    tunnel.description ?? "",
    tunnel.local,
    tunnel.remote,
    tunnel.ssh,
    tunnel.source,
    tunnel.sourcePath,
    sourceDisplayPath,
    ...tunnel.tags,
  ].map(normalizeSearchValue);
}

/**
 * トンネルが検索語を含むか判定する
 */
function tunnelContainsQuery(
  tunnel: TunnelView,
  query: string,
  searchIndex: TunnelSearchIndex,
  homePath: string | null,
): boolean {
  const searchValues =
    searchIndex.get(tunnel.runtimeId) ?? buildTunnelSearchValues(tunnel, homePath);

  return searchValues.some((value) => value.includes(query));
}

/**
 * 検索対象文字列を比較用に正規化する
 */
function normalizeSearchValue(value: string): string {
  return value.toLowerCase();
}

/**
 * 検索語との一致有無に応じて表示テキストを分割する
 */
function splitTextBySearchQuery(text: string, normalizedQuery: string): HighlightedTextPart[] {
  const normalizedText = text.toLowerCase();
  const parts: HighlightedTextPart[] = [];
  let cursor = 0;

  while (cursor < text.length) {
    const matchIndex = normalizedText.indexOf(normalizedQuery, cursor);

    if (matchIndex === -1) {
      parts.push({ text: text.slice(cursor), isMatch: false });
      break;
    }

    if (matchIndex > cursor) {
      parts.push({ text: text.slice(cursor, matchIndex), isMatch: false });
    }

    const matchEnd = matchIndex + normalizedQuery.length;
    parts.push({ text: text.slice(matchIndex, matchEnd), isMatch: true });
    cursor = matchEnd;
  }

  return parts.length > 0 ? parts : [{ text, isMatch: false }];
}

/**
 * ダッシュボードの集計値を算出する
 */
function calculateStats(dashboard: DashboardState | null): DashboardStats {
  if (dashboard === null) {
    return { configured: 0, running: 0, stale: 0 };
  }

  let running = 0;
  let stale = 0;

  for (const tracked of dashboard.trackedTunnels) {
    if (tracked.status.state === "running") {
      running += 1;
    } else if (tracked.status.state === "stale") {
      stale += 1;
    }
  }

  return {
    configured: dashboard.tunnels.length,
    running,
    stale,
  };
}

/**
 * identity_file 用ダイアログの開始パスを解決する
 */
async function identityFileDialogDefaultPath(): Promise<string | undefined> {
  try {
    return await join(await homeDir(), ".ssh");
  } catch {
    return undefined;
  }
}

/**
 * 設定保存用のHOMEパス短縮基準を取得する
 */
async function homePathForConfigPathShortening(
  cachedHomePath: string | null,
): Promise<string | null> {
  if (cachedHomePath !== null) {
    return cachedHomePath;
  }

  try {
    return await homeDir();
  } catch {
    return null;
  }
}

/**
 * 設定保存用にHOME配下の Path をチルダ形式へ変換する
 */
function formatPathForConfig(path: string, homePath: string | null): string {
  return formatPathForDisplay(path, homePath);
}

/**
 * Path をユーザー表示用文字列へ変換する
 */
function formatPathForDisplay(path: string, homePath: string | null): string {
  if (path.length === 0 || homePath === null) {
    return path;
  }

  const home = trimTrailingPathSeparators(homePath);
  if (home.length === 0) {
    return path;
  }

  if (path === home) {
    return "~";
  }

  const separator = path.charAt(home.length);
  if (path.startsWith(home) && pathSeparatorCharacters.has(separator)) {
    return `~${separator}${path.slice(home.length + 1)}`;
  }

  return path;
}

/**
 * 設定 scope に対応する表示用設定ファイルパスを取得する
 */
function configPathForScopeDisplay(paths: WorkspaceSelection, scope: ConfigScope): string {
  return scope === "local" ? paths.localConfigPath : paths.globalConfigPath;
}

const pathSeparatorCharacters = new Set(["/", "\\"]);

/**
 * ホームディレクトリ末尾のパス区切りを比較用に正規化する
 */
function trimTrailingPathSeparators(path: string): string {
  let end = path.length;

  while (end > 1 && pathSeparatorCharacters.has(path.charAt(end - 1))) {
    end -= 1;
  }

  return path.slice(0, end);
}

const dispatchCommand = createCommandDispatcher(invoke);

/**
 * Tauri command を実行環境の有無を確認して送信する
 */
async function invokeCommand<T>(command: AppCommand, args: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntimeAvailable()) {
    throw new Error(missingTauriRuntimeMessage);
  }

  try {
    return await dispatchCommand<T>(command, args);
  } catch (error) {
    if (isMissingTauriRuntimeError(error)) {
      throw new Error(missingTauriRuntimeMessage);
    }

    throw error;
  }
}

/**
 * 現在の window が Tauri API を公開しているか判定する
 */
function isTauriRuntimeAvailable(): boolean {
  return typeof (window as TauriRuntimeWindow).__TAURI_INTERNALS__?.invoke === "function";
}

/**
 * Tauri API 未提供時の実行時エラーか判定する
 */
function isMissingTauriRuntimeError(error: unknown): boolean {
  const message = stringifyError(error);

  return (
    message.includes("reading 'invoke'") ||
    message.includes('reading "invoke"') ||
    message.includes("__TAURI_INTERNALS__")
  );
}

/**
 * identity_file 入力を command 用の任意値へ変換する
 */
function optionalIdentityFileForConfig(value: string, homePath: string | null): string | null {
  const identityFile = optionalText(value);

  return identityFile === null ? null : formatPathForConfig(identityFile, homePath);
}

/**
 * フォーム入力を command 入力へ変換する
 */
function formToTunnelInput(form: TunnelFormState, homePath: string | null): TunnelInput {
  return {
    id: requireText(form.id, "Name"),
    enabled: form.enabled,
    description: optionalText(form.description),
    tags: parseTags(form.tags),
    localHost: requireText(form.localHost, "Local host"),
    localPort: parsePort(form.localPort, "Local port", true),
    remoteHost: requireText(form.remoteHost, "Remote host"),
    remotePort: parsePort(form.remotePort, "Remote port", true),
    sshUser: requireText(form.sshUser, "SSH user"),
    sshHost: requireText(form.sshHost, "SSH host"),
    sshPort: parsePort(form.sshPort, "SSH port", false),
    identityFile: optionalIdentityFileForConfig(form.identityFile, homePath),
  };
}

/**
 * SSHコマンド解析結果を取り込み候補へ変換する
 */
function buildImportDrafts(
  preview: SshImportPreview,
  form: SshImportFormState,
  tunnels: readonly TunnelView[],
  scope: ConfigScope,
): TunnelImportDraft[] {
  const usedIds = new Set(
    tunnels.filter((tunnel) => tunnel.source === scope).map((tunnel) => tunnel.id),
  );
  const tags = defaultImportTags(form).join(",");

  return preview.forwards.map((forward) => {
    const id = nextImportTunnelId(usedIds);
    usedIds.add(id);

    return {
      id,
      description: "",
      tags,
      localHost: forward.localHost,
      localPort: forward.localPort.toString(),
      remoteHost: forward.remoteHost,
      remotePort: forward.remotePort.toString(),
      sshUser: preview.sshUser,
      sshHost: preview.sshHost,
      sshPort: preview.sshPort?.toString() ?? "",
      identityFile: preview.identityFile ?? "",
      timeouts: preview.timeouts,
    };
  });
}

/**
 * SSH取り込み候補を command 入力へ変換する
 */
function importDraftToTunnelInput(draft: TunnelImportDraft, homePath: string | null): TunnelInput {
  return {
    id: requireText(draft.id, "Name"),
    enabled: true,
    description: optionalText(draft.description),
    tags: parseTags(draft.tags),
    localHost: requireText(draft.localHost, "Local host"),
    localPort: parsePort(draft.localPort, "Local port", true),
    remoteHost: requireText(draft.remoteHost, "Remote host"),
    remotePort: parsePort(draft.remotePort, "Remote port", true),
    sshUser: requireText(draft.sshUser, "SSH user"),
    sshHost: requireText(draft.sshHost, "SSH host"),
    sshPort: parsePort(draft.sshPort, "SSH port", false),
    identityFile: optionalIdentityFileForConfig(draft.identityFile, homePath),
    timeouts: draft.timeouts,
  };
}

/**
 * SSH取り込み候補の既定タグを生成する
 */
function defaultImportTags(form: SshImportFormState): string[] {
  const tags = form.includeImportTag ? ["imported"] : [];

  for (const tag of parseTags(form.tags)) {
    if (!tags.includes(tag)) {
      tags.push(tag);
    }
  }

  return tags;
}

/**
 * 同一スコープ内で未使用の取り込み名を生成する
 */
function nextImportTunnelId(usedIds: ReadonlySet<string>): string {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    const id = generatedImportTunnelId();

    if (!usedIds.has(id)) {
      return id;
    }
  }

  return `tunnel-${Date.now().toString(16).slice(-8)}`;
}

/**
 * 取り込みトンネル用の短いランダム名を生成する
 */
function generatedImportTunnelId(): string {
  const randomUuid = globalThis.crypto?.randomUUID?.().replaceAll("-", "");

  if (randomUuid !== undefined) {
    return `tunnel-${randomUuid.slice(0, 8)}`;
  }

  const random = Math.floor(Math.random() * 0xffffffff)
    .toString(16)
    .padStart(8, "0");

  return `tunnel-${random}`;
}

/**
 * 複製フォーム入力を command 入力へ変換する
 */
function duplicateFormToInput(
  form: DuplicateTunnelFormState,
  homePath: string | null,
): DuplicateTunnelInput {
  return {
    id: requireText(form.id, "Name"),
    description: optionalText(form.description),
    tags: parseTags(form.tags),
    localHost: requireText(form.localHost, "Local host"),
    localPort: parsePort(form.localPort, "Local port", true),
    remoteHost: requireText(form.remoteHost, "Remote host"),
    remotePort: parsePort(form.remotePort, "Remote port", true),
    sshUser: requireText(form.sshUser, "SSH user"),
    sshHost: requireText(form.sshHost, "SSH host"),
    sshPort: parsePort(form.sshPort, "SSH port", false),
    identityFile: optionalIdentityFileForConfig(form.identityFile, homePath),
  };
}

/**
 * 表示用トンネルを編集フォームの初期値へ変換する
 */
function formFromTunnel(tunnel: TunnelView, layer: ConfigEditLayer = "override"): TunnelFormState {
  const definition = layer === "shared" ? (tunnel.shared ?? tunnel) : tunnel;

  return {
    scope: tunnel.source,
    id: tunnel.id,
    enabled: definition.enabled,
    description: definition.description ?? "",
    tags: definition.tags.join(","),
    localHost: definition.localHost,
    localPort: definition.localPort.toString(),
    remoteHost: definition.remoteHost,
    remotePort: definition.remotePort.toString(),
    sshUser: definition.sshUser,
    sshHost: definition.sshHost,
    sshPort: definition.sshPort?.toString() ?? "",
    identityFile: definition.identityFile ?? "",
  };
}

/**
 * 表示用トンネルを複製フォームの初期値へ変換する
 */
function duplicateFormFromTunnel(
  tunnel: TunnelView,
  tunnels: readonly TunnelView[],
  targetScope: ConfigScope = tunnel.source,
): DuplicateTunnelFormState {
  const targetScopeTunnels = tunnels.filter((candidate) => candidate.source === targetScope);
  const inheritedForm = formFromTunnel(tunnel);

  return {
    ...inheritedForm,
    scope: targetScope,
    id: nextDuplicateTunnelId(tunnel.id, targetScopeTunnels),
    localPort: nextAvailableLocalPort(tunnel.localPort, targetScopeTunnels).toString(),
  };
}

/**
 * 複製先 scope に合わせて重複しない候補値を再生成する
 */
function duplicateFormWithTargetScope(
  form: DuplicateTunnelFormState,
  sourceTunnel: TunnelView,
  tunnels: readonly TunnelView[],
  targetScope: ConfigScope,
): DuplicateTunnelFormState {
  const targetScopeTunnels = tunnels.filter((candidate) => candidate.source === targetScope);

  return {
    ...form,
    scope: targetScope,
    id: nextDuplicateTunnelId(sourceTunnel.id, targetScopeTunnels),
    localPort: nextAvailableLocalPort(sourceTunnel.localPort, targetScopeTunnels).toString(),
  };
}

/**
 * 同一スコープ内で未使用の複製名を生成する
 */
function nextDuplicateTunnelId(sourceId: string, tunnels: readonly TunnelView[]): string {
  const usedIds = new Set(tunnels.map((tunnel) => tunnel.id));
  const baseId = `${sourceId}-copy`;

  if (!usedIds.has(baseId)) {
    return baseId;
  }

  let suffix = 2;
  while (usedIds.has(`${baseId}-${suffix}`)) {
    suffix += 1;
  }

  return `${baseId}-${suffix}`;
}

/**
 * 同一スコープ内で未使用の local port を生成する
 */
function nextAvailableLocalPort(sourcePort: number, tunnels: readonly TunnelView[]): number {
  const usedPorts = new Set(tunnels.map((tunnel) => tunnel.localPort));
  const maximumPort = 65535;

  for (let offset = 1; offset <= maximumPort; offset += 1) {
    const candidate = ((sourcePort - 1 + offset) % maximumPort) + 1;
    if (!usedPorts.has(candidate)) {
      return candidate;
    }
  }

  return sourcePort;
}

/**
 * 文字列が設定 scope として有効かを判定する
 */
function isConfigScope(value: string): value is ConfigScope {
  return value === "local" || value === "global";
}

/**
 * 必須文字列を検証して返す
 */
function requireText(value: string, label: string): string {
  const trimmed = value.trim();
  if (trimmed.length === 0) {
    throw new Error(`${label} は必須です`);
  }

  return trimmed;
}

/**
 * 任意文字列を空値なら null へ変換する
 */
function optionalText(value: string): string | null {
  const trimmed = value.trim();
  return trimmed.length === 0 ? null : trimmed;
}

/**
 * カンマ区切りタグ入力を配列へ変換する
 */
function parseTags(value: string): string[] {
  if (value.trim().length === 0) {
    return [];
  }

  return value
    .split(",")
    .map((tag) => tag.trim().toLowerCase())
    .filter((tag) => tag.length > 0);
}

/**
 * 入力途中の host と port を経路プレビュー用に整形する
 */
function formatDraftEndpoint(host: string, port: string, placeholder: string): string {
  const trimmedHost = host.trim();
  const trimmedPort = port.trim();

  if (trimmedHost.length > 0 && trimmedPort.length > 0) {
    return `${trimmedHost}:${trimmedPort}`;
  }

  if (trimmedHost.length > 0) {
    return `${trimmedHost}:port`;
  }

  if (trimmedPort.length > 0) {
    return `host:${trimmedPort}`;
  }

  return placeholder;
}

/**
 * ポート番号入力を数値へ変換する
 */
function parsePort(value: string, label: string, required: true): number;
function parsePort(value: string, label: string, required: false): number | null;
function parsePort(value: string, label: string, required: boolean): number | null {
  const trimmed = value.trim();
  if (trimmed.length === 0 && !required) {
    return null;
  }

  const parsed = Number.parseInt(trimmed, 10);
  if (!Number.isInteger(parsed) || parsed < 1 || parsed > 65535) {
    throw new Error(`${label} は 1 から 65535 の数値で入力してください`);
  }

  return parsed;
}

/**
 * ワークスペース入力を command 入力へ正規化する
 */
function normalizeWorkspaceSelection(paths: WorkspaceSelection): WorkspaceSelectionInput {
  return {
    workspacePath: paths.workspacePath.trim(),
    globalConfigPath: paths.globalConfigPath.trim(),
    useGlobal: paths.useGlobal,
    showDockIconWhenWindowHidden: paths.showDockIconWhenWindowHidden,
    confirmRunningTunnelsOnQuit: paths.confirmRunningTunnelsOnQuit,
    runningTunnelsOnQuitDefaultAction: paths.runningTunnelsOnQuitDefaultAction,
    showTrackedRuntimeBar: paths.showTrackedRuntimeBar,
  };
}

/**
 * ワークスペースパスの変更有無を判定する
 */
function workspacePathHasChanged(current: WorkspaceSelection, next: WorkspaceSelection): boolean {
  return current.workspacePath.trim() !== next.workspacePath.trim();
}

/**
 * ワークスペース切り替え時の成功通知文を生成する
 */
function workspaceSwitchSuccessSummary(defaultSummary: string, stoppedCount: number): string {
  if (stoppedCount > 0) {
    return "旧 Workspace のポートフォワーディングを停止して切り替えました";
  }

  return defaultSummary;
}

/**
 * runtime ID から操作対象を現在の表示状態で解決する
 */
function operationTargetForTunnel(
  runtimeId: string,
  tunnelByRuntimeId: TunnelLookup,
): OperationTarget {
  const tunnel = tunnelByRuntimeId.get(runtimeId);

  if (tunnel === undefined) {
    return { id: runtimeId, runtimeId };
  }

  return { id: tunnel.id, runtimeId: tunnel.runtimeId };
}

/**
 * 停止対象の runtime scope を現在の表示状態から取得する
 */
function operationTargetForStop(
  runtimeId: string,
  tunnelByRuntimeId: TunnelLookup,
): OperationTarget {
  const tunnel = tunnelByRuntimeId.get(runtimeId);

  if (tunnel === undefined) {
    return { id: runtimeId, runtimeId };
  }

  if (tunnel.status === null) {
    return { id: tunnel.id, runtimeId: tunnel.runtimeId };
  }

  return {
    id: tunnel.id,
    runtimeId: tunnel.runtimeId,
    runtimeScope: tunnel.status.runtimeScope,
  };
}

/**
 * 設定モーダルを開くショートカット入力か判定する
 */
function isSettingsKeyboardShortcut(event: KeyboardEvent): boolean {
  const hasPrimaryModifier = event.metaKey || event.ctrlKey;
  const isCommaKey = event.key === "," || event.code === "Comma";

  return hasPrimaryModifier && isCommaKey && !event.altKey && !event.shiftKey;
}

/**
 * Dashboard を再読み込みするショートカット入力か判定する
 */
function isRefreshKeyboardShortcut(event: KeyboardEvent): boolean {
  const hasPrimaryModifier = event.metaKey || event.ctrlKey;
  const isRKey = event.key.toLowerCase() === "r" || event.code === "KeyR";

  return hasPrimaryModifier && isRKey && !event.altKey && !event.shiftKey;
}

/**
 * Dashboard の検索欄へ移動するショートカット入力か判定する
 */
function isSearchKeyboardShortcut(event: KeyboardEvent): boolean {
  const hasPrimaryModifier = event.metaKey || event.ctrlKey;
  const isKKey = event.key.toLowerCase() === "k" || event.code === "KeyK";

  return hasPrimaryModifier && isKKey && !event.altKey && !event.shiftKey;
}

/**
 * 現在存在する有効なトンネルだけを選択状態として残す
 */
function keepExistingSelections(current: Set<string>, tunnels: TunnelView[]): Set<string> {
  if (current.size === 0) {
    return current;
  }

  const ids = new Set<string>();

  tunnels.forEach((tunnel) => {
    if (tunnel.enabled) {
      ids.add(tunnel.runtimeId);
    }
  });

  const next = new Set<string>();
  let hasRemovedSelection = false;

  current.forEach((id) => {
    if (ids.has(id)) {
      next.add(id);
      return;
    }

    hasRemovedSelection = true;
  });

  return hasRemovedSelection ? next : current;
}

/**
 * 指定 runtime ID の選択状態を切り替える
 */
function toggleId(current: Set<string>, id: string): Set<string> {
  const next = new Set(current);
  if (next.has(id)) {
    next.delete(id);
  } else {
    next.add(id);
  }

  return next;
}

/**
 * 指定 runtime ID 群を選択状態へ追加する
 */
function addSelections(current: Set<string>, ids: string[]): Set<string> {
  let next: Set<string> | null = null;

  ids.forEach((id) => {
    if (current.has(id)) {
      return;
    }

    next ??= new Set(current);
    next.add(id);
  });

  return next ?? current;
}

/**
 * 指定 runtime ID を選択状態から除外する
 */
function removeSelection(current: Set<string>, id: string): Set<string> {
  if (!current.has(id)) {
    return current;
  }

  const next = new Set(current);
  next.delete(id);
  return next;
}

/**
 * 指定 runtime ID 群を選択状態から除外する
 */
function removeSelections(current: Set<string>, ids: string[]): Set<string> {
  let next: Set<string> | null = null;

  ids.forEach((id) => {
    if (!current.has(id)) {
      return;
    }

    next ??= new Set(current);
    next.delete(id);
  });

  return next ?? current;
}

/**
 * ダッシュボード内の対象トンネルだけお気に入り状態を更新する
 */
function updateTunnelFavoriteInDashboard(
  dashboard: DashboardState | null,
  runtimeId: string,
  isFavorite: boolean,
): DashboardState | null {
  return updateTunnelInDashboard(dashboard, runtimeId, (tunnel) =>
    tunnel.isFavorite === isFavorite ? tunnel : { ...tunnel, isFavorite },
  );
}

/**
 * ダッシュボード内の対象トンネルだけ自動復旧状態を更新する
 */
function updateTunnelAutoRecoverInDashboard(
  dashboard: DashboardState | null,
  runtimeId: string,
  enabled: boolean,
): DashboardState | null {
  return updateTunnelInDashboard(dashboard, runtimeId, (tunnel) =>
    tunnel.autoRecoverEnabled === enabled ? tunnel : { ...tunnel, autoRecoverEnabled: enabled },
  );
}

/**
 * ダッシュボード内の対象トンネルだけを必要時に差し替える
 */
function updateTunnelInDashboard(
  dashboard: DashboardState | null,
  runtimeId: string,
  updateTunnel: (tunnel: TunnelView) => TunnelView,
): DashboardState | null {
  if (dashboard === null) {
    return dashboard;
  }

  const index = dashboard.tunnels.findIndex((tunnel) => tunnel.runtimeId === runtimeId);
  if (index === -1) {
    return dashboard;
  }

  const nextTunnel = updateTunnel(dashboard.tunnels[index]);
  if (nextTunnel === dashboard.tunnels[index]) {
    return dashboard;
  }

  const tunnels = dashboard.tunnels.slice();
  tunnels[index] = nextTunnel;

  return { ...dashboard, tunnels };
}

/**
 * タグ絞り込みの選択状態を切り替える
 */
function toggleTag(current: string[], tag: string): string[] {
  if (current.includes(tag)) {
    return current.filter((currentTag) => currentTag !== tag);
  }

  return [...current, tag];
}

/**
 * 新規トーストを表示上限に応じて投入または待機させる
 */
function appendOperationToast(
  current: OperationToastState,
  toast: OperationToastItem,
): OperationToastState {
  if (current.queue.length === 0 && !operationToastsIncludeExiting(current.toasts)) {
    if (current.toasts.length < maxOperationToastCount) {
      return {
        queue: [],
        toasts: [...current.toasts, toast],
      };
    }

    return {
      queue: [toast],
      toasts: startOldestOperationToastExit(current.toasts),
    };
  }

  return {
    ...current,
    queue: [...current.queue, toast],
  };
}

/**
 * 指定トーストを退場状態へ変更する
 */
function dismissOperationToastById(current: OperationToastState, id: number): OperationToastState {
  let changed = false;
  const toasts = current.toasts.map((toast) => {
    if (toast.id !== id || toast.status === "exiting") {
      return toast;
    }

    changed = true;
    return { ...toast, status: "exiting" as const };
  });

  if (!changed) {
    return current;
  }

  return {
    ...current,
    toasts,
  };
}

/**
 * 退場完了後に待機中トーストを順番に投入する
 */
function removeOperationToastById(current: OperationToastState, id: number): OperationToastState {
  if (!current.toasts.some((toast) => toast.id === id)) {
    return current;
  }

  return fillOperationToastVacancy({
    queue: current.queue,
    toasts: current.toasts.filter((toast) => toast.id !== id),
  });
}

/**
 * 表示中トーストをすべて退場状態へ変更し、待機キューを破棄する
 */
function dismissAllOperationToasts(current: OperationToastState): OperationToastState {
  return {
    queue: [],
    toasts: current.toasts.map((toast) =>
      toast.status === "exiting" ? toast : { ...toast, status: "exiting" },
    ),
  };
}

/**
 * 最古の表示中トーストを退場状態へ変更する
 */
function startOldestOperationToastExit(toasts: OperationToastItem[]): OperationToastItem[] {
  const targetIndex = toasts.findIndex((toast) => toast.status === "visible");

  if (targetIndex < 0) {
    return toasts;
  }

  return toasts.map((toast, index) =>
    index === targetIndex ? { ...toast, status: "exiting" } : toast,
  );
}

/**
 * 空いた表示枠へ待機中トーストを投入する
 */
function fillOperationToastVacancy(current: OperationToastState): OperationToastState {
  const vacantCount = maxOperationToastCount - current.toasts.length;

  if (vacantCount <= 0 || current.queue.length === 0) {
    return startNextQueuedOperationToastExit(current);
  }

  const inserted = current.queue.slice(0, vacantCount);
  const remainingQueue = current.queue.slice(vacantCount);

  return startNextQueuedOperationToastExit({
    queue: remainingQueue,
    toasts: [...current.toasts, ...inserted],
  });
}

/**
 * 待機中トーストが残る場合に次の退場を開始する
 */
function startNextQueuedOperationToastExit(current: OperationToastState): OperationToastState {
  if (
    current.queue.length === 0 ||
    current.toasts.length < maxOperationToastCount ||
    operationToastsIncludeExiting(current.toasts)
  ) {
    return current;
  }

  return {
    ...current,
    toasts: startOldestOperationToastExit(current.toasts),
  };
}

/**
 * 退場中トーストの有無を判定する
 */
function operationToastsIncludeExiting(toasts: OperationToastItem[]): boolean {
  return toasts.some((toast) => toast.status === "exiting");
}

/**
 * 操作結果を通知文へ変換する
 */
function operationMessage(report: OperationReport): OperationToastInput | null {
  const successCount = report.succeeded.length;
  const failureCount = report.failed.length;

  if (successCount === 0 && failureCount === 0) {
    return null;
  }

  if (failureCount === 0) {
    return {
      kind: "success",
      summary: `${successCount} 件の操作が完了しました`,
    };
  }

  const failed = report.failed.map((failure) => `${failure.id}: ${failure.message}`).join("\n");
  return {
    kind: successCount > 0 ? "warning" : "error",
    summary: `${successCount} 件成功、${failureCount} 件失敗しました`,
    detail: failed,
  };
}

/**
 * 実行中操作の表示ラベルを生成する
 */
function operationProgressLabel(progress: OperationProgress): string {
  const operation = progress.command === "start_tunnels" ? "開始" : "停止";
  const completedCount = clampCompletedCount(progress.completedCount, progress.totalCount);

  return `${completedCount} / ${progress.totalCount} 件を${operation}中`;
}

/**
 * 完了件数を総件数の範囲内へ正規化する
 */
function clampCompletedCount(completedCount: number, totalCount: number): number {
  return Math.max(0, Math.min(completedCount, totalCount));
}

/**
 * 操作開始表示が画面へ反映される描画機会まで待機する
 */
function waitForNextPaint(): Promise<void> {
  return new Promise((resolve) => {
    window.requestAnimationFrame(() => {
      window.requestAnimationFrame(() => resolve());
    });
  });
}

/**
 * 通知種別を shadcn/ui 互換の状態値へ変換する
 */
function alertStatus(kind: AlertMessageProps["kind"]): AlertStatus {
  if (kind === "success") {
    return "success";
  }

  if (kind === "warning") {
    return "warning";
  }

  if (kind === "error") {
    return "danger";
  }

  return "accent";
}

/**
 * 通知種別に対応するアイコンを生成する
 */
function alertIcon(kind: AlertMessageProps["kind"], size: number): ReactElement {
  const iconClassName =
    kind === "success"
      ? "text-success"
      : kind === "warning"
        ? "text-warning"
        : kind === "error"
          ? "text-danger"
          : "text-primary";

  if (kind === "success") {
    return <CheckCircle2 className={iconClassName} size={size} />;
  }

  return <AlertTriangle className={iconClassName} size={size} />;
}

/**
 * unknown のエラー値を表示文字列へ変換する
 */
function stringifyError(error: unknown): string {
  if (error instanceof Error) {
    return error.message;
  }

  if (typeof error === "string") {
    return error;
  }

  return "予期しないエラーが発生しました";
}

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
