/* 三渲二烘帧（2026-10-04，卡通手光标主题规格 §3）：在无界面浏览器里把静止帧、循环、按键取帧、组间过渡逐帧画成透明 PNG，
 * 一帧一个文件 POST 回 serve.py 的输出目录；裁切、去重、拼图集、写清单、按预算取舍都由 bake.py 做。
 * 画法照动效台 drawTo：FX.resolveSwing → 纸上的墨（below）→ 手（HandToonView.draw）→ 动作提示（above）。
 * 取景：以这一帧的锚点为原点 —— 锚点落在画布像素 (ax, ay) 的格角上，同一片段每帧都在这一点；正视（yaw = pitch = roll = 0）、透明底、超采样 4；
 * 比例 = 母版 master（像素 / 程序单位）÷ 6.74（画幅单位 / 程序单位）。画布范围 = 片段所有帧的外框（HT.box ∪ FX.box，相对各帧锚点）+ 12 单位；
 * 哪一帧的不透明像素碰到画布边，就把那一边再放宽 24 单位、整段重画（裁掉的边一定出不了这一步）。
 * 地址栏参数：fps、master、only（逗号分隔的片段名）、plan=1（只算帧数和画布，另按 sample 隔帧抽画几张给 bake.py 估体积，不出正式帧）、
 * fxMinPx / fxRef（动作提示黑芯在 renderScale = fxRef 下最细多少屏幕像素，默认 1.2 / 1.4；fxMinPx=0 就照动效台原粗细）。
 * 动作提示加粗（10-04）：动效台的提示线宽是给大画面定的，缩到光标尺寸后 I 型光标、准心、点击线、墨迹只剩不到 1 像素。
 * 这里不改 hand-toon-fx.js（动效台大画面不该变），只在画进帧之前把每条提示线的黑芯抬到最细 fxMinPx·6.74/fxRef 画幅单位，
 * 白边保持原宽（不跟着放宽，原因见 thick() 上面的注释）；本来就够粗的（问号）不动。手的外描边、里线、笔本身不动。 */
'use strict';
(async () => {
  const HT = HandToon, SW = HandToonSwitch, FX = HandToonFx, HS = HandToonStates;
  // 10-05：整体 1.75 倍速（hand-toon-switch.js 的 SPEED）。过渡 SW.plan 已经按它算好时长；循环在这里按 1 倍速的函数取 t·SPEED 那一刻，周期除以它。
  const SPEED = SW.SPEED;
  const q = new URLSearchParams(location.search);
  const FPS = +q.get('fps') || 48, MASTER = +q.get('master') || 2.5, LAB_PER_APP = 6.74, K = MASTER / LAB_PER_APP;
  const SS = 4, MARGIN = 12, GROW = 24, HELP_U = .5;   // HELP_U：问号淡入完（u ≥ 0.12）、升到顶（u ≥ 0.5）、还没开始淡出（u ≤ 0.8）的第一刻
  const ONLY = q.get('only') ? new Set(q.get('only').split(',').map(s => s.trim()).filter(Boolean)) : null;
  const PLAN = q.get('plan') === '1', SAMPLE = Math.max(1, Math.round(+q.get('sample') || 6));
  const TAU = Math.PI * 2, smooth = x => x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x), lerp = (a, b, u) => a + (b - a) * u;
  // 动作提示的最细黑芯（画幅单位）：renderScale R 下每画幅单位 R / 6.74 屏幕像素。
  const FX_MIN_PX = q.has('fxMinPx') ? Math.max(0, +q.get('fxMinPx') || 0) : 1.2, FX_REF = +q.get('fxRef') || 1.4, FX_MIN_W = FX_MIN_PX * LAB_PER_APP / FX_REF;
  const HALO_DEFAULT = 5;   // FX.paint 里 halo: true 的白边宽（画幅单位），放宽白边时要换成具体数
  // 一条提示线 → 加粗后的副本：线（stroke）比黑芯宽度，点（dot）比直径；系数 = max(1, 最细 / 原宽)。笔（type 'pen'）原样。
  // 白边保持原宽，不跟着加粗：白边乘同一系数时准心四臂、I 型光标的帽会把手的外描边盖掉 1–3 像素（10-04 审查），
  // 违背 hand-toon-fx.js 里「白边不去啃手的外轮廓」「四臂不碰手指」的本意。
  function thick(q) {
    const w = q.type === 'stroke' ? q.w : q.type === 'dot' ? 2 * q.r : 0;
    if (!w || w >= FX_MIN_W) return q;
    const o = Object.assign({}, q);
    if (q.type === 'stroke') o.w = FX_MIN_W; else o.r = FX_MIN_W / 2;
    if (q.halo) o.halo = typeof q.halo === 'number' ? q.halo : HALO_DEFAULT;
    return o;
  }
  const thickFx = f => f.fx ? Object.assign({}, f, { fx: f.fx.map(thick) }) : f;
  // 各提示的系数（清单里记下来）：I 型光标、准心、点击线、问号（线 / 点）、纸上的墨。
  const FX_FACTORS = (() => {
    const of = q => +(thick(q).type === 'dot' ? thick(q).r / q.r : thick(q).w / q.w).toFixed(3);
    const qq = FX.question([0, 0], HELP_U);
    return { ibeam: of(FX.ibeam([0, 0], true)[0]), cross: of(FX.cross([0, 0], .5)[0]), click: of(FX.click([0, 0], 1)[0]),
      question: of(qq[0]), questionDot: of(qq[1]), ink: of(FX.pen(1).fx.find(x => x.paper)) };
  })();
  // 笔的静止帧和循环第 0 帧取落笔那一刻 t0：lift 从 1 落到 0 的最早时刻。hand-toon-fx.js 的落笔段是 [0, PEN.start) 的 smoothstep，
  // 所以 t0 = PEN.start（0.1 s，node 逐毫秒核过 lift(t0) = 0、lift(t0 − 1 ms) > 0）；此刻笔尖压在锚点上（落笔回弹的余量 shift.y ≈ +1.35 画幅单位）。
  const PEN_T0 = FX.PEN.start;
  { const m = FX.penMotion(PEN_T0); if (Math.hypot(m.shift[0], m.shift[1]) > 2) throw new Error('落笔那一刻笔尖离锚点太远：' + m.shift.join(', ')); }
  // serve.py 的监听队列只有 5，同时发太多会被拒：最多 4 个一起发，失败的歇一下重发。
  async function save(name, body) {
    for (let k = 0; ; k++) {
      try { const r = await fetch('/__save?name=' + encodeURIComponent(name), { method: 'POST', body }); if (r.ok) return; throw new Error('HTTP ' + r.status); }
      catch (e) { if (k >= 5) throw new Error('保存失败 ' + name + '：' + (e && e.message || e)); await new Promise(ok => setTimeout(ok, 50 * (k + 1))); }
    }
  }
  const fileOf = id => id.replace(/[.>]/g, '-');

  // ── 组：静止姿势 + 锚点类型（规格 §2）；锚点 = hotPoint(SW.pose(姿势), 类型) 的 xy，笔是 FX.PEN.tip ──
  const GROUPS = {
    N: { pose: 'normal', hot: 'index' }, L: { pose: 'click', hot: 'index' }, G: { pose: 'open', hot: 'normalIndex' }, F: { pose: 'fist', hot: 'normalIndex' },
    T: { pose: 'typing', hot: 'index' }, X: { pose: 'text', hot: 'gap' }, C: { pose: 'precision', hot: 'vgap' }, M: { pose: 'zoomPinch', hot: 'pinch' },
    Z: { pose: 'pinch', hot: 'pinch' }, W: { pose: 'wheelrest', hot: 'origin' }, Pa: { pose: 'palm', hot: 'palm' }, P: { pose: null, hot: 'pen' },
    // 透视时的无量空处手印，热点在食指尖。
    V: { pose: 'voidSign', hot: 'index' }
  };
  const HANDS = ['N', 'L', 'G', 'F', 'T', 'X', 'C', 'M', 'Z', 'W', 'Pa'];
  for (const g of Object.keys(GROUPS)) { const G = GROUPS[g]; G.anchor = G.hot === 'normalIndex' ? HS.hotPoint(SW.pose('normal'), 'index').slice(0, 2) : G.pose ? HS.hotPoint(SW.pose(G.pose), G.hot).slice(0, 2) : FX.PEN.tip.slice(); }
  const anchor = g => GROUPS[g].anchor;
  // 抓握始终沿用正常选择的食指尖落点，不再把手移到掌心；黑芯白边的小点标出真实点击位置。
  const isGrab = g => g === 'G' || g === 'F';
  const grabDot = (at, alpha = 1) => alpha > 0 ? [{ type: 'dot', at, r: 7.2, alpha, halo: true }] : null;

  // ── 片段 ──
  const hand = (pose, fx) => ({ pose, fx: fx && fx.length ? fx : null, rot: 0, shift: [0, 0], swing: null });
  const pen = t => { const f = FX.pen(t); return { pose: null, fx: f.fx, rot: 0, shift: f.shift, swing: null }; };
  const clips = [];
  const add = c => { if (!ONLY || ONLY.has(c.id)) clips.push(Object.assign({ file: fileOf(c.id) }, c)); };
  const rest = (id, group, f, extra = {}) => add(Object.assign({ id, type: 'rest', group, frames: [{ f, anchor: anchor(group) }] }, extra));
  // 组静止帧：过渡的最后一帧就是它；G/F 带点击定位点，其余不带动作提示。
  for (const g of HANDS) rest('rest.' + g, g, hand(SW.pose(GROUPS[g].pose), isGrab(g) ? grabDot(anchor(g)) : null));
  rest('rest.V', 'V', hand(SW.pose(GROUPS.V.pose)));
  rest('rest.P', 'P', pen(PEN_T0), { t0: PEN_T0 / SPEED });   // 落笔那一刻：笔尖压在热点上（原来取 t = 0，那时笔抬着，笔尖在热点上方约 3.7 母版像素）；t0 记实际秒数
  // 各态自己的静止帧（带动作提示）：帮助的问号取完整可见的一刻；文本的 I 型光标亮着；精确选择的准心取中间大小。
  { const P = SW.pose('normal'), tip = HS.hotPoint(P, 'index'); rest('rest.help', 'N', hand(P, FX.question([tip[0], tip[1]], HELP_U)), { u: HELP_U }); }
  rest('rest.text', 'X', hand(SW.pose('text'), FX.ibeam(anchor('X'), true)));
  rest('rest.cross', 'C', hand(SW.pose('precision'), FX.cross(anchor('C'), .5)), { k: .5 });
  // 循环：N = round(周期 × fps)，第 i 帧 t = (t0 + i·周期/N) mod 周期（不含 t0 + 周期那一帧，首尾无缝）；t0 默认 0，
  // 笔从落笔那一刻起（第 0 帧 = rest.P，C# 把它换成静止帧那一块）。
  const loop = (id, group, cycle, fn, t0) => {
    const n = Math.round(cycle * FPS);
    add({ id, type: 'loop', group, cycle, t0, frames: Array.from({ length: n }, (_, i) => {
      let t = ((t0 || 0) + i * cycle / n) % cycle; if (cycle - t < 1e-9) t = 0;
      return { f: fn(t), anchor: anchor(group), t };
    }) });
  };
  // 周期、t0 都是实际秒数（1 倍速的 ÷ SPEED），fn 收到的 t 也是实际秒数，换回 1 倍速的时刻再取帧。
  loop('loop.no', 'N', 1.0 / SPEED, t => { const P = SW.pose('normal'); P.index.wag = 7 * Math.sin(t * SPEED / 1.0 * TAU); return hand(P); });
  // loop.busy：原来忙的快敲（10-05 起给程序里的「正在打字」用）；忙、在后台工作都用 loop.bgBusy 的五指慢敲。
  loop('loop.busy', 'T', .9 / SPEED, t => hand(HS.busyFrame(t * SPEED)));
  loop('loop.bgBusy', 'T', 1.4 / SPEED, t => hand(HS.typeFrame(t * SPEED)));
  loop('loop.pen', 'P', FX.PEN.cycle / SPEED, t => pen(t * SPEED), PEN_T0 / SPEED);
  // 文本（I 型光标要更明显地闪）：C 型手不动，C 口里的 I 型光标亮 0.53 s、灭 0.53 s（HS.BLINK，按实际时间、不加速）。
  // 第 0 帧（亮）和 rest.text 同画面，灭的那半轮和 rest.X 同画面；逐字节相同的帧只存一份，图集里只有两块图。
  loop('loop.text', 'X', HS.BLINK, t => hand(SW.pose('text'), FX.ibeam(anchor('X'), t < HS.BLINK / 2)));
  // 按键取帧：链接手食指勾 0 → 1（11 帧，七成以上带点击线，点击线围着点击点 = 锚点）；放大镜捏住 → L（13 帧，照 magFrame 的张开段，不含落稳过冲）。
  add({ id: 'scrub.hook', type: 'scrub', group: 'L', frames: Array.from({ length: 11 }, (_, i) => {
    const k = i / 10, P = SW.pose('click'); for (let j = 0; j < 3; j++) P.index.flex[j] += HS.HOOK[j] * k;
    return { f: hand(P, k > .7 ? FX.click(anchor('L'), k) : null), anchor: anchor('L'), k };
  }) });
  // 10-05 第二版：正常选择点按（空白处点击）—— 正常手食指勾 0 → 1（11 帧，幅度 HS.TAP，七成以上带点击线，点击线围着锚点、顺着正常手食指的方向）。
  { const dir = HS.indexDir(SW.pose('normal'));
    add({ id: 'scrub.tap', type: 'scrub', group: 'N', frames: Array.from({ length: 11 }, (_, i) => {
      const k = i / 10, P = SW.pose('normal'); for (let j = 0; j < 3; j++) P.index.flex[j] += HS.TAP[j] * k;
      return { f: hand(P, k > .7 ? FX.click(anchor('N'), k, dir) : null), anchor: anchor('N'), k };
    }) }); }
  add({ id: 'scrub.mag', type: 'scrub', group: 'M', frames: Array.from({ length: 13 }, (_, i) => {
    const s = i / 12; return { f: hand(HT.between(SW.pose('zoomPinch'), SW.pose('magnifier'), s, { win: { index: [0, 1], thumb: [0, 1], hand: [0, 1] }, lag: .04 })), anchor: anchor('M'), k: s };
  }) });
  // 过渡：锚点按 smoothstep 从 A 到 B；进出 G/F 时定位点随之淡入淡出，G↔F 始终显示。
  const transition = (A, B) => {
    if (A === B || (ONLY && !ONLY.has('tr.' + A + '>' + B))) return;
    const pl = SW.plan(SW.pose(GROUPS[A].pose), SW.pose(GROUPS[B].pose)), dur = pl.dur, n = Math.ceil(dur * FPS - 1e-6), a = anchor(A), b = anchor(B);
    add({ id: 'tr.' + A + '>' + B, type: 'transition', group: B, from: A, to: B, duration: dur, legs: pl.legs.length, frames: Array.from({ length: n + 1 }, (_, i) => {
      const t = i * dur / n, k = smooth(t / dur);
      const at = [lerp(a[0], b[0], k), lerp(a[1], b[1], k)];
      return { f: hand(i === n ? HT.clonePose(pl.to) : pl.at(t), grabDot(at, lerp(isGrab(A) ? 1 : 0, isGrab(B) ? 1 : 0, k))), anchor: at, t };
    }) });
  };
  for (const A of HANDS) for (const B of HANDS) transition(A, B);
  // 无量空处手印：只烘各手组 → V 的单向过渡；退出透视时程序把同一段倒着播回去（不另烘 V → 各组）。
  for (const A of HANDS) transition(A, 'V');
  if (ONLY) { const got = new Set(clips.map(c => c.id)), miss = [...ONLY].filter(x => !got.has(x)); if (miss.length) throw new Error('没有这些片段：' + miss.join(', ')); }

  // ── 画布：片段所有帧的外框（相对各帧锚点，画幅单位）+ 余量 ──
  function frameBox(f) {
    let b = null;
    const grow = r => { b = b ? [Math.min(b[0], r[0]), Math.min(b[1], r[1]), Math.max(b[2], r[2]), Math.max(b[3], r[3])] : r.slice(); };
    if (f.pose) { const r = HT.box(f.pose), s = f.shift; grow([r[0] + s[0], r[1] + s[1], r[2] + s[0], r[3] + s[1]]); }
    if (f.fx) { const r = FX.box(f); if (r) grow(r); }
    return b;
  }
  for (const c of clips) {
    let r = [Infinity, Infinity, -Infinity, -Infinity];
    for (const fr of c.frames) {
      const b = frameBox(fr.f); if (!b) throw new Error(c.id + ' 有一帧什么都没有');
      r = [Math.min(r[0], b[0] - fr.anchor[0]), Math.min(r[1], b[1] - fr.anchor[1]), Math.max(r[2], b[2] - fr.anchor[0]), Math.max(r[3], b[3] - fr.anchor[1])];
    }
    c.rel = r; c.margin = [MARGIN, MARGIN, MARGIN, MARGIN];   // 左、上、右、下（画幅单位）
  }
  const layout = c => { const m = c.margin; c.ax = Math.ceil((m[0] - c.rel[0]) * K); c.ay = Math.ceil((m[1] - c.rel[1]) * K); c.W = c.ax + Math.ceil((c.rel[2] + m[2]) * K); c.H = c.ay + Math.ceil((c.rel[3] + m[3]) * K); };
  clips.forEach(layout);

  // ── 画一帧（照动效台 drawTo；整幅转角不烘进帧，渲染时绕热点转）──
  const glc = document.createElement('canvas'); glc.width = glc.height = 16;
  const V = HandToonView.create(glc, { palmRes: 3 });
  const cv = document.createElement('canvas'), ctx = cv.getContext('2d', { willReadFrequently: true });
  function drawFrame(c, fr) {
    const W = c.W, H = c.H, an = fr.anchor, view = { box: [an[0] - c.ax / K, an[1] - c.ay / K, W / K, H / K], pivot: [an[0], an[1], 0] };
    const f = FX.resolveSwing(Object.assign({}, fr.f, { rot: 0 }), view.pivot);
    if (f.rot) throw new Error(c.id + '：帧里带了整幅转角（应由 渲染时绕热点转）');
    const sh = f.shift || [0, 0], box = [view.box[0] - sh[0], view.box[1] - sh[1], view.box[2], view.box[3]], pivot = [view.pivot[0] - sh[0], view.pivot[1] - sh[1], 0];
    // 正视、不转：画幅点 → 画布像素只是平移加缩放；fixed（纸上的墨）按没平移的取景算。
    // 直接从锚点换算，避免不同片段画布大小造成浮点舍入，让同一落点的圆点边缘保持一致。
    const toPx = (p, fixed) => [(p[0] - an[0] + (fixed ? 0 : sh[0])) * K + c.ax, (p[1] - an[1] + (fixed ? 0 : sh[1])) * K + c.ay];
    const unit = K;
    ctx.clearRect(0, 0, W, H);
    const fx = thickFx(f);   // 动作提示按光标尺寸加粗（见文件头）
    if (f.fx) FX.paint(ctx, fx, toPx, unit, 'below');
    if (f.pose) { V.draw(HT.scene(f.pose), { box, pivot, roll: 0, yaw: 0, pitch: 0, ss: SS }); ctx.drawImage(glc, 0, 0); }
    if (f.fx) FX.paint(ctx, fx, toPx, unit, 'above');
  }
  // 哪几条边上有不透明像素：[左, 上, 右, 下]
  function touches(W, H) {
    const has = d => { for (let i = 3; i < d.length; i += 4) if (d[i]) return true; return false; };
    return [has(ctx.getImageData(0, 0, 1, H).data), has(ctx.getImageData(0, 0, W, 1).data), has(ctx.getImageData(W - 1, 0, 1, H).data), has(ctx.getImageData(0, H - 1, W, 1).data)];
  }
  const blobOf = () => new Promise((ok, no) => cv.toBlob(b => b ? ok(b) : no(new Error('toBlob 失败')), 'image/png'));   // toBlob 调用时就拷下画布，之后接着画下一帧不影响

  // ── 逐段画、逐帧存 ──
  const dbg = V.gl.getExtension('WEBGL_debug_renderer_info'), gpu = dbg ? V.gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : V.gl.getParameter(V.gl.RENDERER);
  const t0 = performance.now(), regrown = [];
  let renderMs = 0, frames = 0, firstMs = 0;
  const pending = new Set();
  const post = (name, blob) => { const p = save(name, blob).finally(() => pending.delete(p)); pending.add(p); return p; };
  for (let ci = 0; ci < clips.length; ci++) {
    const c = clips[ci], pick = c.frames.map((_, i) => !PLAN || i % SAMPLE === 0 || i === c.frames.length - 1);
    for (let attempt = 0; ; attempt++) {
      cv.width = glc.width = c.W; cv.height = glc.height = c.H;
      const blobs = []; let grown = false;
      for (let i = 0; i < c.frames.length; i++) {
        if (!pick[i]) continue;
        const s = performance.now();
        drawFrame(c, c.frames[i]);
        const e = touches(c.W, c.H), ms = performance.now() - s;
        if (frames === 0) firstMs = ms; else renderMs += ms;   // 第一帧含着色器编译，单独记
        frames++;
        if (e.some(Boolean)) {
          if (attempt >= 4) throw new Error(c.id + ' 第 ' + i + ' 帧放宽 4 次还碰边');
          e.forEach((v, k) => { if (v) c.margin[k] += GROW; }); layout(c); grown = true; regrown.push(c.id + '#' + i + ':' + e.map(Number).join('')); break;
        }
        blobs.push([i, blobOf()]);
      }
      if (grown) continue;
      for (const [i, bp] of blobs) { post((PLAN ? 's_' : 'f_') + c.file + '_' + String(i).padStart(3, '0') + '.png', await bp); while (pending.size >= 4) await Promise.race(pending); }
      break;
    }
    document.title = `${ci + 1}/${clips.length} ${c.id}`;
    if (ci % 4 === 3) await new Promise(r => setTimeout(r, 0));
  }
  await Promise.all(pending);
  const meta = {
    fps: FPS, masterScale: MASTER, labUnitsPerAppUnit: LAB_PER_APP, pxPerLabUnit: K, ss: SS, margin: MARGIN, plan: PLAN, sample: PLAN ? SAMPLE : 1, helpU: HELP_U,
    fx: { minCorePx: FX_MIN_PX, refRenderScale: FX_REF, minCoreLabUnits: +FX_MIN_W.toFixed(4), minCoreMasterPx: +(FX_MIN_W * K).toFixed(4), haloDefault: HALO_DEFAULT, factors: FX_FACTORS },
    penT0: PEN_T0,
    typingTaps: HS.BUSY_ORDER.length,   // 快敲（loop.busy）一轮敲几下：程序按打字速度一下键敲一下手指
    groups: Object.fromEntries(Object.entries(GROUPS).map(([g, G]) => [g, { pose: G.pose, hot: G.hot, anchor: G.anchor }])),
    clips: clips.map(c => {
      const o = { id: c.id, file: c.file, type: c.type, group: c.group, ax: c.ax, ay: c.ay, W: c.W, H: c.H, margin: c.margin, rel: c.rel, n: c.frames.length,
        frames: c.frames.map((fr, i) => ({ i, t: fr.t, k: fr.k, anchor: fr.anchor })) };
      for (const k of ['from', 'to', 'duration', 'cycle', 't0', 'u', 'k', 'legs']) if (c[k] != null) o[k] = c[k];
      return o;
    })
  };
  await save('meta.json', JSON.stringify(meta));
  await save('done.json', JSON.stringify({ frames, firstMs, renderMs, wallMs: performance.now() - t0, gpu, regrown, userAgent: navigator.userAgent }));
  document.title = 'done';
})().catch(e => window.__bakeFail(e));
