// SPDX-License-Identifier: GPL-2.0-only
//! Neko Island bar/menu payloads and the native nekopage/1 standalone page.
//!
//! Keeping these builders pure makes the host contract easy to unit-test even
//! though the BLE transport cannot run without Windows.

use serde_json::{json, Value};

/// Older hosts omit the locale. Keep the original Chinese UI in that case.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Chinese,
    English,
}

impl Language {
    pub fn from_locale(locale: Option<&str>) -> Self {
        match locale {
            None | Some("") => Self::Chinese,
            Some(code)
                if code
                    .split(['-', '_'])
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case("zh")) =>
            {
                Self::Chinese
            }
            _ => Self::English,
        }
    }

    pub fn text(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Chinese => zh,
            Self::English => en,
        }
    }
}

pub const BIND_SERVICE_UUID: &str = "6e6b6472-616e-6373-6f74-7062696e6401";
pub const BIND_CHARACTERISTIC_UUID: &str = "6e6b6472-616e-6373-6f74-7062696e6402";

pub const ACTION_COPY_OTP: &str = "copy_otp";
pub const ACTION_DISMISS_OTP: &str = "dismiss_otp";
pub const ACTION_COPY_LAST: &str = "copy_last";
pub const ACTION_RECONNECT: &str = "reconnect";
pub const ACTION_TOGGLE_PAUSE: &str = "toggle_pause";
pub const ACTION_TEST_OTP: &str = "test_otp";
pub const ACTION_FORGET_DEVICE: &str = "forget_device";
pub const ACTION_SCAN_REFRESH: &str = "scan_refresh";
pub const ACTION_CONNECT_PREFIX: &str = "connect-";

// Live setting actions handled directly on the plugin's standalone page.
pub const ACTION_MODE_OTP: &str = "set_mode_otp";
pub const ACTION_MODE_ALL: &str = "set_mode_all";
pub const ACTION_AUTO_COPY_ON: &str = "set_auto_copy_on";
pub const ACTION_AUTO_COPY_OFF: &str = "set_auto_copy_off";
pub const ACTION_NOTIFY_ON: &str = "set_notify_on";
pub const ACTION_NOTIFY_OFF: &str = "set_notify_off";
pub const ACTION_MASK_ON: &str = "set_mask_on";
pub const ACTION_MASK_OFF: &str = "set_mask_off";
pub const FIELD_DISPLAY_SECONDS: &str = "display_seconds";
pub const ACTION_SAVE_DISPLAY_SECONDS: &str = "save_display_seconds";
pub const FIELD_DEVICE_ADDRESS: &str = "device_address";
pub const ACTION_SAVE_DEVICE_ADDRESS: &str = "save_device_address";
pub const ACTION_CLEAR_DEVICE_ADDRESS: &str = "clear_device_address";
pub const ACTION_CLEAR_HISTORY: &str = "clear_history";
pub const ACTION_COPY_HISTORY_PREFIX: &str = "copy_hist_";

pub const BAR_PERMISSION_MISSING: &str =
    "未开启「读取 iPhone 通知（ANCS）」授权 · 前往「设置 → 插件」开启";
pub const BAR_PAUSED: &str = "自动抓取已暂停 · 在托盘或插件页恢复";

#[derive(Debug, Clone, Default)]
pub struct NearbyView {
    pub address: String,
    pub name: String,
    pub rssi: i16,
    pub address_type: String,
}

#[derive(Debug, Clone)]
pub struct HistoryView {
    pub id: u64,
    pub time: String,
    pub summary: String,
    pub is_otp: bool,
}

#[derive(Debug, Clone)]
pub struct PageModel {
    pub language: Language,
    pub ancs_granted: bool,
    pub paused: bool,
    pub forward_all_notifications: bool,
    pub auto_copy: bool,
    pub notify_on_otp: bool,
    pub mask_in_notify: bool,
    pub display_seconds: u64,
    pub display_seconds_input: String,
    pub display_seconds_invalid: bool,
    pub manual_address_input: String,
    pub bluetooth_on: bool,
    pub bluetooth_peripheral: Option<bool>,
    pub manual_invalid: bool,
    pub manual_address: Option<String>,
    pub connected_alias: Option<String>,
    pub connected_address: Option<String>,
    pub connecting: bool,
    pub waiting_retry_seconds: Option<u64>,
    pub scanning: bool,
    pub nearby: Vec<NearbyView>,
    pub history: Vec<HistoryView>,
    pub saved_address: Option<String>,
    pub saved_alias: Option<String>,
    pub feedback: String,
}

impl Default for PageModel {
    fn default() -> Self {
        Self {
            language: Language::default(),
            ancs_granted: false,
            paused: false,
            forward_all_notifications: false,
            auto_copy: true,
            notify_on_otp: true,
            mask_in_notify: false,
            display_seconds: 45,
            display_seconds_input: "45".to_string(),
            display_seconds_invalid: false,
            manual_address_input: String::new(),
            bluetooth_on: false,
            bluetooth_peripheral: None,
            manual_invalid: false,
            manual_address: None,
            connected_alias: None,
            connected_address: None,
            connecting: false,
            waiting_retry_seconds: None,
            scanning: false,
            nearby: Vec::new(),
            history: Vec::new(),
            saved_address: None,
            saved_alias: None,
            feedback: String::new(),
        }
    }
}

pub fn sanitize_text(value: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let cleaned: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = collapsed.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// The id suffix for a nearby connect button. Colons are not legal in ids, so
/// only the twelve lowercase hex digits are used.
pub fn connect_action_id(address: &str) -> String {
    let compact: String = address
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    format!("{ACTION_CONNECT_PREFIX}{compact}")
}

pub fn address_from_connect_action(action_id: &str) -> Option<String> {
    let compact = action_id.strip_prefix(ACTION_CONNECT_PREFIX)?;
    if compact.len() != 12 || !compact.bytes().all(|b| b.is_ascii_hexdigit()) {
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

pub fn history_copy_action_id(id: u64) -> String {
    format!("{ACTION_COPY_HISTORY_PREFIX}{id}")
}

pub fn history_id_from_copy_action(action_id: &str) -> Option<u64> {
    action_id
        .strip_prefix(ACTION_COPY_HISTORY_PREFIX)?
        .parse::<u64>()
        .ok()
}

/// Builds the OTP capsule exactly as the Neko Island forward contract expects.
pub fn otp_bar_payload(lang: Language, code: &str, copied: bool, sender: &str) -> Value {
    let text = crate::otp::format_otp_bar(lang, code, copied, sender);
    json!({
        "visible": true,
        "tone": "ok",
        "text": text,
        "actions": [
            {"id": ACTION_COPY_OTP, "label": lang.text("复制验证码", "Copy code"), "primary": true},
            {"id": ACTION_DISMISS_OTP, "label": lang.text("关闭", "Dismiss")}
        ]
    })
}

pub fn permission_bar_payload(lang: Language) -> Value {
    json!({
        "visible": true,
        "tone": "warn",
        "text": lang.text(BAR_PERMISSION_MISSING, "Allow iPhone notifications (ANCS) in Settings → Plugins"),
        "actions": []
    })
}

pub fn paused_bar_payload(lang: Language) -> Value {
    json!({
        "visible": true,
        "tone": "warn",
        "text": lang.text(BAR_PAUSED, "Paused · Resume from the tray or plugin page"),
        "actions": [{"id": ACTION_TOGGLE_PAUSE, "label": lang.text("恢复抓取", "Resume"), "primary": true}]
    })
}

pub fn hidden_bar_payload() -> Value {
    json!({"visible": false})
}

pub fn menu_payload(lang: Language, has_active_code: bool, paused: bool) -> Value {
    json!({
        "tray": [
            {
                "id": ACTION_COPY_LAST,
                "label": lang.text("复制最近验证码", "Copy last code"),
                "enabled": has_active_code
            },
            {"id": ACTION_RECONNECT, "label": lang.text("重新连接 iPhone", "Reconnect iPhone"), "enabled": true},
            {
                "id": ACTION_TOGGLE_PAUSE,
                "label": if paused { lang.text("恢复自动抓取", "Resume capture") } else { lang.text("暂停自动抓取", "Pause capture") },
                "checked": paused,
                "enabled": true
            }
        ],
        "peer": []
    })
}

fn page_status(model: &PageModel) -> String {
    let lang = model.language;
    if !model.ancs_granted {
        return lang
            .text("未开启 ANCS 授权", "ANCS permission required")
            .to_string();
    }
    if model.paused {
        return lang.text("自动抓取已暂停", "Capture paused").to_string();
    }
    if model.connected_address.is_some() {
        let name = model
            .connected_alias
            .as_deref()
            .filter(|value| !value.is_empty())
            .or(model.connected_address.as_deref())
            .unwrap_or("iPhone");
        return format!(
            "{} · {}",
            lang.text("已连接", "Connected"),
            sanitize_text(name, 40)
        );
    }
    if model.connecting {
        return lang
            .text("正在连接 iPhone…", "Connecting to iPhone…")
            .to_string();
    }
    if let Some(seconds) = model.waiting_retry_seconds {
        return match lang {
            Language::Chinese => format!("等待重连（{seconds} 秒）"),
            Language::English => format!("Reconnecting in {seconds} s"),
        };
    }
    if model.manual_address.is_some() || model.saved_address.is_some() {
        return lang
            .text("等待连接已记住的 iPhone", "Waiting for the saved iPhone")
            .to_string();
    }
    lang.text(
        "等待 iPhone 连接或选择设备",
        "Wait for your iPhone or select a device",
    )
    .to_string()
}

fn bluetooth_row(model: &PageModel) -> Value {
    let lang = model.language;
    if !model.bluetooth_on {
        return json!({
            "title": lang.text("蓝牙未开启", "Bluetooth is off")
        });
    }
    match model.bluetooth_peripheral {
        Some(false) => json!({
            "title": lang.text("蓝牙已开启 · 仅支持扫描连接", "Bluetooth is on · Scan to connect")
        }),
        _ => json!({ "title": lang.text("蓝牙已开启", "Bluetooth is on") }),
    }
}

/// Two-option segmented pill row on a clean white background (no full-row tint).
fn segmented_row(
    title: &str,
    left_id: &str,
    left_label: &str,
    right_id: &str,
    right_label: &str,
    right_active: bool,
    disabled: bool,
) -> Value {
    let mut row = json!({
        "title": title,
        "buttons": [
            {"id": left_id, "label": left_label, "primary": !right_active},
            {"id": right_id, "label": right_label, "primary": right_active}
        ]
    });
    if disabled {
        row["disabled"] = json!(true);
    }
    row
}

fn connection_section(model: &PageModel) -> Value {
    let lang = model.language;
    let mut rows: Vec<Value> = Vec::new();
    rows.push(json!({"title": page_status(model)}));
    rows.push(bluetooth_row(model));
    if let Some(address) = &model.connected_address {
        let name = model.connected_alias.as_deref().unwrap_or("iPhone");
        rows.push(json!({
            "title": format!("{} · {} ({})", lang.text("当前连接","Connected"), sanitize_text(name, 32), address)
        }));
    }
    rows.push(json!({
        "title": lang.text("快捷操作", "Quick actions"),
        "buttons": [
            {"id": ACTION_RECONNECT, "label": lang.text("重新连接", "Reconnect"), "primary": true, "disabled": model.connecting},
            {"id": ACTION_TOGGLE_PAUSE, "label": if model.paused { lang.text("恢复抓取", "Resume") } else { lang.text("暂停抓取", "Pause") }}
        ]
    }));
    json!({"title": lang.text("连接状态", "Connection"), "rows": rows})
}

fn forwarding_section(model: &PageModel) -> Value {
    let lang = model.language;
    json!({
        "title": lang.text("转发模式", "Forwarding"),
        "rows": [
            segmented_row(
                lang.text("转发信息模式", "Notifications to forward"),
                ACTION_MODE_OTP,
                lang.text("仅验证码", "Codes only"),
                ACTION_MODE_ALL,
                lang.text("全部通知", "All alerts"),
                model.forward_all_notifications,
                false,
            )
        ]
    })
}

fn otp_alerts_section(model: &PageModel) -> Value {
    let lang = model.language;
    let duration_status = if model.display_seconds_invalid {
        lang.text(
            "请输入 1~60 的整数秒数",
            "Enter a whole number from 1 to 60",
        )
        .to_string()
    } else {
        match lang {
            Language::Chinese => format!("当前显示时长：{} 秒", model.display_seconds),
            Language::English => format!("Current duration: {} s", model.display_seconds),
        }
    };
    json!({
        "title": lang.text("验证码与提醒", "Verification codes and alerts"),
        "rows": [
            segmented_row(
                lang.text("自动复制验证码", "Copy codes automatically"),
                ACTION_AUTO_COPY_ON,
                lang.text("开启", "On"),
                ACTION_AUTO_COPY_OFF,
                lang.text("关闭", "Off"),
                !model.auto_copy,
                false,
            ),
            segmented_row(
                lang.text("发送 Windows 提示通知", "Show Windows notifications"),
                ACTION_NOTIFY_ON,
                lang.text("开启", "On"),
                ACTION_NOTIFY_OFF,
                lang.text("关闭", "Off"),
                !model.notify_on_otp,
                false,
            ),
            segmented_row(
                lang.text("在通知中隐藏验证码", "Hide codes in notifications"),
                ACTION_MASK_ON,
                lang.text("开启", "On"),
                ACTION_MASK_OFF,
                lang.text("关闭", "Off"),
                !model.mask_in_notify,
                false,
            ),
            {
                "kind": "input",
                "id": FIELD_DISPLAY_SECONDS,
                "title": lang.text("验证码卡片显示时长（1~60 秒）", "Show code for (1–60 seconds)"),
                "value": sanitize_text(&model.display_seconds_input, 16)
            },
            {
                "title": duration_status,
                "buttons": [{
                    "id": ACTION_SAVE_DISPLAY_SECONDS,
                    "label": lang.text("保存时长", "Save duration"),
                    "primary": true
                }]
            }
        ]
    })
}

fn device_management_section(model: &PageModel) -> Value {
    let lang = model.language;
    let mut rows: Vec<Value> = Vec::new();
    if let Some(address) = &model.saved_address {
        let name = model
            .saved_alias
            .as_deref()
            .filter(|alias| !alias.trim().is_empty())
            .unwrap_or(lang.text("已记住的 iPhone", "Saved iPhone"));
        rows.push(json!({
            "title": format!("{} · {} ({})", lang.text("已记住","Saved"), sanitize_text(name, 32), address),
            "buttons": [{
                "id": ACTION_FORGET_DEVICE,
                "label": lang.text("解绑当前 iPhone", "Forget"),
                "disabled": model.connecting
            }]
        }));
    } else {
        rows.push(json!({
            "title": lang.text("尚未记住 iPhone", "No saved iPhone")
        }));
    }

    rows.push(json!({
        "kind": "input",
        "id": FIELD_DEVICE_ADDRESS,
        "title": lang.text("手动指定 iPhone 蓝牙地址", "iPhone Bluetooth address"),
        "value": sanitize_text(&model.manual_address_input, 32)
    }));

    let address_action_title = if model.manual_invalid {
        lang.text(
            "蓝牙地址格式无效（需 AA:BB:CC:DD:EE:FF）",
            "Use AA:BB:CC:DD:EE:FF",
        )
        .to_string()
    } else if let Some(address) = &model.manual_address {
        format!("{} · {address}", lang.text("当前指定", "Current address"))
    } else {
        lang.text("保存手动蓝牙地址", "Manual Bluetooth address")
            .to_string()
    };

    rows.push(json!({
        "title": address_action_title,
        "buttons": [
            {"id": ACTION_SAVE_DEVICE_ADDRESS, "label": lang.text("保存地址", "Save"), "primary": true},
            {"id": ACTION_CLEAR_DEVICE_ADDRESS, "label": lang.text("清除地址", "Clear")}
        ]
    }));

    json!({"title": lang.text("设备管理", "Devices"), "rows": rows})
}

fn nearby_section(model: &PageModel) -> Value {
    let lang = model.language;
    let mut rows: Vec<Value> = Vec::new();
    rows.push(json!({
        "title": if model.scanning { lang.text("正在扫描附近的 Apple BLE 设备…", "Scanning for Apple devices…") } else { lang.text("附近设备扫描已停止", "Scan stopped") },
        "buttons": [{
            "id": ACTION_SCAN_REFRESH,
            "label": if model.scanning { lang.text("重新扫描", "Scan again") } else { lang.text("开始扫描", "Start scan") },
            "primary": !model.scanning,
            "disabled": model.connecting || model.paused
        }]
    }));
    if model.nearby.is_empty() {
        rows.push(json!({
            "title": if model.scanning { lang.text("暂未发现 Apple 设备", "No Apple devices found yet") } else { lang.text("暂无扫描结果", "No scan results") }
        }));
    } else {
        for device in model.nearby.iter().take(5) {
            let name = if device.name.trim().is_empty() {
                lang.text("Apple BLE 设备", "Apple BLE device").to_string()
            } else {
                sanitize_text(&device.name, 48)
            };
            let button_id = connect_action_id(&device.address);
            rows.push(json!({
                "title": format!("{} · {} · {} dBm", name, device.address, device.rssi),
                "buttons": [{
                    "id": button_id,
                    "label": lang.text("连接", "Connect"),
                    "primary": true,
                    "disabled": model.connecting || model.paused
                }]
            }));
        }
    }
    json!({"title": lang.text("附近的 Apple BLE 设备", "Nearby Apple Bluetooth devices"), "rows": rows})
}

fn history_section(model: &PageModel) -> Value {
    let lang = model.language;
    let mut rows: Vec<Value> = Vec::new();
    if model.history.is_empty() {
        rows.push(json!({
            "title": lang.text("暂无历史记录（仅存内存，退出自动清除）", "No history yet. History stays in memory and clears when you quit.")
        }));
    } else {
        rows.push(json!({
            "title": match lang {
                Language::Chinese => format!("最近 {} 条记录（仅存内存）", model.history.len()),
                Language::English => format!("Recent entries in memory: {}", model.history.len()),
            },
            "buttons": [{
                "id": ACTION_CLEAR_HISTORY,
                "label": lang.text("清空记录", "Clear history")
            }]
        }));
        for entry in model.history.iter().take(20) {
            let line = sanitize_text(&format!("{} · {}", entry.time, entry.summary), 90);
            let mut button = json!({
                "id": history_copy_action_id(entry.id),
                "label": lang.text("复制", "Copy")
            });
            if entry.is_otp {
                button["primary"] = json!(true);
            }
            rows.push(json!({
                "title": line,
                "buttons": [button]
            }));
        }
    }
    json!({"title": lang.text("历史记录", "History"), "rows": rows})
}

fn steps_section(lang: Language) -> Value {
    if lang == Language::English {
        return json!({
            "title": "First connection",
            "rows": [
                {"title": "1. Turn on Bluetooth on both devices and keep them close together."},
                {"title": "2. Select Connect above, or use LightBlue to write 01 to this characteristic:"},
                {"title": BIND_CHARACTERISTIC_UUID},
                {"title": "3. On your iPhone, turn on Share System Notifications for this PC."},
                {"title": "   Allow notification previews in Settings → Notifications."}
            ]
        });
    }
    json!({
        "title": "首次连接步骤",
        "rows": [
            {
                "title": "1. 开启电脑与 iPhone 蓝牙并靠近"
            },
            {
                "title": format!("2. 点上方设备「连接」或用 LightBlue 向 {} 写入 01", BIND_CHARACTERISTIC_UUID)
            },
            {
                "title": "3. 在 iPhone 蓝牙详情页开启「共享系统通知」并允许显示预览"
            }
        ]
    })
}

pub fn page_payload(model: &PageModel) -> Value {
    let lang = model.language;
    let mut sections: Vec<Value> = Vec::new();
    if model.ancs_granted {
        sections.push(connection_section(model));
        sections.push(forwarding_section(model));
        sections.push(otp_alerts_section(model));
        sections.push(history_section(model));
        sections.push(device_management_section(model));
        sections.push(nearby_section(model));
        sections.push(steps_section(lang));
    } else {
        sections.push(json!({
            "title": lang.text("需要 ANCS 授权", "ANCS permission required"),
            "rows": [
                {
                    "title": lang.text("请前往「设置 → 插件」开启「读取 iPhone 通知（ANCS）」授权", "Enable Read iPhone notifications (ANCS) in Settings → Plugins.")
                }
            ]
        }));
        sections.push(forwarding_section(model));
        sections.push(otp_alerts_section(model));
        sections.push(history_section(model));
        sections.push(steps_section(lang));
    }

    json!({
        "schema": "nekopage/1",
        "route": "ancs-otp",
        "icon": "phone",
        "message": sanitize_text(&model.feedback, 512),
        "sections": sections,
        "footer": {"id": ACTION_TEST_OTP, "label": lang.text("测试验证码", "Test code")}
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::HashSet;

    fn validate_page_like_host(doc: &Value) {
        let key = |value: &str| {
            !value.is_empty()
                && value.len() <= 64
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        };
        assert_eq!(doc["schema"], "nekopage/1");
        assert!(key(doc["route"].as_str().unwrap_or("")));
        assert!(doc.to_string().len() <= 65536);
        let sections = doc["sections"].as_array().unwrap();
        assert!((1..=24).contains(&sections.len()));
        let mut controls = HashSet::new();
        let mut fields = HashSet::new();
        let mut rows = 0usize;
        for section in sections {
            assert!(section["title"].as_str().unwrap_or("").len() <= 160);
            for row in section["rows"].as_array().unwrap() {
                rows += 1;
                let title = row["title"].as_str().unwrap_or("");
                let hint = row["hint"].as_str().unwrap_or("");
                assert!(title.chars().count() <= 120, "title too long: {title}");
                assert!(hint.is_empty(), "unexpected 2nd-line hint: {hint}");
                let kind = row["kind"].as_str().unwrap_or("");
                assert!(
                    !matches!(kind, "switch" | "checkbox"),
                    "avoid full-row tinted switch/checkbox widgets"
                );
                let buttons = row["buttons"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                match kind {
                    "input" => {
                        let id = row["id"].as_str().unwrap_or("");
                        assert!(key(id), "bad input id {id:?}");
                        assert!(fields.insert(id.to_string()), "duplicate field {id}");
                        assert!(row["value"].as_str().unwrap_or("").chars().count() <= 200);
                        assert!(buttons.is_empty());
                    }
                    "tabs" | "grid" => {
                        assert!(buttons.len() <= 12);
                    }
                    "" | "row" | "metric" => {
                        assert!(buttons.len() <= 2);
                    }
                    other => panic!("unsupported widget kind {other:?}"),
                }
                for button in buttons {
                    let id = button["id"].as_str().unwrap_or("");
                    assert!(key(id), "bad control id {id:?}");
                    assert!(controls.insert(id.to_string()), "duplicate control {id}");
                    let label = button["label"].as_str().unwrap_or("");
                    assert!(!label.is_empty());
                    assert!(label.chars().count() <= 42);
                }
            }
        }
        assert!(rows <= 120);
        let footer = &doc["footer"];
        let id = footer["id"].as_str().unwrap_or("");
        assert!(key(id));
        assert!(
            controls.insert(id.to_string()),
            "footer collides with control"
        );
        assert!(!footer["label"].as_str().unwrap_or("").is_empty());
        assert!(doc["message"].as_str().unwrap_or("").len() <= 512);
    }

    fn granted_model() -> PageModel {
        PageModel {
            ancs_granted: true,
            bluetooth_on: true,
            bluetooth_peripheral: Some(true),
            saved_address: Some("AA:BB:CC:DD:EE:FF".into()),
            saved_alias: Some("我的 iPhone".into()),
            scanning: true,
            nearby: vec![NearbyView {
                address: "AA:BB:CC:DD:EE:FF".into(),
                name: "iPhone".into(),
                rssi: -58,
                address_type: "random".into(),
            }],
            feedback: "点选附近的 iPhone 即可连接。".into(),
            ..PageModel::default()
        }
    }

    #[test]
    fn english_page_uses_the_same_controls_with_and_without_permission() {
        for granted in [false, true] {
            let mut model = PageModel {
                language: Language::English,
                ancs_granted: granted,
                scanning: true,
                display_seconds_invalid: true,
                ..PageModel::default()
            };
            let en = page_payload(&model);
            validate_page_like_host(&en);
            assert!(!en.to_string().chars().any(|c| ('一'..='鿿').contains(&c)));
            assert_eq!(en["footer"]["label"], "Test code");
            assert_eq!(
                en["sections"][0]["title"],
                if granted {
                    "Connection"
                } else {
                    "ANCS permission required"
                }
            );
            model.language = Language::Chinese;
            let zh = page_payload(&model);
            let controls = |page: &Value| {
                page["sections"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|s| s["rows"].as_array().unwrap())
                    .flat_map(|row| {
                        std::iter::once(row).chain(row["buttons"].as_array().into_iter().flatten())
                    })
                    .filter_map(|item| item.get("id").cloned())
                    .collect::<Vec<_>>()
            };
            assert_eq!(controls(&en), controls(&zh));
        }
    }

    #[test]
    fn otp_bar_has_stable_contract_and_fits_host_limit() {
        let bar = otp_bar_payload(
            Language::Chinese,
            "492013",
            true,
            "一个很长很长很长很长很长很长很长很长的发送方",
        );
        assert_eq!(bar["visible"], true);
        assert_eq!(bar["tone"], "ok");
        let text = bar["text"].as_str().unwrap();
        assert!(text.chars().count() <= 80);
        assert!(text.contains("已复制"));
        assert!(text.contains("492013"));
        let actions = bar["actions"].as_array().unwrap();
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0]["id"], "copy_otp");
        assert_eq!(actions[0]["label"], "复制验证码");
        assert_eq!(actions[0]["primary"], true);
        assert_eq!(actions[1]["id"], "dismiss_otp");
        assert_eq!(actions[1]["label"], "关闭");
    }

    #[test]
    fn not_copied_bar_uses_the_short_contract() {
        let bar = otp_bar_payload(Language::Chinese, "492013", false, "【招商银行】");
        let text = bar["text"].as_str().unwrap();
        assert_eq!(text, "验证码 492013 · 【招商银行】");
        assert!(!text.contains("已复制"));
    }

    #[test]
    fn permission_and_paused_bars_warn() {
        let permission = permission_bar_payload(Language::Chinese);
        assert_eq!(permission["tone"], "warn");
        assert!(permission["text"].as_str().unwrap().contains("设置 → 插件"));
        assert!(permission["text"]
            .as_str()
            .unwrap()
            .contains("读取 iPhone 通知（ANCS）"));
        let paused = paused_bar_payload(Language::Chinese);
        assert_eq!(paused["tone"], "warn");
        assert_eq!(paused["actions"][0]["id"], "toggle_pause");
    }

    #[test]
    fn menu_has_three_tray_items_with_enabled_and_checked_state() {
        let menu = menu_payload(Language::Chinese, false, true);
        let tray = menu["tray"].as_array().unwrap();
        assert_eq!(tray.len(), 3);
        assert_eq!(tray[0]["id"], "copy_last");
        assert_eq!(tray[0]["enabled"], false);
        assert_eq!(tray[1]["id"], "reconnect");
        assert_eq!(tray[2]["id"], "toggle_pause");
        assert_eq!(tray[2]["checked"], true);
        let menu = menu_payload(Language::Chinese, true, false);
        assert_eq!(menu["tray"][0]["enabled"], true);
        assert_eq!(menu["tray"][2]["checked"], false);
    }

    #[test]
    fn granted_page_has_segmented_mode_and_custom_duration_input() {
        let page = page_payload(&granted_model());
        validate_page_like_host(&page);
        let sections = page["sections"].as_array().unwrap();
        let titles: Vec<&str> = sections
            .iter()
            .map(|s| s["title"].as_str().unwrap())
            .collect();
        assert_eq!(
            titles,
            vec![
                "连接状态",
                "转发模式",
                "验证码与提醒",
                "历史记录",
                "设备管理",
                "附近的 Apple BLE 设备",
                "首次连接步骤",
            ]
        );
        let mode_row = &sections[1]["rows"][0];
        assert_eq!(mode_row["title"], "转发信息模式");
        assert_eq!(mode_row["buttons"][0]["id"], ACTION_MODE_OTP);
        assert_eq!(mode_row["buttons"][0]["label"], "仅验证码");
        assert_eq!(mode_row["buttons"][0]["primary"], true);
        assert_eq!(mode_row["buttons"][1]["id"], ACTION_MODE_ALL);
        assert_eq!(mode_row["buttons"][1]["label"], "全部通知");
        assert_eq!(mode_row["buttons"][1]["primary"], false);

        let otp_rows = sections[2]["rows"].as_array().unwrap();
        assert_eq!(otp_rows[3]["kind"], "input");
        assert_eq!(otp_rows[3]["id"], FIELD_DISPLAY_SECONDS);
        assert_eq!(otp_rows[3]["value"], "45");
        assert_eq!(otp_rows[4]["buttons"][0]["id"], ACTION_SAVE_DISPLAY_SECONDS);

        let text = page.to_string();
        assert!(!text.contains("关：仅验证码"));
        assert!(!text.contains("开：所有通知"));
    }

    #[test]
    fn page_reflects_all_notifications_mode_with_single_forwarding_row() {
        let mut model = granted_model();
        model.forward_all_notifications = true;
        let page = page_payload(&model);
        validate_page_like_host(&page);
        let forward_rows = page["sections"][1]["rows"].as_array().unwrap();
        assert_eq!(forward_rows.len(), 1);
        assert_eq!(forward_rows[0]["buttons"][0]["primary"], false);
        assert_eq!(forward_rows[0]["buttons"][1]["primary"], true);
        assert!(!page.to_string().contains("仅监听系统短信"));
    }

    #[test]
    fn ungranted_page_explains_settings_path_and_does_not_list_devices() {
        let page = page_payload(&PageModel {
            ancs_granted: false,
            feedback: "等待授权".into(),
            ..PageModel::default()
        });
        validate_page_like_host(&page);
        let text = page.to_string();
        assert!(text.contains("设置 → 插件"));
        assert!(text.contains("读取 iPhone 通知（ANCS）"));
        assert!(!text.contains("附近的 Apple BLE 设备"));
        assert!(!text.contains("connect-"));
        assert_eq!(page["footer"]["id"], "test_otp");
    }

    #[test]
    fn page_validates_with_long_sender_alias_and_many_devices() {
        let mut model = granted_model();
        model.connected_address = Some("AA:BB:CC:DD:EE:FF".into());
        model.connected_alias = Some("非常非常非常非常非常非常非常非常长的 iPhone 名称".into());
        model.nearby = (0..12)
            .map(|index| NearbyView {
                address: format!("AA:BB:CC:DD:EE:{:02X}", index),
                name: format!("iPhone {index}"),
                rssi: -40 - index,
                address_type: "random".into(),
            })
            .collect();
        model.nearby[0].name = "非常非常非常非常非常非常非常非常非常非常长的设备名称".into();
        let page = page_payload(&model);
        validate_page_like_host(&page);
        let rows = page["sections"][5]["rows"].as_array().unwrap();
        let connect_buttons = rows
            .iter()
            .filter_map(|row| row["buttons"].as_array())
            .flatten()
            .filter(|button| button["id"].as_str().unwrap_or("").starts_with("connect-"))
            .count();
        assert_eq!(connect_buttons, 5);
    }

    #[test]
    fn history_section_renders_entries_and_copy_clear_controls() {
        let mut model = granted_model();
        model.history = vec![
            HistoryView {
                id: 12,
                time: "12:45:01".into(),
                summary: "验证码 492013 · 【招商银行】".into(),
                is_otp: true,
            },
            HistoryView {
                id: 11,
                time: "12:44:20".into(),
                summary: "飞书 · Futaoj · test".into(),
                is_otp: false,
            },
        ];
        let page = page_payload(&model);
        validate_page_like_host(&page);
        let history_rows = page["sections"][3]["rows"].as_array().unwrap();
        assert_eq!(history_rows.len(), 3);
        assert_eq!(history_rows[0]["buttons"][0]["id"], ACTION_CLEAR_HISTORY);
        assert_eq!(history_rows[1]["buttons"][0]["id"], "copy_hist_12");
        assert_eq!(history_rows[1]["buttons"][0]["primary"], true);
        assert_eq!(history_rows[2]["buttons"][0]["id"], "copy_hist_11");
        assert!(history_rows[2]["buttons"][0].get("primary").is_none());
        assert_eq!(history_id_from_copy_action("copy_hist_12"), Some(12));
        assert_eq!(history_id_from_copy_action("copy_hist_abc"), None);
    }

    #[test]
    fn connect_action_ids_round_trip() {
        let id = connect_action_id("AA:BB:CC:DD:EE:FF");
        assert_eq!(id, "connect-aabbccddeeff");
        assert_eq!(
            address_from_connect_action(&id).as_deref(),
            Some("AA:BB:CC:DD:EE:FF")
        );
        assert_eq!(address_from_connect_action("connect-nope"), None);
    }
}
