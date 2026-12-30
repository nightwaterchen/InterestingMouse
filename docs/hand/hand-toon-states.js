/* 鼠标手 · 三渲二的 32 个光标态（2026-09-29 按新样例重做；9-30 按手型节点重排动作）。
 * 每态对应一张样例（previews/redraw-20260928-v2/redrawn/states.json：手型 + 整幅转角），t = 0 就是样例那一帧，
 * 所以暂停在 0 s 时和样例一一对照；之后按各自的动作动。忙改用在后台工作的打字手，对照的样例也换成打字手那张。
 * 每态属于一个手型节点（hand-toon-switch.js 的 8 个节点），态与态之间的切换按节点之间的分拍规则走。
 * 新样例去掉了所有角标（箭头、问号、准心、I 型光标、笔），这里也只画手；热点在动效台上另画一个小准星标出来。
 * frame(t) → { pose（HandToon 姿势）, key（样例手型）, rot（整幅顺时针转角，度）, shift（整手平移，画幅单位） }。 */
(function (root) {
  'use strict';
  const HT = typeof HandToon !== 'undefined' ? HandToon : require('./hand-toon.js');
  const SW = typeof HandToonSwitch !== 'undefined' ? HandToonSwitch : require('./hand-toon-switch.js');
  const FX = typeof HandToonFx !== 'undefined' ? HandToonFx : require('./hand-toon-fx.js');
  const { clamp, lerp, ease } = HT.math;
  const TAU = Math.PI * 2;
  const wrap = (t, c) => ((t % c) + c) % c;
  const smooth = x => x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x);
  const K = name => SW.pose(name);
  const mix = (a, b, u, opt) => HT.between(a, b, u, opt);
  /* 下面各态的节奏照旧按 1 倍速写（数字都是原来定下的），
   * S() 把每一态整体按 SW.SPEED 倍速播：周期、热点时刻除以它，frame(t) 取 1 倍速下 t·SPEED 那一刻。 */
  const SPEED = SW.SPEED;
  /* 文本的 I 型光标照真的文字光标闪：亮 0.53 s、灭 0.53 s（Windows 默认的光标闪烁间隔），按实际时间、不跟着加速（要更明显地闪）。 */
  const BLINK = 1.06;
  /** 按下-停-回弹：0 → 1 → 0。 */
  function tap(t, cycle, at, down, hold, up) {
    const u = wrap(t, cycle) - at;
    if (u < 0) return 0;
    if (u < down) return smooth(u / down);
    if (u < down + hold) return 1;
    if (u < down + hold + up) return 1 - smooth((u - down - hold) / up);
    return 0;
  }
  const bend = (P, f, d) => { for (let j = 0; j < 3; j++) P[f].flex[j] += d[j]; return P; };

  /* 待机：卷着的手指极轻地起伏、拇指从根部呼吸；伸着的食指（热点）不动。每一项在 t = 0 都是 0，所以 0 s 就是样例那一帧。 */
  const wave = (a, ph) => Math.sin(a + ph) - Math.sin(ph);
  function idle(P, t, period = 3.2, amp = 1) {
    const a = t / period * TAU;
    ['middle', 'ring', 'pinky'].forEach((f, i) => { P[f].flex[0] += amp * 1.8 * wave(a, -.7 * i); P[f].flex[1] += amp * 1.2 * wave(a, -.7 * i - .5); });
    P.thumb.spread += amp * 1.4 * wave(a, .9); P.thumb.flex[0] += amp * .8 * wave(a, .7);
    return P;
  }
  /* 链接一族：食指勾下去——0.14 s 勾下、停 0.06 s、0.20 s 回弹（9-24 定的动效台节奏，10-05 起整体 1.75 倍速）；勾到七成以上时点击点四周冒出点击线（矢量版的点击特效，10-01 加回）。
   * 自定链接、备用、位置、个人选择都和链接选择一致：同一只链接手、同一勾指、同一点击特效，只是各自的节拍不同。 */
  // 10-01 照矢量版收成 [10, 18, 10] 以后，光标尺寸下指尖只走约 3.7 像素（1.4 倍），看不出点了。
  // 回到 9-24 的 [16, 30, 18]：指尖往下走约 9 像素，食指在画面上缩短三成，一眼看得出是点下去。
  const HOOK = [16, 30, 18];
  function linkFrame(key, t, cycle, at) {
    const k = tap(t, cycle, at, .14, .06, .20), P = bend(idle(K(key), t, cycle, .6), 'index', HOOK.map(v => v * k));
    return { pose: P, fx: k > .7 ? FX.click(tip2(K(key), 'index'), k) : null };   // 点击线围着点击点（没勾时的指尖 = 热点），不跟着勾下去的指尖走
  }
  const tip2 = (P, f) => { const p = tipOf(HT.scene(P), P, f); return [p[0], p[1]]; };
  /* 10-05 第二版：正常选择也点按 —— 节奏和链接一样（0.14 / 0.06 / 0.20，1.75 倍速），
   * 只是正常手的食指本来就弯着一点（5 / 9 / 0），同样的 HOOK 会多走一截（1.4 倍下约 13.6 像素），所以收成 TAP，指尖走得和链接点击一样远（约 9 像素）。 */
  const TAP = [12, 22, 14];
  // 食指朝外的方向（度，画面坐标 y 向下）：点击线顺着它往外迸。
  const indexDir = P => { const J = HT.scene(P).joints.index; return Math.atan2(J[3][1] - J[1][1], J[3][0] - J[1][0]) * 180 / Math.PI; };
  function normalFrame(t) {
    const k = tap(t, 3.2, 1.6, .14, .06, .20), P = bend(idle(K('normal'), t), 'index', TAP.map(v => v * k));
    return { pose: P, fx: k > .7 ? FX.click(tip2(K('normal'), 'index'), k, indexDir(K('normal'))) : null };
  }
  /* 往返一轮：停在样例姿势 → 松回 → 停 → 回到样例姿势。 */
  function roundTrip(t, cycle, hold, out, rest) {
    const u = wrap(t, cycle), back = cycle - hold - out - rest;
    if (u < hold) return { k: 1, phase: 'hold' };
    if (u < hold + out) return { k: 1 - (u - hold) / out, phase: 'out' };
    if (u < hold + out + rest) return { k: 0, phase: 'rest' };
    return { k: (u - hold - out - rest) / back, phase: 'in' };
  }
  const bump = x => .5 - .5 * Math.cos(clamp(x, 0, 1) * TAU);   // 0 → 1 → 0，两头都平
  // 文本选择：就是 C 型手，不再松回正常选择。C 口像捏着一根光标那样轻轻收一点再放开（食指往下、拇指往上各走一小段，
  // 口的正中——热点——几乎不动），卷着的三指极轻地起伏；手整只的微侧旋保持样例的样子。2.4 s 一轮。
  // 文本选择（10-01 严格照矢量版）：正常选择的手逐渐围成 C 型（食指从指根起逐节弯起来、拇指张开）→ 停住，C 口里的 I 型光标一闪一闪 → 收回正常选择。
  // 3.2 s 一轮，节奏照矢量版（围 0.7、停 1.5、收 0.6）略调：正常停 0.2 → 围成 C 0.8（新拇指更长，0.7 s 甩得太急）→ C 停 1.3（光标亮—灭—亮）→ 收回 0.7 → 正常停 0.2。
  // 过渡照矢量版的错拍：围成 C 时拇指先起步（0–60%）、食指晚一点（10–100%）且近节领先，食指在还直的时候先侧过来；
  // 收回时食指先松（0–86%）、拇指稍晚跟上（10–100%），两拍重叠、不整拍等待。停住时卷着的三指和拇指根照样轻轻起伏（两头为零，接得上）。
  const TEXT = { cycle: 3.2, rest: .2, enter: .8, hold: 1.3, exit: .7 };
  const TEXT_IN = { win: { thumb: [0, .6], index: [.1, 1], middle: [0, 1], ring: [0, 1], pinky: [0, 1], hand: [0, 1] }, roll: { thumb: [0, .6], index: [.1, .45] }, lag: .08 };
  const TEXT_OUT = { win: { index: [0, .86], thumb: [.1, 1], middle: [0, 1], ring: [0, 1], pinky: [0, 1], hand: [0, 1] }, roll: { index: [.5, .86], thumb: [.1, 1] }, lag: .06 };
  const breathe = (P, s, len) => idle(P, s, TEXT.cycle, .5 * Math.sin(Math.PI * clamp(s / len, 0, 1)));   // 两头为零的待机起伏
  function textFrame(t) {
    const u = wrap(t, TEXT.cycle), N = K('normal'), C = K('text');
    let s = u - TEXT.rest;
    if (s < 0) return { pose: N };
    if (s < TEXT.enter) return { pose: mix(N, C, s / TEXT.enter, TEXT_IN) };
    s -= TEXT.enter;
    if (s < TEXT.hold) { const P = breathe(C, s, TEXT.hold); return { pose: P, fx: FX.ibeam(gap2(C), wrap(s / SPEED, BLINK) < BLINK / 2) }; }   // s 是 1 倍速的时刻，闪烁按实际时间
    s -= TEXT.hold;
    if (s < TEXT.exit) return { pose: mix(C, N, s / TEXT.exit, TEXT_OUT) };
    return { pose: N };
  }
  const gap2 = P => { const p = hotPoint(P, 'gap'); return [p[0], p[1]]; };
  // 捏合（调整大小、分隔、手写）：捏住停 1.2 s → 食指先张开、拇指随后落回 → 正常选择 → 拇指先迎上去、食指三节往下卷压到拇指上。
  function pinchFrame(t) {
    const r = roundTrip(t, 2.6, 1.2, .45, .35), C = K('pinch'), N = K('normal');
    if (r.phase === 'hold') return C;
    if (r.phase === 'rest') return N;
    if (r.phase === 'out') return mix(C, N, 1 - r.k, { win: { index: [0, .8], thumb: [.15, 1] }, lag: .08 });
    return mix(N, C, r.k, { win: { thumb: [0, .75], index: [.1, 1] }, lag: .12 });
  }
  // 放大镜：C 型手的变体，模拟触屏两指放大 —— 拇指、食指指尖捏在一起 ↔ 张成 L，来回重复。t = 0 是样例的 L；
  // 合拢时拇指先迎上去、食指先把扭转做完（还直着）再往拇指那边卷，指尖碰上；张开时两指一起撑开（触屏放大就是两指同时分开），
  // 食指伸直以后才扭回去。1.8 s 一轮：L 停 0.2 → 合拢 0.6 → 捏住停 0.2 → 张开 0.6 → L 停 0.2。
  // 放大镜（10-01 照矢量版的动效）：伸直的食指和拇指只绕指根转 —— 指尖捏在一起 ↔ 张成 L，「捏合到展开」来回，模拟触屏两指放大。
  // t = 0 是捏住。2.6 s 一轮，停顿比例照矢量版（L 停得久、捏住只停一下）：捏住 0.2 → 两指一起张开 0.6（到 L 时略微过冲落稳）→ L 停 1.0 → 合拢 0.6（拇指先迎）→ 捏住 0.2。
  const MAG = { pinch: .2, open: .6, hold: 1.0, close: .6 };
  MAG.cycle = MAG.pinch * 2 + MAG.open + MAG.hold + MAG.close;
  const zoomKey = () => HT.POSES.zoomPinch ? 'zoomPinch' : 'cClosed';
  function magFrame(t) {
    const u = wrap(t, MAG.cycle), L = K('magnifier'), C = K(zoomKey());
    let s = u - MAG.pinch;
    if (s < 0) return C;
    if (s < MAG.open) return mix(C, L, s / MAG.open, { win: { index: [0, 1], thumb: [0, 1], hand: [0, 1] }, lag: .04 });
    s -= MAG.open;
    if (s < MAG.hold) {   // 落稳：两指各自多张 2.5° 再回来（食指晚 0.05 s），0.3 s 内衰减完
      const os = (x, d) => x < d ? 0 : 2.5 * Math.sin((x - d) / .3 * Math.PI) * Math.exp(-(x - d) / .12) * (x - d < .3 ? 1 : 0);
      L.thumb.spread -= os(s, 0); L.index.spread += os(s, .05); return L;
    }
    s -= MAG.hold;
    if (s < MAG.close) return mix(L, C, s / MAG.close, { win: { thumb: [0, .9], index: [.08, 1], hand: [0, 1] }, lag: .04 });
    return C;
  }
  // 抓紧：握拳停住 → 0.16 s 松开 → 张开停一下 → 0.22 s 握紧（小指先收、拇指最后扣上）。
  function grabFrame(t) {
    const u = wrap(t, 2.4), O = K('open'), Fi = K('fist');
    if (u < 1.68) return idle(Fi, t, 2.4, .4);
    if (u < 1.84) return mix(Fi, O, (u - 1.68) / .16, { win: { thumb: [0, .6], index: [0, .8], middle: [.05, .85], ring: [.1, .9], pinky: [.15, 1] }, lag: .05, ease: x => ease(x, .2) });
    if (u < 2.18) return O;
    return mix(O, Fi, (u - 2.18) / .22, { win: { pinky: [0, .7], ring: [.05, .75], middle: [.1, .8], index: [.15, .85], thumb: [.3, 1] }, lag: .06, ease: x => ease(x, .2) });
  }
  // 打字：手指按顺序敲下，邻指被腱带着动一点。在后台工作是从容的五指（1.4 s 一轮）；忙是同一只手敲得又快又密（0.9 s 一轮）。
  function typeFrame(t, cycle = 1.4, order = [['index', 0], ['middle', .28], ['ring', .56], ['pinky', .84], ['thumb', 1.12]], tapT = [.09, .02, .16], amp = 1) {
    const P = K('typing'), F = HT.FINGERS;
    for (const [f, t0] of order) {
      const k = tap(t, cycle, t0, ...tapT) * amp;
      if (f === 'thumb') { P.thumb.flex[0] += 8 * k; continue; }
      bend(P, f, [12 * k, 6 * k, 3 * k]);
      const i = F.indexOf(f); for (const n of [F[i - 1], F[i + 1]]) if (n && n !== 'thumb') P[n].flex[0] += 3 * k;
    }
    return P;
  }
  const BUSY_ORDER = [['index', 0], ['ring', .14], ['middle', .28], ['pinky', .42], ['index', .56], ['thumb', .7]];
  const busyFrame = t => typeFrame(t, .9, BUSY_ORDER, [.08, .02, .1], 1.7);   // 敲得深：每下压到手高的 5–8%，实际光标尺寸下也看得出是在敲
  // 滚轮停驻：双指并拢手停住 → 回到正常选择 → 停 → 从标准手分拍切过来（收拇指 → 食指转正 → 中指抬起，组间停一拍）。
  const WHEEL = SW.loop('wheelrest', 'normal', .6, .35, { speed: 1, back: { gap: .1 } });   // 1 倍速造好，S() 再整体加速
  // 滚轮八向：掌心手停住（沿两指方向轻轻一送一回）→ 翻回双指并拢手 → 停 → 从双指并拢手绕竖直中轴翻到掌心。
  const PAN = SW.loop('palm', 'wheelrest', 1.1, .35, { speed: 1 });
  function panFrame(t) {
    const u = wrap(t, PAN.cycle), push = u < 1.1 ? -3 * Math.sin(Math.PI * u / 1.1) : 0;
    return { pose: PAN.at(t), shift: [0, push] };   // 平移在手自己的画面里（整幅转角另加），所以总是沿两指的方向
  }

  const S = (id, cn, en, code, key, rot, cycle, hot, group, gesture, note, frame, extra = {}) => ({ id, cn, en, code, key, rot, cycle: cycle / SPEED, hot, group, gesture, note, node: extra.node, sample: extra.sample || id, hotAt: (extra.hotAt || 0) / SPEED, frame: t => Object.assign({ key, rot, shift: [0, 0] }, frame(t * SPEED)) });
  const DIRS = [['North', '北', 'N', 0], ['NorthEast', '东北', 'NE', 45], ['East', '东', 'E', 90], ['SouthEast', '东南', 'SE', 135],
    ['South', '南', 'S', 180], ['SouthWest', '西南', 'SW', -135], ['West', '西', 'W', -90], ['NorthWest', '西北', 'NW', -45]];
  const RESIZE = '正常选择 ↔ 捏住，2.6 s 一轮（1 倍速）：捏住停 1.2 s，食指先张开、拇指随后落回；回来时拇指先迎上去、食指三节依次往下卷，指腹压在拇指指腹上。'
    + '八向：都以原来那只捏合手为准整只转——上下不转，左右顺时针 90°，左上 / 右下逆时针 45°，右上 / 左下顺时针 45°；左右窗格用左右的手，上下窗格用上下的手。';
  // 八向捏合以原手为准、舍弃原来的角度——上下不转，左右顺时针 90°，左上 / 右下逆时针 45°，右上 / 左下顺时针 45°（顺时针为正）；
  // 左右窗格（横向分隔）用左右的手，上下窗格（纵向分隔）用上下的手。
  const RESIZE_ROT = { resizeWe: 90, resizeNs: 0, resizeNwSe: -45, resizeNeSw: 45, splitWe: 90, splitNs: 0 };
  const resize = (id, cn, en, code, rot = RESIZE_ROT[id]) => S(id, cn, en, code, 'pinch', rot, 2.6, 'pinch', 'resize', '捏住 · 手转 ' + rot + '°', RESIZE, t => ({ pose: pinchFrame(t) }), { node: 'pinch' });

  const STATES = [
    S('normal', '正常选择', 'Normal Select', 'NORMAL', 'normal', 0, 3.2, 'index', 'point', '食指伸出 · 三指卷起 · 点按', '样例的标准手：食指伸出作指向，其余三指卷成三个指节包，拇指贴在掌侧。待机只有卷指和拇指极轻的呼吸；10-05 起空白处点击也点按：食指照链接的节奏勾下去（幅度 TAP，指尖走得和链接一样远），点击点四周迸出点击线。', normalFrame, { node: 'normal' }),
    S('link', '链接选择', 'Link Select', 'LINK', 'click', 0, 1.8, 'index', 'point', '食指伸直 · 半程轻勾 · 点击线', '链接手（食指伸直）；点击是食指只勾到半程：0.14 s 勾下、停 0.06 s、0.20 s 回弹，勾到底时指尖左侧冒出两道点击线（矢量版的点击特效）。', t => linkFrame('click', t, 1.8, .55), { node: 'normal' }),
    S('customLink', '自定链接', 'App Link', 'CUSTOM', 'click', 0, 2.6, 'index', 'point', '与链接选择一致 · 2.6 s 一轮', '和链接选择完全一样（同一只手、同一轻勾、同一点击线），一轮放慢到 2.6 s。', t => linkFrame('click', t, 2.6, 1.1), { node: 'normal' }),
    S('no', '不可用', 'Unavailable', 'NO', 'normal', 0, 1.0, 'index', 'point', '食指绕指根 ±7° 一直摆 · 1.0 s', '标准手，食指只绕指根左右摆 ±7°，1.0 s 一轮、不停顿（矢量版 1.2 s、±6.5°，这里比它稍快一点）；手掌、卷指、拇指和袖口都不动 —— 食指左边掌上那道分隔线只有贴着指根的上端跟着微微弯，下端钉在掌上不扫。', t => { const P = K('normal'); P.index.wag = 7 * Math.sin(t / 1.0 * TAU); return { pose: P }; }, { node: 'normal' }),
    S('help', '帮助选择', 'Help Select', 'HELP', 'normal', -8, 2.4, 'index', 'point', '标准手 · 整手轻摆 · 问号', '标准手整只转 −8°；前半轮整只手绕指尖来回轻摆 ±3°（指尖不动），指尖右上方浮起一个问号，升到顶端淡出（矢量版的帮助选择，10-01 加回）。', t => {
      const u = wrap(t, 2.4) / 2.4, P = idle(K('normal'), t, 2.4, .6), tip = tip2(P, 'index');
      return { pose: P, swing: { deg: u < .5 ? 3 * Math.sin(u * TAU) : 0, at: tip }, fx: FX.question(tip, u) };
    }, { node: 'normal' }),
    S('upArrow', '备用选择', 'Alternate Select', 'ALT', 'click', 0, 2.0, 'index', 'point', '与链接选择一致 · 2.0 s 一轮', '和链接选择一致：同一只链接手、同一轻勾、同一点击线。', t => linkFrame('click', t, 2.0, .5), { node: 'normal' }),
    S('location', '位置选择', 'Location Select', 'PLACE', 'click', 0, 2.0, 'index', 'point', '与链接选择一致 · 2.0 s 一轮', '和链接选择一致：同一只链接手、同一轻勾、同一点击线。', t => linkFrame('click', t, 2.0, .3), { node: 'normal' }),
    S('person', '个人选择', 'Person Select', 'PERSON', 'click', 0, 2.8, 'index', 'point', '与链接选择一致 · 2.8 s 一轮', '和链接选择一致：同一只链接手、同一轻勾、同一点击线。', t => linkFrame('click', t, 2.8, 1.0), { node: 'normal' }),
    S('grab', '抓取', 'Grab', 'GRAB', 'open', 0, 3.2, 'palm', 'grab', '五指张开 · 待抓', '五指张开悬在物件上方，四指依次极轻地起伏，表示「活的」但还没抓住。', t => { const P = K('open'), a = t / 3.2 * TAU; ['index', 'middle', 'ring', 'pinky'].forEach((f, i) => { P[f].flex[0] += 2.5 * (Math.cos(.8 * i) - Math.cos(a - .8 * i)); P[f].flex[1] += 2 * (Math.cos(.8 * i + .4) - Math.cos(a - .8 * i - .4)); }); return { pose: P }; }, { node: 'open' }),
    S('grabbing', '抓紧 / 拖拽', 'Grabbing', 'DRAG', 'fist', 0, 2.4, 'palm', 'grab', '握拳 → 松开 → 握紧', '握拳停住，0.16 s 松开成五指张开，停一下，0.22 s 再握紧（小指先收、拇指最后扣上）。', t => ({ pose: grabFrame(t) }), { node: 'fist' }),
    S('move', '移动', 'Move', 'MOVE', 'fist', 0, 2.6, 'palm', 'grab', '握拳 · 被拖着走', '握住的拳头被拖着走：整只手沿 8 字小幅游走。', t => { const a = t / 2.6 * TAU; return { pose: idle(K('fist'), t, 2.6, .4), shift: [4 * Math.sin(a), 2.2 * Math.sin(2 * a)] }; }, { node: 'fist' }),
    S('busy', '忙', 'Busy', 'BUSY', 'typing', 0, 1.4, 'index', 'busy', '打字手 · 从容的五指慢敲', '用在后台工作的打字手（9-30 定）；和在后台工作一样五指依次慢敲。原来忙的那串快敲（busyFrame）改给程序里的「正在打字」：键盘在打字、鼠标没在用时卡通手换成快敲的打字手。', t => ({ pose: typeFrame(t) }), { node: 'typing', sample: 'backgroundBusy' }),
    S('backgroundBusy', '在后台工作', 'Working in Background', 'BG BUSY', 'typing', 0, 1.4, 'index', 'busy', '右手五指打字', '样例的打字手（右手）；食指、中指、无名指、小指、拇指依次敲下，1.4 s 一轮；腕位不动。', t => ({ pose: typeFrame(t) }), { node: 'typing' }),
    S('text', '文本选择', 'Text Select', 'TEXT', 'text', 0, TEXT.cycle, 'gap', 'text', '正常选择 → C 型手 · I 型光标', '严格照矢量版（10-01）：正常选择的手逐节围成 C 型（食指弯起来拱成上弧、拇指张开成下弧），停住时 C 口里的 I 型光标一闪一闪，再收回正常选择；3.2 s 一轮。热点在 C 口正中。', t => textFrame(t), { node: 'text', hotAt: TEXT.rest + TEXT.enter + .3 }),
    S('cross', '精确选择', 'Precision Select', 'CROSS', 'precision', 0, 2.4, 'vgap', 'point', '两指伸直岔开 · 准心', '矢量版的两指 V 手（10-01 照矢量版重摆）；食指、中指各绕指根张合几度，两指尖之间的十字准心同拍放大、收紧。', t => { const P = K('precision'), s = Math.sin(t / 2.4 * TAU); P.index.spread -= 3 * s; P.middle.spread += 3 * s; const c = hotPoint(P, 'vgap'); return { pose: P, fx: FX.cross([c[0], c[1]], .5 + .5 * s) }; }, { node: 'precision' }),
    S('handwriting', '笔', 'Handwriting', 'PEN', null, 0, FX.PEN.cycle, 'pen', 'pen', '只画笔 · 写三个小圈', '不再画手，只画一支笔。笔尖在纸上连写三个小圈，纸往左走，写出一行渐淡的连笔字；写完抬笔、停一拍、再落笔回弹（矢量版的写字动效，2.2 s 一轮）。热点是笔尖。', t => FX.pen(t), { node: null }),
    S('magnifier', '放大镜', 'Magnifier', 'ZOOM', 'magnifier', 0, MAG.cycle, 'pinch', 'zoom', '伸直的两指 · 捏合 → 展开', '照矢量版的动效（10-01）：伸直的食指和拇指只绕指根转，指尖捏在一起 → 张成 L → 停 → 合拢（拇指先迎）→ 捏住，来回重复，模拟触屏两指放大；2.6 s 一轮。中指、无名指、小指卷着不动。', t => ({ pose: magFrame(t) }), { node: 'text' }),
    resize('resizeWe', '水平调整大小', 'Horizontal Resize', 'SIZE W-E'),
    resize('resizeNs', '垂直调整大小', 'Vertical Resize', 'SIZE N-S'),
    resize('resizeNwSe', '沿对角线调整 1', 'Diagonal Resize 1', 'SIZE NW-SE'),
    resize('resizeNeSw', '沿对角线调整 2', 'Diagonal Resize 2', 'SIZE NE-SW'),
    resize('splitWe', '横向分隔', 'Vertical Split', 'SPLIT W-E'),
    resize('splitNs', '纵向分隔', 'Horizontal Split', 'SPLIT N-S'),
    S('wheelRest', '滚轮停驻', 'Wheel Rest', 'WHEEL', 'wheelrest', 0, WHEEL.cycle, 'origin', 'wheel', '双指并拢 ↔ 正常选择', '两指并拢手停住 → 回到正常选择 → 再切回来：双指并拢手除中指外和正常选择一样，往返只有中指卷下、抬起（10-01）。', t => ({ pose: WHEEL.at(t) }), { node: 'wheel' }),
    ...DIRS.map(([id, cn, code, rot]) => S('wheelPan' + id, '向' + cn, 'Pan ' + id, 'PAN ' + code, 'palm', rot, PAN.cycle, 'palm', 'wheel', '双指并拢手翻到掌心 · 指向' + cn, '八个方向共用样例的掌心手，整只转到' + cn + '。掌心手停住时沿两指方向轻轻一送一回 → 翻回双指并拢手 → 再绕竖直中轴翻到掌心（先转身，拇指等转过去才横过掌心）。', panFrame, { node: 'wheel' }))
  ];

  /* 程序自己的状态（不是系统光标种类，不在 32 态里）。
   * 按住透视键时，不管指针下是哪一种光标，手都分拍结成无量空处的手印，
   * 按住期间停在手印上，松开切回原来的光标。手印采用手背视角（从自己眼睛看手背、略偏拇指那侧）：
   * 食指笔直朝上，中指中节弯过来从食指上段前面勾到左边，拇指张开朝左上；结印先把两指并成双指并拢手，再交叉、勾过去。
   * 动效台里演一轮：手印停 1.2 s → 拆开回正常选择 → 停 0.5 s → 再结印（1 倍速，和别的态一样整体 1.75 倍速播）。
   * 热点在食指指尖（手印里食指笔直立正、是最高的那根）。 */
  const VOID = SW.loop('voidSign', 'normal', 1.2, .5, { speed: 1 });
  const EFFECTS = [
    S('reveal', '透视 · 无量空处', 'Reveal · Unlimited Void', 'REVEAL', 'voidSign', 0, VOID.cycle, 'index', 'reveal', '手背略偏拇指侧 · 食指笔直朝上 · 中指勾过食指 · 拇指张开',
      '程序状态，不是系统光标种类：按住透视键时手结成无量空处的手印 —— 采用手背视角：从自己眼睛看手背、略偏拇指那侧，食指笔直朝上，'
      + '中指中节弯过来、从食指上段前面勾到左边，无名指、小指卷紧藏在下面，拇指整根张开朝左上。结印：先并成双指并拢手，再交叉；拆开反过来。按住期间静止，松开切回指针下的光标。',
      t => ({ pose: VOID.at(t) }), { node: 'void', sample: '__none' })
  ];

  // ── 热点（画幅坐标的三维点）：指尖、C 口正中、捏点、掌心、两指尖之间 ──────────────
  function tipOf(sc, P, f) {
    const J = sc.joints[f], r = HT.radii(P, f)[3], d = [J[3][0] - J[2][0], J[3][1] - J[2][1], J[3][2] - J[2][2]], l = Math.hypot(...d) || 1;
    return [J[3][0] + d[0] / l * r, J[3][1] + d[1] / l * r, J[3][2] + d[2] / l * r];
  }
  const midOf = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2, (a[2] + b[2]) / 2];
  function hotPoint(P, hot) {
    if (hot === 'pen' || !P) return [...FX.PEN.tip, 0];
    const sc = HT.scene(P);
    if (hot === 'index') return tipOf(sc, P, 'index');
    // C 口正中：口（两个指尖中点）和 C 的背（食指近节中点）的正中间 —— C 围起来那块空当的中心。
    // 10-01：C 口正中 = 两个指尖（表面上的尖，不是关节球心）的中点，往 C 背退一点 —— I 型光标落在口里、上下都留空，不贴指尖。
    if (hot === 'gap') { const m = midOf(tipOf(sc, P, 'index'), tipOf(sc, P, 'thumb')), b = midOf(sc.joints.index[0], sc.joints.index[1]); return [0, 1, 2].map(i => m[i] + (b[i] - m[i]) * .15); }
    if (hot === 'pinch') return midOf(sc.joints.index[3], sc.joints.thumb[3]);
    if (hot === 'origin') return midOf(tipOf(sc, P, 'index'), tipOf(sc, P, 'middle'));
    // 精确选择：两指尖连线的中点往指根那边退一点 —— 落在 V 的开口里（矢量版的准心位置）。
    if (hot === 'vgap') { const a = tipOf(sc, P, 'index'), b = tipOf(sc, P, 'middle'), m = midOf(a, b), r = midOf(sc.joints.index[1], sc.joints.middle[1]), d = [r[0] - m[0], r[1] - m[1], r[2] - m[2]], l = Math.hypot(...d) || 1, k = HT.radii(P, 'index')[3] * 1.2; return [m[0] + d[0] / l * k, m[1] + d[1] / l * k, m[2] + d[2] / l * k]; }
    const c = HT.SHAPE.palm.ctrl, m = c.reduce((a, p) => [a[0] + p[0] / c.length, a[1] + p[1] / c.length], [0, 0]);
    return HT.solve(P).toWorld([m[0], m[1], 0]);
  }

  const api = { STATES, EFFECTS, VOID, SPEED, BLINK, RESIZE_ROT, TAP, BUSY_ORDER, indexDir, tap, idle, roundTrip, textFrame, pinchFrame, magFrame, grabFrame, busyFrame, typeFrame, hotPoint, WHEEL, PAN, MAG, TEXT, HOOK };
  if (typeof module === 'object' && module.exports) module.exports = api; else root.HandToonStates = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
