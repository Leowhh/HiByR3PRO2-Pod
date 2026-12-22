/**
 * device/recovery.ts
 * 由 legacy/index.html 拆分：原行 12397-12438
 */
import { note } from '@/engine/core/audio-engine';
import { importing } from '@/engine/core/files';
import { step } from '@/engine/core/playback';
import { scan4 } from '@/engine/core/scan';
import { releaseExport } from '@/engine/core/usb';
import { options, prefHooks } from '@/engine/data/options';
import { planLink } from '@/engine/device/aux-pages';
import { board, boardNote, boardRead, isPlan, peerBusy, tfTitle } from '@/engine/device/board';
import { endReceive4, sharing4, stopShare4 } from '@/engine/device/wireless';
import { state } from '@/engine/state/store';
import { button4, featurePage, register } from '@/engine/ui/extensions';
import { toast } from '@/engine/ui/kit';
import { category } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';

export const recoveryCases={
 idle:['当前版本','1.0.0.140 · 运行中'],
 check:['校验更新包','当前版本继续运行'],
 boot:['试运行新版本','等待启动健康检查'],
 corrupt:['校验失败','更新已取消，保留 r140'],
 rollback:['启动无响应','故障已记录，已回退至 r140'],
 healthy:['启动检查通过','模拟切换完成，保留 r140 备用']
};
export const boardUpdating=()=>['check','boot'].includes(board.previewUpdate);
export function cancelBoardSessions(){
 clearTimeout(board.wakeTimer);stopShare4();endReceive4(!state.shutdown);
 board.sleep=false;board.wakeTimer=0;board.sendUntil=0;board.receive=false;
 board.previewUpdate='idle';board.chargeHold=false;board.powerIssue=false;
 if(board.exported)releaseExport()
}

routes.boardHealth=()=>{
 const step=board.previewUpdate,[name,note]=recoveryCases[step];
 const options=step==='check'?[['boot','校验通过'],['corrupt','校验失败']]:
  step==='boot'?[['healthy','启动正常'],['rollback','无响应']]:[];
 return featurePage('启动与恢复',
  boardNote(isPlan()?name:'启动保护',isPlan()?note:'启动程序可处理过早退出。界面无响应时，r140 无法自动恢复。','rewind',step==='corrupt'||step==='rollback'?'caution':'')+
  (isPlan()?category('更新流程预演',boardRead('调试入口','保留 ADB')+
   (options.length?'<div class="twin4">'+options.map(([id,label])=>button4('recoveryStep:'+id,label)).join('')+'</div>':boardRead('回退版本','1.0.0.140'))+
   button4('recoveryStep:'+(step==='idle'?'check':'idle'),step==='idle'?'预演本地更新':'结束预演',step==='idle'?'download':'rewind','solid'),
   '仅演示校验和回退流程，不读取固件或重启设备。'):
   category('r140',boardRead('看门狗','未启用')+boardRead('自研系统更新','未接通'),
   '当前使用开发部署，原厂恢复升级与自研应用更新相互独立。'))+planLink())
};
register('recoveryStep',next=>{
 if(!isPlan())return;
 if(next==='check'&&(state.playing||state.usbPeer||peerBusy()||scan4.job||importing))return toast('请先暂停播放，断开 USB 并结束传输');
 if(next==='idle'||({idle:['check'],check:['corrupt','boot'],boot:['healthy','rollback']}[board.previewUpdate]||[]).includes(next)){
  board.previewUpdate=next;paint()
 }
});
prefHooks.push((t,{f,block})=>{
 t.manage.blocks.push(block('存储',[f('storageInfo','存储与保护','storage',0,tfTitle(),'TF 卡 只读 挂载点 外部存储 OTG')]));
 const about=t.general4.blocks.at(-1).rows[0];
 about.hint+=' 显示 帧缓冲 屏幕 分辨率 RGB666 XRGB8888 内核 启动 恢复 更新';
 t.connect.blocks.push(block('',[f('wirelessShare','无线传歌','wifi',0,sharing4()?'预演中':isPlan()?'未开启':'未接通','局域网 AirPlay DLNA')]));
});

