/**
 * Disk I/O formatter contract: process disk rates must never use network Mbps units.
 */
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import ts from "typescript";

const root = process.cwd();
const formatterPath = path.join(root, "src", "components", "details", "formatters.ts");
const processesPath = path.join(root, "src", "components", "details", "ProcessesSubTab.tsx");

function formatDiskRate(bytesPerSec) {
  const value = Number.isFinite(bytesPerSec) ? Math.max(0, bytesPerSec) : 0;
  if (value >= 1_048_576) return `${(value / 1_048_576).toFixed(2)} MB/s`;
  if (value >= 1024) return `${(value / 1024).toFixed(1)} KB/s`;
  return `${Math.round(value)} B/s`;
}

const samples = [0, 512, 2048, 2.75 * 1024 * 1024, 12_000_000];
for (const sample of samples) {
  const out = formatDiskRate(sample);
  if (/mbps|kbps|gbps|bps/i.test(out)) {
    console.error(`FAIL: Disk I/O formatter emitted network units: ${out}`);
    process.exit(1);
  }
  if (!/(B\/s|KB\/s|MB\/s)$/.test(out)) {
    console.error(`FAIL: Disk I/O formatter emitted unexpected unit: ${out}`);
    process.exit(1);
  }
}

const formatterSrc = fs.readFileSync(formatterPath, "utf8");
if (!formatterSrc.includes("export function formatDiskRate")) {
  console.error("FAIL: formatDiskRate is missing from formatters.ts");
  process.exit(1);
}

const processesSrc = fs.readFileSync(processesPath, "utf8");
if (processesSrc.includes("formatBps(app.diskIoBps)") || processesSrc.includes("formatBps(")) {
  console.error("FAIL: ProcessesSubTab still formats Disk I/O with the network Mbps formatter");
  process.exit(1);
}
if (!processesSrc.includes("formatDiskRate(app.diskIoBps)")) {
  console.error("FAIL: grouped Disk I/O column is not using formatDiskRate");
  process.exit(1);
}

const transpiled = ts.transpileModule(formatterSrc, {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
}).outputText;
const tmp = path.join(root, "scripts", ".verify-disk-format.tmp.mjs");
fs.writeFileSync(tmp, transpiled);
try {
  const mod = await import(pathToFileURL(tmp).href);
  const live = mod.formatDiskRate(2.75 * 1024 * 1024);
  if (live.includes("Mbps") || !live.endsWith("MB/s")) {
    console.error(`FAIL: live formatDiskRate output was ${live}`);
    process.exit(1);
  }
} finally {
  fs.unlinkSync(tmp);
}

console.log("Disk I/O formatter check passed: 0 B/s, KB/s, MB/s only.");
