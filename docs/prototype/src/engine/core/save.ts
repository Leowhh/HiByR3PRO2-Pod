/**
 * core/save.ts
 * 偏好与断点持久化。
 *
 * 单独成模块，让 state/store 保持为叶子状态容器：
 * 若把 savePoint 放在 store 里，store 就必须依赖播放/队列模块，形成循环并让 cfg 在求值期未初始化。
 */
import { keepPosition, saveLong } from '@/engine/core/media-deck';
import { keep } from '@/engine/core/persistence';
import { elapsed } from '@/engine/core/playback';
import { checkpoint4 } from '@/engine/core/queue-model';
import { cfg, current, state } from '@/engine/state/store';

export function savePrefs() {
  if (cfg.eqOn || cfg.peqOn) cfg.graphicOn = false;
  return keep('prefs', { ...cfg, favorites: cfg.favorites, history: cfg.history.slice(0, 10) });
}

export function savePoint() {
  saveLong(); savePrefs();
  if (current().service) return;
  if (cfg.resumeMode === 0) {
    keep('resume', null);
    keep('fileResume', null);
    state.queueCache4 = null;
    return;
  }
  const q = {
    cur: state.cur,
    list: state.list,
    source: state.source,
    pos: cfg.resumeMode === 1 && !keepPosition(current()) ? 0 : elapsed(),
    base: state.base,
    pins: state.extra,
    continuation: state.continuation,
  };
  checkpoint4(q);
}
