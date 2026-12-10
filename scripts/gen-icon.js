// Generates a 1024x1024 source icon for `tauri icon`.
// Minimal PNG encoder (RGBA, no external deps) + a simple lightning-bolt logo.
import fs from "node:fs";
import zlib from "node:zlib";

const W = 1024;
const H = 1024;

// ---- tiny PNG encoder ----
function crc32(buf) {
  let table = crc32.table;
  if (!table) {
    table = crc32.table = new Int32Array(256);
    for (let n = 0; n < 256; n++) {
      let c = n;
      for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
      table[n] = c;
    }
  }
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = table[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, "ascii");
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crcBuf]);
}

function encodePng(rgba) {
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(W, 0);
  ihdr.writeUInt32BE(H, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // color type RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const raw = Buffer.alloc((W * 4 + 1) * H);
  for (let y = 0; y < H; y++) {
    raw[y * (W * 4 + 1)] = 0; // filter: none
    rgba.copy(raw, y * (W * 4 + 1) + 1, y * W * 4, (y + 1) * W * 4);
  }
  const idat = zlib.deflateSync(raw, { level: 9 });
  return Buffer.concat([
    sig,
    chunk("IHDR", ihdr),
    chunk("IDAT", idat),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// ---- drawing helpers ----
function roundedRect(px, py, x, y, w, h, r, fill) {
  const inRounded = (X, Y) => {
    const cx = Math.max(x + r, Math.min(X, x + w - r));
    const cy = Math.max(y + r, Math.min(Y, y + h - r));
    const dx = X - cx;
    const dy = Y - cy;
    return dx * dx + dy * dy <= r * r;
  };
  for (let Y = y; Y < y + h; Y++) {
    for (let X = x; X < x + w; X++) {
      if (X >= x + r && X < x + w - r && Y >= y && Y < y + h) {
        px[(Y * W + X) * 4 + 0] = fill[0];
        px[(Y * W + X) * 4 + 1] = fill[1];
        px[(Y * W + X) * 4 + 2] = fill[2];
        px[(Y * W + X) * 4 + 3] = fill[3];
      } else if (inRounded(X, Y)) {
        px[(Y * W + X) * 4 + 0] = fill[0];
        px[(Y * W + X) * 4 + 1] = fill[1];
        px[(Y * W + X) * 4 + 2] = fill[2];
        px[(Y * W + X) * 4 + 3] = fill[3];
      }
    }
  }
}

function inPolygon(X, Y, pts) {
  let inside = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const xi = pts[i][0], yi = pts[i][1];
    const xj = pts[j][0], yj = pts[j][1];
    const intersect =
      yi > Y !== yj > Y && X < ((xj - xi) * (Y - yi)) / (yj - yi) + xi;
    if (intersect) inside = !inside;
  }
  return inside;
}

// ---- draw ----
const px = Buffer.alloc(W * H * 4); // transparent
const bg = [13, 17, 23, 255]; // #0d1117
roundedRect(px, 0, 64, 64, W - 128, H - 128, 200, bg);

// lightning bolt polygon (normalized -> px)
const bolt = [
  [0.62, 0.10],
  [0.30, 0.56],
  [0.47, 0.56],
  [0.38, 0.90],
  [0.72, 0.44],
  [0.53, 0.44],
].map(([u, v]) => [64 + u * (W - 128), 64 + v * (H - 128)]);

for (let Y = 0; Y < H; Y++) {
  for (let X = 0; X < W; X++) {
    if (!inPolygon(X + 0.5, Y + 0.5, bolt)) continue;
    const t = (Y - 64) / (H - 128); // vertical gradient
    const r = Math.round(31 + (56 - 31) * t); // #1f6feb -> #38bdf8
    const g = Math.round(111 + (189 - 111) * t);
    const b = Math.round(235 + (248 - 235) * t);
    px[(Y * W + X) * 4 + 0] = r;
    px[(Y * W + X) * 4 + 1] = g;
    px[(Y * W + X) * 4 + 2] = b;
    px[(Y * W + X) * 4 + 3] = 255;
  }
}

fs.writeFileSync(process.argv[2] || "app-icon.png", encodePng(px));
console.log("wrote", process.argv[2] || "app-icon.png");
