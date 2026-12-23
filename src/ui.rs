// SPDX-License-Identifier: GPL-2.0-only
//! Neko Island bar/menu payloads and the native nekopage/1 sidebar document.
//!
//! Keeping these builders pure makes the host contract easy to unit-test even
//! though the BLE transport cannot run without Windows.

use serde_json::{json, Value};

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

pub const BAR_PERMISSION_MISSING: &str =
    "未开启「读取 iPhone 通知（ANCS）」授权 · 前往「设置 → 商店 → 已安装插件」开启";
pub const BAR_PAUSED: &str = "自动抓取已暂停 · 在托盘或侧栏页恢复";

#[derive(Debug, Clone, Default)]
pub struct NearbyView {
    pub address: String,
    pub name: String,
    pub rssi: i16,
    pub address_type: String,
}

#[derive(Debug, Clone, Default)]
pub struct PageModel {
    pub ancs_granted: bool,
    pub paused: bool,
    pub forward_all_notifications: bool,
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
    pub saved_address: Option<String>,
    pub saved_alias: Option<String>,
    pub feedback: String,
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

/// Builds the OTP capsule exactly as the Neko Island forward contract expects.
pub fn otp_bar_payload(code: &str, copied: bool, sender: &str) -> Value {
    let text = crate::otp::format_otp_bar(code, copied, sender);
    json!({
        "visible": true,
        "tone": "ok",
        "text": text,
        "actions": [
            {"id": ACTION_COPY_OTP, "label": "复制验证码", "primary": true},
            {"id": ACTION_DISMISS_OTP, "label": "关闭"}
        ]
    })
}

pub fn permission_bar_payload() -> Value {
    json!({
        "visible": true,
        "tone": "warn",
        "text": BAR_PERMISSION_MISSING,
        "actions": []
    })
}

pub fn paused_bar_payload() -> Value {
    json!({
        "visible": true,
        "tone": "warn",
        "text": BAR_PAUSED,
        "actions": [{"id": ACTION_TOGGLE_PAUSE, "label": "恢复抓取", "primary": true}]
    })
}

pub fn hidden_bar_payload() -> Value {
    json!({"visible": false})
}

pub fn menu_payload(has_active_code: bool, paused: bool) -> Value {
    json!({
        "tray": [
            {
                "id": ACTION_COPY_LAST,
                "label": "复制最近验证码",
                "enabled": has_active_code
            },
            {"id": ACTION_RECONNECT, "label": "重新连接 iPhone", "enabled": true},
            {
                "id": ACTION_TOGGLE_PAUSE,
                "label": if paused { "恢复自动抓取" } else { "暂停自动抓取" },
                "checked": paused,
                "enabled": true
            }
        ],
        "peer": []
    })
}

fn page_status(model: &PageModel) -> String {
    if !model.ancs_granted {
        return "未开启 ANCS 授权".to_string();
    }
    if model.paused {
        return "自动抓取已暂停".to_string();
    }
    if model.connected_address.is_some() {
        let name = model
            .connected_alias
            .as_deref()
            .filter(|value| !value.is_empty())
            .or(model.connected_address.as_deref())
            .unwrap_or("iPhone");
        return format!("已连接 · {}", sanitize_text(name, 40));
    }
    if model.connecting {
        return "正在连接 iPhone…".to_string();
    }
    if let Some(seconds) = model.waiting_retry_seconds {
        return format!("等待重连（{seconds} 秒）");
    }
    if model.manual_address.is_some() || model.saved_address.is_some() {
        return "等待连接已记住的 iPhone".to_string();
    }
    "等待 iPhone 连接或选择设备".to_string()
}

fn page_status_hint(model: &PageModel) -> Option<String> {
    if !model.ancs_granted {
        return Some("请先前往「设置 → 商店 → 已安装插件」开启 ANCS 授权。".to_string());
    }
    if model.paused {
        return Some("已暂停提取，可从托盘或本页恢复。".to_string());
    }
    if model.connected_address.is_some() {
        return None;
    }
    if model.connecting {
        return Some("请保持 iPhone 蓝牙开启并靠近电脑。".to_string());
    }
    if model.waiting_retry_seconds.is_some() {
        return Some("连接已断开，倒计时结束后自动重试。".to_string());
    }
    if model.manual_address.is_some() || model.saved_address.is_some() {
        return Some("等待自动重连，也可从下方重新选择设备。".to_string());
    }
    None
}

fn bluetooth_row(model: &PageModel) -> Value {
    if !model.bluetooth_on {
        return json!({
            "title": "蓝牙未开启",
            "hint": "请在 Windows 设置中打开蓝牙。"
        });
    }
    match model.bluetooth_peripheral {
        Some(false) => json!({
            "title": "蓝牙已开启",
            "hint": "不支持 BLE 外设角色，请通过扫描连接。"
        }),
        _ => json!({ "title": "蓝牙已开启" }),
    }
}

fn connection_section(model: &PageModel) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    let mut status_row = json!({"title": page_status(model)});
    if let Some(hint) = page_status_hint(model) {
        status_row["hint"] = json!(hint);
    }
    rows.push(status_row);
    rows.push(bluetooth_row(model));
    rows.push(json!({
        "title": if model.forward_all_notifications {
            "转发模式 · 转发所有通知"
        } else {
            "转发模式 · 仅转发验证码"
        }
    }));
    if model.manual_invalid {
        rows.push(json!({
            "title": "手动地址格式无效",
            "hint": "deviceAddress 需为 AA:BB:CC:DD:EE:FF"
        }));
    }
    if let Some(address) = &model.manual_address {
        rows.push(json!({
            "title": "手动指定的 iPhone",
            "hint": address
        }));
    }
    if let Some(address) = &model.connected_address {
        let name = model.connected_alias.as_deref().unwrap_or("iPhone");
        rows.push(json!({
            "title": format!("当前连接 · {}", sanitize_text(name, 48)),
            "hint": format!("ANCS 已就绪 · {}", address)
        }));
    }
    rows.push(json!({
        "title": "快捷操作",
        "buttons": [
            {"id": ACTION_RECONNECT, "label": "重新连接", "primary": true, "disabled": model.connecting},
            {"id": ACTION_TOGGLE_PAUSE, "label": if model.paused { "恢复抓取" } else { "暂停抓取" }}
        ]
    }));
    json!({"title": "连接状态", "rows": rows})
}

fn steps_section() -> Value {
    json!({
        "title": "使用步骤",
        "rows": [
            {
                "title": "1. 配对并靠近电脑",
                "hint": "开启 Windows 与 iPhone 蓝牙，并保持 iPhone 靠近电脑。"
            },
            {
                "title": "2. 绑定设备",
                "hint": format!(
                    "点击下方设备右侧「连接」；或用 LightBlue 连接本机，向服务 {} 的特征 {} 写入任意字节（如 01）。",
                    BIND_SERVICE_UUID, BIND_CHARACTERISTIC_UUID
                )
            },
            {
                "title": "3. 开启「共享系统通知」",
                "hint": "在 iPhone「设置 → 蓝牙 → 电脑右侧 ⓘ」打开「共享系统通知」，并允许显示通知预览。"
            }
        ]
    })
}

fn nearby_section(model: &PageModel) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    let mut header = json!({
        "title": if model.scanning { "正在扫描附近的 Apple BLE 设备…" } else { "附近设备扫描已停止" },
        "buttons": [{
            "id": ACTION_SCAN_REFRESH,
            "label": if model.scanning { "重新扫描" } else { "开始扫描" },
            "primary": !model.scanning,
            "disabled": model.connecting || model.paused
        }]
    });
    if model.scanning {
        header["hint"] = json!("保持 iPhone 亮屏并靠近电脑，点击右侧「连接」");
    }
    rows.push(header);
    if model.nearby.is_empty() {
        rows.push(json!({
            "title": if model.scanning { "暂未发现 Apple 设备" } else { "暂无扫描结果" }
        }));
    } else {
        for device in model.nearby.iter().take(5) {
            let name = if device.name.trim().is_empty() {
                "Apple BLE 设备".to_string()
            } else {
                sanitize_text(&device.name, 60)
            };
            let button_id = connect_action_id(&device.address);
            rows.push(json!({
                "title": format!("{} · {} dBm", name, device.rssi),
                "hint": format!("{} · {}", device.address, device.address_type),
                "buttons": [{
                    "id": button_id,
                    "label": "连接",
                    "primary": true,
                    "disabled": model.connecting || model.paused
                }]
            }));
        }
    }
    json!({"title": "附近的 Apple BLE 设备", "rows": rows})
}

fn saved_section(model: &PageModel) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    if let Some(address) = &model.saved_address {
        let name = model
            .saved_alias
            .as_deref()
            .filter(|alias| !alias.trim().is_empty())
            .unwrap_or("已记住的 iPhone");
        rows.push(json!({
            "title": sanitize_text(name, 60),
            "hint": address,
            "buttons": [{
                "id": ACTION_FORGET_DEVICE,
                "label": "解绑当前 iPhone",
                "disabled": model.connecting
            }]
        }));
    } else {
        rows.push(json!({
            "title": "尚未记住 iPhone"
        }));
    }
    json!({"title": "已记住的 iPhone", "rows": rows})
}

pub fn page_payload(model: &PageModel) -> Value {
    let mut sections: Vec<Value> = Vec::new();
    if model.ancs_granted {
        sections.push(connection_section(model));
        sections.push(steps_section());
        sections.push(nearby_section(model));
        sections.push(saved_section(model));
    } else {
        sections.push(json!({
            "title": "需要 ANCS 授权",
            "rows": [
                {
                    "title": "读取 iPhone 通知（ANCS）尚未授权",
                    "hint": "请前往「设置 → 商店 → 已安装插件」，开启本插件的「读取 iPhone 通知（ANCS）」授权。"
                }
            ]
        }));
        sections.push(steps_section());
    }

    json!({
        "schema": "nekopage/1",
        "route": "ancs-otp",
        "icon": "phone",
        "message": sanitize_text(&model.feedback, 512),
        "sections": sections,
        "footer": {"id": ACTION_TEST_OTP, "label": "测试验证码"}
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
        let mut rows = 0usize;
        for section in sections {
            assert!(section["title"].as_str().unwrap_or("").len() <= 160);
            for row in section["rows"].as_array().unwrap() {
                rows += 1;
                let title = row["title"].as_str().unwrap_or("");
                let hint = row["hint"].as_str().unwrap_or("");
                assert!(title.chars().count() <= 120);
                assert!(hint.len() <= 1024);
                let buttons = row["buttons"].as_array().map(Vec::as_slice).unwrap_or(&[]);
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
    fn otp_bar_has_stable_contract_and_fits_host_limit() {
        let bar = otp_bar_payload(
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
        let bar = otp_bar_payload("492013", false, "【招商银行】");
        let text = bar["text"].as_str().unwrap();
        assert_eq!(text, "验证码 492013 · 【招商银行】");
        assert!(!text.contains("已复制"));
    }

    #[test]
    fn permission_and_paused_bars_warn() {
        let permission = permission_bar_payload();
        assert_eq!(permission["tone"], "warn");
        assert!(permission["text"]
            .as_str()
            .unwrap()
            .contains("设置 → 商店 → 已安装插件"));
        assert!(permission["text"]
            .as_str()
            .unwrap()
            .contains("读取 iPhone 通知（ANCS）"));
        let paused = paused_bar_payload();
        assert_eq!(paused["tone"], "warn");
        assert_eq!(paused["actions"][0]["id"], "toggle_pause");
    }

    #[test]
    fn menu_has_three_tray_items_with_enabled_and_checked_state() {
        let menu = menu_payload(false, true);
        let tray = menu["tray"].as_array().unwrap();
        assert_eq!(tray.len(), 3);
        assert_eq!(tray[0]["id"], "copy_last");
        assert_eq!(tray[0]["enabled"], false);
        assert_eq!(tray[1]["id"], "reconnect");
        assert_eq!(tray[2]["id"], "toggle_pause");
        assert_eq!(tray[2]["checked"], true);
        let menu = menu_payload(true, false);
        assert_eq!(menu["tray"][0]["enabled"], true);
        assert_eq!(menu["tray"][2]["checked"], false);
    }

    #[test]
    fn granted_page_matches_the_host_schema_and_includes_controls() {
        let page = page_payload(&granted_model());
        validate_page_like_host(&page);
        let text = page.to_string();
        assert!(!text.contains("读取 iPhone 通知（ANCS）"));
        assert!(text.contains("附近的 Apple BLE 设备"));
        assert!(text.contains("共享系统通知"));
        assert!(text.contains("测试验证码"));
        assert!(text.contains("解绑当前 iPhone"));
        assert!(text.contains("connect-aabbccddeeff"));
        assert!(text.contains("重新连接"));
        assert!(text.contains("暂停抓取"));
        assert!(text.contains("转发模式 · 仅转发验证码"));
        assert!(text.contains("AA:BB:CC:DD:EE:FF"));
    }

    #[test]
    fn page_reflects_all_notifications_forward_mode() {
        let mut model = granted_model();
        model.forward_all_notifications = true;
        let page = page_payload(&model);
        validate_page_like_host(&page);
        let text = page.to_string();
        assert!(text.contains("转发模式 · 转发所有通知"));
        assert!(!text.contains("转发模式 · 仅转发验证码"));
    }

    #[test]
    fn ungranted_page_explains_exact_settings_path_and_does_not_list_devices() {
        let page = page_payload(&PageModel {
            ancs_granted: false,
            feedback: "等待授权".into(),
            ..PageModel::default()
        });
        validate_page_like_host(&page);
        let text = page.to_string();
        assert!(text.contains("设置 → 商店 → 已安装插件"));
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
        let rows = page["sections"][2]["rows"].as_array().unwrap();
        let connect_buttons = rows
            .iter()
            .filter_map(|row| row["buttons"].as_array())
            .flatten()
            .filter(|button| button["id"].as_str().unwrap_or("").starts_with("connect-"))
            .count();
        assert_eq!(connect_buttons, 5);
    }

    #[test]
    fn paused_connecting_and_retry_statuses_are_visible() {
        let mut model = granted_model();
        model.paused = true;
        assert!(page_payload(&model).to_string().contains("自动抓取已暂停"));
        model.paused = false;
        model.connecting = true;
        assert!(page_payload(&model).to_string().contains("正在连接 iPhone"));
        model.connecting = false;
        model.connected_address = None;
        model.waiting_retry_seconds = Some(5);
        let page = page_payload(&model);
        assert!(page.to_string().contains("等待重连（5 秒）"));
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
        assert_eq!(address_from_connect_action("reconnect"), None);
    }
}
