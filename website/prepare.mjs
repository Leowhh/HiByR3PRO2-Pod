// 在官网目录中只放通过清单校验的两个 UPT，绝不复制设备备份目录。
import { readFile, writeFile, mkdir, rename } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import players from './releases.js';

const root = fileURLToPath(new URL('../', import.meta.url));
const bundle = join(root, 'website/bundle');
const available = [];

async function prepareFirmware(preset) {
  const data = await readFile(join(root, preset.source));
  if (data.length !== preset.bytes || createHash('sha256').update(data).digest('hex') !== preset.sha256) {
    throw new Error('固件内容与发布清单不匹配，停止打包 ' + preset.source);
  }
  const path = join(bundle, preset.file);
  await writeFile(path + '.tmp', data);
  await rename(path + '.tmp', path);
  available.push(preset.sha256);
  console.log('已核验', preset.file);
}

await mkdir(bundle, { recursive: true });
await writeFile(join(bundle, 'ready.js'), '');
for (const player of players) {
  await prepareFirmware(player.system);
  await prepareFirmware(player.stock);
}
await writeFile(join(bundle, 'ready.js'), 'window.verifiedPackages = ' + JSON.stringify(available) + ';\n');
