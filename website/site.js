'use strict';
const $ = sel => document.querySelector(sel);
const all = sel => [...document.querySelectorAll(sel)];
const mast = $('.mast');
const menu = $('#menu');
const confirmDialog = $('#confirm');
const save = $('#save');
const ack = $('#ack');
let player;

function expandMenu(expanded) {
  mast.classList.toggle('expanded', expanded);
  menu.setAttribute('aria-expanded', expanded);
  menu.setAttribute('aria-label', expanded ? '收起导航' : '展开导航');
}
menu.onclick = () => expandMenu(!mast.classList.contains('expanded'));
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) expandMenu(false);
});
document.addEventListener('keydown', event => {
  if (event.key !== 'Escape') return;
  if (mast.classList.contains('expanded')) menu.focus();
  expandMenu(false);
});

const sections = ['#overview', '#features', '#download', '#install', '#notes', '#restore'];
const navLinks = all('nav a, .download-link');
function highlightSection() {
  mast.classList.toggle('scrolled', scrollY > 12);
  const reachedBottom = scrollY + innerHeight >= document.documentElement.scrollHeight - 2;
  const line = mast.offsetHeight + Math.min(150, innerHeight * .23);
  const current = reachedBottom ? sections.at(-1) :
    sections.findLast(hash => $(hash)?.getBoundingClientRect().top <= line) || sections[0];
  for (const link of navLinks) {
    if (link.hash === current) link.setAttribute('aria-current', 'location');
    else link.removeAttribute('aria-current');
  }
}
window.addEventListener('scroll', highlightSection, { passive: true });
window.addEventListener('resize', highlightSection);

const scenes = [
  { title: 'Afterglow', name: '暮光湖', file: 'afterglow' },
  { title: 'Tidepool', name: '潮汐', file: 'tidepool' },
  { title: 'Moss', name: '松影', file: 'moss' }
];
let scene = 0;
for (const button of all('.scenes [data-step]')) {
  button.onclick = () => {
    scene = (scene + Number(button.dataset.step) + scenes.length) % scenes.length;
    $('.hero').dataset.scene = scene;
    all('.landscape img').forEach((image, i) => image.classList.toggle('active', i === scene));
    all('.sleeves img').forEach((image, i) => {
      const cover = scenes[(scene + i + scenes.length - 1) % scenes.length];
      image.src = './assets/' + cover.file + '.webp';
    });
    $('#song').textContent = scenes[scene].title;
    $('#number').textContent = String(scene + 1).padStart(2, '0');
    $('.meter').style.setProperty('--pos', scene * 100 + '%');
    $('.scene-name').textContent = scenes[scene].name;
  };
}

confirmDialog.querySelector('.close').onclick = () => confirmDialog.close();
confirmDialog.onclick = event => {
  if (event.target !== confirmDialog) return;
  const r = confirmDialog.getBoundingClientRect();
  if (event.clientX < r.left || event.clientX > r.right || event.clientY < r.top || event.clientY > r.bottom) {
    confirmDialog.close();
  }
};

function setPlayer(device) {
  player = device;
  $('#version').textContent = device.version;
  $('#channel').textContent = device.channel;
  $('#compatibility').textContent = device.compatibility;
  $('#summary').textContent = device.summary;
  $('#size').textContent = size(device.system);
  $('#selected').textContent = device.name;
  $('#guides').replaceChildren(document.getElementById(device.guide).content.cloneNode(true));
  $('[data-stock-version]').textContent = device.stock.version;
  all('[data-check]').forEach(box => initVerifier(box, device[box.dataset.check]));
  for (const button of all('[data-package]')) {
    const pkg = device[button.dataset.package];
    button.disabled = !window.verifiedPackages?.includes(pkg.sha256);
    button.title = button.disabled ? '暂未开放下载' : '';
  }
  highlightSection();
}
function size(pkg) { return (pkg.bytes / 1000000).toFixed(1) + ' MB'; }
players.forEach((device, index) => {
  const row = document.createElement('label');
  row.innerHTML = '<svg><use href="#device"/></svg><span><small></small></span><input name="model" type="radio">';
  row.querySelector('small').textContent = device.manufacturer;
  row.querySelector('span').append(device.name);
  const radio = row.querySelector('input');
  radio.value = device.id;
  radio.checked = index === 0;
  radio.onchange = () => setPlayer(device);
  $('#models').append(row);
});

function initVerifier(box, pkg) {
  box.innerHTML = `<details><summary>检查下载文件</summary>
    <small>选择刚下载的文件，看看是否完整。文件只在本机检查，不会上传。</small>
    <label class="local-check">选择文件<input type="file" accept=".upt"></label>
    <output role="status"></output></details>`;
  const report = box.querySelector('output');
  const input = box.querySelector('input');
  input.onchange = async () => {
    const file = input.files[0];
    if (!file) return;
    report.className = '';
    report.textContent = '正在检查…';
    input.disabled = true;
    try {
      if (!crypto.subtle) throw new Error();
      let digest = '';
      if (file.size === pkg.bytes) {
        const buffer = await crypto.subtle.digest('SHA-256', await file.arrayBuffer());
        digest = Array.from(new Uint8Array(buffer), b => b.toString(16).padStart(2, '0')).join('');
      }
      const valid = pkg.sha256 === digest;
      report.classList.toggle('error', !valid);
      report.textContent = valid ? '检查通过，文件完整。' : '文件不匹配，请勿安装。请确认选对了文件，或重新下载。';
    } catch {
      report.className = 'error';
      report.textContent = '无法检查文件，请换个浏览器再试。检查通过前请勿安装。';
    } finally {
      input.value = '';
      input.disabled = false;
    }
  };
}

function confirmPackage(kind) {
  const pkg = player[kind];
  if (!window.verifiedPackages?.includes(pkg.sha256)) return;
  const stock = kind === 'stock';
  $('#confirm-device').textContent = player.name;
  $('#confirm-title').textContent = stock ? '还原海贝原厂 ' + pkg.version : 'LYRA OS ' + player.version + ' · ' + player.channel;
  $('#warning').textContent = stock ?
    '仅适用于原来的海贝系统为 ' + pkg.version + ' 的播放器。还原只在电脑上模拟过，尚未在测试机上验证。' :
    player.compatibility + ' 连接的电脑可以修改播放器里的文件，请只用可信的电脑。';
  $('#accept-text').textContent = stock ? '我已核对型号和原厂版本，了解还原风险。' : '我已核对型号，确认我的测试机可以升级。';
  $('#save span').textContent = (stock ? '下载原厂系统' : '下载 LYRA OS') + ' · ' + size(pkg);
  save.download = pkg.file;
  ack.checked = false;
  ack.onchange = () => {
    save.setAttribute('aria-disabled', !ack.checked);
    if (ack.checked) save.href = './bundle/' + pkg.file;
    else save.removeAttribute('href');
  };
  ack.onchange();
  save.onclick = () => {
    if (!ack.checked) return;
    confirmDialog.close();
    $('[data-check="' + kind + '"] details').open = true;
  };
  confirmDialog.showModal();
}
confirmDialog.querySelector('.text-link').onclick = () => confirmDialog.close();
document.addEventListener('click', event => {
  const button = event.target.closest('[data-package]');
  if (button) confirmPackage(button.dataset.package);
});
setPlayer(players[0]);
if (sections.includes(location.hash)) {
  document.getElementById(location.hash.slice(1))?.scrollIntoView({ behavior: 'instant' });
}
