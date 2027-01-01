/**
 * Generates `latest.json` for the Tauri v2 Linux AppImage updater channel.
 * Usage:
 *   node scripts/build-linux-release-manifest.mjs [optional-notes]
 *
 * Requires a signed AppImage (`.AppImage` + `.AppImage.sig`) produced with
 * TAURI_SIGNING_PRIVATE_KEY. Does not invent signing secrets.
 */

import fs from "node:fs";
import path from "node:path";

const REPO_SLUG = "shiki-12/aegis-pc";
const pkg = JSON.parse(fs.readFileSync("package.json", "utf8"));
const version = pkg.version;
const tag = `v${version}`;
const appImageDir = path.join("src-tauri", "target", "release", "bundle", "appimage");

if (!fs.existsSync(appImageDir)) {
  console.error(`ERROR: AppImage bundle directory not found: ${appImageDir}`);
  console.error("Run a signed Linux Tauri build with TAURI_SIGNING_PRIVATE_KEY first.");
  process.exit(1);
}

const files = fs.readdirSync(appImageDir);
const appImage =
  files.find((f) => f.includes(version) && f.endsWith(".AppImage")) ||
  files.find((f) => f.endsWith(".AppImage"));

if (!appImage) {
  console.error(`ERROR: Could not find *.AppImage in ${appImageDir}`);
  process.exit(1);
}

const sigFile = `${appImage}.sig`;
const sigPath = path.join(appImageDir, sigFile);
if (!fs.existsSync(sigPath)) {
  console.error(`ERROR: Signature file missing: ${sigPath}`);
  console.error(
    "Make sure bundle.createUpdaterArtifacts is true and TAURI_SIGNING_PRIVATE_KEY is set during build.",
  );
  process.exit(1);
}

const signature = fs.readFileSync(sigPath, "utf8").trim();
const notes = process.argv.slice(2).join(" ").trim() || `AegisPC ${tag} Linux release.`;

const manifest = {
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms: {
    "linux-x86_64": {
      signature,
      url: `https://github.com/${REPO_SLUG}/releases/download/${tag}/${appImage}`,
    },
  },
};

const outPath = path.join(appImageDir, "latest.json");
fs.writeFileSync(outPath, JSON.stringify(manifest, null, 2) + "\n", "utf8");
console.log(`Generated ${outPath}`);
console.log(`Upload these files to GitHub Release ${tag}:`);
console.log(`  1. ${path.join(appImageDir, appImage)}`);
console.log(`  2. ${sigPath}`);
console.log(`  3. ${outPath}`);
console.log("RPM/DEB packages update through the distro package manager, not this AppImage channel.");
