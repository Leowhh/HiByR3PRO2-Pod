/**
 * core/mp4.ts
 * 由 legacy/index.html 拆分：原行 6915-7061
 */
import { asText, ascii, assignTag, chooseEncoding, decodeId3, safeArt, synchsafe } from '@/engine/core/files';
import { spokenExamples } from '@/engine/screens/spoken';
import { keys, root } from '@/engine/stage/index';
import { view } from '@/engine/state/store';

// Parse MP4 metadata/chapter atoms in a bounded moov read. Text tracks use their original file offsets.
export function dataAt4(bytes){return new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength)}
export function atoms4(b,start=0,end=b.length){
 const d=dataAt4(b),all=[];
 for(let i=start;i+8<=end&&all.length<32000;){
  const n=d.getUint32(i),name=ascii(b.subarray(i+4,i+8)),p=i+(n===1?16:8);
  const size=n===1?Number(d.getBigUint64(i+8)):n||end-i;
  if(size<p-i||i+size>end)break;
  all.push({name,p,end:i+size});i+=size
 }
 return all
}
export function chapterTrim4(list,start=0,len=Infinity){
 if(!list?.length)return [];
 const sorted=list.filter(x=>Number.isFinite(x.time)&&x.time>=0&&x.time<start+len).sort((a,b)=>a.time-b.time);
 const result=[];
 for(const c of sorted){
  const time=Math.max(0,c.time-start);
  if(result.at(-1)?.time===time)result.pop();
  result.push({time,title:c.title?.trim().slice(0,200)||'第 '+(result.length+1)+' 章'})
 }
 return result
}
export function mp3Chapter4(t,b,version){
 const begin=b.indexOf(0)+1;if(!begin||begin+16>b.length)return;
 const d=dataAt4(b),time=d.getUint32(begin)/1000;let title='';
 for(let pos=begin+16;pos+10<b.length;){
  const name=ascii(b.subarray(pos,pos+4)),len=version===4?synchsafe(b,pos+4):d.getUint32(pos+4);pos+=10;
  if(!len||pos+len>b.length)break;
  if(name==='TIT2'){title=decodeId3(b.subarray(pos+1,pos+len),b[pos]);break}
  pos+=len
 }
 (t.chapters??=[]).push({time,title})
}
export async function mp4Meta4(t,file){
 for(let offset=0,steps=0;offset+8<=file.size&&steps++<120;){
  const b=new Uint8Array(await file.slice(offset,offset+16).arrayBuffer()),d=dataAt4(b);
  const size=d.getUint32(0)===1?Number(d.getBigUint64(8)):d.getUint32(0);
  if(size<8||size+offset>file.size)break;
  if(ascii(b.subarray(4,8))==='moov'){
   if(size>24000000)return;
   await readMoov4(t,new Uint8Array(await file.slice(offset,offset+size).arrayBuffer()),file);break
  }
  offset+=size
 }
}
export async function readMoov4(t,b,file){
 const d=dataAt4(b),moov=atoms4(b)[0];if(!moov)return;
 const children=x=>x?atoms4(b,x.p+(x.name==='meta'?4:0),x.end):[];
 const pick=(root,...keys)=>keys.reduce((p,k)=>children(p).find(z=>z.name===k),root);
 const ud=pick(moov,'udta'),fields=pick(ud,'meta','ilst')||pick(moov,'meta','ilst');
 for(const x of children(fields)){
  const tag=pick(x,'data');if(!tag||tag.end-tag.p<8)continue;
  const val=b.subarray(tag.p+8,tag.end);
  const k=({'©nam':'TITLE','©ART':'ARTIST',aART:'ALBUMARTIST','©alb':'ALBUM','©gen':'GENRE','©wrt':'COMPOSER','©day':'DATE','©lyr':'LYRICS'})[x.name];
  if(k)assignTag(t,k,asText(val.subarray(0,65536)));
  if(x.name==='covr')t.pic=safeArt(val);
  if(x.name==='trkn'&&val.length>=4)t.number=dataAt4(val).getUint16(2);
  if(x.name==='disk'&&val.length>=4)t.disc=dataAt4(val).getUint16(2)
 }
 const nero=pick(ud,'chpl');
 if(nero){
  for(const extra of [8,4]){
   let k=nero.p+extra,chapters=[],n=b[k++];
   if(!n)continue;
   for(let r=0;r<n&&k+9<=nero.end;r++){
    const time=Number(d.getBigUint64(k))/1e7;k+=8;
    const len=b[k++];if(k+len>nero.end)break;
    chapters.push({time,title:asText(b.subarray(k,k+len))});k+=len
   }
   if(chapters.length===n){t.chapters=chapters;break}
  }
 }
 for(const tr of children(moov).filter(x=>x.name==='trak')){
  const mdia=pick(tr,'mdia'),handler=pick(mdia,'hdlr'),mdhd=pick(mdia,'mdhd'),stbl=pick(mdia,'minf','stbl');
  if(!handler||!mdhd||!stbl)continue;
  const type=ascii(b.subarray(handler.p+8,handler.p+12));
  const scale=d.getUint32(mdhd.p+(b[mdhd.p]?20:12));
  if(type==='soun'){
   const s=pick(stbl,'stsd');
   if(s&&s.p+44<=s.end){t.channels=d.getUint16(s.p+32)||t.channels;t.rate=d.getUint16(s.p+40)||scale}
   continue
  }
  if(type!=='text'||t.chapters?.length||!scale)continue;
  const ts=pick(stbl,'stts'),sz=pick(stbl,'stsz'),co=pick(stbl,'stco')||pick(stbl,'co64'),map=pick(stbl,'stsc');
  if(!ts||!sz||!co||!map)continue;
  const n=Math.min(d.getUint32(sz.p+8),1500),uniform=d.getUint32(sz.p+4);
  const times=[];let currentTime=0;
  for(let i=ts.p+8;i+8<=ts.end&&times.length<n;i+=8){
   const delta=d.getUint32(i+4)/scale,count=d.getUint32(i);
   for(let j=0;j<count&&times.length<n;j++){times.push(currentTime);currentTime+=delta}
  }
  const mapping=[];
  for(let i=map.p+8;i+12<=map.end;i+=12)mapping.push([d.getUint32(i),d.getUint32(i+4)]);
  const frames=[];let index=0;
  for(let j=0;j<Math.min(d.getUint32(co.p+4),2000)&&index<n;j++){
   let start=co.name==='stco'?d.getUint32(co.p+8+4*j):Number(d.getBigUint64(co.p+8+8*j));
   const count=mapping.findLast(m=>m[0]<=j+1)?.[1]||1;
   for(let k=0;k<count&&index<n;k++,index++){
    const size=uniform||d.getUint32(sz.p+12+index*4);
    if(size>=2&&start+size<=file.size)frames.push({offset:start,len:Math.min(size,1024),time:times[index]});
    start+=size
   }
  }
  const chapters=[];
  for(const m of frames){
   const bytes=new Uint8Array(await file.slice(m.offset,m.offset+m.len).arrayBuffer());
   const length=dataAt4(bytes).getUint16(0);chapters.push({time:m.time,title:chooseEncoding(bytes.subarray(2,2+length))})
  }
  t.chapters=chapters
 }
}
export function ogg4(t,b){
 let pos=0,packets=[],currentBytes=[],total=0;
 while(pos+27<b.length&&packets.length<3&&total<8*1024*1024){
  if(ascii(b.subarray(pos,pos+4))!=='OggS')break;
  const n=b[pos+26],segments=b.subarray(pos+27,pos+27+n);
  pos+=27+n;
  for(const len of segments){
   if(pos+len>b.length)break;
   currentBytes.push(b.subarray(pos,pos+len));total+=len;pos+=len;
   if(len<255){
    const pkt=new Uint8Array(total);let z=0;
    for(const v of currentBytes){pkt.set(v,z);z+=v.length}packets.push(pkt);
    currentBytes=[];total=0;if(packets.length===3)break
   }
  }
 }
 if(packets.length<2)return;
 const [hdr,comments]=packets,opus=ascii(hdr.subarray(0,8))==='OpusHead';
 t.channels=hdr[opus?9:11];t.rate=opus?48000:dataAt4(hdr).getUint32(12,true);
 const view=dataAt4(comments),head=opus?8:7;
 let i=head+4+view.getUint32(head,true);const count=view.getUint32(i,true);i+=4;
 for(let n=0;n<count&&i+4<=comments.length;n++){
  const size=view.getUint32(i,true);i+=4;if(i+size>comments.length)break;
  const tag=asText(comments.subarray(i,i+size));i+=size;
  const j=tag.indexOf('=');if(j<0)continue;
  const k=tag.slice(0,j).toUpperCase(),v=tag.slice(j+1);
  if(k==='METADATA_BLOCK_PICTURE'||k==='COVERART'){
   const raw=Uint8Array.from(atob(v),c=>c.charCodeAt(0));
   if(k==='COVERART')t.pic=safeArt(raw);
   else {const d=dataAt4(raw);let z=8+d.getUint32(4);z+=4+d.getUint32(z)+16;const size=d.getUint32(z);t.pic=safeArt(raw.subarray(z+4,z+4+size))}
  }else assignTag(t,k,v)
 }
}

spokenExamples[0].chapters=[{time:0,title:'渡口'},{time:12.2,title:'信封里的地图'},{time:24.6,title:'修理钟表的小店'},{time:35.2,title:'山后的日光'}];
spokenExamples[1].chapters=[{time:0,title:'开场'},{time:13,title:'城市声响'},{time:30,title:'安静的十秒钟'}];

