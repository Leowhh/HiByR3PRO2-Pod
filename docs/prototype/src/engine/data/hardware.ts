/**
 * data/hardware.ts
 * 由 legacy/index.html 拆分：原行 7371-7383
 */
import { esc } from '@/engine/core/dom';
import { tfTitle } from '@/engine/device/board';
import { chip4, featurePage, line4, register } from '@/engine/ui/extensions';
import { toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { routes } from '@/engine/ui/render';

// Board part numbers come from HiBy's R3 Pro II specification. The design
// canvas below remains the user-defined, calibrated size of this prototype.
export const hardwareRow=(title,value,mark,color)=>`<div class="partRow">${chip4(mark,color)}<b>${esc(title)}</b><span>${esc(value)}</span></div>`;

routes.about=()=>featurePage('关于本机','<div class="machine"><strong>R3 Pro II</strong><span>系统原型 1.0.0.140 · 3.2 英寸</span></div>'+
 category('硬件',hardwareRow('DAC 芯片','CS43198 × 2','dacChip',7)+hardwareRow('CPU 型号','君正 X1600E','cpuChip',4))+
 category('显示与系统',line4('screenInfo','480 × 720 · RGB666','原型布局 320 × 480',chip4('sun',0))+
  line4('deviceInfo','设备信息','内核与版本',chip4('info',6)))+
 category('存储与维护',line4('storageInfo','存储',tfTitle(),chip4('storage',4))+
  line4('boardHealth','启动与恢复','版本回退与更新状态',chip4('rewind',6))),'','machineInfo');
register('deviceVersion',()=>navigate('deviceInfo'));
register('screenSize5',()=>toast('在网页右下角校准实物大小'));

