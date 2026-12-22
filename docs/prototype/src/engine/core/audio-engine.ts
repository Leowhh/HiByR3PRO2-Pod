/**
 * core/audio-engine.ts
 * 由 legacy/index.html 拆分：原行 2876-3039
 */
import { endTransportFade, ensureEQMode, setEnvelope, startFade } from '@/engine/core/audio-mix';
import { deviceTick } from '@/engine/core/device-tick';
import { constrain, fire } from '@/engine/core/dom';
import { down } from '@/engine/core/gestures';
import { cancelBlend, clockListening, makeMediaGain, mediaEnded, mediaGain, mixTail, setMediaGain } from '@/engine/core/media-deck';
import { resume } from '@/engine/core/persistence';
import { countListen, elapsed, finished, sleepNow, speedRate } from '@/engine/core/playback';
import { canShape } from '@/engine/core/pro-settings';
import { skipFailed4, validMediaPath4 } from '@/engine/core/queue-model';
import { activeTone, makeStereoChain, mixStudio, preTrim } from '@/engine/core/tone';
import { pauseForUsb } from '@/engine/core/usb';
import { makeColourChain, mixColour } from '@/engine/core/voicing';
import { bands } from '@/engine/data/tone-presets';
import { rewindSegment } from '@/engine/overlays/quick-actions';
import { resyncLyric } from '@/engine/screens/lyrics';
import { cfg, current, state, view, whenever } from '@/engine/state/store';
import { computePreamp, seeded, toast, volume } from '@/engine/ui/kit';
import { lastSaveTick, progress, syncPlay } from '@/engine/ui/render';
import { savePoint } from '@/engine/core/save';

// Web audio is deliberately initialized from a user gesture. No autoplay and no network.
export let player=new Audio();

export let ac=null,bus=null,eqInput=null,preGain=null,filters=[],master=null,noise=null;
export let nextStep=0,scheduled=null,demoStart=0;
// 跨模块写入通过 setter 完成：ESM 的 import 绑定只读。
export const setPlayer=(v)=>{player=v};
export const setBus=(v)=>{bus=v};
export const setScheduled=(v)=>{scheduled=v};
export function initAudio(){
  if(ac){if(ac.state==='suspended')ac.resume().catch(()=>{});return true}
  const WebAudio=window.AudioContext||window.webkitAudioContext;
  if(!WebAudio)return false;
  try{
    ac=new WebAudio({latencyHint:'interactive'});
    preGain=ac.createGain();eqInput=preGain;
    let prev=preGain;
    filters=bands.map((f,i)=>{
      const node=ac.createBiquadFilter();
      node.type=i===0?'lowshelf':i===4?'highshelf':'peaking';node.frequency.value=f;node.Q.value=1;
      prev.connect(node);prev=node;return node;
    });
    master=ac.createGain();makeStereoChain(makeColourChain(prev),master);
    const env=ac.createGain();setEnvelope(env);master.connect(env).connect(ac.destination);
    setMediaGain(makeMediaGain(player));
    noise=ac.createBuffer(1,ac.sampleRate*.34,ac.sampleRate);
    const buffer=noise.getChannelData(0),r=seeded(9876);
    for(let i=0;i<buffer.length;i++)buffer[i]=(r()-.5)*2;
    updateSound(true);
    if(ac.state==='suspended')ac.resume().catch(()=>{});
    return true;
  }catch(err){console.warn('Web Audio',err.message);return false}
}
export function updateSound(instant=false){
  ensureEQMode();
  if(!ac||!master){player.volume=cfg.vol/100;return}
  const set=(prop,v)=>{if(instant)prop.value=v;else prop.setTargetAtTime(v,ac.currentTime,.014)};
  const profile=activeTone(),t=current(),rg=cfg.rg===1?t.rgTrack:cfg.rg===2?t.rgAlbum:0;
  const five=cfg.eqOn&&!profile&&canShape(t,48000);
  const db=(profile?preTrim(profile):five?computePreamp():0)+(rg||0)-mixColour(set,t);
  set(preGain.gain,10**(constrain(db,-60,9)/20));
  filters.forEach((b,i)=>set(b.gain,five?cfg.gains[i]:0));
  mixStudio(profile,set);
  set(master.gain,(cfg.vol/100)**1.18*.78);
}
export function newBus(){
  const gain=ac.createGain(),echo=ac.createDelay(),returnGain=ac.createGain(),low=ac.createBiquadFilter();
  echo.delayTime.value=.387;low.type='lowpass';low.frequency.value=2600;returnGain.gain.value=.225;
  gain.gain.value=.78;
  echo.connect(low);low.connect(returnGain);returnGain.connect(echo);returnGain.connect(gain);
  gain.connect(eqInput);return {gain,echo,returnGain};
}
export function stopSource(keepSilent=false){
  cancelBlend();player.pause();endTransportFade(keepSilent?0:1);
  if(scheduled)clearInterval(scheduled);setScheduled(null);
  if(bus&&ac){
    const old=bus;setBus(null);old.gain.gain.setTargetAtTime(0,ac.currentTime,.012);
    setTimeout(()=>{old.gain.disconnect();old.returnGain.disconnect();old.echo.disconnect()},120);
  }
}
export function note(midi,at,dur,amp,shape='sine',attack=.012,pan=0,send=.21,down=0){
  const node=ac.createOscillator(),env=ac.createGain(),st=ac.createStereoPanner();
  st.pan.value=pan;node.type=shape;
  const hz=440*2**((midi-69)/12);
  node.frequency.setValueAtTime(hz,at);
  if(down)node.frequency.exponentialRampToValueAtTime(hz*down,at+dur*.55);
  env.gain.setValueAtTime(.00001,at);
  env.gain.linearRampToValueAtTime(amp,at+attack);
  env.gain.exponentialRampToValueAtTime(.00004,at+dur);
  node.connect(env).connect(st);st.connect(bus.gain);
  if(send){const s=ac.createGain();s.gain.value=send;st.connect(s).connect(bus.echo)}
  node.start(at);node.stop(at+dur+.01)
}
export function beatNoise(at,freq,dur,amp){
  const s=ac.createBufferSource(),hp=ac.createBiquadFilter(),g=ac.createGain();
  hp.type='highpass';hp.frequency.value=freq;s.buffer=noise;
  g.gain.setValueAtTime(amp,at);g.gain.exponentialRampToValueAtTime(.0001,at+dur);
  s.connect(hp).connect(g).connect(bus.gain);s.start(at);s.stop(at+dur);
}
export function musicStep(t,i,at,sp){
  const bar=Math.floor(i/16),j=i%16,shift=[0,-2,3,-5,2,-1,5,4,-3][((t.art??2)+t.number-1)%9];
  const changes=[
    [[53,57,60,64,67],[52,55,59,62,67],[50,53,57,60,64],[48,52,55,59,62]],
    [[45,52,55,60,64],[48,55,59,62,64],[50,57,60,64,65],[53,57,60,64,67]],
    [[50,57,60,65,69],[55,59,62,65,69],[48,55,59,62,64],[45,52,55,59,64]]
  ];
  const chord=changes[t.seed%3][(bar+(t.seed%4))%4].map(n=>n+shift);
  const swing=j%2?.014:0,phrase=bar%8;
  if(j===0||j===10&&phrase%2===0){
    chord.forEach((n,k)=>{
      const a=at+k*.022;
      note(n+(k===0?12:0),a,sp*(j?9:20),.098-k*.006,'sine',.04,(k-2)*.2,.55);
      note(n+12.035,a,sp*7,.016,'sine',.004,(2-k)*.19,.35)
    })
  }
  if([0,6,11].includes(j)){
    note(chord[0]-12+(j===11&&bar%2?7:0),at,sp*7.5,j===0?.22:.152,'sine',.021,0,0);
  }
  const pattern=[[0,7,12,15],[2,6,11],[0,3,8,14],[1,7,10]][(bar+t.seed)%4];
  const h=pattern.indexOf(j);
  if(h>=0){
    const idx=(t.seed+2*h+Math.floor(bar/2)+bar)%4+1;
    const n=chord[idx]+12+(phrase===7&&h===0?12:0);
    note(n,at+swing,sp*12,.125,'sine',.007,(h-1)*.18,.79);
    note(n+12.018,at+swing,sp*5,.018,'triangle',.009,.1,.65);
  }
  if(phrase!==7||j<9){
    if(j===0||j===9||j===14&&bar%2)note(46,at,.34,.29,'sine',.003,0,0,.36);
    if(j===4||j===12){beatNoise(at+.006,1600,.15,.064);note(52,at,.12,.046,'triangle',.002,0,0,.7)}
    if(j%2===0||j===15&&phrase%2===1)beatNoise(at+swing,6500,j%4===2?.112:.062,j%4===2?.039:.019)
  }
}
export function restartDemo(){
  if(!ac)return;
  stopSource();setBus(newBus());const track=current();
  const sp=60/speedRate()/[84,74,91,72,105,82,88,78,109][track.art??2]/4;
  nextStep=Math.floor(state.pos/sp);
  demoStart=ac.currentTime+.03-nextStep*sp;
  function schedule(){
    if(!bus||!state.playing||track!==current())return;
    const now=ac.currentTime;
    if(demoStart+sp*nextStep<now-.15)nextStep=Math.floor((now-demoStart)/sp);
    while(demoStart+sp*nextStep<now+.5){
      musicStep(track,nextStep,Math.max(now+.002,demoStart+nextStep*sp),sp);nextStep++;
    }
  }
  schedule();setScheduled(setInterval(schedule,100))
}
export function onAudioError(){
  state.playing=false;stopSource();syncPlay();skipFailed4()
}
export function startSource(fade=false){
  if(pauseForUsb()||fire('sourceUnavailable',current()))return;
  state.pausedTrack=null;
  endTransportFade();
  const t=current(),token=++state.token;if(!validMediaPath4(t.path||'')||(!t.demo&&!t.url)){skipFailed4();return}state.playing=true;
  if(state.countStart===undefined||state.countStart===null&&state.counted!==t.id){state.countStart=whenever();state.counted=t.id}state.clock=whenever();state.busy=false;
  const ready=initAudio();if(ready)updateSound();
  if(t.demo){
    if(!ready){state.playing=false;toast('此浏览器不支持试听');return}
    state.failed4=null;restartDemo()
  }else{
    if(mediaGain)mediaGain.gain.value=1;
    if(player.src!==t.url){player.src=t.url;player.load()}
    player.playbackRate=speedRate();
    const begin=()=>{
      if(token!==state.token||!state.playing)return;
      try{player.currentTime=(t.starts||0)+state.pos}catch{}
    };
    if(player.readyState>=1)begin();else player.addEventListener('loadedmetadata',begin,{once:true});
    player.play().then(()=>{if(token===state.token)state.failed4=null}).catch(e=>{if(token===state.token&&e.name!=='AbortError')onAudioError()})
  }
  if(fade&&ready)startFade()
}

export function heartbeat(){
  fire('tick');clockListening();if(typeof deviceTick==='function')deviceTick();
  if(state.playing){
    if(rewindSegment())return;
    mixTail();
    countListen();
    if(elapsed()>=current().len-.009&&state.scrub==null)finished();
    if(!state.off&&state.scrub==null)progress();
    if(whenever()-lastSaveTick>5){savePoint();lastSaveTick=whenever()}
  }
  if(state.lyricUntil&&whenever()>=state.lyricUntil&&view()==='lyrics'&&!state.locked)resyncLyric();
  if(state.sleepAt&&Date.now()>=state.sleepAt)sleepNow()
}

player.preload='metadata';
player.addEventListener('ended',mediaEnded);

