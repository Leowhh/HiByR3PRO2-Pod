/**
 * review/pages.ts
 * 由 legacy/index.html 拆分：原行 12753-12765
 */
import { entries } from '@/engine/ui/guide';
import { tryPages5 } from '@/engine/ui/help-content';

export const devicePages7=[
 ['usbStatus','USB 连接状态','核对数据角色、供电与实际连接功能。','usbPro'],
 ['storageInfo','存储与保护','切换卡片状态，查看只读原因与外部存储。','storage'],
 ['dacRead','芯片状态','区分 DAC 设置、初始值与硬件回读。','hiRes'],
 ['wirelessShare','无线传歌','预演 5 分钟局域网会话，断网后关闭。','wifi'],
 ['powerInfo','电池状态','查看模拟供电、中断及上限保护。','battery'],
 ['sleepInfo','待机与唤醒','区分屏幕休眠、整机待机与定时唤醒。','moon'],
 ['deviceInfo','设备信息','1.0.0.140 核查基线与原厂版本。','info'],
 ['screenInfo','显示信息','真机面板、触摸与原型映射。','sun'],
 ['boardHealth','启动与恢复','预演本地更新校验与启动失败后的回退。','rewind']
];

entries.push(['设备与存储',devicePages7]);
devicePages7.forEach(([id])=>tryPages5.add(id));

