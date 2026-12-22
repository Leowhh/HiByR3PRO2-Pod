// 每个机型独立绑定安装说明、适用范围与两个固件的固定指纹。
const players = [
  {
    id: 'r3proii',
    name: '海贝 R3 Pro Ⅱ',
    manufacturer: 'HiBy',
    guide: 'r3proii-guide',
    filename: 'r3proii.upt',
    compatibility: '本次更新仅供已确认可以升级的测试机使用，原厂版本须为 1.6。还在用海贝原厂系统？首次安装尚未验证，请勿安装。',
    version: '1.0.0.147',
    channel: '测试版',
    summary: '翻歌单更流畅，沿屏幕底边轻轻一滑，就能切回刚才的应用。',
    system: {
      file: 'LYRA-OS-R3ProII-r147.upt',
      source: 'r3dev/out/display147/single/r3proii.upt',
      bytes: 40073216,
      sha256: '2900935fd2f966c1a7a5aeec3c0d39a167fc4fe9a4bde28cbe38ad37e24dc931'
    },
    stock: {
      version: '1.6',
      file: 'HiBy-R3ProII-stock-1.6.upt',
      source: 'firmware/HiBy_R3PROII_1.6/outer/r3proii.upt',
      bytes: 38508544,
      sha256: '5efce4c9401f480c62d65e26b6f46d88d770f3d050ce0a7a439494ec99cddfc3'
    }
  }
];

if (typeof module !== 'undefined') module.exports = players;
