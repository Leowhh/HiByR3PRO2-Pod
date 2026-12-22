// Offline authoring only. Cargo consumes the resulting RGB and alpha planes.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright-core');
const { launcherIcons, jackStops, drawJack } = require('./native-icons.cjs');

const src = path.resolve(__dirname, '../../docs/prototype/src');
const out = path.resolve(__dirname, '../player/assets');
const papers = [0, 2, 3, 4, 5]; // Stable settings IDs. 1 was retired.

function imageUri(type, data) {
  return 'data:image/' + type + ';base64,' + Buffer.from(data).toString('base64');
}

// Runs in a blank page with local data URLs only. Preserve the original
// launcher crop, tonal overlay and 4x vector rasterisation before packing.
async function raster({ kind, url, bal, stops, side = 120 }) {
  const context = (w, h) => {
    const canvas = document.createElement('canvas');
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    ctx.imageSmoothingQuality = 'high';
    return ctx;
  };
  let c;
  if (kind === 'jack') {
    c = window.drawJack({ bal, stops }).getContext('2d');
  } else {
    const im = new Image();
    im.src = url;
    await im.decode();
    if (kind === 'icon') {
      const size = 4 * side;
      const hi = context(size, size);
      hi.drawImage(im, 0, 0, size, size);
      c = context(side, side);
      c.drawImage(hi.canvas, 0, 0, side, side);
    } else if (kind === 'cover') {
      if (im.width !== im.height || im.width < 1254) throw Error('Expected original vinyl PNG');
      c = context(336, 336);
      c.drawImage(im, 0, 0, 336, 336);
    } else {
      if (im.width * 3 !== im.height * 2 || im.width < 768) throw Error('Unexpected lake source');
      c = context(480, 720);
      const glass = kind === 'glass';
      const p = glass ? 36 : 15;
      if (glass) {
        // Edge samples outside the expanded crop must remain opaque.
        c.fillStyle = '#172749';
        c.fillRect(0, 0, 480, 720);
        c.filter = 'blur(21px) saturate(125%)';
      }
      c.drawImage(im, -p, -1.5 * p, 480 + 2 * p, 720 + 3 * p);
      c.filter = 'none';
      const shade = c.createLinearGradient(0, 0, 0, 720);
      for (const [y, color] of [[0, '#17274950'], [.34, '#09162e05'], [.63, '#08162d25'], [1, '#050d2475']]) {
        shade.addColorStop(y, color);
      }
      c.fillStyle = shade;
      c.fillRect(0, 0, 480, 720);
      if (glass) {
        const small = context(240, 360);
        small.drawImage(c.canvas, 0, 0, 240, 360);
        c = small;
      }
    }
  }
  const { width, height } = c.canvas;
  const rgba = c.getImageData(0, 0, width, height).data;
  const n = width * height;
  const mask = kind === 'icon' || kind === 'jack';
  const bytes = new Uint8Array((mask ? 4 : 3) * n);
  for (let i = 0; i < n; i++) {
    bytes[3 * i] = rgba[4 * i];
    bytes[3 * i + 1] = rgba[4 * i + 1];
    bytes[3 * i + 2] = rgba[4 * i + 2];
    if (mask) bytes[3 * n + i] = rgba[4 * i + 3];
    else if (rgba[4 * i + 3] !== 255) throw Error('Unexpected transparency in ' + kind);
  }
  let result = '';
  for (let i = 0; i < bytes.length; i += 16384) {
    result += String.fromCharCode(...bytes.subarray(i, i + 16384));
  }
  return btoa(result);
}

async function main() {
  const home = fs.readFileSync(path.join(src, 'engine/data/home.ts'), 'utf8');
  const lake = home.match(/\blake\s*=\s*assetUrl\(['"](art-[a-f0-9]+\.jpg)['"]\)/)?.[1];
  if (!lake) throw Error('Missing lake in home.ts');
  const url = imageUri('jpeg', fs.readFileSync(path.join(src, 'assets', lake)));
  const icons = launcherIcons(src);
  const stops = jackStops(src);
  const files = new Map();
  const browser = await chromium.launch({ channel: 'chrome', args: ['--disable-gpu'] });
  try {
    const page = await browser.newPage({ offline: true });
    await page.addScriptTag({ content: 'window.drawJack = ' + drawJack.toString() });
    const render = async params => Buffer.from(await page.evaluate(raster, params), 'base64');
    for (const kind of ['lake', 'glass']) files.set(kind + '.rgb', await render({ kind, url }));
    const sleeves = [];
    for (const id of papers) {
      const png = fs.readFileSync(path.join(__dirname, 'vinyl', id + '.png'));
      sleeves.push(await render({ kind: 'cover', url: imageUri('png', png) }));
    }
    files.set('local-art.rgb', Buffer.concat(sleeves));
    for (const [name, svg] of Object.entries(icons)) {
      files.set(name + '.tile', await render({ kind: 'icon', url: imageUri('svg+xml', svg) }));
    }
    // Small badges and the large audiobook illustration have their own
    // sampling grid. Pack each atlas by material, then by native app ID.
    const launchers = ['music', 'audiobook', 'clock', 'settings', 'fileManager'];
    for (const [side, names] of [[34, launchers], [47, launchers.slice(0, 4)], [172, ['audiobook']]]) {
      const colors = [], masks = [];
      for (const suffix of ['', '-clear', '-flat']) {
        for (const name of names) {
          const url = imageUri('svg+xml', icons[name + suffix]);
          const tile = await render({ kind: 'icon', url, side });
          colors.push(tile.subarray(0, 3 * side * side));
          masks.push(tile.subarray(3 * side * side));
        }
      }
      files.set('icons-' + side + '.tile', Buffer.concat([...colors, ...masks]));
    }
    for (const bal of [false, true]) {
      files.set(bal ? 'jack44.tile' : 'jack35.tile', await render({ kind: 'jack', bal, stops }));
    }
  } finally {
    await browser.close();
  }
  const check = process.argv.includes('--check');
  for (const [name, data] of files) {
    const folder = name === 'local-art.rgb' ? 'covers' : name.endsWith('.rgb') ? 'wallpapers' : 'icons';
    const dest = path.join(out, folder, name);
    if (check) {
      if (!fs.readFileSync(dest).equals(data)) throw Error('Resource drift: ' + name);
    } else {
      fs.mkdirSync(path.dirname(dest), { recursive: true });
      if (!fs.existsSync(dest) || !fs.readFileSync(dest).equals(data)) fs.writeFileSync(dest, data);
    }
  }
  console.log(check ? 'Verified' : 'Compiled', files.size, 'resources with Chrome', browser.version());
}
main().catch(error => { console.error(error); process.exitCode = 1; });
