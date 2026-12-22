/**
 * core/route-model.ts
 * 由 legacy/index.html 拆分：原行 10038-10058
 */
import { on } from '@/engine/core/dom';
import { sorts } from '@/engine/core/library';
import { wheel4 } from '@/engine/device/remote';
import { cfg, scene } from '@/engine/state/store';
import { addActions, popup4 } from '@/engine/ui/extensions';
import { paint, saveScroll } from '@/engine/ui/render';

addActions({
 browse5:()=>popup4('分类与排序',[
  ...(scene().tab==='songs'?[['sort','歌曲排序 · '+sorts[cfg.sort],'sort']]:[['albumArtists','专辑歌手','artist']]),
  ['genres','音乐流派','tags'],['era4','年代与年份','day'],['composers','作曲家','composer'],
  ['hires','高解析度','hiRes'],['formats','音频格式','formats'],['playPrefs','播放设置','playTune']
 ]),
 listOptions5:()=>popup4('歌单',[
  ['saveQueue','将队列存为歌单','save'],['readLists4','导入歌单','import'],
  ...(cfg.lists.length?[['listBatch4','批量管理','tick']]:[])
 ])
});
on('back',k=>{
 if(k==='library'&&wheel4.embedded&&scene().wheelTab5){
  saveScroll();scene().wheelTab5=false;paint('',true);return true
 }
});

