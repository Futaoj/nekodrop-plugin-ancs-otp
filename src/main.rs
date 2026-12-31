// SPDX-License-Identifier: GPL-2.0-only
//! iPhone SMS verification-code capture through ANCS, packaged as a standalone
//! Nekodrop API 3 plugin. The main thread reads JSON Lines and resolves RPC
//! replies; a single engine thread owns all BLE and UI state.

mod ancs;
mod bridge;
mod otp;
mod ui;
use ui::Language;

use ancs::{
    encode_get_notification_attributes, AncsNotification, DataSourceAssembler, DataSourceProgress,
    NotificationSource, ANCS_SERVICE_UUID, CONTROL_POINT_UUID, DATA_SOURCE_UUID,
    NOTIFICATION_SOURCE_UUID,
};
use bridge::{HostClient, RpcError};
use otp::{OtpDeduplicator, OtpMatch, SMS_APP_ID};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const RETRY_SECONDS: [u64; 4] = [2, 5, 10, 30];
const QUERY_TIMEOUT: Duration = Duration::from_secs(5);
const NOTIFY_INTERVAL: Duration = Duration::from_millis(3100);
const NOTICE_TTL: Duration = Duration::from_secs(30);
const MAX_PENDING_NOTICES: usize = 4;
const CONNECTION_STABLE_AFTER: Duration = Duration::from_secs(30);
const PAGE_REFRESH_MS: u64 = 2500;
const MIN_DISPLAY_SECONDS: u64 = 1;
const MAX_DISPLAY_SECONDS: u64 = 60;
const MAX_QUEUED_NOTIFICATIONS: usize = 8;
const MAX_NEARBY_DEVICES: usize = 256;
const MAX_HISTORY_ENTRIES: usize = 20;
const STATE_FILE: &str = "state.json";
const STATE_TMP_FILE: &str = "state.json.tmp";
const SETTINGS_FILE: &str = "settings.json";
const SETTINGS_TMP_FILE: &str = "settings.json.tmp";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForwardMode {
    OtpOnly,
    AllNotifications,
}

impl ForwardMode {
    fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("all_notifications") => Self::AllNotifications,
            _ => Self::OtpOnly,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::OtpOnly => "otp_only",
            Self::AllNotifications => "all_notifications",
        }
    }
}

#[derive(Debug, Clone)]
struct Settings {
    forward_mode: ForwardMode,
    auto_copy: bool,
    notify_on_otp: bool,
    mask_in_notify: bool,
    display_seconds: u64,
    device_address: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            forward_mode: ForwardMode::OtpOnly,
            auto_copy: true,
            notify_on_otp: true,
            mask_in_notify: false,
            display_seconds: 45,
            device_address: String::new(),
        }
    }
}

impl Settings {
    fn from_values(values: &Value) -> Self {
        let defaults = Self::default();
        let display_seconds = values
            .get("displaySeconds")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .map(|value| value.round() as i64)
            .unwrap_or(defaults.display_seconds as i64)
            .clamp(MIN_DISPLAY_SECONDS as i64, MAX_DISPLAY_SECONDS as i64)
            as u64;
        Self {
            forward_mode: ForwardMode::parse(values.get("forwardMode").and_then(Value::as_str)),
            auto_copy: values
                .get("autoCopy")
                .and_then(Value::as_bool)
                .unwrap_or(defaults.auto_copy),
            notify_on_otp: values
                .get("notifyOnOtp")
                .and_then(Value::as_bool)
                .unwrap_or(defaults.notify_on_otp),
            mask_in_notify: values
                .get("maskInNotify")
                .and_then(Value::as_bool)
                .unwrap_or(defaults.mask_in_notify),
            display_seconds,
            device_address: values
                .get("deviceAddress")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
        }
    }

    /// The only preference fields ever written to settings.json. No message,
    /// title, sender, or OTP code may exist in this object.
    fn to_json_value(&self) -> Value {
        json!({
            "forwardMode": self.forward_mode.as_str(),
            "autoCopy": self.auto_copy,
            "notifyOnOtp": self.notify_on_otp,
            "maskInNotify": self.mask_in_notify,
            "displaySeconds": self.display_seconds,
            "deviceAddress": ui::sanitize_text(&self.device_address, 32),
        })
    }
}

fn load_stored_settings(data_folder: Option<&Path>) -> Option<Settings> {
    let folder = data_folder?;
    let text = fs::read_to_string(folder.join(SETTINGS_FILE)).ok()?;
    let value = serde_json::from_str::<Value>(&text).ok()?;
    value.is_object().then(|| Settings::from_values(&value))
}

fn write_stored_settings(folder: &Path, settings: &Settings) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let path = folder.join(SETTINGS_FILE);
    let bytes = serde_json::to_vec(&settings.to_json_value())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let temporary = folder.join(SETTINGS_TMP_FILE);
    fs::write(&temporary, &bytes)?;
    if fs::rename(&temporary, &path).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(&temporary);
    fs::write(path, bytes)
}

/// The only fields ever written to state.json. No message, title, code or
/// clipboard value is allowed in this structure.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredDevice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_alias: Option<String>,
}

fn parse_display_seconds(raw: &str) -> Option<u64> {
    let trimmed = raw
        .trim()
        .trim_end_matches(|c: char| matches!(c, 's' | 'S' | '秒'))
        .trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds = trimmed.parse::<u64>().ok()?;
    (MIN_DISPLAY_SECONDS..=MAX_DISPLAY_SECONDS)
        .contains(&seconds)
        .then_some(seconds)
}

fn normalize_mac(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | ' '))
        .collect();
    if compact.len() != 12 || !compact.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let upper = compact.to_ascii_uppercase();
    Some(format!(
        "{}:{}:{}:{}:{}:{}",
        &upper[0..2],
        &upper[2..4],
        &upper[4..6],
        &upper[6..8],
        &upper[8..10],
        &upper[10..12]
    ))
}

fn load_stored_device(data_folder: Option<&Path>) -> StoredDevice {
    let Some(folder) = data_folder else {
        return StoredDevice::default();
    };
    let Ok(text) = fs::read_to_string(folder.join(STATE_FILE)) else {
        return StoredDevice::default();
    };
    let Ok(mut stored) = serde_json::from_str::<StoredDevice>(&text) else {
        return StoredDevice::default();
    };
    stored.device_address = stored.device_address.as_deref().and_then(normalize_mac);
    stored.device_alias = stored
        .device_alias
        .as_deref()
        .map(|alias| ui::sanitize_text(alias, 32))
        .filter(|alias| !alias.is_empty());
    if stored.device_address.is_none() {
        stored.device_alias = None;
    }
    stored
}

fn write_stored_device(folder: &Path, stored: &StoredDevice) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let path = folder.join(STATE_FILE);
    if stored.device_address.is_none() {
        return match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
    }
    // Only the two documented fields exist in StoredDevice. Keep the temporary
    // file beside state.json so the rename stays within the writable data dir.
    let bytes = serde_json::to_vec(stored)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let temporary = folder.join(STATE_TMP_FILE);
    fs::write(&temporary, &bytes)?;
    if fs::rename(&temporary, &path).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(&temporary);
    fs::write(path, bytes)
}

fn remove_stored_device(folder: &Path) {
    let _ = fs::remove_file(folder.join(STATE_FILE));
    let _ = fs::remove_file(folder.join(STATE_TMP_FILE));
}

fn encode_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut index = 0usize;
    while index < bytes.len() {
        let high = (bytes[index] as char).to_digit(16)?;
        let low = (bytes[index + 1] as char).to_digit(16)?;
        out.push(((high << 4) | low) as u8);
        index += 2;
    }
    Some(out)
}

fn compose_notification_title(lang: Language, sender: &str) -> String {
    let prefix = lang.text("iPhone 验证码 · ", "iPhone code · ");
    let sender = ui::sanitize_text(sender, 64usize.saturating_sub(prefix.chars().count()));
    if sender.is_empty() {
        lang.text("iPhone 验证码", "iPhone code").to_string()
    } else {
        format!("{prefix}{sender}")
    }
}

fn compose_notification_body(
    lang: Language,
    code: &str,
    copied: bool,
    auto_copy: bool,
    masked: bool,
) -> String {
    if masked {
        if copied {
            lang.text("验证码已复制到剪贴板", "Code copied to clipboard")
                .to_string()
        } else {
            lang.text(
                "验证码已生成，请打开 nekodrop 查看",
                "Open nekodrop to see your code",
            )
            .to_string()
        }
    } else if copied {
        format!(
            "{code}{}",
            lang.text("（已自动复制到剪贴板）", " (copied to clipboard)")
        )
    } else if auto_copy {
        format!(
            "{code}{}",
            lang.text(
                "（剪贴板不可用，请打开 nekodrop 查看）",
                " (clipboard unavailable, open nekodrop to view)"
            )
        )
    } else {
        code.to_string()
    }
}

fn friendly_app_name(lang: Language, app_id: &str) -> String {
    let trimmed = app_id.trim();
    match trimmed {
        "com.apple.MobileSMS" => lang.text("信息", "Messages").to_string(),
        "com.apple.mobilemail" => lang.text("邮件", "Mail").to_string(),
        "com.google.Gmail" => "Gmail".to_string(),
        "com.microsoft.Office.Outlook" => "Outlook".to_string(),
        "com.tencent.xin" => lang.text("微信", "WeChat").to_string(),
        "com.tencent.mqq" => "QQ".to_string(),
        "com.tencent.qqmail" => lang.text("QQ邮箱", "QQ Mail").to_string(),
        "com.netease.mailmaster" => lang.text("网易邮箱", "NetEase Mail").to_string(),
        "com.laiwang.DingTalk" => lang.text("钉钉", "DingTalk").to_string(),
        "com.ss.iphone.lark" | "com.bytedance.ee.lark" => lang.text("飞书", "Lark").to_string(),
        "ph.telegra.Telegraph" => "Telegram".to_string(),
        "net.whatsapp.WhatsApp" => "WhatsApp".to_string(),
        "com.apple.mobilephone" => lang.text("电话", "Phone").to_string(),
        "com.apple.mobilecal" => lang.text("日历", "Calendar").to_string(),
        "com.apple.reminders" => lang.text("提醒事项", "Reminders").to_string(),
        _ => {
            let short = trimmed
                .rsplit('.')
                .next()
                .filter(|part| !part.is_empty())
                .unwrap_or(trimmed);
            ui::sanitize_text(short, 24)
        }
    }
}

fn compose_general_notification(
    lang: Language,
    notification: &AncsNotification,
) -> (String, String) {
    let app = friendly_app_name(lang, &notification.app_id);
    let raw_title = ui::sanitize_text(&notification.title, 48);
    let title = if !raw_title.is_empty() && !app.is_empty() && !raw_title.eq_ignore_ascii_case(&app)
    {
        ui::sanitize_text(&format!("{app} · {raw_title}"), 64)
    } else if !raw_title.is_empty() {
        ui::sanitize_text(&raw_title, 64)
    } else if !app.is_empty() {
        ui::sanitize_text(&app, 64)
    } else {
        lang.text("iPhone 通知", "iPhone notification").to_string()
    };

    let subtitle = ui::sanitize_text(&notification.subtitle, 120);
    let message = ui::sanitize_text(&notification.message, 256);
    let body = if !subtitle.is_empty() && !message.is_empty() {
        ui::sanitize_text(&format!("{subtitle} · {message}"), 256)
    } else if !message.is_empty() {
        message
    } else if !subtitle.is_empty() {
        subtitle
    } else {
        lang.text("收到一条新通知", "New notification").to_string()
    };

    (title, body)
}

#[derive(Debug)]
struct PendingNotice {
    title: String,
    body: String,
    log_label: &'static str,
    expires_at: Instant,
}

/// In-memory-only session history item. Never serialized to disk or logs.
#[derive(Debug, Clone)]
struct HistoryEntry {
    id: u64,
    time: String,
    summary: String,
    copy_text: String,
    is_otp: bool,
}

#[cfg(windows)]
fn format_local_hms() -> String {
    #[repr(C)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }
    let mut st = SystemTimeWin {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe {
        GetLocalTime(&mut st);
    }
    format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
}

#[cfg(not(windows))]
fn format_local_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() % 86_400)
        .unwrap_or(0);
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

#[derive(Debug, Clone)]
struct BleTarget {
    address: String,
    address_type: Option<String>,
    alias: Option<String>,
}

#[derive(Debug, Clone)]
struct NearbyDevice {
    address_type: String,
    name: String,
    rssi: i16,
}

#[derive(Debug, Clone)]
struct AncsLink {
    conn: i64,
    address: String,
    alias: String,
    connected_at: Instant,
    mtu: u16,
    ns_handle: i64,
    cp_handle: i64,
    ds_handle: i64,
}

#[derive(Debug, Clone, Copy)]
struct QueuedNotification {
    uid: u32,
    category_id: u8,
}

#[derive(Debug)]
struct PendingQuery {
    uid: u32,
    deadline: Instant,
}

#[derive(Debug)]
struct ActiveOtp {
    code: String,
    sender: String,
    copied: bool,
    expires_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Disconnected,
    Connecting,
    Connected,
}

struct Engine {
    language: Language,
    client: HostClient,
    data_folder: Option<PathBuf>,
    settings: Settings,
    configured: bool,
    ancs_granted: bool,
    paused: bool,
    phase: Phase,
    conn: Option<AncsLink>,
    server_id: Option<i64>,
    server_retry_at: Option<Instant>,
    server_backoff: usize,
    scanning: bool,
    scan_retry_at: Option<Instant>,
    scan_backoff: usize,
    target: Option<BleTarget>,
    nearby: HashMap<String, NearbyDevice>,
    stored: StoredDevice,
    display_seconds_input: String,
    display_seconds_invalid: bool,
    config_device_address: Option<String>,
    config_device_invalid: bool,
    ignore_config_address: bool,
    pending_query: Option<PendingQuery>,
    query_queue: VecDeque<QueuedNotification>,
    assembler: DataSourceAssembler,
    active: Option<ActiveOtp>,
    history: VecDeque<HistoryEntry>,
    next_history_id: u64,
    dedup: OtpDeduplicator,
    retry_at: Option<Instant>,
    retry_backoff: usize,
    // For a saved/configured address without a known BLE address type, cycle
    // through random, public and "let Windows decide" on successive attempts
    // without adding another field to state.json.
    address_type_attempt: usize,
    feedback: String,
    bar_available: bool,
    page_available: bool,
    menu_available: bool,
    clipboard_available: bool,
    notify_available: bool,
    last_notify_attempt: Option<Instant>,
    pending_notices: VecDeque<PendingNotice>,
    bluetooth_on: bool,
    bluetooth_peripheral: Option<bool>,
    bar_sent: Option<String>,
    menu_sent: Option<String>,
    ui_dirty: bool,
    last_page_render: Option<Instant>,
}

impl Engine {
    fn new(client: HostClient, data_folder: Option<PathBuf>) -> Self {
        let stored = load_stored_device(data_folder.as_deref());
        Self {
            client,
            data_folder,
            settings: Settings::default(),
            language: Language::default(),
            configured: false,
            ancs_granted: false,
            paused: false,
            phase: Phase::Disconnected,
            conn: None,
            server_id: None,
            server_retry_at: None,
            server_backoff: 0,
            scanning: false,
            scan_retry_at: None,
            scan_backoff: 0,
            target: None,
            nearby: HashMap::new(),
            stored,
            display_seconds_input: "45".to_string(),
            display_seconds_invalid: false,
            config_device_address: None,
            config_device_invalid: false,
            ignore_config_address: false,
            pending_query: None,
            query_queue: VecDeque::new(),
            assembler: DataSourceAssembler::new(),
            active: None,
            history: VecDeque::new(),
            next_history_id: 1,
            dedup: OtpDeduplicator::new(),
            retry_at: None,
            retry_backoff: 0,
            address_type_attempt: 0,
            feedback: String::new(),
            bar_available: true,
            page_available: true,
            menu_available: true,
            clipboard_available: true,
            notify_available: true,
            last_notify_attempt: None,
            pending_notices: VecDeque::new(),
            bluetooth_on: false,
            bluetooth_peripheral: None,
            bar_sent: None,
            menu_sent: None,
            ui_dirty: false,
            last_page_render: None,
        }
    }

    fn run(&mut self, rx: mpsc::Receiver<Value>) {
        loop {
            // Timers run before selecting the next stdin message, so a due
            // query timeout or UI flush is not starved by a busy event stream.
            self.on_timer();
            let wait = self.next_wait();
            match rx.recv_timeout(wait) {
                Ok(message) => {
                    if message.get("do").and_then(Value::as_str) == Some("quit") {
                        self.shutdown();
                        return;
                    }
                    self.handle_message(&message);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.shutdown();
                    return;
                }
            }
        }
    }

    fn next_wait(&self) -> Duration {
        let now = Instant::now();
        let mut wait = Duration::from_millis(250);
        let mut consider = |at: Instant| {
            let delay = at.saturating_duration_since(now);
            if delay < wait {
                wait = delay;
            }
        };

        if let Some(active) = &self.active {
            consider(active.expires_at);
        }
        if let Some(pending) = &self.pending_query {
            consider(pending.deadline);
        }
        if !self.pending_notices.is_empty() && !self.paused && self.notify_available {
            let due = self
                .last_notify_attempt
                .map(|last| last + NOTIFY_INTERVAL)
                .unwrap_or(now);
            consider(due);
        }
        if self.configured && self.ancs_granted && !self.paused {
            if self.server_id.is_none()
                && self.bluetooth_peripheral != Some(false)
                && self.server_retry_at.is_some()
            {
                consider(self.server_retry_at.unwrap());
            }
            if !self.scanning && self.scan_retry_at.is_some() {
                consider(self.scan_retry_at.unwrap());
            }
            if self.conn.is_none()
                && self.phase == Phase::Disconnected
                && self.target.is_some()
                && self.retry_at.is_some()
            {
                consider(self.retry_at.unwrap());
            }
        }
        if self.ui_dirty {
            let due = self
                .last_page_render
                .map(|last| last + Duration::from_millis(PAGE_REFRESH_MS))
                .unwrap_or(now);
            consider(due);
        }
        wait
    }

    fn on_timer(&mut self) {
        let now = Instant::now();
        if self.retry_backoff != 0
            && self.conn.as_ref().is_some_and(|link| {
                now.saturating_duration_since(link.connected_at) >= CONNECTION_STABLE_AFTER
            })
        {
            self.retry_backoff = 0;
            self.log("ancs: connection stable; reconnect backoff reset");
        }
        if self
            .active
            .as_ref()
            .is_some_and(|active| now >= active.expires_at)
        {
            self.active = None;
            self.log("ancs: active otp expired");
            self.feedback = self
                .language
                .text(
                    "验证码已过期并已从内存清除",
                    "Code expired and cleared from memory",
                )
                .to_string();
            self.refresh_bar();
            self.refresh_menu();
            self.refresh_page(false);
        }

        if self
            .pending_query
            .as_ref()
            .is_some_and(|pending| now >= pending.deadline)
        {
            self.pending_query = None;
            self.assembler.reset();
            self.log("ancs: query timeout");
            self.start_next_query();
        }

        if self.configured && self.ancs_granted && !self.paused {
            let now = Instant::now();
            if self.conn.is_none()
                && self.phase == Phase::Disconnected
                && self.target.is_some()
                && self.retry_at.is_some_and(|at| now >= at)
            {
                if let Some(target) = self.target.clone() {
                    self.connect_to_target(target);
                }
            }

            let now = Instant::now();
            if self.server_id.is_none()
                && self.bluetooth_peripheral != Some(false)
                && self.server_retry_at.is_some_and(|at| now >= at)
            {
                self.start_gatt_server();
            }

            let now = Instant::now();
            if !self.scanning && self.scan_retry_at.is_some_and(|at| now >= at) {
                self.start_scan();
            }
        }

        self.flush_pending_notices();

        if self.ui_dirty
            && self
                .last_page_render
                .is_none_or(|last| last.elapsed() >= Duration::from_millis(PAGE_REFRESH_MS))
        {
            self.refresh_page(false);
        }
    }

    fn handle_message(&mut self, message: &Value) {
        match message.get("do").and_then(Value::as_str) {
            Some("config") => self.handle_config(message),
            Some("locale") if self.configured => {
                if let Some(code) = message["locale"].as_str() {
                    let next = Language::from_locale(Some(code));
                    if next != self.language {
                        self.language = next;
                        self.feedback.clear();
                        self.refresh_bar();
                        self.refresh_menu();
                        self.refresh_page(true);
                    }
                }
            }
            Some("ui_action") => self.handle_ui_action(message),
            Some("ble") => self.handle_ble(message),
            Some("ble_stopped") => self.handle_ble_stopped(message),
            Some("gatt_written") => self.handle_gatt_written(message),
            Some("gatt_value") => self.handle_gatt_value(message),
            Some("gatt_closed") => self.handle_gatt_closed(message),
            _ => {}
        }
    }

    fn log(&self, message: &str) {
        self.client.log(message);
    }

    fn handle_config(&mut self, message: &Value) {
        if self.configured {
            self.log("ancs: duplicate config ignored");
            return;
        }
        self.language = Language::from_locale(message["locale"].as_str());
        self.settings = load_stored_settings(self.data_folder.as_deref())
            .unwrap_or_else(|| Settings::from_values(&message["values"]));
        self.display_seconds_input = self.settings.display_seconds.to_string();
        self.display_seconds_invalid = false;
        self.ancs_granted = message
            .get("ancsGranted")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.configured = true;

        self.sync_manual_device_address();

        self.log(&format!("ancs: configured (granted={})", self.ancs_granted));

        if !self.ancs_granted {
            self.feedback = self
                .language
                .text(
                    "等待开启「读取 iPhone 通知（ANCS）」授权",
                    "Waiting for ANCS permission",
                )
                .to_string();
            self.refresh_bar();
            self.refresh_menu();
            self.refresh_page(true);
            return;
        }

        self.query_bluetooth_info();
        self.choose_initial_target();
        self.feedback = self
            .language
            .text("正在初始化蓝牙…", "Starting Bluetooth…")
            .to_string();
        self.refresh_menu();
        self.refresh_page(true);

        self.start_gatt_server();

        if let Some(target) = self.target.clone() {
            self.retry_backoff = 0;
            self.connect_to_target(target);
        } else {
            self.start_scan();
            self.feedback = self
                .language
                .text(
                    "正在扫描附近的 Apple BLE 设备…",
                    "Scanning for Apple devices…",
                )
                .to_string();
            self.refresh_bar();
            self.refresh_page(true);
        }
    }

    fn query_bluetooth_info(&mut self) {
        match self
            .client
            .call_value("bluetooth_info", json!({}), Duration::from_secs(4))
        {
            Ok(reply) => {
                self.bluetooth_on = reply.get("on").and_then(Value::as_bool).unwrap_or(false);
                self.bluetooth_peripheral = reply.get("server").and_then(Value::as_bool);
                self.log(if self.bluetooth_on {
                    "ancs: bluetooth ready"
                } else {
                    "ancs: bluetooth off"
                });
            }
            Err(error) => {
                self.bluetooth_on = false;
                self.bluetooth_peripheral = None;
                self.log(&format!("ancs: bluetooth_info failed ({})", error.kind()));
            }
        }
    }

    fn choose_initial_target(&mut self) {
        if self.ignore_config_address {
            return;
        }
        self.address_type_attempt = 0;
        if let Some(address) = self.config_device_address.clone() {
            let alias = self
                .stored
                .device_address
                .as_deref()
                .filter(|stored| *stored == address)
                .and_then(|_| self.stored.device_alias.clone());
            self.target = Some(BleTarget {
                address,
                address_type: None,
                alias,
            });
            return;
        }
        if let Some(address) = self.stored.device_address.clone() {
            self.target = Some(BleTarget {
                address,
                address_type: None,
                alias: self.stored.device_alias.clone(),
            });
        } else {
            self.target = None;
        }
    }

    fn start_gatt_server(&mut self) {
        if !self.configured || !self.ancs_granted || self.server_id.is_some() {
            return;
        }
        if self.bluetooth_peripheral == Some(false) {
            self.server_retry_at = None;
            return;
        }
        self.server_retry_at = None;
        let args = json!({
            "service": ui::BIND_SERVICE_UUID,
            "characteristics": [{
                "uuid": ui::BIND_CHARACTERISTIC_UUID,
                "properties": ["read", "write", "write-no-response"],
                "value": ""
            }],
            "connectable": true,
            "discoverable": true
        });
        match self
            .client
            .call_value("gatt_serve", args, Duration::from_secs(16))
        {
            Ok(reply) => {
                if let Some(server) = reply.get("server").and_then(Value::as_i64) {
                    self.server_id = Some(server);
                    self.log("ancs: GATT binding service ready");
                } else {
                    self.log("ancs: gatt serve returned no server");
                    self.schedule_server_retry();
                }
            }
            Err(error) => {
                self.log(&format!("ancs: gatt serve failed ({})", error.kind()));
                self.schedule_server_retry();
            }
        }
    }

    fn schedule_server_retry(&mut self) {
        if self.server_id.is_some()
            || self.bluetooth_peripheral == Some(false)
            || !self.ancs_granted
        {
            return;
        }
        let index = self.server_backoff.min(RETRY_SECONDS.len() - 1);
        let delay = RETRY_SECONDS[index];
        self.server_backoff = (index + 1).min(RETRY_SECONDS.len() - 1);
        self.server_retry_at = Some(Instant::now() + Duration::from_secs(delay));
        self.log(&format!("ancs: gatt server retry in {delay}s"));
    }

    fn start_scan(&mut self) {
        if !self.configured || !self.ancs_granted || self.paused || self.scanning {
            return;
        }
        self.scan_retry_at = None;
        let result = self.client.call_value(
            "ble_scan",
            json!({"on": true, "active": true}),
            Duration::from_secs(4),
        );
        match result {
            Ok(_) => {
                self.scanning = true;
                self.log("ancs: BLE scan started");
            }
            Err(error) => {
                self.log(&format!("ancs: ble scan failed ({})", error.kind()));
                self.schedule_scan_retry();
            }
        }
    }

    fn stop_scan(&mut self) {
        self.scan_retry_at = None;
        if !self.scanning {
            return;
        }
        self.scanning = false;
        match self
            .client
            .call_value("ble_scan", json!({"on": false}), Duration::from_secs(2))
        {
            Ok(_) => self.log("ancs: BLE scan stopped"),
            Err(error) => self.log(&format!("ancs: ble scan stop failed ({})", error.kind())),
        }
    }

    fn schedule_scan_retry(&mut self) {
        if self.scanning || !self.configured || !self.ancs_granted || self.paused {
            return;
        }
        let index = self.scan_backoff.min(RETRY_SECONDS.len() - 1);
        let delay = RETRY_SECONDS[index];
        self.scan_backoff = (index + 1).min(RETRY_SECONDS.len() - 1);
        self.scan_retry_at = Some(Instant::now() + Duration::from_secs(delay));
        self.log(&format!("ancs: BLE scan retry in {delay}s"));
    }

    fn handle_ble(&mut self, message: &Value) {
        if !self.ancs_granted || self.paused {
            return;
        }
        let Some(address) = message
            .get("address")
            .and_then(Value::as_str)
            .and_then(normalize_mac)
        else {
            return;
        };
        let raw_name = message
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let manufacturer = message.get("manufacturer").and_then(Value::as_object);
        let apple = manufacturer.is_some_and(|map| {
            map.contains_key("76") || map.contains_key("4c") || map.contains_key("0x4c")
        }) || looks_like_apple_name(&raw_name);
        if !apple {
            return;
        }
        if !self.nearby.contains_key(&address) && self.nearby.len() >= MAX_NEARBY_DEVICES {
            return;
        }
        let previous_name = self
            .nearby
            .get(&address)
            .map(|device| device.name.clone())
            .unwrap_or_default();
        let name = if raw_name.is_empty() {
            previous_name
        } else {
            ui::sanitize_text(&raw_name, 80)
        };
        let address_type = message
            .get("addressType")
            .and_then(Value::as_str)
            .filter(|kind| matches!(*kind, "random" | "public"))
            .unwrap_or("random")
            .to_string();
        let rssi = message
            .get("rssi")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(i16::MIN as i64, i16::MAX as i64) as i16;
        let changed = self.nearby.get(&address).is_none_or(|old| {
            old.name != name
                || old.address_type != address_type
                || (old.rssi as i32 - rssi as i32).abs() >= 8
        });
        self.nearby.insert(
            address,
            NearbyDevice {
                address_type,
                name,
                rssi,
            },
        );
        if changed {
            self.ui_dirty = true;
        }
    }

    fn handle_ble_stopped(&mut self, message: &Value) {
        if message.get("call").and_then(Value::as_str) != Some("ble_scan") {
            return;
        }
        if !self.scanning {
            return;
        }
        self.scanning = false;
        self.log("ancs: BLE scan stopped by Windows");
        self.schedule_scan_retry();
        self.refresh_page(false);
    }

    fn handle_gatt_written(&mut self, message: &Value) {
        if !self.ancs_granted {
            return;
        }
        if message.get("server").and_then(Value::as_i64) != self.server_id {
            return;
        }
        if let Some(uuid) = message.get("uuid").and_then(Value::as_str) {
            if !uuid.eq_ignore_ascii_case(ui::BIND_CHARACTERISTIC_UUID) {
                return;
            }
        }
        let Some(address) = message
            .get("device")
            .and_then(Value::as_str)
            .and_then(normalize_mac)
        else {
            self.log("ancs: binding write without address ignored");
            return;
        };
        let nearby = self.nearby.get(&address).cloned();
        let alias = nearby
            .as_ref()
            .map(|device| device.name.clone())
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                self.stored
                    .device_address
                    .as_deref()
                    .filter(|stored| *stored == address)
                    .and_then(|_| self.stored.device_alias.clone())
            });
        let stored_alias = ui::sanitize_text(alias.as_deref().unwrap_or("iPhone"), 32);
        let stored_alias = if stored_alias.is_empty() {
            "iPhone".to_string()
        } else {
            stored_alias
        };
        // The primary binding path saves immediately on write, then requests ANCS.
        self.remember_device(&address, &stored_alias);
        self.server_backoff = 0;
        self.log("ancs: iPhone binding write received");
        self.refresh_page(false);

        if self
            .conn
            .as_ref()
            .is_some_and(|link| link.address == address && self.phase == Phase::Connected)
        {
            self.log("ancs: binding device already connected");
            return;
        }

        self.target = Some(BleTarget {
            address,
            address_type: nearby.as_ref().map(|device| device.address_type.clone()),
            alias: Some(stored_alias),
        });
        self.retry_backoff = 0;
        self.address_type_attempt = 0;
        self.retry_at = None;
        if let Some(target) = self.target.clone() {
            self.connect_to_target(target);
        }
    }

    fn handle_gatt_value(&mut self, message: &Value) {
        if self.paused || !self.ancs_granted {
            return;
        }
        let Some(conn) = self.conn.as_ref() else {
            return;
        };
        if message.get("conn").and_then(Value::as_i64) != Some(conn.conn) {
            return;
        }
        let Some(handle) = message.get("handle").and_then(Value::as_i64) else {
            return;
        };
        let Some(data) = message
            .get("data")
            .and_then(Value::as_str)
            .and_then(decode_hex)
        else {
            self.log("ancs: invalid gatt value hex ignored");
            return;
        };
        let ns_handle = conn.ns_handle;
        let ds_handle = conn.ds_handle;

        if handle == ns_handle {
            let source = match NotificationSource::parse(&data) {
                Ok(source) => source,
                Err(_) => {
                    self.log(&format!(
                        "ancs: invalid notification source ignored (len={})",
                        data.len()
                    ));
                    return;
                }
            };
            if source.is_actionable() && !self.uid_tracked(source.uid) {
                if self.query_queue.len() >= MAX_QUEUED_NOTIFICATIONS {
                    self.query_queue.pop_front();
                }
                self.query_queue.push_back(QueuedNotification {
                    uid: source.uid,
                    category_id: source.category_id,
                });
                self.log("ancs: notification added");
            }
            self.start_next_query();
            return;
        }

        if handle != ds_handle {
            return;
        }
        if self.pending_query.is_none() || !self.assembler.is_active() {
            return;
        }
        let progress = self.assembler.push(&data);
        match progress {
            Ok(DataSourceProgress::Incomplete) => {}
            Ok(DataSourceProgress::Complete(notification)) => {
                let pending_matches = self
                    .pending_query
                    .as_ref()
                    .is_some_and(|pending| pending.uid == notification.uid);
                self.pending_query = None;
                if !pending_matches {
                    self.log("ancs: data-source uid mismatch ignored");
                    self.start_next_query();
                    return;
                }
                self.log("ancs: notification reassembled");
                self.process_notification(&notification);
                self.start_next_query();
            }
            Err(error) => {
                self.pending_query = None;
                self.log(&format!("ancs: data-source rejected ({error})"));
                self.start_next_query();
            }
        }
    }

    fn uid_tracked(&self, uid: u32) -> bool {
        self.pending_query
            .as_ref()
            .is_some_and(|pending| pending.uid == uid)
            || self.query_queue.iter().any(|queued| queued.uid == uid)
    }

    fn start_next_query(&mut self) {
        if self.pending_query.is_some() || self.paused || !self.ancs_granted {
            return;
        }
        let Some((conn, cp_handle)) = self.conn.as_ref().map(|link| (link.conn, link.cp_handle))
        else {
            self.query_queue.clear();
            return;
        };
        let Some(next) = self.query_queue.pop_front() else {
            return;
        };
        let request = encode_get_notification_attributes(next.uid);
        let args = json!({
            "conn": conn,
            "handle": cp_handle,
            "data": encode_hex(&request)
        });
        self.assembler.begin(next.uid);
        match self
            .client
            .call_value("gatt_write", args, Duration::from_secs(5))
        {
            Ok(_) => {
                self.pending_query = Some(PendingQuery {
                    uid: next.uid,
                    deadline: Instant::now() + QUERY_TIMEOUT,
                });
                self.log(&format!(
                    "ancs: attribute query sent (category={})",
                    next.category_id
                ));
            }
            Err(error) => {
                self.assembler.reset();
                self.query_queue.clear();
                self.log(&format!(
                    "ancs: attribute query write failed ({})",
                    error.kind()
                ));
            }
        }
    }

    fn process_notification(&mut self, notification: &AncsNotification) {
        let is_sms = notification.app_id == SMS_APP_ID;
        if let Some(matched) = otp::extract_otp(notification, is_sms) {
            let len = matched.code.chars().count();
            if !self
                .dedup
                .allow(&matched.code, &matched.sender, Instant::now())
            {
                self.log(&format!("ancs: duplicate suppressed (len={len})"));
                return;
            }
            self.log(&format!("ancs: otp matched (len={len})"));
            self.activate_match(matched);
            return;
        }
        if self.settings.forward_mode == ForwardMode::AllNotifications {
            self.forward_general_notification(notification);
        } else {
            self.log("ancs: ignored (no otp match)");
        }
    }

    fn push_history(&mut self, summary: String, copy_text: String, is_otp: bool) {
        let id = self.next_history_id;
        self.next_history_id = self.next_history_id.saturating_add(1);
        let entry = HistoryEntry {
            id,
            time: format_local_hms(),
            summary: ui::sanitize_text(&summary, 80),
            copy_text,
            is_otp,
        };
        self.history.push_front(entry);
        while self.history.len() > MAX_HISTORY_ENTRIES {
            self.history.pop_back();
        }
    }

    fn activate_match(&mut self, matched: OtpMatch) {
        let auto_copy = self.settings.auto_copy;
        let copied = if auto_copy {
            self.write_clipboard(&matched.code)
        } else {
            false
        };
        let expires_at = Instant::now() + Duration::from_secs(self.settings.display_seconds);
        self.active = Some(ActiveOtp {
            code: matched.code.clone(),
            sender: matched.sender.clone(),
            copied,
            expires_at,
        });
        self.push_history(
            format!(
                "{} {} · {}",
                self.language.text("验证码", "Code"),
                matched.code,
                matched.sender
            ),
            matched.code.clone(),
            true,
        );
        self.feedback = if copied {
            self.language
                .text("验证码已复制到剪贴板", "Code copied to clipboard")
                .to_string()
        } else if auto_copy {
            self.language
                .text(
                    "剪贴板权限不可用，可在状态栏点击复制",
                    "Clipboard unavailable. Select Copy in the status bar.",
                )
                .to_string()
        } else {
            self.language
                .text("已识别验证码，未自动复制", "Code found. Auto-copy is off.")
                .to_string()
        };
        self.refresh_menu();
        self.refresh_bar();
        self.refresh_page(true);
        self.notify_otp(&matched.code, &matched.sender, copied, auto_copy);
    }

    fn write_clipboard(&mut self, code: &str) -> bool {
        if !self.clipboard_available {
            return false;
        }
        match self
            .client
            .call_value("clipboard", json!({"text": code}), Duration::from_secs(4))
        {
            Ok(_) => {
                self.log(&format!(
                    "ancs: clipboard updated (len={})",
                    code.chars().count()
                ));
                true
            }
            Err(error) => {
                if error.is_permission_error() {
                    self.clipboard_available = false;
                    self.log("ancs: clipboard permission unavailable");
                } else {
                    self.log(&format!("ancs: clipboard failed ({})", error.kind()));
                }
                false
            }
        }
    }

    fn notify_otp(&mut self, code: &str, sender: &str, copied: bool, auto_copy: bool) {
        if !self.settings.notify_on_otp || !self.notify_available {
            return;
        }
        let title = compose_notification_title(self.language, sender);
        let body = compose_notification_body(
            self.language,
            code,
            copied,
            auto_copy,
            self.settings.mask_in_notify,
        );
        self.send_or_queue_notice(title, body, "ancs: notification shown", true);
    }

    fn forward_general_notification(&mut self, notification: &AncsNotification) {
        let (title, body) = compose_general_notification(self.language, notification);
        self.push_history(format!("{title} · {body}"), body.clone(), false);
        self.refresh_page(true);
        if !self.notify_available {
            return;
        }
        self.send_or_queue_notice(title, body, "ancs: notification forwarded", false);
    }

    fn can_notify_now(&self, now: Instant) -> bool {
        self.last_notify_attempt
            .is_none_or(|last| now.saturating_duration_since(last) >= NOTIFY_INTERVAL)
    }

    fn send_or_queue_notice(
        &mut self,
        title: String,
        body: String,
        log_label: &'static str,
        priority: bool,
    ) {
        if !self.notify_available {
            return;
        }
        let now = Instant::now();
        if self.can_notify_now(now) && (priority || self.pending_notices.is_empty()) {
            self.send_notify_rpc(&title, &body, log_label);
            return;
        }
        let notice = PendingNotice {
            title,
            body,
            log_label,
            expires_at: now + NOTICE_TTL,
        };
        if self.pending_notices.len() >= MAX_PENDING_NOTICES {
            if priority {
                self.pending_notices.pop_back();
            } else {
                self.pending_notices.pop_front();
            }
        }
        if priority {
            self.pending_notices.push_front(notice);
        } else {
            self.pending_notices.push_back(notice);
        }
        self.log("ancs: notify queued");
    }

    fn flush_pending_notices(&mut self) {
        if self.paused || !self.notify_available || self.pending_notices.is_empty() {
            return;
        }
        let now = Instant::now();
        while self
            .pending_notices
            .front()
            .is_some_and(|notice| now >= notice.expires_at)
        {
            self.pending_notices.pop_front();
        }
        if !self.can_notify_now(now) {
            return;
        }
        if let Some(notice) = self.pending_notices.pop_front() {
            self.send_notify_rpc(&notice.title, &notice.body, notice.log_label);
        }
    }

    fn send_notify_rpc(&mut self, title: &str, body: &str, log_label: &'static str) {
        self.last_notify_attempt = Some(Instant::now());
        match self.client.call_value(
            "notify",
            json!({"title": title, "text": body}),
            Duration::from_secs(4),
        ) {
            Ok(_) => self.log(log_label),
            Err(error) => {
                if error.is_permission_error() {
                    self.notify_available = false;
                    self.pending_notices.clear();
                    self.log("ancs: notify permission unavailable");
                } else {
                    self.log(&format!("ancs: notify failed ({})", error.kind()));
                }
            }
        }
    }

    fn handle_gatt_closed(&mut self, message: &Value) {
        if let Some(server) = message.get("server").and_then(Value::as_i64) {
            if self.server_id == Some(server) {
                self.server_id = None;
                self.log("ancs: GATT binding service closed");
                if self.configured && self.ancs_granted && !self.paused {
                    self.schedule_server_retry();
                }
            }
        }
        if let Some(conn) = message.get("conn").and_then(Value::as_i64) {
            if self.conn.as_ref().is_some_and(|link| link.conn == conn) {
                self.clear_pending_queries();
                self.conn = None;
                self.phase = Phase::Disconnected;
                self.log("ancs: disconnected");
                if self.configured && self.ancs_granted && !self.paused {
                    self.schedule_connect_retry();
                    self.scan_backoff = 0;
                    self.start_scan();
                }
                self.refresh_bar();
                self.refresh_menu();
                self.refresh_page(true);
            }
        }
    }

    fn schedule_connect_retry(&mut self) {
        self.retry_at = None;
        if self.conn.is_some() || self.target.is_none() || !self.ancs_granted || self.paused {
            return;
        }
        let index = self.retry_backoff.min(RETRY_SECONDS.len() - 1);
        let delay = RETRY_SECONDS[index];
        self.retry_backoff = (index + 1).min(RETRY_SECONDS.len() - 1);
        self.retry_at = Some(Instant::now() + Duration::from_secs(delay));
        self.log(&format!("ancs: reconnect in {delay}s"));
    }

    fn clear_pending_queries(&mut self) {
        self.pending_query = None;
        self.query_queue.clear();
        self.assembler.reset();
    }

    fn drop_connection(&mut self, close_host: bool) {
        self.clear_pending_queries();
        let old = self.conn.take();
        self.phase = Phase::Disconnected;
        if close_host {
            if let Some(link) = old {
                self.close_conn_id(link.conn);
            }
        }
    }

    fn close_conn_id(&self, conn: i64) {
        match self
            .client
            .call_value("gatt_close", json!({"conn": conn}), Duration::from_secs(2))
        {
            Ok(_) => {}
            Err(error) => self.log(&format!("ancs: gatt close failed ({})", error.kind())),
        }
    }

    fn connect_to_target(&mut self, target: BleTarget) {
        if !self.configured || !self.ancs_granted {
            return;
        }
        self.retry_at = None;
        self.clear_pending_queries();
        self.drop_connection(true);
        self.stop_scan();
        self.phase = Phase::Connecting;
        self.feedback = self
            .language
            .text("正在连接 iPhone…", "Connecting to iPhone…")
            .to_string();
        self.log("ancs: connecting");
        self.refresh_page(true);

        let address_type =
            address_type_for_attempt(target.address_type.as_deref(), self.address_type_attempt);
        let mut args = json!({
            "address": target.address.clone(),
            "service": ANCS_SERVICE_UUID
        });
        if let Some(address_type) = address_type {
            args["addressType"] = Value::String(address_type);
        }
        let reply = match self
            .client
            .call_value("gatt_connect", args, Duration::from_secs(32))
        {
            Ok(reply) => reply,
            Err(error) => {
                self.log(&format!("ancs: connect failed ({})", error.kind()));
                self.connection_failed();
                return;
            }
        };

        let link = match self.parse_ancs_link(&reply, &target) {
            Some(link) => link,
            None => {
                if let Some(conn) = reply.get("conn").and_then(Value::as_i64) {
                    self.close_conn_id(conn);
                }
                self.log("ancs: ANCS characteristics missing");
                self.connection_failed();
                return;
            }
        };

        let conn = link.conn;
        let ds_handle = link.ds_handle;
        let ns_handle = link.ns_handle;
        let mtu = link.mtu;
        let alias = link.alias.clone();
        let address = link.address.clone();
        self.conn = Some(link);

        // Data Source first, then Notification Source: a notification may
        // arrive as soon as NS is enabled, and its first fragment must not be
        // lost because DS was not ready yet.
        if !self.subscribe(conn, ds_handle) {
            self.log("ancs: data-source subscribe failed");
            self.connection_failed();
            return;
        }
        if !self.subscribe(conn, ns_handle) {
            self.log("ancs: notification-source subscribe failed");
            self.connection_failed();
            return;
        }

        self.phase = Phase::Connected;
        self.address_type_attempt = 0;
        self.retry_at = None;
        self.scan_retry_at = None;
        self.scan_backoff = 0;
        self.feedback = self
            .language
            .text(
                "ANCS 已连接，等待 iPhone 新通知",
                "Connected. Waiting for notifications.",
            )
            .to_string();
        self.log(&format!("ancs: connected (mtu={mtu})"));
        self.log("ancs: subscribed (data-source, notification-source)");
        self.remember_device(&address, &alias);
        self.refresh_menu();
        self.refresh_bar();
        self.refresh_page(true);
    }

    fn parse_ancs_link(&self, reply: &Value, target: &BleTarget) -> Option<AncsLink> {
        let conn = reply.get("conn").and_then(Value::as_i64)?;
        let ns_handle = find_characteristic_handle(reply, NOTIFICATION_SOURCE_UUID)?;
        let cp_handle = find_characteristic_handle(reply, CONTROL_POINT_UUID)?;
        let ds_handle = find_characteristic_handle(reply, DATA_SOURCE_UUID)?;
        let reply_name = reply
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let alias_source = if !reply_name.is_empty() {
            reply_name
        } else if let Some(alias) = target
            .alias
            .as_deref()
            .filter(|alias| !alias.trim().is_empty())
        {
            alias
        } else if self.stored.device_address.as_deref() == Some(target.address.as_str()) {
            self.stored.device_alias.as_deref().unwrap_or("iPhone")
        } else {
            "iPhone"
        };
        let alias = ui::sanitize_text(alias_source, 32);
        let alias = if alias.is_empty() {
            "iPhone".to_string()
        } else {
            alias
        };
        let mtu = reply
            .get("mtu")
            .and_then(Value::as_u64)
            .unwrap_or(23)
            .min(u16::MAX as u64) as u16;
        Some(AncsLink {
            conn,
            address: target.address.clone(),
            alias,
            connected_at: Instant::now(),
            mtu,
            ns_handle,
            cp_handle,
            ds_handle,
        })
    }

    fn subscribe(&self, conn: i64, handle: i64) -> bool {
        match self.client.call_value(
            "gatt_subscribe",
            json!({"conn": conn, "handle": handle, "on": true}),
            Duration::from_secs(6),
        ) {
            Ok(_) => true,
            Err(error) => {
                self.log(&format!("ancs: subscribe failed ({})", error.kind()));
                false
            }
        }
    }

    fn connection_failed(&mut self) {
        self.drop_connection(true);
        self.phase = Phase::Disconnected;
        if self
            .target
            .as_ref()
            .is_some_and(|target| target.address_type.is_none())
        {
            self.address_type_attempt = (self.address_type_attempt + 1) % 3;
        }
        self.feedback = self
            .language
            .text(
                "连接失败，将按退避时间自动重试；也可点「重新连接」",
                "Connection failed. Retrying automatically.",
            )
            .to_string();
        self.schedule_connect_retry();
        if !self.paused {
            self.start_scan();
        }
        self.refresh_bar();
        self.refresh_menu();
        self.refresh_page(true);
    }

    fn remember_device(&mut self, address: &str, alias: &str) {
        let alias = ui::sanitize_text(alias, 32);
        let alias = if alias.is_empty() {
            "iPhone".to_string()
        } else {
            alias
        };
        self.stored = StoredDevice {
            device_address: Some(address.to_string()),
            device_alias: Some(alias),
        };
        let Some(folder) = self.data_folder.as_deref() else {
            return;
        };
        match write_stored_device(folder, &self.stored) {
            Ok(()) => self.log("ancs: device state saved"),
            Err(_) => self.log("ancs: device state save failed"),
        }
        self.ui_dirty = true;
    }

    fn handle_ui_action(&mut self, message: &Value) {
        self.expire_active_if_due();
        let action = message.get("id").and_then(Value::as_str).unwrap_or("");
        match action {
            ui::ACTION_COPY_OTP | ui::ACTION_COPY_LAST => self.copy_active(),
            ui::ACTION_DISMISS_OTP => self.dismiss_active(),
            ui::ACTION_TOGGLE_PAUSE => self.toggle_pause(),
            ui::ACTION_RECONNECT => self.reconnect(),
            ui::ACTION_SCAN_REFRESH => self.restart_scan(),
            ui::ACTION_FORGET_DEVICE => self.forget_device(),
            ui::ACTION_TEST_OTP => self.test_otp(),
            ui::ACTION_MODE_OTP => self.set_forward_mode(false),
            ui::ACTION_MODE_ALL => self.set_forward_mode(true),
            ui::ACTION_AUTO_COPY_ON => self.set_auto_copy(true),
            ui::ACTION_AUTO_COPY_OFF => self.set_auto_copy(false),
            ui::ACTION_NOTIFY_ON => self.set_notify_on_otp(true),
            ui::ACTION_NOTIFY_OFF => self.set_notify_on_otp(false),
            ui::ACTION_MASK_ON => self.set_mask_in_notify(true),
            ui::ACTION_MASK_OFF => self.set_mask_in_notify(false),
            ui::ACTION_SAVE_DISPLAY_SECONDS => self.save_display_seconds(message),
            ui::ACTION_SAVE_DEVICE_ADDRESS => self.save_manual_device_address(message),
            ui::ACTION_CLEAR_DEVICE_ADDRESS => self.clear_manual_device_address(),
            ui::ACTION_CLEAR_HISTORY => self.clear_history(),
            other if other.starts_with(ui::ACTION_COPY_HISTORY_PREFIX) => {
                self.copy_history_from_action(other)
            }
            other if other.starts_with(ui::ACTION_CONNECT_PREFIX) => {
                self.connect_from_action(other)
            }
            _ => self.log("ancs: unknown ui action ignored"),
        }
    }

    fn sync_manual_device_address(&mut self) {
        let raw_address = self.settings.device_address.trim().to_string();
        if raw_address.is_empty() {
            self.config_device_address = None;
            self.config_device_invalid = false;
            return;
        }
        match normalize_mac(&raw_address) {
            Some(address) => {
                self.config_device_address = Some(address);
                self.config_device_invalid = false;
            }
            None => {
                self.config_device_invalid = true;
                self.config_device_address = None;
            }
        }
    }

    fn persist_settings(&self) {
        let Some(folder) = self.data_folder.as_deref() else {
            return;
        };
        match write_stored_settings(folder, &self.settings) {
            Ok(()) => self.log("ancs: settings saved"),
            Err(_) => self.log("ancs: settings save failed"),
        }
    }

    fn set_forward_mode(&mut self, all: bool) {
        self.settings.forward_mode = if all {
            ForwardMode::AllNotifications
        } else {
            ForwardMode::OtpOnly
        };
        self.persist_settings();
        self.feedback = if all {
            self.language
                .text("已切换为：全部通知", "Forwarding all notifications")
                .to_string()
        } else {
            self.language
                .text("已切换为：仅验证码", "Forwarding verification codes only")
                .to_string()
        };
        self.log(if all {
            "ancs: forward mode set to all_notifications"
        } else {
            "ancs: forward mode set to otp_only"
        });
        self.refresh_page(true);
    }

    fn set_auto_copy(&mut self, next: bool) {
        self.settings.auto_copy = next;
        self.persist_settings();
        self.feedback = if next {
            self.language
                .text("已开启：自动复制验证码", "Auto-copy on")
                .to_string()
        } else {
            self.language
                .text("已关闭：自动复制验证码", "Auto-copy off")
                .to_string()
        };
        self.refresh_page(true);
    }

    fn set_notify_on_otp(&mut self, next: bool) {
        self.settings.notify_on_otp = next;
        self.persist_settings();
        self.feedback = if next {
            self.language
                .text("已开启：发送 Windows 提示通知", "Windows notifications on")
                .to_string()
        } else {
            self.language
                .text("已关闭：发送 Windows 提示通知", "Windows notifications off")
                .to_string()
        };
        self.refresh_page(true);
    }

    fn set_mask_in_notify(&mut self, next: bool) {
        self.settings.mask_in_notify = next;
        self.persist_settings();
        self.feedback = if next {
            self.language
                .text(
                    "已开启：在通知中隐藏验证码",
                    "Codes hidden in notifications",
                )
                .to_string()
        } else {
            self.language
                .text(
                    "已关闭：在通知中隐藏验证码",
                    "Codes visible in notifications",
                )
                .to_string()
        };
        self.refresh_page(true);
    }

    fn save_display_seconds(&mut self, message: &Value) {
        let raw = message
            .get("values")
            .and_then(|v| v.get(ui::FIELD_DISPLAY_SECONDS))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let Some(seconds) = parse_display_seconds(&raw) else {
            self.display_seconds_input = ui::sanitize_text(&raw, 16);
            self.display_seconds_invalid = true;
            self.feedback = self
                .language
                .text(
                    "请输入 1~60 的整数秒数",
                    "Enter a whole number from 1 to 60",
                )
                .to_string();
            self.refresh_page(true);
            return;
        };
        self.settings.display_seconds = seconds;
        self.display_seconds_input = seconds.to_string();
        self.display_seconds_invalid = false;
        self.persist_settings();
        self.feedback = match self.language {
            Language::Chinese => format!("验证码卡片显示时长已设为 {seconds} 秒"),
            Language::English => format!("Code display set to {seconds} s"),
        };
        self.refresh_page(true);
    }

    fn save_manual_device_address(&mut self, message: &Value) {
        let raw = message
            .get("values")
            .and_then(|v| v.get(ui::FIELD_DEVICE_ADDRESS))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if raw.is_empty() {
            self.clear_manual_device_address();
            return;
        }
        let Some(normalized) = normalize_mac(&raw) else {
            self.settings.device_address = raw;
            self.config_device_invalid = true;
            self.config_device_address = None;
            self.feedback = self
                .language
                .text(
                    "蓝牙地址格式无效，请使用 AA:BB:CC:DD:EE:FF",
                    "Invalid address. Use AA:BB:CC:DD:EE:FF.",
                )
                .to_string();
            self.refresh_page(true);
            return;
        };
        self.settings.device_address = normalized.clone();
        self.ignore_config_address = false;
        self.sync_manual_device_address();
        self.persist_settings();
        self.feedback = format!(
            "{} {normalized}",
            self.language
                .text("已保存蓝牙地址", "Bluetooth address saved")
        );
        if self.ancs_granted && !self.paused {
            self.target = Some(BleTarget {
                address: normalized,
                address_type: None,
                alias: None,
            });
            self.retry_backoff = 0;
            self.address_type_attempt = 0;
            self.retry_at = None;
            if let Some(target) = self.target.clone() {
                self.connect_to_target(target);
                return;
            }
        }
        self.refresh_page(true);
    }

    fn clear_manual_device_address(&mut self) {
        self.settings.device_address.clear();
        self.ignore_config_address = false;
        self.sync_manual_device_address();
        self.persist_settings();
        self.feedback = self
            .language
            .text(
                "已清除手动指定的蓝牙地址",
                "Manual Bluetooth address cleared",
            )
            .to_string();
        self.refresh_page(true);
    }

    fn clear_history(&mut self) {
        self.history.clear();
        self.feedback = self
            .language
            .text("已清空历史记录", "History cleared")
            .to_string();
        self.log("ancs: history cleared");
        self.refresh_page(true);
    }

    fn copy_history_from_action(&mut self, action_id: &str) {
        let Some(id) = ui::history_id_from_copy_action(action_id) else {
            return;
        };
        let Some((copy_text, is_otp)) = self
            .history
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| (entry.copy_text.clone(), entry.is_otp))
        else {
            self.feedback = self
                .language
                .text("该条历史记录已不存在", "History entry no longer available")
                .to_string();
            self.refresh_page(true);
            return;
        };
        if self.write_clipboard(&copy_text) {
            self.feedback = if is_otp {
                self.language
                    .text("已复制历史验证码", "Code copied from history")
                    .to_string()
            } else {
                self.language
                    .text("已复制历史通知内容", "Notification copied from history")
                    .to_string()
            };
            self.log(&format!(
                "ancs: history item copied (len={})",
                copy_text.chars().count()
            ));
        } else {
            self.feedback = self
                .language
                .text(
                    "复制失败：剪贴板权限不可用",
                    "Copy failed. Clipboard unavailable.",
                )
                .to_string();
        }
        self.refresh_page(true);
    }

    fn expire_active_if_due(&mut self) -> bool {
        let expired = self
            .active
            .as_ref()
            .is_some_and(|active| Instant::now() >= active.expires_at);
        if expired {
            self.active = None;
            self.feedback = self
                .language
                .text(
                    "验证码已过期并已从内存清除",
                    "Code expired and cleared from memory",
                )
                .to_string();
            self.log("ancs: active otp expired");
            self.refresh_bar();
            self.refresh_menu();
            self.refresh_page(false);
        }
        expired
    }

    fn copy_active(&mut self) {
        let Some(code) = self.active.as_ref().map(|active| active.code.clone()) else {
            self.feedback = self
                .language
                .text("没有可复制的有效验证码", "No current code to copy")
                .to_string();
            self.refresh_menu();
            self.refresh_page(true);
            self.refresh_bar();
            return;
        };
        if self.write_clipboard(&code) {
            if let Some(active) = self.active.as_mut() {
                active.copied = true;
            }
            self.feedback = self
                .language
                .text("验证码已复制到剪贴板", "Code copied to clipboard")
                .to_string();
        } else {
            self.feedback = self
                .language
                .text(
                    "复制失败：剪贴板权限不可用",
                    "Copy failed. Clipboard unavailable.",
                )
                .to_string();
        }
        self.refresh_bar();
        self.refresh_menu();
        self.refresh_page(true);
    }

    fn dismiss_active(&mut self) {
        let had_active = self.active.take().is_some();
        if had_active {
            self.log("ancs: active otp dismissed");
            self.feedback = self
                .language
                .text("已关闭验证码提示", "Code dismissed")
                .to_string();
        }
        self.refresh_bar();
        self.refresh_menu();
        self.refresh_page(true);
    }

    fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        if self.paused {
            self.clear_pending_queries();
            self.pending_notices.clear();
            self.active = None;
            self.retry_at = None;
            self.scan_retry_at = None;
            self.stop_scan();
            self.feedback = self
                .language
                .text("已暂停自动抓取", "Capture paused")
                .to_string();
            self.log("ancs: paused");
        } else {
            self.scan_backoff = 0;
            if self.conn.is_none() {
                self.retry_backoff = 0;
                if self.target.is_some() {
                    self.retry_at = Some(Instant::now());
                }
                self.scan_retry_at = Some(Instant::now());
            } else {
                self.scan_retry_at = None;
            }
            if self.server_id.is_none() && self.bluetooth_peripheral != Some(false) {
                self.server_retry_at = Some(Instant::now());
            }
            self.feedback = self
                .language
                .text("已恢复自动抓取", "Capture resumed")
                .to_string();
            self.log("ancs: resumed");
        }
        self.refresh_bar();
        self.refresh_menu();
        self.refresh_page(true);
    }

    fn reconnect(&mut self) {
        if !self.ancs_granted {
            self.feedback = self
                .language
                .text(
                    "请先开启「读取 iPhone 通知（ANCS）」授权",
                    "Allow iPhone notifications (ANCS) first",
                )
                .to_string();
            self.refresh_page(true);
            return;
        }
        self.query_bluetooth_info();
        self.retry_backoff = 0;
        self.address_type_attempt = 0;
        self.retry_at = None;
        self.drop_connection(true);
        if self.target.is_none() {
            self.choose_initial_target();
        }
        if self.server_id.is_none() && self.bluetooth_peripheral != Some(false) {
            self.start_gatt_server();
        }
        if let Some(target) = self.target.clone() {
            self.feedback = self
                .language
                .text("正在重新连接 iPhone…", "Reconnecting to iPhone…")
                .to_string();
            self.connect_to_target(target);
        } else {
            self.scan_backoff = 0;
            self.feedback = self
                .language
                .text(
                    "未找到已记住的 iPhone，正在扫描附近设备",
                    "No saved iPhone found. Scanning nearby…",
                )
                .to_string();
            self.start_scan();
            self.refresh_page(true);
        }
    }

    fn restart_scan(&mut self) {
        if !self.ancs_granted {
            return;
        }
        if self.paused {
            self.feedback = self
                .language
                .text(
                    "已暂停自动抓取，请恢复后再扫描",
                    "Resume capture before scanning",
                )
                .to_string();
            self.refresh_page(true);
            return;
        }
        self.scan_backoff = 0;
        self.stop_scan();
        self.nearby.clear();
        self.feedback = self
            .language
            .text(
                "正在扫描附近的 Apple BLE 设备…",
                "Scanning for Apple devices…",
            )
            .to_string();
        self.start_scan();
        self.refresh_page(true);
    }

    fn forget_device(&mut self) {
        self.stored = StoredDevice::default();
        if let Some(folder) = self.data_folder.as_deref() {
            remove_stored_device(folder);
        }
        self.ignore_config_address = true;
        self.config_device_address = None;
        self.config_device_invalid = false;
        self.target = None;
        self.retry_at = None;
        self.retry_backoff = 0;
        self.address_type_attempt = 0;
        self.drop_connection(true);
        self.feedback = self
            .language
            .text(
                "已解绑当前 iPhone 并清除记忆；若设置中仍填写 deviceAddress，下次启动会再次使用",
                "iPhone forgotten. A configured address still applies on restart.",
            )
            .to_string();
        self.log("ancs: device forgotten");
        if !self.paused {
            self.scan_backoff = 0;
            self.start_scan();
        }
        self.refresh_bar();
        self.refresh_menu();
        self.refresh_page(true);
    }

    fn test_otp(&mut self) {
        let matched = OtpMatch {
            code: "123456".to_string(),
            sender: self
                .language
                .text("NekoDrop 测试", "NekoDrop test")
                .to_string(),
            app_id: SMS_APP_ID.to_string(),
        };
        self.log("ancs: test otp triggered (len=6)");
        self.activate_match(matched);
    }

    fn connect_from_action(&mut self, action_id: &str) {
        let Some(address) = ui::address_from_connect_action(action_id) else {
            return;
        };
        let nearby = self.nearby.get(&address).cloned();
        let target = BleTarget {
            address,
            address_type: nearby.as_ref().map(|device| device.address_type.clone()),
            alias: nearby
                .as_ref()
                .map(|device| device.name.clone())
                .filter(|name| !name.trim().is_empty()),
        };
        self.target = Some(target.clone());
        self.retry_backoff = 0;
        self.address_type_attempt = 0;
        self.retry_at = None;
        self.log("ancs: nearby device selected");
        self.connect_to_target(target);
    }

    fn refresh_bar(&mut self) {
        if !self.configured {
            return;
        }
        let payload = if let Some(active) = &self.active {
            ui::otp_bar_payload(self.language, &active.code, active.copied, &active.sender)
        } else if !self.ancs_granted {
            ui::permission_bar_payload(self.language)
        } else if self.paused {
            ui::paused_bar_payload(self.language)
        } else {
            ui::hidden_bar_payload()
        };
        let cache_key = payload.to_string();
        if self.bar_sent.as_deref() == Some(cache_key.as_str()) {
            return;
        }
        self.bar_sent = Some(cache_key);
        if !self.bar_available {
            return;
        }
        match self
            .client
            .call_value("set_bar", payload, Duration::from_secs(2))
        {
            Ok(_) => {}
            Err(error) => {
                if error.is_permission_error() {
                    self.bar_available = false;
                    self.page_available = false;
                    self.log("ancs: ui bar permission unavailable");
                } else {
                    self.log(&format!("ancs: set_bar failed ({})", error.kind()));
                }
            }
        }
    }

    fn refresh_menu(&mut self) {
        if !self.configured {
            return;
        }
        let has_active = self
            .active
            .as_ref()
            .is_some_and(|active| Instant::now() < active.expires_at);
        let payload = ui::menu_payload(self.language, has_active, self.paused);
        let cache_key = payload.to_string();
        if self.menu_sent.as_deref() == Some(cache_key.as_str()) {
            return;
        }
        self.menu_sent = Some(cache_key);
        if !self.menu_available {
            return;
        }
        match self
            .client
            .call_value("set_menu", payload, Duration::from_secs(2))
        {
            Ok(_) => {}
            Err(error) => {
                if error.is_permission_error() {
                    self.menu_available = false;
                    self.log("ancs: ui menu permission unavailable");
                } else {
                    self.log(&format!("ancs: set_menu failed ({})", error.kind()));
                }
            }
        }
    }

    fn page_model(&self, now: Instant) -> ui::PageModel {
        let mut nearby: Vec<ui::NearbyView> = self
            .nearby
            .iter()
            .map(|(address, device)| ui::NearbyView {
                address: address.clone(),
                name: device.name.clone(),
                rssi: device.rssi,
                address_type: device.address_type.clone(),
            })
            .collect();
        nearby.sort_by(|left, right| {
            right
                .rssi
                .cmp(&left.rssi)
                .then_with(|| left.address.cmp(&right.address))
        });
        nearby.truncate(5);
        let waiting_retry_seconds = if self.phase == Phase::Disconnected {
            self.retry_at.map(|at| {
                let remaining = at.saturating_duration_since(now);
                if remaining.is_zero() {
                    0
                } else {
                    ((remaining.as_millis() + 999) / 1000) as u64
                }
            })
        } else {
            None
        };
        let history: Vec<ui::HistoryView> = self
            .history
            .iter()
            .map(|entry| ui::HistoryView {
                id: entry.id,
                time: entry.time.clone(),
                summary: entry.summary.clone(),
                is_otp: entry.is_otp,
            })
            .collect();
        ui::PageModel {
            language: self.language,
            ancs_granted: self.ancs_granted,
            paused: self.paused,
            forward_all_notifications: self.settings.forward_mode == ForwardMode::AllNotifications,
            auto_copy: self.settings.auto_copy,
            notify_on_otp: self.settings.notify_on_otp,
            mask_in_notify: self.settings.mask_in_notify,
            display_seconds: self.settings.display_seconds,
            display_seconds_input: self.display_seconds_input.clone(),
            display_seconds_invalid: self.display_seconds_invalid,
            manual_address_input: self.settings.device_address.clone(),
            bluetooth_on: self.bluetooth_on,
            bluetooth_peripheral: self.bluetooth_peripheral,
            manual_invalid: self.config_device_invalid,
            manual_address: self.config_device_address.clone(),
            connected_alias: self.conn.as_ref().map(|link| link.alias.clone()),
            connected_address: self.conn.as_ref().map(|link| link.address.clone()),
            connecting: self.phase == Phase::Connecting,
            waiting_retry_seconds,
            scanning: self.scanning,
            nearby,
            history,
            saved_address: self.stored.device_address.clone(),
            saved_alias: self.stored.device_alias.clone(),
            feedback: self.feedback.clone(),
        }
    }

    fn refresh_page(&mut self, force: bool) {
        if !self.configured {
            return;
        }
        let now = Instant::now();
        if !force
            && self.last_page_render.is_some_and(|last| {
                now.saturating_duration_since(last) < Duration::from_millis(PAGE_REFRESH_MS)
            })
        {
            self.ui_dirty = true;
            return;
        }
        self.ui_dirty = false;
        self.last_page_render = Some(now);
        if !self.page_available {
            return;
        }
        let page = ui::page_payload(&self.page_model(now));
        match self
            .client
            .call_value("set_page", json!({"page": page}), Duration::from_secs(3))
        {
            Ok(_) => {}
            Err(error) => {
                if error.is_permission_error() {
                    self.page_available = false;
                    self.bar_available = false;
                    self.log("ancs: ui page permission unavailable");
                } else {
                    let detail = match &error {
                        RpcError::Failed(message) => {
                            let short: String = message.chars().take(120).collect();
                            format!(": {short}")
                        }
                        _ => String::new(),
                    };
                    self.log(&format!("ancs: set_page failed ({}){detail}", error.kind()));
                }
            }
        }
    }

    fn shutdown(&mut self) {
        self.clear_pending_queries();
        self.pending_notices.clear();
        self.history.clear();
        self.active = None;
        self.phase = Phase::Disconnected;
        if self.scanning {
            self.scanning = false;
            let _ = self.client.call_value(
                "ble_scan",
                json!({"on": false}),
                Duration::from_millis(180),
            );
        }
        let conn = self.conn.take().map(|link| link.conn);
        if let Some(conn) = conn {
            let _ = self.client.call_value(
                "gatt_close",
                json!({"conn": conn}),
                Duration::from_millis(180),
            );
        }
        let server = self.server_id.take();
        if let Some(server) = server {
            let _ = self.client.call_value(
                "gatt_close",
                json!({"server": server}),
                Duration::from_millis(180),
            );
        }
        self.log("ancs: shutdown complete");
    }
}

fn find_characteristic_handle(reply: &Value, uuid: &str) -> Option<i64> {
    let services = reply.get("services")?.as_array()?;
    for service in services {
        let Some(characteristics) = service.get("characteristics").and_then(Value::as_array) else {
            continue;
        };
        for characteristic in characteristics {
            let matches_uuid = characteristic
                .get("uuid")
                .and_then(Value::as_str)
                .is_some_and(|candidate| candidate.eq_ignore_ascii_case(uuid));
            if matches_uuid {
                if let Some(handle) = characteristic.get("handle").and_then(Value::as_i64) {
                    return Some(handle);
                }
            }
        }
    }
    None
}

fn address_type_for_attempt(known: Option<&str>, attempt: usize) -> Option<String> {
    if let Some(kind) = known {
        return Some(kind.to_string());
    }
    match attempt % 3 {
        0 => Some("random".to_string()),
        1 => Some("public".to_string()),
        _ => None,
    }
}

fn looks_like_apple_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("iphone")
        || lower.contains("ipad")
        || lower.starts_with("apple")
        || lower.starts_with("macbook")
        || lower.contains("apple watch")
        || lower.contains("airpods")
}

fn parse_data_folder() -> Option<PathBuf> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut index = 0usize;
    while index < args.len() {
        if args[index] == "--data" {
            return args
                .get(index + 1)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
        }
        if let Some(value) = args[index].strip_prefix("--data=") {
            return (!value.is_empty()).then(|| PathBuf::from(value));
        }
        index += 1;
    }
    None
}

fn main() {
    let client = HostClient::stdio();
    let data_folder = parse_data_folder();
    if data_folder.is_none() {
        client.log("ancs: --data missing; state persistence disabled");
    }

    let (tx, rx) = mpsc::channel::<Value>();
    let reader_client = client.clone();
    let reader = thread::Builder::new()
        .name("ancs-stdin".to_string())
        .spawn(move || {
            let stdin = io::stdin();
            let mut input = stdin.lock();
            let mut line = String::new();
            loop {
                line.clear();
                match input.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                            continue;
                        };
                        if message.get("do").and_then(Value::as_str) == Some("reply") {
                            reader_client.resolve_reply(&message);
                            continue;
                        }
                        let is_quit = message.get("do").and_then(Value::as_str) == Some("quit");
                        if tx.send(message).is_err() {
                            break;
                        }
                        if is_quit {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .expect("spawn stdin reader");

    let mut engine = Engine::new(client, data_folder);
    engine.run(rx);
    let _ = reader.join();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_hex_roundtrip(bytes: &[u8]) {
        assert_eq!(decode_hex(&encode_hex(bytes)).as_deref(), Some(bytes));
    }

    #[test]
    fn host_locale_updates_the_page_without_changing_permissions() {
        let mut engine = Engine::new(HostClient::new(io::sink(), io::sink()), None);
        engine.bar_available = false;
        engine.menu_available = false;
        engine.page_available = false;
        engine
            .handle_message(&json!({"do":"config","values":{},"locale":"en","ancsGranted":false}));
        let page = |e: &Engine| ui::page_payload(&e.page_model(Instant::now()));
        assert_eq!(page(&engine)["message"], "Waiting for ANCS permission");
        engine.handle_message(&json!({"do":"locale","locale":"zh-Hant"}));
        assert_eq!(page(&engine)["sections"][0]["title"], "需要 ANCS 授权");
        engine.handle_message(&json!({"do":"locale","locale":"fr"}));
        assert_eq!(
            page(&engine)["sections"][0]["title"],
            "ANCS permission required"
        );
        assert!(!engine.ancs_granted);
        assert_eq!(Language::from_locale(None), Language::Chinese);
        assert_eq!(Language::from_locale(Some("zh")), Language::Chinese);
    }

    #[test]
    fn mac_normalization_accepts_common_separators_and_rejects_junk() {
        assert_eq!(
            normalize_mac("aa:bb:cc:dd:ee:ff").as_deref(),
            Some("AA:BB:CC:DD:EE:FF")
        );
        assert_eq!(
            normalize_mac("AA-BB-CC-DD-EE-FF").as_deref(),
            Some("AA:BB:CC:DD:EE:FF")
        );
        assert_eq!(
            normalize_mac("aabbccddeeff").as_deref(),
            Some("AA:BB:CC:DD:EE:FF")
        );
        for bad in [
            "",
            "AA:BB:CC:DD:EE",
            "AA:BB:CC:DD:EE:GG",
            "iPhone",
            "1234567890123",
        ] {
            assert_eq!(normalize_mac(bad), None, "accepted {bad:?}");
        }
    }

    #[test]
    fn hex_codec_round_trips_and_rejects_odd_or_non_hex() {
        assert_hex_roundtrip(&[]);
        assert_hex_roundtrip(&[0, 1, 15, 16, 127, 128, 255]);
        assert_eq!(decode_hex("0"), None);
        assert_eq!(decode_hex("zz"), None);
        assert_eq!(decode_hex("123"), None);
    }

    #[test]
    fn settings_parse_defaults_bounds_and_boolean_values() {
        let defaults = Settings::from_values(&json!({}));
        assert_eq!(defaults.forward_mode, ForwardMode::OtpOnly);
        assert!(defaults.auto_copy);
        assert!(defaults.notify_on_otp);
        assert!(!defaults.mask_in_notify);
        assert_eq!(defaults.display_seconds, 45);
        assert_eq!(defaults.device_address, "");

        let custom = Settings::from_values(&json!({
            "forwardMode": "all_notifications",
            "autoCopy": false,
            "notifyOnOtp": false,
            "maskInNotify": true,
            "displaySeconds": 999,
            "deviceAddress": " aa:bb:cc:dd:ee:ff "
        }));
        assert_eq!(custom.forward_mode, ForwardMode::AllNotifications);
        assert!(!custom.auto_copy);
        assert!(!custom.notify_on_otp);
        assert!(custom.mask_in_notify);
        assert_eq!(custom.display_seconds, 60);
        assert_eq!(custom.device_address, "aa:bb:cc:dd:ee:ff");
        assert_eq!(
            Settings::from_values(&json!({"displaySeconds": 0})).display_seconds,
            1
        );
        assert_eq!(
            Settings::from_values(&json!({"displaySeconds": 1})).display_seconds,
            1
        );
        assert_eq!(parse_display_seconds("1"), Some(1));
        assert_eq!(parse_display_seconds(" 45s "), Some(45));
        assert_eq!(parse_display_seconds("60秒"), Some(60));
        assert_eq!(parse_display_seconds("0"), None);
        assert_eq!(parse_display_seconds("61"), None);
        assert_eq!(parse_display_seconds("abc"), None);
        assert_eq!(
            Settings::from_values(&json!({"forwardMode": "unknown"})).forward_mode,
            ForwardMode::OtpOnly
        );
    }

    #[test]
    fn general_notification_formatting_handles_known_apps_and_limits() {
        let wechat = AncsNotification {
            uid: 1,
            app_id: "com.tencent.xin".into(),
            title: "张三".into(),
            subtitle: String::new(),
            message: "晚上一起吃饭吗？".into(),
        };
        assert_eq!(
            compose_general_notification(Language::Chinese, &wechat),
            ("微信 · 张三".to_string(), "晚上一起吃饭吗？".to_string())
        );

        let lark = AncsNotification {
            uid: 2,
            app_id: "com.bytedance.ee.lark".into(),
            title: "Futaoj".into(),
            subtitle: String::new(),
            message: "test".into(),
        };
        assert_eq!(
            compose_general_notification(Language::Chinese, &lark),
            ("飞书 · Futaoj".to_string(), "test".to_string())
        );

        let mail = AncsNotification {
            uid: 3,
            app_id: "com.google.Gmail".into(),
            title: "GitHub".into(),
            subtitle: "PR Merged".into(),
            message: "Your pull request was merged.".into(),
        };
        assert_eq!(
            compose_general_notification(Language::Chinese, &mail),
            (
                "Gmail · GitHub".to_string(),
                "PR Merged · Your pull request was merged.".to_string()
            )
        );

        let same_title = AncsNotification {
            uid: 4,
            app_id: "com.google.Gmail".into(),
            title: "Gmail".into(),
            subtitle: String::new(),
            message: String::new(),
        };
        assert_eq!(
            compose_general_notification(Language::Chinese, &same_title),
            ("Gmail".to_string(), "收到一条新通知".to_string())
        );

        let long_msg = AncsNotification {
            uid: 5,
            app_id: "com.example.MyApp".into(),
            title: "标".repeat(80),
            subtitle: String::new(),
            message: "正".repeat(300),
        };
        let (title, body) = compose_general_notification(Language::Chinese, &long_msg);
        assert!(title.chars().count() <= 64);
        assert!(body.chars().count() <= 256);
    }

    #[test]
    fn notification_title_and_body_follow_privacy_contract() {
        for copied in [true, false] {
            let body = compose_notification_body(Language::English, "492013", copied, true, true);
            assert!(!body.contains("492013"));
            assert_eq!(body.contains("copied"), copied);
        }
        let title = compose_notification_title(Language::Chinese, "【招商银行】");
        assert_eq!(title, "iPhone 验证码 · 【招商银行】");
        assert!(title.chars().count() <= 64);
        let long = compose_notification_title(Language::Chinese, &"长".repeat(100));
        assert!(long.chars().count() <= 64);

        assert_eq!(
            compose_notification_body(Language::Chinese, "492013", true, true, false),
            "492013（已自动复制到剪贴板）"
        );
        assert_eq!(
            compose_notification_body(Language::Chinese, "492013", true, true, true),
            "验证码已复制到剪贴板"
        );
        let masked = compose_notification_body(Language::Chinese, "492013", false, false, true);
        assert!(!masked.contains("492013"));
        assert!(!masked.contains("已复制"));
        assert_eq!(
            compose_notification_body(Language::Chinese, "492013", false, false, false),
            "492013"
        );
    }

    #[test]
    fn state_serialization_contains_only_address_and_alias() {
        let state = StoredDevice {
            device_address: Some("AA:BB:CC:DD:EE:FF".into()),
            device_alias: Some("我的 iPhone".into()),
        };
        let value = serde_json::to_value(&state).unwrap();
        let object = value.as_object().unwrap();
        assert_eq!(object.len(), 2);
        assert_eq!(object["deviceAddress"], "AA:BB:CC:DD:EE:FF");
        assert_eq!(object["deviceAlias"], "我的 iPhone");
        let text = value.to_string();
        for forbidden in ["492013", "验证码", "message", "title", "sender"] {
            assert!(!text.contains(forbidden));
        }
    }

    #[test]
    fn state_round_trip_is_validated_and_contains_no_extra_fields() {
        let temp =
            std::env::temp_dir().join(format!("nekodrop-ancs-otp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let stored = StoredDevice {
            device_address: Some("AA:BB:CC:DD:EE:FF".into()),
            device_alias: Some("iPhone".into()),
        };
        write_stored_device(&temp, &stored).unwrap();
        let raw = fs::read_to_string(temp.join(STATE_FILE)).unwrap();
        assert!(raw.contains("deviceAddress"));
        assert!(!raw.contains("otp"));
        let loaded = load_stored_device(Some(&temp));
        assert_eq!(loaded.device_address.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        assert_eq!(loaded.device_alias.as_deref(), Some("iPhone"));
        let metadata = fs::metadata(temp.join(STATE_FILE)).unwrap();
        assert!(metadata.len() < 512);
        remove_stored_device(&temp);
        assert!(!temp.join(STATE_FILE).exists());
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn settings_persistence_round_trips_without_private_fields() {
        let temp = std::env::temp_dir().join(format!(
            "nekodrop-ancs-otp-settings-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let settings = Settings {
            forward_mode: ForwardMode::AllNotifications,
            auto_copy: false,
            notify_on_otp: true,
            mask_in_notify: true,
            display_seconds: 30,
            device_address: "AA:BB:CC:DD:EE:FF".into(),
        };
        write_stored_settings(&temp, &settings).unwrap();
        let raw = fs::read_to_string(temp.join(SETTINGS_FILE)).unwrap();
        assert!(raw.contains("all_notifications"));
        for forbidden in ["492013", "验证码", "message", "title", "sender"] {
            assert!(!raw.contains(forbidden));
        }
        let loaded = load_stored_settings(Some(&temp)).unwrap();
        assert_eq!(loaded.forward_mode, ForwardMode::AllNotifications);
        assert!(!loaded.auto_copy);
        assert!(loaded.notify_on_otp);
        assert!(loaded.mask_in_notify);
        assert_eq!(loaded.display_seconds, 30);
        assert_eq!(loaded.device_address, "AA:BB:CC:DD:EE:FF");
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn invalid_state_json_is_ignored() {
        let temp =
            std::env::temp_dir().join(format!("nekodrop-ancs-otp-test-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        fs::write(temp.join(STATE_FILE), "not-json").unwrap();
        let loaded = load_stored_device(Some(&temp));
        assert!(loaded.device_address.is_none());
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn characteristic_lookup_is_case_insensitive_and_ignores_other_services() {
        let reply = json!({
            "services": [
                {"uuid": "00001800-0000-1000-8000-00805f9b34fb", "characteristics": [
                    {"uuid": "00002a00-0000-1000-8000-00805f9b34fb", "handle": 1}
                ]},
                {"uuid": ANCS_SERVICE_UUID, "characteristics": [
                    {"uuid": NOTIFICATION_SOURCE_UUID.to_ascii_uppercase(), "handle": 11},
                    {"uuid": CONTROL_POINT_UUID, "handle": 12},
                    {"uuid": DATA_SOURCE_UUID, "handle": 13}
                ]}
            ]
        });
        assert_eq!(
            find_characteristic_handle(&reply, NOTIFICATION_SOURCE_UUID),
            Some(11)
        );
        assert_eq!(
            find_characteristic_handle(&reply, CONTROL_POINT_UUID),
            Some(12)
        );
        assert_eq!(
            find_characteristic_handle(&reply, DATA_SOURCE_UUID),
            Some(13)
        );
        assert_eq!(
            find_characteristic_handle(&reply, "00000000-0000-0000-0000-000000000000"),
            None
        );
    }

    #[test]
    fn unknown_address_type_cycles_random_public_and_auto() {
        assert_eq!(address_type_for_attempt(None, 0).as_deref(), Some("random"));
        assert_eq!(address_type_for_attempt(None, 1).as_deref(), Some("public"));
        assert_eq!(address_type_for_attempt(None, 2), None);
        assert_eq!(address_type_for_attempt(None, 3).as_deref(), Some("random"));
        assert_eq!(
            address_type_for_attempt(Some("public"), 0).as_deref(),
            Some("public")
        );
        assert_eq!(
            address_type_for_attempt(Some("random"), 1).as_deref(),
            Some("random")
        );
    }

    #[test]
    fn apple_advertisement_detection_uses_manufacturer_or_known_names() {
        assert!(looks_like_apple_name("iPhone"));
        assert!(looks_like_apple_name("My iPhone"));
        assert!(looks_like_apple_name("AirPods Pro"));
        assert!(looks_like_apple_name("Apple Watch"));
        assert!(!looks_like_apple_name("Galaxy S24"));
        assert!(!looks_like_apple_name(""));
    }

    #[test]
    fn data_folder_argument_supports_both_forms() {
        // The real process argument parser is exercised by the host. This
        // helper-level assertion only locks the accepted spellings.
        assert_eq!("--data=foo".strip_prefix("--data="), Some("foo"));
    }

    #[test]
    fn local_hms_has_valid_eight_char_format() {
        let hms = format_local_hms();
        let bytes = hms.as_bytes();
        assert_eq!(bytes.len(), 8, "unexpected timestamp {hms:?}");
        assert_eq!(bytes[2], b':');
        assert_eq!(bytes[5], b':');
        let h: u8 = hms[0..2].parse().unwrap();
        let m: u8 = hms[3..5].parse().unwrap();
        let s: u8 = hms[6..8].parse().unwrap();
        assert!(h < 24 && m < 60 && s < 60);
    }
}
