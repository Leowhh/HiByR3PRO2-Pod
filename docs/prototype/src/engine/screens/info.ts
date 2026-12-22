/**
 * screens/info.ts
 * 由 legacy/index.html 拆分：原行 3866-3877
 */
import { $, esc, fmtHz, mmss } from '@/engine/core/dom';
import { isSpoken } from '@/engine/core/music-model';
import { inLibrary4 } from '@/engine/core/scan';
import { byId } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { current, scene } from '@/engine/state/store';
import { button4 } from '@/engine/ui/extensions';
import { cover } from '@/engine/ui/kit';
import { listAction } from '@/engine/ui/rows';
import { topbar } from '@/engine/ui/screen-chrome';

export function pageInfo(){
  const t=byId.get(scene().track)||current();
  const info=[['专辑',t.album],['时长',mmss(t.len)],['格式',t.format],['采样率',fmtHz(t.rate)],['位深',t.format==='MP3'?'—':t.bits?t.bits+' bit':'未标注'],['声道',t.channels===2?'立体声':t.channels===1?'单声道':t.channels||'未标注'],['专辑歌手',t.albumArtist],['流派',t.genre],['发行年份',t.year],['作曲家',t.composer],['单曲增益',t.rgTrack!=null?t.rgTrack+' dB':''],['专辑增益',t.rgAlbum!=null?t.rgAlbum+' dB':''],['文件',t.path]];
  return `${topbar('歌曲信息')}<div class="scroll fullList" data-touch="scroll">
    <div class="albumHeader">${cover(t)}<div><h3>${esc(t.title)}</h3><div>${esc(t.artist)}</div></div></div>
    ${isSpoken(t)?'':`<div class="infoNav5"><button data-act="album:${t.id}">${icon('disc',18)}专辑</button><button data-act="artist:${t.id}">${icon('artist',18)}歌手</button>${t.path?`<button data-act="findFolder4:${t.id}">${icon('folder',18)}文件夹</button>`:''}</div>${listAction('media5:'+t.id,'封面与歌词','lyrics','')}`}
    ${info.filter(([k,v])=>v).map(([k,v])=>`<div class="pair"><span>${k}</span><b>${esc(v)}</b></div>`).join('')}
    <p class="fine">${t.sample?'离线样章，原创文字与本机合成旁白。':t.demo?'演示曲目。封面、音源参数和同步文字用于预览，声音为原创合成试听。':'来自本次导入，仅在此页面处理。'}</p>
    ${!isSpoken(t)&&inLibrary4(t)?button4('deleteSong4:'+t.id,'移出曲库','minusCircle'):''}
    </div>`
}

