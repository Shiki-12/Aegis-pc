/**
 * Generates `latest.json` for Tauri v2 Auto-Updater from the built NSIS installer and `.sig` file.
 * Usage:
 *   node scripts/build-release-manifest.mjs [optional-notes]
 * Output:
 *   src-tauri/target/release/bundle/nsis/latest.json
 */

import fs from "node:fs";
import path from "node:path";

const REPO_SLUG = "shiki-12/aegis-pc";
const pkg = JSON.parse(fs.readFileSync("package.json", "utf8"));
const version = pkg.version;
const tag = `v${version}`;
const nsisDir = path.join("src-tauri", "target", "release", "bundle", "nsis");

if (!fs.existsSync(nsisDir)) {
  console.error(`ERROR: NSIS bundle directory not found: ${nsisDir}`);
  console.error("Run 'npm run tauri build -- --bundles nsis' with TAURI_SIGNING_PRIVATE_KEY first.");
  process.exit(1);
}

const files = fs.readdirSync(nsisDir);
const setupExe = files.find((f) => f.includes(version) && f.endsWith("-setup.exe")) ||
  files.find((f) => f.endsWith("-setup.exe"));

if (!setupExe) {
  console.error(`ERROR: Could not find *-setup.exe in ${nsisDir}`);
  process.exit(1);
}

const sigFile = `${setupExe}.sig`;
const sigPath = path.join(nsisDir, sigFile);
if (!fs.existsSync(sigPath)) {
  console.error(`ERROR: Signature file missing: ${sigPath}`);
  console.error("Make sure bundle.createUpdaterArtifacts is true and TAURI_SIGNING_PRIVATE_KEY is set during build.");
  process.exit(1);
}

const signature = fs.readFileSync(sigPath, "utf8").trim();
const notes = process.argv.slice(2).join(" ").trim() || `AegisPC ${tag} release.`;

const manifest = {
  version: tag,
  notes,
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64": {
      signature,
      url: `https://github.com/${REPO_SLUG}/releases/download/${tag}/${setupExe}`,
    },
  },
};

const outPath = path.join(nsisDir, "latest.json");
fs.writeFileSync(outPath, JSON.stringify(manifest, null, 2) + "\n", "utf8");
console.log(`Generated ${outPath}`);
console.log(`Upload these 3 files to GitHub Release ${tag}:`);
console.log(`  1. ${path.join(nsisDir, setupExe)}`);
console.log(`  2. ${sigPath}`);
console.log(`  3. ${outPath}`);
