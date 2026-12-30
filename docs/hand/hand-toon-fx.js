/* 鼠标手 · 三渲二的动作提示层（10-01，按矢量版加回去）：链接一族的点击特效、帮助的问号、文本的 I 型光标、精确选择的准心、
 * 手写的笔（只画笔、不画手）和纸上的墨迹。都画在 2D 画布上、叠在三渲二的手上面（笔和墨在手的位置上单独画）。
 * 光标态的 frame(t) 用这里的函数造出 fx 列表（画幅单位、手自己的画面里，整幅转角 rot 和平移 shift 由画的人统一加），
 * 动效台 / 分帧表用 paint() 画。粗细、位置、节奏照矢量版（9-24 动效台 hand-master.js 的 effects）换算。 */
(function (root) {
  'use strict';
  const D = Math.PI / 180, TAU = Math.PI * 2;
  const clamp01 = v => v < 0 ? 0 : v > 1 ? 1 : v, mod = (t, p) => ((t % p) + p) % p;
  const ease = n => n < .5 ? 2 * n * n : 1 - (-2 * n + 2) ** 2 / 2;
  const INK = '#141413', SHADE = '#d1d2d5', PEN_BODY = '#77797d', PEN_DARK = '#5f6165', STROKE = 7.4;
  const add = (a, b) => [a[0] + b[0], a[1] + b[1]];

  // ── 造提示 ──────────────────────────────────────────────────────────
  // 点击：食指勾到七成以上时，点击点（热点，没勾时的指尖）四周迸出三道短促的「啪」线：一道顺着食指往外，两道各偏 55°。
  // 原来是按下的指尖左下两道 13 单位的短线（光标尺寸下不到 3 像素），读不出来。
  // 现在每道 18–23 单位（1.4 倍下约 4–5 像素），围着点击点，勾下去的指尖缩回手里以后线就在空出来的地方，不压手指。
  // dir：食指朝外的方向（度，画面坐标 y 向下）；默认是链接手食指的方向（−102.6°，往上略偏左）。
  const CLICK_DIR = -102.6;
  function click(tip, k, dir = CLICK_DIR) {
    if (k < .7) return [];
    const a = clamp01((k - .7) / .15), ray = (off, r0, r1) => { const b = (dir + off) * D, u = [Math.cos(b), Math.sin(b)]; return [add(tip, [u[0] * r0, u[1] * r0]), add(tip, [u[0] * r1, u[1] * r1])]; };
    return [ray(-55, 14, 32), ray(0, 13, 36), ray(55, 14, 32)].map(pts => ({ type: 'stroke', pts, w: 6, alpha: a, halo: true }));
  }
  // 帮助：指尖右上方浮起一个问号，前半轮升 8 单位，开头淡入、结尾淡出（矢量版 2.4 s 一轮）。
  function question(tip, u) {
    const y = tip[1] - 13 - 8 * Math.min(u * 2, 1), x = tip[0] + 77, alpha = u < .12 ? u / .12 : u > .8 ? (1 - u) / .2 : 1;
    const pts = [], seg = (p0, c1, c2, p1) => { for (let i = 0; i <= 12; i++) { const s = i / 12, r = 1 - s; pts.push([r * r * r * p0[0] + 3 * r * r * s * c1[0] + 3 * r * s * s * c2[0] + s * s * s * p1[0], r * r * r * p0[1] + 3 * r * r * s * c1[1] + 3 * r * s * s * c2[1] + s * s * s * p1[1]]); } };
    seg([x, y], [x + 2, y - 20], [x + 27, y - 19], [x + 29, y - 3]); seg([x + 29, y - 3], [x + 30, y + 9], [x + 14, y + 10], [x + 14, y + 23]);
    return [{ type: 'stroke', pts, w: 6, alpha: clamp01(alpha), halo: true }, { type: 'dot', at: [x + 14, y + 35], r: 3.5, alpha: clamp01(alpha), halo: true }];
  }
  // 文本：C 口里一根细 I 型光标，C 合拢到位后才出现，1.06 s 一闪。
  // 上下对称（±18），两端是矢量版那样的小弧帽；白边只 2 单位宽，不去啃手的外轮廓。
  function ibeam(at, on) {
    if (!on) return [];
    const [x, y] = at, h = 18, cap = (yy, d) => [[x - 6, yy + 2 * d], [x - 3, yy], [x, yy], [x + 3, yy], [x + 6, yy + 2 * d]];
    return [{ type: 'stroke', pts: [[x, y - h], [x, y + h]], w: 3, halo: 2 }, { type: 'stroke', pts: cap(y - h, -1), w: 3, halo: 2 }, { type: 'stroke', pts: cap(y + h, 1), w: 3, halo: 2 }];
  }
  // 精确选择：两指尖之间的十字准心，两指张开时同拍放大、合拢时收紧（k 0 → 1）；四臂不碰手指。
  function cross(at, k) {
    const r = 10 + 3 * k, g = 3.5 + k, [x, y] = at;
    return [[[x - r, y], [x - g, y]], [[x + g, y], [x + r, y]], [[x, y - r], [x, y - g]], [[x, y + g], [x, y + r]]].map(pts => ({ type: 'stroke', pts, w: 3.5, halo: true }));
  }

  // ── 笔（手写）：只画一支笔，笔尖在纸上连写三个小圈，纸往左走，写出一行渐淡的连笔字；写完抬笔、停一拍、再落笔回弹。2.2 s 一轮。
  // 笔尖就是热点。PEN 的数照矢量版 penMotion / penInk。
  // 笔照矢量版的比例：细长（长宽比约 10:1，长约一个手高），灰杆、浅色削木锥、深色石墨尖、白色圆头橡皮。
  const PEN = { cycle: 2.2, start: .1, end: 1.4, loops: 3, ax: 6.5, ay: 8, drift: 44, tip: [150, 250], angle: -52, len: 280, half: 11.5, stroke: 6 };
  const penLoop = tau => { const w = (tau - PEN.start) / (PEN.end - PEN.start) * PEN.loops * TAU; return [PEN.ax * Math.sin(w), -PEN.ay * (1 - Math.cos(w))]; };
  const penLift = u => u < PEN.start ? 1 - (u / PEN.start) ** 2 * (3 - 2 * u / PEN.start) : u < PEN.end ? 0 : u < PEN.end + .25 ? (k => k * k * (3 - 2 * k))((u - PEN.end) / .25) : 1;   // 抬笔只在 [end, end+.25] 里走 smoothstep，之后一直抬着（原来写死 1.75，1.65 s 后 k > 1 外推回落、1.75 s 又跳回）
  function penMotion(t) {
    const u = mod(t, PEN.cycle), lift = penLift(u), at = Math.min(Math.max(u, PEN.start), PEN.end), loop = penLoop(at);
    const w = (at - PEN.start) / (PEN.end - PEN.start) * PEN.loops * TAU, land = u < .22 ? Math.sin(clamp01(u / .22) * Math.PI) * (1 - u / .22) : 0;
    return { shift: [loop[0] * (1 - lift), loop[1] * (1 - lift) - 10 * lift + 2.5 * land], angle: 2.4 * Math.cos(w) * (1 - lift) - 5 * lift };
  }
  function penInk(t) {
    const u = mod(t, PEN.cycle), [x, y] = PEN.tip, out = [], fade = 1 - clamp01((u - 1.8) / .3);
    if (u <= PEN.start || fade <= 0) return out;
    const last = Math.min(u, PEN.end), n = Math.max(2, Math.round((last - PEN.start) * 90)), pts = [];
    for (let i = 0; i <= n; i++) { const tau = PEN.start + (last - PEN.start) * i / n, l = penLoop(tau); pts.push([x + l[0] - PEN.drift * (u - tau), y + l[1], u - tau]); }
    // 一整条一笔画完、按写下的先后渐淡（原来分段各画一笔，接缝处半透明的圆头叠两次，成了一串念珠）。
    const ages = pts.map(p => fade * (1 - clamp01(p[2] / 1.9)));
    out.push({ type: 'stroke', pts: pts.map(p => [p[0], p[1]]), w: 2.6, alphas: ages, paper: true });
    return out;
  }
  // 一帧笔：笔本身（随写字的节奏平移、轻摇）+ 纸上的墨。
  function pen(t) {
    const m = penMotion(t);
    return { pose: null, rot: 0, shift: m.shift, fx: [...penInk(t), { type: 'pen', tip: PEN.tip, angle: PEN.angle + m.angle }] };
  }
  // 笔的外形（笔尖在 tip，沿 angle 往笔帽那头伸）：石墨尖、削过的木头锥、灰色笔杆、金属箍、白色橡皮。画幅单位的折线。
  function penShapes(f) {
    const a = f.angle * D, u = [Math.cos(a), Math.sin(a)], v = [-u[1], u[0]], h = PEN.half, P = (s, q) => [f.tip[0] + u[0] * s + v[0] * q, f.tip[1] + u[1] * s + v[1] * q];
    const arc = (s0, r, a0, a1, n = 10) => Array.from({ length: n + 1 }, (_, i) => { const b = a0 + (a1 - a0) * i / n; return P(s0 + r * Math.cos(b), r * Math.sin(b)); });
    const L = PEN.len, C = 40, E = L - h - 12;   // 锥长、橡皮起点
    return {
      cone: [P(0, 0), P(C, -h), P(C, h)],
      lead: [P(0, 0), P(C * .42, -h * .42), P(C * .42, h * .42)],
      body: [P(C, -h), P(E, -h), P(E, h), P(C, h)],
      capRound: [P(E, -h), ...arc(L - h, h, -Math.PI / 2, Math.PI / 2, 12), P(E, h)],
      seams: [[P(C, -h), P(C, h)], [P(E, -h), P(E, h)]],
      outline: [P(0, 0), P(C, -h), P(L - h, -h), ...arc(L - h, h, -Math.PI / 2, Math.PI / 2, 12), P(L - h, h), P(C, h)]
    };
  }

  // ── 画 ──────────────────────────────────────────────────────────────
  // toPx(p, fixed)：画幅点 → 画布像素（fixed：不跟着手平移，纸上的墨用）；unit：每画幅单位多少像素；layer：'below' 画在手下面（纸上的墨），'above' 画在上面。
  function paint(ctx, f, toPx, unit, layer = 'above') {
    if (!f.fx) return;
    ctx.save(); ctx.lineCap = 'round'; ctx.lineJoin = 'round';
    for (const q of f.fx) {
      const below = !!q.paper;
      if ((layer === 'below') !== below) continue;
      ctx.globalAlpha = q.alpha == null ? 1 : q.alpha;
      if (ctx.globalAlpha <= .01) continue;
      if (q.type === 'pen') { paintPen(ctx, q, toPx, unit); continue; }
      const path = () => { ctx.beginPath(); if (q.type === 'dot') { const c = toPx(q.at, q.paper); ctx.arc(c[0], c[1], q.r * unit, 0, TAU); } else q.pts.forEach((p, i) => { const c = toPx(p, q.paper); i ? ctx.lineTo(c[0], c[1]) : ctx.moveTo(c[0], c[1]); }); };
      if (q.alphas) {   // 沿线渐淡的一笔（纸上的墨）：从最早写下的一头到笔尖拉一条渐变
        const a = toPx(q.pts[0], q.paper), b = toPx(q.pts[q.pts.length - 1], q.paper), g = ctx.createLinearGradient(a[0], a[1], b[0], b[1]);
        const hex = INK.replace('#', ''), rgb = [0, 2, 4].map(i => parseInt(hex.slice(i, i + 2), 16)).join(',');
        g.addColorStop(0, `rgba(${rgb},${q.alphas[0]})`); g.addColorStop(1, `rgba(${rgb},${q.alphas[q.alphas.length - 1]})`);
        path(); ctx.strokeStyle = g; ctx.lineWidth = q.w * unit; ctx.stroke(); continue;
      }
      if (q.halo) {   // 白边：浅色、深色桌面上都读得出（手绘光标的惯例）
        ctx.strokeStyle = ctx.fillStyle = 'rgba(255,255,255,.95)'; path();
        const hw = typeof q.halo === 'number' ? q.halo : 5;
        if (q.type === 'dot') { ctx.lineWidth = hw * unit; ctx.stroke(); ctx.fill(); } else { ctx.lineWidth = (q.w + hw) * unit; ctx.stroke(); }
      }
      ctx.strokeStyle = ctx.fillStyle = INK; path();
      if (q.type === 'dot') ctx.fill(); else { ctx.lineWidth = q.w * unit; ctx.stroke(); }
    }
    ctx.restore();
  }
  function paintPen(ctx, q, toPx, unit) {
    const S = penShapes(q), poly = (pts, fill) => { ctx.beginPath(); pts.forEach((p, i) => { const c = toPx(p); i ? ctx.lineTo(c[0], c[1]) : ctx.moveTo(c[0], c[1]); }); ctx.closePath(); if (fill) { ctx.fillStyle = fill; ctx.fill(); } };
    ctx.strokeStyle = INK;
    poly(S.cone, '#f6f1e6'); poly(S.body, PEN_BODY); poly(S.capRound, '#fdfdfd');
    ctx.lineWidth = PEN.stroke * .8 * unit;
    for (const seg of S.seams) { ctx.beginPath(); const a = toPx(seg[0]), b = toPx(seg[1]); ctx.moveTo(a[0], a[1]); ctx.lineTo(b[0], b[1]); ctx.stroke(); }
    poly(S.outline); ctx.lineWidth = PEN.stroke * unit; ctx.stroke();
    poly(S.lead, '#3a3b3e');   // 石墨尖最后填：不被外轮廓盖掉
  }
  // 没有手的帧（笔）的外框，画幅单位。
  function box(f) {
    const pts = [];
    for (const q of f.fx || []) {
      if (q.type === 'pen') { const S = penShapes(q); pts.push(...S.outline.map(p => [p[0] + (f.shift || [0, 0])[0], p[1] + (f.shift || [0, 0])[1]])); }
      else if (q.pts) pts.push(...q.pts); else if (q.at) pts.push(q.at);
    }
    if (!pts.length) return null;
    const w = STROKE; let b = [Infinity, Infinity, -Infinity, -Infinity];
    for (const p of pts) b = [Math.min(b[0], p[0] - w), Math.min(b[1], p[1] - w), Math.max(b[2], p[0] + w), Math.max(b[3], p[1] + w)];
    return b;
  }
  // 整只手绕某一点（画幅单位，f.swing.at）轻摆 f.swing.deg 度：换算成整幅转角 + 平移（画的人只会绕取景中心转），这一点在画面上不动。
  function resolveSwing(f, pivot) {
    if (!f.swing || !f.swing.deg) return f;
    const a = -f.swing.deg * D, c = Math.cos(a), s = Math.sin(a), sh = f.shift || [0, 0];
    const dx = f.swing.at[0] + sh[0] - pivot[0], dy = f.swing.at[1] + sh[1] - pivot[1];
    return Object.assign({}, f, { rot: (f.rot || 0) + f.swing.deg, shift: [sh[0] + c * dx - s * dy - dx, sh[1] + s * dx + c * dy - dy], swing: null });
  }

  const api = { click, question, ibeam, cross, pen, penMotion, PEN, paint, box, resolveSwing, INK };
  if (typeof module === 'object' && module.exports) module.exports = api; else root.HandToonFx = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
