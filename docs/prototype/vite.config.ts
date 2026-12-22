import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath, URL } from 'node:url';
import fs from 'node:fs';
import path from 'node:path';

const root = fileURLToPath(new URL('.', import.meta.url));

/**
 * 把 src/engine 下的分模块源码，按 engine.manifest.json 的顺序拼接成单一作用域执行。
 *
 * 原因：这份交互引擎原本是一个 IIFE，模块之间存在大量双向引用与顶层副作用。
 * 直接转成 ESM 后，循环依赖会让 const 在求值期处于 TDZ，进而出现难以定位的空白屏。
 * 拼接后既保留"每个文件只负责一件事"的编辑体验，又恢复原来确定的执行顺序。
 *
 * 约定：引擎模块里的 import / export 仅用于类型检查与阅读；
 * 运行时会被本插件移除，因此不要依赖 import 的副作用。
 */
function engineRuntime() {
  const virtualId = 'virtual:engine-runtime';
  const resolved = '\0' + virtualId;
  return {
    name: 'r3-engine-runtime',
    resolveId(id) {
      if (id === virtualId) return resolved;
      return null;
    },
    load(id) {
      if (id !== resolved) return null;
      const manifestPath = path.join(root, 'engine.manifest.json');
      const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
      const parts = manifest.modules.map((rel) => {
        const file = path.join(root, 'src/engine', rel + '.ts');
        this.addWatchFile(file);
        return fs
          .readFileSync(file, 'utf8')
          .split('\n')
          // 移除引擎内部的模块边界；@/assets 的 import 由下面的前置导入提供。
          .filter((line) => !/^import\s.*from\s'@\/engine\//.test(line))
          .filter((line) => !/^import\s.*from\s'@\/assets';$/.test(line))
          .filter((line) => !/^export\s+.*from\s'@\/engine\//.test(line))
          .filter((line) => !/^export\s*\{/.test(line))
          .map((line) => line.replace(/^export\s+(const|let|var|function|class|async)\b/, '$1'))
          .join('\n');
      });
      return `import { assetUrl } from '@/assets';
function installEngine(){
${parts.join('\n')}
bootEngine();
}
let installed=false;
export function bootEngine(){
  if(installed) return;
  installed=true;
  installEngine();
}
`;
    },
  };
}

// 原型是纯前端、可离线打开的展示件：相对 base 便于直接放到任意静态目录。
export default defineConfig({
  base: './',
  plugins: [react(), engineRuntime()],
  resolve: {
    alias: {
      '@': path.join(root, 'src'),
    },
  },
  server: {
    port: 5199,
    open: false,
  },
});
