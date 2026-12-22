/**
 * core/routing.ts
 * 由 legacy/index.html 拆分：原行 7384-7410
 */
import { ac } from '@/engine/core/audio-engine';
import { toneWidth } from '@/engine/core/audio-mix';
import { constrain } from '@/engine/core/dom';
import { cfg } from '@/engine/state/store';
import { extendConfig } from '@/engine/ui/extensions';

// Keep the output bus stereo even for a mono source. Attenuation never boosts the opposite side.

// Collapse legacy percentage-based pan into the one balance control.
// Approximate the old attenuated channel in dB. No makeup gain or cross-channel panning.
export function balanceLabel5(v){return +v===0?'居中':(v>0?'偏右 ':'偏左 ')+Math.abs(v)+' dB'}

export const matrix4=[];
export function routeStereo4(join,output){
 const split=ac.createChannelSplitter(2),merge=ac.createChannelMerger(2);join.connect(split);
 for(let i=0;i<2;i++)for(let out=0;out<2;out++){
  const v=ac.createGain();v.gain.value=i===out?1:0;
  split.connect(v,i);v.connect(merge,0,out);matrix4.push({v,i,out})
 }
 merge.connect(output)
}
export function setMatrix4(set){
 for(const {v,i,out} of matrix4){
  const same=(cfg.swap4?1-i:i)===out;
  const cut=Math.min(0,cfg.matchLevel4*(out===0?-1:1));
  set(v.gain,(cfg.mono ? .5 : toneWidth(same))*10**(cut/20))
 }
}

extendConfig({bass4:[0,0,0],lowOn4:false,swap4:false,matchLevel4:0});
if(cfg.pan){
 const legacy=constrain(+cfg.pan||0,-100,100);
 const attenuation=-20*Math.log10(Math.max(.001,Math.cos(legacy*Math.PI/200)));
 cfg.matchLevel4=constrain(Math.round(2*(Number(cfg.matchLevel4||0)+Math.sign(legacy)*attenuation))/2,-12,12)
}
delete cfg.pan;

