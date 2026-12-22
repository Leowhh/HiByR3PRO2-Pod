/**
 * state/store.ts
 * 由 legacy/index.html 拆分：原行 3065-3096
 *
 * 只保存状态与选择器。持久化写入见 core/save.ts，避免状态容器反向依赖播放模块。
 */
import { pref, resume } from '@/engine/core/persistence';
import { byId, demoQueue } from '@/engine/data/demo-library';

export const cfg={
  glass:0,paper:0,statusBattery:0,statusHz:false,
  randomMode:'song',ratings:{},lists:[],stats:{},output:'3.5 mm',outputEq:{},outputLevels:{},wiredOut:'3.5 mm',lastWireless:null,ownPresets:[],perOutput:true,mono:false,limit:85,guard:true,
  layout:0,accent:0,fullLyrics:false,lineOffsets:{},albumSort:0,
  vol:35,bright:90,eqOn:false,gains:[0,0,0,0,0],preamp:0,metal:0,showHints:true,
  light:false,random:false,loop:1,favorites:['d1t0','d3t2','d8t0'],history:[],sort:0,
  twelve:false,clockFace:0,cal:1,net:false,bt:false,linked:'',wifi:'',...pref
};
export const state={
  continuation:resume?.continuation||null,
  base:resume?.base||resume?.list||demoQueue.slice(),flip:0,orderEdit:false,cycle:null,
  cur:resume?.cur||demoQueue[0],list:resume?.list||demoQueue.slice(),source:resume?.source||'全部歌曲',
  pos:resume?pref.resumeMode===1?pref.longPositions?.[resume.cur]||0:resume.pos:pref.resumeMode===0||pref.resumeMode===1?0:102,playing:false,pausedTrack:null,clock:0,sleepAt:0,sleepEnd:false,sleepMin:30,
  overlay:'',shade:null,locked:false,off:false,shutdown:false,tools:false,
  busy:false,filtered:[],query:'',kb:true,composing:false,layerEdit:false,albumMode:'grid',
  stack:[{id:'home'}],extra:resume?.pins||[],device:'',lastLyric:-1,lyricUntil:0,
  scrub:null,scrolling:false,token:0,groupItems:[],nextReserve:null,played:[],change:0
};
export const current=()=>byId.get(state.cur);
export const lyricNudge=()=>cfg.lineOffsets[state.cur]||0;
export const scene=()=>state.stack[state.stack.length-1];
export const view=()=>scene().id;
export const isFavorite=(id=state.cur)=>cfg.favorites.includes(id);
export const whenever=()=>performance.now()/1000;
