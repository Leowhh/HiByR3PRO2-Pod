# LYRA OS 官网

[打开首页](index.html)。已生成完整资源时，可直接打开本地文件或用静态服务预览。

```sh
# 在仓库根目录执行
python3 -m http.server 8274 --bind 127.0.0.1 --directory website
```

访问 [本地官网](http://127.0.0.1:8274/)。页面使用相对路径，可以放在域名根目录或子目录。固件校验使用 Web Crypto，正式部署请用 HTTPS。

## 从源码准备站点

只需 Node.js 20，无需安装其他依赖。完整固件属于本机构建产物，未随 Git 分发。按 [releases.js](releases.js) 的 source 路径放好对应 UPT 后执行以下命令。

```sh
node website/prepare.mjs
```

每个 UPT 都要与清单里的字节数和 SHA-256 一致才会复制到 `bundle/`。全部成功后才写入可用清单。缺少该清单时，下载按钮不可用，功能介绍和指南仍可阅读。重新构建不会更新播放器或写入设备。

静态部署只需 `index.html`、`site.css`、`site.js`、`releases.js`、`assets/` 和本次构建的 `bundle/` 文件。请勿公开整个仓库、设备备份或开发输出目录。发布前确认固件和图片的分发许可，并核对托管服务的单文件上限能否容纳清单中最大的固件。两个下载文件使用不同名称，页面会提示使用者上卡时改名。

## 新增机型或更新包

1. 在 [releases.js](releases.js) 增加独立机型记录，写明机型、版本、适用范围、显示名称、唯一下载文件名、源文件位置、长度及 SHA-256。
2. 在 [index.html](index.html) 添加带唯一 ID 的指南模板，填入该机型经验证的安装、注意事项和原厂还原步骤，绑定到机型记录的 `guide`。保留导航锚点以及 `data-package`、`data-stock-version` 和 `data-check` 入口。若机型的安装前提或打包方式不同，同步调整 [site.js](site.js) 的下载提示。
3. 重新准备站点，检查每个选择项对应的两份包。测试正确文件通过、交叉选择文件失败、切换机型时旧校验结果被清空。下载确认和客户端校验用于避免误刷，静态文件本身可以直接访问。

## 内容与素材

- r147 测试版只适用于已经核实可以升级、原厂版本为 1.6 的海贝 R3 Pro Ⅱ 测试机。适配范围见[显示记录](../docs/hardware/display-r147.md)和[设备指南](../docs/guides/device.md)。原厂机首次安装尚未验证，原厂还原仅做过离线演练。
- 海贝[固件说明](https://guide.hiby.com/docs/products/audio_player/hiby_r3proii/firmware/)描述了本地升级方式。[中文手册](https://guide.hiby.com/docs/products/audio_player/hiby_r3proii/guide/)和[英文手册](https://guide.hiby.com/en/docs/products/audio_player/hiby_r3proii/guide/)对强制升级按键的描述不同，故页面提示先核对设备入口。
- 官网以图文介绍系统。标志和字标沿用设备的开机画面，黑胶封面来自项目 r146 资源 0、3、5。首屏播放器为示意图，风景按钮只切换配图。主屏、调音与最近应用配图来自项目画面。
- 以下四份素材用内置 imagegen 工具生成，转码为 WebP。以下为生成提示词。

### assets/sunset.webp

```text
Use case: stylized-concept. Create one exceptional cinematic fine art panoramic landscape print for the full bleed background of a high end portable audio website. Very wide 2.1:1 aspect ratio landscape. A glowing apricot sunset across a boundless mountain valley, shot on fine grain analog film with a long telephoto lens, minimalist, refined, dreamlike, hauntingly beautiful, restrained realism of a Japanese landscape photograph. Many overlapping layers of misty atmospheric ridgelines, wisps of fog and delicate pine texture in the foreground fading into light, like contemporary Chinese ink landscapes. Bottom edge is a near black warm espresso pine covered ridge, rising a little on left and more on far right, the next layers are dark wine red brown through rust, burnt orange, soft coral red and peach pink. Deeply saturated orange light pouring through mountain mist on right. Color gradient to luminous creamy warm ivory sky across the top. Large near-white round hazy sun centered at 77% from left and 46% from top. Very subtle fine clouds mainly on the right. Strict composition: entire left half from top to 68% height is clean nearly blank pale ivory tinted apricot open sky for separate typography later, NO other subjects. The peaks begin low and trail off into mist. All dark mountains confined to bottom quarter of frame except at far right edge where they can rise to mid-height. Lower edge dark all the way across. Breathtaking depth, sublime scale, visibly grainy texture, sophisticated limited color palette, bold graphic shapes. No text, no letters or numbers, no border, no logo, no human, no device, no buildings, no birds, no water, no illustration outlines, no interface. Image only edge to edge.
```

### assets/ocean.webp

```text
Use case: stylized-concept. A wide panoramic cinematic fine art seascape print for the full bleed background of a luxury portable audio website. 2.1:1 ratio, wide, edge-to-edge. Long lens 35mm film landscape photography of the deep blue North Pacific at dawn. A few sculptural ocean waves, rolling dark indigo swells with soft white foam and a fine spray catching silver-blue light; curving crest of a wave at far right. Wide calm sky with a subtle layer of soft mist. Bold natural palette of deep cobalt blue, rich indigo shadows and pale cool periwinkle to light glacier blue luminous sky, elegant and minimalist. Sophisticated grainy Japanese album cover aesthetic. Strict composition: keep top 68% of the entire image very empty, calm pale icy blue sky serving as negative space for copy to be added later. Sea starts very low, only in bottom third, waves rise higher ONLY on right edge. Bottom edge is very dark all the way across. Far away a pale full moon in the sky on the right. Ethereal, tranquil. No land, no birds, no buildings or boats. Absolutely no lettering, no people, no logo, no music player, no border, no UI.
```

### assets/forest.webp

```text
Use case: photorealistic-natural. A very wide panoramic landscape fine art print, 2.1:1 ratio. A beautiful misty evergreen forest in Japan, cinematic 35mm analogue landscape photography, quiet, poetically detailed. Gently undulating overlapping layers of pine covered hills in various shades of spruce and jade green fading into soft milky morning mist. Wisps of luminous fog rolling in between the trees. Tall sharp black-green pine silhouettes on the very far right edge only. The bottom edge is a dark near-black forest ridge all the way across. An understated Japanese minimalist music album cover aesthetic, film grain and atmospheric perspective, rich depth. Luminous pale sage sky above. Strict composition for negative space: whole top 68% of the frame is empty pale sage ivory sky, uninterrupted and almost blank, very low horizon. The trees rise higher ONLY along the far right edge. Exclusively greens, warm yellowish ivory and near-black deep dark green. Image only edge to edge. No sun, no lettering, no frame, no figures, no objects, no graphics, no buildings or roads.
```

### assets/player.webp

```text
Use case: product-mockup. A photorealistic premium studio product image isolated on a transparent background with alpha. Exactly one compact high-end portable lossless digital audio player like the HiBy R3 Pro II, floating in mid-air. Matte graphite dark titanium milled aluminum body, front is entirely smooth black glass on top of a thin metallic rim. A SHORT and chunky solid rectangular music player with subtly rounded corners (height 1.47x width, thickness 25% of width). Big seamless flat unlit plain black screen, ENTIRE display is empty pure pitch black so I can add screen artwork later. Slim even bezels. Product in portrait orientation floating at a dynamic clockwise tilt of 11 degrees, top leaning right. Camera looks mostly straight at front glass from slightly to the right so right side is visible, very mild perspective, product almost fills frame, entire device visible including all corners. The visible right side is premium dark grey gunmetal anodized aluminum with beautiful detailed CNC machining, slim glints of warm silver edge highlights, small round flush power button near top with a tiny orange lit indicator line then three tactile slim music transport buttons down the right edge in a vertical row, tiny laser engraved "PRO" near bottom on side. NO knobs, NO crown. No camera, no notches, no controls or branding anywhere on front. No wires. Premium industrial design, masterful realistic material rendering, subtle brushed texture, physically accurate reflections, luxury Japanese hifi catalog shot, warm cream and amber rim lighting from upper right, pale studio strip lights reflected in edges. Do not cast any shadow outside of object. No other objects, no lettering on the glass, no background, no floor, no tabletop, transparent PNG.
```
