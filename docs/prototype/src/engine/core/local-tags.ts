/**
 * core/local-tags.ts
 * 由 legacy/index.html 拆分：原行 6868-6914
 */
import { asText } from '@/engine/core/files';
import { library } from '@/engine/data/demo-library';
import { indexSpelling } from '@/engine/data/syllables';
import { keys } from '@/engine/stage/index';
import { cfg } from '@/engine/state/store';

// Respect tag corrections made in earlier versions without adding a second file manager.
export function applyLocalTags(t){
 const attrs=cfg.tagChanges?.[t.id];if(!attrs)return;
 for(const key of ['title','artist','album','albumArtist','genre','composer','year']){
   if(typeof attrs[key]==='string')t[key]=attrs[key].slice(0,512);
 }
 t.py=t.ap=t.tp='';indexSpelling(t)
}

// Local preset and M3U archives only.
export async function localZip4(file){
 const tail=new Uint8Array(await file.slice(Math.max(0,file.size-66000)).arrayBuffer()),v=new DataView(tail.buffer);
 let i=tail.length-22;
 while(i>=0&&v.getUint32(i,true)!==0x06054b50)i--;
 if(i<0)throw Error('No ZIP directory');
 const n=v.getUint16(i+10,true),size=v.getUint32(i+12,true),at=v.getUint32(i+16,true);
 if(n>15000||size>8*1024*1024||at+size>file.size)throw Error('Archive too large');
 const data=new Uint8Array(await file.slice(at,at+size).arrayBuffer()),dir=new DataView(data.buffer);
 const items=new Map();
 for(let j=0,k=0;j<n;j++){
  if(dir.getUint32(k,true)!==0x02014b50)throw Error('Archive directory');
  const nl=dir.getUint16(k+28,true),name=asText(data.subarray(k+46,k+46+nl));
  items.set(name,{at:dir.getUint32(k+42,true),codec:dir.getUint16(k+10,true),packed:dir.getUint32(k+20,true),len:dir.getUint32(k+24,true)});
  k+=46+nl+dir.getUint16(k+30,true)+dir.getUint16(k+32,true)
 }
 const read=async(path,limit=1048576,bytes=false)=>{
  const f=items.get(path);if(!f)return '';
  if(f.len>limit||f.packed>limit+65536)throw Error('ZIP entry size limit');
  const h=new DataView(await file.slice(f.at,f.at+30).arrayBuffer());
  if(h.getUint32(0,true)!==0x04034b50)throw Error('ZIP local header');
  const start=f.at+30+h.getUint16(26,true)+h.getUint16(28,true);
  let stream=file.slice(start,start+f.packed).stream();
  if(f.codec===8)stream=stream.pipeThrough(new DecompressionStream('deflate-raw'));
  else if(f.codec!==0)throw Error('Unknown ZIP compression');
  const reader=stream.getReader(),out=new Uint8Array(f.len);let offset=0;
  while(true){
   const {value,done}=await reader.read();if(done)break;
   if(offset+value.byteLength>out.length){await reader.cancel();throw Error('Corrupt entry')}
   out.set(value,offset);offset+=value.byteLength
  }
  return bytes?out:asText(out)
 }
 read.keys=Array.from(items.keys());return read
}

for(const t of library)applyLocalTags(t);

