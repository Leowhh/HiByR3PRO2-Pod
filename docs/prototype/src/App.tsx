import { useEffect, useState } from 'react';

/**
 * 机身外壳。这里只负责静态结构：顶栏、工作台、机身、屏幕、侧键、底座与各个面板容器。
 *
 * 约定：
 * - 组件本身不持有状态，也不随引擎状态重渲染。渲染一次后，内部节点由交互引擎接管。
 * - id / class / data-* 与 legacy/index.html 保持一致，引擎通过 el('id') 和 querySelector 查找。
 * - 需要改屏幕内容时，改 src/engine/screens 或 src/engine/overlays，不要改这里的容器结构。
 */
export function App() {
  const [bootError, setBootError] = useState('');
  useEffect(() => {
    let alive = true;
    // 等 DOM 真正挂载后再加载引擎：引擎在模块顶层查询 #screen 等节点并启动首帧。
    import('@/engine')
      .then((mod) => {
        if (alive) mod.bootEngine();
      })
      .catch((error) => {
        console.error('[engine] 启动失败', error);
        if (alive) setBootError(String(error?.stack || error));
      });
    return () => {
      alive = false;
    };
  }, []);

  return (
    <>
      {bootError ? (
        <pre
          id="bootError"
          role="alert"
          style={{
            position: 'fixed',
            left: 0,
            right: 0,
            bottom: 0,
            maxHeight: '40vh',
            overflow: 'auto',
            margin: 0,
            padding: '12px 16px',
            background: '#2b1b1b',
            color: '#ffb4a8',
            font: '12px/1.5 ui-monospace, SFMono-Regular, Menlo, monospace',
            zIndex: 9999,
            whiteSpace: 'pre-wrap',
          }}
        >
          {bootError}
        </pre>
      ) : null}
      <div id="console">
        <header id="mast">
          <div className="lockup">
            <svg className="sig" viewBox="0 0 34 32" aria-hidden="true">
              <path d="M2 13v6M9.5 7v18M17 2v28M24.5 9v14M32 13v6" stroke="currentColor" strokeLinecap="round" strokeWidth="4" />
            </svg>
            <h1>R3 Pro II</h1>
            <span className="suffix">
              交互原型 <b id="modeTag">r140</b>
            </span>
          </div>
          <div className="extras">
            <button id="panelButton" className="flatBtn" aria-label="设备模拟" aria-controls="boardPanel" aria-expanded="false" title="设备模拟与功能对照">
              <i data-ic="sliders" />
              <span>设备模拟</span>
            </button>
            <button className="flatBtn" id="dialToggle4" aria-pressed="false" title="打开或收起 iPod 模式" aria-label="iPod 模式">
              <i data-ic="disc" />
              <span>iPod 模式</span>
            </button>
            <button className="flatBtn" data-ui="load" title="导入本地音乐" aria-label="导入音乐">
              <i data-ic="import" />
              <span>导入音乐</span>
            </button>
            <button className="flatBtn" data-ui="guide" title="功能导航（?）" aria-label="功能导航与操作指南">
              <i data-ic="compass" />
              <span>功能导航</span>
            </button>
            <span className="hair" />
            <button className="iconBtn" id="full" data-ui="full" title="全屏预览（F）" aria-label="全屏预览">
              <i data-ic="expand" />
            </button>
          </div>
        </header>

        <main id="table" aria-label="R3 Pro II 播放器交互区">
          <button id="boardCurtain" tabIndex={-1} aria-label="关闭设备模拟" hidden />
          <aside id="boardPanel" data-native="1" aria-label="设备模拟与功能对照" hidden />

          <div id="deck">
            <div className="floor" />
            <div className="housing">
              <div id="side" />
              <div className="shell">
                <div className="milled">
                  <div className="edge" />
                </div>
                <div className="bezel">
                  <div className="shine" />
                  <div className="etch">HiBy</div>
                </div>
              </div>
              <div id="screen" role="region" aria-label="播放器触摸屏，320 乘 480">
                <div id="pages" />
                <button id="status" data-act="quick" aria-label="打开快捷控制" />
                <div id="layer" />
                <div id="grip" data-touch="grip" aria-hidden="true">
                  <span />
                </div>
                <div id="volHUD" role="status" />
                <div id="notice" role="status" />
                <div id="bubble" />
                <div id="dim" />
                <button id="saverScreen" data-native="1" aria-label="退出屏保" hidden />
                <div id="blank" />
              </div>
            </div>
          </div>

          <aside id="remote4" aria-label="iPod 模式" data-native="1" hidden>
            <section id="podDisplay4" aria-label="转轮显示屏" />
            <div className="rim4">
              <button data-rim="back" aria-label="返回" title="长按打开播放页">
                <span>MENU</span>
              </button>
              <button data-rim="prev" aria-label="前一首" title="按住快退">
                <i data-ic="prev" />
              </button>
              <button data-rim="center" aria-label="中键" title="确认 · 长按关机" />
              <button data-rim="next" aria-label="后一首" title="按住快进">
                <i data-ic="next" />
              </button>
              <button data-rim="play" aria-label="播放或暂停" title="长按快捷菜单">
                <i data-ic="play" />
                <i data-ic="pause" />
              </button>
            </div>
            <button id="dialMode4" aria-label="转轮操作设置">
              沿圆环转动
            </button>
          </aside>
        </main>

        <footer id="bench">
          <div className="finishes">
            <div id="metals" role="group" aria-label="机身配色" />
            <span id="metalname" />
          </div>
          <nav id="views" aria-label="预览页面" />
          <div id="measure">
            <button className="scaleBtn" data-ui="size" aria-expanded="false" aria-label="预览比例和实物校准">
              <i data-ic="ruler" />
              <span id="scaleTxt">适应窗口</span>
              <i data-ic="up" />
            </button>
            <div id="sizes" hidden />
          </div>
        </footer>
      </div>

      <dialog id="help" aria-labelledby="modalTitle" />
      <div className="drop" id="drop">
        <span>松开，载入本地音乐</span>
      </div>
      <input
        type="file"
        hidden
        multiple
        id="files"
        accept=".mp3,.wav,.flac,.ape,.m4b,.m4a,.ogg,.opus,.aac,.lrc,.txt,.jpg,.jpeg,.png,.cue,.m3u,.m3u8,audio/mpeg,audio/wav,audio/flac"
      />
    </>
  );
}
