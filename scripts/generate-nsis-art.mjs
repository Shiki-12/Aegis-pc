/**
 * Generates pure 24-bit uncompressed Windows BMP (BI_RGB) artwork for the
 * AegisPC NSIS installer:
 * - src-tauri/nsis/sidebar.bmp (164 x 314)
 * - src-tauri/nsis/header.bmp  (150 x 57)
 *
 * Theme: Dark Obsidian (#090B12 -> #111422) + subtle Gemini Aurora glow
 * (#4285F4 blue, #8B5CF6 violet, #EC4899 magenta, #22D3EE cyan)
 * + crisp anti-aliased AegisPC ShieldCheck emblem & specular grid lines.
 */

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const OUT_DIR = path.resolve("src-tauri/nsis");
fs.mkdirSync(OUT_DIR, { recursive: true });

function clamp01(v) {
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

function clampByte(v) {
  const n = Math.round(v);
  return n < 0 ? 0 : n > 255 ? 255 : n;
}

function lerp(a, b, t) {
  return a + (b - a) * t;
}

function smoothstep(edge0, edge1, x) {
  const t = clamp01((x - edge0) / (edge1 - edge0));
  return t * t * (3 - 2 * t);
}

function addGlow(rgb, x, y, cx, cy, rx, ry, color, strength) {
  const dx = (x - cx) / rx;
  const dy = (y - cy) / ry;
  const d2 = dx * dx + dy * dy;
  const falloff = Math.exp(-d2 * 1.35) * strength;
  rgb[0] += color[0] * falloff;
  rgb[1] += color[1] * falloff;
  rgb[2] += color[2] * falloff;
}

/** Signed distance to a classic balanced shield polygon (sampled smooth curve) */
const SHIELD_POINTS = (() => {
  const pts = [];
  // Right half from top-center (0, -0.45) clockwise to bottom tip (0, 0.46)
  pts.push([0.0, -0.45]);
  pts.push([0.16, -0.43]);
  pts.push([0.33, -0.36]);
  pts.push([0.40, -0.31]);
  pts.push([0.40, -0.06]);
  pts.push([0.38, 0.08]);
  pts.push([0.32, 0.21]);
  pts.push([0.22, 0.32]);
  pts.push([0.10, 0.41]);
  pts.push([0.0, 0.46]);
  // Mirror back up left side
  for (let i = pts.length - 2; i >= 1; i--) {
    pts.push([-pts[i][0], pts[i][1]]);
  }
  return pts;
})();

/** Distance from point (px, py) to line segment (ax, ay)-(bx, by) */
function segmentDist(px, py, ax, ay, bx, by) {
  const pax = px - ax;
  const pay = py - ay;
  const bax = bx - ax;
  const bay = by - ay;
  const h = clamp01((pax * bax + pay * bay) / (bax * bax + bay * bay));
  return Math.hypot(pax - bax * h, pay - bay * h);
}

/** Exact Euclidean distance to shield perimeter + sign (negative inside) */
function shieldSDF(px, py) {
  let minD = Infinity;
  let inside = false;
  const n = SHIELD_POINTS.length;
  for (let i = 0, j = n - 1; i < n; j = i++) {
    const [ax, ay] = SHIELD_POINTS[j];
    const [bx, by] = SHIELD_POINTS[i];
    const d = segmentDist(px, py, ax, ay, bx, by);
    if (d < minD) minD = d;
    if ((ay > py) !== (by > py) && px < ((bx - ax) * (py - ay)) / (by - ay) + ax) {
      inside = !inside;
    }
  }
  return inside ? -minD : minD;
}

/** Rounded rectangle SDF centered at (0,0) with half-extents (hw, hh) and corner radius r */
function roundRectSDF(px, py, hw, hh, r) {
  const qx = Math.abs(px) - hw + r;
  const qy = Math.abs(py) - hh + r;
  return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - r;
}

/** Composites the AegisPC ShieldCheck badge onto pixel rgb at (x, y) */
function compositeAegisBadge(rgb, x, y, cx, cy, badgeHalfSize) {
  const nx = (x - cx) / badgeHalfSize;
  const ny = (y - cy) / badgeHalfSize;

  // Ambient halo behind badge
  addGlow(rgb, x, y, cx, cy, badgeHalfSize * 1.9, badgeHalfSize * 1.9, [99, 145, 255], 0.28);
  addGlow(rgb, x, y, cx + badgeHalfSize * 0.4, cy - badgeHalfSize * 0.3, badgeHalfSize * 1.5, badgeHalfSize * 1.5, [190, 92, 246], 0.22);

  // Outer rounded-square frosted obsidian badge
  const aa = 1.1 / badgeHalfSize;
  const dBox = roundRectSDF(nx, ny, 0.92, 0.92, 0.42);
  if (dBox < aa) {
    const aBox = clamp01(0.5 - dBox / (2 * aa));
    const tGrad = clamp01((nx + ny + 1.8) / 3.6);
    const bgR = lerp(18, 28, tGrad);
    const bgG = lerp(22, 24, tGrad);
    const bgB = lerp(36, 44, tGrad);
    rgb[0] = lerp(rgb[0], bgR, aBox * 0.88);
    rgb[1] = lerp(rgb[1], bgG, aBox * 0.88);
    rgb[2] = lerp(rgb[2], bgB, aBox * 0.88);

    // Specular aurora rim on badge border
    const borderDist = Math.abs(dBox + 0.015);
    if (borderDist < 0.045 + aa) {
      const aRim = clamp01(1 - borderDist / (0.045 + aa));
      const rimR = lerp(130, 236, clamp01(nx * 0.5 + 0.5));
      const rimG = lerp(195, 130, clamp01(ny * 0.5 + 0.5));
      const rimB = lerp(255, 245, clamp01((nx - ny) * 0.35 + 0.5));
      rgb[0] = lerp(rgb[0], rimR, aRim * 0.55);
      rgb[1] = lerp(rgb[1], rimG, aRim * 0.55);
      rgb[2] = lerp(rgb[2], rimB, aRim * 0.55);
    }
  }

  // Crisp Shield outline + inner checkmark
  const sx = nx * 0.92;
  const sy = ny * 0.92;
  const dShield = shieldSDF(sx, sy);

  // Subtle translucent shield interior
  if (dShield < aa) {
    const aFill = clamp01(0.5 - dShield / (2 * aa));
    const g = clamp01((sx + sy + 0.8) / 1.6);
    rgb[0] = lerp(rgb[0], lerp(66, 139, g), aFill * 0.22);
    rgb[1] = lerp(rgb[1], lerp(165, 92, g), aFill * 0.22);
    rgb[2] = lerp(rgb[2], lerp(255, 246, g), aFill * 0.22);
  }

  // Crisp white/cyan shield stroke (uniform Euclidean thickness)
  const strokeW = 0.048;
  const dStroke = Math.abs(dShield) - strokeW;
  if (dStroke < aa) {
    const aStroke = clamp01(0.5 - dStroke / (2 * aa));
    const sMix = clamp01(sy + 0.5);
    const sr = lerp(255, 198, sMix);
    const sg = lerp(255, 224, sMix);
    const sb = 255;
    rgb[0] = lerp(rgb[0], sr, aStroke * 0.96);
    rgb[1] = lerp(rgb[1], sg, aStroke * 0.96);
    rgb[2] = lerp(rgb[2], sb, aStroke * 0.96);
  }

  // Crisp checkmark inside shield
  const d1 = segmentDist(sx, sy, -0.15, 0.01, -0.04, 0.12);
  const d2 = segmentDist(sx, sy, -0.04, 0.12, 0.17, -0.10);
  const dCheck = Math.min(d1, d2) - 0.044;
  if (dCheck < aa) {
    const aChk = clamp01(0.5 - dCheck / (2 * aa));
    const cm = clamp01((sx + 0.16) / 0.34);
    rgb[0] = lerp(rgb[0], lerp(130, 255, cm), aChk * 0.98);
    rgb[1] = lerp(rgb[1], lerp(230, 255, cm), aChk * 0.98);
    rgb[2] = lerp(rgb[2], 255, aChk * 0.98);
  }
}

/** Writes a pure 24-bit uncompressed BI_RGB Windows BMP (bottom-up scanlines). */
function writeBmp24(filePath, width, height, renderPixel) {
  const rowSize = Math.ceil((width * 3) / 4) * 4;
  const pixelDataSize = rowSize * height;
  const fileSize = 54 + pixelDataSize;
  const buf = Buffer.alloc(fileSize);

  // BITMAPFILEHEADER (14 bytes)
  buf.write("BM", 0, 2, "ascii");
  buf.writeUInt32LE(fileSize, 2);
  buf.writeUInt16LE(0, 6);
  buf.writeUInt16LE(0, 8);
  buf.writeUInt32LE(54, 10);

  // BITMAPINFOHEADER (40 bytes)
  buf.writeUInt32LE(40, 14);
  buf.writeInt32LE(width, 18);
  buf.writeInt32LE(height, 22); // positive = bottom-up
  buf.writeUInt16LE(1, 26); // planes
  buf.writeUInt16LE(24, 28); // 24-bit RGB
  buf.writeUInt32LE(0, 30); // BI_RGB (uncompressed)
  buf.writeUInt32LE(pixelDataSize, 34);
  buf.writeInt32LE(2835, 38); // ~72 DPI X
  buf.writeInt32LE(2835, 42); // ~72 DPI Y
  buf.writeUInt32LE(0, 46);
  buf.writeUInt32LE(0, 50);

  for (let y = 0; y < height; y++) {
    const bmpRowOffset = 54 + (height - 1 - y) * rowSize;
    for (let x = 0; x < width; x++) {
      const rgb = renderPixel(x, y, width, height);
      const px = bmpRowOffset + x * 3;
      // BMP stores BGR
      buf[px] = clampByte(rgb[2]);
      buf[px + 1] = clampByte(rgb[1]);
      buf[px + 2] = clampByte(rgb[0]);
    }
  }

  fs.writeFileSync(filePath, buf);
  console.log(`Generated ${filePath} (${width}x${height}, 24-bit BI_RGB, ${buf.length} bytes)`);
}

// 1. Sidebar (164 x 314)
writeBmp24(path.join(OUT_DIR, "sidebar.bmp"), 164, 314, (x, y, w, h) => {
  const u = x / w;
  const v = y / h;
  // Base Dark Obsidian gradient (#090B12 -> #111422)
  const rgb = [lerp(9, 17, v), lerp(11, 20, v), lerp(18, 34, v)];

  // Soft Gemini Aurora blooms (blue, violet, magenta, cyan)
  addGlow(rgb, x, y, w * 0.22, h * 0.20, 96, 118, [66, 133, 244], 0.42);   // #4285F4
  addGlow(rgb, x, y, w * 0.85, h * 0.36, 94, 128, [139, 92, 246], 0.44);   // #8B5CF6
  addGlow(rgb, x, y, w * 0.30, h * 0.72, 108, 122, [236, 72, 153], 0.30);  // #EC4899
  addGlow(rgb, x, y, w * 0.78, h * 0.88, 98, 92, [34, 211, 238], 0.32);    // #22D3EE

  // Subtle architectural grid pattern
  if (x % 20 === 0 || y % 20 === 0) {
    const gridFade = 0.018 + 0.014 * (1 - Math.abs(v - 0.45));
    rgb[0] += 255 * gridFade;
    rgb[1] += 255 * gridFade;
    rgb[2] += 255 * gridFade;
  }

  // Diagonal specular highlight ribbon
  const diag = Math.abs((u * 0.9 + v * 0.55) - 0.62);
  if (diag < 0.09) {
    const s = (1 - diag / 0.09) * 0.08;
    rgb[0] += 180 * s;
    rgb[1] += 210 * s;
    rgb[2] += 255 * s;
  }

  // Subtle bright vertical edge separator on the right border
  if (x === w - 1) {
    rgb[0] = lerp(rgb[0], 140, 0.38);
    rgb[1] = lerp(rgb[1], 165, 0.38);
    rgb[2] = lerp(rgb[2], 255, 0.38);
  }

  // Center badge area left clear for the official logo.png composite below
  // Subtle minimalist horizontal divider bar below badge
  if (y === 146 && x >= 44 && x <= w - 44) {
    const edgeFade = 1 - Math.abs(x - w * 0.5) / ((w - 88) * 0.5);
    rgb[0] = lerp(rgb[0], 210, 0.32 * edgeFade);
    rgb[1] = lerp(rgb[1], 220, 0.32 * edgeFade);
    rgb[2] = lerp(rgb[2], 255, 0.32 * edgeFade);
  }

  // Soft bottom decorative progress-like aurora dots
  const dotY = 278;
  const dots = [
    { cx: w * 0.5 - 14, c: [66, 133, 244] },
    { cx: w * 0.5, c: [139, 92, 246] },
    { cx: w * 0.5 + 14, c: [34, 211, 238] },
  ];
  for (const d of dots) {
    const dist = Math.hypot(x - d.cx, y - dotY);
    if (dist < 2.8) {
      const a = clamp01(1 - dist / 2.8) * 0.65;
      rgb[0] = lerp(rgb[0], d.c[0], a);
      rgb[1] = lerp(rgb[1], d.c[1], a);
      rgb[2] = lerp(rgb[2], d.c[2], a);
    }
  }

  return rgb;
});

// 2. Header (150 x 57)
writeBmp24(path.join(OUT_DIR, "header.bmp"), 150, 57, (x, y, w, h) => {
  const u = x / w;
  const v = y / h;
  // Obsidian base gradient
  const rgb = [lerp(11, 16, u), lerp(13, 19, u), lerp(22, 33, u)];

  // Aurora sweep along bottom-left to right
  addGlow(rgb, x, y, 22, h * 0.9, 68, 42, [66, 133, 244], 0.38);
  addGlow(rgb, x, y, 78, h * 0.85, 62, 38, [139, 92, 246], 0.34);
  addGlow(rgb, x, y, 122, h * 0.5, 52, 42, [34, 211, 238], 0.28);
  addGlow(rgb, x, y, 52, 6, 56, 30, [236, 72, 153], 0.16);

  // Subtle grid lines
  if (x % 18 === 0 || y % 18 === 0) {
    rgb[0] += 4;
    rgb[1] += 5;
    rgb[2] += 7;
  }

  // Bottom aurora accent ribbon (2px crisp gradient line)
  if (y >= h - 2) {
    const r = u < 0.5 ? lerp(66, 139, u * 2) : lerp(139, 34, (u - 0.5) * 2);
    const g = u < 0.5 ? lerp(133, 92, u * 2) : lerp(92, 211, (u - 0.5) * 2);
    const b = u < 0.5 ? lerp(244, 246, u * 2) : lerp(246, 238, (u - 0.5) * 2);
    const strength = y === h - 1 ? 0.92 : 0.45;
    rgb[0] = lerp(rgb[0], r, strength);
    rgb[1] = lerp(rgb[1], g, strength);
    rgb[2] = lerp(rgb[2], b, strength);
  }

  // Right side reserved for the official logo.png composite below

  // Subtle top specular hairline
  if (y === 0) {
    rgb[0] = lerp(rgb[0], 180, 0.2);
    rgb[1] = lerp(rgb[1], 200, 0.2);
    rgb[2] = lerp(rgb[2], 255, 0.2);
  }

  return rgb;
});

// Composite the official AegisPC master logo (`public/logo.png`) onto a clean pearl frosted
// rounded-square tile so the dark glass infinity mark stays crisp and unaltered on Dark Obsidian.
const MASTER_LOGO = path.resolve("public/logo.png");
if (fs.existsSync(MASTER_LOGO)) {
  const sidebarPath = path.join(OUT_DIR, "sidebar.bmp");
  const headerPath = path.join(OUT_DIR, "header.bmp");

  // Sidebar badge (68x68 pearl rounded-square centered at x=82, y=92)
  execFileSync("magick", [
    sidebarPath,
    "(",
    "-size", "68x68", "xc:none",
    "-fill", "rgba(255,255,255,0.94)",
    "-draw", "roundrectangle 0,0,67,67,16,16",
    "(", MASTER_LOGO, "-filter", "Lanczos", "-resize", "54x54", ")",
    "-gravity", "center", "-composite",
    ")",
    "-gravity", "NorthWest", "-geometry", "+48+58", "-composite",
    "-type", "TrueColor", "-compress", "none", `BMP3:${sidebarPath}`,
  ]);

  // Header badge (34x34 pearl rounded-square centered at x=120, y=27)
  execFileSync("magick", [
    headerPath,
    "(",
    "-size", "34x34", "xc:none",
    "-fill", "rgba(255,255,255,0.94)",
    "-draw", "roundrectangle 0,0,33,33,9,9",
    "(", MASTER_LOGO, "-filter", "Lanczos", "-resize", "26x26", ")",
    "-gravity", "center", "-composite",
    ")",
    "-gravity", "NorthWest", "-geometry", "+103+10", "-composite",
    "-type", "TrueColor", "-compress", "none", `BMP3:${headerPath}`,
  ]);

  console.log("Composited official AegisPC logo.png onto sidebar.bmp and header.bmp (24-bit BI_RGB BMP3)");
}
