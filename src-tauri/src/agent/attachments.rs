//! Local Multimodal Attachment Handling & Pure-Rust Document Extractor (`src-tauri/src/agent/attachments.rs`).
//! Supports:
//! - Documents: `.pdf`, `.docx`, `.xlsx`, `.xls`, `.ods`, `.csv`, `.tsv`, `.md`, `.txt`, `.log`,
//!   `.json`, `.yml`, `.yaml`, `.xml`, `.ini`, `.cfg`, `.toml`, `.rs`, `.ts`, `.tsx`, `.js`,
//!   `.jsx`, `.py`, `.html`, `.css`, `.sql`.
//! - Images & Video Keyframes: OpenAI-compatible multimodal `content` array assembly,
//!   lightweight SQLite metadata sanitization, history placeholder compaction, and
//!   graceful 1x vision-rejection fallback detection.

use crate::tools::denylist::sanitize_user_path;
use base64::{engine::general_purpose::STANDARD as BASE64_STD, Engine};
use calamine::{open_workbook_auto_from_rs, Data, Reader};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Cursor, Read};
use std::panic::{catch_unwind, AssertUnwindSafe};
use zip::ZipArchive;

pub const MAX_DOC_BYTES: usize = 20 * 1024 * 1024; // 20 MB
pub const MAX_EXTRACTED_CHARS: usize = 14_000;
pub const MAX_PREVIEW_CHARS: usize = 400;
pub const MAX_DOCX_XML_BYTES: u64 = 16 * 1024 * 1024; // zip-bomb protection
pub const MAX_EXCEL_SHEETS: usize = 5;
pub const MAX_EXCEL_ROWS_PER_SHEET: usize = 120;
pub const MAX_EXCEL_COLS_PER_ROW: usize = 24;
const MAX_DB_PREVIEW_DATA_URL_BYTES: usize = 64 * 1024;
const MAX_DB_KEYFRAME_PREVIEW_BYTES: usize = 28 * 1024;

const TEXT_EXTENSIONS: &[&str] = &[
    "csv", "tsv", "md", "markdown", "txt", "log", "json", "yml", "yaml", "xml", "ini", "cfg",
    "toml", "rs", "ts", "tsx", "js", "jsx", "py", "html", "css", "sql",
];

const EXCEL_EXTENSIONS: &[&str] = &["xlsx", "xls", "ods"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedDocumentDto {
    pub file_name: String,
    pub extension: String,
    pub size_bytes: usize,
    pub text: String,
    pub preview: String,
    pub truncated: bool,
    pub char_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Incoming attachment payload from the frontend composer for a live chat turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAttachmentInput {
    pub id: String,
    /// `"image" | "video" | "document"`
    pub kind: String,
    pub file_name: String,
    pub mime_type: String,
    pub size_bytes: usize,
    #[serde(default)]
    pub preview_data_url: Option<String>,
    #[serde(default)]
    pub media_data_urls: Vec<String>,
    #[serde(default)]
    pub keyframe_previews: Vec<String>,
    #[serde(default)]
    pub extracted_text: Option<String>,
    #[serde(default)]
    pub extracted_preview: Option<String>,
    #[serde(default)]
    pub warning: Option<String>,
    #[serde(default)]
    pub duration_secs: Option<f64>,
}

/// Lightweight attachment metadata persisted in SQLite `chat_messages.attachments_json`.
/// Never stores raw full-resolution images, full videos, or full 14 KB document bodies.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAttachmentMeta {
    pub id: String,
    pub kind: String,
    pub file_name: String,
    pub mime_type: String,
    pub size_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_data_url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframe_previews: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extracted_preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    #[serde(default)]
    pub keyframe_count: usize,
}

pub fn utf8_truncate(input: &str, max_chars: usize) -> (String, bool) {
    let mut count = 0usize;
    for (byte_idx, _) in input.char_indices() {
        if count == max_chars {
            return (input[..byte_idx].to_string(), true);
        }
        count += 1;
    }
    (input.to_string(), false)
}

pub fn is_supported_document_extension(ext: &str) -> bool {
    let lower = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    lower == "pdf"
        || lower == "docx"
        || EXCEL_EXTENSIONS.contains(&lower.as_str())
        || TEXT_EXTENSIONS.contains(&lower.as_str())
}

/// Returns a basename-only attachment name, rejecting path traversal and absolute/UNC paths.
pub fn sanitize_attachment_file_name(file_name: &str) -> Result<String, String> {
    let trimmed = file_name.trim();
    if trimmed.is_empty() {
        return Err("Attachment file name is empty.".to_string());
    }
    if trimmed.contains('\0') {
        return Err("Attachment file name contains an illegal NUL byte.".to_string());
    }
    let normalized = trimmed.replace('/', "\\");
    if normalized.contains("..")
        || normalized.contains('\\')
        || normalized.contains(':')
        || normalized.starts_with("\\\\")
    {
        return Err("Attachment file name must not contain paths or traversal sequences.".to_string());
    }
    let base = std::path::Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim();
    if base.is_empty() || base == "." || base == ".." {
        return Err("Attachment file name is invalid.".to_string());
    }
    Ok(base.to_string())
}

fn extract_extension(file_name: &str) -> String {
    std::path::Path::new(file_name)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

fn decode_xml_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            if entity.len() <= 12 {
                let decoded = match entity {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                        u32::from_str_radix(&entity[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                    }
                    _ if entity.starts_with('#') => {
                        entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    rest = &after[semi + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Converts WordprocessingML (`word/document.xml`) into readable plain text.
pub fn parse_docx_xml_to_text(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 4);
    let mut i = 0usize;
    let bytes = xml.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = xml[i..].find('>') {
                let tag = xml[i + 1..i + rel_end].trim();
                let tag_lower = tag.to_ascii_lowercase();
                if tag_lower.starts_with("/w:p")
                    || tag_lower == "w:br"
                    || tag_lower == "w:br/"
                    || tag_lower.starts_with("w:br ")
                    || tag_lower == "w:cr/"
                    || tag_lower == "w:cr"
                    || tag_lower.starts_with("/w:tr")
                {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                } else if tag_lower == "w:tab/"
                    || tag_lower == "w:tab"
                    || tag_lower.starts_with("/w:tc")
                {
                    out.push('\t');
                }
                i += rel_end + 1;
                continue;
            }
        }
        if let Some(next_lt) = xml[i..].find('<') {
            let chunk = &xml[i..i + next_lt];
            if !chunk.is_empty() {
                out.push_str(&decode_xml_entities(chunk));
            }
            i += next_lt;
        } else {
            out.push_str(&decode_xml_entities(&xml[i..]));
            break;
        }
    }

    // Collapse excessive blank lines cleanly
    let mut cleaned = Vec::new();
    let mut empty_run = 0u8;
    for line in out.lines() {
        let trimmed_end = line.trim_end();
        if trimmed_end.trim().is_empty() {
            empty_run += 1;
            if empty_run <= 1 && !cleaned.is_empty() {
                cleaned.push(String::new());
            }
        } else {
            empty_run = 0;
            cleaned.push(trimmed_end.to_string());
        }
    }
    cleaned.join("\n").trim().to_string()
}

fn extract_docx_bytes(bytes: &[u8]) -> Result<(String, Option<String>), String> {
    let cursor = Cursor::new(bytes);
    let mut archive =
        ZipArchive::new(cursor).map_err(|e| format!("Invalid DOCX archive: {e}"))?;
    let entry = archive
        .by_name("word/document.xml")
        .map_err(|_| "DOCX file does not contain word/document.xml.".to_string())?;
    if entry.size() > MAX_DOCX_XML_BYTES {
        return Err("DOCX document XML exceeds the safe extraction limit (16 MB).".to_string());
    }
    let mut xml = String::new();
    entry
        .take(MAX_DOCX_XML_BYTES)
        .read_to_string(&mut xml)
        .map_err(|e| format!("Failed to read DOCX text XML: {e}"))?;
    Ok((parse_docx_xml_to_text(&xml), Some("DOCX".to_string())))
}

fn format_excel_cell(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.replace(['\r', '\n'], " ").trim().to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{f:.0}")
            } else {
                format!("{f}")
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => dt.to_string(),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#ERR:{e:?}"),
    }
}

fn extract_excel_bytes(bytes: &[u8]) -> Result<(String, Option<String>), String> {
    let cursor = Cursor::new(bytes);
    let mut workbook = open_workbook_auto_from_rs(cursor)
        .map_err(|e| format!("Failed to open spreadsheet: {e}"))?;
    let sheet_names = workbook.sheet_names();
    let total_sheets = sheet_names.len();
    let mut sections = Vec::new();
    let mut parsed_sheets = 0usize;

    for name in sheet_names.into_iter().take(MAX_EXCEL_SHEETS) {
        if let Ok(range) = workbook.worksheet_range(&name) {
            parsed_sheets += 1;
            let mut lines = Vec::new();
            lines.push(format!("### Sheet: {name}"));
            let total_rows = range.height();
            for row in range.rows().take(MAX_EXCEL_ROWS_PER_SHEET) {
                let cells: Vec<String> = row
                    .iter()
                    .take(MAX_EXCEL_COLS_PER_ROW)
                    .map(format_excel_cell)
                    .collect();
                if cells.iter().all(|c| c.is_empty()) {
                    continue;
                }
                lines.push(cells.join(" | "));
            }
            if total_rows > MAX_EXCEL_ROWS_PER_SHEET {
                lines.push(format!(
                    "... ({} more rows omitted)",
                    total_rows - MAX_EXCEL_ROWS_PER_SHEET
                ));
            }
            sections.push(lines.join("\n"));
        }
    }

    let detail = if total_sheets > MAX_EXCEL_SHEETS {
        format!("{parsed_sheets}/{total_sheets} sheets")
    } else {
        format!("{parsed_sheets} sheet(s)")
    };
    Ok((sections.join("\n\n"), Some(detail)))
}

fn extract_pdf_bytes(bytes: &[u8]) -> Result<(String, Option<String>, Option<String>), String> {
    let owned = bytes.to_vec();
    let res = catch_unwind(AssertUnwindSafe(move || {
        pdf_extract::extract_text_from_mem(&owned)
    }));

    match res {
        Ok(Ok(text)) => {
            let trimmed = text.trim().to_string();
            let char_len = trimmed.chars().count();
            let warning = if char_len < 20 {
                Some("scanned_pdf".to_string())
            } else {
                None
            };
            Ok((trimmed, warning, Some("PDF".to_string())))
        }
        Ok(Err(e)) => Err(format!("Failed to extract PDF text: {e}")),
        Err(_) => Err("PDF parser encountered an unsupported structure.".to_string()),
    }
}

pub fn extract_document_bytes(file_name: &str, bytes: &[u8]) -> Result<ExtractedDocumentDto, String> {
    if bytes.is_empty() {
        return Err("Attached file is empty.".to_string());
    }
    if bytes.len() > MAX_DOC_BYTES {
        return Err(format!(
            "Document exceeds the 20 MB limit ({:.1} MB).",
            bytes.len() as f64 / (1024.0 * 1024.0)
        ));
    }

    let safe_name = sanitize_attachment_file_name(file_name)?;
    let ext = extract_extension(&safe_name);
    if !is_supported_document_extension(&ext) {
        return Err(format!(
            "Unsupported document format '.{ext}'. Supported: PDF, DOCX, XLSX, XLS, ODS, CSV, MD, TXT, LOG, JSON, YAML, XML, INI, TOML, and source code files."
        ));
    }

    let (raw_text, warning, detail) = if ext == "pdf" {
        extract_pdf_bytes(bytes)?
    } else if ext == "docx" {
        let (t, d) = extract_docx_bytes(bytes)?;
        (t, None, d)
    } else if EXCEL_EXTENSIONS.contains(&ext.as_str()) {
        let (t, d) = extract_excel_bytes(bytes)?;
        (t, None, d)
    } else {
        let t = String::from_utf8_lossy(bytes).into_owned();
        (t, None, Some(ext.to_ascii_uppercase()))
    };

    let sanitized = sanitize_user_path(&raw_text);
    let char_count = sanitized.chars().count();
    let (truncated_text, truncated) = utf8_truncate(&sanitized, MAX_EXTRACTED_CHARS);
    let (preview_raw, _) = utf8_truncate(truncated_text.trim(), MAX_PREVIEW_CHARS);
    let preview = preview_raw.replace(['\r', '\n'], " ").trim().to_string();

    Ok(ExtractedDocumentDto {
        file_name: sanitize_user_path(&safe_name),
        extension: ext,
        size_bytes: bytes.len(),
        text: truncated_text,
        preview,
        truncated,
        char_count,
        warning,
        detail,
    })
}

pub fn sanitize_attachment_for_db(input: &ChatAttachmentInput) -> ChatAttachmentMeta {
    let preview_data_url = input
        .preview_data_url
        .as_deref()
        .filter(|s| s.starts_with("data:image/") && s.len() <= MAX_DB_PREVIEW_DATA_URL_BYTES)
        .map(|s| s.to_string());

    let keyframe_previews: Vec<String> = input
        .keyframe_previews
        .iter()
        .filter(|s| s.starts_with("data:image/") && s.len() <= MAX_DB_KEYFRAME_PREVIEW_BYTES)
        .take(6)
        .cloned()
        .collect();

    let extracted_preview = input
        .extracted_preview
        .as_deref()
        .or(input.extracted_text.as_deref())
        .map(|s| {
            let clean = sanitize_user_path(s.trim());
            let (short, _) = utf8_truncate(&clean, MAX_PREVIEW_CHARS);
            short
        })
        .filter(|s| !s.is_empty());

    let keyframe_count = if input.kind == "video" {
        input.media_data_urls.len().max(keyframe_previews.len())
    } else {
        0
    };

    ChatAttachmentMeta {
        id: input.id.clone(),
        kind: input.kind.clone(),
        file_name: sanitize_attachment_file_name(&input.file_name)
            .map(|n| sanitize_user_path(&n))
            .unwrap_or_else(|_| "attachment".to_string()),
        mime_type: input.mime_type.clone(),
        size_bytes: input.size_bytes,
        preview_data_url,
        keyframe_previews,
        extracted_preview,
        warning: input.warning.clone(),
        duration_secs: input.duration_secs,
        keyframe_count,
    }
}

pub fn format_history_attachment_placeholder(meta_json: &str) -> String {
    let Ok(items) = serde_json::from_str::<Vec<ChatAttachmentMeta>>(meta_json) else {
        return String::new();
    };
    let mut notes = Vec::new();
    for item in items {
        match item.kind.as_str() {
            "image" => notes.push(format!("[Previously attached image: {}]", item.file_name)),
            "video" => notes.push(format!("[Previously attached video: {}]", item.file_name)),
            _ => {
                if let Some(ref prev) = item.extracted_preview {
                    notes.push(format!(
                        "[Previously attached document: {} — {}]",
                        item.file_name, prev
                    ));
                } else {
                    notes.push(format!("[Previously attached document: {}]", item.file_name));
                }
            }
        }
    }
    notes.join("\n")
}

fn build_document_text_blocks(attachments: &[ChatAttachmentInput]) -> Vec<String> {
    let mut blocks = Vec::new();
    for att in attachments {
        if att.kind != "document" {
            continue;
        }
        let body = att
            .extracted_text
            .as_deref()
            .unwrap_or("")
            .trim();
        let safe_body = sanitize_user_path(body);
        let (clipped, was_clipped) = utf8_truncate(&safe_body, MAX_EXTRACTED_CHARS);
        let ext = extract_extension(&att.file_name).to_ascii_uppercase();
        if att.warning.as_deref() == Some("scanned_pdf") {
            blocks.push(format!(
                "[Attached Document: {} ({}, scanned PDF with little/no selectable text)]",
                sanitize_user_path(&att.file_name),
                ext
            ));
        } else if !clipped.is_empty() {
            let suffix = if was_clipped {
                "\n... [truncated]"
            } else {
                ""
            };
            blocks.push(format!(
                "[Attached Document: {} ({})]\n{}\n[End Document]{}",
                sanitize_user_path(&att.file_name),
                ext,
                clipped,
                suffix
            ));
        }
    }
    blocks
}

/// Builds the live user `content` field:
/// - Plain string when there are no images/video keyframes.
/// - OpenAI-compatible multimodal array (`[{type:"text",...}, {type:"image_url",...}]`) when media is present.
pub fn build_multimodal_user_content(
    user_text: &str,
    attachments: &[ChatAttachmentInput],
) -> (Value, bool) {
    let doc_blocks = build_document_text_blocks(attachments);
    let mut combined_text = String::new();
    if !doc_blocks.is_empty() {
        combined_text.push_str(&doc_blocks.join("\n\n"));
        combined_text.push_str("\n\n");
    }
    combined_text.push_str(&sanitize_user_path(user_text));

    let mut media_parts: Vec<Value> = Vec::new();
    for att in attachments {
        if att.kind == "image" {
            for url in att.media_data_urls.iter().take(1) {
                if url.starts_with("data:image/") {
                    media_parts.push(json!({
                        "type": "text",
                        "text": format!("[Attached image: {}]", sanitize_user_path(&att.file_name))
                    }));
                    media_parts.push(json!({
                        "type": "image_url",
                        "image_url": { "url": url }
                    }));
                }
            }
        } else if att.kind == "video" {
            let frames: Vec<&String> = att
                .media_data_urls
                .iter()
                .filter(|u| u.starts_with("data:image/"))
                .take(6)
                .collect();
            if !frames.is_empty() {
                let dur = att
                    .duration_secs
                    .map(|d| format!(", {d:.1}s"))
                    .unwrap_or_default();
                media_parts.push(json!({
                    "type": "text",
                    "text": format!(
                        "[Attached video keyframes ({} frames{}): {}]",
                        frames.len(),
                        dur,
                        sanitize_user_path(&att.file_name)
                    )
                }));
                for url in frames {
                    media_parts.push(json!({
                        "type": "image_url",
                        "image_url": { "url": url }
                    }));
                }
            }
        }
    }

    if media_parts.is_empty() {
        return (Value::String(combined_text), false);
    }

    let mut parts = Vec::with_capacity(media_parts.len() + 1);
    parts.push(json!({
        "type": "text",
        "text": combined_text
    }));
    parts.extend(media_parts);
    (Value::Array(parts), true)
}

/// Text-only fallback content used once if the upstream model rejects multimodal image inputs.
pub fn build_text_only_fallback_content(
    user_text: &str,
    attachments: &[ChatAttachmentInput],
) -> String {
    let mut blocks = build_document_text_blocks(attachments);
    for att in attachments {
        if att.kind == "image" {
            blocks.push(format!(
                "[User attached image '{}', but the current AI model does not support vision inputs. Acknowledge this clearly and answer any text question or document content.]",
                sanitize_user_path(&att.file_name)
            ));
        } else if att.kind == "video" {
            blocks.push(format!(
                "[User attached video '{}' ({} keyframes), but the current AI model does not support vision inputs. Acknowledge this clearly and answer any text question or document content.]",
                sanitize_user_path(&att.file_name),
                att.media_data_urls.len()
            ));
        }
    }
    let clean = sanitize_user_path(user_text);
    if blocks.is_empty() {
        clean
    } else {
        format!("{}\n\n{clean}", blocks.join("\n\n"))
    }
}

/// Returns `true` when an upstream HTTP 400/422 error indicates the model rejected image/array content.
pub fn is_vision_rejection_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    let is_client_reject = lower.contains("400") || lower.contains("422");
    if !is_client_reject {
        return false;
    }
    ["image", "vision", "multimodal", "content", "array", "image_url"]
        .iter()
        .any(|kw| lower.contains(kw))
}

#[tauri::command]
pub async fn extract_chat_document(
    file_name: String,
    bytes_base64: String,
) -> Result<ExtractedDocumentDto, String> {
    tokio::task::spawn_blocking(move || {
        let stripped = bytes_base64
            .split_once(',')
            .map(|(_, b)| b)
            .unwrap_or(&bytes_base64)
            .trim();
        let bytes = BASE64_STD
            .decode(stripped)
            .map_err(|e| format!("Invalid base64 document payload: {e}"))?;
        let safe_name = sanitize_attachment_file_name(&file_name)?;
        extract_document_bytes(&safe_name, &bytes)
    })
    .await
    .map_err(|e| format!("Document extraction task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn extracts_txt_and_md_with_user_masking_and_utf8_truncation() {
        let mut long_text = format!("Error at C:\\Users\\Budi\\Desktop\\app.log\n");
        // Append multi-byte characters to ensure UTF-8-safe truncation
        long_text.push_str(&"テスト✓".repeat(4500));

        let res = extract_document_bytes("report.md", long_text.as_bytes())
            .expect("markdown extraction should succeed");
        assert_eq!(res.extension, "md");
        assert!(res.truncated);
        assert!(res.text.contains("<USER>"));
        assert!(!res.text.contains("Budi"));
        assert_eq!(res.text.chars().count(), MAX_EXTRACTED_CHARS);
        assert!(res.preview.chars().count() <= MAX_PREVIEW_CHARS);
    }

    #[test]
    fn extracts_in_memory_docx_zip_document_xml() {
        let mut buf = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut buf));
            writer
                .start_file("word/document.xml", SimpleFileOptions::default())
                .expect("start entry");
            let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document><w:body>
  <w:p><w:r><w:t>Hello &amp; Welcome</w:t></w:r></w:p>
  <w:p><w:r><w:t>Path: C:\Users\Alice\crash.dmp</w:t></w:r></w:p>
</w:body></w:document>"#;
            writer.write_all(xml.as_bytes()).expect("write xml");
            writer.finish().expect("finish zip");
        }

        let res = extract_document_bytes("notes.docx", &buf).expect("docx extraction ok");
        assert_eq!(res.extension, "docx");
        assert!(!res.truncated);
        assert!(res.text.contains("Hello & Welcome"));
        assert!(res.text.contains(r"C:\Users\<USER>\crash.dmp"));
        assert!(!res.text.contains("Alice"));
    }

    #[test]
    fn rejects_oversized_and_unsupported_documents() {
        let big = vec![b'a'; MAX_DOC_BYTES + 1];
        let err_big = extract_document_bytes("huge.txt", &big).unwrap_err();
        assert!(err_big.contains("20 MB"));

        let err_ext = extract_document_bytes("malware.exe", b"MZ").unwrap_err();
        assert!(err_ext.contains("Unsupported"));

        let traversal = extract_document_bytes(r"..\..\Windows\secret.txt", b"hello").unwrap_err();
        assert!(traversal.to_ascii_lowercase().contains("path") || traversal.contains("traversal"));
        let nested = extract_document_bytes(r"C:\Users\Alice\notes.md", b"hello").unwrap_err();
        assert!(nested.to_ascii_lowercase().contains("path") || nested.contains("traversal"));
        assert!(sanitize_attachment_file_name("report.md").is_ok());
        assert!(sanitize_attachment_file_name("../.env").is_err());
    }

    #[test]
    fn builds_multimodal_array_and_detects_vision_rejection() {
        let atts = vec![
            ChatAttachmentInput {
                id: "img-1".to_string(),
                kind: "image".to_string(),
                file_name: "bsod.png".to_string(),
                mime_type: "image/jpeg".to_string(),
                size_bytes: 1200,
                preview_data_url: Some("data:image/jpeg;base64,thumb".to_string()),
                media_data_urls: vec!["data:image/jpeg;base64,full".to_string()],
                keyframe_previews: vec![],
                extracted_text: None,
                extracted_preview: None,
                warning: None,
                duration_secs: None,
            },
            ChatAttachmentInput {
                id: "doc-1".to_string(),
                kind: "document".to_string(),
                file_name: "error.log".to_string(),
                mime_type: "text/plain".to_string(),
                size_bytes: 50,
                preview_data_url: None,
                media_data_urls: vec![],
                keyframe_previews: vec![],
                extracted_text: Some("0xc0000005 fault".to_string()),
                extracted_preview: Some("0xc0000005 fault".to_string()),
                warning: None,
                duration_secs: None,
            },
        ];

        let (val, has_media) = build_multimodal_user_content("What failed?", &atts);
        assert!(has_media);
        let arr = val.as_array().expect("should be array");
        assert!(arr[0]["text"].as_str().unwrap().contains("[Attached Document: error.log"));
        assert_eq!(arr[2]["type"], "image_url");

        let fallback = build_text_only_fallback_content("What failed?", &atts);
        assert!(fallback.contains("error.log"));
        assert!(fallback.contains("does not support vision"));

        assert!(is_vision_rejection_error("AI provider HTTP 400 Bad Request: image_url not supported"));
        assert!(is_vision_rejection_error("AI provider HTTP 422: content must be string, got array"));
        assert!(!is_vision_rejection_error("AI provider HTTP 500: internal server error"));
    }
}
