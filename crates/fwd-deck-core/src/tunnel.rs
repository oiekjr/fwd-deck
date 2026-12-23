use std::{
    collections::{HashMap, HashSet},
    env,
    fmt::{self, Display},
    io,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

use thiserror::Error;

use crate::{
    ResolvedTimeoutConfig, ResolvedTunnelConfig, TunnelState, TunnelStateFile,
    config::{ssh_field_errors, unbracket_host},
    state::{
        ProcessIdentity, StateFileError, normalize_runtime_source_path, read_state_file,
        runtime_id_for_resolved_tunnel, tunnel_runtime_id_from_normalized_source_path,
        write_state_file,
    },
};

const STARTUP_LISTEN_CONFIRMATION_MILLISECONDS: u64 = 1_000;
const STARTUP_PROBE_INTERVAL_MILLISECONDS: u64 = 25;

/// 起動中プロセスの状態を表現する
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    Running,
    Stale,
}

/// 起動処理で開始されたトンネルを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedTunnel {
    pub state: TunnelState,
}

/// トンネル開始時のプロセス起動条件を表現する
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartTunnelOptions {
    pub detach: bool,
}

/// 停止処理で扱ったトンネルを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoppedTunnel {
    pub state: TunnelState,
    pub previous_state: ProcessState,
}

/// 状態確認時のトンネル情報を表現する
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelRuntimeStatus {
    pub state: TunnelState,
    pub process_state: ProcessState,
}

/// ローカルポートを使用しているプロセス一覧を表現する
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalPortProcesses(Vec<LocalPortProcess>);

impl LocalPortProcesses {
    /// プロセス一覧を初期化する
    pub fn new(processes: Vec<LocalPortProcess>) -> Self {
        Self(processes)
    }

    /// プロセス一覧が空かを判定する
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// 指定PIDを含むかを判定する
    pub fn contains_pid(&self, pid: u32) -> bool {
        self.0.iter().any(|process| process.pid == pid)
    }
}

impl Display for LocalPortProcesses {
    /// エラーメッセージへ付加するプロセス情報を出力する
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return Ok(());
        }

        let process_labels = self
            .0
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let noun = if self.0.len() == 1 {
            "listening process"
        } else {
            "listening processes"
        };

        write!(formatter, "; {noun}: {process_labels}")
    }
}

/// ローカルポートを使用しているプロセスを表現する
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPortProcess {
    pub command: String,
    pub pid: u32,
    pub endpoint: Option<String>,
}

impl Display for LocalPortProcess {
    /// プロセス情報を表示用文字列へ変換する
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} (pid: {}", self.command, self.pid)?;

        if let Some(endpoint) = &self.endpoint {
            write!(formatter, ", endpoint: {endpoint}")?;
        }

        write!(formatter, ")")
    }
}

/// トンネル実行時の失敗理由を表現する
#[derive(Debug, Error)]
pub enum TunnelRuntimeError {
    #[error(transparent)]
    State(#[from] StateFileError),
    #[error("Tunnel is already running: {name} (pid: {pid})")]
    AlreadyRunning {
        runtime_id: String,
        name: String,
        pid: u32,
    },
    #[error("Tunnel is not tracked: {runtime_id}")]
    NotTracked { runtime_id: String },
    #[error(
        "Local endpoint is not available: {name} ({local_host}:{local_port}): {source}{processes}"
    )]
    LocalEndpointUnavailable {
        name: String,
        local_host: String,
        local_port: u16,
        source: io::Error,
        processes: LocalPortProcesses,
    },
    #[error("Failed to start ssh for tunnel: {name}: {source}")]
    Spawn { name: String, source: io::Error },
    #[error("Failed to inspect ssh startup for tunnel: {name}: {source}")]
    StartupCheck { name: String, source: io::Error },
    #[error("Tunnel start worker panicked: {name}")]
    StartWorkerPanic { name: String },
    #[error("ssh exited before the tunnel was ready: {name}: {status}")]
    EarlyExit {
        name: String,
        status: std::process::ExitStatus,
    },
    #[error("Failed to stop tunnel: {name} (pid: {pid}): {source}")]
    Stop {
        name: String,
        pid: u32,
        source: io::Error,
    },
}

/// トンネルを開始し、接続設定とプロセスの識別情報を状態ファイルに保存する。
pub fn start_tunnel(
    resolved: &ResolvedTunnelConfig,
    state_path: &Path,
) -> Result<StartedTunnel, TunnelRuntimeError> {
    start_tunnel_with_options(resolved, state_path, StartTunnelOptions::default())
}

/// 指定オプションで起動し、プロセスの識別情報を取得できない場合は起動を取り消す。
pub fn start_tunnel_with_options(
    resolved: &ResolvedTunnelConfig,
    state_path: &Path,
    options: StartTunnelOptions,
) -> Result<StartedTunnel, TunnelRuntimeError> {
    let mut state_file = read_state_file(state_path)?;
    let runtime_id = runtime_id_for_resolved_tunnel(resolved);

    if let Some(existing) = state_file.get(&runtime_id)
        && tunnel_is_running(existing)
    {
        return Err(TunnelRuntimeError::AlreadyRunning {
            runtime_id: existing.runtime_id.clone(),
            name: existing.name.clone(),
            pid: existing.pid,
        });
    }

    let started = start_tunnel_without_state_write(resolved, options)?;
    state_file.upsert(started.state.clone());
    write_state_file(state_path, &state_file)?;

    Ok(started)
}

/// 複数トンネルを状態ファイル単位で開始する
pub fn start_tunnels(
    resolved_tunnels: &[ResolvedTunnelConfig],
    state_path: &Path,
    parallelism: usize,
) -> Result<Vec<Result<StartedTunnel, TunnelRuntimeError>>, TunnelRuntimeError> {
    start_tunnels_with_options(
        resolved_tunnels,
        state_path,
        parallelism,
        StartTunnelOptions::default(),
    )
}

/// 複数トンネルを指定オプションで状態ファイル単位で開始する
pub fn start_tunnels_with_options(
    resolved_tunnels: &[ResolvedTunnelConfig],
    state_path: &Path,
    parallelism: usize,
    options: StartTunnelOptions,
) -> Result<Vec<Result<StartedTunnel, TunnelRuntimeError>>, TunnelRuntimeError> {
    start_tunnels_with_options_and_progress(
        resolved_tunnels,
        state_path,
        parallelism,
        options,
        |_index, _result| {},
    )
}

/// 複数トンネルを状態ファイル単位で開始し、各結果確定時に通知する
pub fn start_tunnels_with_progress<F>(
    resolved_tunnels: &[ResolvedTunnelConfig],
    state_path: &Path,
    parallelism: usize,
    on_result: F,
) -> Result<Vec<Result<StartedTunnel, TunnelRuntimeError>>, TunnelRuntimeError>
where
    F: FnMut(usize, &Result<StartedTunnel, TunnelRuntimeError>),
{
    start_tunnels_with_options_and_progress(
        resolved_tunnels,
        state_path,
        parallelism,
        StartTunnelOptions::default(),
        on_result,
    )
}

/// 複数トンネルを指定オプションで開始し、各結果確定時に通知する
pub fn start_tunnels_with_options_and_progress<F>(
    resolved_tunnels: &[ResolvedTunnelConfig],
    state_path: &Path,
    parallelism: usize,
    options: StartTunnelOptions,
    mut on_result: F,
) -> Result<Vec<Result<StartedTunnel, TunnelRuntimeError>>, TunnelRuntimeError>
where
    F: FnMut(usize, &Result<StartedTunnel, TunnelRuntimeError>),
{
    let mut state_file = read_state_file(state_path)?;
    let mut results = (0..resolved_tunnels.len())
        .map(|_| None)
        .collect::<Vec<_>>();
    let mut pending_jobs = Vec::new();
    let existing_state_probe = RuntimeStatusProbe::from_states(&state_file.tunnels);
    let existing_states = index_tunnel_states_by_runtime_id(&state_file);
    let mut runtime_id_cache = RuntimeIdCache::default();

    for (index, resolved) in resolved_tunnels.iter().enumerate() {
        let runtime_id = runtime_id_cache.runtime_id_for_resolved_tunnel(resolved);

        if let Some(existing) = existing_states.get(runtime_id.as_str())
            && existing_state_probe.process_state_for(existing) == ProcessState::Running
        {
            let result = Err(TunnelRuntimeError::AlreadyRunning {
                runtime_id: existing.runtime_id.clone(),
                name: existing.name.clone(),
                pid: existing.pid,
            });
            on_result(index, &result);
            results[index] = Some(result);
            continue;
        }

        pending_jobs.push(StartTunnelJob {
            index,
            resolved: resolved.clone(),
        });
    }

    start_tunnel_jobs(
        &pending_jobs,
        parallelism.max(1),
        options,
        &mut results,
        &mut on_result,
    );

    let mut started_states = results
        .iter()
        .filter_map(Option::as_ref)
        .flatten()
        .map(|started| started.state.clone())
        .peekable();

    if started_states.peek().is_some() {
        state_file.upsert_all(started_states);
        write_state_file(state_path, &state_file)?;
    }

    Ok(results
        .into_iter()
        .map(|result| result.expect("start tunnel result should be recorded"))
        .collect())
}

/// 並列数の範囲で空いた枠から次の SSHプロセスを開始し、待ち受けを一括確認する。
fn start_tunnel_jobs<F>(
    jobs: &[StartTunnelJob],
    parallelism: usize,
    options: StartTunnelOptions,
    results: &mut [Option<Result<StartedTunnel, TunnelRuntimeError>>],
    on_result: &mut F,
) where
    F: FnMut(usize, &Result<StartedTunnel, TunnelRuntimeError>),
{
    let mut completed = (0..jobs.len()).map(|_| None).collect::<Vec<_>>();
    let mut pending = Vec::with_capacity(parallelism.min(jobs.len()));
    let mut next_job = 0;
    let mut next_report_index = 0;

    while next_job < jobs.len() || !pending.is_empty() {
        while pending.len() < parallelism && next_job < jobs.len() {
            match spawn_pending_tunnel_start(next_job, &jobs[next_job].resolved, options) {
                Ok(start) => pending.push(start),
                Err(error) => completed[next_job] = Some(Err(error)),
            }
            next_job += 1;
        }

        pending.retain_mut(|start| {
            let resolved = &jobs[start.job_index].resolved;
            let Some(error) = inspect_ssh_startup_exit(&mut start.child, resolved) else {
                return true;
            };

            completed[start.job_index] = Some(Err(error));
            false
        });
        report_completed_start_results(
            jobs,
            &mut completed,
            &mut next_report_index,
            results,
            on_result,
        );

        if pending.is_empty() {
            continue;
        }

        let local_port_processes = probe_startup_listeners(
            pending.iter().map(|start| {
                (
                    start.child.id(),
                    jobs[start.job_index].resolved.tunnel.local_port,
                )
            }),
            find_local_port_processes_by_ports_for_pids,
        );
        let now = Instant::now();

        pending.retain_mut(|start| {
            let resolved = &jobs[start.job_index].resolved;
            let local_port = resolved.tunnel.local_port;
            let is_listening = local_port_processes
                .get(&local_port)
                .is_some_and(|processes| processes.contains_pid(start.child.id()));

            if !is_listening && now < start.deadline {
                return true;
            }

            completed[start.job_index] =
                Some(started_tunnel_from_child(resolved, &mut start.child));
            false
        });
        report_completed_start_results(
            jobs,
            &mut completed,
            &mut next_report_index,
            results,
            on_result,
        );

        if next_job < jobs.len() && pending.len() < parallelism {
            continue;
        }

        if let Some(next_deadline) = pending.iter().map(|start| start.deadline).min() {
            let now = Instant::now();
            thread::sleep(
                startup_probe_interval().min(next_deadline.saturating_duration_since(now)),
            );
        }
    }

    debug_assert_eq!(next_report_index, jobs.len());
}

/// SSHプロセスを開始して起動確認へ登録する
fn spawn_pending_tunnel_start(
    job_index: usize,
    resolved: &ResolvedTunnelConfig,
    options: StartTunnelOptions,
) -> Result<PendingTunnelStart, TunnelRuntimeError> {
    ensure_local_endpoint_available(resolved)?;

    let child = spawn_ssh_tunnel_with_options(resolved, options)?;
    let deadline = Instant::now() + startup_readiness_wait_period(resolved.timeouts);

    Ok(PendingTunnelStart {
        job_index,
        child,
        deadline,
    })
}

/// 起動直後のSSHプロセスが終了したか確認する
fn inspect_ssh_startup_exit(
    child: &mut Child,
    resolved: &ResolvedTunnelConfig,
) -> Option<TunnelRuntimeError> {
    match child.try_wait() {
        Ok(Some(status)) => Some(TunnelRuntimeError::EarlyExit {
            name: resolved.tunnel.name.clone(),
            status,
        }),
        Err(source) => Some(TunnelRuntimeError::StartupCheck {
            name: resolved.tunnel.name.clone(),
            source,
        }),
        Ok(None) => None,
    }
}

/// 起動待ちPIDとポートを1回の詳細probeへ集約する
fn probe_startup_listeners<I, F>(targets: I, probe: F) -> HashMap<u16, LocalPortProcesses>
where
    I: IntoIterator<Item = (u32, u16)>,
    F: FnOnce(&HashSet<u16>, &HashSet<u32>) -> HashMap<u16, LocalPortProcesses>,
{
    let mut local_ports = HashSet::new();
    let mut pids = HashSet::new();

    for (pid, local_port) in targets {
        pids.insert(pid);
        local_ports.insert(local_port);
    }

    probe(&local_ports, &pids)
}

/// 入力順で確定済みの起動結果を通知する
fn report_completed_start_results<F>(
    jobs: &[StartTunnelJob],
    completed: &mut [Option<Result<StartedTunnel, TunnelRuntimeError>>],
    next_report_index: &mut usize,
    results: &mut [Option<Result<StartedTunnel, TunnelRuntimeError>>],
    on_result: &mut F,
) where
    F: FnMut(usize, &Result<StartedTunnel, TunnelRuntimeError>),
{
    while *next_report_index < jobs.len() {
        let Some(result) = completed[*next_report_index].take() else {
            break;
        };
        let result_index = jobs[*next_report_index].index;
        on_result(result_index, &result);
        results[result_index] = Some(result);
        *next_report_index += 1;
    }
}

/// トンネル状態の一覧を取得する
pub fn tunnel_statuses(state_path: &Path) -> Result<Vec<TunnelRuntimeStatus>, TunnelRuntimeError> {
    let state_file = read_state_file(state_path)?;
    let probe = RuntimeStatusProbe::for_monitoring(&state_file.tunnels);

    Ok(tunnel_statuses_from_state_file(state_file, &probe))
}

/// 複数状態ファイルのトンネル状態一覧をまとめて取得する
pub fn tunnel_statuses_for_state_files(
    state_paths: &[&Path],
) -> Result<Vec<Vec<TunnelRuntimeStatus>>, TunnelRuntimeError> {
    let state_files = state_paths
        .iter()
        .map(|path| read_state_file(path))
        .collect::<Result<Vec<_>, _>>()?;
    let probe = RuntimeStatusProbe::for_monitoring(
        state_files
            .iter()
            .flat_map(|state_file| state_file.tunnels.iter()),
    );

    Ok(state_files
        .into_iter()
        .map(|state_file| tunnel_statuses_from_state_file(state_file, &probe))
        .collect())
}

/// 読み込み済み状態ファイルを検査済みのプロセス状態と結合する
fn tunnel_statuses_from_state_file(
    state_file: TunnelStateFile,
    probe: &RuntimeStatusProbe,
) -> Vec<TunnelRuntimeStatus> {
    state_file
        .tunnels
        .into_iter()
        .map(|state| {
            let process_state = probe.process_state_for(&state);

            TunnelRuntimeStatus {
                state,
                process_state,
            }
        })
        .collect()
}

/// 起動時のプロセスと照合できた場合だけ停止し、停止済みの状態を削除する。
pub fn stop_tunnel(
    runtime_id: &str,
    state_path: &Path,
) -> Result<StoppedTunnel, TunnelRuntimeError> {
    let mut state_file = read_state_file(state_path)?;
    let probe = RuntimeStatusProbe::from_states(&state_file.tunnels);
    let stopped = stop_tunnel_from_state_file(&mut state_file, &probe, runtime_id)?;

    write_state_file(state_path, &state_file)?;

    Ok(stopped)
}

/// 状態ファイル単位で複数のトンネルを停止し、照合に失敗した状態は保持する。
pub fn stop_tunnels(
    runtime_ids: &[String],
    state_path: &Path,
) -> Result<Vec<Result<StoppedTunnel, TunnelRuntimeError>>, TunnelRuntimeError> {
    stop_tunnels_with_progress(runtime_ids, state_path, |_index, _result| {})
}

/// トンネルごとに照合と停止の結果を通知し、失敗した状態は保持する。
pub fn stop_tunnels_with_progress<F>(
    runtime_ids: &[String],
    state_path: &Path,
    mut on_result: F,
) -> Result<Vec<Result<StoppedTunnel, TunnelRuntimeError>>, TunnelRuntimeError>
where
    F: FnMut(usize, &Result<StoppedTunnel, TunnelRuntimeError>),
{
    let mut state_file = read_state_file(state_path)?;
    let probe = RuntimeStatusProbe::from_states(&state_file.tunnels);
    let mut results = Vec::with_capacity(runtime_ids.len());
    let mut removal_counts = HashMap::<&str, usize>::new();

    {
        let indexed_states = index_tunnel_states_by_runtime_id(&state_file);
        let mut removed_runtime_ids = HashSet::<&str>::new();

        for (index, runtime_id) in runtime_ids.iter().enumerate() {
            let runtime_id = runtime_id.as_str();
            let result = stop_tunnel_from_indexed_state_file(
                &indexed_states,
                &removed_runtime_ids,
                &probe,
                runtime_id,
            );

            if result.is_ok() {
                removed_runtime_ids.insert(runtime_id);
                *removal_counts.entry(runtime_id).or_default() += 1;
            }

            on_result(index, &result);
            results.push(result);
        }
    }

    if !removal_counts.is_empty() {
        remove_tunnel_states_by_runtime_id_counts(&mut state_file, &mut removal_counts);
        write_state_file(state_path, &state_file)?;
    }

    Ok(results)
}

/// 読み込み済み状態ファイルから指定トンネルを停止して削除する
fn stop_tunnel_from_state_file(
    state_file: &mut TunnelStateFile,
    probe: &RuntimeStatusProbe,
    runtime_id: &str,
) -> Result<StoppedTunnel, TunnelRuntimeError> {
    let Some(state) = state_file.get(runtime_id).cloned() else {
        return Err(TunnelRuntimeError::NotTracked {
            runtime_id: runtime_id.to_owned(),
        });
    };
    let previous_state = probe.process_state_for(&state);

    if previous_state == ProcessState::Running {
        stop_process(&state)?;
    }

    let state = state_file
        .remove(runtime_id)
        .expect("checked tunnel state should remain removable");

    Ok(StoppedTunnel {
        state,
        previous_state,
    })
}

/// 状態ファイル内のトンネルを runtime ID で参照できる索引を生成する
fn index_tunnel_states_by_runtime_id(state_file: &TunnelStateFile) -> HashMap<&str, &TunnelState> {
    let mut states = HashMap::with_capacity(state_file.tunnels.len());

    for state in &state_file.tunnels {
        states.entry(state.runtime_id.as_str()).or_insert(state);
    }

    states
}

/// 索引済み状態ファイルから指定トンネルを停止対象として解決する
fn stop_tunnel_from_indexed_state_file(
    states: &HashMap<&str, &TunnelState>,
    removed_runtime_ids: &HashSet<&str>,
    probe: &RuntimeStatusProbe,
    runtime_id: &str,
) -> Result<StoppedTunnel, TunnelRuntimeError> {
    if removed_runtime_ids.contains(runtime_id) {
        return Err(TunnelRuntimeError::NotTracked {
            runtime_id: runtime_id.to_owned(),
        });
    }

    let Some(state) = states.get(runtime_id).copied() else {
        return Err(TunnelRuntimeError::NotTracked {
            runtime_id: runtime_id.to_owned(),
        });
    };
    let previous_state = probe.process_state_for(state);

    if previous_state == ProcessState::Running {
        stop_process(state)?;
    }

    Ok(StoppedTunnel {
        state: state.clone(),
        previous_state,
    })
}

/// 停止済み runtime ID に対応する状態だけを状態ファイルから削除する
fn remove_tunnel_states_by_runtime_id_counts(
    state_file: &mut TunnelStateFile,
    removal_counts: &mut HashMap<&str, usize>,
) {
    state_file.tunnels.retain(|state| {
        let Some(count) = removal_counts.get_mut(state.runtime_id.as_str()) else {
            return true;
        };

        if *count == 0 {
            return true;
        }

        *count -= 1;
        false
    });
}

/// 設定ファイルパスの正規化結果を再利用して runtime ID を生成する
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

/// トンネル状態から実行状態を判定する
fn tunnel_process_state(state: &TunnelState) -> ProcessState {
    RuntimeStatusProbe::from_states(std::slice::from_ref(state)).process_state_for(state)
}

/// 状態ファイル内の runtime 検査結果を保持する
#[derive(Debug)]
struct RuntimeStatusProbe {
    pid_is_running: HashMap<u32, bool>,
    local_port_processes: HashMap<u16, LocalPortProcesses>,
    #[cfg(target_os = "macos")]
    confirmed_listeners: HashSet<(u32, u16)>,
}

impl RuntimeStatusProbe {
    /// 表示・監視時だけ OS から直接取得した待ち受け情報を利用する。
    fn for_monitoring<'a>(states: impl IntoIterator<Item = &'a TunnelState>) -> Self {
        Self::inspect(states, true)
    }

    /// 状態一覧からプロセス状態の検査結果を初期化する
    fn from_states<'a>(states: impl IntoIterator<Item = &'a TunnelState>) -> Self {
        Self::inspect(states, false)
    }

    fn inspect<'a>(states: impl IntoIterator<Item = &'a TunnelState>, _monitoring: bool) -> Self {
        let mut pid_is_running = HashMap::new();
        let mut running_pids = HashSet::new();
        let mut local_ports = HashSet::new();
        #[cfg(target_os = "macos")]
        let mut confirmed_listeners = HashSet::new();

        for state in states {
            let is_running = pid_is_running
                .entry(state.pid)
                .or_insert_with(|| process_is_running(state.pid));

            if *is_running {
                #[cfg(target_os = "macos")]
                if _monitoring && macos_has_listener(state.pid, state.local_port) {
                    confirmed_listeners.insert((state.pid, state.local_port));
                    continue;
                }

                running_pids.insert(state.pid);
                local_ports.insert(state.local_port);
            }
        }

        let local_port_processes =
            find_local_port_processes_by_ports_for_pids(&local_ports, &running_pids);

        Self {
            pid_is_running,
            local_port_processes,
            #[cfg(target_os = "macos")]
            confirmed_listeners,
        }
    }

    /// 保存済み runtime の現在状態を判定する
    fn process_state_for(&self, state: &TunnelState) -> ProcessState {
        #[cfg(target_os = "macos")]
        if self
            .confirmed_listeners
            .contains(&(state.pid, state.local_port))
        {
            return ProcessState::Running;
        }

        let pid_is_running = self
            .pid_is_running
            .get(&state.pid)
            .copied()
            .unwrap_or(false);
        let Some(local_port_processes) = self.local_port_processes.get(&state.local_port) else {
            return process_state_from_probe(
                state.pid,
                pid_is_running,
                &LocalPortProcesses::default(),
            );
        };

        process_state_from_probe(state.pid, pid_is_running, local_port_processes)
    }
}

/// macOS で対象プロセスの TCP待ち受けを確認する。取得できない場合も false を返す。
#[cfg(target_os = "macos")]
pub fn macos_has_listener(pid: u32, port: u16) -> bool {
    unsafe extern "C" {
        fn fwd_deck_has_listener(pid: libc::pid_t, port: u16) -> bool;
    }

    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };

    // SAFETY: C 側には値だけを渡す。取得用バッファは C 側で確保してサイズを検査する。
    unsafe { fwd_deck_has_listener(pid, port) }
}

/// トンネルPIDとLISTEN状態が一致するかを判定する
fn tunnel_is_running(state: &TunnelState) -> bool {
    tunnel_process_state(state) == ProcessState::Running
}

/// PID存在確認とLISTEN確認から実行状態を判定する
fn process_state_from_probe(
    pid: u32,
    pid_is_running: bool,
    local_port_processes: &LocalPortProcesses,
) -> ProcessState {
    if pid_is_running && local_port_processes.contains_pid(pid) {
        ProcessState::Running
    } else {
        ProcessState::Stale
    }
}

/// 検証済みの設定から接続先の前にオプション終端を置いた SSH起動引数を構築する。
pub fn build_ssh_command_args(resolved: &ResolvedTunnelConfig) -> Vec<String> {
    build_ssh_args(resolved)
}

/// SSH 起動引数を構築する
fn build_ssh_args(resolved: &ResolvedTunnelConfig) -> Vec<String> {
    let tunnel = &resolved.tunnel;
    let timeouts = resolved.timeouts;
    let local_forward = format!(
        "{}:{}:{}:{}",
        forward_host(tunnel.effective_local_host()),
        tunnel.local_port,
        forward_host(&tunnel.remote_host),
        tunnel.remote_port
    );
    let mut args = vec![
        "-N".to_owned(),
        "-L".to_owned(),
        local_forward,
        "-o".to_owned(),
        "ExitOnForwardFailure=yes".to_owned(),
        "-o".to_owned(),
        format!("ConnectTimeout={}", timeouts.connect_timeout_seconds),
        "-o".to_owned(),
        format!(
            "ServerAliveInterval={}",
            timeouts.server_alive_interval_seconds
        ),
        "-o".to_owned(),
        format!("ServerAliveCountMax={}", timeouts.server_alive_count_max),
    ];

    if let Some(port) = tunnel.ssh_port {
        args.push("-p".to_owned());
        args.push(port.to_string());
    }

    if let Some(identity_file) = &tunnel.identity_file {
        args.push("-i".to_owned());
        args.push(expand_home_path(identity_file));
    }

    args.push("--".to_owned());
    args.push(format!(
        "{}@{}",
        tunnel.ssh_user,
        unbracket_host(&tunnel.ssh_host)
    ));

    args
}

/// OpenSSH の -L では IPv6アドレスを角括弧で囲む。
fn forward_host(host: &str) -> String {
    if host.contains(':') {
        return format!("[{}]", unbracket_host(host));
    }

    host.to_owned()
}

/// 起動後の早期終了確認までの待機時間を取得する
fn start_grace_period(timeouts: ResolvedTimeoutConfig) -> Duration {
    Duration::from_millis(timeouts.start_grace_milliseconds)
}

/// 起動確認でLISTEN状態を待つ上限時間を取得する
fn startup_readiness_wait_period(timeouts: ResolvedTimeoutConfig) -> Duration {
    start_grace_period(timeouts).max(Duration::from_millis(
        STARTUP_LISTEN_CONFIRMATION_MILLISECONDS,
    ))
}

/// 起動状態確認の間隔を取得する
fn startup_probe_interval() -> Duration {
    Duration::from_millis(STARTUP_PROBE_INTERVAL_MILLISECONDS)
}

/// 状態ファイル更新を呼び出し元へ委ねて SSH プロセスを開始する
fn start_tunnel_without_state_write(
    resolved: &ResolvedTunnelConfig,
    options: StartTunnelOptions,
) -> Result<StartedTunnel, TunnelRuntimeError> {
    ensure_local_endpoint_available(resolved)?;

    let mut child = spawn_ssh_tunnel_with_options(resolved, options)?;
    wait_for_tunnel_readiness(&mut child, resolved)?;

    started_tunnel_from_child(resolved, &mut child)
}

/// 停止対象を後から照合できなければ、所有している子プロセスを起動中に回収する。
fn started_tunnel_from_child(
    resolved: &ResolvedTunnelConfig,
    child: &mut Child,
) -> Result<StartedTunnel, TunnelRuntimeError> {
    let pid = child.id();
    let process = process_identity(pid).map_err(|source| {
        if child.kill().is_ok() {
            let _ = child.wait();
        }

        TunnelRuntimeError::StartupCheck {
            name: resolved.tunnel.name.clone(),
            source,
        }
    })?;

    let mut state = TunnelState::from_resolved_tunnel(resolved, pid, current_unix_seconds());
    state
        .launch
        .as_mut()
        .expect("new state has launch info")
        .process = Some(process);
    Ok(StartedTunnel { state })
}

/// SSH プロセスの早期終了と local port のLISTEN状態を確認する
fn wait_for_tunnel_readiness(
    child: &mut Child,
    resolved: &ResolvedTunnelConfig,
) -> Result<(), TunnelRuntimeError> {
    let deadline = Instant::now() + startup_readiness_wait_period(resolved.timeouts);

    loop {
        if let Some(status) =
            child
                .try_wait()
                .map_err(|source| TunnelRuntimeError::StartupCheck {
                    name: resolved.tunnel.name.clone(),
                    source,
                })?
        {
            return Err(TunnelRuntimeError::EarlyExit {
                name: resolved.tunnel.name.clone(),
                status,
            });
        }

        if local_port_is_listening_for_pid(child.id(), resolved.tunnel.local_port) {
            return Ok(());
        }

        let now = Instant::now();
        if now >= deadline {
            return Ok(());
        }

        thread::sleep(startup_probe_interval().min(deadline - now));
    }
}

/// 並列開始対象の元位置と設定を保持する
#[derive(Debug, Clone)]
struct StartTunnelJob {
    index: usize,
    resolved: ResolvedTunnelConfig,
}

/// 起動確認中の SSH子プロセスを保持する
#[derive(Debug)]
struct PendingTunnelStart {
    job_index: usize,
    child: Child,
    deadline: Instant,
}

/// SSH 子プロセスを指定オプションで起動する
fn spawn_ssh_tunnel_with_options(
    resolved: &ResolvedTunnelConfig,
    options: StartTunnelOptions,
) -> Result<std::process::Child, TunnelRuntimeError> {
    let mut command = Command::new("ssh");
    command
        .args(build_ssh_args(resolved))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    apply_start_options_to_command(&mut command, options, &resolved.tunnel.name)?;

    command.spawn().map_err(|source| TunnelRuntimeError::Spawn {
        name: resolved.tunnel.name.clone(),
        source,
    })
}

/// 起動オプションを子プロセスコマンドへ適用する
fn apply_start_options_to_command(
    command: &mut Command,
    options: StartTunnelOptions,
    name: &str,
) -> Result<(), TunnelRuntimeError> {
    apply_detach_to_command(command, options.detach).map_err(|source| TunnelRuntimeError::Spawn {
        name: name.to_owned(),
        source,
    })
}

/// Unix では子プロセスを新しいセッションへ切り離す
#[cfg(unix)]
fn apply_detach_to_command(command: &mut Command, detach: bool) -> io::Result<()> {
    if !detach {
        return Ok(());
    }

    // SAFETY: fork 後かつ exec 前に setsid を呼び、子プロセスのセッションだけを変更する
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }

            Ok(())
        });
    }

    Ok(())
}

/// 非 Unix では detach 指定を既存の通常起動として扱う
#[cfg(not(unix))]
fn apply_detach_to_command(_command: &mut Command, _detach: bool) -> io::Result<()> {
    Ok(())
}

/// 名前解決やポートの確保に先立って SSH引数を検証する。
fn ensure_local_endpoint_available(
    resolved: &ResolvedTunnelConfig,
) -> Result<(), TunnelRuntimeError> {
    let tunnel = &resolved.tunnel;
    if let Some(message) = ssh_field_errors(tunnel).next() {
        return Err(TunnelRuntimeError::Spawn {
            name: tunnel.name.clone(),
            source: io::Error::new(io::ErrorKind::InvalidInput, message),
        });
    }

    let local_host = unbracket_host(tunnel.effective_local_host());
    let local_port = tunnel.local_port;

    TcpListener::bind((local_host, local_port))
        .map(drop)
        .map_err(|source| TunnelRuntimeError::LocalEndpointUnavailable {
            name: tunnel.name.clone(),
            local_host: local_host.to_owned(),
            local_port,
            source,
            processes: find_local_port_processes(local_port),
        })
}

/// ローカルポートを使用している LISTEN プロセスを取得する
fn find_local_port_processes(local_port: u16) -> LocalPortProcesses {
    find_local_port_processes_by_ports(&HashSet::from([local_port]))
        .remove(&local_port)
        .unwrap_or_default()
}

/// 指定PIDが local port をLISTENしているかを判定する
fn local_port_is_listening_for_pid(pid: u32, local_port: u16) -> bool {
    find_local_port_processes_by_ports_for_pids(&HashSet::from([local_port]), &HashSet::from([pid]))
        .remove(&local_port)
        .unwrap_or_default()
        .contains_pid(pid)
}

/// 複数ローカルポートの LISTEN プロセスを 1 回の lsof で取得する
fn find_local_port_processes_by_ports(
    local_ports: &HashSet<u16>,
) -> HashMap<u16, LocalPortProcesses> {
    find_local_port_processes_by_ports_with_pid_filter(local_ports, None)
}

/// 指定PIDが使う複数ローカルポートの LISTEN プロセスを取得する
fn find_local_port_processes_by_ports_for_pids(
    local_ports: &HashSet<u16>,
    pids: &HashSet<u32>,
) -> HashMap<u16, LocalPortProcesses> {
    find_local_port_processes_by_ports_with_pid_filter(local_ports, Some(pids))
}

/// 必要に応じて PID を絞り込んで待ち受け中のプロセスを取得する。
fn find_local_port_processes_by_ports_with_pid_filter(
    local_ports: &HashSet<u16>,
    pids: Option<&HashSet<u32>>,
) -> HashMap<u16, LocalPortProcesses> {
    if local_ports.is_empty() || pids.is_some_and(HashSet::is_empty) {
        return HashMap::new();
    }

    let mut command = Command::new("lsof");
    command.arg("-nP");

    if let Some(pids) = pids {
        // ポートを個別に指定すると未開通のものが1つでもあれば lsof が失敗する。
        // 指定した PID の待ち受けを取得し、対象ポートは出力を分類するときに絞り込む。
        command
            .arg("-a")
            .arg("-p")
            .arg(lsof_pid_list(pids))
            .arg("-iTCP");
    } else {
        for local_port in local_ports {
            command.arg(format!("-iTCP:{local_port}"));
        }
    }

    command
        .arg("-sTCP:LISTEN")
        .arg("-Fpcn")
        .stdin(Stdio::null())
        .stderr(Stdio::null());

    let output = command.output();

    let Ok(output) = output else {
        return HashMap::new();
    };

    if !output.status.success() {
        return HashMap::new();
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    group_local_port_processes_by_port(parse_lsof_processes(&stdout), local_ports)
}

/// lsof の PID 絞り込み引数を生成する
fn lsof_pid_list(pids: &HashSet<u32>) -> String {
    let mut pids = pids.iter().copied().collect::<Vec<_>>();
    pids.sort_unstable();

    pids.into_iter()
        .map(|pid| pid.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// lsof の field 出力からプロセス情報を抽出する
fn parse_lsof_processes(output: &str) -> LocalPortProcesses {
    let mut processes = Vec::new();
    let mut current = LocalPortProcessBuilder::default();

    for line in output.lines().filter(|line| !line.is_empty()) {
        let (field, value) = line.split_at(1);

        match field {
            "p" => {
                processes.extend(current.into_processes());
                current = LocalPortProcessBuilder::from_pid(value);
            }
            "c" => current.command = non_empty_string(value),
            "n" => {
                if let Some(endpoint) = non_empty_string(value) {
                    current.endpoints.push(endpoint);
                }
            }
            _ => {}
        }
    }

    processes.extend(current.into_processes());

    LocalPortProcesses::new(processes)
}

/// LISTEN プロセスをローカルポートごとに分類する
fn group_local_port_processes_by_port(
    processes: LocalPortProcesses,
    local_ports: &HashSet<u16>,
) -> HashMap<u16, LocalPortProcesses> {
    let mut grouped = HashMap::<u16, Vec<LocalPortProcess>>::new();

    for process in processes.0 {
        let Some(local_port) = process.endpoint.as_deref().and_then(listen_endpoint_port) else {
            continue;
        };

        if local_ports.contains(&local_port) {
            grouped.entry(local_port).or_default().push(process);
        }
    }

    grouped
        .into_iter()
        .map(|(local_port, processes)| (local_port, LocalPortProcesses::new(processes)))
        .collect()
}

/// lsof の endpoint 表記から LISTEN ポートを抽出する
fn listen_endpoint_port(endpoint: &str) -> Option<u16> {
    let endpoint = endpoint
        .trim()
        .strip_suffix(" (LISTEN)")
        .unwrap_or(endpoint)
        .trim();
    let socket = endpoint
        .rsplit_once(' ')
        .map_or(endpoint, |(_protocol, socket)| socket);
    let (_host, port) = socket.rsplit_once(':')?;

    port.parse().ok()
}

/// 空ではない文字列を保持する
fn non_empty_string(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

/// lsof field 出力の途中状態を表現する
#[derive(Debug, Default)]
struct LocalPortProcessBuilder {
    pid: Option<u32>,
    command: Option<String>,
    endpoints: Vec<String>,
}

impl LocalPortProcessBuilder {
    /// PID 行からプロセス情報の組み立てを開始する
    fn from_pid(value: &str) -> Self {
        Self {
            pid: value.parse().ok(),
            command: None,
            endpoints: Vec::new(),
        }
    }

    /// 組み立て済みプロセス情報へ変換する
    fn into_processes(self) -> Vec<LocalPortProcess> {
        let Some(pid) = self.pid else {
            return Vec::new();
        };
        let command = self.command.unwrap_or_else(|| "unknown".to_owned());

        if self.endpoints.is_empty() {
            return vec![LocalPortProcess {
                command,
                pid,
                endpoint: None,
            }];
        }

        self.endpoints
            .into_iter()
            .map(|endpoint| LocalPortProcess {
                command: command.clone(),
                pid,
                endpoint: Some(endpoint),
            })
            .collect()
    }
}

/// プロセスが存在するかを判定する
#[cfg(unix)]
fn process_is_running(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };

    // SAFETY: signal 0 はプロセス存在確認のみを行い、メモリ安全性へ影響しない
    unsafe { libc::kill(pid, 0) == 0 }
}

/// プロセスが存在するかを判定する
#[cfg(not(unix))]
fn process_is_running(pid: u32) -> bool {
    Command::new("kill")
        .arg("-0")
        .arg(pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// 追跡を開始したプロセスと照合できない場合は状態を残して停止を拒否する。
fn stop_process(state: &TunnelState) -> Result<(), TunnelRuntimeError> {
    let expected = state
        .launch
        .as_ref()
        .and_then(|launch| launch.process.as_ref());
    if state.pid == 0 || expected.is_none() || process_identity(state.pid).ok().as_ref() != expected
    {
        return Err(TunnelRuntimeError::Stop {
            name: state.name.clone(),
            pid: state.pid,
            source: io::Error::other(
                "process identity could not be verified; check the process manually",
            ),
        });
    }

    terminate_process(state)
}

#[cfg(target_os = "macos")]
fn process_identity(pid: u32) -> io::Result<ProcessIdentity> {
    unsafe extern "C" {
        fn fwd_deck_process_identity(
            pid: libc::pid_t,
            seconds: *mut u64,
            micros: *mut u64,
            path: *mut u8,
            capacity: u32,
        ) -> bool;
    }

    let pid = libc::pid_t::try_from(pid).map_err(io::Error::other)?;
    let mut seconds = 0;
    let mut micros = 0;
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: 出力先は呼び出し中有効で、配列の実際の長さを渡す。
    let found = unsafe {
        fwd_deck_process_identity(
            pid,
            &mut seconds,
            &mut micros,
            path.as_mut_ptr(),
            path.len() as u32,
        )
    };
    if !found {
        return Err(io::Error::other("cannot inspect process identity"));
    }

    let path = std::ffi::CStr::from_bytes_until_nul(&path).map_err(io::Error::other)?;
    Ok(ProcessIdentity {
        started: format!("{seconds}.{micros:06}"),
        executable: PathBuf::from(path.to_str().map_err(io::Error::other)?),
    })
}

/// Linux の起動時刻はブートからの経過時間なのでブート ID と組み合わせる。
#[cfg(target_os = "linux")]
fn process_identity(pid: u32) -> io::Result<ProcessIdentity> {
    let executable = std::fs::read_link(format!("/proc/{pid}/exe"))?;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    // comm（第2フィールド）には空白や閉じ括弧が含まれ得る。starttime は第22フィールド。
    let ticks = stat
        .rsplit_once(')')
        .and_then(|(_, fields)| fields.split_ascii_whitespace().nth(22 - 3))
        .ok_or_else(|| io::Error::other("missing process start time"))?
        .parse::<u64>()
        .map_err(io::Error::other)?;

    Ok(ProcessIdentity {
        started: format!("{}:{ticks}", boot.trim()),
        executable,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn process_identity(pid: u32) -> io::Result<ProcessIdentity> {
    let read_field = |field: &str| -> io::Result<String> {
        let output = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", field])
            .env("LC_ALL", "C")
            .output()?;
        let value = std::str::from_utf8(&output.stdout)
            .map_err(io::Error::other)?
            .trim();
        if !output.status.success() || value.is_empty() {
            return Err(io::Error::other("cannot inspect process identity"));
        }

        Ok(value.to_owned())
    };

    Ok(ProcessIdentity {
        started: read_field("lstart=")?,
        executable: PathBuf::from(read_field("comm=")?),
    })
}

/// プロセスへ終了シグナルを送信する
#[cfg(unix)]
fn terminate_process(state: &TunnelState) -> Result<(), TunnelRuntimeError> {
    let pid = libc::pid_t::try_from(state.pid).map_err(|_| TunnelRuntimeError::Stop {
        name: state.name.clone(),
        pid: state.pid,
        source: io::Error::new(
            io::ErrorKind::InvalidInput,
            "pid does not fit platform pid_t",
        ),
    })?;

    // SAFETY: pid_t へ変換済みの PID に終了シグナルを送信するだけで、メモリ安全性へ影響しない
    if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
        return Ok(());
    }

    Err(TunnelRuntimeError::Stop {
        name: state.name.clone(),
        pid: state.pid,
        source: io::Error::last_os_error(),
    })
}

/// プロセスへ終了シグナルを送信する
#[cfg(not(unix))]
fn terminate_process(state: &TunnelState) -> Result<(), TunnelRuntimeError> {
    Command::new("kill")
        .arg("-TERM")
        .arg(state.pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|source| TunnelRuntimeError::Stop {
            name: state.name.clone(),
            pid: state.pid,
            source,
        })
        .and_then(|status| {
            if status.success() {
                Ok(())
            } else {
                Err(TunnelRuntimeError::Stop {
                    name: state.name.clone(),
                    pid: state.pid,
                    source: io::Error::other(format!("kill exited with {status}")),
                })
            }
        })
}

/// 現在時刻を UNIX 秒で取得する
fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// `~/` で始まるパスを HOME 配下の絶対パスへ展開する
fn expand_home_path(path: &str) -> String {
    let Some(rest) = path.strip_prefix("~/") else {
        return path.to_owned();
    };

    env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join(rest).display().to_string())
        .unwrap_or_else(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use std::{
        net::TcpListener,
        path::PathBuf,
        process::{self, Command, Stdio},
    };

    use crate::{ConfigSource, ConfigSourceKind, TimeoutConfig, TunnelConfig, TunnelStateFile};
    use tempfile::TempDir;

    use super::*;

    /// SSH 起動引数が設定値から生成されることを検証する
    #[test]
    fn build_ssh_args_uses_tunnel_configuration() {
        let resolved = resolved_tunnel();

        let args = build_ssh_args(&resolved);

        assert!(args.contains(&"-N".to_owned()));
        assert!(args.contains(&"-L".to_owned()));
        assert!(args.contains(&"127.0.0.1:15432:db.internal:5432".to_owned()));
        assert!(args.contains(&"ConnectTimeout=15".to_owned()));
        assert!(args.contains(&"user@bastion.example.com".to_owned()));
    }

    #[test]
    fn ssh_args_delimit_destination_and_bracket_ipv6_once() {
        let mut resolved = resolved_tunnel();
        resolved.tunnel.local_host = Some("[::1]".to_owned());
        resolved.tunnel.remote_host = "2001:db8::1".to_owned();
        resolved.tunnel.ssh_host = "dev_jump-1".to_owned();

        let args = build_ssh_command_args(&resolved);

        assert_eq!(&args[args.len() - 2..], ["--", "user@dev_jump-1"]);
        assert!(args.contains(&"[::1]:15432:[2001:db8::1]:5432".to_owned()));
    }

    #[test]
    fn startup_requires_valid_ssh_fields_before_binding() {
        let mut resolved = resolved_tunnel();
        resolved.tunnel.ssh_user = "-invalid".to_owned();

        let result = ensure_local_endpoint_available(&resolved);

        assert!(
            matches!(result, Err(TunnelRuntimeError::Spawn { source, .. }) if source.kind() == io::ErrorKind::InvalidInput)
        );
    }

    #[test]
    fn auto_recovery_checks_every_connection_field_and_requires_launch_info() {
        let resolved = resolved_tunnel();
        let mut state = TunnelState::from_resolved_tunnel(&resolved, 1000, 1);
        let changes: [fn(&mut crate::TunnelConfig); 9] = [
            |t| t.local_host = Some("0.0.0.0".to_owned()),
            |t| t.local_port += 1,
            |t| t.remote_host.push_str(".changed"),
            |t| t.remote_port += 1,
            |t| t.ssh_user.push('2'),
            |t| t.ssh_host.push_str(".changed"),
            |t| t.ssh_port = Some(2222),
            |t| t.identity_file = Some("other-key".to_owned()),
            |t| t.enabled = false,
        ];

        for change in changes {
            let mut updated = resolved.clone();
            change(&mut updated.tunnel);
            assert!(!state.allows_auto_recovery(&updated));
        }

        let mut renamed_description = resolved.clone();
        renamed_description.tunnel.description = Some("new description".to_owned());
        assert!(state.allows_auto_recovery(&renamed_description));
        state.launch = None;
        assert!(!state.allows_auto_recovery(&resolved));
    }

    #[cfg(unix)]
    #[test]
    fn stop_requires_matching_os_start_time_and_executable() {
        let mut child = Command::new("sleep").arg("5").spawn().unwrap();
        let started = started_tunnel_from_child(&resolved_tunnel(), &mut child).unwrap();
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.toml");
        let mut file = TunnelStateFile::new();
        file.upsert(started.state);
        write_state_file(&path, &file).unwrap();
        let state = read_state_file(&path).unwrap().tunnels.remove(0);

        let mut changed = state.clone();
        changed
            .launch
            .as_mut()
            .unwrap()
            .process
            .as_mut()
            .unwrap()
            .started
            .push('0');
        assert!(stop_process(&changed).is_err());
        let mut changed = state.clone();
        changed
            .launch
            .as_mut()
            .unwrap()
            .process
            .as_mut()
            .unwrap()
            .executable = PathBuf::from("other");
        assert!(stop_process(&changed).is_err());
        changed.launch = None;
        assert!(stop_process(&changed).is_err());
        assert!(child.try_wait().unwrap().is_none());

        stop_process(&state).unwrap();
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
    }

    /// SSH 起動引数が解決済みタイムアウト設定から生成されることを検証する
    #[test]
    fn build_ssh_args_uses_timeout_settings() {
        let mut resolved = resolved_tunnel();
        resolved.timeouts = ResolvedTimeoutConfig {
            connect_timeout_seconds: 5,
            server_alive_interval_seconds: 10,
            server_alive_count_max: 2,
            start_grace_milliseconds: 50,
        };

        let args = build_ssh_args(&resolved);

        assert!(args.contains(&"ConnectTimeout=5".to_owned()));
        assert!(args.contains(&"ServerAliveInterval=10".to_owned()));
        assert!(args.contains(&"ServerAliveCountMax=2".to_owned()));
    }

    /// 起動確認待機時間が解決済みタイムアウト設定から生成されることを検証する
    #[test]
    fn start_grace_period_uses_timeout_settings() {
        let timeouts = ResolvedTimeoutConfig {
            connect_timeout_seconds: 5,
            server_alive_interval_seconds: 10,
            server_alive_count_max: 2,
            start_grace_milliseconds: 50,
        };

        let duration = start_grace_period(timeouts);

        assert_eq!(duration, Duration::from_millis(50));
    }

    /// 起動確認待機時間がLISTEN確認用の最小時間を持つことを検証する
    #[test]
    fn startup_readiness_wait_period_has_listen_confirmation_floor() {
        let short_grace = ResolvedTimeoutConfig {
            start_grace_milliseconds: 50,
            ..ResolvedTimeoutConfig::default()
        };
        let long_grace = ResolvedTimeoutConfig {
            start_grace_milliseconds: 1_500,
            ..ResolvedTimeoutConfig::default()
        };

        assert_eq!(
            startup_readiness_wait_period(short_grace),
            Duration::from_millis(STARTUP_LISTEN_CONFIRMATION_MILLISECONDS)
        );
        assert_eq!(
            startup_readiness_wait_period(long_grace),
            Duration::from_millis(1_500)
        );
    }

    /// 同一バッチの起動確認対象を1回の詳細probeへ集約することを検証する
    #[test]
    fn startup_listener_probe_aggregates_batch_targets_once() {
        let mut probe_calls = 0;
        let mut observed_ports = HashSet::new();
        let mut observed_pids = HashSet::new();

        let processes =
            probe_startup_listeners([(1001, 15432), (1002, 25432)], |local_ports, pids| {
                probe_calls += 1;
                observed_ports = local_ports.clone();
                observed_pids = pids.clone();
                HashMap::new()
            });

        assert_eq!(probe_calls, 1);
        assert_eq!(observed_ports, HashSet::from([15432, 25432]));
        assert_eq!(observed_pids, HashSet::from([1001, 1002]));
        assert!(processes.is_empty());
    }

    #[test]
    fn startup_probe_keeps_ready_port_while_another_is_not_listening() {
        let ready = TcpListener::bind("127.0.0.1:0").unwrap();
        let ready_port = ready.local_addr().unwrap().port();
        let other = std::net::TcpStream::connect(ready.local_addr().unwrap()).unwrap();
        let other_port = other.local_addr().unwrap().port();
        let unrelated = TcpListener::bind("127.0.0.1:0").unwrap();

        let listeners = probe_startup_listeners(
            [(process::id(), ready_port), (process::id(), other_port)],
            find_local_port_processes_by_ports_for_pids,
        );

        assert!(listeners[&ready_port].contains_pid(process::id()));
        assert!(!listeners.contains_key(&other_port));
        assert!(!listeners.contains_key(&unrelated.local_addr().unwrap().port()));
    }

    #[test]
    fn tracked_probe_distinguishes_running_and_stale_ports_on_the_same_pid() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let resolved = resolved_tunnel_with_local_port(port);
        let active = TunnelState::from_resolved_tunnel(&resolved, process::id(), 1);
        let mut stale = active.clone();
        let other = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        stale.local_port = other.local_addr().unwrap().port();

        let probe = RuntimeStatusProbe::from_states([&active, &stale]);

        assert_eq!(probe.process_state_for(&active), ProcessState::Running);
        assert_eq!(probe.process_state_for(&stale), ProcessState::Stale);
    }

    /// 後続の起動結果が先に確定しても入力順で通知することを検証する
    #[test]
    fn completed_start_results_are_reported_in_input_order() {
        let jobs = vec![
            StartTunnelJob {
                index: 0,
                resolved: resolved_tunnel(),
            },
            StartTunnelJob {
                index: 1,
                resolved: resolved_tunnel(),
            },
        ];
        let mut completed = (0..jobs.len()).map(|_| None).collect::<Vec<_>>();
        completed[1] = Some(Err(TunnelRuntimeError::StartWorkerPanic {
            name: "second".to_owned(),
        }));
        completed[0] = Some(Err(TunnelRuntimeError::StartWorkerPanic {
            name: "first".to_owned(),
        }));
        let mut results = (0..jobs.len()).map(|_| None).collect::<Vec<_>>();
        let mut next_report_index = 0;
        let mut reported_indexes = Vec::new();
        let mut on_result = |index, _result: &Result<StartedTunnel, TunnelRuntimeError>| {
            reported_indexes.push(index);
        };

        report_completed_start_results(
            &jobs,
            &mut completed,
            &mut next_report_index,
            &mut results,
            &mut on_result,
        );

        assert_eq!(reported_indexes, vec![0, 1]);
        assert_eq!(next_report_index, jobs.len());
        assert!(matches!(
            &results[0],
            Some(Err(TunnelRuntimeError::StartWorkerPanic { name })) if name == "first"
        ));
        assert!(matches!(
            &results[1],
            Some(Err(TunnelRuntimeError::StartWorkerPanic { name })) if name == "second"
        ));
    }

    /// 起動オプションの既定値が既存の非 detach 起動を維持することを検証する
    #[test]
    fn start_tunnel_options_default_keeps_child_attached() {
        let options = StartTunnelOptions::default();

        assert!(!options.detach);
    }

    /// detach 指定が子プロセスを親と別のセッションへ移すことを検証する
    #[cfg(unix)]
    #[test]
    fn apply_start_options_detaches_child_process_group() {
        // SAFETY: signal を送らず、呼び出し元プロセスのセッション情報だけを参照する
        let parent_sid = unsafe { libc::getsid(0) };
        // SAFETY: signal を送らず、呼び出し元プロセスのプロセスグループだけを参照する
        let parent_pgid = unsafe { libc::getpgrp() };
        let mut command = Command::new("sleep");
        command
            .arg("5")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        apply_start_options_to_command(&mut command, StartTunnelOptions { detach: true }, "sleep")
            .expect("apply detach option");

        let mut child = command.spawn().expect("spawn sleep process");
        let child_pid = libc::pid_t::try_from(child.id()).expect("child pid fits pid_t");
        // SAFETY: signal を送らず、テスト子プロセスのセッション情報だけを参照する
        let child_sid = unsafe { libc::getsid(child_pid) };
        // SAFETY: signal を送らず、テスト子プロセスのプロセスグループだけを参照する
        let child_pgid = unsafe { libc::getpgid(child_pid) };

        // SAFETY: テストで起動した子プロセスへ終了シグナルを送信するだけで、メモリ安全性へ影響しない
        unsafe {
            libc::kill(child_pid, libc::SIGTERM);
        }
        child.wait().expect("wait sleep process");

        assert_ne!(child_sid, -1);
        assert_ne!(child_pgid, -1);
        assert_ne!(child_sid, parent_sid);
        assert_ne!(child_pgid, parent_pgid);
        assert_eq!(child_sid, child_pid);
        assert_eq!(child_pgid, child_pid);
    }

    /// 一括開始が起動済みトンネルを起動処理なしで報告することを検証する
    #[test]
    fn start_tunnels_reports_already_running_tunnels() {
        let temp_dir = TempDir::new().expect("create state directory");
        let state_path = temp_dir.path().join("state.toml");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let local_port = listener.local_addr().expect("read listener address").port();
        let resolved = resolved_tunnel_with_local_port(local_port);
        let mut state = TunnelStateFile::new();
        state.upsert(TunnelState::from_resolved_tunnel(
            &resolved,
            process::id(),
            1_700_000_000,
        ));
        write_state_file(&state_path, &state).expect("write state file");

        let results = start_tunnels(&[resolved], &state_path, 4).expect("start tunnels");

        assert_eq!(results.len(), 1);
        assert!(matches!(
            &results[0],
            Err(TunnelRuntimeError::AlreadyRunning { name, .. }) if name == "db"
        ));
    }

    /// 一括開始が結果確定時に進捗通知を呼ぶことを検証する
    #[test]
    fn start_tunnels_reports_progress_for_already_running_tunnels() {
        let temp_dir = TempDir::new().expect("create state directory");
        let state_path = temp_dir.path().join("state.toml");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let local_port = listener.local_addr().expect("read listener address").port();
        let resolved = resolved_tunnel_with_local_port(local_port);
        let mut state = TunnelStateFile::new();
        state.upsert(TunnelState::from_resolved_tunnel(
            &resolved,
            process::id(),
            1_700_000_000,
        ));
        write_state_file(&state_path, &state).expect("write state file");
        let mut reported_indexes = Vec::new();

        start_tunnels_with_progress(&[resolved], &state_path, 4, |index, _result| {
            reported_indexes.push(index);
        })
        .expect("start tunnels");

        assert_eq!(reported_indexes, vec![0]);
    }

    /// 一括停止が状態ファイル更新と進捗通知を状態ファイル単位で行うことを検証する
    #[test]
    fn stop_tunnels_removes_stale_tunnels_and_reports_progress() {
        let temp_dir = TempDir::new().expect("create state directory");
        let state_path = temp_dir.path().join("state.toml");
        let db = resolved_tunnel();
        let cache = ResolvedTunnelConfig::new(
            ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml")),
            TunnelConfig {
                name: "cache".to_owned(),
                local_port: 25432,
                ..resolved_tunnel().tunnel
            },
        );
        let mut state = TunnelStateFile::new();
        state.upsert(TunnelState::from_resolved_tunnel(
            &db,
            u32::MAX,
            1_700_000_000,
        ));
        state.upsert(TunnelState::from_resolved_tunnel(
            &cache,
            u32::MAX,
            1_700_000_000,
        ));
        write_state_file(&state_path, &state).expect("write state file");
        let runtime_ids = vec![
            runtime_id_for_resolved_tunnel(&db),
            "missing".to_owned(),
            runtime_id_for_resolved_tunnel(&cache),
        ];
        let mut reported_indexes = Vec::new();

        let results = stop_tunnels_with_progress(&runtime_ids, &state_path, |index, _result| {
            reported_indexes.push(index);
        })
        .expect("stop tunnels");

        assert!(matches!(
            &results[0],
            Ok(stopped)
                if stopped.state.name == "db" && stopped.previous_state == ProcessState::Stale
        ));
        assert!(matches!(
            &results[1],
            Err(TunnelRuntimeError::NotTracked { runtime_id }) if runtime_id == "missing"
        ));
        assert!(matches!(
            &results[2],
            Ok(stopped)
                if stopped.state.name == "cache" && stopped.previous_state == ProcessState::Stale
        ));
        assert_eq!(reported_indexes, vec![0, 1, 2]);
        assert!(
            read_state_file(&state_path)
                .expect("read state file")
                .tunnels
                .is_empty()
        );
    }

    /// 一括停止で重複指定された runtime ID は 1 回だけ削除されることを検証する
    #[test]
    fn stop_tunnels_reports_duplicate_runtime_id_as_not_tracked_after_first_stop() {
        let temp_dir = TempDir::new().expect("create state directory");
        let state_path = temp_dir.path().join("state.toml");
        let db = resolved_tunnel();
        let mut state = TunnelStateFile::new();
        state.upsert(TunnelState::from_resolved_tunnel(
            &db,
            u32::MAX,
            1_700_000_000,
        ));
        write_state_file(&state_path, &state).expect("write state file");
        let runtime_id = runtime_id_for_resolved_tunnel(&db);
        let runtime_ids = vec![runtime_id.clone(), runtime_id.clone()];

        let results = stop_tunnels(&runtime_ids, &state_path).expect("stop tunnels");

        assert!(matches!(
            &results[0],
            Ok(stopped)
                if stopped.state.name == "db" && stopped.previous_state == ProcessState::Stale
        ));
        assert!(matches!(
            &results[1],
            Err(TunnelRuntimeError::NotTracked { runtime_id: duplicate }) if duplicate == &runtime_id
        ));
        assert!(
            read_state_file(&state_path)
                .expect("read state file")
                .tunnels
                .is_empty()
        );
    }

    /// LISTEN確認が対象PIDのローカルポートを検出することを検証する
    #[test]
    fn local_port_is_listening_for_pid_detects_current_process_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let local_port = listener.local_addr().expect("read listener address").port();

        assert!(local_port_is_listening_for_pid(process::id(), local_port));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_probe_matches_only_tcp_listeners_and_detects_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let udp = std::net::UdpSocket::bind(("127.0.0.1", port)).unwrap();

        assert!(macos_has_listener(process::id(), port));
        drop(listener);
        assert!(!macos_has_listener(process::id(), port));
        drop(udp);
    }

    /// 複数状態ファイルの状態取得が入力順のファイル単位で結果を返すことを検証する
    #[test]
    fn tunnel_statuses_for_state_files_preserves_file_groups() {
        let temp_dir = TempDir::new().expect("create state directory");
        let running_state_path = temp_dir.path().join("running-state.toml");
        let stale_state_path = temp_dir.path().join("stale-state.toml");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let local_port = listener.local_addr().expect("read listener address").port();
        let running_resolved = resolved_tunnel_with_local_port(local_port);
        let stale_resolved = ResolvedTunnelConfig::new(
            ConfigSource::new(ConfigSourceKind::Global, PathBuf::from("global.toml")),
            TunnelConfig {
                name: "cache".to_owned(),
                local_port: 25432,
                ..resolved_tunnel().tunnel
            },
        );
        let mut running_state = TunnelStateFile::new();
        let mut stale_state = TunnelStateFile::new();

        running_state.upsert(TunnelState::from_resolved_tunnel(
            &running_resolved,
            process::id(),
            1_700_000_000,
        ));
        stale_state.upsert(TunnelState::from_resolved_tunnel(
            &stale_resolved,
            u32::MAX,
            1_700_000_000,
        ));
        write_state_file(&running_state_path, &running_state).expect("write running state file");
        write_state_file(&stale_state_path, &stale_state).expect("write stale state file");

        let results = tunnel_statuses_for_state_files(&[
            running_state_path.as_path(),
            stale_state_path.as_path(),
        ])
        .expect("read statuses");

        assert_eq!(results.len(), 2);
        assert_eq!(results[0][0].state.name, "db");
        assert_eq!(results[0][0].process_state, ProcessState::Running);
        assert_eq!(results[1][0].state.name, "cache");
        assert_eq!(results[1][0].process_state, ProcessState::Stale);
    }

    /// PIDが存在し、同じPIDがLISTENしている場合にRunningと判定する
    #[test]
    fn process_state_from_probe_returns_running_for_listening_pid() {
        let pid = 1234;
        let processes = LocalPortProcesses::new(vec![LocalPortProcess {
            command: "ssh".to_owned(),
            pid,
            endpoint: Some("127.0.0.1:15432 (LISTEN)".to_owned()),
        }]);

        let state = process_state_from_probe(pid, true, &processes);

        assert_eq!(state, ProcessState::Running);
    }

    /// PIDが存在しても別PIDだけがLISTENしている場合にStaleと判定する
    #[test]
    fn process_state_from_probe_returns_stale_for_non_listening_pid() {
        let processes = LocalPortProcesses::new(vec![LocalPortProcess {
            command: "postgres".to_owned(),
            pid: 5678,
            endpoint: Some("127.0.0.1:15432 (LISTEN)".to_owned()),
        }]);

        let state = process_state_from_probe(1234, true, &processes);

        assert_eq!(state, ProcessState::Stale);
    }

    /// PIDが存在しない場合にLISTEN状態へ依存せずStaleと判定する
    #[test]
    fn process_state_from_probe_returns_stale_for_missing_pid() {
        let processes = LocalPortProcesses::new(vec![LocalPortProcess {
            command: "ssh".to_owned(),
            pid: 1234,
            endpoint: Some("127.0.0.1:15432 (LISTEN)".to_owned()),
        }]);

        let state = process_state_from_probe(1234, false, &processes);

        assert_eq!(state, ProcessState::Stale);
    }

    /// LISTEN検査結果が空の場合にStaleと判定する
    #[test]
    fn process_state_from_probe_returns_stale_for_empty_listen_probe() {
        let processes = LocalPortProcesses::default();

        let state = process_state_from_probe(1234, true, &processes);

        assert_eq!(state, ProcessState::Stale);
    }

    /// lsof の field 出力から LISTEN プロセス情報を抽出できることを検証する
    #[test]
    fn parse_lsof_processes_reads_field_output() {
        let output = "\
p1234
cssh
n127.0.0.1:15432 (LISTEN)
p5678
cpostgres
n*:15432 (LISTEN)
";

        let processes = parse_lsof_processes(output);

        assert_eq!(
            processes,
            LocalPortProcesses::new(vec![
                LocalPortProcess {
                    command: "ssh".to_owned(),
                    pid: 1234,
                    endpoint: Some("127.0.0.1:15432 (LISTEN)".to_owned()),
                },
                LocalPortProcess {
                    command: "postgres".to_owned(),
                    pid: 5678,
                    endpoint: Some("*:15432 (LISTEN)".to_owned()),
                },
            ])
        );
    }

    /// lsof の同一プロセスに複数 endpoint がある場合に endpoint ごとの行として扱うことを検証する
    #[test]
    fn parse_lsof_processes_reads_multiple_endpoints_for_same_process() {
        let output = "\
p1234
cssh
n127.0.0.1:15432 (LISTEN)
n127.0.0.1:25432 (LISTEN)
";

        let processes = parse_lsof_processes(output);

        assert_eq!(
            processes,
            LocalPortProcesses::new(vec![
                LocalPortProcess {
                    command: "ssh".to_owned(),
                    pid: 1234,
                    endpoint: Some("127.0.0.1:15432 (LISTEN)".to_owned()),
                },
                LocalPortProcess {
                    command: "ssh".to_owned(),
                    pid: 1234,
                    endpoint: Some("127.0.0.1:25432 (LISTEN)".to_owned()),
                },
            ])
        );
    }

    /// lsof の endpoint 表記からローカルポートごとに分類できることを検証する
    #[test]
    fn group_local_port_processes_by_port_extracts_requested_ports() {
        let processes = LocalPortProcesses::new(vec![
            LocalPortProcess {
                command: "ssh".to_owned(),
                pid: 1234,
                endpoint: Some("TCP 127.0.0.1:15432 (LISTEN)".to_owned()),
            },
            LocalPortProcess {
                command: "postgres".to_owned(),
                pid: 5678,
                endpoint: Some("*:5432 (LISTEN)".to_owned()),
            },
        ]);
        let ports = HashSet::from([15432]);

        let grouped = group_local_port_processes_by_port(processes, &ports);

        assert_eq!(
            grouped.get(&15432),
            Some(&LocalPortProcesses::new(vec![LocalPortProcess {
                command: "ssh".to_owned(),
                pid: 1234,
                endpoint: Some("TCP 127.0.0.1:15432 (LISTEN)".to_owned()),
            }]))
        );
        assert!(!grouped.contains_key(&5432));
    }

    /// lsof の PID 絞り込み引数が安定した順序で生成されることを検証する
    #[test]
    fn lsof_pid_list_sorts_pids() {
        let pids = HashSet::from([42, 7, 100]);

        let pid_list = lsof_pid_list(&pids);

        assert_eq!(pid_list, "7,42,100");
    }

    /// ポート使用プロセス情報がエラー表示へ含まれることを検証する
    #[test]
    fn local_endpoint_error_displays_listening_processes() {
        let error = TunnelRuntimeError::LocalEndpointUnavailable {
            name: "db".to_owned(),
            local_host: "127.0.0.1".to_owned(),
            local_port: 15432,
            source: io::Error::new(io::ErrorKind::AddrInUse, "address already in use"),
            processes: LocalPortProcesses::new(vec![LocalPortProcess {
                command: "postgres".to_owned(),
                pid: 5678,
                endpoint: Some("127.0.0.1:15432 (LISTEN)".to_owned()),
            }]),
        };

        let message = error.to_string();

        assert!(message.contains("Local endpoint is not available: db (127.0.0.1:15432)"));
        assert!(message.contains(
            "listening process: postgres (pid: 5678, endpoint: 127.0.0.1:15432 (LISTEN))"
        ));
    }

    /// ポート使用プロセス情報が空の場合に追加表示しないことを検証する
    #[test]
    fn empty_local_port_processes_display_is_empty() {
        let processes = LocalPortProcesses::default();

        assert_eq!(processes.to_string(), "");
    }

    /// `~/` 形式の identity_file が HOME 配下へ展開されることを検証する
    #[test]
    fn build_ssh_args_expands_home_in_identity_file() {
        let resolved = resolved_tunnel();

        let args = build_ssh_args(&resolved);

        assert!(args.iter().any(|arg| arg.ends_with("/.ssh/id_ed25519")));
    }

    /// テスト用の統合済みトンネル設定を生成する
    fn resolved_tunnel() -> ResolvedTunnelConfig {
        resolved_tunnel_with_local_port(15432)
    }

    /// テスト用のローカルポートを指定して統合済みトンネル設定を生成する
    fn resolved_tunnel_with_local_port(local_port: u16) -> ResolvedTunnelConfig {
        ResolvedTunnelConfig::new(
            ConfigSource::new(ConfigSourceKind::Local, PathBuf::from("fwd-deck.toml")),
            TunnelConfig {
                name: "db".to_owned(),
                enabled: true,
                description: None,
                tags: Vec::new(),
                local_host: Some("127.0.0.1".to_owned()),
                local_port,
                remote_host: "db.internal".to_owned(),
                remote_port: 5432,
                ssh_user: "user".to_owned(),
                ssh_host: "bastion.example.com".to_owned(),
                ssh_port: None,
                identity_file: Some("~/.ssh/id_ed25519".to_owned()),
                timeouts: TimeoutConfig::default(),
            },
        )
    }
}
