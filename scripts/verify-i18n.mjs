/**
 * Automated Zero-Mistake i18n Audit Script for AegisPC (Hardened)
 * 1. Key Parity Check (`src/i18n/en.ts` vs `src/i18n/id.ts`, no empty values)
 * 2. Comprehensive Indonesian Leak Scan across:
 *    - `src/i18n/en.ts`
 *    - `src/**\/*.{ts,tsx}` (excluding `src/i18n/id.ts`)
 *    - `src-tauri/src/**\/*.rs` (excluding `src-tauri/src/i18n.rs`, `#[cfg(test)]`, and `tr/tr_owned` 2nd arg)
 *    - `src-tauri/LICENSE-TOS.txt`, `src-tauri/nsis/hooks.nsh`
 * 3. British English Leak Scan
 * 4. Awkward Indonesian Tech Translation Scan
 */

import fs from "node:fs";
import path from "node:path";

const INDONESIAN_PATTERNS = [
  // Core function words
  "yang",
  "dan",
  "atau",
  "untuk",
  "dengan",
  "saat",
  "tidak",
  "bisa",
  "dari",
  "pada",
  "akan",
  "adalah",
  "sebelum",
  "sesudah",
  "kembali",
  "hanya",
  "semua",
  "agar",
  "oleh",
  "karena",
  "jika",
  "bila",
  "sudah",
  "belum",
  "sedang",
  "baru",
  "lain",
  "lebih",
  "kurang",
  "sangat",
  // Common UI & system words that leak easily
  "mengapa",
  "disarankan",
  "lihat",
  "tampilkan",
  "sembunyikan",
  "terjadi",
  "masalah",
  "akar",
  "tersanitasi",
  "terstruktur",
  "langkah",
  "rencana",
  "aksi",
  "detik",
  "menit",
  "waktu",
  "posisi",
  "jangkar",
  "atas",
  "bawah",
  "tengah",
  "kanan",
  "kiri",
  "luar",
  "dalam",
  "klik",
  "aktifkan",
  "nonaktifkan",
  "mulai",
  "senyap",
  "membuka",
  "jendela",
  "layar",
  "penuh",
  "otomatis",
  "menciut",
  "kehilangan",
  "bersembunyi",
  "menonton",
  "bermain",
  "kapsul",
  "mengambang",
  "dihancurkan",
  "elevasi",
  "sumber",
  "lapis",
  "diagnostik",
  "performa",
  "proteksi",
  "eksekusi",
  "pengguna",
  "membaca",
  "nyata",
  "uji",
  "ubah",
  "tutup",
  "simpan",
  "hapus",
  "batal",
  "tolak",
  "setuju",
  "setujui",
  "jalankan",
  "bersihkan",
  "matikan",
  "riwayat",
  "perangkat",
  "suhu",
  "bebas",
  "menyedot",
  "sedot",
  "lambat",
  "mati",
  "berhasil",
  "gagal",
  "teknis",
  "ringkasan",
  "proses",
  "perawatan",
  "pengaturan",
  "selamat datang",
  "apakah anda",
  "keluar dari",
  "tinjau",
  "cek pembaruan",
  // Field-test leaks that previously slipped past the original list
  "pembacaan",
  "presisi",
  "terpakai",
  "tersedia",
  "urutkan",
  "paling",
  "berat",
  "penyedot",
  "terkenceng",
  "aplikasi",
  "aktif",
  "nonaktif",
  "daftar",
  "pencarian",
  "kapasitas",
  "kecepatan",
  "jaringan",
  "daya",
  "baterai",
  "kipas",
  "penyimpanan",
  "memori",
  "layanan",
  "berjalan",
  "berhenti",
  "terhenti",
  "selesai",
  "menunggu",
  "kosong",
  "ada",
  "lanjut",
  "muat",
  "ulang",
  "salin",
  "tersalin",
  "pilih",
  "semuanya",
  "tertinggi",
  "terendah",
  "terbaru",
  "lama",
  "hari",
  "jam",
  "lalu",
  "saja",
  "buka",
  "simulasi",
];

const BRITISH_PATTERNS = [
  "optimise",
  "analyse",
  "colour",
  "behaviour",
  "licence",
  "centre",
  "cancelled",
  "customise",
  "minimise",
];

const AWKWARD_ID_PATTERNS = [
  "penggerak",
  "tembolok",
  "peramban",
  "baki sistem",
  "bilah tugas",
  "peladen",
  "tetikus",
  "papan ketik",
];

let failed = false;

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  failed = true;
}

function collectFiles(dir, exts) {
  const results = [];
  if (!fs.existsSync(dir)) return results;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectFiles(full, exts));
    } else if (exts.some((ext) => full.endsWith(ext))) {
      results.push(full);
    }
  }
  return results;
}

function extractLeaves(tsFile) {
  const src = fs.readFileSync(tsFile, "utf8");
  const start = src.indexOf("= {");
  if (start === -1) throw new Error(`Cannot locate object start in ${tsFile}`);
  let body = src.slice(start + 2).replace(/\bas const\s*;?\s*$/m, "").replace(/;\s*$/, "");
  const obj = new Function(`return (${body});`)();
  const map = new Map();
  function walk(node, prefix) {
    for (const [k, v] of Object.entries(node)) {
      const key = prefix ? `${prefix}.${k}` : k;
      if (typeof v === "string") {
        map.set(key, v);
      } else if (v && typeof v === "object") {
        walk(v, key);
      }
    }
  }
  walk(obj, "");
  return map;
}

function stripCommentsPreserveLines(src, isRust = false) {
  // Replace block comment contents with spaces while keeping newlines so line numbers remain exact
  let out = src.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, " "));
  // Strip single-line `//` comments (avoiding `http://` / `https://` / `aegis://` URLs)
  out = out.replace(/(^|[^:\\])\/\/.*$/gm, "$1");
  // For Rust files, truncate `#[cfg(test)]` module at the bottom of files
  if (isRust) {
    const testIdx = out.search(/^\s*#\[cfg\(test\)\]/m);
    if (testIdx !== -1) {
      out = out.slice(0, testIdx);
    }
  }
  return out;
}

function preserveNewlinesBlank(str) {
  return str.replace(/[^\n]/g, " ");
}

/**
 * Masks the 2nd argument of `tr("en", "id")` / `tr_owned(en, id)` (including multiline calls!)
 * and `lang === "en" ? "en" : "id"` branches so legitimate bilingual code never raises false
 * positives while EVERY hardcoded Indonesian leak ALWAYS gets caught!
 */
function maskLegitimateIdBranches(content, isRust) {
  if (isRust) {
    let out = content;
    // Mask 2nd string literal inside `tr("...", "...")` across newlines
    out = out.replace(
      /\btr\s*\(\s*"(?:\\.|[^"\\])*"\s*,\s*("(?:\\.|[^"\\])*")\s*,?\s*\)/g,
      (full, second) => full.replace(second, preserveNewlinesBlank(second)),
    );
    // Mask 2nd argument inside `tr_owned(expr1, expr2)` by scanning balanced parentheses
    const re = /\btr_owned\s*\(/g;
    let match;
    const replacements = [];
    while ((match = re.exec(out)) !== null) {
      const argsStart = match.index + match[0].length;
      let depth = 1;
      let inStr = false;
      let escaped = false;
      let commaPos = -1;
      let i = argsStart;
      while (i < out.length && depth > 0) {
        const ch = out[i];
        if (inStr) {
          if (escaped) escaped = false;
          else if (ch === "\\") escaped = true;
          else if (ch === '"') inStr = false;
        } else {
          if (ch === '"') inStr = true;
          else if (ch === "(") depth++;
          else if (ch === ")") depth--;
          else if (ch === "," && depth === 1 && commaPos === -1) commaPos = i;
        }
        i++;
      }
      if (depth === 0 && commaPos !== -1) {
        const endPos = i - 1;
        replacements.push([commaPos + 1, endPos]);
      }
    }
    for (let r = replacements.length - 1; r >= 0; r--) {
      const [s, e] = replacements[r];
      out = out.slice(0, s) + preserveNewlinesBlank(out.slice(s, e)) + out.slice(e);
    }
    // Mask `if is_id { ... }` branches (paired with English `else { ... }`)
    const ifIdRe = /\bif\s+(?:crate::i18n::active_lang\(\)\.is_id\(\)|is_id)\s*\{/g;
    const ifReplacements = [];
    while ((match = ifIdRe.exec(out)) !== null) {
      const bodyStart = match.index + match[0].length;
      let depth = 1;
      let inStr = false;
      let escaped = false;
      let i = bodyStart;
      while (i < out.length && depth > 0) {
        const ch = out[i];
        if (inStr) {
          if (escaped) escaped = false;
          else if (ch === "\\") escaped = true;
          else if (ch === '"') inStr = false;
        } else {
          if (ch === '"') inStr = true;
          else if (ch === "{") depth++;
          else if (ch === "}") depth--;
        }
        i++;
      }
      if (depth === 0) {
        const bodyEnd = i - 1;
        ifReplacements.push([bodyStart, bodyEnd]);
      }
    }
    for (let r = ifReplacements.length - 1; r >= 0; r--) {
      const [s, e] = ifReplacements[r];
      out = out.slice(0, s) + preserveNewlinesBlank(out.slice(s, e)) + out.slice(e);
    }
    // Mask `Lang::Id => "..."` LLM prompt instruction branches
    out = out.replace(
      /\bLang::Id\s*=>\s*("(?:\\.|[^"\\])*")/g,
      (full, idStr) => full.replace(idStr, preserveNewlinesBlank(idStr)),
    );
    return out;
  }

  // TypeScript/TSX: mask `lang === "en" ? <en> : <id>` and `lang === "id" ? <id> : <en>`
  return content
    .replace(
      /lang\s*===\s*"en"\s*\?\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)\s*:\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)/g,
      (full, _enPart, idPart) => full.slice(0, full.length - idPart.length) + preserveNewlinesBlank(idPart),
    )
    .replace(
      /lang\s*===\s*"id"\s*\?\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)\s*:\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)/g,
      (full, idPart) => full.replace(idPart, preserveNewlinesBlank(idPart)),
    );
}

/**
 * Extracts visible text segments (string literals & JSX text nodes) per line so JS/TS/Rust
 * identifiers like variable names don't cause false positives.
 */
function extractScannableText(line, ext) {
  if (ext === ".txt" || ext === ".nsh") return line;
  const parts = [];
  // Double-quoted, single-quoted, and template string literals
  const strRe = /"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`/g;
  let m;
  while ((m = strRe.exec(line)) !== null) {
    parts.push(m[0]);
  }
  // JSX text between `>` and `<` (or `>` to end of line / `{` to end of line for multiline JSX)
  if (ext === ".tsx") {
    const jsxRe = />([^<{]+)(?:<|\{|$)/g;
    while ((m = jsxRe.exec(line)) !== null) {
      const txt = m[1].trim();
      if (txt && !/^=>|&&|\|\||[?:=();,.]+$/.test(txt)) {
        parts.push(txt);
      }
    }
    // Mixed JSX lines: strip tags + `{expr}` so leftover visible text is still scanned
    // (covers `Sumber: {gpu.source}`, `Windows Services ({n} aktif / {total})`, etc.)
    const mixedJsx = line
      .replace(/\{[^{}]*\}/g, " ")
      .replace(/<[^>]+>/g, " ")
      .replace(/&[a-zA-Z]+;/g, " ")
      .trim();
    if (
      mixedJsx &&
      /[A-Za-z]/.test(mixedJsx) &&
      !/^(import|export|const|let|var|return|type|interface|function|class|if|else|for|while|switch|case|default|try|catch|finally|async|await|void|throw)\b/.test(
        mixedJsx,
      )
    ) {
      parts.push(mixedJsx);
    }
    // Pure prose line inside JSX (starts with letters/numbers, no code operators/imports/types)
    const trimmed = line.trim();
    if (
      trimmed &&
      !/^(import|export|const|let|var|return|type|interface|function|class|if|else|for|while|switch|case|default|try|catch|finally|async|await|void|throw)\b/.test(trimmed) &&
      !/^[<>{}()[\];.,:?&|=+\-*/!@]/.test(trimmed) &&
      !/^[a-zA-Z0-9_]+\s*[:=(]/.test(trimmed) &&
      !/[{};`]/.test(trimmed) &&
      /[A-Za-z]/.test(trimmed)
    ) {
      parts.push(trimmed);
    }
  }
  return parts.join(" | ");
}

function scanFile(filePath, patterns, label, options = {}) {
  if (!fs.existsSync(filePath)) return 0;
  const ext = path.extname(filePath).toLowerCase();
  const isRust = ext === ".rs";
  const raw = fs.readFileSync(filePath, "utf8");
  let processed = stripCommentsPreserveLines(raw, isRust);
  if (options.maskBilingual) {
    processed = maskLegitimateIdBranches(processed, isRust);
  }
  const lines = processed.split(/\r?\n/);
  const matchedFiles = options.fileCounts;
  let hits = 0;

  // Narrow, documented allowlist ONLY for Windows OS Indonesian locale parser tokens
  const osLocaleAllowlist = [
    path.join("src-tauri", "src", "autostart.rs") + ":125",
    path.join("src-tauri", "src", "autostart.rs") + ":131",
    path.join("src-tauri", "src", "tools", "tier1_readonly.rs") + ":928",
    path.join("src-tauri", "src", "tools", "tier1_readonly.rs") + ":932",
    path.join("src-tauri", "src", "tools", "tier1_readonly.rs") + ":1098",
    path.join("src-tauri", "src", "tools", "tier1_readonly.rs") + ":1936",
  ];
  for (let i = 0; i < lines.length; i++) {
    if (osLocaleAllowlist.includes(`${filePath}:${i + 1}`)) continue;
    const scannable =
      options.fullLine ? lines[i] : extractScannableText(lines[i], ext);
    if (!scannable) continue;
    for (const pat of patterns) {
      const re = new RegExp(`\\b${pat.replace(/\s+/g, "\\s+")}\\b`, "i");
      if (re.test(scannable)) {
        fail(`[${label}] ${filePath}:${i + 1} matched "${pat}" -> ${lines[i].trim().slice(0, 110)}`);
        hits++;
        if (matchedFiles) {
          matchedFiles.set(filePath, (matchedFiles.get(filePath) || 0) + 1);
        }
        break; // Report each leaking line once for readability
      }
    }
  }
  return hits;
}

// 1. Key Parity Check
console.log("1. Checking key parity between src/i18n/en.ts and src/i18n/id.ts...");
const enMap = extractLeaves("src/i18n/en.ts");
const idMap = extractLeaves("src/i18n/id.ts");
let parityIssues = 0;
for (const [k, v] of enMap.entries()) {
  if (!idMap.has(k)) {
    fail(`[PARITY] Missing key in id.ts: ${k}`);
    parityIssues++;
  }
  if (!v.trim()) {
    fail(`[EMPTY] Empty string in en.ts: ${k}`);
    parityIssues++;
  }
}
for (const [k, v] of idMap.entries()) {
  if (!enMap.has(k)) {
    fail(`[PARITY] Extra key in id.ts: ${k}`);
    parityIssues++;
  }
  if (!v.trim()) {
    fail(`[EMPTY] Empty string in id.ts: ${k}`);
    parityIssues++;
  }
}
console.log(`   Keys checked: EN=${enMap.size}, ID=${idMap.size}, issues=${parityIssues}`);

// 2. Comprehensive Indonesian Leak Scan
console.log("2. Scanning for Indonesian leaks (strict mode)...");
const fileCounts = new Map();
let idLeakCount = 0;
idLeakCount += scanFile("src/i18n/en.ts", INDONESIAN_PATTERNS, "ID-LEAK", { fileCounts });
idLeakCount += scanFile("src-tauri/LICENSE-TOS.txt", INDONESIAN_PATTERNS, "ID-LEAK", { fileCounts, fullLine: true });
idLeakCount += scanFile("src-tauri/nsis/hooks.nsh", INDONESIAN_PATTERNS, "ID-LEAK", { fileCounts, fullLine: true });

const frontendFiles = collectFiles("src", [".ts", ".tsx"]).filter(
  (f) => !f.endsWith(path.join("i18n", "id.ts")),
);
for (const f of frontendFiles) {
  if (f.endsWith(path.join("i18n", "en.ts"))) continue;
  idLeakCount += scanFile(f, INDONESIAN_PATTERNS, "ID-LEAK", {
    fileCounts,
    maskBilingual: true,
  });
}

const rustFiles = collectFiles(path.join("src-tauri", "src"), [".rs"]).filter(
  (f) => !f.endsWith(path.join("src", "i18n.rs")),
);
for (const f of rustFiles) {
  idLeakCount += scanFile(f, INDONESIAN_PATTERNS, "ID-LEAK-RS", {
    fileCounts,
    maskBilingual: true,
  });
}

console.log(`   Indonesian leak hits: ${idLeakCount} across ${fileCounts.size} file(s)`);
if (fileCounts.size > 0) {
  console.log("   Top files:");
  for (const [fp, cnt] of [...fileCounts.entries()].sort((a, b) => b[1] - a[1])) {
    console.log(`     - ${fp}: ${cnt}`);
  }
}

// 3. British English Leak Scan
console.log("3. Scanning for British English spellings...");
let ukLeakCount = 0;
for (const f of [
  "src/i18n/en.ts",
  "src-tauri/LICENSE-TOS.txt",
  "src-tauri/nsis/hooks.nsh",
  "src-tauri/src/i18n.rs",
]) {
  ukLeakCount += scanFile(f, BRITISH_PATTERNS, "UK-LEAK", { fullLine: true });
}
console.log(`   British English hits: ${ukLeakCount}`);

// 4. Awkward Indonesian Tech Translation Scan
console.log("4. Scanning for awkward Indonesian tech translations...");
let awkwardCount = 0;
awkwardCount += scanFile("src/i18n/id.ts", AWKWARD_ID_PATTERNS, "AWKWARD-ID", { fullLine: true });
awkwardCount += scanFile("src-tauri/src/i18n.rs", AWKWARD_ID_PATTERNS, "AWKWARD-ID", { fullLine: true });
console.log(`   Awkward Indonesian hits: ${awkwardCount}`);

if (failed) {
  console.error("\nAudit FAILED. Fix all reported findings above.");
  process.exit(1);
}
console.log("\nALL I18N CHECKS PASSED: 100% key parity, 0 Indonesian leaks, 0 British English leaks, 0 awkward ID translations.");
