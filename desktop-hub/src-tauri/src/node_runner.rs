//! Built-in testnet node: download the official `boing-node` release, run it as a child process
//! (optionally as a validator), and report its state to the Validators dashboard.
//!
//! Layout under the app data dir:
//! - `node/bin/<release>/boing-node[.exe]`  verified release binary
//! - `node/data/`                           chain data (`--data-dir`)
//! - `node/node.log`                        stdout + stderr of the running node
//! - `node/settings.json`                   autostart + validator mode
//!
//! The validator node key lives in the OS credential store, never on disk or in webview storage.
//! The node ignores a normal stop signal, so stopping kills the process outright.

use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::SigningKey;
use keyring::{Entry, Error as KeyringError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};
use zeroize::Zeroize;

/// Keep in sync with `src/views/testnet/validatorGuide.ts` (NODE_RELEASE, BOOTNODES).
pub const NODE_RELEASE: &str = "testnet-v0.1.36";
/// SHA-256 of each `NODE_RELEASE` asset, compiled in so the Hub's own signed update vouches for the
/// node it installs. The release's `SHA256SUMS` sits next to the zips, so whoever could replace a
/// zip could replace its checksum too. Update together with `NODE_RELEASE` (from the release's
/// `SHA256SUMS`, checked against the asset digests GitHub shows).
const NODE_RELEASE_SHA256: &[(&str, &str)] = &[
    (
        "release-linux-x86_64.zip",
        "4772205baff7fe2e5e86ae09cddce63637392c6c454e6b65b9da5979071c393b",
    ),
    (
        "release-macos-aarch64.zip",
        "b2883945e8fd84797ad5c0d449bd3bb6b02a5df5a752d21cd761312c3039b41e",
    ),
    (
        "release-windows-x86_64.zip",
        "dbbdff35c70346b3dbd2f0d25b69f56a2173ec6822ac9f47241e5b04f72afec6",
    ),
];
const BOOTNODES: &str =
    "/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA";
const CHAIN_ID: &str = "6913";
/// Same open-mode settings as the public nodes and the validator guide.
const NODE_ENV: &[(&str, &str)] = &[
    ("BOING_CHAIN_ID", CHAIN_ID),
    ("BOING_VALIDATOR_SET", "open"),
    ("BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT", "400"),
    ("BOING_NAME_REGISTRY_ACTIVATION_HEIGHT", "640"),
];
pub const DEFAULT_P2P_PORT: u16 = 4001;
pub const DEFAULT_RPC_PORT: u16 = 8545;
const LOG_ROTATE_BYTES: u64 = 20 * 1024 * 1024;

const KEYRING_SERVICE: &str = "network.boing.hub";
const KEYRING_NODE_KEY: &str = "testnet-validator-node-key";

/// Release asset for this platform, plus the binary name inside the zip.
fn platform_asset() -> Option<(&'static str, &'static str)> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(("release-linux-x86_64.zip", "boing-node-linux-x86_64"))
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(("release-macos-aarch64.zip", "boing-node-macos-aarch64"))
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some((
            "release-windows-x86_64.zip",
            "boing-node-windows-x86_64.exe",
        ))
    } else {
        None
    }
}

fn release_url(file: &str) -> String {
    format!(
        "https://github.com/Boing-Network/boing.network/releases/download/{NODE_RELEASE}/{file}"
    )
}

#[derive(Default)]
pub struct NodeState {
    pub(crate) inner: Mutex<Inner>,
}

impl NodeState {
    /// The node release is downloading or a snapshot is unpacking; a Hub restart would cut it short.
    pub(crate) fn busy(&self) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        inner.installing || inner.restoring
    }
}

#[derive(Default)]
pub(crate) struct Inner {
    pub(crate) child: Option<Child>,
    started_at: Option<u64>,
    validator: bool,
    rpc_port: u16,
    p2p_port: u16,
    last_exit: Option<String>,
    installing: bool,
    /// Set while a chain snapshot is being downloaded or unpacked; the node can't start meanwhile.
    pub(crate) restoring: bool,
    /// Keeps the computer from sleeping while the node runs (dropped when it stops).
    awake: Option<AwakeGuard>,
}

fn default_rpc_port() -> u16 {
    DEFAULT_RPC_PORT
}

fn default_p2p_port() -> u16 {
    DEFAULT_P2P_PORT
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Settings {
    /// Start the node when the Hub opens (set by Start, cleared by Stop).
    #[serde(default)]
    autostart: bool,
    #[serde(default)]
    validator: bool,
    #[serde(default = "default_rpc_port")]
    rpc_port: u16,
    /// P2P listen port. Change it when another node on this computer already uses 4001.
    #[serde(default = "default_p2p_port")]
    p2p_port: u16,
    /// Stop the computer from going to sleep while the node runs (a sleeping PC misses its turns).
    #[serde(default = "default_true")]
    keep_awake: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            autostart: false,
            validator: false,
            rpc_port: DEFAULT_RPC_PORT,
            p2p_port: DEFAULT_P2P_PORT,
            keep_awake: true,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInfo {
    release: &'static str,
    supported: bool,
    installed: bool,
    installing: bool,
    running: bool,
    pid: Option<u32>,
    started_at: Option<u64>,
    validator: bool,
    rpc_port: u16,
    p2p_port: u16,
    autostart: bool,
    data_dir: String,
    log_path: String,
    last_exit: Option<String>,
    /// Public node id (ed25519 public key hex) of the stored validator key, if one exists.
    node_id: Option<String>,
    /// libp2p peer id (`12D3KooW…`) from `<data dir>/p2p_identity.key`; the node creates the file on
    /// its first start with P2P, so this is None until then.
    peer_id: Option<String>,
    /// The data dir already holds chain data (a previous sync or a snapshot).
    has_chain_data: bool,
    /// A snapshot download or unpack is in progress.
    restoring: bool,
    keep_awake: bool,
    /// Keep-awake is active right now.
    keeping_awake: bool,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn node_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("node");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn binary_path(root: &Path) -> PathBuf {
    let name = if cfg!(windows) {
        "boing-node.exe"
    } else {
        "boing-node"
    };
    root.join("bin").join(NODE_RELEASE).join(name)
}

fn load_settings(root: &Path) -> Settings {
    fs::read(root.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_settings(root: &Path, s: &Settings) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    fs::write(root.join("settings.json"), json).map_err(|e| e.to_string())
}

// ---- validator key (OS credential store) ----

fn key_entry() -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, KEYRING_NODE_KEY).map_err(|e| e.to_string())
}

fn read_key_hex() -> Result<Option<String>, String> {
    match key_entry()?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(KeyringError::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn parse_key(hex_str: &str) -> Result<[u8; 32], String> {
    let s = hex_str
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    let mut bytes = hex::decode(s).map_err(|_| "node key must be 64 hex characters".to_string())?;
    if bytes.len() != 32 {
        bytes.zeroize();
        return Err("node key must be 32 bytes".into());
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    bytes.zeroize();
    Ok(out)
}

fn node_id_of(key_hex: &str) -> Option<String> {
    let mut secret = parse_key(key_hex).ok()?;
    let id = format!(
        "0x{}",
        hex::encode(SigningKey::from_bytes(&secret).verifying_key().to_bytes())
    );
    secret.zeroize();
    Some(id)
}

/// File the node keeps its libp2p identity in, inside `--data-dir`
/// (`boing_p2p::identity::IDENTITY_FILE`).
const P2P_IDENTITY_FILE: &str = "p2p_identity.key";

/// libp2p peer id (`12D3KooW…`) of the node's P2P identity, or None before the node has created it.
///
/// The file is libp2p's protobuf `PrivateKey { Type = Ed25519, Data = secret(32) || public(32) }`.
/// The peer id is the identity multihash of the protobuf `PublicKey`, in base58. Only the public half
/// is used; the secret is never read past the length check.
pub(crate) fn peer_id_of(data_dir: &Path) -> Option<String> {
    let mut bytes = fs::read(data_dir.join(P2P_IDENTITY_FILE)).ok()?;
    let id = peer_id_from_keypair_protobuf(&bytes);
    bytes.zeroize();
    id
}

fn peer_id_from_keypair_protobuf(bytes: &[u8]) -> Option<String> {
    // 0x08 0x01: field 1 (KeyType) = 1 (Ed25519). 0x12 0x40: field 2 (Data), 64 bytes.
    if bytes.len() != 68 || bytes[..4] != [0x08, 0x01, 0x12, 0x40] {
        return None;
    }
    let public = &bytes[36..68];
    // Identity multihash (0x00, len 0x24) of the protobuf PublicKey (0x08 0x01 0x12 0x20 || key).
    let mut mh = Vec::with_capacity(38);
    mh.extend_from_slice(&[0x00, 0x24, 0x08, 0x01, 0x12, 0x20]);
    mh.extend_from_slice(public);
    Some(bs58::encode(mh).into_string())
}

/// Stored key, or a fresh one saved to the credential store.
fn ensure_key() -> Result<String, String> {
    if let Some(k) = read_key_hex()? {
        return Ok(k);
    }
    let mut secret = [0u8; 32];
    getrandom::getrandom(&mut secret).map_err(|e| e.to_string())?;
    let hex_key = format!("0x{}", hex::encode(secret));
    secret.zeroize();
    key_entry()?
        .set_password(&hex_key)
        .map_err(|e| e.to_string())?;
    Ok(hex_key)
}

// ---- keep awake ----

/// Holds off system sleep (not the display) while the node runs. Dropping it releases the hold.
/// Best effort: if the platform tool is missing, the node still runs.
pub(crate) struct AwakeGuard {
    #[cfg(windows)]
    _stop: std::sync::mpsc::Sender<()>,
    #[cfg(not(windows))]
    child: Child,
}

#[cfg(not(windows))]
impl Drop for AwakeGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
fn hold_awake(_node_pid: u32) -> Option<AwakeGuard> {
    use windows_sys::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
    };
    // The request belongs to the calling thread, so a dedicated thread holds it until the sender drops.
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("boing-node-keep-awake".into())
        .spawn(move || {
            // SAFETY: plain Win32 call with flag constants; no pointers involved.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = rx.recv();
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        })
        .ok()?;
    Some(AwakeGuard { _stop: tx })
}

#[cfg(target_os = "macos")]
fn hold_awake(node_pid: u32) -> Option<AwakeGuard> {
    // `caffeinate -i -w PID` prevents idle sleep until the node exits.
    Command::new("caffeinate")
        .args(["-i", "-w", &node_pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
        .map(|child| AwakeGuard { child })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn hold_awake(node_pid: u32) -> Option<AwakeGuard> {
    // systemd-inhibit holds a sleep lock for as long as its command (waiting on the node) runs.
    Command::new("systemd-inhibit")
        .args([
            "--what=sleep:idle",
            "--who=Boing Network Hub",
            "--why=Your Boing node is running",
            "--mode=block",
            "tail",
            &format!("--pid={node_pid}"),
            "-f",
            "/dev/null",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
        .map(|child| AwakeGuard { child })
}

// ---- process ----

fn refresh(inner: &mut Inner) {
    if let Some(child) = inner.child.as_mut() {
        match child.try_wait() {
            Ok(Some(status)) => {
                inner.last_exit = Some(format!(
                    "The node stopped on its own ({status}). Its last log lines are below."
                ));
                inner.child = None;
                inner.started_at = None;
                inner.awake = None;
            }
            Ok(None) => {}
            Err(e) => {
                inner.last_exit = Some(e.to_string());
                inner.child = None;
                inner.started_at = None;
                inner.awake = None;
            }
        }
    }
}

fn kill(inner: &mut Inner) {
    if let Some(mut child) = inner.child.take() {
        // The node ignores SIGTERM / Ctrl-C, so kill outright and reap.
        let _ = child.kill();
        let _ = child.wait();
    }
    inner.started_at = None;
    inner.awake = None;
}

fn open_log(root: &Path) -> Result<File, String> {
    let path = root.join("node.log");
    if fs::metadata(&path)
        .map(|m| m.len() > LOG_ROTATE_BYTES)
        .unwrap_or(false)
    {
        let _ = fs::rename(&path, root.join("node.log.1"));
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| e.to_string())
}

/// Fail early with a clear message when another program (often another node) holds a port.
/// Kill any `boing-node` still running from the Hub's own `bin/` folder that isn't our child: an
/// orphan left by a Hub crash or an app update. Only the Hub starts binaries from that folder, and
/// it owns the data dir they use, so a leftover one only blocks the ports and the data-dir lock.
/// Returns true when something was stopped.
pub(crate) fn stop_strays(root: &Path) -> bool {
    let bin_dir = root.join("bin");
    let found = stop_processes_under(&bin_dir);
    if found {
        // Give the OS a moment to release the ports and the data-dir lock.
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
    found
}

#[cfg(windows)]
fn stop_processes_under(dir: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let prefix = dir.to_string_lossy().replace('\'', "''");
    let script = format!(
        "@(Get-Process | Where-Object {{ $_.Path -and $_.Path.StartsWith('{prefix}', 'OrdinalIgnoreCase') }} | Stop-Process -Force -PassThru).Count"
    );
    Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u32>()
                .ok()
        })
        .is_some_and(|n| n > 0)
}

#[cfg(not(windows))]
fn stop_processes_under(dir: &Path) -> bool {
    let pattern = format!("^{}/", regex_escape(&dir.to_string_lossy()));
    Command::new("pkill")
        .args(["-KILL", "-f", &pattern])
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(not(windows))]
fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if "\\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn check_ports(rpc_port: u16, p2p_port: u16) -> Result<(), String> {
    if rpc_port == p2p_port {
        return Err("The RPC and P2P ports must differ.".into());
    }
    // The node binds RPC on all interfaces (0.0.0.0), so check the same address it will use.
    if TcpListener::bind(("0.0.0.0", rpc_port)).is_err()
        || TcpListener::bind(("127.0.0.1", rpc_port)).is_err()
    {
        return Err(format!(
            "Port {rpc_port} (RPC) is already in use, probably by another node on this computer. Stop it, or pick another RPC port under Ports."
        ));
    }
    if TcpListener::bind(("0.0.0.0", p2p_port)).is_err() {
        return Err(format!(
            "Port {p2p_port} (P2P) is already in use, probably by another node on this computer. Stop it, or pick another P2P port under Ports."
        ));
    }
    Ok(())
}

fn spawn(
    app: &AppHandle,
    inner: &mut Inner,
    validator: bool,
    settings: &Settings,
) -> Result<(), String> {
    let (rpc_port, p2p_port) = (settings.rpc_port, settings.p2p_port);
    refresh(inner);
    if inner.child.is_some() {
        return Err("The node is already running.".into());
    }
    if inner.restoring {
        return Err("Wait for the snapshot to finish unpacking.".into());
    }
    let root = node_root(app)?;
    stop_strays(&root);
    check_ports(rpc_port, p2p_port)?;
    let bin = binary_path(&root);
    if !bin.exists() {
        return Err("Install the node first.".into());
    }
    let data_dir = root.join("data");
    fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;

    let mut log = open_log(&root)?;
    let _ = writeln!(
        log,
        "\n=== Boing Hub: starting {NODE_RELEASE} ({}) at unix {} ===",
        if validator { "validator" } else { "sync only" },
        now_secs()
    );
    let log_err = log.try_clone().map_err(|e| e.to_string())?;

    let mut cmd = Command::new(&bin);
    cmd.arg("--chain-id")
        .arg(CHAIN_ID)
        .arg("--data-dir")
        .arg(&data_dir)
        .arg("--p2p-listen")
        .arg(format!("/ip4/0.0.0.0/tcp/{p2p_port}"))
        .arg("--bootnodes")
        .arg(BOOTNODES)
        .arg("--rpc-port")
        .arg(rpc_port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .current_dir(&root);
    for (k, v) in NODE_ENV {
        cmd.env(k, v);
    }
    if validator {
        // Key goes through the environment, not argv, so it never shows in process listings.
        cmd.arg("--validator")
            .env("BOING_VALIDATOR_KEY", ensure_key()?);
    } else {
        cmd.env_remove("BOING_VALIDATOR_KEY");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("Couldn't start the node: {e}"))?;
    inner.awake = if settings.keep_awake {
        hold_awake(child.id())
    } else {
        None
    };
    inner.child = Some(child);
    inner.started_at = Some(now_secs());
    inner.validator = validator;
    inner.rpc_port = rpc_port;
    inner.p2p_port = p2p_port;
    inner.last_exit = None;
    Ok(())
}

/// Start the node if the user left it running last time. Called once at Hub startup.
pub fn autostart(app: &AppHandle) {
    let Ok(root) = node_root(app) else { return };
    let s = load_settings(&root);
    if !s.autostart {
        return;
    }
    if binary_path(&root).exists() {
        start_saved(app, &s);
        return;
    }
    // The Hub was updated to a newer node release: fetch it, then carry on as before.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match install_release(&app).await {
            Ok(()) => start_saved(&app, &s),
            Err(e) => {
                let state = app.state::<NodeState>();
                let mut inner = state.inner.lock().unwrap_or_else(|p| p.into_inner());
                inner.last_exit = Some(format!("Couldn't update the node to {NODE_RELEASE}: {e}"));
            }
        }
    });
}

fn start_saved(app: &AppHandle, s: &Settings) {
    let state = app.state::<NodeState>();
    let mut inner = state.inner.lock().unwrap_or_else(|p| p.into_inner());
    if let Err(e) = spawn(app, &mut inner, s.validator, s) {
        inner.last_exit = Some(e);
    }
}

/// Kill the node when the Hub exits (Quit from the tray), so no orphan keeps the ports and data dir.
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<NodeState>() {
        let mut inner = state.inner.lock().unwrap_or_else(|p| p.into_inner());
        kill(&mut inner);
    }
}

// ---- commands ----

#[tauri::command]
pub fn node_info(app: AppHandle, state: State<'_, NodeState>) -> Result<NodeInfo, String> {
    let root = node_root(&app)?;
    let settings = load_settings(&root);
    let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
    refresh(&mut inner);
    let running = inner.child.is_some();
    let node_id = read_key_hex().ok().flatten().and_then(|k| node_id_of(&k));
    Ok(NodeInfo {
        release: NODE_RELEASE,
        supported: platform_asset().is_some(),
        installed: binary_path(&root).exists(),
        installing: inner.installing,
        running,
        pid: inner.child.as_ref().map(|c| c.id()),
        started_at: inner.started_at,
        validator: if running {
            inner.validator
        } else {
            settings.validator
        },
        rpc_port: if running {
            inner.rpc_port
        } else {
            settings.rpc_port
        },
        p2p_port: if running {
            inner.p2p_port
        } else {
            settings.p2p_port
        },
        autostart: settings.autostart,
        data_dir: root.join("data").to_string_lossy().into_owned(),
        log_path: root.join("node.log").to_string_lossy().into_owned(),
        last_exit: inner.last_exit.clone(),
        node_id,
        peer_id: peer_id_of(&root.join("data")),
        has_chain_data: has_chain_data(&root.join("data")),
        restoring: inner.restoring,
        keep_awake: settings.keep_awake,
        keeping_awake: inner.awake.is_some(),
    })
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct InstallProgress {
    stage: &'static str,
    downloaded: u64,
    total: Option<u64>,
}

fn emit_progress(app: &AppHandle, stage: &'static str, downloaded: u64, total: Option<u64>) {
    let _ = app.emit(
        "node-install-progress",
        InstallProgress {
            stage,
            downloaded,
            total,
        },
    );
}

pub(crate) fn http_client() -> Result<reqwest::Client, String> {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        // rustls 0.23.48 deprecates the ring provider because it has no post-quantum key
        // exchange. We stay on ring to share tauri-plugin-updater's TLS stack (no aws-lc C build);
        // classical TLS 1.3 is fine for GitHub release downloads.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    reqwest::Client::builder()
        .user_agent(concat!("boing-network-hub/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

/// Expected SHA-256 for `asset` of `NODE_RELEASE`, from the table compiled into this Hub.
fn pinned_sha256(asset: &str) -> Option<&'static str> {
    NODE_RELEASE_SHA256
        .iter()
        .find_map(|(name, hash)| (*name == asset).then_some(*hash))
}

async fn download_and_verify(app: &AppHandle) -> Result<Vec<u8>, String> {
    let (asset, _) = platform_asset().ok_or("No node build is published for this platform.")?;
    let client = http_client()?;
    let expected = pinned_sha256(asset)
        .ok_or("This Hub has no checksum for this platform's node build.")?
        .to_string();

    let mut resp = client
        .get(release_url(asset))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Couldn't download the node: {e}"))?;
    let total = resp.content_length();
    let mut buf: Vec<u8> = Vec::with_capacity(total.unwrap_or(0) as usize);
    let mut last_emit = 0u64;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Download interrupted: {e}"))?
    {
        buf.extend_from_slice(&chunk);
        let n = buf.len() as u64;
        if n - last_emit > 256 * 1024 {
            emit_progress(app, "downloading", n, total);
            last_emit = n;
        }
    }
    emit_progress(app, "verifying", buf.len() as u64, total);
    let actual = hex::encode(Sha256::digest(&buf));
    if actual != expected {
        return Err(format!(
            "Checksum mismatch for {asset}: expected {expected}, got {actual}. Nothing was installed."
        ));
    }
    Ok(buf)
}

/// Delete `bin/<release>` folders other than the current one. Best effort: a binary still running
/// on Windows can't be removed, and is left for next time.
fn remove_old_releases(root: &Path) {
    let Ok(entries) = fs::read_dir(root.join("bin")) else {
        return;
    };
    for e in entries.flatten() {
        if e.file_name() != NODE_RELEASE && e.path().is_dir() {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

fn extract_binary(zip_bytes: &[u8], dest: &Path) -> Result<(), String> {
    let (_, inner_name) = platform_asset().ok_or("unsupported platform")?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| e.to_string())?;
    let mut entry = archive
        .by_name(inner_name)
        .map_err(|_| format!("{inner_name} is missing from the release zip"))?;
    let mut out = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut out).map_err(|e| e.to_string())?;

    let dir = dest.parent().ok_or("bad install path")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(".boing-node.partial");
    fs::write(&tmp, &out).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn node_install(app: AppHandle) -> Result<(), String> {
    install_release(&app).await
}

/// Download, verify and unpack this Hub's node release, then drop older releases' binaries.
async fn install_release(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<NodeState>();
    {
        let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
        if inner.installing {
            return Err("Already installing.".into());
        }
        inner.installing = true;
    }
    let result = async {
        let root = node_root(app)?;
        let bytes = download_and_verify(app).await?;
        emit_progress(app, "installing", bytes.len() as u64, None);
        extract_binary(&bytes, &binary_path(&root))?;
        remove_old_releases(&root);
        emit_progress(app, "done", bytes.len() as u64, None);
        Ok::<(), String>(())
    }
    .await;
    if let Ok(mut inner) = state.inner.lock() {
        inner.installing = false;
    }
    result
}

#[tauri::command]
pub fn node_start(
    app: AppHandle,
    state: State<'_, NodeState>,
    validator: bool,
) -> Result<(), String> {
    let root = node_root(&app)?;
    let mut settings = load_settings(&root);
    let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
    spawn(&app, &mut inner, validator, &settings)?;
    settings.autostart = true;
    settings.validator = validator;
    save_settings(&root, &settings)
}

/// True when `data_dir` exists and holds anything (a previous sync or an unpacked snapshot).
pub(crate) fn has_chain_data(data_dir: &Path) -> bool {
    fs::read_dir(data_dir)
        .map(|mut d| d.next().is_some())
        .unwrap_or(false)
}

/// Turn keep-awake on or off; applies right away if the node is running.
#[tauri::command]
pub fn node_set_keep_awake(
    app: AppHandle,
    state: State<'_, NodeState>,
    keep_awake: bool,
) -> Result<(), String> {
    let root = node_root(&app)?;
    let mut settings = load_settings(&root);
    settings.keep_awake = keep_awake;
    save_settings(&root, &settings)?;
    let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
    refresh(&mut inner);
    let pid = inner.child.as_ref().map(|c| c.id());
    inner.awake = match (keep_awake, pid) {
        (true, Some(pid)) => inner.awake.take().or_else(|| hold_awake(pid)),
        _ => None,
    };
    Ok(())
}

/// Open the node's data folder in the system file manager (for antivirus exclusions and backups).
#[tauri::command]
pub fn node_open_data_dir(app: AppHandle) -> Result<(), String> {
    let dir = node_root(&app)?.join("data");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(opener)
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't open {}: {e}", dir.display()))
}

/// Change the node's ports. Refused while it runs.
#[tauri::command]
pub fn node_set_ports(
    app: AppHandle,
    state: State<'_, NodeState>,
    rpc_port: u16,
    p2p_port: u16,
) -> Result<(), String> {
    if rpc_port < 1024 || p2p_port < 1024 {
        return Err("Use ports from 1024 to 65535.".into());
    }
    if rpc_port == p2p_port {
        return Err("The RPC and P2P ports must differ.".into());
    }
    let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
    refresh(&mut inner);
    if inner.child.is_some() {
        return Err("Stop the node before changing its ports.".into());
    }
    let root = node_root(&app)?;
    let mut settings = load_settings(&root);
    settings.rpc_port = rpc_port;
    settings.p2p_port = p2p_port;
    save_settings(&root, &settings)
}

/// Stop a leftover node from an earlier Hub session that still holds the data folder.
#[tauri::command]
pub fn node_stop_stray(app: AppHandle, state: State<'_, NodeState>) -> Result<bool, String> {
    let root = node_root(&app)?;
    let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
    refresh(&mut inner);
    if inner.child.is_some() {
        return Err("Stop this node first.".into());
    }
    let stopped = stop_strays(&root);
    inner.last_exit = None;
    Ok(stopped)
}

#[tauri::command]
pub fn node_stop(app: AppHandle, state: State<'_, NodeState>) -> Result<(), String> {
    let root = node_root(&app)?;
    let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
    kill(&mut inner);
    let mut settings = load_settings(&root);
    settings.autostart = false;
    save_settings(&root, &settings)
}

/// `boing_health` from the local node, fetched here rather than in the webview: the node's CORS list
/// doesn't include the Hub's origin (`http://tauri.localhost`), so a webview fetch is blocked.
/// Returns null while the node isn't answering.
#[tauri::command]
pub async fn node_health(state: State<'_, NodeState>) -> Result<Option<serde_json::Value>, String> {
    let port = {
        let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
        refresh(&mut inner);
        if inner.child.is_none() {
            return Ok(None);
        }
        inner.rpc_port
    };
    let client = http_client()?;
    let body =
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "boing_health", "params": []});
    let resp = match client
        .post(format!("http://127.0.0.1:{port}/"))
        .json(&body)
        .timeout(std::time::Duration::from_secs(4))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Ok(None),
    };
    let v: serde_json::Value = match resp.json().await {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    Ok(v.get("result").cloned())
}

/// Last `max_bytes` of the node log (about the last few hundred lines).
#[tauri::command]
pub fn node_log_tail(app: AppHandle, max_bytes: Option<u64>) -> Result<String, String> {
    let path = node_root(&app)?.join("node.log");
    let Ok(mut f) = File::open(&path) else {
        return Ok(String::new());
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let want = max_bytes.unwrap_or(32 * 1024).min(len);
    f.seek(SeekFrom::Start(len - want))
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(want as usize);
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    // Drop a partial first line when we started mid-file.
    Ok(if want < len {
        text.split_once('\n')
            .map(|(_, rest)| rest.to_string())
            .unwrap_or(text)
    } else {
        text
    })
}

/// Create the validator node key if missing, and return its public node id.
#[tauri::command]
pub fn node_key_ensure() -> Result<String, String> {
    let k = ensure_key()?;
    node_id_of(&k).ok_or_else(|| "stored node key is invalid".into())
}

/// Reveal the node key (for registration signing and for backup). Only call on an explicit user action.
#[tauri::command]
pub fn node_key_reveal() -> Result<String, String> {
    ensure_key()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_check_reports_a_busy_port() {
        let held = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = held.local_addr().unwrap().port();
        let free = TcpListener::bind(("0.0.0.0", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let err = check_ports(busy, free).unwrap_err();
        assert!(err.contains(&busy.to_string()) && err.contains("RPC"));
        assert!(check_ports(free, free).is_err());
    }

    #[test]
    fn old_settings_files_get_default_ports() {
        let s: Settings =
            serde_json::from_str(r#"{"autostart":true,"validator":true,"rpcPort":8546}"#).unwrap();
        assert_eq!(
            (s.rpc_port, s.p2p_port, s.autostart),
            (8546, DEFAULT_P2P_PORT, true)
        );
    }

    #[test]
    fn old_release_binaries_are_removed() {
        let root = std::env::temp_dir().join(format!("boing-hub-rel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for rel in ["testnet-v0.1.20", NODE_RELEASE] {
            fs::create_dir_all(root.join("bin").join(rel)).unwrap();
        }
        remove_old_releases(&root);
        assert!(!root.join("bin/testnet-v0.1.20").exists());
        assert!(root.join("bin").join(NODE_RELEASE).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(not(windows))]
    #[test]
    fn stray_pattern_escapes_the_path() {
        assert_eq!(
            regex_escape("/home/a.b/Application Support (x)/bin"),
            "/home/a\\.b/Application Support \\(x\\)/bin"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn stops_only_processes_under_the_folder() {
        let root = std::env::temp_dir().join(format!("boing-hub-stray-{}", std::process::id()));
        let bin = root.join("bin").join("rel");
        fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("boing-node");
        fs::copy("/bin/sleep", &exe).unwrap();
        let mut stray = Command::new(&exe).arg("30").spawn().unwrap();
        let mut other = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        assert!(stop_strays(&root));
        assert!(stray.wait().is_ok());
        assert!(
            other.try_wait().unwrap().is_none(),
            "an unrelated process was killed"
        );
        let _ = other.kill();
        let _ = other.wait();
        assert!(!stop_strays(&root));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn every_platform_asset_has_a_pinned_sha256() {
        for asset in [
            "release-linux-x86_64.zip",
            "release-macos-aarch64.zip",
            "release-windows-x86_64.zip",
        ] {
            let h = pinned_sha256(asset).unwrap_or_else(|| panic!("no pinned SHA-256 for {asset}"));
            assert_eq!(h.len(), 64, "{asset}");
            assert!(
                h.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                "{asset}"
            );
        }
        assert_eq!(NODE_RELEASE_SHA256.len(), 3);
        assert_eq!(pinned_sha256("SHA256SUMS"), None);
    }

    #[test]
    fn node_id_matches_ed25519_public_key() {
        // RFC 8032 test vector 1.
        let sk = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
        assert_eq!(
            node_id_of(sk).as_deref(),
            Some("0xd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        );
        assert!(parse_key("abcd").is_err());
    }

    #[test]
    fn peer_id_matches_libp2p() {
        // libp2p 0.57: Keypair::ed25519_from_bytes([7; 32]).to_protobuf_encoding() and its peer id.
        let pb = hex::decode(concat!(
            "08011240",
            "0707070707070707070707070707070707070707070707070707070707070707",
            "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c"
        ))
        .unwrap();
        assert_eq!(
            peer_id_from_keypair_protobuf(&pb).as_deref(),
            Some("12D3KooWRawPbxPtP1eZaJpumGnyWX2DcUyd3RQnydr3eAto4Az7")
        );
        assert_eq!(peer_id_from_keypair_protobuf(&pb[..40]), None);
        assert_eq!(peer_id_from_keypair_protobuf(b"garbage"), None);

        let dir = std::env::temp_dir().join(format!("boing-hub-peer-id-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(peer_id_of(&dir), None);
        fs::write(dir.join(P2P_IDENTITY_FILE), &pb).unwrap();
        assert_eq!(
            peer_id_of(&dir).as_deref(),
            Some("12D3KooWRawPbxPtP1eZaJpumGnyWX2DcUyd3RQnydr3eAto4Az7")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
