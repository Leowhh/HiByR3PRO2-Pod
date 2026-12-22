/**
 * core/display.ts
 * 由 legacy/index.html 拆分：原行 5717-5727
 */
import { constrain, el, screen } from '@/engine/core/dom';
import { displayClock4 } from '@/engine/data/timezones';
import { cfg, state, view } from '@/engine/state/store';

export function warmthLabel4(v){return (5000-Math.round(constrain(v,0,100)*.3)*100)+' K'}
export function updateWarmth(){
 const h=displayClock4().getHours();
 const active=cfg.night===1||(cfg.night===2&&(h>=19||h<7));
 el('amber').style.opacity=active&&view()!=='videoScreen4'?.07+cfg.warm*.003:0
}
export const amberShade=document.createElement('div');

amberShade.id='amber';
screen.append(amberShade);
state.albumMode=cfg.albumView===1?'list':'grid';

