//! Bi-directional E2EE device messages (Phone <-> PC), sanitization, and Windows native toasts.

use crate::db::DbRelayMessage;
use crate::i18n::tr;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::AppHandle;
use uuid::Uuid;

pub const MAX_TITLE_CHARS: usize = 80;
pub const MAX_BODY_CHARS: usize = 500;
pub const MAX_SENDER_CHARS: usize = 64;
pub const MAX_MESSAGE_ID_CHARS: usize = 64;
pub const MAX_STORED_MESSAGES: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayMessage {
    pub message_id: String,
    pub direction: String,
    pub mobile_device_id: String,
    pub sender_name: String,
    pub title: String,
    pub body: String,
    pub urgent: bool,
    pub timestamp_ms: i64,
}

impl From<DbRelayMessage> for RelayMessage {
    fn from(v: DbRelayMessage) -> Self {
        Self {
            message_id: v.message_id,
            direction: v.direction,
            mobile_device_id: v.mobile_device_id,
            sender_name: v.sender_name,
            title: v.title,
            body: v.body,
            urgent: v.urgent,
            timestamp_ms: v.timestamp_ms,
        }
    }
}

impl From<&RelayMessage> for DbRelayMessage {
    fn from(v: &RelayMessage) -> Self {
        Self {
            message_id: v.message_id.clone(),
            direction: v.direction.clone(),
            mobile_device_id: v.mobile_device_id.clone(),
            sender_name: v.sender_name.clone(),
            title: v.title.clone(),
            body: v.body.clone(),
            urgent: v.urgent,
            timestamp_ms: v.timestamp_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedIncomingMessage {
    pub message_id: String,
    pub title: String,
    pub body: String,
    pub urgent: bool,
    pub sender_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedOutgoingMessage {
    pub message_id: String,
    pub title: String,
    pub body: String,
    pub urgent: bool,
}

pub fn sanitize_message_text(raw: &str, max_chars: usize, allow_newlines: bool) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c == '\r' {
                ' '
            } else if c == '\n' {
                if allow_newlines { '\n' } else { ' ' }
            } else if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    cleaned.trim().chars().take(max_chars).collect()
}

/// Validates and sanitizes an incoming `send_message` E2EE RPC from a paired phone.
/// Allowed whenever the phone is paired and `cloud_remote_enabled` is true (does NOT require `allowRemoteControl`).
pub fn validate_incoming_send_message(
    params: &Value,
    default_sender: &str,
    cloud_remote_enabled: bool,
) -> Result<ValidatedIncomingMessage, Value> {
    if !cloud_remote_enabled {
        return Err(json!({
            "ok": false,
            "errorCode": "CLOUD_REMOTE_DISABLED",
            "error": "Cloud Remote is turned off on this PC."
        }));
    }

    let raw_body = params.get("body").and_then(|v| v.as_str()).unwrap_or("");
    let body = sanitize_message_text(raw_body, MAX_BODY_CHARS, true);
    if body.is_empty() {
        return Err(json!({
            "ok": false,
            "errorCode": "INVALID_MESSAGE",
            "error": "Message body cannot be empty."
        }));
    }

    let raw_title = params.get("title").and_then(|v| v.as_str()).unwrap_or("");
    let sanitized_title = sanitize_message_text(raw_title, MAX_TITLE_CHARS, false);
    let title = if sanitized_title.is_empty() {
        tr("Message from Phone", "Pesan dari HP").to_string()
    } else {
        sanitized_title
    };

    let raw_sender = params
        .get("senderName")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let sanitized_sender = sanitize_message_text(raw_sender, MAX_SENDER_CHARS, false);
    let sender_name = if !sanitized_sender.is_empty() {
        sanitized_sender
    } else {
        let fallback = sanitize_message_text(default_sender, MAX_SENDER_CHARS, false);
        if fallback.is_empty() {
            "Phone".to_string()
        } else {
            fallback
        }
    };

    let raw_id = params
        .get("messageId")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let sanitized_id = sanitize_message_text(raw_id, MAX_MESSAGE_ID_CHARS, false);
    let message_id = if sanitized_id.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        sanitized_id
    };

    let urgent = params
        .get("urgent")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    Ok(ValidatedIncomingMessage {
        message_id,
        title,
        body,
        urgent,
        sender_name,
    })
}

pub fn validate_outgoing_device_message(
    title: &str,
    body: &str,
    urgent: bool,
) -> Result<ValidatedOutgoingMessage, String> {
    let clean_body = sanitize_message_text(body, MAX_BODY_CHARS, true);
    if clean_body.is_empty() {
        return Err("Message body cannot be empty.".to_string());
    }
    let clean_title = sanitize_message_text(title, MAX_TITLE_CHARS, false);
    let final_title = if clean_title.is_empty() {
        tr("Message from PC", "Pesan dari PC").to_string()
    } else {
        clean_title
    };
    Ok(ValidatedOutgoingMessage {
        message_id: Uuid::new_v4().to_string(),
        title: final_title,
        body: clean_body,
        urgent,
    })
}

pub fn build_outgoing_device_message_payload(
    message_id: &str,
    title: &str,
    body: &str,
    urgent: bool,
    sender_name: &str,
    sent_at: i64,
) -> Value {
    json!({
        "event": "device_message",
        "messageId": message_id,
        "title": title,
        "body": body,
        "urgent": urgent,
        "senderName": sender_name,
        "sentAt": sent_at
    })
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn show_windows_relay_toast(toast_title: String, toast_body: String, urgent: bool) {
    std::thread::Builder::new()
        .name("aegis-relay-toast".to_string())
        .spawn(move || {
            let xml_title = escape_xml(&sanitize_message_text(&toast_title, 120, false));
            let xml_body = escape_xml(&sanitize_message_text(&toast_body, 280, false));
            let duration = if urgent { "long" } else { "short" };
            // User-supplied text is passed strictly through env vars; script is a static literal.
            const TOAST_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$title = [Environment]::GetEnvironmentVariable('AEGIS_TOAST_TITLE')
$msg = [Environment]::GetEnvironmentVariable('AEGIS_TOAST_MESSAGE')
$dur = [Environment]::GetEnvironmentVariable('AEGIS_TOAST_DURATION')
$xmlStr = @'
<toast duration="__DUR__">
  <visual>
    <binding template="ToastGeneric">
      <text>__TITLE__</text>
      <text>__MESSAGE__</text>
    </binding>
  </visual>
  <audio src="ms-winsoundevent:Notification.Default" />
</toast>
'@
$xmlStr = $xmlStr.Replace('__DUR__', $dur).Replace('__TITLE__', $title).Replace('__MESSAGE__', $msg)
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml($xmlStr)
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml
$appId = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($appId).Show($toast)
"#;
            // `hidden_command` applies `.creation_flags(0x08000000)` (CREATE_NO_WINDOW).
            let _ = crate::monitor::hidden_command("powershell")
                .env("AEGIS_TOAST_TITLE", xml_title)
                .env("AEGIS_TOAST_MESSAGE", xml_body)
                .env("AEGIS_TOAST_DURATION", duration)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    TOAST_SCRIPT,
                ])
                .output();
        })
        .ok();
}

/// Shows a Windows native Toast Notification for an incoming phone message.
pub fn show_device_message_toast(
    app: &AppHandle,
    sender_name: &str,
    title: &str,
    body: &str,
    urgent: bool,
) {
    let heading = format!("{sender_name} · {title}");
    #[cfg(target_os = "windows")]
    {
        let installed = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("uninstall.exe").exists()))
            .unwrap_or(false);
        if installed {
            use tauri_plugin_notification::NotificationExt;
            if app
                .notification()
                .builder()
                .title(&heading)
                .body(body)
                .show()
                .is_err()
            {
                show_windows_relay_toast(heading, body.to_string(), urgent);
            }
        } else {
            show_windows_relay_toast(heading, body.to_string(), urgent);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = urgent;
        use tauri_plugin_notification::NotificationExt;
        let _ = app
            .notification()
            .builder()
            .title(&heading)
            .body(body)
            .show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_truncates_incoming_send_message() {
        let long_title = "T".repeat(120);
        let long_body = "B".repeat(650);
        let params = json!({
            "messageId": "msg-123",
            "title": long_title,
            "body": long_body,
            "urgent": true,
            "senderName": "Infinix X6873"
        });
        let valid = validate_incoming_send_message(&params, "Fallback Phone", true)
            .expect("must accept valid message");
        assert_eq!(valid.message_id, "msg-123");
        assert_eq!(valid.title.chars().count(), MAX_TITLE_CHARS);
        assert_eq!(valid.body.chars().count(), MAX_BODY_CHARS);
        assert!(valid.urgent);
        assert_eq!(valid.sender_name, "Infinix X6873");
    }

    #[test]
    fn rejects_send_message_when_cloud_remote_disabled_or_body_empty() {
        let disabled = validate_incoming_send_message(
            &json!({ "title": "Hi", "body": "Hello" }),
            "Phone",
            false,
        )
        .expect_err("must reject when cloud remote disabled");
        assert_eq!(disabled["errorCode"], "CLOUD_REMOTE_DISABLED");

        let empty = validate_incoming_send_message(
            &json!({ "title": "Hi", "body": "   \n\t  " }),
            "Phone",
            true,
        )
        .expect_err("must reject empty body");
        assert_eq!(empty["errorCode"], "INVALID_MESSAGE");
    }

    #[test]
    fn builds_outgoing_device_message_event_contract() {
        let payload = build_outgoing_device_message_payload(
            "uuid-1",
            "PC Notice",
            "Render finished!",
            true,
            "DESKTOP-TEST",
            1_767_300_000_000,
        );
        assert_eq!(payload["event"], "device_message");
        assert_eq!(payload["messageId"], "uuid-1");
        assert_eq!(payload["title"], "PC Notice");
        assert_eq!(payload["body"], "Render finished!");
        assert_eq!(payload["urgent"], true);
        assert_eq!(payload["senderName"], "DESKTOP-TEST");
        assert_eq!(payload["sentAt"], 1_767_300_000_000i64);
    }
}
