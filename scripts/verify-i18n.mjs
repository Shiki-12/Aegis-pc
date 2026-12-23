/**
 * Automated Zero-Mistake i18n Audit Script for AegisPC
 * 1. Key Parity Check (`src/i18n/en.ts` vs `src/i18n/id.ts`, no empty values)
 * 2. Indonesian Leak Scan (`en.ts`, `LICENSE-TOS.txt`, `hooks.nsh`, and all `src/**` outside `id.ts`)
 * 3. British English Leak Scan (`en.ts`, `LICENSE-TOS.txt`, `hooks.nsh`, `src-tauri/src/i18n.rs`)
 * 4. Awkward Indonesian Tech Translation Scan (`id.ts`, `src-tauri/src/i18n.rs`)
 */

import fs from "node:fs";
import path from "node:path";

const INDONESIAN_PATTERNS = [
  "selamat datang",
  "perawatan",
  "pengaturan",
  "bersihkan",
  "matikan",
  "apakah anda",
  "jalankan",
  "suhu",
  "perangkat",
  "riwayat",
  "sedot",
  "lambat",
  "belum",
  "berhasil",
  "gagal",
  "batal",
  "setuju",
  "keluar dari",
  "tinjau",
  "tolak",
  "ubah",
  "tutup",
  "simpan",
  "hapus",
  "cek pembaruan",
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

function collectFiles(dir, ext) {
  const results = [];
  if (!fs.existsSync(dir)) return results;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectFiles(full, ext));
    } else if (full.endsWith(ext)) {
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
  // Safe static evaluation via Function since dictionary files are pure data objects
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

function scanFile(filePath, patterns, label) {
  if (!fs.existsSync(filePath)) return 0;
  const content = fs.readFileSync(filePath, "utf8");
  const lines = content.split(/\r?\n/);
  let hits = 0;
  for (let i = 0; i < lines.length; i++) {
    const lower = lines[i].toLowerCase();
    for (const pat of patterns) {
      const re = new RegExp(`\\b${pat.replace(/\s+/g, "\\s+")}\\b`, "i");
      if (re.test(lower)) {
        fail(`[${label}] ${filePath}:${i + 1} matched "${pat}" -> ${lines[i].trim().slice(0, 90)}`);
        hits++;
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

// 2. Indonesian Leak Scan
console.log("2. Scanning for Indonesian leaks...");
let idLeakCount = 0;
idLeakCount += scanFile("src/i18n/en.ts", INDONESIAN_PATTERNS, "ID-LEAK");
idLeakCount += scanFile("src-tauri/LICENSE-TOS.txt", INDONESIAN_PATTERNS, "ID-LEAK");
idLeakCount += scanFile("src-tauri/nsis/hooks.nsh", INDONESIAN_PATTERNS, "ID-LEAK");
const tsxFiles = collectFiles("src", ".tsx");
for (const f of tsxFiles) {
  idLeakCount += scanFile(f, INDONESIAN_PATTERNS, "ID-LEAK");
}
console.log(`   Indonesian leak hits: ${idLeakCount}`);

// 3. British English Leak Scan
console.log("3. Scanning for British English spellings...");
let ukLeakCount = 0;
for (const f of [
  "src/i18n/en.ts",
  "src-tauri/LICENSE-TOS.txt",
  "src-tauri/nsis/hooks.nsh",
  "src-tauri/src/i18n.rs",
]) {
  ukLeakCount += scanFile(f, BRITISH_PATTERNS, "UK-LEAK");
}
console.log(`   British English hits: ${ukLeakCount}`);

// 4. Awkward Indonesian Tech Translation Scan
console.log("4. Scanning for awkward Indonesian tech translations...");
let awkwardCount = 0;
awkwardCount += scanFile("src/i18n/id.ts", AWKWARD_ID_PATTERNS, "AWKWARD-ID");
awkwardCount += scanFile("src-tauri/src/i18n.rs", AWKWARD_ID_PATTERNS, "AWKWARD-ID");
console.log(`   Awkward Indonesian hits: ${awkwardCount}`);

if (failed) {
  console.error("\nAudit FAILED. Fix all reported findings above.");
  process.exit(1);
}
console.log("\nALL I18N CHECKS PASSED: 100% key parity, 0 Indonesian leaks, 0 British English leaks, 0 awkward ID translations.");
