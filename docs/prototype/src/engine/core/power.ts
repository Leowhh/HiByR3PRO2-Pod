/**
 * core/power.ts
 * 由 legacy/index.html 拆分：原行 7263-7276
 */
import { signalUse } from '@/engine/core/device-tick';
import { restartAfterShutdown } from '@/engine/core/folder-playback';
import { toggle } from '@/engine/core/playback';
import { autoLook4 } from '@/engine/core/strip';
import { openLayer } from '@/engine/overlays/layer';
import { showStartup } from '@/engine/screens/startup';
import { cfg, state } from '@/engine/state/store';
import { addActions, button4, panels4 } from '@/engine/ui/extensions';
import { remember } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';
import { savePoint } from '@/engine/core/save';

export function chargeLabel(){return Math.round(cfg.battery4)+'%'}
export function autoLimit4(){return [0,5,10,15,20,30,45,60][cfg.offTimeout]||0}
export function boot4(){autoLook4();signalUse();showStartup();restartAfterShutdown()}
export function askShut4(){openLayer('shutting4')}

panels4.set('shutting4',()=>`<div class="veil" data-act="close"></div><div class="tray question4" role="dialog" aria-label="关闭播放器" data-touch="tray"><h3>关闭播放器？</h3><p>${cfg.resumeMode?(cfg.bootPlay&&state.playing?'开机后自动续播。':cfg.resumeMode===2?'保留当前队列和播放位置。':'保留当前曲目。'):'断电记忆已关闭。'}</p><div class="twin4">${button4('close','取消')}${button4('confirmShut4','关机','','solid')}</div></div>`);
addActions({
 shutdown:askShut4,confirmShut4:()=>{
  state.restartMusic=state.playing;state.segment=null;
  if(state.playing)toggle();remember();
  state.off=true;state.locked=true;state.shutdown=true;state.sleepAt=0;state.sleepEnd=false;savePoint();paint()
 }
});

