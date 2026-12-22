/**
 * core/files.ts
 * 由 legacy/index.html 拆分：原行 3304-3617
 */
import { player } from '@/engine/core/audio-engine';
import { $, constrain } from '@/engine/core/dom';
import { applyLocalTags } from '@/engine/core/local-tags';
import { chapterTrim4, mp3Chapter4, mp4Meta4, ogg4 } from '@/engine/core/mp4';
import { elapsed, localKey } from '@/engine/core/playback';
import { addTrack, byId } from '@/engine/data/demo-library';
import { parseLrc } from '@/engine/data/tone-presets';
import { current } from '@/engine/state/store';
import { toast } from '@/engine/ui/kit';
import { matchArt7 } from '@/engine/core/artwork';
import { el, fire, pages } from '@/engine/core/dom';
import { restored4 } from '@/engine/core/persistence';
import { newQueue, reconnectLocal, setTrack } from '@/engine/core/playback';
import { makeList } from '@/engine/core/prefs-model';
import { validMediaPath4 } from '@/engine/core/queue-model';
import { removedCopies4 } from '@/engine/core/remove-track';
import { invalidateLibrary4, listArt4, parentPath4, prepareScan4, scan4, showScanning4, sideKey4, stamp4 } from '@/engine/core/scan';
import { usbStorage } from '@/engine/core/usb';
import { library } from '@/engine/data/demo-library';
import { tfBlock, tfHere } from '@/engine/device/board';
import { cfg, state, view } from '@/engine/state/store';
import { navigate, openDirect } from '@/engine/ui/nav';
import { paint, progress } from '@/engine/ui/render';
import { waveform } from '@/engine/ui/screen-chrome';
import { savePoint, savePrefs } from '@/engine/core/save';

export const fileStem=name=>name.replace(/\.[^.]+$/,'').trim();
export const leaf=path=>path.replaceAll('\\','/').split('/').pop().toLowerCase().normalize('NFC');
export const nameKey=name=>fileStem(leaf(name));
export const filePath=file=>(file.webkitRelativePath||file.name).normalize('NFC');
export const audioFile=f=>/\.(mp3|wav|flac|ape|ogg|opus|m4b|m4a|aac)$/i.test(f.name);
export const crcId=key=>{let v=2166136261;for(const ch of key)v=Math.imul(v^ch.codePointAt(0),16777619);return (v>>>0).toString(36)};
export const ascii=bytes=>String.fromCharCode(...bytes);
export const asText=(bytes,enc='utf-8')=>new TextDecoder(enc).decode(bytes).replace(/\0+$/g,'').trim();
export const chooseEncoding=bytes=>{
  if(bytes[0]===255&&bytes[1]===254)return asText(bytes,'utf-16le');
  if(bytes[0]===254&&bytes[1]===255)return asText(bytes,'utf-16be');
  try{return new TextDecoder('utf-8',{fatal:true}).decode(bytes).trim()}catch{return asText(bytes,'gb18030')}
};
export async function readTextFile(f){return chooseEncoding(new Uint8Array(await f.slice(0,2*1024*1024).arrayBuffer()))}
export function fromText(text){
  const timed=parseLrc(text.slice(0,65536));
  if(timed.length)return timed.slice(0,3000).map(l=>({...l,text:l.text.replace(/^v\d+\s*:\s*/i,'')}));
  return text.slice(0,65536).split(/\r?\n/).map(l=>l.trim()).filter(l=>l&&!/^\[.*\]$/.test(l)).slice(0,3000).map(text=>({plain:true,text,time:0}));
}
export function decodeId3(b,enc){return enc===0?asText(b,'windows-1252'):enc===2?asText(b,'utf-16be'):chooseEncoding(b)}
export const synchsafe=(buf,i)=>buf[i]*2097152+buf[i+1]*16384+buf[i+2]*128+buf[i+3];
export const uint24=(buf,i)=>buf[i]*65536+buf[i+1]*256+buf[i+2];
export function endOf(bytes,start,encoding=0){
  const n=encoding===1||encoding===2?2:1;
  for(let i=start;i<bytes.length;i+=n)if(!bytes[i]&&(n===1||!bytes[i+1]))return i+n;
  return bytes.length;
}
export function safeArt(bytes){
  if(!bytes||bytes.length<40||bytes.length>12*1024*1024)return null;
  const type=bytes[0]===255&&bytes[1]===216?'image/jpeg':bytes[0]===137&&bytes[1]===80?'image/png':ascii(bytes.subarray(8,12))==='WEBP'?'image/webp':'';
  return type?URL.createObjectURL(new Blob([bytes],{type})):null
}
export function assignTag(t,k,v){
  const name=({TP2:'albumArtist',TPA:'disc',TPOS:'disc',DISCNUMBER:'disc',DISC:'disc',TPE2:'albumArtist','ALBUM ARTIST':'albumArtist',ALBUMARTIST:'albumArtist',TCON:'genre',GENRE:'genre',TCOM:'composer',COMPOSER:'composer',TDRC:'year',TYER:'year',DATE:'year',YEAR:'year',REPLAYGAIN_TRACK_GAIN:'rgTrack',REPLAYGAIN_ALBUM_GAIN:'rgAlbum',TIT2:'title',TT2:'title',TITLE:'title',TPE1:'artist',TP1:'artist',ARTIST:'artist',TALB:'album',TAL:'album',ALBUM:'album',TRCK:'number',TRK:'number',TRACKNUMBER:'number',LYRICS:'text',UNSYNCEDLYRICS:'text'})[k];
  if(!name||!v)return;
  if(name==='year'){const year=/\d{4}/.exec(v);if(year){t.year=+year[0];t.date4=v.trim().slice(0,10)}return}
  if(name==='rgTrack'||name==='rgAlbum'){const db=parseFloat(v);if(Number.isFinite(db))t[name]=constrain(db,-48,18);return}
  if(name==='number'||name==='disc')t[name]=parseInt(v,10)||1;
  else if(name==='text')t.lines=fromText(v);
  else t[name]=v.replaceAll('\0',', ').trim().slice(0,520);
}
export function id3Meta(t,b){
  let offset=0;
  if(ascii(b.subarray(0,3))==='ID3'){
    const ver=b[3],end=synchsafe(b,6)+10;offset=end;
    const d=new DataView(b.buffer);
    let p=10;if(b[5]&64)p+=ver===4?synchsafe(b,p):d.getUint32(p)+4;
    while(p+10<=Math.min(end,b.length)){
      const k=ascii(b.subarray(p,p+(ver===2?3:4)));if(!/^[A-Z0-9]{3,4}$/.test(k))break;
      const len=ver===2?uint24(b,p+3):ver===4?synchsafe(b,p+4):d.getUint32(p+4);
      p+=ver===2?6:10;if(!len)continue;if(p+len>b.length)break;
      const data=b.subarray(p,p+len),enc=data[0];p+=len;
      if(k==='CHAP')mp3Chapter4(t,data,ver);
      else if(k==='APIC'||k==='PIC'){
        const mimeEnd=k==='PIC'?4:endOf(data,1);
        const picType=data[mimeEnd],start=endOf(data,mimeEnd+1,enc);
        if(!t.pic||picType===3)t.pic=safeArt(data.subarray(start))||t.pic;
      }else if(k==='USLT'||k==='ULT'){
        const start=endOf(data,4,enc);
        t.lines=fromText(decodeId3(data.subarray(start,start+65536),enc))
      }else if(k==='TXXX'){
        const pair=decodeId3(data.subarray(1,4096),enc).split(/\0+/);if(pair.length>1)assignTag(t,pair[0].toUpperCase(),pair[1])
      }else if(k[0]==='T')assignTag(t,k,decodeId3(data.subarray(1,4096),enc))
    }
  }
  for(let i=offset;i<Math.min(b.length-4,offset+8192);i++){
    if(b[i]!==255||(b[i+1]&224)!==224)continue;
    const ver=b[i+1]>>3&3,rate=(b[i+2]>>2)&3;
    if(ver===1||rate===3)continue;
    t.rate=[44100,48000,32000][rate]/(ver===3?1:ver===2?2:4);
    t.channels=(b[i+3]>>6)===3?1:2;break;
  }
}
export function flacMeta(t,b){
  let p=4;
  const d=new DataView(b.buffer);
  while(p+4<=b.length){
    const type=b[p]&127,last=b[p]&128,len=uint24(b,p+1);p+=4;
    const e=p+len;if(e>b.length)break;
    if(type===0&&len>=34){
      t.rate=(b[p+10]<<12)+(b[p+11]<<4)+(b[p+12]>>4);
      t.channels=((b[p+12]>>1)&7)+1;t.bits=((b[p+12]&1)<<4)+(b[p+13]>>4)+1;
    }else if(type===4){
      let j=p+4+d.getUint32(p,true);
      const count=d.getUint32(j,true);j+=4;
      for(let i=0;i<count&&j+4<e;i++){
        const n=d.getUint32(j,true);j+=4;if(j+n>e)break;
        const s=asText(b.subarray(j,Math.min(j+n,j+65536))),k=s.indexOf('=');
        if(k>0)assignTag(t,s.slice(0,k).toUpperCase(),s.slice(k+1));j+=n;
      }
    }else if(type===6){
      const picType=d.getUint32(p);let a=p+8+d.getUint32(p+4);a+=4+d.getUint32(a)+16;
      const n=d.getUint32(a);a+=4;
      if(a+n<=e&&(!t.pic||picType===3))t.pic=safeArt(b.subarray(a,a+n))||t.pic;
    }
    if(last)break;p=e;
  }
}
export function wavMeta(t,b){
  const d=new DataView(b.buffer);
  for(let p=12;p+24<=b.length;){
    const n=d.getUint32(p+4,true);
    if(ascii(b.subarray(p,p+4))==='fmt '){
      t.channels=d.getUint16(p+10,true);t.rate=d.getUint32(p+12,true);t.bits=d.getUint16(p+22,true);break
    }
    p+=8+n+(n%2)
  }
}
export function getDuration(url){
  return new Promise(done=>{
    const a=document.createElement('audio');
    const finish=val=>{clearTimeout(timer);a.onloadedmetadata=null;a.onerror=null;a.removeAttribute('src');a.load();done(val)};
    const timer=setTimeout(()=>finish(0),7000);
    a.onloadedmetadata=()=>finish(Number.isFinite(a.duration)?a.duration:0);a.onerror=()=>finish(0);a.preload='metadata';a.src=url;
  })
}
export async function fileTrack(f,force=false){
  const path=filePath(f),folder=path.split('/').at(-2)||'本地导入',name=fileStem(f.name);
  if(!f.size)return null;
  const id=await localKey(f,path),known=byId.get(id);
  if(known&&!force)return known;
  const url=URL.createObjectURL(f),len=await getDuration(url);
  if(!len){URL.revokeObjectURL(url);return null}
  const parts=name.split(/\s+-\s+/);
  const t={id,path,folder,album:folder,title:parts.length>1?parts.slice(1).join(' - '):name,artist:parts.length>1?parts[0]:'未知歌手',url,
    rate:0,bits:null,channels:null,number:1,format:f.name.split('.').at(-1).toUpperCase(),starts:0,len,sourceFile:f,seed:parseInt(id.slice(1),36)%1113};
  try{
    let b=new Uint8Array(await f.slice(0,Math.min(256*1024,f.size)).arrayBuffer());
    const header=ascii(b.subarray(0,4));
    if(header==='fLaC'||header.startsWith('ID3')&&synchsafe(b,6)>b.length)b=new Uint8Array(await f.slice(0,Math.min(12*1024*1024,f.size)).arrayBuffer());
    if(header==='fLaC')flacMeta(t,b);
    else if(header==='RIFF')wavMeta(t,b);
    else if(header==='OggS')ogg4(t,new Uint8Array(await f.slice(0,8388608).arrayBuffer()));
    else if(/\.m4[ab]$/i.test(f.name))await mp4Meta4(t,f);
    else id3Meta(t,b);
  }catch{}
  t.chapters=chapterTrim4(t.chapters,0,t.len);applyLocalTags(t);t.created4=f.lastModified||Date.now();if(known&&force){const old=known.url;delete known.pic;delete known.localPictures7;Object.assign(known,t);if(old&&old!==player.src)URL.revokeObjectURL(old);return known}return t
}
export function parseCue(text){
  let current=null,album='',performer='',file='';
  const rows=[];
  for(const raw of text.split(/\r?\n/)){
    const m=raw.trim().match(/^(FILE|TITLE|PERFORMER|TRACK|INDEX)\s+(.+)/i);if(!m)continue;
    const name=m[1].toUpperCase(),s=m[2].trim(),val=s.match(/^"(.*)"/)?.[1]||s;
    if(name==='FILE'){file=leaf(s.match(/^"(.*)"/)?.[1]||s.replace(/\s+\w+$/,''));current=null}
    if(name==='TRACK'){current={file,number:parseInt(s,10),album,artist:performer};continue}
    if(name==='TITLE'){if(current)current.title=val;else album=val}
    if(name==='PERFORMER'){if(current)current.artist=val;else performer=val}
    if(name==='INDEX'&&current){
      const x=s.match(/^01\s+(\d+):(\d+):(\d+)/);
      if(x){current.starts=+x[1]*60+Number(x[2])+x[3]/75;rows.push(current)}
    }
  }
  return rows;
}
export function lyricSegment(lines,starts,len){
  if(!lines||lines[0]?.plain)return lines;
  return lines.filter(l=>l.time>=starts&&l.time<starts+len).map(l=>({...l,time:l.time-starts}))
}
export function addCue(t,rows){
  const tracks=[];
  for(let i=0;i<rows.length;i++){
    const r=rows[i],end=rows[i+1]?.starts??t.len;
    if(end<=r.starts||end>t.len+.1||r.starts>=t.len)continue;
    const title=r.title||('第 '+(i+1)+' 轨'),id=t.id+'c'+(i+1);
    const v={...t,id,album:r.album||t.album,artist:r.artist||t.artist,title,number:r.number||i+1,starts:r.starts,len:end-r.starts,cue:true,albumDuration:t.len,
      chapters:chapterTrim4(t.chapters,r.starts,end-r.starts),lines:lyricSegment(t.lines,r.starts,end-r.starts)};
    tracks.push(byId.has(id)?Object.assign(byId.get(id),v):addTrack(v))
  }
  return tracks;
}
export function playlistText4(pl){
  const lines=['#EXTM3U'];
  for(const id of pl.ids){
    const t=byId.get(id);if(!t)continue;
    lines.push('#EXTINF:'+Math.floor(t.len)+','+(t.artist+' - '+t.title).replace(/[\r\n]/g,' '),'#R3ID:'+t.id,(t.path||t.title).replace(/[\r\n]/g,' '));
  }
  return lines.length<2?'':lines.join('\n')+'\n'
}
export function exportPlaylist(pl){
  const text=playlistText4(pl);if(!text){toast('请先导入歌单里的歌曲');return}
  const url=URL.createObjectURL(new Blob([text],{type:'audio/x-mpegurl'}));
  const a=document.createElement('a');a.href=url;a.download=pl.name.replace(/[\/:*?"<>|\\]/g,'_')+'.m3u8';a.click();setTimeout(()=>URL.revokeObjectURL(url),5000)
}
export function matchPlaylist(text,label){
  let note='';const ids=[];
  for(const line of text.split(/\r?\n/)){
    const name=line.trim();if(!name)continue;
    if(name.startsWith('#R3ID:')){note=name.slice(6);continue}
    if(name[0]==='#')continue;
    const tracks=library.filter(t=>leaf(t.path)===leaf(name));
    if(byId.has(note))ids.push(note);else if(tracks.length===1)ids.push(tracks[0].id);
    note=''
  }
  return ids.length?makeList(label,[...new Set(ids)]):''
}
export let importing=false;
export async function importFiles(files,spokenMode='',job=null){
  if(!files.length||importing)return;
  if(usbStorage()||!job&&!tfHere())return toast(tfBlock());
  importing=true;
  let unreadable=0,matched=0,playlists=0;
  const list=prepareScan4(files),added=[],cues=[],lyrics=new Map(),pictures=new Map(),songs=list.filter(audioFile);
  fire('fileSelection',list);
  if(!job){state.locked=false;state.off=false;state.shutdown=false;state.overlay='';paint();toast('正在读取本地文件…',null,30000)}
  try{
    for(const f of list){
      const key=sideKey4(f);
      if(/\.lrc$/i.test(f.name)||(!lyrics.has(key)&&/\.txt$/i.test(f.name)))lyrics.set(key,fromText(await readTextFile(f)));
      if(/\.(jpe?g|png|webp)$/i.test(f.name)&&f.size<=12*1024*1024){
        const pic=safeArt(new Uint8Array(await f.arrayBuffer()));if(pic)pictures.set(key,pic);
      }
      if(/\.cue$/i.test(f.name))cues.push(...parseCue(await readTextFile(f)).map(row=>({...row,dir4:parentPath4(filePath(f))})));
    }
    for(const f of songs){
      let t;
      if(job?.cancelled)break;
      try{t=await fileTrack(f,!!job)}catch{}
      if(job){job.done++;if(t)scan4.seen.set(filePath(f),stamp4(f));showScanning4()}
      if(!t){unreadable++;continue}
      if(removedCopies4.delete(t.id)){const old=byId.get(t.id);if(old)old.sourceFile=f}
      if(!job)scan4.omit.delete(t.id);
      const key=sideKey4(f),dir=parentPath4(filePath(f));
      matchArt7(t,pictures.get(key),['cover','folder','front'].map(name=>pictures.get(dir+'/'+name)).filter(Boolean));
      t.lines=lyrics.get(key)||t.lines;
      const groups=cues.filter(r=>r.dir4===dir&&(r.file===leaf(f.name)||nameKey(r.file)===nameKey(f.name)));
      const parts=groups.length?addCue(t,groups):[];
      if(parts.length)added.push(...parts);
      else added.push(byId.get(t.id)||addTrack(t));
    }
    for(const t of library.filter(t=>!t.demo)){
      const key=parentPath4(t.path)+'/'+nameKey(t.path),l=lyrics.get(key)||lyrics.get('/'+nameKey(t.path));
      if(l){t.lines=lyricSegment(l,t.starts,t.len);matched++}
      if(pictures.has(key)){matchArt7(t,pictures.get(key));matched++}
    }
    for(const t of added){
      if(t.sourceFile)scan4.seen.set(t.path,stamp4(t.sourceFile));
      const mode=spokenMode||cfg.localModes[t.id]||(/(^|\/)Podcasts?\//i.test(t.path)?'podcast':/(^|\/)Audiobooks?\/|\.m4b$/i.test(t.path)?'audiobook':'');
      if(mode)cfg.localModes[t.id]=mode;
    }
    if(added.length){invalidateLibrary4();savePrefs()}
    const restoredRefs=added.length?reconnectLocal():0;
    for(const f of list.filter(x=>/\.m3u8?$/i.test(x.name))){
      if(job&&scan4.seen.get(filePath(f))===stamp4(f))continue;
      scan4.seen.set(filePath(f),stamp4(f));
      const ok=validMediaPath4(filePath(f))&&matchPlaylist(await readTextFile(f),fileStem(f.name));
      if(ok){playlists++;const art=pictures.get(sideKey4(f));if(art)listArt4.set(ok,art)}
    }
    if(job)return {added:added.length,unreadable,matched,restoredRefs,playlists};
    if(added.length){
      const queue=[...new Set(added.map(t=>t.id))],prior=restored4('fileResume');
      if(spokenMode){openDirect(spokenMode);toast('已添加 '+queue.length+' 段音频');return}
      const restore=(cfg.resumeMode!==0)&&!state.playing&&prior?.list?.length&&prior.list.every(id=>byId.has(id))&&queue.includes(prior.cur);
      if(state.playing){navigate('local')}
      else{
        if(restore){
          state.list=prior.list;state.continuation=prior.continuation||null;state.source=prior.source;state.base=prior.base||prior.list.slice();state.extra=prior.pins||[];
        }else {cfg.random=false;newQueue(queue,'本次导入');savePrefs()}
        setTrack(restore?prior.cur:queue[0],false);
        if(restore&&(cfg.resumeMode===2)){state.pos=constrain(prior.pos,0,current().len);savePoint()}
        state.stack=[{id:'home'},{id:'local'},{id:'now'}];paint('fade',true);
      }
      toast((restore?'已恢复断点':'已导入 '+queue.length+' 首')+(restoredRefs?' · 找回 '+restoredRefs+' 首':'')+(playlists?' · '+playlists+' 张歌单':'')+(unreadable?' · 跳过 '+unreadable+' 首':''),null,2400);
    }else if(playlists){openDirect('collections');toast('已导入 '+playlists+' 张歌单')}
    else if(matched){paint();toast('已匹配 '+matched+' 份附属文件')}
    else toast(unreadable?(songs.some(f=>/\.ape$/i.test(f.name))?'浏览器无法试听此 APE 文件':'文件无法解码，请换一首试试'):'请选择音乐与同名附属文件',null,2500);
  }finally{importing=false}
}

export let dragCounter=0;

// Decode only the active, short local item at a reduced analysis rate. A long album uses a true linear seek bar.
export let decoding=false;
export async function measureEnvelope(t){
  if(decoding||!t.sourceFile||t.wave||t.sampled||t.sourceFile.size>48*1024*1024||t.sourceFile.size===0)return;
  const seconds=t.cue?Number(t.albumDuration||1e8):t.len;
  if(seconds>540||!window.OfflineAudioContext)return;
  t.sampled=true;decoding=true;
  try{
    const offline=new OfflineAudioContext(1,1,8000);
    const snd=await offline.decodeAudioData(await t.sourceFile.arrayBuffer());
    const pcm=snd.getChannelData(0);
    for(const song of library.filter(tr=>tr.sourceFile===t.sourceFile)){
      let envelope=[],peak=0;
      for(let i=0;i<80;i++){
        const start=Math.round((song.starts+i/80*song.len)*snd.sampleRate);
        const end=Math.min(pcm.length,Math.round((song.starts+(i+1)/80*song.len)*snd.sampleRate));
        let amp=0,squares=0;
        for(let j=start;j<end;j+=3){const sample=pcm[j];amp=Math.max(amp,Math.abs(sample));squares+=sample*sample}
        const avg=Math.sqrt(squares*3/Math.max(1,end-start));
        const v=.24*amp+.76*avg;envelope.push(v);peak=Math.max(peak,v)
      }
      song.wave=envelope.map(v=>v/Math.max(.012,peak));
      if(!song.channels)song.channels=snd.numberOfChannels;
    }
    if(current().sourceFile===t.sourceFile&&view()==='now'&&cfg.layout===0){
      const n=$('.page:last-child .graph',pages);
      if(n){
        const w=waveform(current());n.classList.remove('pendingWave');
        n.innerHTML=w+'<span class="elapsed" data-fill>'+w+'</span><i class="cuePin"></i>';progress(true)
      }
    }
  }catch{/* Keep the linear progress indicator when an offline codec is unavailable. */}
  finally{decoding=false;const recent=current();if(recent!==t&&!recent.demo&&view()==='now')measureEnvelope(recent)}
}

el('files').addEventListener('change',e=>{const files=Array.from(e.target.files);e.target.value='';importFiles(files).catch(()=>toast('文件读取失败'))});
window.addEventListener('dragenter',e=>{
  if(![...e.dataTransfer.types].includes('Files'))return;e.preventDefault();dragCounter++;el('drop').classList.add('show')
});
window.addEventListener('dragover',e=>{e.preventDefault();if(e.dataTransfer)e.dataTransfer.dropEffect='copy'});
window.addEventListener('dragleave',()=>{if(--dragCounter<=0){dragCounter=0;el('drop').classList.remove('show')}});
window.addEventListener('drop',e=>{
  e.preventDefault();dragCounter=0;el('drop').classList.remove('show');importFiles(e.dataTransfer.files).catch(()=>toast('文件读取失败'))
});

