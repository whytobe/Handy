//! Managed local Python sidecar (and optional external HTTP endpoint) bridge
//! for ASR models outside `transcribe-cpp`:
//! - Paxa PoopeyASR-50M (`sidecar:paxa-poopeyasr-50m`)
//! - VISAI OpenSpeech (`sidecar:visai-openspeech`)

use crate::audio_toolkit::encode_wav_bytes;
use crate::engine_supervisor::EngineError;
use crate::settings::{PoopeyAsrWeights, SidecarEndpointConfig, SidecarSettings, VisaiMode};
use anyhow::{anyhow, Context, Result};
use hf_hub::api::tokio::CancellationToken;
use log::{debug, info, warn};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;
use std::collections::VecDeque;
use std::fs;
use std::future::Future;
use std::io::{BufRead, BufReader};
use std::net::{IpAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as StdCommand, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader as TokioBufReader};
use tokio::process::Command as TokioCommand;

pub const PAXA_POOPEYASR_MODEL_ID: &str = "sidecar:paxa-poopeyasr-50m";
pub const VISAI_OPENSPEECH_MODEL_ID: &str = "sidecar:visai-openspeech";

pub const VISAI_HF_REPO: &str = "VISAI-AI/visai-openspeech-offline-flash-preview";

const VISAI_SERVER_PACKAGE: &str =
    "speech-inference-server[cpu] @ git+https://github.com/visai-ai/visai-openspeech-inference-server";
const POOPEY_PACKAGE: &str = "paxa-poopeyasr";

const HEALTH_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(180);
const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(300);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const STDERR_TAIL_LINES: usize = 64;
const MAX_STDERR_LINE_BYTES: usize = 4096;
const HANDY_PROGRESS_PREFIX: &str = "HANDY_PROGRESS ";

/// Parse a `HANDY_PROGRESS <downloaded> <total>` line emitted by a sidecar launcher.
pub fn parse_handy_progress(line: &str) -> Option<(u64, u64)> {
    let rest = line.trim().strip_prefix(HANDY_PROGRESS_PREFIX)?;
    let mut parts = rest.split_whitespace();
    let downloaded = parts.next()?.parse::<u64>().ok()?;
    let total = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((downloaded, total))
}
const MAX_WORD_BOOST_QUERY_BYTES: usize = 3500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SidecarKind {
    PaxaPoopeyAsr,
    VisaiOpenSpeech,
}

impl SidecarKind {
    pub fn all() -> &'static [SidecarKind] {
        &[SidecarKind::PaxaPoopeyAsr, SidecarKind::VisaiOpenSpeech]
    }

    pub fn model_id(self) -> &'static str {
        match self {
            SidecarKind::PaxaPoopeyAsr => PAXA_POOPEYASR_MODEL_ID,
            SidecarKind::VisaiOpenSpeech => VISAI_OPENSPEECH_MODEL_ID,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            SidecarKind::PaxaPoopeyAsr => "paxa-poopeyasr-50m",
            SidecarKind::VisaiOpenSpeech => "visai-openspeech",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            SidecarKind::PaxaPoopeyAsr => "Paxa PoopeyASR-50M",
            SidecarKind::VisaiOpenSpeech => "VISAI OpenSpeech",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            SidecarKind::PaxaPoopeyAsr => "Thai & English ASR (50M, managed local Python sidecar)",
            SidecarKind::VisaiOpenSpeech => {
                "Thai, English & Chinese FastConformer ASR (managed ONNX sidecar)"
            }
        }
    }

    pub fn script_name(self) -> &'static str {
        match self {
            SidecarKind::PaxaPoopeyAsr => "poopeyasr_server.py",
            SidecarKind::VisaiOpenSpeech => "visai_launcher.py",
        }
    }

    pub fn supported_languages(self) -> Vec<String> {
        match self {
            SidecarKind::PaxaPoopeyAsr => vec!["th".to_string(), "en".to_string()],
            SidecarKind::VisaiOpenSpeech => {
                vec!["th".to_string(), "en".to_string(), "zh".to_string()]
            }
        }
    }

    pub fn supports_language_selection(self) -> bool {
        match self {
            SidecarKind::PaxaPoopeyAsr => false,
            SidecarKind::VisaiOpenSpeech => true,
        }
    }

    pub fn supports_language_detection(self) -> bool {
        true
    }

    pub fn accuracy_score(self) -> f32 {
        match self {
            SidecarKind::PaxaPoopeyAsr => 0.90,
            SidecarKind::VisaiOpenSpeech => 0.90,
        }
    }

    pub fn speed_score(self) -> f32 {
        match self {
            SidecarKind::PaxaPoopeyAsr => 0.95,
            SidecarKind::VisaiOpenSpeech => 0.78,
        }
    }

    pub fn estimated_size_mb(self, settings: &SidecarSettings) -> u64 {
        if !self
            .endpoint_config(settings)
            .endpoint_url
            .trim()
            .is_empty()
        {
            return 0;
        }
        match self {
            SidecarKind::PaxaPoopeyAsr => match settings.paxa_poopeyasr_weights {
                PoopeyAsrWeights::Int8 => 57,
                PoopeyAsrWeights::Bf16 => 101,
                PoopeyAsrWeights::Fp32 => 202,
            },
            SidecarKind::VisaiOpenSpeech => 3540,
        }
    }

    pub fn endpoint_config(self, settings: &SidecarSettings) -> &SidecarEndpointConfig {
        match self {
            SidecarKind::PaxaPoopeyAsr => &settings.paxa_poopeyasr,
            SidecarKind::VisaiOpenSpeech => &settings.visai_openspeech,
        }
    }
}

pub fn weights_cli_arg(weights: PoopeyAsrWeights) -> &'static str {
    match weights {
        PoopeyAsrWeights::Int8 => "int8",
        PoopeyAsrWeights::Bf16 => "bf16",
        PoopeyAsrWeights::Fp32 => "fp32",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReadyMarker {
    kind: SidecarKind,
    weights: Option<PoopeyAsrWeights>,
}

pub fn sidecar_root(app_data_dir: &Path, kind: SidecarKind) -> PathBuf {
    app_data_dir.join("sidecars").join(kind.slug())
}

pub fn venv_dir(root: &Path) -> PathBuf {
    root.join(".venv")
}

pub fn venv_python(root: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        venv_dir(root).join("Scripts").join("python.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        venv_dir(root).join("bin").join("python")
    }
}

pub fn model_cache_dir(root: &Path) -> PathBuf {
    root.join("model-cache")
}

fn ready_marker_path(root: &Path) -> PathBuf {
    root.join("ready.json")
}

fn write_ready_marker(
    root: &Path,
    kind: SidecarKind,
    weights: Option<PoopeyAsrWeights>,
) -> Result<()> {
    fs::create_dir_all(root)?;
    let marker = ReadyMarker { kind, weights };
    let path = ready_marker_path(root);
    let tmp = root.join("ready.json.partial");
    fs::write(&tmp, serde_json::to_vec_pretty(&marker)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}

/// Returns `true` when the sidecar can be selected and loaded immediately
/// (either an external endpoint URL is configured, or the managed venv and
/// prepared weights marker are present on disk).
pub fn is_sidecar_ready(
    app_data_dir: &Path,
    kind: SidecarKind,
    settings: &SidecarSettings,
) -> bool {
    if !kind
        .endpoint_config(settings)
        .endpoint_url
        .trim()
        .is_empty()
    {
        return true;
    }
    let root = sidecar_root(app_data_dir, kind);
    venv_python(&root).is_file() && ready_marker_path(&root).is_file()
}

pub fn find_uv_binary() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let bin_name = "uv.exe";
    #[cfg(not(target_os = "windows"))]
    let bin_name = "uv";

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    let mut candidates = Vec::new();
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            candidates.push(home.join(".local/bin/uv"));
            candidates.push(home.join(".cargo/bin/uv"));
        }
        candidates.push(PathBuf::from("/opt/homebrew/bin/uv"));
        candidates.push(PathBuf::from("/usr/local/bin/uv"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let profile = PathBuf::from(profile);
            candidates.push(profile.join(".local\\bin\\uv.exe"));
            candidates.push(profile.join(".cargo\\bin\\uv.exe"));
        }
    }

    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    Err(anyhow!(
        "`uv` was not found in PATH or standard install locations (~/.local/bin/uv, /opt/homebrew/bin/uv). \
         Install uv from https://docs.astral.sh/uv/ to set up managed Python sidecars."
    ))
}

pub fn resolve_sidecar_script(app: &AppHandle, filename: &str) -> Result<PathBuf> {
    if let Ok(resource_path) = app.path().resolve(
        format!("resources/sidecars/{filename}"),
        BaseDirectory::Resource,
    ) {
        if resource_path.is_file() {
            return Ok(resource_path);
        }
    }

    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("sidecars")
        .join(filename);
    if manifest_path.is_file() {
        return Ok(manifest_path);
    }

    Err(anyhow!(
        "Bundled sidecar script '{}' could not be located",
        filename
    ))
}

fn push_setup_stderr_line(tail: &Arc<Mutex<VecDeque<String>>>, buf: &mut Vec<u8>) {
    if buf.is_empty() {
        return;
    }
    let line = String::from_utf8_lossy(buf).trim_end().to_string();
    buf.clear();
    if line.is_empty() {
        return;
    }
    debug!("[sidecar-setup stderr] {}", line);
    let mut guard = tail.lock().unwrap();
    if guard.len() >= 25 {
        guard.pop_front();
    }
    guard.push_back(line);
}

struct DownloadProgressTracker {
    effective_total: u64,
    last_emitted_done: u64,
    last_sample: Option<(Instant, u64)>,
    smoothed_bps: Option<f64>,
}

impl DownloadProgressTracker {
    fn update(&mut self, dl_bytes: u64, hf_total: u64) -> (u64, u64, Option<f64>) {
        if hf_total > 0 {
            self.effective_total = hf_total;
        }
        let total = self.effective_total.max(1);
        let base = total.saturating_mul(15) / 100;
        let max_in_flight = (total.saturating_mul(99) / 100).max(base);

        let raw_done = if hf_total > 0 {
            let span = max_in_flight.saturating_sub(base);
            let clamped = dl_bytes.min(hf_total);
            base + ((clamped as u128 * span as u128) / (hf_total as u128)) as u64
        } else {
            (base + dl_bytes).min(max_in_flight)
        };
        let done = raw_done.max(self.last_emitted_done).min(max_in_flight);
        self.last_emitted_done = done;

        let now = Instant::now();
        if let Some((prev_t, prev_dl)) = self.last_sample {
            let dt = now.duration_since(prev_t).as_secs_f64();
            if dl_bytes > prev_dl && dt >= 0.2 {
                let inst = (dl_bytes - prev_dl) as f64 / dt;
                self.smoothed_bps = Some(match self.smoothed_bps {
                    Some(prev) => prev * 0.65 + inst * 0.35,
                    None => inst,
                });
                self.last_sample = Some((now, dl_bytes));
            } else if dl_bytes < prev_dl {
                self.last_sample = Some((now, dl_bytes));
            }
        } else {
            self.last_sample = Some((now, dl_bytes));
        }

        (done, total, self.smoothed_bps)
    }
}

async fn run_cancellable_command(
    mut cmd: TokioCommand,
    cancel: &CancellationToken,
    step_label: &str,
    mut on_stdout: Option<Box<dyn FnMut(&str) + Send>>,
) -> Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Failed to start {step_label}"))?;

    let stdout_task = child.stdout.take().map(|stdout| {
        tokio::spawn(async move {
            let mut lines = TokioBufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(cb) = on_stdout.as_mut() {
                    cb(&line);
                } else {
                    debug!("[sidecar-setup] {}", line);
                }
            }
        })
    });

    let stderr_tail = Arc::new(Mutex::new(VecDeque::<String>::with_capacity(25)));
    let stderr_task = child.stderr.take().map(|mut stderr| {
        let tail = Arc::clone(&stderr_tail);
        tokio::spawn(async move {
            let mut chunk = [0_u8; 2048];
            let mut line_buf = Vec::with_capacity(256);
            loop {
                match stderr.read(&mut chunk).await {
                    Ok(0) | Err(_) => {
                        push_setup_stderr_line(&tail, &mut line_buf);
                        break;
                    }
                    Ok(n) => {
                        for &b in &chunk[..n] {
                            if b == b'\n' || b == b'\r' {
                                push_setup_stderr_line(&tail, &mut line_buf);
                            } else if line_buf.len() < MAX_STDERR_LINE_BYTES {
                                line_buf.push(b);
                            }
                        }
                    }
                }
            }
        })
    });

    let status = tokio::select! {
        res = child.wait() => res.with_context(|| format!("Failed waiting for {step_label}"))?,
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            if let Some(t) = stdout_task {
                let _ = t.await;
            }
            if let Some(t) = stderr_task {
                let _ = t.await;
            }
            return Err(anyhow!("Setup cancelled"));
        }
    };

    if let Some(t) = stdout_task {
        let _ = t.await;
    }
    if let Some(t) = stderr_task {
        let _ = t.await;
    }

    if !status.success() {
        let tail = {
            let guard = stderr_tail.lock().unwrap();
            guard.iter().cloned().collect::<Vec<_>>().join("\n")
        };
        if tail.is_empty() {
            return Err(anyhow!("{step_label} failed with status {status}"));
        }
        return Err(anyhow!("{step_label} failed ({status}):\n{tail}"));
    }

    Ok(())
}

/// Provision the isolated Python 3.12 virtualenv, install packages, and download
/// model weights for `kind`. Progress values are reported as `(step_done, total, bytes_per_sec)`.
pub async fn setup_sidecar(
    app: &AppHandle,
    app_data_dir: &Path,
    kind: SidecarKind,
    settings: &SidecarSettings,
    cancel: &CancellationToken,
    on_progress: impl FnMut(u64, u64, Option<f64>) + Send + 'static,
) -> Result<()> {
    let total = kind.estimated_size_mb(settings).max(1) * 1024 * 1024;
    let pct = |percent: u64| -> u64 { total.saturating_mul(percent) / 100 };
    let progress_cb = Arc::new(Mutex::new(on_progress));
    let emit = |downloaded: u64, cur_total: u64, bps: Option<f64>| {
        if let Ok(mut cb) = progress_cb.lock() {
            cb(downloaded, cur_total, bps);
        }
    };

    emit(pct(2), total, None);
    let uv = find_uv_binary()?;
    let script = resolve_sidecar_script(app, kind.script_name())?;
    let root = sidecar_root(app_data_dir, kind);
    let venv = venv_dir(&root);
    let py = venv_python(&root);
    let cache = model_cache_dir(&root);
    fs::create_dir_all(&cache)?;

    if cancel.is_cancelled() {
        return Err(anyhow!("Setup cancelled"));
    }

    emit(pct(6), total, None);
    if !py.is_file() {
        info!(
            "Creating Python 3.12 virtualenv for {} at {:?}",
            kind.display_name(),
            venv
        );
        let mut cmd = TokioCommand::new(&uv);
        cmd.arg("venv").arg("--python").arg("3.12").arg(&venv);
        run_cancellable_command(cmd, cancel, "uv venv (--python 3.12)", None).await?;
    }

    emit(pct(12), total, None);
    info!(
        "Installing sidecar dependencies for {}",
        kind.display_name()
    );
    let mut pip_cmd = TokioCommand::new(&uv);
    pip_cmd
        .arg("pip")
        .arg("install")
        .arg("--python")
        .arg(&py)
        .arg("--upgrade");
    match kind {
        SidecarKind::PaxaPoopeyAsr => {
            pip_cmd.arg(POOPEY_PACKAGE);
        }
        SidecarKind::VisaiOpenSpeech => {
            pip_cmd.arg(VISAI_SERVER_PACKAGE);
        }
    }
    run_cancellable_command(pip_cmd, cancel, "uv pip install", None).await?;

    emit(pct(15), total, None);
    info!("Preparing model weights for {}", kind.display_name());
    let mut prep_cmd = TokioCommand::new(&py);
    prep_cmd.arg(&script).arg("prepare");
    // Disable hf_xet so huggingface_hub uses direct HTTPS instead of stalling on xet DNS retries.
    prep_cmd.env("HF_HUB_DISABLE_XET", "1");
    match kind {
        SidecarKind::PaxaPoopeyAsr => {
            prep_cmd
                .arg("--weights")
                .arg(weights_cli_arg(settings.paxa_poopeyasr_weights))
                .arg("--cache-dir")
                .arg(&cache);
        }
        SidecarKind::VisaiOpenSpeech => {
            prep_cmd
                .arg("--model-repo")
                .arg(VISAI_HF_REPO)
                .arg("--model-cache")
                .arg(&cache);
        }
    }
    if !settings.hf_token.trim().is_empty() {
        prep_cmd.env("HF_TOKEN", settings.hf_token.trim());
    }
    let tracker = Arc::new(Mutex::new(DownloadProgressTracker {
        effective_total: total,
        last_emitted_done: pct(15),
        last_sample: None,
        smoothed_bps: None,
    }));
    let cb_for_stdout = Arc::clone(&progress_cb);
    let tracker_for_stdout = Arc::clone(&tracker);
    let on_stdout: Box<dyn FnMut(&str) + Send> = Box::new(move |line: &str| {
        if let Some((dl, hf_total)) = parse_handy_progress(line) {
            let (done, cur_total, bps) = tracker_for_stdout.lock().unwrap().update(dl, hf_total);
            if let Ok(mut cb) = cb_for_stdout.lock() {
                cb(done, cur_total, bps);
            }
        } else {
            debug!("[sidecar-setup] {}", line);
        }
    });
    run_cancellable_command(
        prep_cmd,
        cancel,
        "sidecar model preparation",
        Some(on_stdout),
    )
    .await?;

    let weights_marker = match kind {
        SidecarKind::PaxaPoopeyAsr => Some(settings.paxa_poopeyasr_weights),
        SidecarKind::VisaiOpenSpeech => None,
    };
    write_ready_marker(&root, kind, weights_marker)?;
    let final_total = tracker.lock().unwrap().effective_total.max(1);
    emit(final_total, final_total, None);
    info!("Sidecar {} is ready", kind.display_name());
    Ok(())
}

pub fn delete_sidecar(app_data_dir: &Path, kind: SidecarKind) -> Result<()> {
    let root = sidecar_root(app_data_dir, kind);
    if root.exists() {
        info!("Removing sidecar directory at {:?}", root);
        fs::remove_dir_all(&root)?;
    }
    Ok(())
}

/// Capabilities exposed once a sidecar is loaded / connected.
#[derive(Debug, Clone)]
pub struct SidecarLoadedInfo {
    pub kind: SidecarKind,
    pub model_id: String,
    pub backend_label: String,
    pub languages: Vec<String>,
}

#[derive(Default)]
struct SidecarState {
    active: Option<ActiveSidecar>,
}

struct ManagedChild {
    child: Child,
    /// Kept open for the lifetime of the child. Closing it triggers the Python
    /// stdin EOF watchdog for clean termination even if the parent crashes.
    stdin: Option<ChildStdin>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    _stdout_thread: Option<JoinHandle<()>>,
    _stderr_thread: Option<JoinHandle<()>>,
}

impl ManagedChild {
    fn terminate_gracefully(&mut self) {
        drop(self.stdin.take());
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(_) => break,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn stderr_snapshot(&self) -> String {
        self.stderr_tail
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.terminate_gracefully();
    }
}

struct ActiveSidecar {
    info: SidecarLoadedInfo,
    base_url: String,
    api_key: Option<String>,
    client: reqwest::Client,
    child: Option<ManagedChild>,
}

/// Supervisor owning at most one running sidecar process (or external endpoint
/// connection) at a time.
#[derive(Clone, Default)]
pub struct SidecarSupervisor {
    inner: Arc<SidecarSupervisorInner>,
}

#[derive(Default)]
struct SidecarSupervisorInner {
    state: Mutex<SidecarState>,
    cancel_gen: AtomicU64,
}

impl SidecarSupervisor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn loaded(&self) -> Option<SidecarLoadedInfo> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .as_ref()
            .map(|a| a.info.clone())
    }

    pub fn cancel_mark(&self) -> u64 {
        self.inner.cancel_gen.load(Ordering::Acquire)
    }

    pub fn cancel(&self) {
        self.inner.cancel_gen.fetch_add(1, Ordering::AcqRel);
    }

    pub fn unload(&self) {
        let taken = {
            let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            state.active.take()
        };
        if let Some(mut active) = taken {
            if let Some(mut child) = active.child.take() {
                child.terminate_gracefully();
            }
        }
    }

    /// Close child stdin immediately so the Python watchdog exits without
    /// blocking the caller's thread; kills after the grace period in background.
    pub fn request_unload(&self) {
        let taken = {
            let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            state.active.take()
        };
        if let Some(mut active) = taken {
            if let Some(mut child) = active.child.take() {
                drop(child.stdin.take());
                thread::spawn(move || {
                    child.terminate_gracefully();
                });
            }
        }
    }

    pub fn load(
        &self,
        kind: SidecarKind,
        app: &AppHandle,
        app_data_dir: &Path,
        settings: &SidecarSettings,
    ) -> Result<SidecarLoadedInfo> {
        self.unload();

        let endpoint_cfg = kind.endpoint_config(settings);
        let endpoint = endpoint_cfg.endpoint_url.trim();
        if !endpoint.is_empty() {
            return self.connect_external(kind, endpoint, endpoint_cfg.api_key.trim());
        }

        self.spawn_managed(kind, app, app_data_dir, settings)
    }

    fn connect_external(
        &self,
        kind: SidecarKind,
        endpoint: &str,
        api_key: &str,
    ) -> Result<SidecarLoadedInfo> {
        let base_url = normalize_endpoint_url(endpoint)?;
        let client = build_http_client(&base_url, TRANSCRIBE_TIMEOUT)?;
        let key_opt = (!api_key.is_empty()).then(|| api_key.to_string());

        block_on_async(probe_health(&client, &base_url, key_opt.as_deref()))?;

        let info = SidecarLoadedInfo {
            kind,
            model_id: kind.model_id().to_string(),
            backend_label: format!("sidecar-http ({})", base_url),
            languages: kind.supported_languages(),
        };

        let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        state.active = Some(ActiveSidecar {
            info: info.clone(),
            base_url,
            api_key: key_opt,
            client,
            child: None,
        });
        Ok(info)
    }

    fn spawn_managed(
        &self,
        kind: SidecarKind,
        app: &AppHandle,
        app_data_dir: &Path,
        settings: &SidecarSettings,
    ) -> Result<SidecarLoadedInfo> {
        let root = sidecar_root(app_data_dir, kind);
        let py = venv_python(&root);
        if !py.is_file() || !ready_marker_path(&root).is_file() {
            return Err(anyhow!(
                "{} is not installed yet. Download/set it up from Settings → Models first.",
                kind.display_name()
            ));
        }

        let script = resolve_sidecar_script(app, kind.script_name())?;
        let cache = model_cache_dir(&root);
        let port = pick_free_port()?;
        let base_url = format!("http://127.0.0.1:{port}");
        let session_key = generate_session_key();
        let client = build_http_client(&base_url, TRANSCRIBE_TIMEOUT)?;

        let mut cmd = StdCommand::new(&py);
        cmd.arg(&script).arg("serve");
        match kind {
            SidecarKind::PaxaPoopeyAsr => {
                cmd.arg("--host")
                    .arg("127.0.0.1")
                    .arg("--port")
                    .arg(port.to_string())
                    .arg("--weights")
                    .arg(weights_cli_arg(settings.paxa_poopeyasr_weights))
                    .arg("--cache-dir")
                    .arg(&cache);
            }
            SidecarKind::VisaiOpenSpeech => {
                let (mode, decode) = match settings.visai_mode {
                    VisaiMode::DecoderGreedy => ("decoder", Some("greedy")),
                    VisaiMode::DecoderBeam => ("decoder", Some("beam")),
                    VisaiMode::Ctc => ("ctc", None),
                };
                cmd.arg("--model-repo")
                    .arg(VISAI_HF_REPO)
                    .arg("--model-cache")
                    .arg(&cache)
                    .arg("--host")
                    .arg("127.0.0.1")
                    .arg("--port")
                    .arg(port.to_string())
                    .arg("--device")
                    .arg("cpu")
                    .arg("--precision")
                    .arg("fp32")
                    .arg("--mode")
                    .arg(mode);
                if let Some(dec) = decode {
                    cmd.arg("--decode").arg(dec);
                }
            }
        }

        cmd.env("SPEECH_API_KEY", &session_key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if !settings.hf_token.trim().is_empty() {
            cmd.env("HF_TOKEN", settings.hf_token.trim());
        }

        info!(
            "Spawning managed sidecar {} on {}",
            kind.display_name(),
            base_url
        );
        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed to launch {} sidecar", kind.display_name()))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let slug = kind.slug();
        let stdout_thread = stdout.map(|out| {
            thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(std::result::Result::ok) {
                    debug!("[sidecar:{slug}] {line}");
                }
            })
        });

        let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL_LINES)));
        let stderr_tail_clone = Arc::clone(&stderr_tail);
        let stderr_thread = stderr.map(|err| {
            thread::spawn(move || {
                let reader = BufReader::new(err);
                for line in reader.lines().map_while(std::result::Result::ok) {
                    warn!("[sidecar:{slug} stderr] {line}");
                    let mut guard = stderr_tail_clone.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.len() >= STDERR_TAIL_LINES {
                        guard.pop_front();
                    }
                    guard.push_back(line);
                }
            })
        });

        let mut managed = ManagedChild {
            child,
            stdin,
            stderr_tail,
            _stdout_thread: stdout_thread,
            _stderr_thread: stderr_thread,
        };

        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            if let Some(status) = managed.child.try_wait()? {
                thread::sleep(Duration::from_millis(50));
                let tail = managed.stderr_snapshot();
                return Err(anyhow!(
                    "{} exited during startup ({status}){}",
                    kind.display_name(),
                    if tail.is_empty() {
                        String::new()
                    } else {
                        format!(":\n{tail}")
                    }
                ));
            }
            if block_on_async(probe_health(&client, &base_url, Some(&session_key))).is_ok() {
                break;
            }
            if Instant::now() >= deadline {
                let tail = managed.stderr_snapshot();
                managed.terminate_gracefully();
                return Err(anyhow!(
                    "{} did not become ready within {}s{}",
                    kind.display_name(),
                    STARTUP_TIMEOUT.as_secs(),
                    if tail.is_empty() {
                        String::new()
                    } else {
                        format!(":\n{tail}")
                    }
                ));
            }
            thread::sleep(Duration::from_millis(200));
        }

        let info = SidecarLoadedInfo {
            kind,
            model_id: kind.model_id().to_string(),
            backend_label: format!("sidecar-managed ({})", kind.slug()),
            languages: kind.supported_languages(),
        };

        let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        state.active = Some(ActiveSidecar {
            info: info.clone(),
            base_url,
            api_key: Some(session_key),
            client,
            child: Some(managed),
        });
        Ok(info)
    }

    pub fn transcribe(
        &self,
        mark: u64,
        pcm_f32: &[f32],
        language_hint: Option<&str>,
        custom_words: &[String],
        settings: &SidecarSettings,
    ) -> std::result::Result<String, EngineError> {
        if self.inner.cancel_gen.load(Ordering::Acquire) != mark {
            return Err(EngineError::Cancelled);
        }

        let (kind, base_url, api_key, client) = {
            let state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(active) = state.active.as_ref() else {
                return Err(EngineError::Failed(
                    "Sidecar model is not loaded for transcription.".to_string(),
                ));
            };
            (
                active.info.kind,
                active.base_url.clone(),
                active.api_key.clone(),
                active.client.clone(),
            )
        };

        let wav_bytes = encode_wav_bytes(pcm_f32)
            .map_err(|e| EngineError::Failed(format!("Failed to encode WAV audio: {e}")))?;

        let result = block_on_async(self.post_transcribe(
            mark,
            kind,
            &client,
            &base_url,
            api_key.as_deref(),
            wav_bytes,
            language_hint,
            custom_words,
            settings,
        ));

        if let Err(EngineError::Failed(ref err)) = result {
            let dead_tail = {
                let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                let exited = state
                    .active
                    .as_mut()
                    .and_then(|a| a.child.as_mut())
                    .and_then(|c| {
                        c.child
                            .try_wait()
                            .ok()
                            .flatten()
                            .map(|s| (s, c.stderr_snapshot()))
                    });
                if exited.is_some() {
                    state.active = None;
                }
                exited
            };
            if let Some((status, tail)) = dead_tail {
                return Err(EngineError::Failed(format!(
                    "{err} (sidecar exited with {status}{})",
                    if tail.is_empty() {
                        String::new()
                    } else {
                        format!(": {tail}")
                    }
                )));
            }
        }

        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn post_transcribe(
        &self,
        mark: u64,
        kind: SidecarKind,
        client: &reqwest::Client,
        base_url: &str,
        api_key: Option<&str>,
        wav_bytes: Vec<u8>,
        language_hint: Option<&str>,
        custom_words: &[String],
        settings: &SidecarSettings,
    ) -> std::result::Result<String, EngineError> {
        let query = build_transcribe_query(kind, language_hint, custom_words, settings, true);
        let has_word_boost = query.iter().any(|(k, _)| k == "word_boost");

        let response = self
            .send_transcribe_request(mark, client, base_url, api_key, &query, wav_bytes.clone())
            .await?;

        if response.status == StatusCode::BAD_REQUEST
            && has_word_boost
            && response.body.to_lowercase().contains("word_boost")
        {
            warn!(
                "Sidecar rejected `word_boost` parameter ({}); retrying without word boost",
                response.body
            );
            let fallback_query =
                build_transcribe_query(kind, language_hint, custom_words, settings, false);
            let retry = self
                .send_transcribe_request(
                    mark,
                    client,
                    base_url,
                    api_key,
                    &fallback_query,
                    wav_bytes,
                )
                .await?;
            return parse_transcribe_response(retry);
        }

        parse_transcribe_response(response)
    }

    async fn send_transcribe_request(
        &self,
        mark: u64,
        client: &reqwest::Client,
        base_url: &str,
        api_key: Option<&str>,
        query: &[(String, String)],
        wav_bytes: Vec<u8>,
    ) -> std::result::Result<HttpResponseData, EngineError> {
        let mut url = reqwest::Url::parse(&format!("{base_url}/v1/transcribe"))
            .map_err(|e| EngineError::Failed(format!("Invalid sidecar URL: {e}")))?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
        }

        let mut req = client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(wav_bytes);
        if let Some(key) = api_key {
            req = req.bearer_auth(key);
        }

        let cancel_fut = async {
            loop {
                if self.inner.cancel_gen.load(Ordering::Acquire) != mark {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };

        let request_fut = async {
            let resp = req
                .send()
                .await
                .map_err(|e| EngineError::Failed(format!("Sidecar HTTP request failed: {e}")))?;
            let status = resp.status();
            let body = resp.text().await.map_err(|e| {
                EngineError::Failed(format!("Failed reading sidecar response: {e}"))
            })?;
            Ok(HttpResponseData { status, body })
        };

        tokio::select! {
            res = request_fut => res,
            _ = cancel_fut => Err(EngineError::Cancelled),
        }
    }
}

struct HttpResponseData {
    status: StatusCode,
    body: String,
}

#[derive(Deserialize)]
struct TranscribeResponseJson {
    #[serde(default)]
    text: String,
    #[serde(default)]
    error: Option<String>,
}

fn parse_transcribe_response(resp: HttpResponseData) -> std::result::Result<String, EngineError> {
    if resp.status.is_success() {
        let parsed: TranscribeResponseJson = serde_json::from_str(&resp.body).map_err(|e| {
            EngineError::Failed(format!("Invalid JSON from sidecar ({e}): {}", resp.body))
        })?;
        return Ok(parsed.text.trim().to_string());
    }

    let detail = serde_json::from_str::<TranscribeResponseJson>(&resp.body)
        .ok()
        .and_then(|j| j.error)
        .unwrap_or(resp.body);
    Err(EngineError::Failed(format!(
        "Sidecar returned HTTP {}: {}",
        resp.status.as_u16(),
        detail.trim()
    )))
}

/// Build the strict query parameter list for `/v1/transcribe`.
///
/// VISAI's `speech-inference-server` rejects any parameter that does not apply to
/// the active mode (`decode`, `itn`, `pnc` are forbidden when `mode=ctc`), and
/// rejects unknown language codes or blank values.
pub fn build_transcribe_query(
    kind: SidecarKind,
    language_hint: Option<&str>,
    custom_words: &[String],
    settings: &SidecarSettings,
    include_word_boost: bool,
) -> Vec<(String, String)> {
    let mut params = Vec::new();

    if kind == SidecarKind::VisaiOpenSpeech {
        match settings.visai_mode {
            VisaiMode::Ctc => {
                params.push(("mode".to_string(), "ctc".to_string()));
            }
            VisaiMode::DecoderGreedy | VisaiMode::DecoderBeam => {
                params.push(("mode".to_string(), "decoder".to_string()));
                params.push((
                    "decode".to_string(),
                    if settings.visai_mode == VisaiMode::DecoderBeam {
                        "beam".to_string()
                    } else {
                        "greedy".to_string()
                    },
                ));
                let lang = map_visai_language(language_hint);
                params.push(("lang".to_string(), lang.to_string()));
                params.push((
                    "itn".to_string(),
                    if settings.visai_itn { "true" } else { "false" }.to_string(),
                ));
                params.push((
                    "pnc".to_string(),
                    if settings.visai_pnc { "true" } else { "false" }.to_string(),
                ));
            }
        }
    }

    if include_word_boost && !custom_words.is_empty() {
        let mut approx_query_len = params
            .iter()
            .map(|(k, v)| k.len() + v.len() + 2)
            .sum::<usize>();
        for word in custom_words {
            let trimmed = word.trim();
            if trimmed.is_empty() {
                continue;
            }
            let encoded_len = 12 + percent_encoded_len(trimmed);
            if approx_query_len + encoded_len > MAX_WORD_BOOST_QUERY_BYTES {
                break;
            }
            approx_query_len += encoded_len;
            params.push(("word_boost".to_string(), trimmed.to_string()));
        }
    }

    params
}

fn percent_encoded_len(s: &str) -> usize {
    s.as_bytes()
        .iter()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                1
            } else {
                3
            }
        })
        .sum()
}

fn map_visai_language(hint: Option<&str>) -> &'static str {
    let Some(raw) = hint.map(str::trim).filter(|s| !s.is_empty()) else {
        return "auto";
    };
    if raw.eq_ignore_ascii_case("auto") {
        return "auto";
    }
    let base = raw.split(&['-', '_'][..]).next().unwrap_or(raw);
    if base.eq_ignore_ascii_case("th") {
        "th"
    } else if base.eq_ignore_ascii_case("en") {
        "en"
    } else if base.eq_ignore_ascii_case("zh") {
        "zh"
    } else {
        "auto"
    }
}

pub fn normalize_endpoint_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(anyhow!("Endpoint URL cannot be empty"));
    }
    let url = reqwest::Url::parse(trimmed)
        .with_context(|| format!("Invalid sidecar endpoint URL '{trimmed}'"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(anyhow!(
            "Sidecar endpoint URL must use http:// or https:// (got '{}')",
            url.scheme()
        ));
    }
    Ok(trimmed.to_string())
}

fn is_loopback(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn build_http_client(base_url: &str, timeout: Duration) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .pool_idle_timeout(Duration::from_secs(30));
    if is_loopback(base_url) {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .context("Failed to build HTTP client for sidecar")
}

async fn probe_health(
    client: &reqwest::Client,
    base_url: &str,
    api_key: Option<&str>,
) -> Result<()> {
    let url = format!("{base_url}/health");
    let mut req = client.get(&url).timeout(HEALTH_PROBE_TIMEOUT);
    if let Some(key) = api_key {
        req = req.bearer_auth(key);
    }
    let resp = req
        .send()
        .await
        .with_context(|| format!("Sidecar health check failed at {url}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "Sidecar health check at {url} returned HTTP {status}: {}",
            body.trim()
        ));
    }
    Ok(())
}

fn pick_free_port() -> Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .context("Failed to bind ephemeral loopback port for sidecar")?;
    Ok(listener.local_addr()?.port())
}

fn generate_session_key() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = Sha256::new();
    #[cfg(unix)]
    if let Ok(mut file) = fs::File::open("/dev/urandom") {
        use std::io::Read;
        let mut buf = [0u8; 32];
        if file.read_exact(&mut buf).is_ok() {
            hasher.update(buf);
        }
    }
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    format!("{:x}", hasher.finalize())
}

fn block_on_async<F>(fut: F) -> F::Output
where
    F: Future + Send,
    F::Output: Send,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
            tokio::task::block_in_place(|| handle.block_on(fut))
        } else {
            thread::scope(|s| {
                s.spawn(|| tauri::async_runtime::block_on(fut))
                    .join()
                    .unwrap()
            })
        }
    } else {
        tauri::async_runtime::block_on(fut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn visai_ctc_omits_decode_itn_pnc_and_lang() {
        let settings = SidecarSettings {
            visai_mode: VisaiMode::Ctc,
            visai_itn: true,
            visai_pnc: true,
            ..Default::default()
        };
        let query = build_transcribe_query(
            SidecarKind::VisaiOpenSpeech,
            Some("th"),
            &["Handy".to_string()],
            &settings,
            true,
        );
        assert_eq!(
            query,
            vec![
                ("mode".to_string(), "ctc".to_string()),
                ("word_boost".to_string(), "Handy".to_string()),
            ]
        );
    }

    #[test]
    fn visai_decoder_maps_supported_languages_and_flags() {
        let settings = SidecarSettings {
            visai_mode: VisaiMode::DecoderBeam,
            visai_itn: true,
            visai_pnc: false,
            ..Default::default()
        };
        let query_th = build_transcribe_query(
            SidecarKind::VisaiOpenSpeech,
            Some("th-TH"),
            &[],
            &settings,
            true,
        );
        assert_eq!(
            query_th,
            vec![
                ("mode".to_string(), "decoder".to_string()),
                ("decode".to_string(), "beam".to_string()),
                ("lang".to_string(), "th".to_string()),
                ("itn".to_string(), "true".to_string()),
                ("pnc".to_string(), "false".to_string()),
            ]
        );

        let query_unsupported = build_transcribe_query(
            SidecarKind::VisaiOpenSpeech,
            Some("fr"),
            &[],
            &settings,
            true,
        );
        assert!(query_unsupported.contains(&("lang".to_string(), "auto".to_string())));
    }

    #[test]
    fn word_boost_respects_query_byte_cap() {
        let settings = SidecarSettings::default();
        let words: Vec<String> = (0..100)
            .map(|i| format!("คำศัพท์ภาษาไทยยาวมากหมายเลข{i}"))
            .collect();
        let query =
            build_transcribe_query(SidecarKind::PaxaPoopeyAsr, None, &words, &settings, true);
        assert!(!query.is_empty());
        assert!(query.len() < words.len());
    }

    #[test]
    fn loopback_detection_covers_ipv4_ipv6_and_localhost() {
        assert!(is_loopback("http://127.0.0.1:8000"));
        assert!(is_loopback("http://localhost:8000"));
        assert!(is_loopback("http://[::1]:8000"));
        assert!(!is_loopback("https://asr.example.com"));
    }

    fn spawn_mock_server(
        responses: Vec<(u16, String)>,
    ) -> (String, Arc<Mutex<Vec<String>>>, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let req_log = Arc::clone(&requests);

        let handle = thread::spawn(move || {
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let mut raw = Vec::new();
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let header_str = String::from_utf8_lossy(&raw[..pos]).to_string();
                        let content_len = header_str
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        let body_start = pos + 4;
                        while raw.len() < body_start + content_len {
                            let m = stream.read(&mut buf).unwrap_or(0);
                            if m == 0 {
                                break;
                            }
                            raw.extend_from_slice(&buf[..m]);
                        }
                        req_log.lock().unwrap().push(header_str);
                        break;
                    }
                }
                let reason = match status {
                    200 => "OK",
                    400 => "Bad Request",
                    _ => "Error",
                };
                let reply = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(reply.as_bytes());
                let _ = stream.flush();
            }
        });

        (format!("http://{}", addr), requests, handle)
    }

    #[test]
    fn external_sidecar_retries_without_word_boost_on_400() {
        let (base_url, req_log, handle) = spawn_mock_server(vec![
            (200, r#"{"status":"ok"}"#.to_string()),
            (
                400,
                r#"{"error":"word_boost is disabled on this server"}"#.to_string(),
            ),
            (200, r#"{"text":"สวัสดีครับ"}"#.to_string()),
        ]);

        let supervisor = SidecarSupervisor::new();
        let client = build_http_client(&base_url, Duration::from_secs(10)).unwrap();
        block_on_async(probe_health(&client, &base_url, Some("secret"))).unwrap();

        {
            let mut st = supervisor.inner.state.lock().unwrap();
            st.active = Some(ActiveSidecar {
                info: SidecarLoadedInfo {
                    kind: SidecarKind::VisaiOpenSpeech,
                    model_id: VISAI_OPENSPEECH_MODEL_ID.to_string(),
                    backend_label: "mock".to_string(),
                    languages: vec!["th".into(), "en".into(), "zh".into()],
                },
                base_url: base_url.clone(),
                api_key: Some("secret".to_string()),
                client,
                child: None,
            });
        }

        let settings = SidecarSettings::default();
        let mark = supervisor.cancel_mark();
        let out = supervisor
            .transcribe(
                mark,
                &[0.0_f32; 1600],
                Some("th"),
                &["Paxa".to_string()],
                &settings,
            )
            .expect("retry without word_boost should succeed");

        assert_eq!(out, "สวัสดีครับ");
        handle.join().unwrap();

        let logs = req_log.lock().unwrap();
        assert_eq!(logs.len(), 3);
        assert!(logs[0].starts_with("GET /health "));
        assert!(logs[0].contains("Bearer secret"));
        assert!(logs[1].contains("word_boost=Paxa"));
        assert!(!logs[2].contains("word_boost"));
    }

    #[test]
    fn transcribe_returns_cancelled_when_mark_advances() {
        let supervisor = SidecarSupervisor::new();
        let mark = supervisor.cancel_mark();
        supervisor.cancel();

        let res = supervisor.transcribe(
            mark,
            &[0.0_f32; 1600],
            None,
            &[],
            &SidecarSettings::default(),
        );
        assert!(matches!(res, Err(EngineError::Cancelled)));
    }

    #[test]
    fn parse_handy_progress_parses_valid_and_rejects_invalid_lines() {
        assert_eq!(
            parse_handy_progress("HANDY_PROGRESS 0 56905189"),
            Some((0, 56905189))
        );
        assert_eq!(
            parse_handy_progress("  HANDY_PROGRESS 12345 56905189 \n"),
            Some((12345, 56905189))
        );
        assert_eq!(parse_handy_progress("HANDY_PROGRESS abc 123"), None);
        assert_eq!(parse_handy_progress("HANDY_PROGRESS 1 2 3"), None);
        assert_eq!(parse_handy_progress("/path/to/model"), None);
    }

    #[test]
    fn download_progress_tracker_scales_within_15_to_99_percent() {
        let mut tracker = DownloadProgressTracker {
            effective_total: 1000,
            last_emitted_done: 150,
            last_sample: None,
            smoothed_bps: None,
        };
        let (done0, tot0, _) = tracker.update(0, 2000);
        assert_eq!(tot0, 2000);
        assert_eq!(done0, 300); // 15% of 2000

        let (done_half, tot_half, _) = tracker.update(1000, 2000);
        assert_eq!(tot_half, 2000);
        assert_eq!(done_half, 1140); // 300 + (1000 * (1980 - 300) / 2000)

        let (done_full, tot_full, _) = tracker.update(2000, 2000);
        assert_eq!(tot_full, 2000);
        assert_eq!(done_full, 1980); // 99% cap until ready marker written
    }
}
