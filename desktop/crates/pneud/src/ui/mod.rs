//! Desktop presentation state. The protocol core remains usable without a tray host.
#[cfg(target_os = "linux")]
pub(crate) mod activation;
#[cfg(all(unix, any(target_os = "macos", test)))]
mod camera;
#[cfg(all(unix, any(target_os = "macos", test)))]
#[path = "macos/bridge.rs"]
pub(crate) mod child_bridge;
#[cfg(all(unix, any(target_os = "macos", test)))]
pub(crate) mod child_channel;
#[cfg(all(unix, any(target_os = "macos", test)))]
mod child_supervision;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "macos/clipboard.rs")]
pub mod clipboard;
#[cfg(windows)]
#[path = "windows_clipboard.rs"]
pub mod clipboard;
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) mod clipboard_content;
#[cfg(any(
    all(target_os = "linux", pneu_qt_drag),
    windows,
    all(unix, any(target_os = "macos", test))
))]
#[path = "macos/drop_target.rs"]
mod drop_target;
#[cfg(unix)]
mod interactions;
#[cfg(all(target_os = "linux", pneu_qt_drag))]
mod linux_drag;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(any(windows, all(unix, any(target_os = "macos", test))))]
pub(crate) mod notice_lifecycle;
pub mod notifications;
#[cfg_attr(target_os = "macos", path = "macos/palette.rs")]
#[cfg_attr(windows, path = "windows_palette.rs")]
pub mod palette;
#[cfg(any(windows, all(unix, any(target_os = "macos", test))))]
mod pasteboard_reader;
#[cfg_attr(target_os = "macos", path = "macos/portal.rs")]
#[cfg(unix)]
pub(crate) mod portal;
#[cfg(windows)]
#[path = "interactions.rs"]
pub(crate) mod portal;
#[cfg_attr(target_os = "macos", path = "macos/runtime.rs")]
#[cfg(unix)]
pub mod runtime;
#[cfg(windows)]
#[path = "windows_runtime.rs"]
pub mod runtime;
mod send_request;
#[cfg(target_os = "linux")]
pub mod tray;
#[cfg(windows)]
#[path = "windows_tray.rs"]
pub mod tray;
pub(crate) mod tray_model;
#[cfg(all(unix, any(target_os = "macos", test)))]
mod viewer_cache;
pub mod window;
#[cfg(any(target_os = "linux", windows))]
mod window_process;
pub(crate) mod window_setup;
#[cfg(any(windows, test))]
mod windows_clipboard_clear;
#[cfg(any(windows, test))]
mod windows_clipboard_content;
#[cfg(windows)]
mod windows_close;
#[cfg(windows)]
mod windows_drag;
#[cfg(windows)]
mod windows_login;
#[cfg(windows)]
mod windows_picker;
#[cfg(any(windows, test))]
pub(crate) mod windows_toast_model;
#[cfg(windows)]
mod windows_window;

use crate::Config;
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, path::Path, time::Instant};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Phone {
    /// Metadata is usable only for this device and durable pairing generation.
    #[serde(default)]
    pub device: Option<pneu_proto::Id>,
    #[serde(default)]
    pub pairing_generation: Option<u64>,
    pub name: String,
    pub last_seen: u64,
    #[serde(default)]
    pub route: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairingCompletion {
    pub token: pneu_proto::Hash,
    pub device: pneu_proto::Id,
}
/// Ephemeral phone presentation; never persisted to the phone metadata file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PhoneControl {
    pub battery: Option<u8>,
    pub charging: bool,
    pub ring_supported: bool,
    pub ringing: bool,
    pub connection: Option<u64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub ring_failure: Option<RingFailure>,
    #[serde(default)]
    pub phone_controls: std::collections::HashMap<pneu_proto::Id, PhoneControl>,
    #[serde(default)]
    pub replacements: Vec<crate::store::replacement::Offer>,
    #[serde(default)]
    pub clipboard_history: Vec<crate::store::history::Item>,
    /// Last locally consumed invitation, published with Event::Paired.
    #[serde(default)]
    pub pairing_completion: Option<PairingCompletion>,
    /// Presentation only: never used for recipient or session authority.
    #[serde(default)]
    pub refreshing_devices: Vec<pneu_proto::Id>,
    /// First current authenticated refusal, preserved while the window is closed.
    #[serde(default)]
    pub setup_refusal_since: Option<u64>,
    /// Local UI hint only. Never a separate clipboard publication or log event.
    #[serde(default)]
    pub pairing_clipboard: Option<String>,
    #[serde(default)]
    pub sms_available: bool,
    #[serde(default)]
    pub pairing_clipboard_revision: u64,
    #[serde(default)]
    pub transfers: Vec<crate::outbox::Transfer>,
    #[serde(default)]
    pub send_targets: Vec<crate::outbox::SendTarget>,
    #[serde(default)]
    pub devices: Vec<crate::core::mesh::DeviceSnapshot>,
    #[serde(default)]
    pub paired_devices: Vec<pneu_proto::Id>,
    #[serde(default)]
    pub connected_devices: Vec<pneu_proto::Id>,
    #[serde(default)]
    pub paused_devices: Vec<pneu_proto::Id>,
    #[serde(default)]
    pub device: Option<pneu_proto::Id>,
    /// Connection generation which supplied the display metadata, if known.
    #[serde(default)]
    pub generation: Option<u64>,
    pub phone: Phone,
    pub paired: bool,
    pub connected: bool,
    pub paused: bool,
    pub receiving: bool,
    pub pairing: Option<String>,
    pub error: Option<ReceiveError>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RingFailure {
    pub request: u64,
    pub revision: u64,
    pub message: String,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ReceiveDestination {
    SaveFolder,
    Cache,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ReceiveError {
    Port(u16),
    Storage {
        destination: ReceiveDestination,
        path: String,
        disk_full: bool,
    },
}
impl ReceiveError {
    pub fn storage(
        destination: ReceiveDestination,
        path: &Path,
        code: pneu_proto::NackCode,
    ) -> Self {
        Self::Storage {
            destination,
            path: display_path(path),
            disk_full: code == pneu_proto::NackCode::DiskFull,
        }
    }
    fn is_destination(&self, kind: ReceiveDestination, path: Option<&str>) -> bool {
        matches!(self, Self::Storage { destination, path: actual, .. } if *destination == kind && path.is_none_or(|p| p == actual))
    }
    pub fn tooltip(&self) -> String {
        match self {
            Self::Port(port) => format!("Can't receive: port {port} is in use"),
            Self::Storage {
                path,
                disk_full: true,
                ..
            } => format!("The disk with {path} is full"),
            Self::Storage { path, .. } => format!("Can't save to {path}"),
        }
    }
    pub fn banner(&self) -> String {
        match self {
            Self::Port(port) => format!("Port {port} is in use by another program."),
            Self::Storage {
                path,
                disk_full: true,
                ..
            } => format!("The disk with {path} is full."),
            Self::Storage { path, .. } => format!("Can't write to {path}."),
        }
    }
}
impl Snapshot {
    // One destination-keyed state: success resolves only the same destination;
    // storage errors cannot hide a listener error.
    pub(crate) fn storage_result(
        &mut self,
        destination: ReceiveDestination,
        path: &Path,
        code: Option<pneu_proto::NackCode>,
    ) {
        if matches!(self.error, Some(ReceiveError::Port(_))) {
            return;
        }
        match code {
            Some(code) => self.error = Some(ReceiveError::storage(destination, path, code)),
            None => self.clear_destination(destination, Some(&display_path(path))),
        }
    }
    pub(crate) fn clear_destination(&mut self, kind: ReceiveDestination, path: Option<&str>) {
        if self
            .error
            .as_ref()
            .is_some_and(|e| e.is_destination(kind, path))
        {
            self.error = None;
        }
    }
}
#[derive(Default)]
pub(crate) struct State {
    pub scope_refresh: std::collections::HashMap<pneu_proto::Id, tokio::time::Instant>,
    pub snapshot: Snapshot,
    pub receiving_until: std::collections::HashMap<(pneu_proto::Id, pneu_proto::Id), Instant>,
    pub phone_generation: Option<u64>,
    pub phones: std::collections::HashMap<pneu_proto::Id, Phone>,
    pub phone_generations: std::collections::HashMap<pneu_proto::Id, u64>,
    /// Recent receives for this daemon session; at most 50 completed items.
    pub incoming: std::collections::VecDeque<crate::outbox::Transfer>,
    pub active_transfers: std::collections::HashSet<(pneu_proto::Id, pneu_proto::Id)>,
}
/// Captured at the start of an authenticated reconnect attempt. An old socket
/// ending cannot clear the grace for a newer planned refresh.
pub(crate) struct ScopeReconnect {
    ui: std::sync::Arc<std::sync::Mutex<State>>,
    device: pneu_proto::Id,
    refresh: Option<tokio::time::Instant>,
}
impl ScopeReconnect {
    pub(crate) fn new(ui: std::sync::Arc<std::sync::Mutex<State>>, device: pneu_proto::Id) -> Self {
        let refresh = ui
            .lock()
            .expect("UI state")
            .scope_refresh
            .get(&device)
            .copied();
        Self {
            ui,
            device,
            refresh,
        }
    }
}
impl Drop for ScopeReconnect {
    fn drop(&mut self) {
        let mut ui = self.ui.lock().expect("UI state");
        if self.refresh.is_some() && ui.scope_refresh.get(&self.device).copied() == self.refresh {
            ui.scope_reconnect_finished(&self.device);
        }
    }
}
impl State {
    pub(crate) fn refreshing_scope(&mut self, device: &pneu_proto::Id) {
        let now = tokio::time::Instant::now();
        self.scope_refresh
            .entry(device.clone())
            .and_modify(|until| {
                if *until <= now {
                    *until = now + std::time::Duration::from_secs(10);
                }
            })
            .or_insert(now + std::time::Duration::from_secs(10));
    }
    /// End the planned-refresh presentation after the first failed attempt.
    /// Successful registrations clear it through ConnectionChanged.
    pub(crate) fn scope_reconnect_finished(&mut self, device: &pneu_proto::Id) {
        self.scope_refresh.remove(device);
    }
    pub fn prune_incoming(&mut self) {
        while self
            .incoming
            .iter()
            .filter(|t| t.state != "sending")
            .count()
            > 50
        {
            if let Some(index) = self.incoming.iter().position(|t| t.state != "sending") {
                self.incoming.remove(index);
            }
        }
    }
    pub fn clear_transfers(&mut self, device: &pneu_proto::Id) {
        self.active_transfers.retain(|(id, _)| id != device);
        self.receiving_until.retain(|(id, _), _| id != device);
        self.incoming
            .retain(|t| &t.device != device || t.state != "sending");
    }
}
impl Snapshot {
    pub fn icon(&self) -> &'static str {
        if self.error.is_some() {
            "pneu-tray-error"
        } else if self.paused && self.connected {
            "pneu-tray-paused"
        } else if self.receiving && self.connected {
            "pneu-tray-receiving"
        } else if self.connected {
            "pneu-tray-connected"
        } else {
            "pneu-tray-disconnected"
        }
    }
    pub fn status(&self) -> String {
        let phone = &self.phone.name;
        if let Some(error) = &self.error {
            error.tooltip()
        } else if let Some(name) = &self.pairing {
            format!("Pairing with {name}…")
        } else if !self.paired {
            "No phone paired".into()
        } else if self.paused && self.connected {
            format!("{phone} paused sending")
        } else if self.receiving && self.connected {
            format!("Receiving from {phone}…")
        } else if self.connected {
            format!(
                "{phone} connected over {}",
                route_in_sentence(&self.phone.route)
            )
        } else {
            format!("{phone} isn't connected")
        }
    }
    #[cfg(unix)]
    pub fn tooltip(&self) -> String {
        let mut text = self.status();
        if self.paired && !self.connected && self.error.is_none() && self.phone.last_seen != 0 {
            text.push_str(&format!("\nLast seen {}", last_seen(self.phone.last_seen)));
        }
        text
    }
    #[cfg(unix)]
    pub fn window_status(&self) -> String {
        if self.paused && self.connected {
            "Paused on phone".into()
        } else if self.receiving && self.connected {
            "Receiving…".into()
        } else if self.connected {
            format!("Connected over {}", self.phone.route)
        } else if self.phone.last_seen == 0 {
            "Not connected".into()
        } else {
            format!(
                "Not connected · last seen {}",
                last_seen(self.phone.last_seen)
            )
        }
    }
}
pub fn last_seen(timestamp: u64) -> String {
    use chrono::{DateTime, Local};
    let Some(time) = DateTime::from_timestamp_millis(timestamp as i64) else {
        return String::new();
    };
    let time = time.with_timezone(&Local);
    let today = Local::now().date_naive();
    if time.date_naive() == today {
        time.format(if twelve_hour_clock() {
            "%-I:%M %p"
        } else {
            "%H:%M"
        })
        .to_string()
    } else if Some(time.date_naive()) == today.pred_opt() {
        "Yesterday".into()
    } else {
        time.format("%-d %b").to_string()
    }
}
#[cfg(windows)]
fn twelve_hour_clock() -> bool {
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME};
    let mut value = [0u16; 2];
    unsafe {
        GetLocaleInfoEx(
            std::ptr::null(),
            LOCALE_ITIME,
            value.as_mut_ptr(),
            value.len() as i32,
        ) > 0
            && value[0] == b'0' as u16
    }
}
// Plasma writes regional overrides here; fall back to the process locale.
#[cfg(target_os = "macos")]
fn twelve_hour_clock() -> bool {
    macos::native::twelve_hour_clock()
}

#[cfg(target_os = "linux")]
fn twelve_hour_clock() -> bool {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    let ini = std::fs::read_to_string(config.join("plasma-localerc")).unwrap_or_default();
    let locale = std::env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            ini.lines()
                .find_map(|line| line.strip_prefix("LC_TIME="))
                .map(str::to_owned)
        })
        .or_else(|| std::env::var("LC_TIME").ok())
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_else(|| "C".into());
    let Ok(locale) = std::ffi::CString::new(locale) else {
        return false;
    };
    // The locale object is private to this call; no process-global setlocale.
    unsafe {
        let handle = libc::newlocale(libc::LC_TIME_MASK, locale.as_ptr(), std::ptr::null_mut());
        if handle.is_null() {
            return false;
        }
        let format =
            std::ffi::CStr::from_ptr(libc::nl_langinfo_l(libc::T_FMT, handle)).to_string_lossy();
        let twelve = format.contains("%I") || format.contains("%l") || format.contains("%r");
        libc::freelocale(handle);
        twelve
    }
}
/// Route name within a sentence; Tailscale keeps its proper name.
pub(crate) fn route_in_sentence(route: &str) -> &str {
    if route == "Local network" {
        "local network"
    } else {
        route
    }
}
pub fn route(address: IpAddr) -> &'static str {
    match address {
        IpAddr::V4(ip) if u32::from(ip) & 0xffc00000 == 0x64400000 => "Tailscale",
        IpAddr::V6(ip) if ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0] => "Tailscale",
        IpAddr::V6(ip) if ip.to_ipv4_mapped().is_some() => {
            route(IpAddr::V4(ip.to_ipv4_mapped().unwrap()))
        }
        _ => "Local network",
    }
}
pub fn display_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(relative) = path.strip_prefix(home)
    {
        if relative.as_os_str().is_empty() {
            return "~".into();
        }
        return format!("~/{}", relative.display());
    }
    path.display().to_string()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Save,
    Notifications,
    CopyImages,
    Viewer,
    Clipboard,
    IncludeImages,
}
impl Toggle {
    pub fn all() -> [Self; 6] {
        [
            Self::Save,
            Self::Notifications,
            Self::CopyImages,
            Self::Viewer,
            Self::Clipboard,
            Self::IncludeImages,
        ]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Save => "Save to Folder",
            Self::Notifications => "Show Notifications",
            // Only Linux copies non-image files; elsewhere this stays images-only.
            Self::CopyImages if cfg!(target_os = "linux") => "Copy Received Files to Clipboard",
            Self::CopyImages => "Copy Images to Clipboard",
            Self::Viewer => "Open in Image Viewer",
            Self::Clipboard => "Send Clipboard to Phone",
            Self::IncludeImages => "Include Images",
        }
    }
    pub fn checked(self, c: &Config) -> bool {
        match self {
            Self::Save => c.save_to_folder,
            Self::Notifications => c.notification_preview,
            Self::CopyImages => c.copy_image_to_clipboard,
            Self::Viewer => c.open_in_viewer,
            Self::Clipboard => c.clipboard_sync_to_phone,
            Self::IncludeImages => c.clipboard_include_images,
        }
    }
    pub fn enabled(self, c: &Config) -> bool {
        self != Self::IncludeImages || c.clipboard_sync_to_phone
    }
    pub fn flip(self, c: &mut Config) {
        match self {
            Self::Save => c.save_to_folder = !c.save_to_folder,
            Self::Notifications => c.notification_preview = !c.notification_preview,
            Self::CopyImages => c.copy_image_to_clipboard = !c.copy_image_to_clipboard,
            Self::Viewer => c.open_in_viewer = !c.open_in_viewer,
            Self::Clipboard => c.clipboard_sync_to_phone = !c.clipboard_sync_to_phone,
            Self::IncludeImages => c.clipboard_include_images = !c.clipboard_include_images,
        }
    }
}
/// Capture pairing identity independently of the file capability/policy. The
/// clipboard planner narrows this set to connected, authorized recipients.
pub(crate) fn captured_authorities(snapshot: &Snapshot) -> Vec<crate::outbox::Authority> {
    snapshot
        .send_targets
        .iter()
        .filter_map(|target| {
            target
                .fingerprint
                .clone()
                .filter(|_| target.generation > 0)
                .map(|fingerprint| crate::outbox::Authority {
                    device: target.device.clone(),
                    generation: target.generation,
                    fingerprint,
                })
        })
        .collect()
}
#[derive(Clone, Debug)]
pub enum Command {
    Ring {
        device: pneu_proto::Id,
        connection: u64,
        action: pneu_proto::RingAction,
    },
    ShowClipboardHistory,
    CopyClipboardHistory(String),
    SetupDecision {
        requests: Vec<window_setup::Decision>,
        allow: bool,
    },
    CopySms {
        target: crate::sms::Target,
        code: bool,
    },
    RetryTransfer {
        operation: pneu_proto::Id,
        artifact: pneu_proto::Id,
        device: pneu_proto::Id,
    },
    Window {
        activation_token: Option<String>,
    },
    ChooseFolder,
    OpenFolder,
    Toggle(Toggle),
    Quit,
    /// Tray recipients are frozen from the menu, before queueing or picking.
    SendFiles {
        recipients: Vec<crate::outbox::Authority>,
        targeted: bool,
    },
    SendClipboard(Vec<crate::outbox::Authority>),
    ClipboardMode(&'static str),
    AddDevice {
        activation_token: Option<String>,
    },
    /// A joined notification's Remove…: that device's page and confirmation.
    RemoveDevice {
        device: pneu_proto::Id,
        activation_token: Option<String>,
    },
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn scope_refresh_waits_for_first_attempt_but_is_capped_at_ten_seconds() {
        let mut state = State::default();
        let device = pneu_proto::Id::from_bytes([1; 16]);
        state.refreshing_scope(&device);
        let deadline = state.scope_refresh[&device];
        assert_eq!(
            deadline - tokio::time::Instant::now(),
            std::time::Duration::from_secs(10)
        );
        tokio::time::advance(std::time::Duration::from_secs(4)).await;
        state.refreshing_scope(&device);
        assert_eq!(
            state.scope_refresh[&device], deadline,
            "repeated refresh does not extend a disconnect"
        );
        tokio::time::advance(std::time::Duration::from_secs(3)).await;
        assert!(
            state.scope_refresh[&device] > tokio::time::Instant::now(),
            "phone reconnect at 6.6 seconds stays connected"
        );
        state.scope_reconnect_finished(&device);
        assert!(!state.scope_refresh.contains_key(&device));
        state.refreshing_scope(&device);
        tokio::time::advance(std::time::Duration::from_secs(10)).await;
        assert!(state.scope_refresh[&device] <= tokio::time::Instant::now());
    }

    #[tokio::test(start_paused = true)]
    async fn scope_refresh_only_the_new_reconnect_attempt_can_end_grace() {
        let ui = std::sync::Arc::new(std::sync::Mutex::new(State::default()));
        let device = pneu_proto::Id::from_bytes([1; 16]);
        let old = ScopeReconnect::new(ui.clone(), device.clone());
        ui.lock().unwrap().refreshing_scope(&device);
        drop(old);
        assert!(ui.lock().unwrap().scope_refresh.contains_key(&device));
        let attempt = ScopeReconnect::new(ui.clone(), device.clone());
        tokio::time::advance(std::time::Duration::from_millis(6600)).await;
        assert!(ui.lock().unwrap().scope_refresh[&device] > tokio::time::Instant::now());
        drop(attempt);
        assert!(!ui.lock().unwrap().scope_refresh.contains_key(&device));
    }

    #[test]
    fn copy_label_names_files_only_where_files_are_copied() {
        let expected = if cfg!(target_os = "linux") {
            "Copy Received Files to Clipboard"
        } else {
            "Copy Images to Clipboard"
        };
        assert_eq!(Toggle::CopyImages.label(), expected);
    }
    #[test]
    fn icons_and_status_precedence() {
        let mut s = Snapshot::default();
        assert_eq!(s.icon(), "pneu-tray-disconnected");
        assert_eq!(s.status(), "No phone paired");
        s.paired = true;
        s.phone.name = "Phone".into();
        s.connected = true;
        s.phone.route = "Local network".into();
        assert_eq!(s.status(), "Phone connected over local network");
        assert_eq!(s.icon(), "pneu-tray-connected");
        s.receiving = true;
        assert_eq!(s.icon(), "pneu-tray-receiving");
        s.paused = true;
        assert_eq!(s.icon(), "pneu-tray-paused");
        s.error = Some(ReceiveError::Port(47821));
        assert_eq!(s.icon(), "pneu-tray-error");
        assert_eq!(s.status(), "Can't receive: port 47821 is in use");
    }
    #[test]
    fn menu_defaults_and_dependency() {
        let mut c = Config::default();
        assert_eq!(
            Toggle::all().map(|t| t.checked(&c)),
            [true, true, true, false, true, true]
        );
        Toggle::Clipboard.flip(&mut c);
        assert!(!Toggle::IncludeImages.enabled(&c));
        Toggle::IncludeImages.flip(&mut c);
        assert!(!c.clipboard_include_images);
    }
    #[test]
    fn routes_include_both_tailscale_ranges() {
        for address in [
            "100.64.0.1",
            "100.127.255.254",
            "fd7a:115c:a1e0::1",
            "::ffff:100.100.1.1",
        ] {
            assert_eq!(route(address.parse().unwrap()), "Tailscale");
        }
        for address in ["100.63.255.255", "100.128.0.1", "192.168.1.1", "::1"] {
            assert_eq!(route(address.parse().unwrap()), "Local network");
        }
    }
}

pub(crate) fn this_computer() -> &'static str {
    if cfg!(target_os = "macos") {
        "this Mac"
    } else {
        "this computer"
    }
}
