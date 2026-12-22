use super::*;
use crate::{
    canvas::{blend_pixel,rgb},
    shell::{apps::{home::bold,icons::symbol},energy, timepiece},
};

fn duration(ms:u32)->String {
    if ms>0 && ms<60000 {return "不足 1 分钟".into()}
    let m=ms/60000;
    if m>=60 {format!("{} 小时 {} 分钟",m/60,m%60)}else{format!("{m} 分钟")}
}
fn date(day:i64,age:usize)->String{
    // The day index is already local. Noon keeps it independent of DST.
    let [_,m,d,..]=timepiece::parts(15,day*86400+43200);
    let prefix=match age{0=>"今天 · ",1=>"昨天 · ",_=>""};
    format!("{prefix}{m} 月 {d} 日")
}
pub(super) fn select(h:&mut Shell, daily:bool, x:i32, toggle:bool) {
    let p=&mut h.prefs;
    if daily {
        p.day=7-((x-37)/44).clamp(0,7) as usize;
        p.energy_hour=None;
    } else {
        let hour=((x-37)/15).clamp(0,23);
        p.energy_hour=if toggle && p.energy_hour==Some(hour){None}else{Some(hour)};
    }
}
// Largest remainders keep independently displayed percentages additive.
fn shares(times:[u32;4])->[u32;4] {
    let sum=times.iter().map(|&v|v as u64).sum::<u64>();
    if sum==0 {return [0;4]}
    let mut values=times.map(|t|(t as u64*100/sum) as u32);
    let mut order=[0,1,2,3];
    order.sort_unstable_by_key(|&i|std::cmp::Reverse(times[i] as u64*100%sum));
    let extra=100-values.iter().sum::<u32>();
    for &i in order.iter().take(extra as usize){values[i]+=1;}
    values
}
#[test]
fn displayed_shares_sum_to_one_hundred() {
    assert_eq!(shares([0;4]),[0;4]);
    for times in [[900000,1182500,210000,267500],[86400000,1,2,3],[0,1,1,1]]{
        assert_eq!(shares(times).iter().sum::<u32>(),100);
    }
}
pub(super) fn chart(c:&mut Canvas,f:&mut Text,h:&Shell,y:i32) {
    let t=h.th;
    let paper=if t.dark{rgb(30,30,34)}else{crate::canvas::WHITE};
    let muted=if t.dark{rgb(169,170,177)}else{rgb(101,102,111)};
    let blue=if t.dark{rgb(56,163,255)}else{rgb(0,114,220)};
    let green=rgb(39,181,90);
    let rim=blend_pixel(paper,t.text,30);
    let inactive=blend_pixel(paper,t.text,96);
    let p=&h.prefs;
    let latest=p.history.last().map(|v|v.0).into_iter().chain(p.activity.hours.keys().next_back().copied()).max();
    let today=latest.unwrap_or(0).div_euclid(24);
    let age=p.day.min(7);
    let day=today-age as i64;
    let stats=energy::days(&p.history,today);
    let data=&stats[7-age];
    let totals=p.activity.totals(day,p.energy_hour);
    c.rrect(18,y,444,506,23,paper);
    let title=if latest.is_some(){date(day,age)}else{"开始记录".into()};
    bold(f,c,38,y+39,&title,25.,t.text);
    let hint=match data.used{
        None=>"等待连续的电量记录".into(),
        Some(n)=>{
            let past=&stats[..7-age];
            let (sum,count)=past.iter().filter_map(|d|d.used).fold((0,0),|(s,c),v|(s+v,c+1));
            if count<2 || age==0 {"累计用量".into()}
            else {
                let delta=n-sum/count;
                if delta.abs()<=4 {"与此前日均用量接近".into()}
                else{format!("比此前日均{} {} 个百分点",if delta>0{"多"}else{"少"},delta.abs())}
            }
        }
    };
    f.draw(c,38,y+69,&hint,19.,muted,255);
    let amount=data.used.map_or_else(||"—".into(),|v|format!("{v}%"));
    f.draw_right(c,441,y+60,&amount,48.,blue,255);
    let max=stats.iter().filter_map(|d|d.used).max().unwrap_or(0).max(100);
    let scale=((max+49)/50)*50;
    for (base,peak) in [(201,scale),(378,100)] {
        for (step,level) in [(0,0),(1,peak/2),(2,peak)] {
            let yy=y+base-44*step;
            c.rect(38,yy,355,1,rim);
            f.draw_right(c,446,yy+6,&format!("{level}%"),16.,muted,255);
        }
    }
    for (i,d) in stats.iter().enumerate(){
        let x=38+i as i32*44;
        let selected=i==7-age;
        let color=if selected{blue}else{inactive};
        if let Some(n)=d.used{
            let size=(n*88/scale).max(2);
            c.rrect(x+7,y+201-size,29,size,6.min(size/2),color);
        }
        let label=if i==7{"今"}else if latest.is_none(){""}else{["一","二","三","四","五","六","日"][(today-7+i as i64+3).rem_euclid(7) as usize]};
        f.draw_center(c,x,x+43,y+227,label,19.,if selected{blue}else{muted},255);
        if selected {c.rrect(x+12,y+234,19,3,1,blue);}
    }
    c.rect(38,y+244,404,1,rim);
    let subtitle=p.energy_hour.map_or_else(||"电池电量".into(),|v|format!("电池电量 · {v:02} 时"));
    bold(f,c,38,y+276,&subtitle,21.,t.text);
    c.rrect(382,y+259,9,17,3,green);
    f.draw_right(c,441,y+276,"充电",20.,muted,255);
    for (i,entry) in data.levels.iter().enumerate(){
        let x=38+i as i32*15;
        let picked=p.energy_hour==Some(i as i32);
        if picked {c.rrect_alpha(x-1,y+288,14,94,4,blue,48);}
        if let Some((pct,charge))=entry{
            let size=(pct*88/100).clamp(1,88);
            let color=if picked{blue}else if *charge {green}else{inactive};
            c.rrect(x,y+378-size,12,size,3.min(size/2),color);
            if *charge{c.rect(x,y+283,15,4,green)}
        }
        if i%6==0 {f.draw(c,x,y+402,&format!("{i:02}"),18.,muted,255);}
    }
    c.rect(38,y+415,404,1,rim);
    for (x,title,lit) in [(38,"亮屏使用",true),(244,"熄屏播放",false)]{
        f.draw(c,x,y+447,title,20.,muted,255);
        let text=totals.map_or_else(||"—".into(),|a|duration(if lit {a[2]+a[3]} else {a[1]}));
        bold(f,c,x,y+483,&text,25.,t.text);
    }
    let top=y+588;
    if top-78>=H || top+395<=107 {return}
    f.draw(c,33,top-22,"播放与系统",22.,muted,255);
    f.draw_right(c,446,top-22,if p.energy_share{"查看时长"}else{"查看占比"},21.,blue,255);
    c.rrect(18,top,444,324,23,paper);
    let sum=totals.map_or(0,|a|a.iter().sum::<u32>());
    let percentages=shares(totals.unwrap_or_default());
    for (j,(label,ic,i,col)) in [
        ("亮屏播放","playTune",3,rgb(245,85,78)),
        ("熄屏播放","moon",1,rgb(104,88,221)),
        ("亮屏未播放","sun",2,rgb(30,138,240)),
        ("熄屏待机","time",0,rgb(118,124,136))
    ].into_iter().enumerate(){
        let cy=top+41+81*j as i32;
        if j>0{c.rect(100,cy-41,362,1,rim)}
        c.rrect(36,cy-23,46,46,13,col);
        symbol(c,ic,59,cy,crate::canvas::WHITE);
        f.draw(c,100,cy-1,label,22.,t.text,255);
        let n=totals.map_or(0,|a|a[i]);
        let w=(n as u64*194/sum.max(1) as u64)as i32;
        c.rrect(100,cy+12,194,6,3,rim);
        if w>0{c.rrect(100,cy+12,w,6,3.min(w/2),blue)}
        let value=if sum==0{"—".into()}else if p.energy_share{
            format!("{}%",percentages[i])
        }else{duration(n)};
        f.draw_right(c,440,cy+7,&value,20.,t.text,255);
    }
    f.draw(c,33,top+360,"占比按已记录的使用时长计算。",20.,muted,255);
    f.draw(c,33,top+391,"点按小时筛选，再点一次查看全天。",20.,muted,255);
}
