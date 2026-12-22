/**
 * core/remove-track.ts
 * 由 legacy/index.html 拆分：原行 9312-9328
 */
import { fire } from '@/engine/core/dom';
import { scan4 } from '@/engine/core/scan';
import { byId } from '@/engine/data/demo-library';
import { scene, state, view } from '@/engine/state/store';
import { ask4, register } from '@/engine/ui/extensions';
import { toast } from '@/engine/ui/kit';
import { paint } from '@/engine/ui/render';

// Removing from the current index never deletes the underlying audio file.
export const removedCopies4=new Set();
export function omitTrack4(t){return scan4.omit.has(t.id)||fire('mediaOffline',t)}
export function removeTrack4(id){
 const t=byId.get(id);if(!t)return;
 ask4('从曲库移出？','保留「'+t.title+'」的原文件和播放队列。完整扫描可找回。','移出',()=>{
  scan4.omit.add(id);scan4.version++;
  if(view()==='group'&&scene().info.tracks.includes(id)){
   const sc=scene();sc.info={...sc.info,tracks:sc.info.tracks.filter(k=>k!==id)};
   if(!sc.info.tracks.length)state.stack.pop()
  }
  paint();toast('已从曲库移出',()=>{scan4.omit.delete(id);scan4.version++;paint()})
 })
}

register('deleteSong4',removeTrack4);

