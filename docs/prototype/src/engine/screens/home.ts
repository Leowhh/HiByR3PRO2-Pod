/**
 * screens/home.ts
 * 由 legacy/index.html 拆分：原行 5294-5298
 */
import { screen } from '@/engine/core/dom';
import { lake } from '@/engine/data/home';
import { displayClock4 } from '@/engine/data/timezones';

export function calendarText(){
 const d=displayClock4();return (d.getMonth()+1)+' 月 '+d.getDate()+' 日　星期'+'日一二三四五六'[d.getDay()]
}

screen.style.setProperty('--lake','url('+lake+')');

