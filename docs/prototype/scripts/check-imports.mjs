/**
 * 只检查"找不到名字 / 找不到模块"这类会直接导致运行时崩溃的问题。
 * 引擎是从单文件机械拆分而来，历史代码没有类型标注，全量 tsc 会报大量类型噪声；
 * 但只要没有 TS2304 / TS2305 / TS2307，模块边界就是完整的。
 */
import { execSync } from 'node:child_process';

const FATAL = /error (TS2304|TS2305|TS2307|TS2459|TS2552):/;
let out = '';
try {
  out = execSync('npx tsc --noEmit', { encoding: 'utf8', maxBuffer: 128 * 1024 * 1024 });
} catch (error) {
  out = String(error.stdout || '');
}
const fatal = out.split('\n').filter((line) => FATAL.test(line));
if (fatal.length) {
  console.error(fatal.join('\n'));
  console.error(`\n发现 ${fatal.length} 个缺失的导入或模块，运行会失败。`);
  process.exit(1);
}
console.log('导入检查通过：没有缺失的标识符或模块。');
