/**
 * screens/lock.ts
 * 由 legacy/index.html 拆分：原行 8439-8454
 */
import { $, esc, shortTime } from '@/engine/core/dom';
import { up } from '@/engine/core/gestures';
import { icon } from '@/engine/data/icons';
import { overlayContent } from '@/engine/overlays/quick';
import { lockBackground } from '@/engine/overlays/settings';
import { calendarText } from '@/engine/screens/home';
import { cfg, current, state } from '@/engine/state/store';
import { cmd, cover, playBtn } from '@/engine/ui/kit';
import { statusCell } from '@/engine/core/system-prefs';

// Lock follows the system wallpaper. Swiping up is the same on every screen.

export function glance4(){
 const t=current(),controls=cfg.lockLook;
 return `<div class="lockView lockToday glance4 ${controls?'showAll':'plainLock'} ${cfg.light?'paperLight4':''}" data-touch="unlock">
 ${lockBackground()}<div class="lockedStatus">${icon('lock',15)}<span>${cfg.bt?icon('bluetooth',16):''} ${icon('speaker',15)} ${cfg.vol}　${statusCell()}</span></div>
 <div class="dayTime"><b data-currentTime>${shortTime()}</b><span data-date4>${calendarText()}</span></div>
 ${controls?`<section class="nowLock4"><div class="coverGlass4">${cover(t)}</div>
 <div class="lockLabels4"><b class="oneLine">${esc(t.title)}</b><span class="oneLine">${esc(t.artist)}${t.album&&t.album!==t.title?` · ${esc(t.album)}`:""}</span></div>
 <div class="lockLine"><i data-fill></i></div>
 <div class="lockMarks"><small data-time></small><small>${state.sleepAt||state.sleepEnd?`${icon('moon',13)} <span data-sleep></span>`:state.list.indexOf(t.id)+1+' / '+state.list.length}</small><small data-time="left"></small></div>
 <div class="lockKeys">${cmd('prev','上一首','prev',23)}${playBtn('lockplay')}${cmd('next','下一首','next',23)}</div></section>`:`<div class="plainArt">${cover(t)}<b class="oneLine">${esc(t.title)}</b><small class="oneLine">${esc(t.artist)}</small></div>`}
 <button data-act="swipeOnly" class="unlock">${icon('up',19)}上滑解锁</button></div>${state.overlay==='shutting4'?overlayContent():''}`
}

cfg.lockSlide=0;
cfg.lockTime=true;

