//! Native PCM playback with per-source sample width and a single ALSA writer.

pub mod wave;
mod ape;
pub(crate) mod wireless;
use crate::eq;
use crate::media::{ReadSeek, SeekRequest};
use std::ffi::{c_char, c_void, CString};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::raw::{c_int, c_long, c_uint, c_ulong};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_ACCESS_MMAP_INTERLEAVED: c_int = 0;

#[repr(C)]
struct ChannelArea {
    addr: *mut c_void,
    first: c_uint,
    step: c_uint,
}

const SND_PCM_FORMAT_S16_LE: c_int = 2;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

#[link(name = "asound")]
extern "C" {
    fn snd_pcm_open(
        pcm: *mut *mut c_void,
        name: *const c_char,
        stream: c_int,
        mode: c_int,
    ) -> c_int;
    fn snd_pcm_set_params(
        pcm: *mut c_void,
        format: c_int,
        access: c_int,
        channels: c_uint,
        rate: c_uint,
        soft_resample: c_int,
        latency: c_uint,
    ) -> c_int;
    fn snd_pcm_writei(pcm: *mut c_void, buf: *const c_void, frames: c_ulong) -> c_long;
    fn snd_pcm_recover(pcm: *mut c_void, err: c_int, silent: c_int) -> c_int;
    fn snd_pcm_drain(pcm: *mut c_void) -> c_int;
    fn snd_pcm_drop(pcm: *mut c_void) -> c_int;
    fn snd_pcm_start(pcm: *mut c_void) -> c_int;
    fn snd_pcm_prepare(pcm: *mut c_void) -> c_int;
    fn snd_pcm_delay(pcm: *mut c_void, delay: *mut c_long) -> c_int;
    fn snd_pcm_state(pcm: *mut c_void) -> c_int;
    fn snd_pcm_avail_update(pcm: *mut c_void) -> c_long;
    fn snd_pcm_wait(pcm: *mut c_void, timeout: c_int) -> c_int;
    fn snd_pcm_mmap_begin(
        pcm: *mut c_void,
        areas: *mut *const ChannelArea,
        offset: *mut c_ulong,
        frames: *mut c_ulong,
    ) -> c_int;
    fn snd_pcm_mmap_commit(pcm: *mut c_void, offset: c_ulong, frames: c_ulong) -> c_long;
    fn snd_pcm_close(pcm: *mut c_void) -> c_int;
    fn snd_pcm_hw_params_get_format(p: *const c_void, format: *mut c_int) -> c_int;
    fn snd_pcm_hw_params_malloc(p: *mut *mut c_void) -> c_int;
    fn snd_pcm_hw_params_free(p: *mut c_void);
    fn snd_pcm_hw_params_any(pcm: *mut c_void, p: *mut c_void) -> c_int;
    fn snd_pcm_hw_params_set_access(pcm: *mut c_void, p: *mut c_void, acc: c_int) -> c_int;
    fn snd_pcm_hw_params_set_format(pcm: *mut c_void, p: *mut c_void, fmt: c_int) -> c_int;
    fn snd_pcm_hw_params_set_channels(pcm: *mut c_void, p: *mut c_void, ch: c_uint) -> c_int;
    fn snd_pcm_hw_params_set_rate_near(
        pcm: *mut c_void,
        p: *mut c_void,
        rate: *mut c_uint,
        dir: *mut c_int,
    ) -> c_int;
    fn snd_pcm_hw_params_set_period_size_near(
        pcm: *mut c_void,
        p: *mut c_void,
        v: *mut c_ulong,
        dir: *mut c_int,
    ) -> c_int;
    fn snd_pcm_hw_params_set_buffer_size_near(
        pcm: *mut c_void,
        p: *mut c_void,
        v: *mut c_ulong,
    ) -> c_int;
    fn snd_pcm_hw_params(pcm: *mut c_void, p: *mut c_void) -> c_int;
    fn snd_pcm_hw_params_get_period_size(
        p: *const c_void,
        v: *mut c_ulong,
        dir: *mut c_int,
    ) -> c_int;
    fn snd_pcm_hw_params_get_buffer_size(p: *const c_void, v: *mut c_ulong) -> c_int;
    fn snd_pcm_sw_params_malloc(p: *mut *mut c_void) -> c_int;
    fn snd_pcm_sw_params_free(p: *mut c_void);
    fn snd_pcm_sw_params_current(pcm: *mut c_void, p: *mut c_void) -> c_int;
    fn snd_pcm_sw_params_set_start_threshold(
        pcm: *mut c_void,
        p: *mut c_void,
        v: c_ulong,
    ) -> c_int;
    fn snd_pcm_sw_params_set_stop_threshold(
        pcm: *mut c_void,
        p: *mut c_void,
        v: c_ulong,
    ) -> c_int;
    fn snd_pcm_sw_params_set_avail_min(pcm: *mut c_void, p: *mut c_void, v: c_ulong) -> c_int;
    fn snd_pcm_sw_params(pcm: *mut c_void, p: *mut c_void) -> c_int;
}

// minimp3（CC0）经 C 壳静态链入：解码器用 -mhard-float 编译走 FPU。
extern "C" {
    fn r3mp3_new() -> *mut c_void;
    fn r3mp3_reset(dec: *mut c_void);
    fn r3mp3_free(dec: *mut c_void);
    fn r3mp3_decode(
        dec: *mut c_void,
        buf: *const u8,
        len: c_int,
        pcm: *mut i16,
        used: *mut c_int,
        channels: *mut c_int,
        hz: *mut c_int,
    ) -> c_int;
}

// 均衡器同样是硬浮点 C（r3eq/r3_eq.c），接口只用指针与整数。
extern "C" {
    fn r3eq_new() -> *mut c_void;
    fn r3eq_output_gain(eq:*mut c_void, volume:c_int, replay_q15:c_int);
    fn r3eq_free(eq: *mut c_void);
    fn r3eq_reset(eq: *mut c_void);
    fn r3eq_attack(eq:*mut c_void, gain_mdb:c_int);
    fn r3eq_auto_preamp(n:c_int,hz:*const i32,g:*const i32,shape:*const i32,
                        rate:c_int,channels:c_int,attack:c_int)->c_int;
    fn r3eq_config(
        eq: *mut c_void,
        bands: c_int,
        hz: *const c_int,
        gain_mdb: *const c_int,
        pre_mdb: c_int,
        rate: c_int,
        channels: c_int,
        shape:*const c_int,
    ) -> c_int;
    fn r3eq_process24(eq: *mut c_void, pcm: *mut i32, frames: c_int, channels: c_int);
    fn r3eq_process(eq: *mut c_void, pcm: *mut i16, frames: c_int, channels: c_int);
}

// Offline measurement on the actual target executable, without opening ALSA.
#[cfg(target_arch="mips")]
pub(crate) fn check_tempo()->bool{
    let mut fx=rate::Rate::default();
    for (hz,size) in [(44100usize,2usize),(192000,4)]{
        let mut tone=Vec::with_capacity(hz*size*2);
        // Reuse a periodic block so the soft-float target computes very few sines.
        for i in 0..hz/20 {
            let x=((std::f64::consts::TAU*440.*i as f64/hz as f64).sin()*if size==4{7200001.}else{30000.})as i32;
            for v in [x,-x] {tone.extend_from_slice(&v.to_le_bytes()[..size]);}
        }
        for index in 0..8{
            let speed=eq::Profile::new(|k|if k=="rate"{index}else{0}).speed;
            let mut count=0usize;
            let mut last=0;
            let mut crossings=0;
            let mut start=0;
            let mut stop=0;
            let frames=(hz*100).div_ceil(speed);
            let mut inspect=|out:&[u8]|{
                for frame in out.chunks_exact(size*2){
                    let x=if size==2{i16::from_le_bytes([frame[0],frame[1]])as i32}
                        else{i32::from_le_bytes(frame[..4].try_into().unwrap())};
                    if count>=hz/20 && count<frames-hz/20 && last<=0 && x>0{
                        if crossings==0{start=count;}
                        stop=count;crossings+=1;
                    }
                    count+=1;last=x;
                }
            };
            for _ in 0..20 {
                for data in tone.chunks_mut(2*size*1024){
                    inspect(fx.process(data,2,size,hz as u32,speed,false));
                }
            }
            inspect(fx.finish().0);
            if stop<=start||frames!=count{return false;}
            let mhz=(crossings-1)as u64*hz as u64*1000/(stop-start)as u64;
            println!("tempo rate={hz} speed={speed}% frames={count} pitch={mhz}mHz");
            if !(438000..=442000).contains(&mhz){return false;}
        }
    }
    true
}

#[path="rate.rs"]
mod rate;
fn replay_gain(tag:Option<&str>)->i32{
    let db=tag.and_then(|s|s.split_whitespace().next()?.parse::<f32>().ok()).filter(|x|x.is_finite()).unwrap_or(0.).clamp(-36.,12.);
    (32768.*10f32.powf(db/20.)).round() as i32
}
// Q15 cap at unity output peak. With no trustworthy peak assume a full
// scale source. Account for listening volume before limiting ReplayGain.
fn peak_cap(tag: Option<&str>) -> i32 {
    let peak = tag.and_then(|s|s.trim().parse::<f64>().ok())
        .filter(|&v|v.is_finite() && v > 0.0).unwrap_or(1.0);
    (32768.0 / peak).min(131072.0) as i32
}

/// 一条输出流持有的滤波器实例。
///
/// 历史样本（biquad 状态）属于这条 PCM，不能跨流复用，所以每个解码线程
/// 各建一个。系数按**实际协商到的采样率**现算，96K/192K 的高采样率文件
/// 照样按自己的原生率处理，不需要重采样。
pub struct EqChain {
    lifted: Vec<i32>,
    pure: bool,
    envelope:rate::Envelope,
    feeding:bool,
    matrix:[i32;4],active:bool,rate_fx:rate::Rate,speed:usize,rg:[i32;3],gain:i32, caps:[i32;3], cap:i32,
    raw: *mut c_void,
    version: u32,
    rate: u32,
    channels: usize,
    /// 关掉或被 seek 打断后历史样本已失效，下次启用要重新配置并清状态。
    stale: bool,
}

fn mix_pair(m:[i32;4],l:i32,r:i32)->(i32,i32){
    let dot=|a:i32,b:i32|((a as i64*l as i64+b as i64*r as i64)/32768)as i32;
    (dot(m[0],m[1]),dot(m[2],m[3]))
}
impl EqChain {
    fn new(rate: u32, channels: usize) -> EqChain {
        let mut c = EqChain {
            lifted:Vec::new(), pure:false,
            envelope:Default::default(), feeding:false,
            matrix:[32768,0,0,32768],active:false,rate_fx:Default::default(),speed:100,rg:[32768;3],gain:32768,caps:[32768;3],cap:32768,
            raw: unsafe { r3eq_new() },
            version: 0,
            rate,
            channels,
            stale: true,
        };
        c.sync();
        c
    }

    fn flush_rate(&mut self,pcm:&mut Output,st:&Shared)->bool {
        let (output,size)=self.rate_fx.finish();
        if output.is_empty(){return true;}
        self.envelope.apply(output,size,self.channels,self.rate,st.playing.load(Ordering::Acquire)==PAUSED);
        write_frames(pcm,output,size*self.channels,st,0)
    }
    fn tempo_write(&mut self,pcm:&mut Output,data:&mut [u8],size:usize,st:&Shared,volume:i32)->bool {
        let bpf=self.channels*size;
        if bpf==0{return false;}
        let frames=data.len()/bpf;
        let paused=st.playing.load(Ordering::Acquire)==PAUSED;
        let output=self.rate_fx.process(data,self.channels,size,self.rate,self.speed,paused);
        self.envelope.apply(output,size,self.channels,self.rate,paused);
        let ok=write_frames(pcm,output,bpf,st,frames);
        let mut flags=0;
        if ok && !paused && !output.is_empty() {
            if self.pure {flags|=crate::media::PURE_ACTIVE;}
            if let Output::Local(p)=pcm {
                if !p.mute && p.hardware.is_some() {flags|=crate::media::DAC_VOLUME;}
                if self.pure && !p.mute && volume==100 && p.rate==st.rate.load(Ordering::Relaxed)
                    && self.channels as u32==st.channels.load(Ordering::Relaxed)
                    && st.bits.load(Ordering::Relaxed)==(size*8) as u32 {
                    flags|=crate::media::PCM_EXACT;
                }
            }
        }
        st.path_flags.store(flags,Ordering::Release);
        ok
    }

    // Called between complete writes on the decoder thread only. Let the
    // optional fade finish, then drain exactly once. A long pause must not
    // leave a RUNNING DMA ring starving, nor skip frames already accounted for.
    fn waiting(&mut self,pcm:&mut Output,st:&Shared)->bool {
        let wait=self.envelope.waiting(st.playing.load(Ordering::Acquire)==PAUSED);
        let mut fault=None;
        if wait && self.feeding {
            if !self.flush_rate(pcm,st){st.finished.store(1,Ordering::Release);return true;}
            self.feeding=false;
            st.path_flags.store(0,Ordering::Release);
            let d=unsafe{pcm.finish(true)};
            let p=match pcm{
                Output::Local(p)=>{
                    p.priority(0);
                    p.last_write_us = 0;
                    if d<0 {unsafe{snd_pcm_drop(p.handle);}}
                    p.hardware = None; // retire the old ramp before releasing the DAC
                    crate::dac::parked();
                    unsafe{snd_pcm_prepare(p.handle)}
                }
                Output::Bt(_) | Output::Sleeping(_)=>0
            };
            eprintln!("audio: parked drain={d} prepare={p} at={}",st.pos_frames.load(Ordering::Relaxed));
            if d<0 || p<0 {fault=Some(format!("pause failed drain={d} prepare={p}"));}
        } else if !wait && !self.feeding {
            // Rebuild only the output. The decoder, exact frame position, CUE
            // range and EQ history are still owned by this thread.
            if !pcm.restore_output(SleepingPcm::open) {
                fault=Some("唤醒后无法重新打开音频输出".into());
            } else if st.finished.load(Ordering::Acquire) != 0 ||
                      st.playing.load(Ordering::Acquire) == PAUSED {
                // Stop, pause or unplug may have arrived during ALSA setup.
                return true;
            } else if matches!(pcm,Output::Bt(_)) || crate::dac::begin_audio() {
                if let Output::Local(p)=pcm {
                    p.hardware=if p.check_volume || (!p.mute && eq::profile().dac_volume) {
                        crate::dac::HeadphoneVolume::start()
                    } else {None};
                }
                self.feeding=true;
            }
            else { fault=Some(if crate::dac::socket().0 == crate::shell::Jacks::Empty {
                "请先连接耳机".into()
            } else {"输出校验失败，请检查接口".into()}); }
        }
        if wait && !self.feeding && fault.is_none() {
            if let Err(rc) = pcm.release_for_sleep(self.channels as u32, |out| unsafe { close_output(out) }) {
                fault=Some(format!("休眠前无法关闭音频输出 ({rc})"));
            }
        }
        if let Some(msg)=fault {
            st.output_error(msg);
            st.finished.store(1,Ordering::Release);
            return true;
        }
        wait
    }

    /// seek/换源后清掉滤波器历史，避免旧样本拖出爆音。
    fn reset(&mut self) {
        self.rate_fx.reset();
        if !self.raw.is_null() {
            unsafe { r3eq_reset(self.raw) };
        }
        self.stale = false;
    }

    fn sync(&mut self) {
        if self.raw.is_null() || self.channels == 0 || self.channels > 2 {
            return;
        }
        let v = eq::version();
        if v == self.version && !self.stale {
            return;
        }
        let first_config=self.version==0;
        self.version = v;
        self.stale = false;
        let eq::Monitor(p,on,g,pre)=eq::active();
        if p.pure!=self.pure {
            self.pure=p.pure;
            self.rate_fx.reset();
            self.envelope=Default::default();
        }
        self.envelope.enabled=p.fade;self.matrix=p.matrix;self.speed=p.speed;self.gain=self.rg[p.rg];self.cap=self.caps[p.rg];
        let (a,n,cut)=p.bands(self.rate,on,g,pre);
        let hz=a.map(|v|v.0);let mdb=a.map(|v|v.1);let shape=a.map(|v|v.2);
        let manual=on && ((p.kind==0 && p.manual) ||
            (p.kind==2 && p.studio.is_some_and(|s|s.trim.is_some())));
        let attack=p.voice.map_or(0,|v|v.attack());
        let cut=if manual || n==0 {cut} else {
            // All arrays contain the same n valid bands, including the voice filters.
            unsafe {r3eq_auto_preamp(n as i32,hz.as_ptr(),mdb.as_ptr(),shape.as_ptr(),
                                      self.rate as i32,self.channels as i32,attack)}
        };
        self.active=n>0;
        if self.rate>=176_400 && first_config {
            eprintln!("audio: DSP rate={} type={} active_bands={n} preamp_mdb={cut}",self.rate,p.kind);
        }
        unsafe {
            r3eq_config(
                self.raw,
                n as c_int,
                hz.as_ptr(),
                mdb.as_ptr(),
                cut,
                self.rate as c_int,
                self.channels as c_int,shape.as_ptr(),
            );
            r3eq_attack(self.raw,p.voice.map_or(0,|v|v.attack()));
        }
    }

    // Returns the gain still to apply outside the filter. DSP uses the
    // hardware FPU before quantization, bypass uses integer arithmetic.
    fn output_gain(&mut self, volume: i32) -> (i32,i32) {
        self.sync();
        let rg = if volume > 0 { self.gain.min(self.cap*100/volume) } else { 32768 };
        if self.active && !self.raw.is_null() {
            unsafe { r3eq_output_gain(self.raw,volume,rg) };
            (100,32768)
        } else { (volume,rg) }
    }

    fn process24(&mut self, data: &mut [i32]) {
        self.sync();
        self.filtered24(data);
    }
    fn filtered24(&mut self, data: &mut [i32]) {
        if self.channels==2&&self.matrix!=[32768,0,0,32768]{
            for frame in data.chunks_exact_mut(2){let (l,r)=mix_pair(self.matrix,frame[0],frame[1]);frame[0]=l;frame[1]=r}
        }
        if self.active && !self.raw.is_null() && self.channels != 0 {
            unsafe {
                r3eq_process24(self.raw, data.as_mut_ptr(), (data.len()/self.channels) as c_int,
                               self.channels as c_int);
            }
        }
    }

    /// 原地处理一段交织 16 位 PCM。
    fn process(&mut self, data: &mut [u8], channels: usize) {
        if self.channels != channels {
            self.channels = channels;
            self.stale = true;
        }
        self.sync();
        self.filtered16(data);
    }
    fn filtered16(&mut self, data: &mut [u8]) {
        if self.channels==2&&self.matrix!=[32768,0,0,32768]{
            for frame in data.chunks_exact_mut(4){
              let (l,r)=mix_pair(self.matrix,i16::from_le_bytes([frame[0],frame[1]])as i32,i16::from_le_bytes([frame[2],frame[3]])as i32);
              frame[..2].copy_from_slice(&(l as i16).to_le_bytes());frame[2..].copy_from_slice(&(r as i16).to_le_bytes());
            }
        }
        if !self.active{return}
        let bpf = self.channels * 2;
        if self.raw.is_null() || bpf == 0 || data.len() < bpf {
            return;
        }
        let frames = data.len() / bpf;
        unsafe {
            r3eq_process(
                self.raw,
                data.as_mut_ptr() as *mut i16,
                frames as c_int,
                self.channels as c_int,
            );
        }
    }
}

// Separate, non-audible device check. Enter before ALSA, state and UI
// initialization. Exercise the same Profile -> EqChain -> native kernel
// as playback, including switching on and off in an existing stream.
#[cfg(target_arch="mips")]
pub(crate) fn check_graphic_eq() -> bool {
    let mut pass=true;
    for rate in [88_200,96_000,176_400,192_000] {
        for kind in [0,1] {
            let mut p=crate::shell::preferences::Preferences::default();
            p.set("eqType",kind);
            p.set("g5",-6);
            eq::publish(eq::Profile::new(|k|p.get(k)));
            eq::set_enabled(false);
            eq::set_gains([0,0,-6,0,0]);
            eq::set_preamp(0);
            let hz=if kind==0 {910} else {1000};
            let mut chain=EqChain::new(rate,2);
            let src:Vec<i16>=(0..4096).flat_map(|i| {
                let phase=std::f64::consts::TAU*(i*hz) as f64/rate as f64;
                [(phase.sin()*3000.) as i16,0]
            }).collect();
            for enabled in [false,true,false] {
                eq::set_enabled(enabled);
                let mut small:Vec<u8>=src.iter().flat_map(|s|s.to_le_bytes()).collect();
                let mut wide:Vec<i32>=src.iter().map(|s|i32::from(*s)*256).collect();
                chain.process(&mut small,2);
                chain.reset();
                chain.process24(&mut wide);
                let (mut input,mut a,mut b)=(0i64,0i64,0i64);
                for i in (4096..8192).step_by(2) {
                    input+=i64::from(src[i]).pow(2);
                    a+=i64::from(i16::from_le_bytes([small[i*2],small[i*2+1]])).pow(2);
                    b+=i64::from(wide[i]).pow(2);
                    pass &= wide[i+1]==0 && small[2*i+2..2*i+4]==[0,0];
                }
                let ratios=[(a as f64/input as f64).sqrt(),(b as f64/input as f64).sqrt()/256.];
                let expected=if enabled {0.501187} else {1.0};
                pass &= chain.active==enabled && ratios.iter().all(|r| (r-expected).abs()<0.01);
                println!("rate={rate} bands={} enabled={enabled} ratio16={:.5} ratio24={:.5}",if kind==0 {5}else{10},ratios[0],ratios[1]);
            }
        }
    }
    // Verify the last native PEQ slot on one channel, keeping the other
    // channel as a unity reference. No PCM device is opened by this path.
    for rate in [44_100,192_000] {
        use eq::studio::{Band,Param,MAX};
        let mut p=eq::Profile::new(|key|match key{"eqType"=>2,"rate"=>3,_=>0});
        let mut studio=Param{count:MAX,..Param::default()};
        studio.bands[MAX-1]=Band{gain:-60,side:1,..Band::flat(1000)};
        p.studio=Some(studio);
        eq::monitor(Some(eq::Monitor(p,true,[0;5],0)));
        let mut chain=EqChain::new(rate,2);
        let src:Vec<i16>=(0..4096).flat_map(|i| {
            let phase=std::f64::consts::TAU*(i*1000) as f64/rate as f64;
            [(phase.sin()*3000.) as i16;2]
        }).collect();
        let mut small:Vec<u8>=src.iter().flat_map(|s|s.to_le_bytes()).collect();
        let mut wide:Vec<i32>=src.iter().map(|s|i32::from(*s)*256).collect();
        chain.process(&mut small,2);
        chain.reset();chain.process24(&mut wide);
        for side in 0..2{
            let (mut input,mut a,mut b)=(0i64,0i64,0i64);
            for i in (4096+side..8192).step_by(2){
                input+=i64::from(src[i]).pow(2);
                a+=i64::from(i16::from_le_bytes([small[i*2],small[i*2+1]])).pow(2);
                b+=i64::from(wide[i]).pow(2);
            }
            let ratios=[(a as f64/input as f64).sqrt(),(b as f64/input as f64).sqrt()/256.];
            let expected=if side==0 {0.501187} else {1.0};
            pass &= chain.active && ratios.iter().all(|r| (r-expected).abs()<0.01);
            println!("studio rate={rate} slot={MAX} side={side} ratio16={:.5} ratio24={:.5}",ratios[0],ratios[1]);
        }
        eq::monitor(None);
    }
    // Measure thread time separately from preemption. Use all bands,
    // not the single active band in the amplitude test above.
    for bands in [5,10,20,30,46] {
        configure_eq_check(bands);
        let mut chain=EqChain::new(192_000,2);
        let mut pcm=[0i32;2048];
        let src=std::array::from_fn::<_,2048,_>(|i| (i as i32*7919)%1_000_000-500_000);
        let mut elapsed=[0u64;512];
        let start=crate::thread_cpu_us();
        for dt in &mut elapsed {
            pcm.copy_from_slice(&src);
            let t=crate::monotonic_us();
            chain.process24(&mut pcm);
            *dt=crate::monotonic_us().saturating_sub(t);
            pass &= chain.active && pcm.iter().all(|x| x.abs()<8_388_607);
        }
        let cpu=crate::thread_cpu_us().saturating_sub(start);
        elapsed.sort_unstable();
        println!("rate=192000 bits=24 bands={bands} blocks=512 frames=1024 budget_us=5333 cpu_total_us={cpu} wall_median_us={} wall_p99_us={} wall_max_us={} over_budget={}",
            elapsed[256],elapsed[506],elapsed[511],elapsed.iter().filter(|&&t|t>5333).count());
    }
    pass
}

// Isolated diagnostic process only. The app's EQ and volume files are untouched.
pub(crate) fn configure_eq_check(bands: usize) {
    let mut p=crate::shell::preferences::Preferences::default();
    p.set("eqType",i32::from(bands!=5));
    p.set("tone",i32::from(bands==20));
    for i in 0..10 {
        p.set(&format!("g{i}"),if i%2==0 {3} else {-4});
        p.set(&format!("tone{i}"),if i%2==0 {-3} else {4});
    }
    if bands>=30{
        use eq::studio::{Param,Voice,MAX,hz_at};
        let mut studio=Param{count:MAX,trim:Some(-60),..Param::default()};
        for (i,b) in studio.bands.iter_mut().enumerate(){
            b.hz=hz_at(i as i32,(MAX-1) as i32);
            b.gain=if i%2==0{20}else{-30};
        }
        p.set("eqType",2);studio.save(|k,x|p.set(k,x));
        if bands==46{
            let v=Voice{axes:[12,-14,10,18,-13,12,-10,10,13,8],depth:1};
            p.set("tone",1);v.save(|k,x|p.set(k,x));p.set("labCut",-80);
        }
    }
    let profile=eq::Profile::new(|k|p.get(k));
    let gains=[6,-3,2,-4,3];
    let pre=eq::auto_preamp(gains);
    assert_eq!(profile.bands(192_000,true,gains,pre).1,bands);
    eq::publish(profile);
    eq::set_gains(gains);
    eq::set_preamp(pre);
    eq::set_enabled(true);
}

impl Drop for EqChain {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { r3eq_free(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

pub const PLAYING: u8 = 1;
pub const PAUSED: u8 = 0;

pub enum AudioError {
    Source(String),
    Output(String),
}
pub struct Shared {
    pub path_flags:AtomicU8,
    pub peaks: crate::media::Peaks,
    pub pos_frames: AtomicU32,
    pub total_frames: AtomicU32,
    pub playing: AtomicU8,
    pub finished: AtomicU8,
    pub closed: AtomicU8,
    pub rate: AtomicU32,
    /// 声道数与位深（歌曲信息面板用；MP3 没有位深，记 0）。
    pub channels: AtomicU32,
    pub bits: AtomicU32,
    seeks: SeekSlot,
    pub error: Mutex<Option<AudioError>>,
}

/// 单槽只保留最近一次请求。不拖动时，音频线程只需一次原子读取。
#[derive(Default)]
struct SeekSlot {
    pending: AtomicBool,
    next: Mutex<Option<Arc<SeekRequest>>>,
}

impl SeekSlot {
    fn replace(&self, request: Arc<SeekRequest>) {
        let mut slot = self.next.lock().unwrap();
        *slot = Some(request);
        self.pending.store(true, Ordering::Release);
    }

    fn take(&self) -> Option<Arc<SeekRequest>> {
        if !self.pending.load(Ordering::Acquire) { return None; }
        let mut slot = self.next.lock().unwrap();
        self.pending.store(false, Ordering::Relaxed);
        slot.take()
    }
}

impl Shared {
    fn set_error(&self, msg: String) {
        eprintln!("audio: {}", msg);
        let mut err = self.error.lock().unwrap();
        // A codec unwinding after a PCM write fault must not turn it into EOF.
        if !matches!(*err, Some(AudioError::Output(_))) {
            *err = Some(AudioError::Source(msg));
        }
    }

    fn output_error(&self, msg: String) {
        eprintln!("audio: {msg}");
        *self.error.lock().unwrap() = Some(AudioError::Output(msg));
    }

    /// Ask the decoder to jump to `sec` (applied on the next chunk).
    pub fn seek_sec(&self, sec: u32) {
        self.request_seek(SeekRequest::new(sec));
    }

    pub fn request_seek(&self, request: Arc<SeekRequest>) {
        self.seeks.replace(request);
    }
}

/// 解码器已成功定位。失败时只回报原位置，不能将其误记为成功。
fn ack_seek(st: &Shared, request: &SeekRequest, pos: u64) {
    let p = pos.min(u32::MAX as u64) as u32;
    st.pos_frames.store(p, Ordering::Relaxed);
    request.acknowledge(p, true);
}

fn reject_seek(st: &Shared, request: &SeekRequest) {
    request.acknowledge(st.pos_frames.load(Ordering::Relaxed), false);
}

/// The decoder starts at normal priority. Only a depleted local high-rate
/// stream can request a temporary boost, never a real-time scheduling class.
fn audio_priority() {
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 0);
    }
}

/// Drop queued audio and reset the stream (used for seeks).
fn pcm_flush(pcm: &mut Output) {
    let pcm=match pcm {Output::Local(p)=>p.handle, Output::Bt(b)=>{b.seek();return}, Output::Sleeping(_)=>return};
    unsafe {
        snd_pcm_drop(pcm);
        snd_pcm_prepare(pcm);
    }
}

#[derive(Clone, Copy)]
struct WavInfo {
    channels: u16,
    rate: u32,
    bits: u16,
    data_off: u64,
    data_len: u64,
}

fn u16le(b: &[u8], o: usize) -> u16 {
    b[o] as u16 | ((b[o + 1] as u16) << 8)
}

fn u32le(b: &[u8], o: usize) -> u32 {
    b[o] as u32 | ((b[o + 1] as u32) << 8) | ((b[o + 2] as u32) << 16) | ((b[o + 3] as u32) << 24)
}

fn parse_wav(f: &mut dyn ReadSeek) -> Result<WavInfo, String> {
    let mut hdr = [0u8; 12];
    f.read_exact(&mut hdr).map_err(|e| e.to_string())?;
    if &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut info = WavInfo {
        channels: 0,
        rate: 0,
        bits: 0,
        data_off: 0,
        data_len: 0,
    };
    let mut fmt_ok = false;
    loop {
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let size = u32le(&ch, 4) as u64;
        let id = &ch[0..4];
        if id == b"fmt " {
            let mut b = vec![0u8; size.min(64) as usize];
            f.read_exact(&mut b).map_err(|e| e.to_string())?;
            if size > b.len() as u64 {
                f.seek(SeekFrom::Current((size - b.len() as u64) as i64))
                    .map_err(|e| e.to_string())?;
            }
            if b.len() < 16 { return Err("short WAV fmt".into()); }
            let format = u16le(&b, 0);
            info.channels = u16le(&b, 2);
            info.rate = u32le(&b, 4);
            info.bits = u16le(&b, 14);
            let pcm_ext = format == 0xfffe && b.len() >= 40 && u16le(&b,16) >= 22
                && u16le(&b,18) == info.bits
                && b[24..40] == [1,0,0,0,0,0,16,0,128,0,0,170,0,56,155,113];
            if (format != 1 && !pcm_ext) || !matches!(info.bits,16|24)
                || !(1..=2).contains(&info.channels)
                || u16le(&b,12) != info.channels * (info.bits/8) {
                return Err("expected mono/stereo 16 or packed 24-bit PCM".into());
            }
            fmt_ok = true;
        } else if id == b"data" {
            let pos = f.stream_position().map_err(|e| e.to_string())?;
            info.data_off = pos;
            let mut len = size;
            // 流式/RF64 WAV 常把 data 长度写成 0 或 0xFFFFFFFF；对可定位
            // 文件按真实剩余字节数裁剪，避免瞬间“播完”或播到 EOF 报读错。
            if let Ok(end) = f.seek(SeekFrom::End(0)) {
                let avail = end.saturating_sub(pos);
                if size == 0 || size == 0xffff_ffff || size > avail {
                    len = avail;
                }
                let _ = f.seek(SeekFrom::Start(pos));
            }
            info.data_len = len;
            break;
        } else {
            f.seek(SeekFrom::Current(size as i64 + (size & 1) as i64))
                .map_err(|e| e.to_string())?;
        }
    }
    if !fmt_ok || info.data_off == 0 || info.channels == 0 || info.rate == 0 {
        return Err("missing fmt/data chunk".into());
    }
    Ok(info)
}

pub fn start_playback(path: &str) -> Option<Arc<Shared>> {
    // The static alsa-lib was built with prefix /opt/alsa, but the device keeps
    // its ALSA config in /usr/share/alsa.
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".ape") {return ape::start(path)}
    if lower.ends_with(".flac") {
        return start_flac(path);
    }
    if lower.ends_with(".mp3") {
        return start_mp3(path);
    }
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("audio: cannot open {}: {}", path, e);
            return None;
        }
    };
    let info = match parse_wav(&mut f) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("audio: {}: {}", path, e);
            return None;
        }
    };
    let reader: Box<dyn ReadSeek + Send> = Box::new(f);
    Some(start_wav(reader, info, path))
}

/// 给已解析出格式的 WAV 源起一个解码线程。
fn start_wav(reader: Box<dyn ReadSeek + Send>, info: WavInfo, label: &str) -> Arc<Shared> {
    let block = info.channels as u64 * (info.bits / 8) as u64;
    let shared = Arc::new(Shared {
        path_flags:AtomicU8::new(0),
        peaks:crate::media::Peaks::new(),
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new((info.data_len / block) as u32),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(info.rate),
        channels: AtomicU32::new(info.channels as u32),
        bits: AtomicU32::new(info.bits as u32),
        seeks: SeekSlot::default(),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} ch={} rate={} bits={} frames={}",
        label,
        info.channels,
        info.rate,
        info.bits,
        info.data_len / block
    );
    let st = shared.clone();
    std::thread::spawn(move || run(reader, info, st));
    shared
}

/// 从任意可定位字节流播放（网络电台/外部管道的流式入口）。
/// 目前实现 WAV 容器；MP3/FLAC 流需要各自的流式索引，等对应 APP 接入时
/// 再在这个入口后面补，APP 侧不需要改。
pub fn start_stream(mut reader: Box<dyn ReadSeek + Send>, ext: &str) -> Option<Arc<Shared>> {
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    if !ext.is_empty() && ext != "wav" {
        eprintln!("audio: stream format not supported yet: {}", ext);
        return None;
    }
    let info = match parse_wav(&mut reader) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("audio: stream: {}", e);
            return None;
        }
    };
    Some(start_wav(reader, info, "stream"))
}

fn env_u64(name: &str, dflt: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(dflt)
}

/// 当前有线目标音量。仅已验证的 DAC 会话接管，其余使用软件增益。
static VOLUME: AtomicI32 = AtomicI32::new(45);
pub fn set_volume(v: i32) {
    VOLUME.store(v.clamp(0, 100), Ordering::Relaxed);
}

/// 写出前乘增益：左右同步、0 即静音。
/// 百分比直接映射到幅度（v/100），低音量段每一档都能听出变化。
fn apply_gain(data: &mut [u8], volume: i32) {
    if volume == 100 { return; }
    for ch in data.chunks_exact_mut(2) {
        let v = i16::from_le_bytes([ch[0],ch[1]]) as i32 * volume;
        let out = (v + if v < 0 { -50 } else { 50 }) / 100;
        ch.copy_from_slice(&(out as i16).to_le_bytes());
    }
}

// Only used on bypass with non-unity ReplayGain. One symmetric rounding.
fn scale_pcm(sample: i32, volume: i32, rg: i32) -> i32 {
    let x = sample as i64 * (volume * rg) as i64;
    ((x + if x < 0 { -1638400 } else { 1638400 }) / 3276800) as i32
}

// R3 Pro II accepts larger rings at hw_params time, but 192k stereo
// S24_LE showed startup EPIPE at 512 KiB and AIC DMA errors at 1 MiB.
// Cap both the request (including overrides) and the negotiated value.
const MAX_RING: c_ulong = 32_768;

fn ring_frames(rate: u32) -> c_ulong {
    if rate > 48_000 { MAX_RING } else { 16_384 }
}

fn requested_ring(frames: u64) -> c_ulong {
    frames.clamp(4096, MAX_RING as u64) as c_ulong
}

fn refill_priority(rate: u32, capacity: u32, queued: u32, current: i32) -> i32 {
    if rate <= 48000 || capacity == 0 { return 0; }
    // Hysteresis avoids setpriority on every write. Scale down thresholds
    // too if the driver could not grant the requested ring.
    let reserve = capacity.min(rate / 3);
    if rate>=176_400 {
        // At 192 kHz even a full ring lasts only 171 ms. Compete with
        // UI nice -12 before the next FLAC block has to be decoded. Hold
        // the boost until the backlog clears, never spin or change policy.
        if queued < reserve / 2 {return -15;}
        if queued < reserve * 3 / 4 || (current<0 && queued < reserve * 7 / 8) {return -12;}
        return 0;
    }
    if queued < reserve / 4 { -13 }
    else if queued < reserve / 2 || (current < 0 && queued < reserve * 3 / 4) { -10 }
    else { 0 }
}

// Kernel mem loses the codec/ALSA setup even when the jack GPIO stays the
// same. The UI requests a release during the existing standby grace period.
// Only the decoder touches ALSA. Count opens through close, including failures
// and overlapping shutdown, then atomically exclude new opens during mem.
struct PcmGate { state: AtomicU32 }
const RELEASE_PCM: u32 = 1 << 30;
const IN_MEM: u32 = 1 << 31;
static LOCAL_PCM: PcmGate = PcmGate::new();
static MIXER_READY: AtomicBool = AtomicBool::new(false);

struct PcmUse(&'static PcmGate);
pub(crate) struct PcmStandby(&'static PcmGate);

impl PcmGate {
    const fn new() -> Self { Self { state: AtomicU32::new(0) } }
    fn acquire(&'static self) -> Option<PcmUse> {
        self.state.fetch_update(Ordering::AcqRel, Ordering::Acquire, |s|
            (s & IN_MEM == 0).then_some(s + 1)).ok()?;
        Some(PcmUse(self))
    }
    fn request(&'static self) -> PcmStandby {
        self.state.fetch_or(RELEASE_PCM, Ordering::AcqRel);
        PcmStandby(self)
    }
}
impl PcmUse {
    fn release_requested(&self) -> bool {
        self.0.state.load(Ordering::Acquire) & RELEASE_PCM != 0
    }
}
impl Drop for PcmUse {
    fn drop(&mut self) { self.0.state.fetch_sub(1, Ordering::AcqRel); }
}
impl PcmStandby {
    pub(crate) fn try_suspend(&self) -> bool {
        self.0.state.compare_exchange(RELEASE_PCM, IN_MEM, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
    pub(crate) fn resumed(&self) {
        // The next successful prepare must run the board mixer setup once,
        // even if the user selected a different song after waking.
        MIXER_READY.store(false, Ordering::Release);
    }
}
impl Drop for PcmStandby {
    fn drop(&mut self) { self.0.state.fetch_and(!(RELEASE_PCM | IN_MEM), Ordering::AcqRel); }
}
pub(crate) fn prepare_standby() -> PcmStandby { LOCAL_PCM.request() }

struct LocalPcm {
    usage: PcmUse,
    wide:bool,
    hardware:Option<crate::dac::HeadphoneVolume>,
    check_volume:bool,
    check_slider:bool,
    handle: *mut c_void,
    rate: u32,
    capacity: u32,
    start: c_long,
    mmap: bool,
    nice: i32,
    can_boost: bool,
    boosts: u32,
    min_queued: u32,
    xruns: u32,
    mute: bool,
    last_write_us: u64,
    max_gap_us: u64,
}

impl LocalPcm {
    fn priority(&mut self, next: i32) {
        if self.nice == next || !self.can_boost { return; }
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, next) } == 0 {
            if self.nice == 0 && next < 0 { self.boosts += 1; }
            self.nice = next;
        } else {
            self.can_boost = false;
            eprintln!("audio: priority {next} failed: {}", std::io::Error::last_os_error());
        }
    }
    fn observe(&mut self) {
        if self.rate <= 48000 { return; }
        if self.mute {
            let now = crate::monotonic_us();
            if self.last_write_us != 0 {
                self.max_gap_us = self.max_gap_us.max(now.saturating_sub(self.last_write_us));
            }
            self.last_write_us = now;
        }
        let mut frames: c_long = 0;
        if unsafe { snd_pcm_delay(self.handle, &mut frames) } == 0 {
            let queued = frames.max(0) as u32;
            if unsafe { snd_pcm_state(self.handle) } == 3 {
                self.min_queued = self.min_queued.min(queued);
            }
            let next = refill_priority(self.rate, self.capacity, queued, self.nice);
            if next < 0 && self.nice == 0 {
                wave::defer_reads();
            }
            self.priority(next);
        }
    }
    fn recover(&mut self, err: c_int, st: &Shared) -> bool {
        if err == -libc::EPIPE { self.xruns += 1; }
        eprintln!("audio: recover err={err} at={}", st.pos_frames.load(Ordering::Relaxed));
        let r = unsafe { snd_pcm_recover(self.handle, err, 1) };
        if r < 0 {
            st.output_error(format!("write/recover failed: {r}"));
            return false;
        }
        true
    }
}

enum Output {
    Local(LocalPcm),
    Bt(Box<wireless::Stream>),
    Sleeping(SleepingPcm),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SleepingPcm {
    channels: u32,
    rate: u32,
    wide: bool,
    buffer: c_ulong,
    mmap: bool,
    mute: bool,
}
impl SleepingPcm {
    fn open(self) -> Option<Output> {
        if wireless::endpoint().is_some() || !crate::dac::available() { return None; }
        eprintln!("audio: reopening paused PCM after standby");
        let (mut out, actual) = open_local(self.channels, self.rate, self.wide,
            self.buffer, self.mmap, self.mute)?;
        // The paused decoder and filters still use the old negotiated rate.
        if actual != self.rate {
            eprintln!("audio: standby rate changed {} -> {actual}", self.rate);
            unsafe { close_output(&mut out); }
            return None;
        }
        Some(out)
    }
}

impl Output {
    fn release_for_sleep(&mut self, channels: u32, close: impl FnOnce(&mut Self) -> i32) -> Result<(), i32> {
        let Self::Local(p) = self else { return Ok(()); };
        if !p.usage.release_requested() { return Ok(()); }
        let saved = SleepingPcm { channels, rate: p.rate, wide: p.wide,
            buffer: p.capacity as c_ulong, mmap: p.mmap, mute: p.mute };
        let rc = close(self);
        // snd_pcm_close consumes the handle even on error. Drop the lease
        // only after closing; all later seeks and teardown are handle-free.
        *self = Self::Sleeping(saved);
        eprintln!("audio: standby PCM released rc={rc}");
        if rc < 0 { Err(rc) } else { Ok(()) }
    }
    fn restore_output(&mut self, open: impl FnOnce(SleepingPcm) -> Option<Self>) -> bool {
        if let Self::Sleeping(saved) = self {
            let Some(output) = open(*saved) else { return false; };
            *self = output;
        }
        true
    }

    fn gain(&mut self,st:&Shared)->Option<i32>{
        let p = match self {
            Self::Local(p) => p,
            Self::Bt(_) => return Some(BT_VOLUME.load(Ordering::Relaxed)),
            Self::Sleeping(_) => return None,
        };
        let requested=VOLUME.load(Ordering::Relaxed);
        let value=if let Some(hw)=&mut p.hardware {
            // Silent QA alone exercises a small downward and upward step.
            let setting=if p.check_slider {
                // Exercise the actual touch path at a capped DAC setting.
                // Test mode always forces and checks zero PCM before write.
                (requested.clamp(0,100)*6+99)/100
            } else if p.check_volume {
                let pos=st.pos_frames.load(Ordering::Relaxed);
                requested.min(if (p.rate..2*p.rate).contains(&pos) {3} else {4})
            } else {requested};
            let Some(v)=hw.apply(setting) else {
                st.output_error("DAC 音量校验失败，已停止播放".into());
                st.finished.store(1,Ordering::Release);
                return None;
            };
            v
        } else {crate::dac::gain(requested)};
        Some(if p.mute {0} else {value})
    }
    unsafe fn finish(&mut self,drain:bool)->i32{
        match self {
            Output::Local(p)=>if drain {snd_pcm_drain(p.handle)}else{snd_pcm_drop(p.handle)},
            Output::Bt(b)=>b.stop(drain),
            Output::Sleeping(_)=>0,
        }
    }
}
static BT_VOLUME:AtomicI32=AtomicI32::new(0);
pub fn set_wireless_volume(n:i32){BT_VOLUME.store(n.clamp(0,100),Ordering::Relaxed);}
unsafe fn close_output(pcm:&mut Output)->c_int{
    let pcm=match pcm {Output::Local(p)=>{
        p.priority(0);
        p.hardware = None;
        if p.mute { eprintln!("audio: longest writer gap {}us", p.max_gap_us); }
        eprintln!("audio: summary rate={} buffer={} min_queued={:?} boosts={} xruns={}",
            p.rate,p.capacity,(p.min_queued!=u32::MAX).then_some(p.min_queued),p.boosts,p.xruns);
        p.handle
    },Output::Bt(b)=>return b.stop(false),Output::Sleeping(_)=>return 0};
    crate::dac::closing();
    snd_pcm_close(pcm)
}

/// 打开 PCM 并按原厂参数配置。返回句柄和**实际协商到**的采样率——
/// 均衡器要按这个率算系数，而不是文件里的标称率。
fn open_pcm(channels: u32, rate: u32, wide: bool) -> Option<(Output, u32)> {
    let mute = std::env::var_os("R3_PCM_SILENT_TEST").is_some();
    if let Some(e)=wireless::endpoint(){
        if mute { return None; }
        let b=wireless::Stream::new(e,channels,rate,true)?;
        return Some((Output::Bt(Box::new(b)),rate));
    }
    // Lock the carrier for this PCM session, including seeks and pause/resume.
    let profile=eq::profile();
    let wide=wide || !profile.pure || (!profile.dac_volume && VOLUME.load(Ordering::Relaxed)!=100 && !crate::dac::socket().2);
    if rate > 48000 { wave::defer_reads(); }
    let requested = requested_ring(env_u64("R3_BUFFER", ring_frames(rate) as u64));
    let mmap = std::env::var("R3_AUDIO_ACC").as_deref() == Ok("mmap");
    open_local(channels,rate,wide,requested,mmap,mute).or_else(|| {
        if !mmap && requested <= 16384 { return None; }
        eprintln!("audio: retry stock ring / writei");
        open_local(channels,rate,wide,16384,false,mute)
    })
}

fn open_local(channels:u32,rate:u32,wide:bool,requested:c_ulong,use_mmap:bool,mute:bool) -> Option<(Output,u32)> {
    let usage = LOCAL_PCM.acquire()?;
    // Board power must precede hw_params, which programs the audio clock.
    // Probe only the first local open at startup or after kernel mem.
    if !MIXER_READY.load(Ordering::Acquire) && !crate::dac::prepare_board() {
        return None;
    }
    let mut pcm: *mut c_void = std::ptr::null_mut();
    let dev = std::env::var("R3_AUDIO_DEV").unwrap_or_else(|_| "hw:0,0".to_string());
    eprintln!("audio: opening pcm {} (ch={} rate={})", dev, channels, rate);
    let nonblock = std::env::var_os("R3_AUDIO_NONBLOCK").is_some();
    let mode = if nonblock { 1 } else { 0 };
    eprintln!("audio: nonblock={}", nonblock);
    let mut rc = unsafe {
        snd_pcm_open(
            &mut pcm,
            CString::new(dev.as_str()).unwrap().as_ptr(),
            SND_PCM_STREAM_PLAYBACK,
            mode,
        )
    };
    eprintln!("audio: open {} rc={}", dev, rc);
    if rc < 0 {
        let alt = if dev == "hw:0,0" { "default" } else { "hw:0,0" };
        eprintln!("audio: opening pcm {}", alt);
        rc = unsafe {
            snd_pcm_open(
                &mut pcm,
                CString::new(alt).unwrap().as_ptr(),
                SND_PCM_STREAM_PLAYBACK,
                mode,
            )
        };
    }
    if rc < 0 {
        eprintln!("audio: snd_pcm_open failed: {}", rc);
        return None;
    }

    // Mirror the stock player's ALSA ioctls captured on 2026-12-10:
    // access RW_INTERLEAVED, format S24_LE (mask bit 6), file rate,
    // period 4096, buffer 16384, avail_min 1, start_threshold 8192.
    // Env overrides for bisecting: R3_PERIOD, R3_BUFFER,
    // R3_START, R3_AUDIO_ACC=mmap.
    let access = if use_mmap {
        SND_PCM_ACCESS_MMAP_INTERLEAVED
    } else {
        SND_PCM_ACCESS_RW_INTERLEAVED
    };
    // S24_LE is signed, right justified in a 32-bit slot. Never allow a
    // process-wide format override to reinterpret a decoder's buffer.
    let format: c_int = if wide { 6 } else { SND_PCM_FORMAT_S16_LE };
    let period: c_ulong = env_u64("R3_PERIOD", 4096) as c_ulong;
    let mut buffer = requested;
    let start_thr = env_u64("R3_START", (requested / 2) as u64).clamp(1, requested as u64) as c_ulong;
    eprintln!(
        "audio: access={} format={} period={} buffer={} start={}",
        access, format, period, buffer, start_thr
    );
    let mut got_rate: u32 = rate;

    unsafe {
        let mut hwp: *mut c_void = std::ptr::null_mut();
        if snd_pcm_hw_params_malloc(&mut hwp) < 0 || hwp.is_null() {
            eprintln!("audio: hw_params_malloc failed");
            snd_pcm_close(pcm);
            return None;
        }
        let mut bad = false;
        let mut r = snd_pcm_hw_params_any(pcm, hwp);
        eprintln!("audio: hw_params_any rc={}", r);
        bad |= r < 0;
        if !bad {
            r = snd_pcm_hw_params_set_access(pcm, hwp, access);
            eprintln!("audio: set_access({}) rc={}", access, r);
            bad |= r < 0;
        }
        if !bad {
            r = snd_pcm_hw_params_set_format(pcm, hwp, format);
            eprintln!("audio: set_format({}) rc={}", format, r);
            bad |= r < 0;
        }
        if !bad {
            r = snd_pcm_hw_params_set_channels(pcm, hwp, channels as c_uint);
            eprintln!("audio: set_channels({}) rc={}", channels, r);
            bad |= r < 0;
        }
        if !bad {
            let mut got: c_uint = rate;
            let mut dir: c_int = 0;
            r = snd_pcm_hw_params_set_rate_near(pcm, hwp, &mut got, &mut dir);
            eprintln!("audio: set_rate_near({}) rc={} -> {}", rate, r, got);
            got_rate = got;
            bad |= r < 0;
        }
        if !bad {
            let mut v = period;
            let mut dir: c_int = 0;
            r = snd_pcm_hw_params_set_period_size_near(pcm, hwp, &mut v, &mut dir);
            eprintln!("audio: set_period_near({}) rc={} -> {}", period, r, v);
            bad |= r < 0;
        }
        if !bad {
            let mut v = buffer;
            r = snd_pcm_hw_params_set_buffer_size_near(pcm, hwp, &mut v);
            eprintln!("audio: set_buffer_near({}) rc={} -> {}", buffer, r, v);
            bad |= r < 0;
        }
        if !bad {
            r = snd_pcm_hw_params(pcm, hwp);
            eprintln!("audio: hw_params rc={}", r);
            if r == 0 {
                let mut actual = -1;
                bad |= snd_pcm_hw_params_get_format(hwp, &mut actual) < 0 || actual != format;
                eprintln!("audio: negotiated format={actual} rate={got_rate} channels={channels}");
                let mut gp: c_ulong = 0;
                let mut gb: c_ulong = 0;
                snd_pcm_hw_params_get_period_size(hwp, &mut gp, std::ptr::null_mut());
                snd_pcm_hw_params_get_buffer_size(hwp, &mut gb);
                bad |= got_rate != rate || gp == 0 || gb < gp || gb > MAX_RING;
                buffer = gb;
                eprintln!("audio: negotiated period={} buffer={}", gp, gb);
            }
            bad |= r < 0;
        }
        snd_pcm_hw_params_free(hwp);
        if bad {
            eprintln!("audio: hw_params setup failed");
            snd_pcm_close(pcm);
            return None;
        }

        let mut swp: *mut c_void = std::ptr::null_mut();
        if snd_pcm_sw_params_malloc(&mut swp) < 0 || swp.is_null() {
            eprintln!("audio: sw_params_malloc failed");
            snd_pcm_close(pcm);
            return None;
        }
        let mut r2 = snd_pcm_sw_params_current(pcm, swp);
        eprintln!("audio: sw_params_current rc={}", r2);
        let st = start_thr.min(buffer);
        if r2 == 0 {
            r2 = snd_pcm_sw_params_set_avail_min(pcm, swp, 1);
            eprintln!("audio: set_avail_min(1) rc={}", r2);
        }
        if r2 == 0 {
            r2 = snd_pcm_sw_params_set_start_threshold(pcm, swp, st);
            eprintln!("audio: set_start_threshold({}) rc={}", st, r2);
        }
        if r2 == 0 {
            r2 = snd_pcm_sw_params_set_stop_threshold(pcm, swp, buffer);
            eprintln!("audio: set_stop_threshold({}) rc={}", buffer, r2);
        }
        if r2 == 0 {
            r2 = snd_pcm_sw_params(pcm, swp);
            eprintln!("audio: sw_params rc={}", r2);
        }
        snd_pcm_sw_params_free(swp);
        if r2 < 0 {
            eprintln!("audio: sw_params setup failed");
            snd_pcm_close(pcm);
            return None;
        }

        let pr = snd_pcm_prepare(pcm);
        eprintln!("audio: prepare rc={} state={}", pr, snd_pcm_state(pcm));
        if pr < 0 { snd_pcm_close(pcm); return None; }
    }
    init_mixer();
    crate::dac::apply(true);
    Some((Output::Local(LocalPcm {
        usage, handle:pcm, rate:got_rate, capacity:buffer as u32, start:start_thr.min(buffer) as c_long,
        wide, hardware:None, check_volume:mute && std::env::var_os("R3_TEST_DAC").is_some(),
        check_slider:mute && std::env::var("R3_TEST_DAC").as_deref()==Ok("slider"),
        mmap:use_mmap, nice:0, can_boost:true, boosts:0, min_queued:u32::MAX, xruns:0, mute, last_write_us:0, max_gap_us:0,
    }), got_rate))
}

/// 打开 PCM 后按原厂 UI 的顺序写一遍 mixer 控件。
///
/// 驱动在 PCM 打开后不会自动恢复模拟通路，不写这一遍会出现
/// “PCM 处于 RUNNING、进度在走，但耳机完全没有输出”。控件当前值写前写后
/// 读回一样，起作用的是 put 回调本身，所以必须真的写一次。
fn init_mixer() {
    if MIXER_READY.swap(true, Ordering::AcqRel) {
        return;
    }
    const WRITES: &[(&str, &str)] = &[
        ("numid=9", "0"),
        ("numid=7", "0"),
        ("numid=5", "0"),
        ("numid=3", "0"),
        // DAC levels are programmed and checked as a pair at each prefill.
    ];
    for (id, value) in WRITES {
        let _ = std::process::Command::new("amixer")
            .args(["-c", "0", "cset", id, value])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    eprintln!("audio: mixer initialized");
}

/// 驱动首次写入后可能仍停在 PREPARED（不会自动 start），underrun 恢复后也会回到
/// PREPARED；两种情况都必须显式 start，否则 PCM 在"正在播放"的假象下永久静音。
fn ensure_running(pcm: *mut c_void, logged: &mut bool) {
    // SND_PCM_STATE_PREPARED = 2
    if unsafe { snd_pcm_state(pcm) } == 2 {
        let rc = unsafe { snd_pcm_start(pcm) };
        if !*logged {
            eprintln!("audio: start rc={} state={}", rc, unsafe { snd_pcm_state(pcm) });
            *logged = true;
        }
    }
}

// One contiguous span per call. Refresh the hardware pointer before
// *every* begin, including wraps and retries. Never advance past commit.
fn mmap_span(pcm: *mut c_void, data: &[u8], bpf: usize) -> c_long {
    unsafe {
        let ready = snd_pcm_avail_update(pcm);
        if ready <= 0 { return ready; }
        let mut areas = std::ptr::null();
        let mut off = 0;
        let mut n = (data.len()/bpf).min(ready as usize) as c_ulong;
        let rc = snd_pcm_mmap_begin(pcm, &mut areas, &mut off, &mut n);
        if rc < 0 { return rc as c_long; }
        if n == 0 { return 0; }
        let Some(area) = areas.as_ref() else { return -libc::EINVAL as c_long; };
        if area.addr.is_null() || area.step as usize != bpf*8 || area.first%8 != 0 ||
           n as usize > data.len()/bpf { return -libc::EINVAL as c_long; }
        let dst = area.addr.cast::<u8>().add((area.first/8) as usize + off as usize*bpf);
        std::ptr::copy_nonoverlapping(data.as_ptr(), dst, n as usize*bpf);
        let committed = snd_pcm_mmap_commit(pcm, off, n);
        if committed > n as c_long { return -libc::EIO as c_long; }
        committed
    }
}

fn peak16(data: &[u8]) -> u8 {
    data.chunks_exact(2).step_by(31)
        .map(|s| (i16::from_le_bytes([s[0],s[1]]).unsigned_abs()>>7).min(255) as u8)
        .max().unwrap_or(0)
}

fn peak24(samples: &[i32]) -> u8 {
    samples.iter().step_by(31).map(|s| (s.unsigned_abs()>>15).min(255) as u8)
        .max().unwrap_or(0)
}

fn expand16(data:&[u8], out:&mut Vec<i32>) {
    out.clear();
    out.extend(data.chunks_exact(2).map(|b|i32::from(i16::from_le_bytes([b[0],b[1]]))<<8));
}

fn write_pcm(
    pcm: &mut Output,
    data: &mut [u8],
    channels: u32,
    st: &Shared,
    eqc: &mut EqChain,
) -> bool {
    if channels as usize != eqc.channels { eqc.channels=channels as usize; eqc.stale=true; }
    if !matches!(pcm,Output::Local(p) if !p.wide) {
        let mut lifted=std::mem::take(&mut eqc.lifted);
        expand16(data,&mut lifted);
        let ok=write24(pcm,&mut lifted,st,eqc);
        eqc.lifted=lifted;
        return ok;
    }
    // Sample the decoded signal before EQ/gain. No allocation, second read or PCM mutation.
    let level = peak16(data);
    st.peaks.record(st.pos_frames.load(Ordering::Relaxed),st.total_frames.load(Ordering::Relaxed),level);
    let Some(level)=pcm.gain(st) else {return false;};
    let (volume,rg)=eqc.output_gain(level);
    eqc.filtered16(data);
    if rg==32768 { apply_gain(data,volume); } else {
        for b in data.chunks_exact_mut(2) {
            let x=i16::from_le_bytes([b[0],b[1]]);
            let v=scale_pcm(x as i32,volume,rg).clamp(-32768,32767) as i16;
            b.copy_from_slice(&v.to_le_bytes());
        }
    }
    eqc.tempo_write(pcm,data,2,st,level)
}

fn gain24(samples: &mut [i32], volume: i32) {
    if volume == 100 { return; }
    for sample in samples {
        // The product fits in i32 even at full scale. Round symmetrically.
        let n = *sample * volume;
        *sample = (n + if n < 0 { -50 } else { 50 }) / 100;
    }
}

fn unpack24(bytes: &[u8]) -> i32 {
    i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) >> 8
}

fn write24(pcm: &mut Output, samples: &mut [i32], st: &Shared, eqc: &mut EqChain) -> bool {
    let first = st.pos_frames.load(Ordering::Relaxed) == 0;
    let Some(volume)=pcm.gain(st) else {return false;};
    let low = |buf: &[i32]| buf.iter().filter(|&&x| x & 255 != 0).count();
    let input = if first { low(samples) } else { 0 };
    let level = peak24(samples);
    st.peaks.record(st.pos_frames.load(Ordering::Relaxed),st.total_frames.load(Ordering::Relaxed),level);
    let (v,rg)=eqc.output_gain(volume);
    eqc.filtered24(samples);
    if rg==32768 { gain24(samples,v); } else {
        for x in samples.iter_mut() { *x=scale_pcm(*x,v,rg).clamp(-8388608,8388607); }
    }
    if first {
        eprintln!("audio: S24_LE samples={} low8_in={} low8_out={} volume={} eq={}",
                  samples.len(), input, low(samples), volume, eq::enabled());
    }
    // Target is little endian. Keep allocation and alignment in the i32 owner.
    let bytes = unsafe { std::slice::from_raw_parts_mut(samples.as_mut_ptr().cast::<u8>(),
                                                    std::mem::size_of_val(samples)) };
    eqc.tempo_write(pcm,bytes,4,st,volume)
}

fn write_frames(pcm: &mut Output, data: &[u8], bpf: usize, st: &Shared,src:usize) -> bool {
    if bpf == 0 || data.len() % bpf != 0 { return false; }
    if data.is_empty(){st.pos_frames.fetch_add(src as u32,Ordering::Relaxed);return true;}
    let pcm=match pcm {
        Output::Local(p)=>p,
        Output::Sleeping(_)=>return false,
        Output::Bt(b)=>{
            if !b.send(data,st) {
                if st.finished.load(Ordering::Acquire)==0 {
                    st.output_error("蓝牙音频已断开".into());
                    st.finished.store(1,Ordering::Release);
                }
                return false;
            }
            st.pos_frames.fetch_add(src as u32,Ordering::Relaxed);
            return true
        }
    };
    let local = pcm;
    if local.mute && data.iter().any(|&b|b!=0) {
        st.output_error("nonzero PCM during silent test".into());
        return false;
    }
    let pcm = local.handle;
    let total = data.len() / bpf;
    let mut done = 0usize;
    let mut retries = 0;
    while done < total {
        local.observe();
        let rest = &data[done*bpf..];
        let mut n = if local.mmap { mmap_span(pcm, rest, bpf) } else {
            unsafe { snd_pcm_writei(pcm, rest.as_ptr().cast(), (total-done) as c_ulong) }
        };
        if n <= 0 {
            retries += 1;
            if retries > 32 || st.finished.load(Ordering::Acquire) != 0 { return false; }
            if n == 0 || n == -libc::EAGAIN as c_long {
                n = unsafe { snd_pcm_wait(pcm, 50) } as c_long;
                if n >= 0 { continue; }
            }
            if !local.recover(n as c_int, st) { return false; }
            continue;
        }
        retries = 0;
        done += n as usize;
        let advance=(((done as u64*src as u64)/total as u64)-((done-n as usize)as u64*src as u64/total as u64))as u32;
        st.pos_frames.fetch_add(advance,Ordering::Relaxed);
        let pos = st.pos_frames.load(Ordering::Relaxed);
        if pos >= 16384 && pos.saturating_sub(advance) < 16384 {
            let mut delay: c_long = 0;
            let rc = unsafe { snd_pcm_delay(pcm, &mut delay) };
            eprintln!("audio: state={} delay={delay} rc={rc} written={pos}",unsafe { snd_pcm_state(pcm) });
        }
        // Confirm RUNNING after a complete prefill. Do not force start after
        // just one small write, which can starve on a cold decoder/cache.
        if unsafe { snd_pcm_state(pcm) } == 2 {
            let mut delay: c_long = 0;
            if unsafe { snd_pcm_delay(pcm, &mut delay) } == 0 && delay >= local.start {
                ensure_running(pcm, &mut false);
            }
        }
        if done == total && st.pos_frames.load(Ordering::Relaxed) == n as u32 {
            eprintln!("audio: write ok frames={n} state={}", unsafe { snd_pcm_state(pcm) });
        }
    }
    true
}

fn run(mut f: Box<dyn ReadSeek + Send>, info: WavInfo, st: Arc<Shared>) {
    audio_priority();
    if let Err(e) = f.seek(SeekFrom::Start(info.data_off)) {
        st.set_error(format!("seek failed: {}", e));
        st.finished.store(1, Ordering::Relaxed);
        st.closed.store(1, Ordering::Release);
        return;
    }

    let (pcm, out_rate) = match open_pcm(info.channels as u32, info.rate, info.bits == 24) {
        Some(p) => p,
        None => {
            st.output_error("snd_pcm_open/set_params failed".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Release);
            return;
        }
    };
    let mut output=pcm;let pcm=&mut output;
    let mut eqc = EqChain::new(out_rate, info.channels as usize);

    let frames_per_chunk = 2048u64;
    let block = info.channels as u64 * (info.bits / 8) as u64;
    let mut buf = vec![0u8; (frames_per_chunk * block) as usize];
    let mut wide = Vec::<i32>::with_capacity(frames_per_chunk as usize * info.channels as usize);
    let mut remaining = info.data_len;
    loop {
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        if let Some(request) = st.seeks.take() {
            let frame = request.frame_at(info.rate);
            if frame <= info.data_len / block
                && f.seek(SeekFrom::Start(info.data_off + frame * block)).is_ok() {
                remaining = info.data_len - frame * block;
                ack_seek(&st, &request, frame);
                pcm_flush(pcm);
                eqc.reset();
            } else {
                reject_seek(&st, &request);
            }
        }
        if eqc.waiting(pcm,&st) {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let usable = remaining.min(buf.len() as u64) / block * block;
        if usable == 0 { break; }
        let data = &mut buf[..usable as usize];
        if let Err(e) = f.read_exact(data) {
            st.set_error(format!("read failed: {e}"));
            break;
        }
        remaining -= usable;
        let ok = if info.bits == 24 {
            wide.clear();
            wide.extend(data.chunks_exact(3).map(unpack24));
            write24(pcm, &mut wide, &st, &mut eqc)
        } else {
            write_pcm(pcm, data, info.channels as u32, &st, &mut eqc)
        };
        if !ok {
            unsafe { close_output(pcm) };
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    }
    unsafe {
        if st.finished.load(Ordering::Relaxed) == 0 {
            if eqc.flush_rate(pcm,&st){pcm.finish(true);}else{pcm.finish(false);}
        } else {
            pcm.finish(false);
        }
        close_output(pcm);
    }
    st.finished.store(1, Ordering::Relaxed);
    st.closed.store(1, Ordering::Relaxed);
    eprintln!("audio: finished");
}

fn start_flac(path: &str) -> Option<Arc<Shared>> {
    let reader = match claxon::FlacReader::open(path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("audio: {}: {}", path, e);
            return None;
        }
    };
    let si = reader.streaminfo();
    let channels = si.channels.max(1);
    let total = si.samples.unwrap_or(0);
    let rate = si.sample_rate;
    let bits = si.bits_per_sample;
    let caps=[32768,peak_cap(reader.get_tag("REPLAYGAIN_TRACK_PEAK").next()),peak_cap(reader.get_tag("REPLAYGAIN_ALBUM_PEAK").next())];
    let rg=[32768,replay_gain(reader.get_tag("REPLAYGAIN_TRACK_GAIN").next()),replay_gain(reader.get_tag("REPLAYGAIN_ALBUM_GAIN").next())];
    drop(reader);
    let shared = Arc::new(Shared {
        path_flags:AtomicU8::new(0),
        peaks:crate::media::Peaks::new(),
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new(total.min(u32::MAX as u64) as u32),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(rate),
        channels: AtomicU32::new(channels),
        bits: AtomicU32::new(bits),
        seeks: SeekSlot::default(),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} flac ch={} rate={} bits={} frames={}",
        path, channels, rate, bits, total
    );
    let st = shared.clone();
    let path = path.to_string();
    std::thread::spawn(move || run_flac(&path, channels, rate, bits, st,rg,caps));
    Some(shared)
}

// ---- FLAC seeking --------------------------------------------------------

/// Metadata needed to jump into a FLAC stream: where the first frame starts
/// and the seek table (sample number, byte offset relative to that start).
struct FlacIndex {
    audio_start: u64,
    seek: Vec<(u64, u64)>,
}

fn u64be(b: &[u8], o: usize) -> u64 {
    let mut v = 0u64;
    for i in 0..8 {
        v = (v << 8) | b[o + i] as u64;
    }
    v
}

fn parse_flac_index(path: &str) -> Option<FlacIndex> {
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 4];
    f.read_exact(&mut hdr).ok()?;
    if &hdr != b"fLaC" {
        return None;
    }
    let mut seek = Vec::new();
    loop {
        let mut bh = [0u8; 4];
        f.read_exact(&mut bh).ok()?;
        let last = bh[0] & 0x80 != 0;
        let ty = bh[0] & 0x7f;
        let len = ((bh[1] as usize) << 16) | ((bh[2] as usize) << 8) | bh[3] as usize;
        if ty == 3 {
            let mut buf = vec![0u8; len];
            f.read_exact(&mut buf).ok()?;
            for e in buf.chunks_exact(18) {
                let s = u64be(e, 0);
                let o = u64be(e, 8);
                if s != u64::MAX {
                    seek.push((s, o));
                }
            }
        } else {
            f.seek(SeekFrom::Current(len as i64)).ok()?;
        }
        if last {
            break;
        }
    }
    let audio_start = f.stream_position().ok()?;
    Some(FlacIndex { audio_start, seek })
}

/// Scan forward for a FLAC frame sync (0xFF 0xF8/0xF9).
fn find_sync(path: &str, from: u64) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut pos = from;
    let mut buf = vec![0u8; 64 * 1024];
    while pos + 1 < len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let n = f.read(&mut buf).ok()?;
        if n < 2 {
            return None;
        }
        for i in 0..n - 1 {
            if buf[i] == 0xff && (buf[i + 1] & 0xfe) == 0xf8 {
                return Some(pos + i as u64);
            }
        }
        pos += (n - 1) as u64;
    }
    None
}

/// A FLAC frame stream that can start at an arbitrary sample position.
struct FlacSource {
    fr: claxon::frame::FrameReader<claxon::input::BufferedReader<File>>,
    block: Option<claxon::Block>,
    pos: u32,
    skip: u32,
}

impl FlacSource {
    fn open(path: &str, target: u64, total: u64, index: &Option<FlacIndex>) -> Option<FlacSource> {
        let f = File::open(path).ok()?;
        let flen = f.metadata().ok()?.len();
        drop(f);
        let (astart, table): (u64, &[(u64, u64)]) = match index {
            Some(ix) => (ix.audio_start, &ix.seek[..]),
            None => (0, &[]),
        };
        let mut start = astart;
        if !table.is_empty() {
            let mut off = 0u64;
            for &(s, o) in table {
                if s <= target {
                    off = o;
                } else {
                    break;
                }
            }
            start = astart.saturating_add(off);
        } else if total > 0 && flen > astart {
            // Bitrate is roughly constant: jump proportionally and keep a
            // margin so decoding starts before the target and skips ahead.
            let frac = (target.min(total) as u128 * (flen - astart) as u128 / total as u128) as u64;
            start = astart + frac.saturating_sub(160 * 1024);
        }
        let mut pos = start;
        for _ in 0..256 {
            if pos >= flen {
                break;
            }
            if let Some(src) = Self::try_at(path, pos, target, total) {
                return Some(src);
            }
            pos = find_sync(path, pos + 1)?;
        }
        None
    }

    fn try_at(path: &str, pos: u64, target: u64, total: u64) -> Option<FlacSource> {
        let mut f = File::open(path).ok()?;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut fr = claxon::frame::FrameReader::new(claxon::input::BufferedReader::new(f));
        let block = match fr.read_next_or_eof(Vec::new()) {
            Ok(Some(b)) => b,
            _ => return None,
        };
        let time = block.time();
        if block.duration() == 0 {
            return None;
        }
        if total > 0 && time > total {
            return None; // a false sync: frame number beyond the stream
        }
        let skip = if target > time {
            (target - time).min(u32::MAX as u64) as u32
        } else {
            0
        };
        eprintln!(
            "flac seek: at byte {} -> sample {} (target {}), skip {}",
            pos, time, target, skip
        );
        Some(FlacSource {
            fr,
            block: Some(block),
            pos: 0,
            skip,
        })
    }

    // Advance by contiguous channel spans. Keep the 1024-frame write and
    // command boundary independent of the codec block size, including seeks.
    fn read_chunk(&mut self, frames: usize, channels: usize, bits: u32,
                  narrow: &mut Vec<u8>, wide: &mut Vec<i32>) -> usize {
        narrow.clear();
        wide.clear();
        let mut done = 0;
        while done < frames {
            let Some(block) = self.block.as_ref() else { break };
            let skip = self.skip.min(block.duration() - self.pos);
            self.pos += skip;
            self.skip -= skip;
            if self.pos == block.duration() {
                let buf = self.block.take().unwrap().into_buffer();
                self.block = self.fr.read_next_or_eof(buf).ok().flatten();
                self.pos = 0;
                continue;
            }
            let start = self.pos as usize;
            let count = (frames - done).min(block.duration() as usize - start);
            let left = &block.channel(0)[start..start + count];
            let right = if block.channels() > 1 {
                &block.channel(1)[start..start + count]
            } else { left };
            if bits == 24 && channels == 2 {
                let base = wide.len();
                wide.resize(base + 2 * count, 0);
                for ((pair, &l), &r) in wide[base..].chunks_exact_mut(2).zip(left).zip(right) {
                    pair[0] = l.clamp(-8388608, 8388607);
                    pair[1] = r.clamp(-8388608, 8388607);
                }
            } else {
                for (&l, &r) in left.iter().zip(right) {
                    for &v in &[l, r][..channels] {
                        if bits > 16 {
                            let x = (v >> bits.saturating_sub(24)) << 24u32.saturating_sub(bits);
                            wide.push(x.clamp(-8388608, 8388607));
                        } else {
                            let x = (v << (16 - bits)).clamp(-32768, 32767) as i16;
                            narrow.extend_from_slice(&x.to_le_bytes());
                        }
                    }
                }
            }
            done += count;
            self.pos += count as u32;
        }
        done
    }
}

// Publish just the low word of monotonic microseconds on MIPS32. Signed
// wrapping distance is valid for this short window. A stale slot can never
// defer a low-water buffer or loop indefinitely.
static NEXT_FLIP: AtomicU32 = AtomicU32::new(0);
pub(crate) fn reserve_flip(us: u64) {
    NEXT_FLIP.store(us as u32, Ordering::Relaxed);
}

fn budget(remaining: i32, queued: i64, rate: u32, boundary: bool) -> u64 {
    // A 4096-sample FLAC block may occupy almost half a refresh on X1600.
    // Defer this burst only with >100 ms queued. Keep the low-water escape.
    let headroom = if boundary && queued * 10 > rate as i64 { 8500 }
        else if boundary { 4800 } else if queued * 10 > rate as i64 { 3200 } else { 1300 };
    if remaining < 0 || remaining > headroom || queued * 1000 < rate as i64 * 50 {
        return 0;
    }
    remaining as u64 + 500
}

#[test]
fn ample_audio_reserve_only() {
    assert_eq!(budget(7800,12000,44100,true),8300);
    assert_eq!(budget(7800,12000,192000,true),0);
    assert_eq!(budget(7800,12000,44100,false),0);
    assert_eq!(budget(3000,12000,44100,false),3500);
    assert_eq!(budget(3000,2400,44100,false),0);
    assert_eq!(budget(400,1200,44100,true),0);
    assert_eq!(budget(-10,12000,44100,true),0);
}

fn yield_to_flip(pcm: &mut Output, rate: u32, boundary: bool) {
    // At high rates the decoder has much less slack per FLAC block.
    // Let the normal scheduler prioritize UI without an extra sleep.
    if rate > 48000 { return; }
    let pcm=match pcm{Output::Local(p)=>p.handle,Output::Bt(_)|Output::Sleeping(_)=>return};
    let target = NEXT_FLIP.load(Ordering::Relaxed);
    if target == 0 { return; }
    let left = || target.wrapping_sub(crate::monotonic_us() as u32) as i32;
    let window=if boundary {8500} else {3200};
    if !(0..=window).contains(&left()) { return; }
    let mut frames: c_long = 0;
    if unsafe { snd_pcm_delay(pcm, &mut frames) } == 0 {
        let pause = budget(left(), frames as i64, rate, boundary);
        if pause > 0 { std::thread::sleep(Duration::from_micros(pause)); }
    }
}

fn run_flac(path: &str, channels: u32, rate: u32, bits: u32, st: Arc<Shared>,rg:[i32;3],caps:[i32;3]) {
    audio_priority();
    let total = st.total_frames.load(Ordering::Relaxed) as u64;
    let index = parse_flac_index(path);
    let out_ch = channels.clamp(1, 2);
    let mut src = match FlacSource::open(path, 0, total, &index) {
        Some(s) => s,
        None => {
            st.set_error("flac: cannot locate audio frames".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    let (pcm, out_rate) = match open_pcm(out_ch, rate, bits > 16) {
        Some(p) => p,
        None => {
            st.output_error("snd_pcm_open/set_params failed".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Release);
            return;
        }
    };
    let mut output=pcm;let pcm=&mut output;
    let mut eqc = EqChain::new(out_rate, out_ch as usize);
    eqc.rg=rg;eqc.caps=caps;eqc.stale=true;
    let bpf = out_ch as usize * 2;
    // 1024 帧（约 23ms）一写：分块小一点，解码和 UI 才好交替上核心。
    let chunk_frames = 1024usize;
    let chunk_bytes = chunk_frames * bpf;
    let mut out: Vec<u8> = Vec::with_capacity(chunk_bytes + 8);
    let mut wide = Vec::<i32>::with_capacity(chunk_frames * out_ch as usize);
    loop {
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        while eqc.waiting(pcm,&st) {
            if st.finished.load(Ordering::Relaxed) != 0 {
                break;
            }
            if let Some(request) = st.seeks.take() {
                let target = request.frame_at(rate);
                match FlacSource::open(path, target, total, &index) {
                    Some(ns) => {
                        src = ns;
                        ack_seek(&st, &request, target);
                        pcm_flush(pcm);
                        eqc.reset();
                    }
                    None => {
                        eprintln!("flac seek: cannot locate frame at {} (paused)", target);
                        reject_seek(&st, &request);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        if let Some(request) = st.seeks.take() {
            let target = request.frame_at(rate);
            match FlacSource::open(path, target, total, &index) {
                Some(ns) => {
                    src = ns;
                    ack_seek(&st, &request, target);
                    pcm_flush(pcm);
                    eqc.reset();
                }
                None => {
                    eprintln!("flac seek: cannot locate frame at {}", target);
                    reject_seek(&st, &request);
                }
            }
        }
        let boundary = src.block.as_ref().is_none_or(|b|
            b.duration().saturating_sub(src.pos) < chunk_frames as u32);
        yield_to_flip(pcm, out_rate, boundary);
        let count = src.read_chunk(chunk_frames, out_ch as usize, bits, &mut out, &mut wide);
        if count == 0 { break; }
        let eof = count < chunk_frames;
        let ok = if bits > 16 {
            write24(pcm, &mut wide, &st, &mut eqc)
        } else {
            write_pcm(pcm, &mut out, out_ch, &st, &mut eqc)
        };
        if !ok {
            unsafe { close_output(pcm) };
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
        if eof {
            break;
        }
    }
    unsafe {
        if st.finished.load(Ordering::Relaxed) == 0 {
            if eqc.flush_rate(pcm,&st){pcm.finish(true);}else{pcm.finish(false);}
        } else {
            pcm.finish(false);
        }
        close_output(pcm);
    }
    st.finished.store(1, Ordering::Relaxed);
    st.closed.store(1, Ordering::Relaxed);
    eprintln!("audio: finished");
}

/// Open and close both PCM names without configuring anything, printing the
/// return codes. Used to find out which call wedges the audio driver.
pub fn probe() {
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    for name in ["default", "hw:0,0"] {
        let mut pcm: *mut c_void = std::ptr::null_mut();
        eprintln!("probe: open {} ...", name);
        let rc = unsafe {
            snd_pcm_open(
                &mut pcm,
                CString::new(name).unwrap().as_ptr(),
                SND_PCM_STREAM_PLAYBACK,
                0,
            )
        };
        eprintln!("probe: open {} rc={}", name, rc);
        if rc >= 0 {
            unsafe { snd_pcm_close(pcm) };
            eprintln!("probe: closed {}", name);
        }
    }
    eprintln!("probe: done");
}

/// Step-by-step PCM bring-up on "default": open, configure 48 kHz S16 stereo,
/// write ~100 ms of silence, drain, close. Logs every step so a hang can be
/// located after the next boot.
pub fn probe_params() {
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    let mut pcm: *mut c_void = std::ptr::null_mut();
    eprintln!("probe2: open default");
    let mut rc = unsafe {
        snd_pcm_open(
            &mut pcm,
            CString::new("default").unwrap().as_ptr(),
            SND_PCM_STREAM_PLAYBACK,
            0,
        )
    };
    eprintln!("probe2: open rc={}", rc);
    if rc < 0 {
        return;
    }
    let rate: u32 = std::env::var("R3_AUDIO_RATE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(48_000);
    let ch: c_uint = std::env::var("R3_AUDIO_CH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    eprintln!("probe2: set_params {} S16_LE {}ch", rate, ch);
    rc = unsafe {
        snd_pcm_set_params(
            pcm,
            SND_PCM_FORMAT_S16_LE,
            SND_PCM_ACCESS_RW_INTERLEAVED,
            ch,
            rate,
            1,
            200_000,
        )
    };
    eprintln!("probe2: set_params rc={}", rc);
    if rc >= 0 {
        let silence = vec![0u8; 4096 * 4];
        eprintln!("probe2: writei 4096 frames");
        let n = unsafe { snd_pcm_writei(pcm, silence.as_ptr() as *const c_void, 4096) };
        eprintln!("probe2: writei rc={}", n);
        eprintln!("probe2: drop");
        let d = unsafe { snd_pcm_drop(pcm) };
        eprintln!("probe2: drop rc={}", d);
    }
    eprintln!("probe2: close");
    unsafe { snd_pcm_close(pcm) };
    eprintln!("probe2: done");
}

// ---- MP3 -----------------------------------------------------------------

#[derive(Clone, Copy)]
struct Mp3Header {
    ver1: bool,
    rate: u32,
    spf: u32,
    frame_len: u64,
    side: usize,
    mono: bool,
}

/// Parse a Layer III frame header at the start of `b`.
fn mp3_parse(b: &[u8]) -> Option<Mp3Header> {
    if b.len() < 4 || b[0] != 0xff || (b[1] & 0xe0) != 0xe0 {
        return None;
    }
    let ver_bits = (b[1] >> 3) & 3;
    let layer = (b[1] >> 1) & 3;
    if layer != 1 || ver_bits == 1 {
        return None; // Layer III only; 01 is reserved
    }
    let br_idx = (b[2] >> 4) & 0x0f;
    let sr_idx = (b[2] >> 2) & 3;
    let pad = ((b[2] >> 1) & 1) as u64;
    let chan_mode = b[3] >> 6;
    if br_idx == 0 || br_idx == 15 || sr_idx == 3 {
        return None;
    }
    let ver1 = ver_bits == 3;
    let shift = if ver1 { 0 } else if ver_bits == 2 { 1 } else { 2 };
    let rate = [44100u32, 48000, 32000][sr_idx as usize] >> shift;
    let kbps = if ver1 {
        [0u32, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320][br_idx as usize]
    } else {
        [0u32, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160][br_idx as usize]
    };
    let mono = chan_mode == 3;
    let frame_len = (if ver1 { 144u64 } else { 72 }) * kbps as u64 * 1000 / rate as u64 + pad;
    let side = if ver1 {
        if mono { 17 } else { 32 }
    } else if mono {
        9
    } else {
        17
    };
    Some(Mp3Header {
        ver1,
        rate,
        spf: if ver1 { 1152 } else { 576 },
        frame_len,
        side,
        mono,
    })
}

struct Mp3Index {
    first: Mp3Header,
    total: u64,
    /// (sample number, byte offset) at each frame start.
    entries: Vec<(u64, u64)>,
}

/// Walk the frame headers once: exact duration and cheap seeking.
/// 顺序单遍扫描：旧实现每帧都 seek + 重读 8KB，相当于把文件重复读十几遍，
/// 大文件建索引要好几秒。
fn build_mp3_index(path: &str) -> Option<Mp3Index> {build_index_until(path,&||false)}
/// 跳过文件开头连续的多个 ID3v2 标签，返回首帧搜索起点。
fn mp3_after_id3(f: &mut File, flen: u64) -> Option<u64> {
    let mut start = 0u64;
    for _ in 0..8 {
        if start >= flen {
            break;
        }
        if f.seek(SeekFrom::Start(start)).is_err() {
            return None;
        }
        let mut tag = [0u8; 10];
        if f.read_exact(&mut tag).is_err() {
            break;
        }
        let Some(len) = id3v2_tag_len(&tag) else {
            break;
        };
        let next = start.checked_add(len)?;
        if next > flen {
            break;
        }
        start = next;
    }
    Some(start)
}
fn build_index_until(path:&str,stale:&dyn Fn()->bool)->Option<Mp3Index>{
    let mut f = File::open(path).ok()?;
    let flen = f.metadata().ok()?.len();
    // 索引扫描也必须跳过多标签；否则第二个 ID3 的封面字节里恰好出现
    // 合法帧头时会被当成首帧，采样率/声道/总时长和所有条目都会偏移。
    let start = mp3_after_id3(&mut f, flen)?;
    let mut pos = start;
    let mut samples = 0u64;
    let mut entries: Vec<(u64, u64)> = Vec::new();
    let mut first: Option<Mp3Header> = None;
    let mut buf = vec![0u8; 128 * 1024];
    while pos + 4 <= flen {
        if stale(){return None}
        f.seek(SeekFrom::Start(pos)).ok()?;
        let n = f.read(&mut buf).ok()?;
        if n < 4 {
            break;
        }
        let mut i = 0usize;
        // 当前帧跨过缓冲区末尾时，直接跳到帧尾再重新读。
        let mut jump: Option<u64> = None;
        while i + 4 <= n {
            if buf[i] == 0xff && (buf[i + 1] & 0xe0) == 0xe0 {
                if let Some(h) = mp3_parse(&buf[i..]) {
                    let fpos = pos + i as u64;
                    if fpos + h.frame_len <= flen {
                        if first.is_none() {
                            first = Some(h);
                        }
                        entries.push((samples, fpos));
                        samples += h.spf as u64;
                        let ni = i + h.frame_len as usize;
                        // 留 3 字节，避免帧头被缓冲区边界切开。
                        if ni + 3 <= n {
                            i = ni;
                        } else {
                            jump = Some(fpos + h.frame_len);
                            break;
                        }
                        continue;
                    }
                }
            }
            i += 1;
        }
        pos = jump.unwrap_or(pos + (n as u64 - 3));
    }
    let first = first?;
    if entries.is_empty() {
        return None;
    }
    Some(Mp3Index {
        first,
        total: samples,
        entries,
    })
}

/// 返回 ID3v2 标签总长度（10 字节头 + 主体 + 可选 footer）；非 ID3 头返回 None。
fn id3v2_tag_len(tag: &[u8; 10]) -> Option<u64> {
    if &tag[0..3] != b"ID3" {
        return None;
    }
    let size = ((tag[6] as u64 & 0x7f) << 21)
        | ((tag[7] as u64 & 0x7f) << 14)
        | ((tag[8] as u64 & 0x7f) << 7)
        | (tag[9] as u64 & 0x7f);
    Some(10 + size + if tag[5] & 0x10 != 0 { 10 } else { 0 })
}

fn start_mp3(path: &str) -> Option<Arc<Shared>> {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("audio: cannot open mp3 {}: {}", path, e);
            return None;
        }
    };
    // 有些文件会连续拼接多个 ID3v2 标签（本批 soak 在“堆伤.mp3”上遇到
    // 两个标签，首帧位于 ~8.2KB）。必须逐个跳过，不能只看文件头一次。
    let flen = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = mp3_after_id3(&mut f, flen)?;
    if f.seek(SeekFrom::Start(start)).is_err() {
        return None;
    }
    // 标签之间可能还有少量填充/垃圾；给首帧搜索留出足够空间，但不要为
    // 异常文件无限扫描。真正的完整索引仍由 build_mp3_index 负责。
    let mut buf = [0u8; 65536];
    let n = match f.read(&mut buf) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("audio: cannot read mp3 {}: {}", path, e);
            return None;
        }
    };
    let mut hdr = None;
    for i in 0..n.saturating_sub(4) {
        if buf[i] == 0xff {
            if let Some(h) = mp3_parse(&buf[i..]) {
                hdr = Some(h);
                break;
            }
        }
    }
    let hdr = match hdr {
        Some(h) => h,
        None => {
            eprintln!("audio: {}: no MP3 frame header near offset {}", path, start);
            return None;
        }
    };
    let channels = if hdr.mono { 1 } else { 2 };
    let shared = Arc::new(Shared {
        path_flags:AtomicU8::new(0),
        peaks:crate::media::Peaks::new(),
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new(0),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(hdr.rate),
        channels: AtomicU32::new(channels),
        // MP3 是有损格式，位深记为 0（信息面板显示“有损”）。
        bits: AtomicU32::new(0),
        seeks: SeekSlot::default(),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} mp3 ch={} rate={} vbr-index pending",
        path, channels, hdr.rate
    );
    let st = shared.clone();
    let path = path.to_string();
    std::thread::spawn(move || run_mp3(&path, st));
    Some(shared)
}

fn run_mp3(path: &str, st: Arc<Shared>) {
    audio_priority();
    let t_idx = std::time::Instant::now();
    let idx = match build_mp3_index(path) {
        Some(i) => i,
        None => {
            st.set_error("mp3: no Layer III frames found".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    let idx=Arc::new(idx);
    wave::share_index(path,&idx);
    eprintln!("audio: mp3 index built in {}ms", t_idx.elapsed().as_millis());
    let rate = idx.first.rate;
    let channels = if idx.first.mono { 1u32 } else { 2 };
    st.rate.store(rate, Ordering::Relaxed);
    st.channels.store(channels, Ordering::Relaxed);
    st.total_frames.store(
        idx.total.min(u32::MAX as u64) as u32,
        Ordering::Relaxed,
    );
    eprintln!(
        "audio: mp3 index {} frames, {} samples, {}s",
        idx.entries.len(),
        idx.total,
        idx.total / rate.max(1) as u64
    );
    let (pcm, out_rate) = match open_pcm(channels, rate, false) {
        Some(p) => p,
        None => {
            st.output_error("mp3: snd_pcm_open failed".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    let mut output=pcm;let pcm=&mut output;
    let mut eqc = EqChain::new(out_rate, channels as usize);
    let dec = unsafe { r3mp3_new() };
    if dec.is_null() {
        unsafe { close_output(pcm) };
        st.set_error("mp3: cannot allocate decoder".into());
        st.finished.store(1, Ordering::Relaxed);
        st.closed.store(1, Ordering::Relaxed);
        return;
    }
    let mut reader = match File::open(path) {
        Ok(f) => std::io::BufReader::with_capacity(256 * 1024, f),
        Err(e) => {
            unsafe {
                r3mp3_free(dec);
                close_output(pcm);
            }
            st.set_error(format!("mp3 open: {}", e));
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    // minimp3 一次调用解一帧；输入缓冲剩不到 4KB 就续读。
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0usize;
    let mut pos = 0usize;
    let mut at = 0usize; // 下一个待输出帧在索引里的序号
    let mut positioning: Option<Arc<SeekRequest>> = None;
    let mut target = 0usize; // seek 预热：到这个序号才开始输出
    let mut out: Vec<u8> = Vec::with_capacity(1152 * 16 * channels as usize * 2);
    let mut pending = 0usize;
    let mut samples = vec![0i16; 2304];
    let prof = std::env::var_os("R3_AUDIOPROF").is_some();
    let mut prof_n = 0u32;
    let mut prof_us = 0u128;
    'restart: loop {
        if st.finished.load(Ordering::Relaxed) != 0 || at >= idx.entries.len() {
            break;
        }
        // 必须走 BufReader 自己的 seek：直接 get_mut().seek 只改底层文件
        // 位置，BufReader 里残留的旧数据（最多 256KB ≈ 7~8 秒音频）仍会被
        // 先读出来，表现为“seek 之后还要等好几秒才跳到目标位置”。
        if reader
            .seek(SeekFrom::Start(idx.entries[at].1))
            .is_err()
        {
            if let Some(request) = positioning.take() {
                reject_seek(&st, &request);
                st.set_error("MP3 seek failed".to_owned());
            }
            break;
        }
        if let Some(request) = positioning.take() {
            ack_seek(&st, &request, idx.entries[target].0);
        }
        unsafe { r3mp3_reset(dec) };
        len = 0;
        pos = 0;
        out.clear();
        pending = 0;
        loop {
            if st.finished.load(Ordering::Relaxed) != 0 {
                break 'restart;
            }
            if let Some(request) = st.seeks.take() {
                let want = request.frame_at(rate).min(idx.total);
                let s = match idx.entries.binary_search_by(|e| e.0.cmp(&want)) {
                    Ok(i) => i,
                    Err(i) => i.saturating_sub(1),
                };
                // 多退 8 帧预热：MP3 的 bit reservoir 依赖前几帧的数据。
                target = s;
                at = s.saturating_sub(8);
                positioning = Some(request);
                pcm_flush(pcm);
                eqc.reset();
                continue 'restart;
            }
            if eqc.waiting(pcm,&st) {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            if len - pos < 4096 {
                buf.copy_within(pos..len, 0);
                len -= pos;
                pos = 0;
                match reader.read(&mut buf[len..]) {
                    Ok(0) => {
                        if len == 0 {
                            break;
                        }
                    }
                    Ok(n) => len += n,
                    Err(_) => break,
                }
            }
            let t_dec = std::time::Instant::now();
            let mut used = 0i32;
            let mut ch = 0i32;
            let mut hz = 0i32;
            let n = unsafe {
                r3mp3_decode(
                    dec,
                    buf[pos..].as_ptr(),
                    (len - pos) as c_int,
                    samples.as_mut_ptr(),
                    &mut used,
                    &mut ch,
                    &mut hz,
                )
            };
            if prof {
                prof_us += t_dec.elapsed().as_micros();
                prof_n += 1;
                if prof_n >= 100 {
                    eprintln!(
                        "mp3 decode: {} us/frame ({} frames)",
                        prof_us / prof_n as u128,
                        prof_n
                    );
                    prof_n = 0;
                    prof_us = 0;
                }
            }
            if used <= 0 {
                // 没找到帧头：剩的数据不够一帧（EOF/坏流），跳一字节防死循环。
                if len - pos >= buf.len() || len - pos < 4 {
                    break;
                }
                pos += 1;
                continue;
            }
            pos += used as usize;
            // 只要解码器消耗了索引帧就必须前进。 Xing/LAME 头、尾部残帧或
            // 不产出样本的帧也会走到 n==0；若仍停在原索引项，EOF 后外层会
            // 反复 seek 回同一位置，finished 永远不会置位。
            let frame_at = at;
            at = at.saturating_add(1);
            let n = n.max(0) as usize;
            if n == 0 {
                continue;
            }
            if frame_at >= target {
                let ch = ch.clamp(1, 2) as usize;
                let bytes = n * ch * 2;
                let raw = unsafe {
                    std::slice::from_raw_parts(samples.as_ptr() as *const u8, bytes)
                };
                // 极少数 MP3 会逐帧切换 stereo/mono；输出设备按首帧声道
                // 打开，这里把异常帧转换到目标声道数，避免 PCM 长度对不齐
                // 导致写失败后静默结束或左右声道错位。
                if ch == channels as usize {
                    out.extend_from_slice(raw);
                } else if channels == 1 {
                    for pair in raw.chunks_exact(4) {
                        let l = i16::from_le_bytes([pair[0], pair[1]]) as i32;
                        let r = i16::from_le_bytes([pair[2], pair[3]]) as i32;
                        let m = ((l + r) / 2) as i16;
                        out.extend_from_slice(&m.to_le_bytes());
                    }
                } else {
                    for pair in raw.chunks_exact(2) {
                        out.extend_from_slice(pair);
                        out.extend_from_slice(pair);
                    }
                }
                pending += 1;
                // 攒 4 帧（约 92ms 音频）就写给 ALSA：一次攒太多会让解码
                // 连续占住单核几十毫秒，UI 那边就是一次卡顿。
                if pending >= 4 || frame_at + 1 >= idx.entries.len() {
                    if !write_pcm(pcm, &mut out, channels, &st, &mut eqc) {
                        unsafe {
                            r3mp3_free(dec);
                            close_output(pcm);
                        }
                        st.finished.store(1, Ordering::Relaxed);
                        st.closed.store(1, Ordering::Relaxed);
                        return;
                    }
                    out.clear();
                    pending = 0;
                }
            }
        }
        // 能走到这里说明内层因 EOF、坏数据或无法继续而自然退出。新 seek
        // 已在上面 `continue 'restart`；此处绝不能再从同一个 at 重新开始，
        // 否则尾部无法解码的残帧会形成“seek→读→EOF”的忙循环。
        break;
    }
    // 尾部不足 4 帧或索引尾部含无法解码的条目时，收尾前把已解码 PCM
    // 刷给设备，避免最后一两帧（约 26–78ms）被硬切掉。
    if st.finished.load(Ordering::Relaxed) == 0 && !out.is_empty() {
        if !write_pcm(pcm, &mut out, channels, &st, &mut eqc) {
            st.finished.store(1, Ordering::Relaxed);
        }
        out.clear();
    }
    unsafe {
        r3mp3_free(dec);
        if st.finished.load(Ordering::Relaxed) == 0 {
            if eqc.flush_rate(pcm,&st){pcm.finish(true);}else{pcm.finish(false);}
        } else {
            pcm.finish(false);
        }
        close_output(pcm);
    }
    st.finished.store(1, Ordering::Relaxed);
    st.closed.store(1, Ordering::Relaxed);
    eprintln!("audio: mp3 finished");
}

#[cfg(test)]
#[test]
fn seek_slot_coalesces_queued_requests_and_isolates_late_acknowledgements() {
    let slot = SeekSlot::default();
    assert!(slot.take().is_none());
    let first = SeekRequest::new(50);
    slot.replace(first.clone());
    let working = slot.take().unwrap();
    let skipped = SeekRequest::new(25);
    slot.replace(skipped.clone());
    let last = SeekRequest::new(50);
    slot.replace(last.clone());
    working.acknowledge(2_205_000, true);
    assert_eq!(first.acknowledged(), Some((2_205_000, true)));
    assert_eq!(last.acknowledged(), None);
    let current = slot.take().unwrap();
    assert!(Arc::ptr_eq(&current, &last));
    current.acknowledge(0, false);
    assert_eq!(last.acknowledged(), Some((0, false)));
    assert_eq!(skipped.acknowledged(), None);
    assert!(slot.take().is_none());
}

#[cfg(test)]
mod id3_tests {
    use super::id3v2_tag_len;

    #[test]
    fn id3v2_syncsafe_size_and_footer() {
        let mut tag = *b"ID3\x04\x00\x00\x00\x00\x1f\x76";
        // 0x1f 0x76 是 syncsafe：31 * 128 + 118 = 4086。
        assert_eq!(id3v2_tag_len(&tag), Some(10 + 4086));
        tag[5] = 0x10;
        assert_eq!(id3v2_tag_len(&tag), Some(20 + 4086));
    }

    #[test]
    fn non_id3_header_is_not_skipped() {
        let tag = *b"\xff\xfb\x90\x44\x00\x00\x00\x00\x00\x00";
        assert_eq!(id3v2_tag_len(&tag), None);
    }
}

#[cfg(test)]
mod native_depth {
    use super::*;
    #[test]
    fn packed_sign_and_gain() {
        assert_eq!(unpack24(&[0,0,128]), -8388608);
        assert_eq!(unpack24(&[255,255,127]), 8388607);
        assert_eq!(unpack24(&[255,255,255]), -1);
        let mut x = [-8388608,8388607,-257,257,-1,1,0];
        let original = x;
        gain24(&mut x, 100);
        assert_eq!(x,original);
        gain24(&mut x, 50);
        assert_eq!(x,[-4194304,4194304,-129,129,-1,1,0]);
        gain24(&mut x, 0);
        assert_eq!(x,[0;7]);
    }
}

#[test]
fn metering_keeps_sample_bits_and_saturates_negative_full_scale() {
    let pcm = [0_u8, 128, 255, 127];
    let high = [-8_388_608, 8_388_607, 0x123456, -1];
    let before = high;
    assert_eq!(peak16(&pcm), 255);
    assert_eq!(peak24(&high), 255);
    assert_eq!(peak24(&[0x400041]), 128);
    assert_eq!(peak16(&[0, 64]), 128);
    assert_eq!(peak24(&[]), 0);
    assert_eq!(high, before);
    assert_eq!(unpack24(&[0x56, 0x34, 0x12]), high[2]);
}

#[test]
fn processing_maps_bands_and_channel_layout_without_unrequested_gain(){
    let mut p=crate::shell::preferences::Preferences::default();
    let flat=eq::Profile::new(|k|p.get(k));
    assert_eq!(flat.matrix,[32768,0,0,32768]);assert_eq!(flat.speed,100);
    for &(l,r) in &[(-8388608,8388607),(21,817),(-300,2)]{assert_eq!(mix_pair(flat.matrix,l,r),(l,r));}
    p.set("swap",1);let swapped=eq::Profile::new(|k|p.get(k));
    assert_eq!(mix_pair(swapped.matrix,17,-3),(-3,17));
    p.set("mono",1);p.set("eqType",1);p.set("g1",3);
    let p1=eq::Profile::new(|k|p.get(k));
    assert_eq!(mix_pair(p1.matrix,17,-3),(7,7));
    for rate in [44100,48000,88200,96000,176400,192000] {
        let (a,n,cut)=p1.bands(rate,true,[0;5],0);
        assert_eq!((a[1],n,cut),((62,3000,14),10,-3000));
        let (a,n,cut)=flat.bands(rate,true,[12,5,6,-1,12],-12);
        assert_eq!((a[2],n,cut),((910,6000,0),5,-12000));
        assert_eq!(p1.bands(rate,false,[0;5],0).1,0);
        assert_eq!(flat.bands(rate,false,[12;5],-12).2,0);
    }
    for rate in [0,192001,352800,384000] {
        assert_eq!(p1.bands(rate,true,[0;5],0).1,0);
        assert_eq!(flat.bands(rate,true,[12;5],-12).2,0);
    }
    let (shape,n,cut)=p1.bands(44100,true,[0;5],0);
    assert_eq!((shape[1],n,cut),((62,3000,14),10,-3000));
    p.set("eqType",2);p.set("q1",17);p.set("tone",1);p.set("tone0",10);
    let peq=eq::Profile::new(|k|p.get(k));let (shape,n,cut)=peq.bands(96000,true,[0;5],0);
    assert_eq!((shape[1].2,n,cut),(17,15,-2500));
    assert_eq!(replay_gain(None),32768);assert_eq!(replay_gain(Some("nan")),32768);
    assert!((16420..16430).contains(&replay_gain(Some("-6.0 dB"))));
}

#[cfg(test)]
mod hifi_tests {
    use super::*;

    // R3_PCM_VECTORS contains matching stereo <Hz>.wav and <Hz>.flac files.
    // Use a non-divisor of the codec block size and a non-aligned seek.
    #[test]
    fn flac_spans_match_source_pcm() {
        let Ok(root) = std::env::var("R3_PCM_VECTORS") else { return };
        for rate in [44100, 48000, 96000, 192000] {
            let mut wav = File::open(format!("{root}/{rate}.wav")).unwrap();
            let info = parse_wav(&mut wav).unwrap();
            assert_eq!(info.channels, 2);
            assert_eq!(info.rate, rate);
            let bits = if rate == 44100 { 16 } else { 24 };
            assert_eq!(u32::from(info.bits), bits);
            let stride = bits as usize / 8 * 2;
            let mut pcm = vec![0; info.data_len as usize];
            wav.seek(SeekFrom::Start(info.data_off)).unwrap();
            wav.read_exact(&mut pcm).unwrap();
            let path = format!("{root}/{rate}.flac");
            let index = parse_flac_index(&path);
            let total = pcm.len() / stride;
            for start in [0, 5011] {
                let mut src = FlacSource::open(&path, start as u64, total as u64, &index).unwrap();
                let (mut narrow, mut wide) = (Vec::new(), Vec::new());
                let mut pos = start;
                loop {
                    let n = src.read_chunk(997, 2, bits, &mut narrow, &mut wide);
                    assert_eq!(n, (total - pos).min(997));
                    if n == 0 { break; }
                    let reference = &pcm[pos * stride..(pos + n) * stride];
                    if bits == 24 {
                        assert!(wide.iter().copied().eq(reference.chunks_exact(3).map(unpack24)));
                    } else {
                        assert_eq!(narrow, reference);
                    }
                    pos += n;
                }
                assert_eq!(pos, total);
            }
        }
    }

    #[test]
    fn buffer_time_and_low_water_hysteresis() {
        assert_eq!([44100,48000,96000,192000,384000].map(ring_frames),[16384,16384,32768,32768,32768]);
        assert_eq!(requested_ring(131072), MAX_RING);
        assert_eq!(requested_ring(u64::MAX), MAX_RING);
        assert_eq!(requested_ring(0), 4096);
        assert_eq!(refill_priority(44100,16384,100,0),0);
        let mut nice=0;
        for (frames,want) in [(30000,0),(24000,-12),(15000,-15),(4500,-15),(19500,-12),(25000,-12),(29000,0)] {
            nice=refill_priority(192000,32768,frames,nice);
            assert_eq!(nice,want);
        }
        assert_eq!(refill_priority(192000,16384,15000,-12),0);
        assert_eq!(refill_priority(96000,32768,15000,0),-10);
        assert_eq!(refill_priority(96000,32768,4500,-10),-13);
    }

    #[test]
    fn expanded_volume_retains_sub_lsb_samples() {
        let data:Vec<_>=(i16::MIN..=i16::MAX).flat_map(i16::to_le_bytes).collect();
        let mut samples=Vec::new();
        for v in [0,1,10,35,100] {
            expand16(&data,&mut samples);
            gain24(&mut samples,v);
            for (x,y) in (i16::MIN..=i16::MAX).zip(&samples) {
                assert!((i32::from(x)*256*v-*y*100).abs()<=50);
            }
            if v==1 {assert_eq!(&samples[32767..32770],&[-3,0,3]);}
        }
    }

    #[test]
    fn combined_headroom_depends_on_side_rate_and_attack() {
        let cut=|hz,side,rate,attack| unsafe {
            r3eq_auto_preamp(2,[hz,hz].as_ptr(),[6000,6000].as_ptr(),
                             [20100,side].as_ptr(),rate,2,attack)
        };
        for rate in [44100,48000,96000,192000] {
            assert!((-12100..=-11900).contains(&cut(31,20100,rate,0)));
            assert!((-6100..=-5900).contains(&cut(31,30100,rate,0)));
            assert_eq!(cut(31,30100,rate,510),cut(31,30100,rate,0)-510);
        }
        assert_eq!(cut(21000,20100,44100,0),0);
        assert!(cut(21000,20100,96000,0)<=-11900);
    }

    #[test]
    fn bass_tone_settles_but_attack_is_preserved() {
        let input:Vec<i32>=(0..48000).map(|i|
            (4000000.*(i as f64*std::f64::consts::TAU*31./48000.).sin()).round() as i32).collect();
        let mut samples=input.clone();
        unsafe {
            let raw=r3eq_new();
            assert!(!raw.is_null());
            assert_eq!(r3eq_config(raw,1,&31,&0,0,48000,1,&10100),0);
            r3eq_attack(raw,510);
            r3eq_process24(raw,samples.as_mut_ptr(),48000,1);
            r3eq_free(raw);
        }
        assert!(samples[..1200].iter().zip(&input).any(|(x,y)|x.abs()>y.abs()+1000));
        assert_eq!(&samples[24000..],&input[24000..]);
    }

    #[test]
    fn symmetric_volume_and_peak_protection() {
        for v in [0,1,10,35,99,100] {
            let mut b:Vec<_>=(i16::MIN..=i16::MAX).flat_map(i16::to_le_bytes).collect();
            apply_gain(&mut b,v);
            for (x,y) in (i16::MIN..=i16::MAX).zip(b.chunks_exact(2)) {
                let expected=(x as f64*v as f64/100.).round() as i16;
                assert_eq!(i16::from_le_bytes([y[0],y[1]]),expected);
                assert_eq!(scale_pcm(x as i32,v,32768),expected as i32);
            }
        }
        assert_eq!(peak_cap(Some("0.5")),65536);
        for x in [None,Some("NaN"),Some("-1"),Some("0")] {assert_eq!(peak_cap(x),32768);}
        assert_eq!(scale_pcm(4194303,100,peak_cap(Some("0.5"))),8388606);
    }

    #[test]
    fn full_scale_flat_and_unfiltered_channel_are_exact() {
        for hz in [44100,48000,96000,192000] {
            let input: Vec<_> = [-8388608,-8388607,-8200000,-1,0,1,8200000,8388606,8388607]
                .into_iter().cycle().take(2048).collect();
            unsafe {
                let raw=r3eq_new();
                assert!(!raw.is_null());
                for gain in [0,-6000] {
                    assert_eq!(r3eq_config(raw,1,&1000,&gain,0,hz,2,&20100),0);
                    let mut actual=input.clone();
                    r3eq_process24(raw,actual.as_mut_ptr(),1024,2);
                    if gain==0 {assert_eq!(actual,input);}
                    for i in (1..2048).step_by(2) { assert_eq!(actual[i],input[i]); }
                }
                r3eq_free(raw);
            }
        }
    }

    #[test]
    fn boost_can_use_volume_headroom_before_quantization() {
        unsafe {
            let raw=r3eq_new();
            assert!(!raw.is_null());
            r3eq_config(raw,1,&1000,&6000,0,48000,2,&20100);
            r3eq_output_gain(raw,50,32768);
            let mut data:Vec<i16>=(0..4800).flat_map(|i| {
                let x=(30000.0*(i as f64*std::f64::consts::TAU/48.).sin()).round() as i16;
                [x,x]
            }).collect();
            r3eq_process(raw,data.as_mut_ptr(),4800,2);
            assert!((29920..29940).contains(&data[2*(4800-36)]));
            assert_eq!(data[2*(4800-36)+1],15000);
            r3eq_output_gain(raw,0,32768);
            r3eq_process(raw,data.as_mut_ptr(),4800,2);
            assert!(data.iter().all(|&v|v==0));
            r3eq_free(raw);
        }
    }
}

#[cfg(test)]
mod standby_tests {
    use super::*;

    // No real ALSA or board calls. Only use this fixture with the injected
    // close/open callbacks, never send samples to it.
    fn paused(gate: &'static PcmGate) -> Output {
        Output::Local(LocalPcm {
            usage: gate.acquire().unwrap(), wide: true, hardware: None,
            check_volume: false, check_slider: false, handle: std::ptr::null_mut(),
            rate: 192000, capacity: 32768, start: 16384, mmap: true,
            nice: 0, can_boost: true, boosts: 0, min_queued: u32::MAX,
            xruns: 0, mute: true, last_write_us: 0, max_gap_us: 0,
        })
    }

    #[test]
    fn release_on_decoder_only_and_reopen_once_with_identical_format() {
        static GATE: PcmGate = PcmGate::new();
        let mut out = paused(&GATE);
        out.release_for_sleep(2, |_| panic!("normal pause must retain PCM")).unwrap();
        assert!(out.restore_output(|_| panic!("ordinary play must not reopen")));
        for _ in 0..2 {
            let guard = GATE.request();
            assert!(!guard.try_suspend());
            out.release_for_sleep(2, |_| {
                assert!(!guard.try_suspend(), "close is still in progress");
                0
            }).unwrap();
            out.release_for_sleep(2, |_| panic!("double close")).unwrap();
            assert!(guard.try_suspend());
            assert!(GATE.acquire().is_none());
            drop(guard);
            // A seek while asleep has no stale PCM to flush.
            pcm_flush(&mut out);
            assert!(out.restore_output(|saved| {
                assert_eq!(saved, SleepingPcm { channels: 2, rate: 192000,
                    wide: true, buffer: 32768, mmap: true, mute: true });
                Some(paused(&GATE))
            }));
            assert!(out.restore_output(|_| panic!("double open")));
        }
    }

    #[test]
    fn cancelled_sleep_and_racing_opens_cannot_lose_live_pcm() {
        static GATE: PcmGate = PcmGate::new();
        let a = GATE.acquire().unwrap();
        let guard = GATE.request();
        let b = GATE.acquire().unwrap();
        drop(a);
        assert!(!guard.try_suspend());
        drop(guard);
        assert!(!b.release_requested());
        let retry = GATE.request();
        assert!(!retry.try_suspend());
        drop(b);
        assert!(retry.try_suspend());
        drop(retry);
        assert!(GATE.acquire().is_some());
    }

    #[test]
    fn failed_close_and_failed_reopen_cannot_reuse_the_old_handle() {
        static GATE: PcmGate = PcmGate::new();
        let mut out = paused(&GATE);
        let guard = GATE.request();
        assert_eq!(out.release_for_sleep(1, |_| -libc::EIO), Err(-libc::EIO));
        drop(guard);
        assert!(!out.restore_output(|_| None));
        assert!(matches!(out, Output::Sleeping(_)));
        unsafe {
            assert_eq!(out.finish(false), 0);
            assert_eq!(close_output(&mut out), 0);
        }
    }
}
