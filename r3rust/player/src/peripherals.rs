// All sysfs and configfs access happens off the input/render thread.
use crate::{read_i64,read_trim,shell::board::{self,Bus,UsbRole}};
use std::{fs,path::Path,sync::atomic::{AtomicU8,Ordering::{Acquire,Release}}};
static LAMP:AtomicU8=AtomicU8::new(0);
pub fn lamp_read()->u8{ LAMP.load(Acquire) }
pub fn lamp(pattern:u8){
    if pattern!=board::OFF && !board::PATTERNS.contains(&pattern) {return;}
    let value=format!("{pattern}\n");
    let ok=fs::write(board::LED_PATH,value).is_ok() &&
        read_i64(board::LED_PATH)==Some(pattern.into());
    LAMP.store(if ok {pattern}else{board::FAULT},Release);
    eprintln!("led: request={pattern} verified={ok}");
}

fn configured(root:&Path)->bool{
    let Some(udc)=root.join("UDC").to_str().and_then(read_trim) else{return false};
    if udc.is_empty() || udc.contains('/') || udc.starts_with('.') {return false;}
    matches!(read_trim(&format!("/sys/class/udc/{udc}/state")).as_deref(),Some("configured"|"suspended"))
}
pub fn bus(plugged:bool)->Bus{
    let attached=plugged || Path::new("/sys/class/typec/port0-partner").exists();
    let role=UsbRole::detect(attached,&read_trim("/sys/class/typec/port0/data_role").unwrap_or_default());
    let mut b=Bus {role,rtc:read_i64("/sys/class/rtc/rtc0/hctosys")==Some(1),..Bus::default()};
    if role==UsbRole::Host{
        b.otg_disk=fs::read_to_string("/proc/mounts").is_ok_and(|s|s.lines().any(|l|{
            let mut words=l.split_whitespace();
            words.next().is_some_and(|p|p.starts_with("/dev/sd")||p.starts_with("/dev/block/sd")) &&
            words.next().is_some_and(|m|["/data/mnt/","/usr/data/mnt/","/mnt/","/media/","/run/media/"].iter().any(|p|m.starts_with(p)))
        }));
    }
    if role!=UsbRole::Device{return b}
    b.mv=read_i64("/sys/class/power_supply/mp2731-charger/input_voltage_settled")
        .filter(|v|(1000000..=24000000).contains(v)).map(|v|(v/1000) as u16);
    b.suspended=read_i64("/sys/class/power_supply/mp2731-charger/input_suspend")
        .filter(|&n|matches!(n,0|1)).map(|n|n!=0);
    let charger="/sys/class/power_supply/mp2731-charger";
    b.input_online=read_i64(&format!("{charger}/online")).filter(|&v| matches!(v,0|1)).map(|v|v==1);
    // current_now is the charge ADC, unlike input_current_now (a limit).
    b.charge_ma=read_i64(&format!("{charger}/current_now")).filter(|v|(0..=4_600_000).contains(v))
        .map(|ua|((ua+500)/1000) as u16);
    for g in fs::read_dir("/sys/kernel/config/usb_gadget").into_iter().flatten().flatten(){
        if !configured(&g.path()){continue;}
        for config in fs::read_dir(g.path().join("configs")).into_iter().flatten().flatten(){
            for entry in fs::read_dir(config.path()).into_iter().flatten().flatten(){
                let Ok(target)=fs::read_link(entry.path()) else{continue};
                let Some(name)=target.file_name().and_then(|n|n.to_str()) else{continue};
                b.adb|=name=="ffs.adb";
                b.dac|=name.starts_with("uac_sa.")||name.starts_with("uac1.")||name.starts_with("uac2.");
                b.storage|=name.starts_with("mass_storage.");
            }
        }
    }
    b
}
