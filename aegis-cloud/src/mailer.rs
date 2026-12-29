//! Resend REST API email sender for 6-digit OTP verification & password resets.
//! Never returns or logs plaintext OTP codes in HTTP responses.

use crate::config::AppConfig;
use reqwest::Client;
use serde_json::json;

const RESEND_API_URL: &str = "https://api.resend.com/emails";

#[derive(Debug)]
pub enum MailerError {
    NotConfigured,
    SendFailed(String),
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn build_otp_html(title: &str, greeting: &str, intro: &str, code: &str, ttl_mins: i64, footer: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head>
<body style="margin:0;padding:32px 16px;background:#0b0d12;color:#f4f4f5;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;">
  <table role="presentation" width="100%" cellspacing="0" cellpadding="0" style="max-width:460px;margin:0 auto;background:#14171f;border:1px solid #272a36;border-radius:18px;overflow:hidden;">
    <tr>
      <td style="padding:28px 28px 12px 28px;">
        <div style="font-size:13px;font-weight:700;letter-spacing:0.6px;color:#a1a1aa;text-transform:uppercase;">AegisPC</div>
        <h1 style="margin:10px 0 0 0;font-size:20px;font-weight:700;color:#ffffff;">{title}</h1>
      </td>
    </tr>
    <tr>
      <td style="padding:4px 28px 24px 28px;font-size:14px;line-height:1.55;color:#d4d4d8;">
        <p style="margin:0 0 10px 0;">{greeting}</p>
        <p style="margin:0 0 20px 0;">{intro}</p>
        <div style="background:#0c0e14;border:1px solid #2e3240;border-radius:14px;padding:18px;text-align:center;margin:0 0 20px 0;">
          <span style="font-family:'SF Mono',Consolas,'Courier New',monospace;font-size:28px;font-weight:700;letter-spacing:6px;color:#ffffff;">{code}</span>
        </div>
        <p style="margin:0 0 8px 0;font-size:12.5px;color:#a1a1aa;">This code expires in <strong style="color:#e4e4e7;">{ttl_mins} minutes</strong>.</p>
        <p style="margin:0;font-size:12px;color:#71717a;">{footer}</p>
      </td>
    </tr>
  </table>
</body>
</html>"#,
        title = escape_html(title),
        greeting = escape_html(greeting),
        intro = escape_html(intro),
        code = escape_html(code),
        ttl_mins = ttl_mins,
        footer = escape_html(footer),
    )
}

async fn send_resend_email(
    http: &Client,
    config: &AppConfig,
    to: &str,
    subject: &str,
    html: &str,
    text: &str,
) -> Result<(), MailerError> {
    let Some(ref api_key) = config.resend_api_key else {
        tracing::warn!(
            "RESEND_API_KEY is not configured — email to '{}' could not be sent.",
            to
        );
        return Err(MailerError::NotConfigured);
    };

    let resp = http
        .post(RESEND_API_URL)
        .bearer_auth(api_key)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&json!({
            "from": config.email_from,
            "to": [to],
            "subject": subject,
            "html": html,
            "text": text,
        }))
        .send()
        .await
        .map_err(|e| MailerError::SendFailed(format!("Resend network error: {e}")))?;

    if !resp.status().is_success() {
        let code = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(200).collect();
        tracing::warn!("Resend API error ({code}): {snippet}");
        return Err(MailerError::SendFailed(format!(
            "Email provider rejected message (HTTP {code})."
        )));
    }
    Ok(())
}

pub async fn send_verification_otp(
    http: &Client,
    config: &AppConfig,
    email: &str,
    name: &str,
    code: &str,
) -> Result<(), MailerError> {
    let subject = format!("Your AegisPC verification code: {code}");
    let greeting = format!("Hi {},", name.trim());
    let intro = "Use the 6-digit code below to verify your email address and unlock 45 daily Aegis AI requests.";
    let footer = "If you did not create an AegisPC account, you can safely ignore this email.";
    let html = build_otp_html(
        "Verify your email",
        &greeting,
        intro,
        code,
        config.otp_ttl_minutes,
        footer,
    );
    let text = format!(
        "{greeting}\n\n{intro}\n\nVerification code: {code}\n\nThis code expires in {} minutes.\n\n{footer}",
        config.otp_ttl_minutes
    );
    send_resend_email(http, config, email, &subject, &html, &text).await
}

pub async fn send_password_reset_otp(
    http: &Client,
    config: &AppConfig,
    email: &str,
    code: &str,
) -> Result<(), MailerError> {
    let subject = "Reset your AegisPC password";
    let greeting = "Hello,";
    let intro = "Enter the 6-digit code below in AegisPC to reset your account password.";
    let footer = "If you did not request a password reset, you can safely ignore this email.";
    let html = build_otp_html(
        "Reset your password",
        greeting,
        intro,
        code,
        config.otp_ttl_minutes,
        footer,
    );
    let text = format!(
        "{greeting}\n\n{intro}\n\nReset code: {code}\n\nThis code expires in {} minutes.\n\n{footer}",
        config.otp_ttl_minutes
    );
    send_resend_email(http, config, email, subject, &html, &text).await
}
