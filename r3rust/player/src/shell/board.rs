// R3 Pro II. Pattern IDs come from the OEM 1.6 mapping and the board's
// leds_sgm31324_add preset order. Never write raw LED controller registers.
use super::{Route, Shell};
use std::sync::Arc;
pub(crate) use crate::platform::board::*;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Context{charging:bool,playing:bool,track:usize,rate:u32,plugged:bool}
#[derive(Clone,Copy,Default)]
pub struct Lamp {
    preview:Option<(usize,u64,Context)>,
    breathing:bool,
    stop_at:Option<u64>,
}
impl Shell{
    pub(crate) fn gain_eligible(&self)->bool{
        self.device.wireless.is_none() && !self.device.line && !self.device.route_failed &&
        matches!(self.device.jacks,super::Jacks::Phones|super::Jacks::Balanced)
    }
    pub fn revoke_gain(&mut self)->bool{
        if self.prefs.get("gain")==1 &&
            (self.gain_epoch!=Some(self.device.plug_epoch)||!self.gain_eligible()){
            self.prefs.set("gain",0);
            self.gain_epoch=None;
            return true;
        }
        false
    }
    pub(crate) fn lamp_wait(&self,now:u64)->Option<u64>{
        self.lamp.preview.map(|(_,end,_)|end).into_iter()
            .chain(self.lamp.stop_at).min().map(|end|end.saturating_sub(now).saturating_mul(1000))
    }
    fn charge_light(&self)->bool{
        !self.device.bus.intermittent && (self.lamp.breathing || self.device.charging)
    }
    fn lamp_context(&self)->Context{
        Context{charging:self.charge_light(),playing:self.playback.playing,
            track:self.playback.media.as_ref().map_or(0,|m|Arc::as_ptr(m) as usize),
            rate:self.playback.rate,plugged:self.device.plugged}
    }
    pub(crate) fn lamp_tap(&mut self,index:usize,now:u64){
        if index>=PATTERNS.len() || self.prefs.get("led")!=1{return;}
        self.lamp.preview=if self.lamp.preview.is_some_and(|p|p.0==index){None}
            else{Some((index,now.saturating_add(4200),self.lamp_context()))};
    }
    pub(crate) fn lamp_clear(&mut self){ self.lamp.preview=None; }
    pub(crate) fn lamp_index(&self)->Option<usize>{
        if self.prefs.get("led")!=1{return None;}
        if let Some((i,_,_))=self.lamp.preview {return Some(i);}
        Some(if self.charge_light() {1} else if !self.playback.playing {0}
        else {match self.playback.rate{1..=48000=>3,88200..=192000=>4,352800.. =>5,_=>0}})
    }
    pub(crate) fn lamp_note(&self)->String{
        if self.device.lamp_read==FAULT{return "灯控未响应".into();}
        match self.lamp_index(){
            None=>"已关闭".into(),
            Some(i) if self.lamp.preview.is_some()=>format!("试亮 · {}",NAMES[i]),
            Some(i)=>NAMES[i].into()
        }
    }
    pub fn lamp_tick(&mut self,now:u64,lit:bool)->(u8,bool){
        // MP2731 may pause for several seconds with USB still online.
        // Hold only the LED. Statistics and the battery page use raw status.
        let previous=self.lamp.breathing;
        if self.device.bus.intermittent {
            self.lamp.breathing=false;
            self.lamp.stop_at=None;
        } else if self.device.charging || !self.device.plugged || self.device.battery>=100 ||
            self.device.bus.suspended==Some(true) || self.device.bus.role==UsbRole::Host {
            self.lamp.breathing=self.device.charging;
            self.lamp.stop_at=None;
        } else if previous && now>=*self.lamp.stop_at.get_or_insert_with(||now.saturating_add(8000)){
            self.lamp.breathing=false;
            self.lamp.stop_at=None;
        }
        let cancel=self.lamp.preview.is_some_and(|(_,end,ctx)| now>=end || !lit ||
            self.lock>0 || self.route!=Route::Settings || ctx!=self.lamp_context() || self.prefs.get("led")!=1);
        if cancel { self.lamp_clear(); }
        (self.lamp_index().map_or(OFF,|i|PATTERNS[i]),cancel || previous!=self.lamp.breathing)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn led_priority_timeout_and_sleep(){
        let mut h=Shell::new();h.lock=0;h.route=Route::Settings;
        assert_eq!(h.lamp_tick(1,true).0,1);
        h.playback.playing=true;
        for (hz,id) in [(0,1),(44100,2),(48000,2),(64000,1),(88200,3),(192000,3),(352800,4)]{
            h.playback.rate=hz;assert_eq!(h.lamp_tick(1,false).0,id);
        }
        h.device.charging=true;
        for i in 0..9{h.lamp_tap(i,2);assert_eq!(h.lamp_tick(4201,true).0,PATTERNS[i]);}
        assert_eq!(h.lamp_tick(4202,true),(6,true));
        h.lamp_tap(2,4500);h.lamp_tap(2,4700);assert_eq!(h.lamp_tick(4710,true).0,6);
        h.lamp_tap(2,4800);h.playback.playing=false;assert_eq!(h.lamp_tick(4900,true),(6,true));
        h.lamp_tap(4,5000);assert_eq!(h.lamp_tick(5001,false),(6,true));
        h.prefs.set("led",0);h.lamp_tap(5,6000);assert_eq!(h.lamp_tick(6001,true).0,OFF);
    }
    #[test] fn charge_pulses_do_not_restart_led_or_cancel_preview(){
        let mut h=Shell::new();h.lock=0;h.route=Route::Settings;
        h.device.plugged=true;h.device.battery=94;h.device.charging=true;
        assert_eq!(h.lamp_tick(0,true).0,6);
        h.device.charging=false;
        assert_eq!(h.lamp_tick(1000,true).0,6);
        assert!(!h.device.charging);
        assert_eq!(h.lamp_wait(1000),Some(8_000_000));
        h.lamp_tap(4,1500);
        h.device.charging=true;
        assert_eq!(h.lamp_tick(5100,true).0,3);
        assert_eq!(h.lamp_tick(5700,true).0,6);
        assert_eq!(h.lamp_wait(5700),None);
        h.device.charging=false;
        assert_eq!(h.lamp_tick(6000,false).0,6);
        assert_eq!(h.lamp_tick(13999,false).0,6);
        assert_eq!(h.lamp_tick(14000,false),(1,true));
        assert_eq!(h.lamp_wait(14000),None);
    }
    #[test] fn unplug_full_and_suspend_skip_led_hold(){
        for case in 0..3{
            let mut h=Shell::new();h.device.plugged=true;h.device.battery=94;
            h.device.charging=true;assert_eq!(h.lamp_tick(0,true).0,6);
            h.device.charging=false;assert_eq!(h.lamp_tick(1000,true).0,6);
            match case{0=>h.device.plugged=false,1=>h.device.battery=100,
                _=>h.device.bus.suspended=Some(true)}
            assert_eq!(h.lamp_tick(1100,true).0,1);
            assert_eq!(h.lamp_wait(1100),None);
        }
    }
    #[test] fn repeated_losses_require_two_edges_and_clear_on_reconnect(){
        let mut history=InputHistory::default();
        let mut h=Shell::new();h.device.charging=true;h.device.plugged=true;
        h.device.bus.role=UsbRole::Device;
        for (t,on,warning) in [(0,true,false),(2,false,false),(6,false,false),
            (8,true,false),(12,false,true),(16,true,true),(42,true,false),
            (50,false,false),(52,true,false),(54,false,true)] {
            h.device.bus.input_online=Some(on);
            history.observe(&mut h.device.bus,t);
            assert_eq!(h.device.bus.intermittent,warning);
            assert_eq!(h.lamp_tick(t*1000,true).0,if warning{1}else{6});
        }
        h.device.bus.role=UsbRole::Unplugged;
        history.observe(&mut h.device.bus,55);
        assert!(!h.device.bus.intermittent);
    }
    #[test] fn typec_connection_and_enumeration_are_independent(){
        assert_eq!(UsbRole::detect(false,"[host] device"),UsbRole::Unplugged);
        assert_eq!(UsbRole::detect(true,"[host] device"),UsbRole::Host);
        let mut b=Bus{role:UsbRole::detect(true,"host [device]"),..Bus::default()};
        assert_eq!(b.function(),"未枚举"); b.adb=true;assert_eq!(b.function(),"ADB 调试");
        b.dac=true;assert_eq!(b.function(),"USB DAC + ADB");
    }
}
