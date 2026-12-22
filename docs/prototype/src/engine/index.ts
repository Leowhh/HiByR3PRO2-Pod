/**
 * 交互引擎入口。
 *
 * 引擎源码按职责拆在 src/engine 下，但执行时由 vite.config.ts 的 engineRuntime 插件
 * 按 engine.manifest.json 的顺序拼接成单一作用域（等价于原 index.html 里的 IIFE）。
 * 这样既能单文件编辑，又保留原来确定的求值顺序。
 *
 * 模块内的 import / export 仅用于类型检查与阅读，运行时会被移除。
 */
import { bootEngine as installEngine } from 'virtual:engine-runtime';

export function bootEngine() {
  installEngine();
}
