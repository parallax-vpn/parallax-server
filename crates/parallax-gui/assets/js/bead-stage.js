// Parallax Bead live WebGL stage (sign-in frosted glass porthole, Overview
// chrome Bead with focus-aware 2D snapshots, and flat sidebar Bead eye blink).
// Kept strictly to WebGL/canvas graphics; UI chrome and navigation live in Dioxus.
(() => {
  'use strict';

  const isLight = () => document.documentElement.classList.contains('light');
  const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');

  // ---------------------------------------------------------------------------
  // 1. Sign-in porthole (#px-signin-bead): Bead sits in a lit room behind a
  //    frosted-glass wall with a clear rounded-square port. Falls back cleanly
  //    to the static mark if WebGL is unavailable.
  // ---------------------------------------------------------------------------
  (() => {
    const LOOK = {
      grain: 0.015,
      grainPort: 0.02,
      grainLight: 0.02,
      grainPortLight: 0.03,
      grainFps: 15,
      grainSize: 1,
      vignette: 0,
      vignetteLight: 0,
      blur: 30,
      tint: 0.5,
      through: 0.35,
      lip: 0.7,
      shift: 1,
      frost: 0.5,
      sheen: 1,
      flow: 1.35,
    };
    const PAD = 32;
    const ptr = { x: 0, y: 0, sx: 0, sy: 0 };
    let live = null;
    let raf = 0;
    let failed = null;

    addEventListener(
      'pointermove',
      (e) => {
        if (!live) return;
        ptr.x = (e.clientX / innerWidth) * 2 - 1;
        ptr.y = (e.clientY / innerHeight) * 2 - 1;
      },
      { passive: true },
    );
    document.documentElement.addEventListener('pointerleave', () => {
      ptr.x = 0;
      ptr.y = 0;
    });

    const rrect = (x, y, w, h, r) =>
      `M${x + r} ${y}H${x + w - r}A${r} ${r} 0 0 1 ${x + w} ${y + r}` +
      `V${y + h - r}A${r} ${r} 0 0 1 ${x + w - r} ${y + h}` +
      `H${x + r}A${r} ${r} 0 0 1 ${x} ${y + h - r}` +
      `V${y + r}A${r} ${r} 0 0 1 ${x + r} ${y}Z`;

    const grainLayer = () => {
      const c = document.createElement('canvas');
      c.setAttribute('aria-hidden', 'true');
      c.style.cssText =
        'position:fixed;inset:0;width:100%;height:100%;z-index:1;pointer-events:none';
      const gl = c.getContext('webgl', {
        premultipliedAlpha: true,
        antialias: false,
        depth: false,
      });
      if (!gl) return null;
      const lose = () => {
        const ext = gl.getExtension('WEBGL_lose_context');
        if (ext) ext.loseContext();
      };
      const vs = 'attribute vec2 p;void main(){gl_Position=vec4(p,0.,1.);}';
      const fs =
        'precision highp float;uniform float t;uniform float amp;uniform float ampPort;' +
        'uniform vec4 port;uniform float rad;uniform float px;uniform float gs;' +
        'float h(vec2 p){p=fract(p*vec2(.1031,.1030));p+=dot(p,p.yx+33.33);return fract((p.x+p.y)*p.x);}' +
        'float inPort(vec2 q){vec2 c=port.xy+port.zw*.5,d=abs(q-c)-(port.zw*.5-rad);return step(length(max(d,0.))-rad,0.);}' +
        'void main(){vec2 q=gl_FragCoord.xy/px;vec2 g=floor(gl_FragCoord.xy/gs)+fract(t*vec2(.754877,.569840))*997.;' +
        'float n=(h(g)+h(g+17.31)+h(g+41.79))/3.-.5;float a=mix(amp,ampPort,inPort(q))*min(1.,abs(n)*3.4);' +
        'gl_FragColor=vec4(vec3(n>0.?a:0.),a);}';
      const sh = (type, src) => {
        const o = gl.createShader(type);
        if (!o) return null;
        gl.shaderSource(o, src);
        gl.compileShader(o);
        return gl.getShaderParameter(o, gl.COMPILE_STATUS) ? o : null;
      };
      const vsh = sh(gl.VERTEX_SHADER, vs);
      const fsh = sh(gl.FRAGMENT_SHADER, fs);
      const pr = gl.createProgram();
      if (!vsh || !fsh || !pr) {
        lose();
        return null;
      }
      gl.attachShader(pr, vsh);
      gl.attachShader(pr, fsh);
      gl.linkProgram(pr);
      if (!gl.getProgramParameter(pr, gl.LINK_STATUS)) {
        lose();
        return null;
      }
      gl.useProgram(pr);
      const b = gl.createBuffer();
      gl.bindBuffer(gl.ARRAY_BUFFER, b);
      gl.bufferData(
        gl.ARRAY_BUFFER,
        new Float32Array([-1, -1, 3, -1, -1, 3]),
        gl.STATIC_DRAW,
      );
      const loc = gl.getAttribLocation(pr, 'p');
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
      const u = (n) => gl.getUniformLocation(pr, n);
      const uT = u('t');
      const uA = u('amp');
      const uAP = u('ampPort');
      const uP = u('port');
      const uR = u('rad');
      const uPx = u('px');
      const uGs = u('gs');
      let frameNo = 0;
      let last = -1e9;
      return {
        canvas: c,
        draw(now, r, rad, light, force) {
          if (!force && now - last < 1000 / Math.max(1, LOOK.grainFps)) return;
          last = now;
          const d = Math.min(2, devicePixelRatio || 1);
          const W = Math.round(innerWidth * d);
          const H = Math.round(innerHeight * d);
          if (c.width !== W || c.height !== H) {
            c.width = W;
            c.height = H;
            gl.viewport(0, 0, W, H);
          }
          gl.uniform1f(uT, ++frameNo);
          gl.uniform1f(uPx, d);
          gl.uniform1f(uA, light ? LOOK.grainLight : LOOK.grain);
          gl.uniform1f(uAP, light ? LOOK.grainPortLight : LOOK.grainPort);
          gl.uniform1f(uGs, Math.max(1, LOOK.grainSize * d));
          gl.uniform4f(uP, r.x, innerHeight - r.y - r.height, r.width, r.height);
          gl.uniform1f(uR, rad);
          gl.drawArrays(gl.TRIANGLES, 0, 3);
        },
        destroy() {
          lose();
          c.remove();
        },
      };
    };

    const stop = () => {
      if (!live) return;
      cancelAnimationFrame(raf);
      raf = 0;
      try {
        live.bead.destroy();
      } catch (_) {}
      live.room.remove();
      live.glass.remove();
      live.frost.remove();
      live.sheen.remove();
      if (live.grain) live.grain.destroy();
      live = null;
    };

    const start = (host) => {
      if (!window.Bead) {
        failed = host;
        return;
      }
      const room = document.createElement('div');
      const rig = document.createElement('div');
      const glass = document.createElement('div');
      const vig = document.createElement('div');
      const frost = document.createElement('div');
      const sheen = document.createElement('div');

      room.style.cssText =
        'position:fixed;inset:0;z-index:0;pointer-events:none;overflow:hidden;opacity:0;transition:opacity 450ms cubic-bezier(0.23,1,0.32,1)';
      rig.style.cssText = `position:absolute;inset:-${PAD}px`;
      vig.style.cssText = 'position:absolute;pointer-events:none';
      glass.style.cssText =
        'position:fixed;inset:0;z-index:1;pointer-events:none;-webkit-backdrop-filter:blur(14px) saturate(1.2);backdrop-filter:blur(14px) saturate(1.2);mask-size:100% 100%;-webkit-mask-size:100% 100%';
      const noise = `url("data:image/svg+xml,${encodeURIComponent(
        "<svg xmlns='http://www.w3.org/2000/svg' width='300' height='300'><filter id='n' x='0' y='0' width='100%' height='100%'><feTurbulence type='fractalNoise' baseFrequency='1.1' numOctaves='2' stitchTiles='stitch'/><feColorMatrix values='.33 .33 .33 0 0 .33 .33 .33 0 0 .33 .33 .33 0 0 0 0 0 0 1'/></filter><rect width='100%' height='100%' filter='url(#n)'/></svg>",
      )}")`;
      frost.style.cssText = `position:fixed;inset:0;z-index:1;pointer-events:none;mix-blend-mode:overlay;background:${noise};mask-size:100% 100%;-webkit-mask-size:100% 100%`;
      sheen.style.cssText =
        'position:fixed;inset:0;z-index:1;pointer-events:none;mask-size:100% 100%;-webkit-mask-size:100% 100%';
      for (const el of [room, glass, frost, sheen]) el.setAttribute('aria-hidden', 'true');
      room.append(rig, vig);
      document.body.append(room, glass, frost, sheen);
      const grain = grainLayer();
      if (grain) document.body.append(grain.canvas);

      let bead = null;
      try {
        bead = Bead.mount(rig, {
          state: 'watching',
          size: Math.round(host.clientWidth * 0.835),
          pose: 'icon',
          place: false,
          lookAround: true,
          follow: true,
          drift: Math.round(host.clientWidth * 0.35),
          driftBounds: [
            -Math.round(host.clientWidth * 0.2),
            Math.round(host.clientWidth * 0.02),
          ],
        });
      } catch (_) {
        bead = null;
      }
      if (!bead) {
        failed = host;
        room.remove();
        glass.remove();
        frost.remove();
        sheen.remove();
        if (grain) grain.destroy();
        return;
      }

      let key = '';
      let sheenKey = '';
      let port = { x: 0, y: 0, width: 0, height: 0 };
      let prad = 0;

      const frame = (now) => {
        if (!live || !host.isConnected) {
          stop();
          return;
        }
        const r = host.getBoundingClientRect();
        const L = isLight();
        const W = innerWidth;
        const H = innerHeight;
        if (Math.abs(r.width - live.w) > 1 && r.width > 0) {
          stop();
          start(host);
          return;
        }
        const k = [r.x, r.y, r.width, r.height, W, H].map(Math.round).join() + L;
        const lip = r.width * 0.035;
        if (k !== key) {
          key = k;
          const a = Bead.poses.icon.aim;
          const ix = r.x + r.width * (0.5 + a[6] * 0.38);
          const iy = r.y + r.height * (0.45 - a[7] * 0.38);
          const rad = (r.width * 23) / 104;
          bead.moveTo(ix + PAD, iy + PAD);
          bead.setFlow(LOOK.flow);
          room.style.background = L
            ? `radial-gradient(circle at ${ix}px ${iy}px,#ffffff 0,#f1f1f3 80px,#d4d4d9 70%)`
            : `radial-gradient(circle at ${ix}px ${iy}px,#2a2d34 0,#131418 80px,#060708 70%)`;
          Object.assign(vig.style, {
            left: `${r.x}px`,
            top: `${r.y}px`,
            width: `${r.width}px`,
            height: `${r.height}px`,
            borderRadius: `${rad}px`,
          });
          port = r;
          prad = rad;
          if (grain) grain.draw(now, r, rad, L, true);
          vig.style.background = `radial-gradient(120% 120% at 50% 50%,transparent 55%,rgba(0,0,0,${
            L ? LOOK.vignetteLight : LOOK.vignette
          }) 100%)`;
          glass.style.backdropFilter = glass.style.webkitBackdropFilter = `blur(${LOOK.blur}px) saturate(1.2)`;
          glass.style.background = L
            ? `rgba(244,244,245,${LOOK.tint})`
            : `rgba(22,24,29,${LOOK.tint})`;
          frost.style.opacity = String(LOOK.frost);
          const w = (a) =>
            `rgba(255,255,255,${(a * LOOK.sheen * (L ? 2.5 : 1)).toFixed(3)})`;
          sheen.style.background =
            `radial-gradient(60vmax 45vmax at calc(50% - var(--sx,0px)) calc(16% - var(--sy,0px)),${w(0.06)},transparent 70%),` +
            `linear-gradient(180deg,${w(0.06)},${w(0.012)} 30%,transparent 60%),` +
            `linear-gradient(115deg,transparent 22%,${w(0.05)} 36%,${w(0.012)} 44%,transparent 56%)`;
          const svg = `<svg xmlns='http://www.w3.org/2000/svg' width='${W}' height='${H}' viewBox='0 0 ${W} ${H}'><path fill-rule='evenodd' d='M0 0H${W}V${H}H0Z${rrect(r.x, r.y, r.width, r.height, rad)}'/></svg>`;
          const url = `url("data:image/svg+xml,${encodeURIComponent(svg)}")`;
          for (const el of [glass, frost, sheen]) {
            el.style.maskImage = url;
            el.style.webkitMaskImage = url;
          }
        }
        const m = reducedMotion.matches
          ? 0
          : Math.max(4, Math.min(10, r.width * 0.03)) * LOOK.shift;
        ptr.sx += (ptr.x * m - ptr.sx) * 0.08;
        ptr.sy += (ptr.y * m - ptr.sy) * 0.08;
        rig.style.transform = `translate(${ptr.sx.toFixed(2)}px,${ptr.sy.toFixed(2)}px)`;
        const sk = ptr.sx.toFixed(1) + ptr.sy.toFixed(1);
        if (sk !== sheenKey) {
          sheenKey = sk;
          sheen.style.setProperty('--sx', `${(ptr.sx * 5).toFixed(1)}px`);
          sheen.style.setProperty('--sy', `${(ptr.sy * 5).toFixed(1)}px`);
        }
        bead.setGlass({
          x: r.x + PAD - ptr.sx,
          y: r.y + PAD - ptr.sy,
          width: r.width,
          height: r.height,
          radius: prad,
          through: LOOK.through,
          lip,
          lipGain: LOOK.lip,
        });
        if (grain && !reducedMotion.matches) grain.draw(now, port, prad, L, false);
        raf = requestAnimationFrame(frame);
      };

      live = {
        host,
        w: host.getBoundingClientRect().width,
        bead,
        room,
        glass,
        frost,
        sheen,
        grain,
      };
      raf = requestAnimationFrame(frame);
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (reducedMotion.matches) room.style.transition = 'none';
          room.style.opacity = '1';
        }),
      );
    };

    const check = () => {
      const host = document.getElementById('px-signin-bead');
      if (host && host === failed) return;
      if (host && (!live || live.host !== host)) {
        stop();
        start(host);
      } else if (!host && live) {
        stop();
      }
    };

    new MutationObserver(check).observe(document.documentElement, {
      childList: true,
      subtree: true,
    });
    if (document.readyState === 'loading') {
      addEventListener('DOMContentLoaded', check);
    } else {
      check();
    }
  })();

  // ---------------------------------------------------------------------------
  // 2. Flat sidebar Bead ([data-bead] svg): subtle eye tracking & blinking.
  // ---------------------------------------------------------------------------
  (() => {
    let px = null;
    let py = null;
    let blinkAt = 0;
    let raf = 0;

    const run = () => {
      if (!raf) raf = requestAnimationFrame(tick);
    };

    const tick = (now) => {
      raf = 0;
      let busy = false;
      let shut = 0;
      if (blinkAt) {
        const t = (now - blinkAt) / 200;
        if (t >= 1) blinkAt = 0;
        else {
          shut = Math.sin(Math.PI * t);
          busy = true;
        }
      }
      for (const svg of document.querySelectorAll('[data-bead] svg')) {
        let tx = 0;
        let ty = 0;
        if (px !== null && !reducedMotion.matches) {
          const b = svg.getBoundingClientRect();
          const dx = px - (b.left + b.width / 2);
          const dy = py - (b.top + b.height / 2);
          const d = Math.hypot(dx, dy) || 1;
          const m = Math.min(1, d / 180);
          tx = (dx / d) * m;
          ty = (dy / d) * m;
        }
        const l = svg._look || (svg._look = [0, 0]);
        l[0] += (tx - l[0]) * 0.16;
        l[1] += (ty - l[1]) * 0.16;
        if (Math.abs(tx - l[0]) > 0.004 || Math.abs(ty - l[1]) > 0.004) busy = true;
        for (const e of svg.querySelectorAll('rect')) {
          const x = +e.getAttribute('x');
          const y = +e.getAttribute('y');
          const cx = x + +e.getAttribute('width') / 2;
          const cy = y + +e.getAttribute('height') / 2;
          e.setAttribute(
            'transform',
            `translate(${(l[0] * 40).toFixed(1)} ${(l[1] * 32).toFixed(1)}) ` +
              `translate(${cx} ${cy}) scale(1 ${(1 - 0.92 * shut).toFixed(3)}) ` +
              `translate(${-cx} ${-cy})`,
          );
        }
      }
      if (busy) run();
    };

    const blink = () => {
      if (reducedMotion.matches) return;
      blinkAt = performance.now();
      run();
    };

    addEventListener(
      'pointermove',
      (e) => {
        px = e.clientX;
        py = e.clientY;
        run();
      },
      { passive: true },
    );
    document.documentElement.addEventListener('pointerleave', () => {
      px = null;
      run();
    });
    addEventListener('click', (e) => {
      if (e.target instanceof Element && e.target.closest('[data-bead]')) blink();
    });
    const scheduleBlink = () =>
      setTimeout(() => {
        if (!document.hidden && document.querySelector('[data-bead] svg')) blink();
        scheduleBlink();
      }, 2400 + Math.random() * 4200);
    scheduleBlink();
  })();

  // ---------------------------------------------------------------------------
  // 3. Overview Chrome Bead ([data-bead-chrome]): synchronous 2D snapshot per
  //    card + one focus-aware live WebGL Bead reparented across split panes.
  //    On mount failure, marks WebGL unsupported before removing the rig so the
  //    observer never loops.
  // ---------------------------------------------------------------------------
  (() => {
    const TONES = {
      ok: [0.1, 0.95, 0.38],
      warn: [1.0, 0.58, 0.08],
      err: [1.0, 0.1, 0.14],
    };
    const ORB_R = 85;
    const cache = new Map();
    const poses = new WeakMap();
    let unsupported = false;
    let liveFailed = false;
    let busy = false;
    let winFocused = !document.hidden && document.hasFocus();
    let live = null;
    let ox = 0;
    let oy = 0;
    let vx = 0;
    let vy = 0;
    let last = 0;
    let raf = 0;
    let hideRaf = 0;

    const toneKey = (h) => {
      const t = h && h.dataset.tone;
      return TONES[t] ? t : 'ok';
    };

    const copyToCanvas = (src, dst) => {
      const w = src.width || 274;
      const h = src.height || 274;
      if (dst.width !== w || dst.height !== h) {
        dst.width = w;
        dst.height = h;
      }
      const g = dst.getContext('2d');
      if (!g) return false;
      g.clearRect(0, 0, w, h);
      g.drawImage(src, 0, 0, w, h);
      return true;
    };

    const ensureSnap = (host) => {
      let c = host.querySelector('canvas[data-bead-snap]');
      if (!c) {
        c = document.createElement('canvas');
        c.setAttribute('aria-hidden', 'true');
        c.dataset.beadSnap = '1';
        c.style.cssText =
          'position:absolute;left:50%;top:50%;transform:translate(-50%,-54.17%);width:274px;height:274px;pointer-events:none;display:block;z-index:1';
        host.append(c);
      }
      return c;
    };

    const renderBase = (pale, t) => {
      const key = (pale ? 'L:' : 'D:') + t;
      if (cache.has(key)) return cache.get(key);
      if (unsupported || !window.Bead) return null;
      const box = document.createElement('div');
      box.style.cssText =
        'position:fixed;left:-9999px;top:0;width:274px;height:274px;visibility:hidden;pointer-events:none';
      document.body.append(box);
      let out = null;
      try {
        const bead = Bead.mount(box, {
          state: 'off',
          size: 274,
          look: [0, 0],
          follow: false,
          blur: false,
        });
        if (!bead) {
          unsupported = true;
          return null;
        }
        try {
          if (bead.mark.setPointerShown) bead.mark.setPointerShown(false);
          if (bead.mark.setBright) bead.mark.setBright(pale ? 1 : 0);
          if (bead.mark.setOrb) {
            bead.mark.setOrb({ at: [0.86, 0.6, 0.78], color: TONES[t], power: 1 });
          }
          bead.mark.draw();
          const c = document.createElement('canvas');
          if (copyToCanvas(bead.mark.canvas, c)) out = c;
        } finally {
          bead.destroy();
        }
      } catch (_) {
        unsupported = true;
        return null;
      } finally {
        box.remove();
      }
      if (out) cache.set(key, out);
      return out;
    };

    const cancelHide = () => {
      if (hideRaf) {
        cancelAnimationFrame(hideRaf);
        hideRaf = 0;
      }
    };

    const scheduleHideSnap = (host) => {
      cancelHide();
      hideRaf = requestAnimationFrame(() => {
        hideRaf = requestAnimationFrame(() => {
          hideRaf = 0;
          if (!live || live.host !== host) return;
          const snap = host.querySelector('canvas[data-bead-snap]');
          if (snap) snap.style.visibility = 'hidden';
        });
      });
    };

    const updateLight = () => {
      if (live && live.bead.mark.setOrb) {
        live.bead.mark.setOrb({
          at: [0.86 + ox / ORB_R, 0.6 - oy / ORB_R, 0.78],
          color: TONES[toneKey(live.host)],
          power: 1,
        });
      }
    };

    const freezeHost = (h) => {
      cancelHide();
      if (!live || !h) return;
      const snap = h.querySelector('canvas[data-bead-snap]');
      if (h.isConnected && snap) {
        try {
          const L = live.bead.mark.eyes.state.look;
          if (live.bead.mark.eyes.snap) live.bead.mark.eyes.snap(L[0], L[1]);
          live.bead.mark.draw();
          copyToCanvas(live.bead.mark.canvas, snap);
          poses.set(h, { look: [L[0], L[1]], ox, oy });
        } catch (_) {}
      }
      if (snap) snap.style.visibility = '';
    };

    const stopLive = () => {
      if (raf) {
        cancelAnimationFrame(raf);
        raf = 0;
      }
      cancelHide();
      if (!live) return;
      freezeHost(live.host);
      try {
        live.bead.destroy();
      } catch (_) {}
      live.rig.remove();
      live = null;
      ox = oy = vx = vy = last = 0;
    };

    const step = (now) => {
      raf = 0;
      if (!live) return;
      if (
        !winFocused ||
        document.hidden ||
        reducedMotion.matches ||
        !live.host.isConnected
      ) {
        stopLive();
        return;
      }
      const dt = Math.min(0.05, last ? (now - last) / 1000 : 0.016);
      last = now;
      const L = live.bead.mark.eyes.state.look;
      const tx = L[0] * 10 + Math.sin(now / 1700) * 1.6;
      const ty = -L[1] * 8 + Math.cos(now / 2300) * 2.2;
      vx += ((tx - ox) * 38 - vx * 7) * dt;
      vy += ((ty - oy) * 38 - vy * 7) * dt;
      ox += vx * dt;
      oy += vy * dt;
      if (live.orb) {
        live.orb.style.transform = `translate(${ox.toFixed(2)}px,${oy.toFixed(2)}px)`;
      }
      updateLight();
      raf = requestAnimationFrame(step);
    };

    const isActiveHost = (h) => {
      const p = h.closest('.px-pane');
      return !p || p.dataset.paneActive === '1';
    };

    const sync = () => {
      if (busy || unsupported || !window.Bead) return;
      busy = true;
      try {
        const pale = isLight();
        const hosts = [...document.querySelectorAll('[data-bead-chrome]')];
        for (const host of hosts) {
          const t = toneKey(host);
          const key = (pale ? 'L:' : 'D:') + t;
          const existing = host.querySelector('canvas[data-bead-snap]');
          if (!existing || host.dataset.beadKey !== key || host.dataset.live !== '1') {
            const base = renderBase(pale, t);
            if (!base) break;
            const snap = ensureSnap(host);
            copyToCanvas(base, snap);
            host.dataset.beadKey = key;
            host.dataset.live = '1';
            const orb = host.querySelector('.px-ov-orb');
            if (orb && (!live || live.host !== host)) orb.style.transform = '';
          }
        }
        const wantLive = !liveFailed && winFocused && !document.hidden && !reducedMotion.matches;
        const activeHost = wantLive
          ? hosts.find((h) => h.offsetWidth && isActiveHost(h)) || null
          : null;
        if (!activeHost) {
          stopLive();
          return;
        }

        const restorePose = (h) => {
          const saved = poses.get(h);
          ox = saved ? saved.ox : 0;
          oy = saved ? saved.oy : 0;
          vx = vy = last = 0;
          if (live) {
            const L = saved ? saved.look : [0, 0];
            if (live.bead.mark.eyes.snap) live.bead.mark.eyes.snap(L[0], L[1]);
            live.tone = toneKey(h);
            live.pale = pale;
            if (live.bead.mark.setBright) live.bead.mark.setBright(pale ? 1 : 0);
            updateLight();
            live.bead.mark.draw();
          }
        };

        if (!live) {
          const rig = document.createElement('div');
          rig.dataset.beadRig = '1';
          rig.style.cssText = 'position:absolute;inset:0;pointer-events:none;z-index:1';
          activeHost.append(rig);
          let bead = null;
          try {
            bead = Bead.mount(rig, { state: 'off', size: 274, follow: false, blur: false });
          } catch (_) {
            bead = null;
          }
          if (!bead) {
            // Record failure before removing rig so MutationObserver doesn't retry in a loop.
            liveFailed = true;
            rig.remove();
            return;
          }
          if (bead.mark.setPointerShown) bead.mark.setPointerShown(false);
          live = {
            host: activeHost,
            rig,
            bead,
            tone: '',
            pale: null,
            orb: activeHost.querySelector('.px-ov-orb'),
          };
          restorePose(activeHost);
          scheduleHideSnap(activeHost);
        } else if (live.host !== activeHost) {
          freezeHost(live.host);
          activeHost.append(live.rig);
          live.host = activeHost;
          live.orb = activeHost.querySelector('.px-ov-orb');
          live.tone = '';
          restorePose(activeHost);
          scheduleHideSnap(activeHost);
        }

        const t = toneKey(activeHost);
        if (live.tone !== t) {
          live.tone = t;
          updateLight();
        }
        if (live.pale !== pale) {
          live.pale = pale;
          if (live.bead.mark.setBright) live.bead.mark.setBright(pale ? 1 : 0);
        }
        if (!raf) {
          last = 0;
          raf = requestAnimationFrame(step);
        }
      } finally {
        busy = false;
      }
    };

    new MutationObserver(sync).observe(document.documentElement, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['data-tone', 'data-pane-active'],
    });
    new MutationObserver(sync).observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['class'],
    });
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        winFocused = false;
        stopLive();
      } else {
        winFocused = document.hasFocus();
        liveFailed = false;
        sync();
      }
    });
    addEventListener('focus', () => {
      winFocused = true;
      liveFailed = false;
      sync();
    });
    addEventListener('blur', () => {
      winFocused = false;
      stopLive();
    });
    addEventListener('resize', sync);
    reducedMotion.addEventListener('change', sync);
    if (document.readyState === 'loading') {
      addEventListener('DOMContentLoaded', sync);
    } else {
      sync();
    }
    addEventListener('load', sync);
  })();
})();
