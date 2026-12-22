/**
 * 启动冒烟测试：在 jsdom 中挂载机身结构，再用 Vite 的 SSR 加载器执行真实引擎。
 *
 * 用途：捕捉拆分模块后才会出现的循环依赖 / TDZ / 缺失导入等运行时错误。
 * 运行：npm run smoke
 */
import fs from 'node:fs';
import assert from 'node:assert/strict';
import path from 'node:path';
import { createServer } from 'vite';
import { JSDOM } from 'jsdom';

const root = path.resolve(import.meta.dirname, '..');
const legacy = fs.readFileSync(path.join(root, 'legacy/index.html'), 'utf8').split('\n');
const markup = legacy.slice(2246, 2316).join('\n');

const dom = new JSDOM(`<!doctype html><html><head></head><body>${markup}</body></html>`, {
  url: 'http://localhost/',
  pretendToBeVisual: true,
});
const { window } = dom;

for (const key of Object.getOwnPropertyNames(window)) {
  if (key in globalThis) continue;
  try {
    globalThis[key] = window[key];
  } catch {}
}
globalThis.window = window;
globalThis.document = window.document;
globalThis.navigator = window.navigator;
globalThis.location = window.location;
globalThis.localStorage = window.localStorage;
globalThis.getComputedStyle = window.getComputedStyle.bind(window);
// SSR uses Node's performance.now(), while jsdom starts its frame clock at
// window creation. Keep elapsed time consistent for non-reduced animations.
const frameOffset = window.performance.timeOrigin - performance.timeOrigin;
globalThis.requestAnimationFrame = callback => window.requestAnimationFrame(time => callback(time + frameOffset));

const gestures = process.argv.includes('--gestures');
let reduceMotion = gestures;
window.matchMedia = (query) => ({ get matches() { return reduceMotion && query.includes('prefers-reduced-motion'); }, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = window.matchMedia;
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.ResizeObserver = globalThis.ResizeObserver;

window.HTMLMediaElement.prototype.load = () => {};
window.HTMLMediaElement.prototype.play = () => Promise.resolve();
window.HTMLMediaElement.prototype.pause = () => {};

const fakeContext = new Proxy(
  {},
  {
    get: (_, prop) => {
      if (prop === 'canvas') return null;
      if (prop === 'measureText') return () => ({ width: 10 });
      if (prop === 'createLinearGradient' || prop === 'createRadialGradient') return () => ({ addColorStop() {} });
      if (prop === 'getImageData') return () => ({ data: new Uint8ClampedArray(4) });
      return () => {};
    },
    set: () => true,
  }
);
window.HTMLCanvasElement.prototype.getContext = () => fakeContext;
window.HTMLCanvasElement.prototype.toDataURL = () => 'data:image/jpeg;base64,';

window.Element.prototype.animate = function () {
  const animation = {
    cancel() {},
    finish() {},
    play() {},
    pause() {},
    addEventListener() {},
    removeEventListener() {},
    set onfinish(fn) {
      if (fn) setTimeout(fn, 0);
    },
    get onfinish() {
      return null;
    },
    finished: Promise.resolve(),
  };
  return animation;
};
window.Element.prototype.scrollTo = function () {};
window.Element.prototype.getAnimations = function () { return []; };
window.Element.prototype.scrollIntoView = function () {};
window.URL.createObjectURL = () => 'blob:mock';
window.URL.revokeObjectURL = () => {};

const errors = [];
window.addEventListener('error', (e) => errors.push(e.error || e.message));
window.addEventListener('unhandledrejection', (e) => errors.push(e.reason));

const server = await createServer({
  root,
  logLevel: 'silent',
  appType: 'custom',
  server: { middlewareMode: true },
  optimizeDeps: { noDiscovery: true },
});

try {
  const engine = await server.ssrLoadModule('/src/engine/index.ts');
  engine.bootEngine();
  await new Promise((r) => setTimeout(r, 400));
  const pages = document.querySelector('#pages');
  const home = pages?.querySelector('.page, section');
  console.log('boot ok:', Boolean(pages), 'pages children:', pages?.children.length || 0);
  console.log('home screen node:', homepageSummary(pages));
  console.log('status text:', document.querySelector('#status')?.textContent.trim().slice(0, 40) || '(empty)');
  if (gestures) await testGestures();
  console.log('errors:', errors.length);
  for (const e of errors.slice(0, 5)) console.log(String(e?.stack || e).split('\n').slice(0, 6).join('\n'));
  if (!pages?.children.length || errors.length) process.exitCode = 1;
} catch (error) {
  console.error('BOOT FAILED\n' + String(error?.stack || error));
  process.exitCode = 1;
} finally {
  await server.close();
  process.exit(process.exitCode || 0);
}

function homepageSummary(pages) {
  const first = pages?.firstElementChild;
  if (!first) return '(none)';
  return `${first.className} | icons=${first.querySelectorAll('[data-act^="launch:"]').length} | text=${(first.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 60)}`;
}

// 用真实的引擎事件仲裁，jsdom 只补齐屏幕几何和指针捕获。减弱动态效果时
// 直接断言松手终点，无需依赖动画帧率。运行 node scripts/smoke.mjs --gestures。
async function testGestures() {
  const get = (selector) => document.querySelector(selector);
  const screen = get('#screen');
  screen.getBoundingClientRect = () => ({ left: 0, top: 0, width: 320, height: 480 });
  screen.hasPointerCapture = () => false;
  screen.setPointerCapture = () => {};
  const point = (target, type, x, y) => target.dispatchEvent(new window.PointerEvent('pointer' + type, {
    pointerId: 1, isPrimary: true, clientX: x, clientY: y, bubbles: true, button: 0,
  }));
  const edge = () => point(get('#grip'), 'down', 160, 473);
  const move = (x,y) => point(screen, 'move', x, y);
  const release = (x,y) => point(screen, 'up', x, y);
  const hold = () => new Promise(resolve => setTimeout(resolve, 170));
  const cards = () => document.querySelectorAll('#switcher .swCard').length;
  const cardBox = selector => {
    const transform = get(selector).style.transform;
    const [, x, scale] = transform.match(/translate3d\(([.\d-]+)px,.*scale\(([.\d]+)\)/);
    return { left: Number(x), width: 320 * Number(scale) };
  };
  const centerOffset = () => {
    const { left, width } = cardBox('.swCard.on');
    return left + width / 2 - 160;
  };
  const cardGap = () => cardBox('.swCard.on').left - cardBox('.swCard:not(.on)').left;
  const centered = message => assert.ok(Math.abs(centerOffset()) < 0.01, message);
  const jump = id => get('[data-page="'+id+'"]').click();
  get('#startup')?.click();
  const homeScale = () => Number(get('#pages .homeContent').style.scale || 1);
  edge(); move(160, 443);
  const shortPull = homeScale();
  assert.ok(shortPull < 1 && shortPull > .97, '无后台时短拉仅轻微收缩');
  move(160, 320); await hold();
  const heldScale = homeScale();
  assert.ok(heldScale < shortPull && heldScale > .935 && !get('#switcher'));
  move(160, 91);
  assert.ok(homeScale() > .935 && homeScale() < heldScale, '深拉时缩放趋缓');
  move(160, 443);
  assert.equal(homeScale(), shortPull, '下拉沿原比例复原');
  point(screen, 'cancel', 160, 443);
  assert.equal(homeScale(), 1, '取消后恢复，无残留变换');
  assert.ok(!get('#switcher') && !get('#pages .appsPage'));
  jump('settings');
  jump('library');
  get('#pages .libraryList').scrollTop = 125;
  const music = '.swCard[data-act="switchPick:music"]';
  const settings = '.swCard[data-act="switchPick:settings"]';
  const grip = get('#grip');
  const barAlpha = selector => get(selector + ' .swFrame > .swGrip').style.getPropertyValue('--grip-alpha');
  const parallel = () => {
    const a = cardBox(music), b = cardBox(settings);
    assert.equal(a.width, b.width, '跟手时预览等大');
    assert.ok(Math.abs(Math.abs(a.left - b.left) - b.width - 12) < .01, '预览并排留缝');
    assert.equal(get(music + ' .swLabel').style.opacity, '0', '松手前隐藏标题');
  };
  const previewOnly = () => {
    assert.ok(get('#switcher').inert && !get('#switcher.shown'), '按住期间只能预览');
    assert.equal(barAlpha('.swCard.on'), '1', '停稳后横条仍跟着手中的窗口');
    assert.equal(get('#grip'), grip, '底边触摸区保持原节点');
    parallel();
  };
  edge(); move(160, 373);
  parallel();
  assert.equal(grip.style.getPropertyValue('--desktop-grip'), '0', '上拉时屏幕底边不留第二条');
  assert.equal(barAlpha(music), '1');
  assert.equal(barAlpha(settings), '0', '缩小后邻卡不露出横条');
  assert.equal(get(music + ' .swGrip').getAttribute('aria-hidden'), 'true');
  assert.equal(cardBox(music).width, 220);
  move(160, 198); await hold();
  assert.ok(!get('#switcher.shown'), '深拉停留不强制展开卡组');
  const small = cardBox(music);
  assert.ok(small.width > 82 && small.width < 98);
  assert.equal(get(settings).style.opacity, '0', '深拉时相邻预览淡出');
  move(84, 198);
  assert.ok(Math.abs(cardBox(music).left - small.left + 76) < .01);
  move(236, 198);
  assert.ok(Math.abs(cardBox(music).left - small.left - 76) < .01);
  move(160, 373);
  parallel();
  assert.equal(cardBox(music).width, 220, '向下反拉可恢复相同尺寸');
  move(160, 471); release(160, 471);
  assert.ok(get('#pages .libraryList') && !get('#switcher'), '拉回原应用');
  edge(); move(90, 472);
  assert.ok(cardBox(music).left < 0 && cardBox(music).left > -70, '没有右邻时横拖有阻力');
  release(90, 472);
  assert.equal(get('#pages .libraryList').scrollTop, 125);
  edge(); move(160, 365); await hold();
  previewOnly();
  move(160, 190);
  assert.ok(!get('#switcher.shown') && cardBox(music).width < 98, '停顿后仍能继续缩小');
  point(screen, 'cancel', 160, 190);
  assert.ok(!get('#switcher') && get('#pages .libraryList'), '深拉取消仍回原应用');
  edge(); move(160, 420); await hold();
  previewOnly();
  point(screen, 'cancel', 160, 420);
  assert.ok(!get('#switcher') && get('#pages .libraryList'), '停稳后系统取消不提交');
  edge(); move(160, 310); await hold();
  previewOnly();
  move(22, 310); previewOnly(); release(22, 310);
  assert.ok(get('#switcher.shown .swCard.on .libraryList'), '保持按下左拖，松手才选中原应用');
  get('.swCard.on').click();
  edge(); move(160, 310); await hold();
  previewOnly();
  release(160, 310);
  assert.ok(get('#switcher.shown') && !get('#switcher').inert);
  assert.equal(barAlpha(music), '0', '松手进入堆叠后隐藏窗口横条');
  assert.equal(barAlpha(settings), '0');
  assert.equal(cards(), 2);
  assert.ok(get('.swCard.on .settingsPage'));
  centered('从音乐进入后台，左邻的设置卡居中');
  assert.equal(cardBox('.swCard:not(.on)').left, 240, '音乐卡留在右侧');
  point(get('.swCard.on'), 'down', 160, 310); move(22, 310); release(22, 310);
  assert.ok(get('.swCard.on .libraryList'), '展开后左拖可切回原应用');
  const openingGap = cardGap();
  point(get('.swCard.on'), 'down', 94, 212); move(232, 212); release(232, 212);
  assert.ok(get('.swCard.on .settingsPage'));
  point(get('.swCard.on'), 'down', 94, 212); move(214, 212);
  const overscroll = centerOffset();
  assert.ok(overscroll > 0 && overscroll < 120, '最左卡继续右拖时有阻尼');
  release(214, 212);
  centered('最左卡松手回中');
  point(get('.swCard.on'), 'down', 170, 297); move(170, 130);
  point(screen, 'cancel', 170, 130);
  assert.equal(cards(), 2, '系统打断不可误删');
  point(get('.swCard.on'), 'down', 261, 212); move(15, 212);
  assert.ok(get('.swCard.on .libraryList'));
  assert.ok(centerOffset() < 0, '从旧卡连续左拖越界时保持跟手');
  release(15, 212);
  centered('最右卡松手回中');
  point(get('.swCard.on'), 'down', 226, 212); move(106, 212);
  assert.ok(Math.abs(centerOffset() + overscroll) < 0.01, '两端等距离拖动的偏移应对称');
  assert.ok(Math.abs(cardGap() - openingGap) < 0.01, '越界时保持卡片间距');
  point(screen, 'cancel', 106, 212);
  centered('取消越界拖动后回中');
  point(get('.swCard.on'), 'down', 115, 212); move(270, 212); release(270, 212);
  get('.swCard.on').click();
  assert.ok(get('#pages .settingsPage'));
  edge(); move(292, 472);
  parallel();
  assert.ok(cardBox(music).width > 315, '底边快切保持近全屏');
  assert.equal(barAlpha(music), '1', '快切时相邻应用带着自己的横条滑入');
  assert.equal(barAlpha(settings), '1');
  release(292, 472);
  assert.equal(grip.style.getPropertyValue('--desktop-grip'), '');
  assert.ok(!get('.swGrip'), '快切完成后只留全屏横条');
  assert.equal(get('#pages .libraryList').scrollTop, 125);
  edge(); move(30, 472); release(30, 472);
  assert.ok(get('#pages .settingsPage'));
  edge(); move(160, 340); await hold(); move(160, 467); release(160, 467);
  assert.equal(cards(), 0, '下拉撤销');
  assert.ok(get('#pages .settingsPage'));
  edge(); move(160, 306); release(160, 306);
  assert.ok(get('#pages .homePage'));
  get('#pages [data-act="launch:music"]').click();
  assert.equal(get('#pages .libraryList').scrollTop, 125, '重开桌面图标恢复上次列表位置');
  edge(); move(292, 472); release(292, 472);
  assert.ok(get('#pages .settingsPage'));
  edge(); move(160, 306); release(160, 306);
  assert.ok(get('#pages .homePage'));
  edge(); move(160, 440);
  assert.equal(homeScale(), 1, '有后台时仍拉入最近卡片');
  const sliver = cardBox(settings);
  assert.ok(sliver.left < 0 && sliver.left + sliver.width > 0 && sliver.left + sliver.width < 100, '快切后回主屏，短拉从左边缘露出最后使用的应用');
  move(160, 470); release(160, 470);
  assert.ok(!get('#switcher') && get('#pages .homePage'), '主屏短拉撤回后没有残留');
  edge(); move(160, 306); await hold(); previewOnly();
  assert.ok(cardBox(settings).width < sliver.width && cardBox(settings).left > 0, '从主屏继续上拉时预览右移并缩小');
  release(160, 306);
  centered('从主屏进入多卡时直接居中');
  assert.ok(get('.swCard.on .settingsPage'), '主屏进入仍聚焦最近使用的应用');
  point(get('.swCard.on'), 'down', 221, 212); move(144, 212); release(144, 212);
  centered('从主屏进入后继续左滑，松手回中');
  for (const remaining of [1, 0]) {
    point(get('.swCard.on'), 'down', 171, 340); move(170, 112); release(170, 112);
    assert.equal(cards(), remaining);
    if (remaining === 1) centered('仅剩一张时左右等距');
  }
  edge(); move(160, 310); await hold();
  assert.ok(homeScale() < .96 && !get('#switcher'), '清空后上拉只缩放桌面');
  release(160, 310);
  assert.equal(homeScale(), 1);
  assert.equal(cards(), 0, '最后一张不能被重新记入');
  assert.ok(get('#pages .homePage') && !get('#pages').inert);
  // 单独模拟开启动画进行到 35% 时立刻上滑，检查图层交接和接管首帧。
  const proto = window.Element.prototype;
  const { animate, getBoundingClientRect } = proto;
  const frames = new Map();
  proto.getBoundingClientRect = function () {
    if (this.matches('.homePage')) return screen.getBoundingClientRect();
    if (this.matches('.homeIcon .glyph')) return { left: 45, top: 188, width: 80, height: 80 };
    return getBoundingClientRect.call(this);
  };
  proto.animate = function (keyframes, options) {
    frames.set(this, keyframes);
    const tween = animate.call(this, keyframes, options);
    tween.effect = { getComputedTiming: () => ({ progress: .35 }) };
    return tween;
  };
  try {
    reduceMotion = false;
    const icon = get('#pages [data-act="launch:music"]');
    icon.style.opacity = '1';
    icon.click();
    const face = frames.get(get('#pages > .swFace'));
    const app = frames.get(get('#pages > .libraryPage'));
    assert.ok(face.length && face.length === app.length);
    face.forEach((frame, i) => {
      assert.equal(frame.offset, app[i].offset);
      assert.equal(frame.transform, app[i].transform);
      assert.ok(frame.opacity === 1 || app[i].opacity === 1, '图标和页面不能同时淡出露出桌面');
    });
    edge(); move(160, 467);
    const caught = cardBox(music);
    assert.ok(Math.abs(caught.width - (80 + .35 * (320 - 80))) < 7, '中途上滑从当前窗口大小接管');
    assert.ok(Math.abs(caught.left + caught.width / 2 - (85 + .35 * (160 - 85))) < 1);
  } finally {
    reduceMotion = true;
    proto.animate = animate;
    proto.getBoundingClientRect = getBoundingClientRect;
    point(screen, 'cancel', 160, 467);
  }
  assert.ok(!get('#switcher') && get('#pages .libraryPage'));
  // 上一个用例的模拟动画在下一轮事件循环清理旧桌面和图标。
  await new Promise(resolve => setTimeout(resolve, 0));
  const escape = () => screen.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  const action = name => get('#pages [data-act="' + name + '"]').click();
  const atRoot = id => {
    const page = get('#pages > .' + id + 'Page');
    assert.ok(page && !page.querySelector('[data-act="back"]'), id + ' 首屏没有返回按钮');
    point(page, 'down', 4, 52); move(185, 52);
    assert.equal(get('#pages').childElementCount, 1, '首屏侧滑不生成桌面预览');
    release(185, 52); escape();
    assert.equal(get('#pages').lastElementChild, page, '连续返回停在首屏');
  };
  atRoot('library');
  action('favorites');
  assert.ok(get('#pages .favoritesPage [data-act="back"]'));
  point(get('#pages .favoritesPage'), 'down', 5, 52); move(184, 52);
  assert.ok(get('#pages .libraryPage.under'), '子页侧滑显示应用首屏');
  release(184, 52); atRoot('library');
  action('now'); action('back'); atRoot('library');
  jump('now'); atRoot('now');
  jump('home');
  point(get('#pages .homePage'), 'down', 150, 300); move(150, 160); release(150, 160);
  assert.ok(get('#pages .appsPage [data-act="back"]'), '全部应用仍可返回桌面');
  action('launch:clock'); atRoot('clock');
  action('sleep'); escape(); atRoot('clock');
  edge(); move(160, 306); release(160, 306);
  assert.ok(get('#pages .homePage'), '首屏仍可从底边上滑回桌面');
  jump('library'); action('tab:albums'); action('flow');
  const front = () => get('#pages .recordCard[aria-current="true"]');
  const label = button => button.getAttribute('aria-label');
  const album = label(front());
  const miniTitle = () => get('#pages .mini .trackGo strong').textContent;
  const playingBefore = miniTitle();
  const covers = () => [...document.querySelectorAll('#pages .recordCard')];
  const offset = (step) => get(`#pages .recordCard[data-offset="${+front().dataset.offset + step}"]`);
  const yaw = card => Number(card.querySelector('.flowCase').style.transform.match(/rotateY\(([-.\d]+)deg\)/)[1]);
  assert.equal(covers().length, 7, '中间一张，两侧各三张');
  assert.ok(covers().every(card => card.querySelector('.flowSpine') &&
    card.querySelectorAll('.flowCase > .sleeve').length === 2), '每张封套保留唱片脊和独立倒影');
  assert.equal(yaw(front()), 0, '停稳时正面朝前');
  assert.ok(yaw(offset(-1)) > 0 && yaw(offset(-1)) === -yaw(offset(1)), '两边朝向相反');
  assert.equal(yaw(offset(1)), yaw(offset(3)), '同侧平行陈列');
  const adjacent = label(offset(1));
  offset(1).click(); assert.equal(label(front()), adjacent, '点侧面封套居中');
  offset(-1).click(); assert.equal(label(front()), album);
  action('flownext'); assert.notEqual(label(front()), album);
  action('flowprev'); assert.equal(label(front()), album);
  const outgoing = front(), incoming = offset(1);
  point(get('#pages .flipArea'), 'down', 221, 138); move(173, 138);
  assert.ok(yaw(outgoing)>0 && yaw(outgoing) === -yaw(incoming), '滑到一半，两张同步转动');
  assert.equal(covers().length, 8, '经过中点时左右边缘的封套同时可见');
  move(132, 138);
  assert.equal(label(front()), adjacent, '拖动一张途中就刷新专辑名');
  assert.ok(!get('.flowLetter4'), '普通翻页不挡封面');
  move(24, 138);
  assert.equal(get('.flowLetter4').textContent, Array.from(label(front()))[0].toUpperCase(), '快速掠过多张浮现首字');
  point(screen, 'cancel', 24, 138);
  assert.ok(!get('.flowLetter4'), '取消时清除首字');
  assert.equal(label(front()), album, '手势取消时回到起始位置');
  const gauge=get('[data-flowbar]');
  const scrub=value=>{
    gauge.value=String(value);
    gauge.dispatchEvent(new window.Event('input',{bubbles:true}));
  };
  const checkHint=()=>{
    const title=get('.flowName strong').textContent;
    assert.equal(label(front()),title);
    assert.equal(get('.flowLetter4')?.textContent,Array.from(title)[0].toUpperCase(),'提示跟随当前可见的专辑标题');
  };
  const albumIndex=+gauge.value;
  scrub(0);checkHint();
  const afterFirst=label(offset(1));
  reduceMotion=false;
  try {
    point(gauge,'down',55,331); checkHint();
    const first=front(),second=offset(1);
    scrub(.25);
    assert.ok(yaw(first)>0 && yaw(first)<yaw(offset(-1)),'滑块移动不足一格也带动封套旋转');
    scrub(.5);
    assert.equal(yaw(first),-yaw(second));
    assert.equal(+gauge.value,.5,'换标题时滑块不能被强制取整');
    scrub(1); checkHint();
    scrub(2); checkHint();
    await new Promise(resolve=>setTimeout(resolve,430));
    checkHint();
    scrub(+gauge.max); checkHint();
    scrub(1.24); checkHint();
    release(78,331);
    assert.equal(+gauge.value,1,'松手吸附到最近的专辑');
    await new Promise(resolve=>setTimeout(resolve,450));
    assert.equal(yaw(front()),0);
    assert.equal(label(front()),afterFirst);
    assert.ok(!get('.flowLetter4'),'松手后提示自动消失');
    point(gauge,'down',78,331);scrub(0);checkHint();
    point(screen,'cancel',55,331);
  } finally { reduceMotion=true }
  assert.equal(+gauge.value,1,'取消滑块拖动时回到原始位置');
  assert.ok(!get('.flowLetter4'));
  assert.equal(gauge.step,'1');
  scrub(albumIndex);checkHint();
  assert.equal(label(front()),album);
  front().click(); assert.equal(get('#pages .albumHeader h3').textContent, album);
  action('back'); assert.equal(label(front()), album);
  reduceMotion = false;
  try {
    action('flownext');
    point(get('#pages .flipArea'), 'down', 150, 138);
    const pose = front().style.transform;
    await hold();
    assert.equal(front().style.transform, pose, '按住立刻截停滑动');
  } finally {
    reduceMotion = true;
    release(150, 138);
  }
  assert.equal(label(front()), album, '截停后松手不误触');
  action('flowDraw');
  const picks = () => [...document.querySelectorAll('#pages [data-act^="flowInspect:"]')].map(label);
  const firstDraw = picks();
  assert.equal(new Set(firstDraw).size, 3, '抽出三张不同的专辑');
  action('flowSwap:1');
  const nextDraw = picks();
  assert.ok(!firstDraw.includes(nextDraw[1]));
  assert.deepEqual(nextDraw, [firstDraw[0], nextDraw[1], firstDraw[2]], '只换所选专辑');
  action('flowInspect:0'); assert.equal(get('#pages .albumHeader h3').textContent, nextDraw[0]);
  action('back'); assert.deepEqual(picks(), nextDraw);
  assert.equal(miniTitle(), playingBefore, '试听前保持原曲');
  action('back'); assert.equal(label(front()), album);
  console.log('shelf ok: browse, cancel, inspect, catch, draw, swap, return');
  console.log('gestures ok: parallel previews, deep lift, hold, pan, centering, overscroll, pointercancel, restore, quick switch, reverse, home, dismiss, launch handoff, app root');
}
