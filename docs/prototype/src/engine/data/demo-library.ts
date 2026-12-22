/**
 * data/demo-library.ts
 * 由 legacy/index.html 拆分：原行 2796-2843
 */
import { indexSpelling } from '@/engine/data/syllables';

// The record titles are example metadata. All demo sound and timed text are original sketches.
export const demoAlbums = [
  // name, artist, art, artist spelling, album spelling, sample track list
  ['Lost with You','Far Out, Ruby Chase',0,'far out ruby chase','lost with you',[
    ['Lost with You',247],['Northbound',198],['Nightfall',227]]],
  ['启示录','G.E.M. 邓紫棋',1,'deng zi qi','qi shi lu',[
    ['天空没有极限',234,'tian kong mei you ji xian'],['让世界暂停一分钟',268,'rang shi jie zan ting yi fen zhong'],['冰河时代',239,'bing he shi dai'],['唯一',253,'wei yi'],['离心力',237,'li xin li']]],
  ['Blue Hour','Kiyo Arai',2,'kiyo arai','blue hour',[
    ['Saltwater',225],['Cala Bianca',276],['Low Tide',193],['Unsent Letters',302]]],
  ['红蔷薇','陈绮贞',3,'chen qi zhen','hong qiang wei',[
    ['旅行的意义',243,'lv xing de yi yi'],['华丽的冒险',271,'hua li de mao xian'],['鱼',241,'yu'],['太聪明',264,'tai cong ming']]],
  ['Sunday Session','Jun Ito Trio',4,'jun ito trio','sunday session',[
    ['Windows Wide',242],['Night Train',405],['Autumn Again',316],['Five O’Clock',218],['Mellow Dance',267]]],
  ['末班电车','小林和也',5,'xiao lin he ye','mo ban dian che',[
    ['雨夜',180,'yu ye'],['绿灯',207,'lv deng'],['日暮里',223,'ri mu li'],['东京站',264,'dong jing zhan'],['返程',198,'fan cheng']]],
  ['风筝','孙燕姿',6,'sun yan zi','feng zheng',[
    ['风筝',276,'feng zheng'],['绿光',193,'lv guang'],['逃亡',283,'tao wang'],['任性',227,'ren xing']]],
  ['耳朵','李荣浩',7,'li rong hao','er duo',[
    ['年少有为',279,'nian shao you wei'],['耳朵',226,'er duo'],['王牌冤家',243,'wang pai yuan jia'],['贝贝',134,'bei bei']]],
  ['Redline','Vector Club',8,'vector club','redline',[
    ['Sprint',248],['Fast Lane',216],['Overdrive',314],['Tunnel Lights',209],['Midnight Racer',258]]]
];
export const library=[], byId=new Map();
export function addTrack(t){if(!t.demo)indexSpelling(t);t.ordinal=library.length;library.push(t);byId.set(t.id,t);return t}
export const initialOrder=[];
demoAlbums.forEach(([album,artist,art,py,ap,records],idx)=>{
  const flat=records.map(([title,len,tp],k)=>addTrack({
    id:'d'+idx+'t'+k,album,artist,art,title,len,py,ap,tp:tp||title.toLowerCase(),
    format:idx===5?'MP3':idx===4?'WAV':'FLAC',rate:[44100,48000,44100,44100,96000,44100,48000,44100,44100][idx],
    bits:[16,24,16,16,24,16,24,16,16][idx],folder:album,number:k+1,
    path:'Music/'+album+'/'+String(k+1).padStart(2,'0')+' '+title+'.'+(idx===5?'mp3':idx===4?'wav':'flac'),
    year:[2020,2022,2024,2006,1997,2016,2001,2018,2025][idx],artistIndex:idx,albumArtist:idx===0?'Far Out':artist,
    genre:['电子 / 流行','流行','氛围','民谣','爵士','器乐','流行','华语；流行','电子'][idx],
    composer:idx===0?'Far Out feat. Ruby Chase':artist,rgTrack:-2-k/2,rgAlbum:-3.5,
    demo:true,seed:(idx*11+k*7)%43,channels:2,starts:0
  }));
  initialOrder.push(flat.map(t=>t.id))
});
export const demoQueue=Array.from({length:5},(_,i)=>initialOrder.map(a=>a[i]).filter(Boolean)).flat();
// A coverless sketch makes the fallback visible without touching user metadata.
export const blankDemo=addTrack({
 id:'demo-sunset',album:'海上余晖',artist:'R3 Sessions',albumArtist:'R3 Sessions',
 title:'落日回声',py:'r3 sessions',ap:'hai shang yu hui',tp:'luo ri hui sheng',
 len:216,format:'FLAC',rate:44100,bits:16,number:1,folder:'海上余晖',
 path:'Music/海上余晖/01 落日回声.flac',year:2026,genre:'氛围',composer:'R3 Sessions',
 demo:true,seed:26,channels:2,starts:0
});
demoQueue.push(blankDemo.id);

