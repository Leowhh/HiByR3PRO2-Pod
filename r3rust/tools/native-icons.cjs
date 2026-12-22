'use strict';

const { readFileSync } = require('node:fs');
const { join } = require('node:path');

// The prototype supplies the vector faces without the live clock hands.
// Keep this list in sync with tile_data in shell/apps/icons.rs.
const apps = [
  'music', 'audiobook', 'clock', 'settings', 'fileManager', 'folders',
  'eq', 'albums', 'artists', 'queue', 'now', 'collections',
];
const clearFaces = new Set(['settings', 'fileManager', 'folders', 'albums']);

function launcherIcons(src) {
  const css = readFileSync(join(src, 'styles/sim.css'), 'utf8');
  const rules = new Map();
  for (const [, selector, body] of css.matchAll(/(\.glyph(?:\[data-art="\w+"\](?:\[data-finish="[01]"\])?)?)\s*\{([^}]*)\}/g)) {
    rules.set(selector, body);
  }

  function svg(selector, variable = 'fg') {
    const rule = rules.get(selector);
    const url = rule?.match(/--(cut|fg):\s*url\(["']\.\.\/assets\/(art-[\w-]+\.svg)["']\)/);
    if (!url || url[1] !== variable) throw new Error(`Missing --${variable} for ${selector} in sim.css`);
    const data = readFileSync(join(src, 'assets', url[2]), 'utf8').trim();
    if (!/^<svg [^>]*viewBox="0 0 80 80"[^>]*>[\s\S]+<\/svg>$/.test(data)) {
      throw new Error(`Unexpected SVG geometry in ${url[2]}`);
    }
    return data;
  }

  const plate = svg('.glyph', 'cut').match(/<path [^>]*fill="#000" stroke="#000" stroke-width="1\.1"\/>/)?.[0];
  if (!plate) throw new Error('Missing launcher plate in --cut');
  const glass = plate.replace('fill="#000" stroke="#000"',
    'fill="#435772" fill-opacity=".54" stroke="white" stroke-opacity=".25"');
  const withPlate = (face, background) => face.replace(/^<svg [^>]*>/, tag => tag + background);
  const result = {};
  for (const name of apps) {
    const base = `.glyph[data-art="${name}"]`;
    const clear = base + '[data-finish="1"]';
    const flat = svg(base);
    const color = rules.get(base).match(/--solid:\s*(#[\da-f]{6})\b/i)?.[1];
    if (!color) throw new Error(`Missing --solid for ${name} in sim.css`);
    result[name] = svg(base + '[data-finish="0"]');
    result[name + '-clear'] = withPlate(clearFaces.has(name) || rules.has(clear) ? svg(clear) : flat, glass);
    result[name + '-flat'] = withPlate(flat, plate.replaceAll('#000', color));
  }
  return result;
}

function jackStops(src) {
  const css = readFileSync(join(src, 'styles/jacks.css'), 'utf8');
  const gradient = css.match(/\.portJack\s*\{[^}]*conic-gradient\(from 13deg,([^)]+)\)/)?.[1];
  if (!gradient) throw new Error('Missing .portJack conic gradient in jacks.css');
  return gradient.split(',').map((stop, i, all) => {
    const match = stop.trim().match(/^(#[\da-f]{6})(?:\s+(\d+)deg)?$/i);
    if (!match || (match[2] == null && i !== 0 && i !== all.length - 1)) {
      throw new Error(`Invalid .portJack color stop: ${stop}`);
    }
    return [match[2] == null ? (i === 0 ? 0 : 1) : Number(match[2]) / 360, match[1]];
  });
}

// Serialized for Chromium. All drawing helpers must live inside this function.
function drawJack({ bal, stops }) {
  function context(size) {
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = size;
    return canvas.getContext('2d');
  }
  const c = context(320);
  c.scale(4, 4);
  c.translate(40, 40);
  function disk(radius, color, y = 0) {
    c.fillStyle = color;
    c.beginPath();
    c.arc(0, y, radius, 0, 2 * Math.PI);
    c.fill();
  }

  // CSS conic gradients start at 12 o'clock, Canvas at 3 o'clock.
  const gold = c.createConicGradient((13 - 90) * Math.PI / 180, 0, 0);
  for (const stop of stops) gold.addColorStop(...stop);
  c.shadowColor = '#0005';
  c.shadowOffsetY = 10;
  c.shadowBlur = 21;
  disk(33.5, '#0009');
  c.shadowColor = 'transparent';
  disk(32.25, gold);
  disk(32.25, '#62310444');
  disk(32.25, '#fff1b762');
  disk(30.75, gold);
  disk(30.75, '#63330042');
  disk(28, gold);

  const r = bal ? 25.5 : 22.5;
  const socket = c.createRadialGradient(0, 4, 0, 0, 4, r * 1.55);
  socket.addColorStop(0, '#08090a');
  socket.addColorStop(0.25, '#08090a');
  socket.addColorStop(0.5, '#31291e');
  socket.addColorStop(0.54, '#050506');
  socket.addColorStop(0.7, '#493a21');
  disk(r + 1.6, '#ffebb8aa', 1.4);
  disk(r + 1.3, '#3e2607');
  disk(r, socket);
  const rim = c.createRadialGradient(0, 2, r * 0.65, 0, 2, r + 1);
  rim.addColorStop(0, '#0000');
  rim.addColorStop(1, '#000d');
  disk(r, rim);

  const out = context(80);
  out.imageSmoothingQuality = 'high';
  out.drawImage(c.canvas, 0, 0, 80, 80);
  return out.canvas;
}

module.exports = { launcherIcons, jackStops, drawJack };
