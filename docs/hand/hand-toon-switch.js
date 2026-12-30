/* 鼠标手 · 三渲二的手型节点与切换（2026-09-30）。
 * 32 个光标态合并成 8 个独一的手型节点：正常选择、抓取张开手、握紧拖拽手、后台工作打字手、文本选择 C 型手（放大镜是它的变体）、
 * 精确选择两指张开手、滚轮停驻双指并拢手（翻到掌心是它的变体）、调整大小捏合手。任意两个手型之间都能切换。
 * 切换不是所有关节一起插值（「并行太严重」），而是按规则分拍：
 *   ① 拇指先让位 —— 收进掌里、往外张、迎上去，都是拇指先起步（拇指落后会把虎口挤成黑三角）；只有握拳时拇指最后扣上
 *      （拇指原来张得很开或正捏着食指时，先回到掌侧、手指卷完再扣上）；
 *   ② 要卷起来的手指先卷，小指领先、像扇子一样依次到食指，指尖先勾、再从指根压下去；
 *   ③ 只是调一调的手指居中；
 *   ④ 要伸出来的手指最后伸，食指领先、依次到小指，指根先抬、末节再展开；
 *   画面上几乎不动的手指（两头都卷着）不单占一拍，整段慢慢跟过去；每一拍用多久按画面上要走的量定。
 *   扭转（手指绕自己的轴转）放在这根手指最直的时候：从直到弯，先扭再弯；从弯到直，先伸直再扭 —— 弯着的手指一扭就横扫。
 *   翻到掌心（滚轮的八个方向）一律先回到双指并拢手、再绕竖直中轴转身，拇指等转过去以后才横过掌心；翻回来反过来。
 * plan(A, B) → { dur, legs, at(秒) }：A、B 是姿势（或关键姿势名），at(t) 给出 t 秒时的姿势。 */
(function (root) {
  'use strict';
  const HT = typeof HandToon !== 'undefined' ? HandToon : require('./hand-toon.js');
  const { clamp, clamp01, lerp, ease } = HT.math;
  const FINGERS = HT.FINGERS, FOUR = ['index', 'middle', 'ring', 'pinky'];
  const P0 = k => HT.clonePose(typeof k === 'string' ? HT.POSES[k] : k);

  /* 文本 C 型手合拢（放大镜捏住的那一头）：由文本 C 型手按关节角解出来 —— 拇指往上迎、食指多卷一点，两个指尖正好碰上
   * （指尖球心距离 = 两个指尖球半径和的 97%，刚好碰上、不叠进去），碰的地方在原来 C 口两个指尖的正中（两边各走一半，热点不跑）。
   * 只动拇指外展、扭转、近中节和食指外展、三节屈曲；每个角都拴在 C 型手的原值上（小的正则），不超出解剖范围。确定性的模式搜索。 */
  const C_CLOSED = (() => {
    const base = P0('text'), P = HT.clonePose(base);
    const tip = (Q, f) => ({ p: HT.solve(Q).fingers[f].joints[3], r: HT.radii(Q, f)[3] });
    const d3 = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    const a0 = tip(base, 'index').p, b0 = tip(base, 'thumb').p, M = [0, 1, 2].map(i => (a0[i] + b0[i]) / 2);
    const paths = [['thumb', 'spread'], ['thumb', 'flex', 0], ['thumb', 'flex', 1], ['thumb', 'roll'], ['index', 'flex', 0], ['index', 'flex', 1], ['index', 'flex', 2], ['index', 'spread']];   // 下标 5、6 是食指中节、末节
    const get = p => p.length === 3 ? P[p[0]][p[1]][p[2]] : P[p[0]][p[1]], set = (p, v) => { if (p.length === 3) P[p[0]][p[1]][p[2]] = v; else P[p[0]][p[1]] = v; };
    const x0 = paths.map(get);
    const cost = () => {
      const a = tip(P, 'index'), b = tip(P, 'thumb'), c = [0, 1].map(i => (a.p[i] + b.p[i]) / 2);
      let e = (d3(a.p, b.p) - .97 * (a.r + b.r)) ** 2 + .3 * ((c[0] - M[0]) ** 2 + (c[1] - M[1]) ** 2);
      paths.forEach((p, i) => { if (i < 5 || i > 6) e += .02 * (get(p) - x0[i]) ** 2; });
      for (let j = 0; j < 3; j++) e += 5 * Math.max(0, P.index.flex[j] - 110) ** 2;
      // 触屏捏合是两指尖成鸟喙相碰：食指主要从指根往下摆、中末节不再多勾（勾成屋檐形就像在抠东西）。
      e += .05 * (P.index.flex[1] - 38) ** 2 + .05 * (P.index.flex[2] - 18) ** 2 + 5 * Math.max(0, P.index.flex[0] - 80) ** 2;
      return e;
    };
    let best = cost(); const step = paths.map(() => 8);
    for (let it = 0; it < 400; it++) {
      let any = false;
      paths.forEach((p, i) => { const v0 = get(p); for (const sg of [1, -1]) { set(p, v0 + sg * step[i]); const c = cost(); if (c < best - 1e-9) { best = c; any = true; step[i] *= 1.3; return; } set(p, v0); } step[i] *= .6; });
      if (!any && step.every(v => v < .01)) break;
    }
    return P;
  })();
  const VARIANT = { cClosed: C_CLOSED };
  const pose = k => typeof k === 'string' ? HT.clonePose(VARIANT[k] || HT.POSES[k]) : HT.clonePose(k);

  const NODES = [
    { id: 'normal', cn: '正常选择', key: 'normal', note: '食指伸出、三指卷起；链接手（食指更直）、帮助 / 备用 / 位置 / 个人都是它。' },
    { id: 'open', cn: '抓取张开手', key: 'open', note: '五指张开。' },
    { id: 'fist', cn: '握紧拖拽手', key: 'fist', note: '握成拳；抓紧 / 拖拽、移动。' },
    { id: 'typing', cn: '后台工作打字手', key: 'typing', note: '五指悬在键上；忙也用它。' },
    { id: 'text', cn: '文本选择 C 型手', key: 'text', note: '食指和拇指围成 C，热点在 C 口正中；放大镜是它的变体（伸直的两指捏住 ↔ 张成 L）。', variants: ['magnifier', 'zoomPinch'] },
    { id: 'precision', cn: '精确选择两指张开手', key: 'precision', note: '食指、中指伸直岔开。' },
    { id: 'wheel', cn: '滚轮停驻双指并拢手', key: 'wheelrest', note: '食指、中指并拢伸直；翻到掌心是它的变体（滚轮八向）。', variants: ['palm', 'palmTurn'] },
    { id: 'pinch', cn: '调整大小捏合手', key: 'pinch', note: '食指卷下来压在拇指上；调整大小、分隔、手写。' },
    // 10-05：透视时的无量空处手印 —— 不是系统光标种类，是程序自己的状态（按住透视），见 hand-toon-states.js 的 EFFECTS。
    { id: 'void', cn: '无量空处手印', key: 'voidSign', note: '透视时：中指压在食指上交叉，无名指、小指卷着；不是系统光标种类。' }
  ];
  const NODE = Object.fromEntries(NODES.map(n => [n.id, n]));

  // ── 分类：每根手指这一把是卷、伸、调还是不动 ─────────────────────────────
  // 看得见的量：各关节投到画面上（手自己的 xy）走了多远 —— 两头都卷着的手指关节角差再多，画面上也几乎不动，不该单占一拍。
  const curl = q => q.flex.reduce((a, v) => a + clamp(v, -30, 120), 0);
  const thumbIn = q => q.spread + .6 * q.flex[0] + .4 * q.fan[1];   // 越大越往掌里收
  const THUMB_NEUTRAL = thumbIn(HT.POSES.normal.thumb);
  // 两头都卷着的手指，指尖藏在掌下看不见，只数露在外面的指节（近节末端那颗）。
  function visible(a, b) {
    const Sa = HT.solve(a), Sb = HT.solve(b), out = {}, d2 = (p, q) => Math.hypot(p[0] - q[0], p[1] - q[1]);
    for (const f of FINGERS) {
      const Ja = Sa.fingers[f].joints, Jb = Sb.fingers[f].joints;
      if (f !== 'thumb' && curl(a[f]) > 150 && curl(b[f]) > 150) { out[f] = 2 * d2(Ja[1], Jb[1]); continue; }
      let v = 0; for (let j = 1; j < 4; j++) v += d2(Ja[j], Jb[j]) * (j === 3 ? 1.4 : 1); out[f] = v;
    }
    return out;
  }
  const VIS_MIN = 16, VIS_MIN_CURLED = 34;   // 画面上走不到这么多（单位，手约 250 高）的手指不单占一拍，整段跟着慢慢过去；两头都卷着的门槛更高
  // 握拳类目标：四指都卷着、食指不是侧着卷（C 型、捏合的食指是侧着往拇指那边卷的，拇指要先迎上去），拇指扣着 ——
  // 横压进掌里（比正常选择更往里收），或者（10-02 的拳头）对掌转过来（roll > 90°）竖着贴在拳头左侧、指尖顶到食指指节底下。拇指最后扣上。
  const fistLike = b => curl(b.index) > 150 && curl(b.middle) > 180 && Math.abs(b.index.roll) < 45 && (thumbIn(b.thumb) > THUMB_NEUTRAL || b.thumb.roll > 90);
  function classify(a, b) {
    const vis = visible(a, b), out = { vis };
    for (const f of FOUR) {
      const dc = curl(b[f]) - curl(a[f]), both = curl(a[f]) > 150 && curl(b[f]) > 150, dm = b[f].flex[0] - a[f].flex[0];
      // 总屈曲差不多、但指根折下去（或抬起来）很多的（张开手的小指末节本来就勾着，收拢时是指根往下折）按卷 / 伸算，跟着同伴一起走。
      out[f] = vis[f] < (both ? VIS_MIN_CURLED * 2.4 : VIS_MIN) ? 'settle' : dc > 45 || (dc > -45 && dm > 20) ? 'close' : dc < -45 || dm < -20 ? 'open' : 'adjust';
    }
    // 拇指两头都收在掌里（握拳扣着、滚轮收着、精确选择横着）时位移多半藏在掌后面，不单占一拍。
    const inside = thumbIn(a.thumb) > -25 && thumbIn(b.thumb) > -25;
    out.thumb = vis.thumb < (inside ? VIS_MIN_CURLED : VIS_MIN) ? 'settle'
      : fistLike(b) ? (tipGap(a) < 20 ? 'withIndex' : 'last')
      : cLike(a) && thumbIn(b.thumb) > thumbIn(a.thumb) ? 'afterIndex' : 'first';
    return out;
  }
  // C 型、捏合那种食指侧着钩向拇指的手：拇指要往里收时得等食指先松开钩子，不然拇指从钩子里穿过去、先把 C 口合上。
  const cLike = P => P.index.roll < -45 && curl(P.index) > 60;
  // 拇指离开它平常贴在掌侧的位置很远（C 型外张、捏合迎上去），而目标要握拳：拇指先回到掌侧，手指卷完它再扣上 —— 不然卷进来的食指会从拇指里穿过去。
  const tipGap = P => { const S = HT.solve(P), a = S.fingers.index.joints[3], b = S.fingers.thumb.joints[3]; return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]) - HT.radii(P, 'index')[3] - HT.radii(P, 'thumb')[3]; };
  const needsThumbVia = (a, b) => fistLike(b) && !fistLike(a) && thumbIn(a.thumb) < THUMB_NEUTRAL - 22 && tipGap(a) >= 20;
  // 弯着的手指要大幅扭转（打字 → C 型：食指从往画面里弯变成侧着钩）：先伸直、在直的时候扭、再弯过去 —— 不然弯着一扭就在画面里横扫。
  // 捏合 / C 型 ↔ 握拳不走这条：钩着的食指直接接着往里卷进拳头（扭转和屈曲一起走），不先伸直。
  const rollVia = (a, b) => ['index'].filter(f => Math.abs(a[f].roll - b[f].roll) > 45 && curl(a[f]) > 50 && curl(b[f]) > 50 && !(curl(a[f]) > 150 && curl(b[f]) > 150)
    && !((cLike(a) && fistLike(b)) || (fistLike(a) && cLike(b))));

  // ── 排时间窗 ───────────────────────────────────────────────────────────
  // groups：按先后排好的几拍。每一拍用多久按这一拍画面上要走的量定（走得多的慢慢走，不挤在一小段里甩过去）；
  // 下一拍在上一拍走过一半多（OVERLAP）时起步；一拍里几根手指像扇子一样错开 FAN 秒；gap（秒）：拍与拍之间停一下 —— 上一拍走完、停 gap，下一拍再起步。
  // 不单占一拍的手指（settle）在整段里慢慢跟过去。返回 { win: 每根手指在 0–1 上的时间窗, dur: 这一把的总时长（秒） }。
  const OVERLAP = .42, FAN = .09;
  const beat = v => clamp(.22 + .0017 * v, .26, .9);
  function windows(groups, vis, gap = 0) {
    const sec = {}; let t = 0, end = 0;
    groups.forEach(g => {
      const len = beat(Math.max(...g.map(f => vis[f]))), st = g.length > 1 ? Math.max(FAN, len * .2) : 0;
      g.forEach((f, k) => { sec[f] = [t + k * st, t + k * st + len]; end = Math.max(end, sec[f][1]); });
      t += (gap > 0 ? len : len * (1 - OVERLAP)) + (g.length - 1) * st + gap;
    });
    end = Math.max(end, .3);
    const win = {}; for (const f in sec) win[f] = [sec[f][0] / end, sec[f][1] / end];
    return { win, dur: end };
  }
  // 手指的缓动：两头都缓、中间快（弯到一半那几帧看得见），略带一点先快后慢的利落。
  const easeFinger = x => { x = clamp01(x); const s = x * x * (3 - 2 * x); return s + (ease(x, .3) - s) * .25; };   // 中间不太陡：弯到一半的那几帧留得住
  function choreograph(a, b, opt = {}) {
    const c = opt.classes || classify(a, b), groups = [];
    if (c.thumb === 'first') groups.push(['thumb']);
    const close = ['pinky', 'ring', 'middle', 'index'].filter(f => c[f] === 'close');
    if (c.thumb === 'withIndex' && close.includes('index')) close.push('thumb');   // 捏着的拇指跟食指一起卷进拳里
    const adjust = FOUR.filter(f => c[f] === 'adjust');
    const open = FOUR.filter(f => c[f] === 'open');
    if (close.length) groups.push(close);
    if (adjust.length) groups.push(adjust);
    if (open.length) groups.push(open);
    if (c.thumb === 'last' || (c.thumb === 'withIndex' && !close.includes('thumb'))) groups.push(['thumb']);
    if (c.thumb === 'afterIndex') { const gi = groups.findIndex(g => g.includes('index')); if (gi >= 0) groups.splice(gi + 1, 0, ['thumb']); else groups.unshift(['thumb']); }
    if (!groups.length) groups.push(FINGERS.filter(f => c.vis[f] >= 4).length ? FINGERS.slice() : ['index']);
    const { win, dur } = windows(groups, c.vis, opt.gap || 0);
    for (const f of FINGERS) if (!win[f]) win[f] = [0, 1];   // 不单占一拍的手指整段慢慢跟过去
    // 握拳 → 捏合 / C 型：拇指跟着食指一起出来（同一个时间窗、扭转整段走），不先单独伸成一根往左横着的直棍再翻上来。
    const fistOut = fistLike(a) && cLike(b);
    if (fistOut && win.index) win.thumb = win.index.slice();
    win.hand = opt.hand || [0, 1];
    // 卷起来的手指末节先勾；伸出去的手指指根先抬、末节随后展开 —— 手指一直看得出是手指，不会在半路缩成一个球。
    const order = {}; for (const f of FINGERS) { if (c[f] === 'close') order[f] = 'distal'; else if (c[f] === 'open') order[f] = 'even'; }
    // 扭转放在最直的时候。
    const roll = {};
    for (const f of FINGERS) {
      if (Math.abs(a[f].roll - b[f].roll) < 20) continue;
      const bentA = curl(a[f]) > 50, bentB = curl(b[f]) > 50, [w0, w1] = win[f], w = (w1 - w0) * .3;
      // 伸着的食指去钩拇指（张开手 / 正常选择 → 捏合、C 型）：扭转和三节屈曲在整段里一起走，指尖一路直接去够拇指
      // —— 原来先扭完、末节先勾，
      // 食指半路成了一根朝左横着的直棍再弯下来。钩着的食指松开回直（反过来）同理。
      if (f === 'thumb' && fistOut) { roll[f] = [w0, w1]; order[f] = 'even'; }
      else if (f === 'index' && ((!bentA && cLike(b)) || (cLike(a) && !bentB))) { roll[f] = [w0, w1]; order[f] = 'even'; }
      // 钩着的食指 ↔ 握拳：原来末节先卷，钩子在侧着的时候先把自己卷合、指尖贴回指根，
      // 整根食指在画面上成了一大团（同一根手指自己叠着不出线）。改成指根领先、扭转在前半段做完 —— 钩子先往掌心那面翻下去、藏到指根后面，
      // 末两节最后才收紧；握拳 → 钩着反过来（末两节先松开、扭转在后半段）。
      else if (f === 'index' && cLike(a) && fistLike(b)) { roll[f] = [w0, w0 + (w1 - w0) * .55]; order[f] = 'prox+'; }
      else if (f === 'index' && fistLike(a) && cLike(b)) { roll[f] = [w1 - (w1 - w0) * .55, w1]; order[f] = 'dist+'; }
      else if (!bentA && bentB) roll[f] = [w0, w0 + w];
      else if (bentA && !bentB) roll[f] = [w1 - w, w1];
    }
    const yaw = Math.abs((a.hand.yaw || 0) - (b.hand.yaw || 0)) + Math.abs((a.hand.pitch || 0) - (b.hand.pitch || 0));
    return { win, roll, order, groups, classes: c, lag: opt.lag ?? .14, dur: Math.max(dur, .3 + yaw * .006) };
  }

  // ── 翻掌：双指并拢手 ↔ 掌心手（绕竖直中轴转身） ───────────────────────────
  const isPalm = P => Math.abs(((P.hand.yaw || 0) % 360 + 360) % 360 - 180) < 60;
  // 翻掌拆成三小段：① 正面把并拢的两指调成同一个直的样子（两根的屈曲、扭转一样 —— 拟合出来的两指一根微微往里弯、一根往外翘，
  // 正面看不出，一侧过来就岔成 V 字、交叉）；② 转身，这时四指、拇指一点都不动，长短粗细也不变，并拢的两指像一块整体一起转；
  // ③ 转正以后四指落到那一面的样子，拇指最后横过掌心。翻回来反过来：拇指先收回、两指先调直，再转身，最后落成双指并拢手。
  const SAFE = { flex: [0, 4, 2], roll: 0 };
  const flipSafe = (P, from) => {
    const q = HT.clonePose(P);
    for (const f of ['index', 'middle']) { q[f].flex = SAFE.flex.slice(); q[f].roll = SAFE.roll; }
    if (from) { q.thumb = HT.clonePose(from).thumb; q.ring = HT.clonePose(from).ring; q.pinky = HT.clonePose(from).pinky; q.lens = from.lens.slice(); q.rads = from.rads.slice(); q.thumbRoot = from.thumbRoot; }
    return q;
  };
  const smoother = x => { x = clamp01(x); return x * x * x * (x * (x * 6 - 15) + 10); };
  function flipLegs(a, b, toPalm, k = 1) {   // k：三小段的时长倍数
    // 转身这一段（翻掌的拇指动作要重做）：手背还朝外时，拇指就从左下的圆瓣折到掌心那面横贴着、卷着的两指贴紧掌面
    // （palmTurn 的值），转身时和卷指一起整块转过去、一点不动，转过来以后拇指只再往下压一点；翻回来反过来，手背朝外以后拇指再展开成圆瓣。
    // 原来拇指原样带过转身，侧着那几帧拇指朝外甩成第三根手指、卷指鼓出一坨。
    // 转身时拇指、无名指、小指都照 palmTurn（翻掌一半时的样子：卷指贴紧掌面、拇指收在掌心那侧），侧着那几帧手是薄的、不鼓出一团。
    // 10-03：拇指在转身之前（手背还朝外时）就直接握到掌心里、
    // 就是掌心手最后的样子，转身时整块带过去、转过来以后拇指不再动；翻回来反过来 —— 拇指一直握着转回手背，手背朝外以后才松开。
    // 原来转身时拇指是 palmTurn 的「横贴」、转过来以后再往掌心里压，看起来是翻过去以后才握。
    const a1 = flipSafe(a), T = HT.POSES.palmTurn, grip = HT.clonePose(toPalm ? b : a).thumb;
    if (T) { const t = HT.clonePose(T); a1.ring = t.ring; a1.pinky = t.pinky; }
    a1.thumb = grip;
    const b1 = flipSafe(b, a1);
    const settle = { win: { thumb: toPalm ? [.25, 1] : [0, .7], index: [0, .8], middle: [.05, .85], ring: [0, .8], pinky: [0, .8], hand: [0, 1] }, lag: .1, ease: easeFinger };
    return [
      // 准备：去掌心时拇指要从手背那侧一路握进掌心（走得远，0.42 s，先于两指调直起步）；翻回来时拇指本来就握着，只调两指。
      { a, b: a1, dur: (toPalm ? .42 : .26) * k, opt: { win: { thumb: toPalm ? [0, .85] : [0, 1], index: toPalm ? [.25, 1] : [0, 1], middle: toPalm ? [.25, 1] : [0, 1], ring: [0, 1], pinky: [0, 1], hand: [0, 1] }, lag: .1, ease: easeFinger }, flip: 'prep' },
      { a: a1, b: b1, dur: .9 * k, opt: { win: { hand: [0, 1] }, lag: 0, ease: smoother }, flip: toPalm ? 'to' : 'back' },   // 转身两头慢、中间快：侧着的那几帧一闪而过
      { a: b1, b, dur: .36 * k, opt: settle, flip: 'settle' }
    ];
  }

  // ── 交叉：无量空处手印（10-05）—— 食指、中指交叉 ───────────────────────────
  // 第六版手印（10-06）两指都偏拇指那侧、交叉靠中指扭到侧面再勾过去（扭 −83°、中节 60°）：中指大扭转且勾着也算交叉（别的手型中指扭转都在 ±15° 内）。
  const crossed = P => P.index.spread - P.middle.spread > 30 || (P.middle.roll < -45 && P.middle.flex[1] > 30);   // 食指往小指那边、中指往拇指那边（双指并拢手 10、正常选择 1、第五版手印 62）
  // 两指并拢（交叉途中经过的那一刻）：整手朝向就是手印的朝向，食指的外展、扭转照手印，中指和食指平行贴着（外展一样），两指按滚轮停驻手微弯。
  // 不再为了让并拢的食指先对上手印方向去拧整手（原来画面里拧 −50° 再拧回）。
  // nearYaw：把整手的转身角换成离它最近的等价角（差 360° 的整数倍），从掌心手过来时按最短方向直接转过去，不先把手背转向人。
  function uncrossOf(P, nearYaw) {
    const q = HT.clonePose(P), W = HT.clonePose(HT.POSES.wheelrest);
    q.index = Object.assign(W.index, { spread: P.index.spread, roll: P.index.roll, fan: P.index.fan.slice() });
    q.middle = Object.assign(W.middle, { spread: P.index.spread });
    if (nearYaw != null) q.hand.yaw = sameYaw(P.hand.yaw, nearYaw);
    return q;
  }
  const sameYaw = (yaw, near) => yaw + 360 * Math.round((near - yaw) / 360);
  const withYaw = (P, yaw) => { const q = HT.clonePose(P); q.hand.yaw = yaw; return q; };
  // total：进出手印一整段的时长（实际秒数）。定 0.5 s ——
  // 和透视张到目标大小同时（C# DesktopRevealRenderer.OpeningDurationSeconds 等，四种展开方式都是 0.5 s）。
  // dip：途中食指指根、中节往掌心多弯一点给中指让路（整段按 sin 起落，两头为零、中间最深）；不让的话中指扭着勾过去时
  // 两根胖手指在指节附近多挤进去约 3 单位（三维穿模比两头深），12 以上各手型都不比两头深，取原交叉段的 [16, 6, 0]。
  // total 10-07 又改 0.5 → 0.4 s（；透视展开仍 0.5 s，手印先结好）。
  const CROSS = { total: .4, dip: [16, 6, 0] };
  // 进出手印一整段：
  // 不再拆成「并拢」「交叉」两段（原来中指最后 0.19 s 才猛地勾过去），整手和所有手指按同一条缓动从头变到尾、同时进行；
  // 食指、中指走二次贝塞尔 —— 两头是出发姿势和手印，正中间（s = 0.5）正好经过两指并拢 U：中指先和食指并上、再从外面勾过去，
  // 不从食指身体里穿过去，速度处处连续。四指屈曲不低于 −8°（不反折）。
  function voidLeg(from, U, to) {
    const fn = u => {
      const s = easeFinger(u), P = HT.clonePose(to);
      const line = (x, y) => x + (y - x) * s;
      const bez = (x, y, m) => (1 - s) * (1 - s) * x + 2 * s * (1 - s) * (2 * m - (x + y) / 2) + s * s * y;
      for (const k of ['yaw', 'pitch', 'roll', 'twist']) P.hand[k] = line(from.hand[k] || 0, to.hand[k] || 0);
      for (const f of FINGERS) {
        const A = from[f], B = to[f], M = U[f], mix = f === 'index' || f === 'middle' ? (x, y, j) => bez(x, y, j) : (x, y) => line(x, y);
        P[f].spread = mix(A.spread, B.spread, M.spread);
        P[f].roll = mix(A.roll, B.roll, M.roll);
        P[f].flex = A.flex.map((v, j) => mix(v, B.flex[j], M.flex[j]));
        P[f].fan = A.fan.map((v, j) => mix(v, B.fan[j], M.fan[j]));
        P[f].wag = line(A.wag || 0, B.wag || 0);
        if (f !== 'thumb') P[f].flex = P[f].flex.map(v => Math.max(v, -8));
      }
      const k = Math.sin(Math.PI * clamp01(u));
      for (let j = 0; j < 3; j++) P.index.flex[j] += CROSS.dip[j] * k;
      return P;
    };
    return { a: from, b: to, dur: CROSS.total, fn, opt: {}, U, ch: { groups: [FINGERS.slice()] } };
  }

  /* 分拍、每拍时长的比例都不变，整段按 1.75 倍速播。
   * 各拍的时长仍按上面的规则算（那是 1 倍速下看得清每一拍的节奏），plan() 最后统一除以 SPEED；光标态的循环由 hand-toon-states.js 同样加速。 */
  const SPEED = 1.75;

  /* 两个姿势之间的完整切换：有翻掌就拆成「回到双指并拢手」+「翻」两段。
   * opt.gap：组间停一拍；opt.dur：总时长（不给按关节改变量算，给了就是实际秒数、不再加速）；
   * opt.speed：倍速（默认 SPEED；光标态自己整体加速的循环传 1，免得加速两次）。返回 { dur, legs, at(t) }。 */
  function plan(A, B, opt = {}) {
    const a = pose(A), b = pose(B);
    let legs, fixed = false;
    // 进出无量空处手印：一整段（voidLeg），整手按最短方向直接转到手印朝向，转手和动手指同时进行，固定 CROSS.total 秒（实际时间）。
    if (crossed(b) && !crossed(a)) {
      const U = uncrossOf(b, a.hand.yaw);
      legs = [Object.assign(voidLeg(a, U, withYaw(b, U.hand.yaw)), { cross: 'in' })];
      fixed = true;
    }
    else if (crossed(a) && !crossed(b)) {
      const U = uncrossOf(a, b.hand.yaw), L = voidLeg(b, U, withYaw(a, U.hand.yaw));
      legs = [{ a: L.b, b, dur: L.dur, fn: u => L.fn(1 - u), opt: {}, U, cross: 'out', ch: L.ch }];
      fixed = true;
    }
    else legs = baseLegs(a, b, opt);
    if (opt.dur) { const s = opt.dur / legs.reduce((x, l) => x + l.dur, 0); legs.forEach(l => l.dur *= s); }
    else if (!fixed) { const sp = opt.speed ?? SPEED; legs.forEach(l => l.dur /= sp); }
    const dur = legs.reduce((x, l) => x + l.dur, 0);
    const at = t => {
      if (t <= 0) return HT.clonePose(legs[0].a);
      for (const l of legs) { if (t < l.dur) return l.fn ? l.fn(t / l.dur) : HT.between(l.a, l.b, t / l.dur, l.opt); t -= l.dur; }
      return HT.clonePose(legs[legs.length - 1].b);
    };
    return { dur, legs, at, from: a, to: b };
  }
  // 不涉及交叉的切换（一律 1 倍速的时长，plan() 再整体加速）。
  function baseLegs(a, b, opt, flipK = 1) {
    const legs = [], W = pose('wheelrest');
    const pa = isPalm(a), pb = isPalm(b);
    if (pa && pb) legs.push(simpleLeg(a, b, opt));
    else if (!pa && pb) { if (!near(a, W)) legs.push(simpleLeg(a, W, opt)); legs.push(...flipLegs(legs.length ? W : a, b, true, flipK)); }
    else if (pa && !pb) { legs.push(...flipLegs(a, W, false, flipK)); if (!near(W, b)) legs.push(simpleLeg(W, b, opt)); }
    else if (rollVia(a, b).length) {
      const m = HT.clonePose(a), fs = rollVia(a, b);
      for (const f of fs) { m[f].flex = [Math.min(a[f].flex[0], 12), 6, 4]; }
      const ch = choreograph(a, m, opt);
      legs.push({ a, b: m, dur: ch.dur, opt: { win: ch.win, roll: ch.roll, order: ch.order, lag: ch.lag, ease: easeFinger }, ch }, simpleLeg(m, b, opt));
    }
    else if (needsThumbVia(a, b)) {
      const m = HT.clonePose(a); m.thumb = HT.clonePose(HT.POSES.normal).thumb;
      legs.push({ a, b: m, dur: .34, opt: { win: { thumb: [0, 1] }, lag: .1, ease: easeFinger }, ch: { groups: [['thumb']] } }, simpleLeg(m, b, opt));
    }
    else legs.push(simpleLeg(a, b, opt));
    return legs;
  }
  function simpleLeg(a, b, opt) {
    const ch = choreograph(a, b, opt);
    return { a, b, dur: opt.legDur || ch.dur, opt: { win: ch.win, roll: ch.roll, order: ch.order, lag: ch.lag, ease: easeFinger }, ch };
  }
  const jointDelta = (qa, qb) => Math.max(Math.abs(qa.spread - qb.spread), ...[0, 1, 2].map(j => Math.abs(qa.flex[j] - qb.flex[j])), ...[1, 2].map(j => Math.abs(qa.fan[j] - qb.fan[j])));
  function near(a, b) { for (const f of FINGERS) if (jointDelta(a[f], b[f]) > 1) return false; return Math.abs((a.hand.yaw || 0) - (b.hand.yaw || 0)) < 1; }

  /* 往返循环：停在 A → 切到 B → 停 → 切回 A。holdA、holdB 秒（1 倍速下的秒数，和切换一起按 opt.speed 加速）。 */
  function loop(A, B, holdA = .6, holdB = .6, opt = {}) {
    const sp = opt.speed ?? SPEED, legOpt = o => Object.assign({ speed: sp }, o);
    holdA /= sp; holdB /= sp;
    const go = plan(A, B, legOpt(opt.go || opt)), back = plan(B, A, legOpt(opt.back || opt)), cycle = holdA + go.dur + holdB + back.dur;
    return { cycle, go, back, at(t) { t = ((t % cycle) + cycle) % cycle; if (t < holdA) return HT.clonePose(go.from); t -= holdA; if (t < go.dur) return go.at(t); t -= go.dur; if (t < holdB) return HT.clonePose(go.to); return back.at(t - holdB); } };
  }

  const api = { NODES, NODE, VARIANT, C_CLOSED, SPEED, CROSS, pose, classify, choreograph, plan, loop, isPalm, crossed, visible, easeFinger };
  if (typeof module === 'object' && module.exports) module.exports = api; else root.HandToonSwitch = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
