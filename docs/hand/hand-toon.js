/* 鼠标手 · 三渲二手套（2026-09-29 按 32 态新样例重做）。
 * 样例是 12 张完整的白手套插画（previews/redraw-20260928-v2/redrawn）。这里造一只三维卡通手套，
 * 摆成 12 个关键姿势，每个姿势按对应样例拟合（tools/toon-fit）：外轮廓、里面的线、灰都要和样例对上。
 *
 * 模型：每节手指是圆头锥（两端各一个球，外面包成锥），四指在手背上各有一段掌骨隆起；掌是一块圆边厚片（外形是一条闭合的
 * 三次 B 样条）；袖口是一块椭圆软垫（朝外那面靠下一块灰是手套里面）。手指、拇指、袖口都平滑并进掌里。
 * 指缝四笔、袖口压在手腕上的两笔、掌纹是贴在骨架 / 袖口 / 掌上的描线（跟着一起动，渲染器按遮挡决定画不画）。
 * 坐标：画幅单位，1 单位 = 样例 1254 px 画幅里的 4 px；x 向右、y 向下、z 朝里（手背朝向看的人，屈指往 +z 走）。
 * 骨长、指根位置、半径、掌形、袖口、描线全姿势共用 —— 严格只有一只白模；每个关键姿势只有关节角和整手转向（
 * 「必须严格操作模型」，原来按姿势加的长短粗细、掌形、袖口缩放这类关键帧形变已取消，载入时 rigidify() 归一）。
 * 拟合结果在 hand-toon-fit.js（HandToonFit，tools/toon-fit 生成），有就覆盖这里的初值。 */
"use strict";
const HandToon = (() => {
  const D = Math.PI / 180;
  const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]], sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
  const mul = (a, s) => [a[0] * s, a[1] * s, a[2] * s], dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  const len = a => Math.sqrt(dot(a, a)), dist = (a, b) => len(sub(a, b));
  const norm = a => { const l = len(a) || 1; return [a[0] / l, a[1] / l, a[2] / l]; };
  const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const lerp = (a, b, u) => a + (b - a) * u;
  const clamp = (v, a, b) => v < a ? a : v > b ? b : v, clamp01 = v => clamp(v, 0, 1);
  const smooth = x => x <= 0 ? 0 : x >= 1 ? 1 : x * x * x * (x * (x * 6 - 15) + 10);
  const quickOut = t => 1 - (1 - t) ** 3 * (1 + 3 * t), slowOut = t => t * t * t * (4 - 3 * t);
  const ease = (t, lam = .3) => { t = clamp01(t); const q = quickOut(t); return q + (slowOut(t) - q) * lam; };
  const qaxis = (n, deg) => { const h = deg * D / 2, s = Math.sin(h); return [n[0] * s, n[1] * s, n[2] * s, Math.cos(h)]; };
  const qmul = (a, b) => [a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1], a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0], a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3], a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2]];
  const qrot = (q, p) => { const t = [2 * (q[1] * p[2] - q[2] * p[1]), 2 * (q[2] * p[0] - q[0] * p[2]), 2 * (q[0] * p[1] - q[1] * p[0])]; return [p[0] + q[3] * t[0] + q[1] * t[2] - q[2] * t[1], p[1] + q[3] * t[1] + q[2] * t[0] - q[0] * t[2], p[2] + q[3] * t[2] + q[0] * t[1] - q[1] * t[0]]; };
  const qmat = q => [qrot(q, [1, 0, 0]), qrot(q, [0, 1, 0]), qrot(q, [0, 0, 1])];
  const X = [1, 0, 0], Y = [0, 1, 0], Z = [0, 0, 1], FLEX = [-1, 0, 0];
  const FIT = (typeof HandToonFit !== 'undefined' && HandToonFit) || (typeof require === 'function' ? (() => { try { return require('./hand-toon-fit.js'); } catch (e) { return null; } })() : null);
  // 10-01 修订层（hand-toon-poses.js）：按矢量版重摆的关键姿势、全套共用的形体修订，套在拟合结果上面。
  const REV = (typeof HandToonPoses !== 'undefined' && HandToonPoses) || (typeof require === 'function' ? (() => { try { return require('./hand-toon-poses.js'); } catch (e) { return null; } })() : null);

  const FINGERS = ['thumb', 'index', 'middle', 'ring', 'pinky'];
  const UNIT_PX = 4, FRAME = 1254 / UNIT_PX;
  // 形体（初值；拟合后由 HandToonFit.shape 覆盖）。
  //  finger[f]: base 指根（拇指为腕掌关节）、len 三节骨长、rad 四个关节处的半径（表面半径，线画在表面外面）；
  //    四指另有一段掌骨隆起 meta（手背上的点）→ base，半径 metaRad → rad[0]：卷起来的指节包往手背里顺下去，不是一颗球贴在掌上。
  //  knuckle：手指屈起来时关节处鼓出的比例（每 90° 屈曲），样例里卷起来的指节比伸直的手指粗一圈。
  //  palm.ctrl：掌外形闭合三次 B 样条的控制点（手自己的 xy 平面）；half 圆边半厚；dome 手背中间再鼓多少。
  //  cuff：手套口（10-06 起是手套筒的末端开口，见 glove）：center 开口中心、axis 开口朝外的方向（筒的轴）、up 椭圆长轴方向、r 开口的两个半径；
  //    half、gray 是原来袖口软垫的半厚和开口里的灰（软垫已不用，留着给拟合台的旧数据）。
  //  glove：手套筒—— 从掌下沿顺着 cuff.axis 接出一截椭圆筒，末端就是 cuff 的开口：
  //    len 筒长、wrist 手腕那头的半径（× 开口半径）、flare 张开的快慢（越大越晚张开，喇叭口）、wall 壁厚（半）、lip 末端卷边半径、
  //    plug 靠手掌那一截实心的比例（和手掌连成一体）。筒跟着手一起转（不再像软垫那样按转身「折返」），里面是空的，开口里看得见内壁（灰）。
  const SHAPE = {
    stroke: 7.4, inner: 7.0, knuckle: .12,
    finger: {
      thumb: { base: [72, 170, 2], len: [30, 26, 22], rad: [26, 21, 19, 18] },
      index: { base: [116, 150, -2], len: [50, 34, 27], rad: [20, 19, 18.5, 17.5], meta: [128, 200, -8], metaRad: 14 },
      middle: { base: [160, 140, 3], len: [52, 35, 28], rad: [21, 20, 19, 18], meta: [165, 195, -6], metaRad: 14 },
      ring: { base: [200, 143, 8], len: [48, 33, 26], rad: [20, 19, 18, 17], meta: [198, 195, -4], metaRad: 13 },
      pinky: { base: [236, 155, 14], len: [40, 28, 22], rad: [19, 18, 17, 16], meta: [228, 200, -2], metaRad: 12 }
    },
    palm: { ctrl: [[250, 128], [258, 178], [248, 220], [228, 244], [192, 252], [150, 248], [106, 228], [76, 196], [66, 168], [86, 146], [116, 128], [158, 118], [206, 116]], half: 24, dome: 5 },
    cuff: { center: [198, 272, -6], axis: [.12, .72, -.68], up: [.98, -.2, 0], r: [62, 34], half: 13, gray: [.6, .8] },
    glove: { len: 44, wrist: [.8, .78], flare: 1.6, wall: 5, lip: 9, plug: .45 },
    wrist: [190, 250, 0],
    // 指缝笔（贴在骨架上的描线）：[前一根手指, 后一根]；基点从前一根手指的指根量（手自己的平面里，跟着这根手指的外展 spread 转：
    // x 横过手指朝小指、y 朝手腕、z 朝掌心）；笔顺着 dir（度，0° 朝手腕、正数往小指那边偏）画，
    // 从基点往下 s0 画到 s1（单位，按关键姿势 POSES[k].seams，姿势之间插值；s1 ≤ s0 不画）。
    // 袖口压在手腕上的两笔（贴在袖口上的描线）：袖口自己的坐标里三个点（x 沿椭圆长轴、y 沿开口朝外、z 沿短轴）与三处线宽（相对里线宽）。
    cuffStrokes: [
      { p: [[-1.02, .2, -.35], [-.8, .2, -.62], [-.55, .2, -.8]], w: [1, .85, .35] },
      { p: [[.62, .2, -.78], [.8, .2, -.62], [.98, .2, -.4]], w: [.35, .8, 1] }
    ],
    // 掌心的两道掌纹（贴在掌上的描线，手自己的坐标：三个点 + 三处线宽、tone 深浅 0 墨 … 1 白）。只在掌心朝外时看得见。
    palmLines: [
      { p: [[150, 150, 30], [165, 154, 30], [180, 150, 30]], w: [.4, .7, .4], tone: .3 },
      { p: [[140, 175, 30], [150, 195, 30], [165, 212, 30]], w: [.4, .75, .35], tone: .3 }
    ],
    seams: [
      { a: 'index', b: 'thumb', at: [-20, 0, -18], dir: -4 },
      { a: 'index', b: 'middle', at: [20, -12, -18], dir: 16 },
      { a: 'middle', b: 'ring', at: [24, -12, -26], dir: 10 },
      { a: 'ring', b: 'pinky', at: [22, -8, -26], dir: 4 }
    ],
    // adj：四指之间窄缝抹平的量（单位；0 = 不并），并拢的两指中间不透白缝、不夹黑楔。
    blend: { finger: 12, thumb: 10, thumbLow: 20, thumbRamp: { at: [96, 150], dir: [-.4, .92], len: 50 }, cuff: 7, joint: 3, thumbJoint: 9, adj: 0 }
  };
  // 渲染参数（线、灰；拟合后由 HandToonFit.render 覆盖）。
  //  edges：里线（屏幕上按部位交界描）：gap 前面那块浅过后面多少才算遮挡、full 深度差多少时线到满宽、thin 刚出线时的宽度倍数、
  //    crease 两块表面折过多少度算折痕、creaseWidth 折痕线的宽度倍数（手指之间的分隔都交给指缝笔，折痕默认关掉：180°）；
  //  rimA/rimB：两道月牙灰（掌左下、右缘）—— 整只手在画面里往 off（单位，x 右 y 下）挪一截，挪过去以后盖不住的那一圈上灰，
  //    宽度处处一样、两头自然收尖（样例的灰就是这样错开一截的月牙）；palm：上在掌和拇指上，fingers：也上在四指上；
  //  castStrip：指缝右侧的细灰条 —— 前面那根手指往 off 挪过去盖住的后一根手指上灰；
  //  seam：贴在骨架上的描线（指缝笔、袖口两笔）的宽（相对里线宽）、指缝笔末端收细多少、前面挡着的东西浅过线多少才算把线挡住。
  const RENDER = {
    // occ：手指压在掌上、袖口压在掌上这类遮挡线，深度差从 occ[0] 起出线、到 occ[1] 满宽；
    // lineBias：画线用的部位号里手指、拇指各占多少便宜（单位，越大指缝线顺着交界往手背上走得越远）；margin：指缝线按高出量从 0 渐粗到满宽的区间。
    edges: { gap: 2.5, full: 8, thin: .8, crease: 180, creaseWidth: 1, occ: [2.7, 4.6], lineBias: [12, 16], margin: [0, 4] },
    rimA: { off: [7, -5], palm: 1, fingers: 0 }, rimB: { off: [-5, 0], palm: 1, fingers: 0 }, castStrip: { off: [-5, 0], on: 1 },
    seam: { width: 1, taper: .35, tol: 40, on: false }
  };
  if (FIT && FIT.shape) deepAssign(SHAPE, FIT.shape);
  if (FIT && FIT.render) deepAssign(RENDER, FIT.render);
  if (REV && REV.shape) deepAssign(SHAPE, REV.shape);
  if (REV && REV.render) deepAssign(RENDER, REV.render);
  // 光滑管子：一节手指细分成几小段，小段之间要稍微抹一下（blend.joint 至少 tube.joint），否则相接处有极细的折缝，
  // 光线擦过那里会被当成轮廓边、在贴着的描线上划出一道道白印。
  if ((SHAPE.tube && SHAPE.tube.n) > 1 && SHAPE.tube.joint != null) SHAPE.blend.joint = Math.max(SHAPE.blend.joint, SHAPE.tube.joint);
  function deepAssign(a, b) { for (const k of Object.keys(b)) { if (b[k] && typeof b[k] === 'object' && !Array.isArray(b[k]) && a[k] && typeof a[k] === 'object') deepAssign(a[k], b[k]); else a[k] = JSON.parse(JSON.stringify(b[k])); } return a; }

  // ── 掌形：闭合均匀三次 B 样条 → 每段一条三次贝塞尔 ───────────────────────
  function palmCurves(ctrl) {
    const n = ctrl.length, P = i => ctrl[((i % n) + n) % n], out = [];
    for (let i = 0; i < n; i++) {
      const a = P(i - 1), b = P(i), c = P(i + 1), d = P(i + 2);
      out.push([[(a[0] + 4 * b[0] + c[0]) / 6, (a[1] + 4 * b[1] + c[1]) / 6], [(2 * b[0] + c[0]) / 3, (2 * b[1] + c[1]) / 3], [(b[0] + 2 * c[0]) / 3, (b[1] + 2 * c[1]) / 3], [(b[0] + 4 * c[0] + d[0]) / 6, (b[1] + 4 * c[1] + d[1]) / 6]]);
    }
    return out;
  }
  function curvesLine(curves, n = 24) {
    const out = [];
    for (const [a, b, c, d] of curves) for (let k = 0; k < n; k++) { const t = k / n, s = 1 - t; out.push([s * s * s * a[0] + 3 * s * s * t * b[0] + 3 * s * t * t * c[0] + t * t * t * d[0], s * s * s * a[1] + 3 * s * s * t * b[1] + 3 * s * t * t * c[1] + t * t * t * d[1]]); }
    return out;
  }
  // 到闭合折线的有符号距离（里面为负）。
  function sdLine2(P, x, y) {
    let d = (x - P[0][0]) ** 2 + (y - P[0][1]) ** 2, s = 1;
    for (let i = 0, n = P.length; i < n; i++) {
      const a = P[i], b = P[i ? i - 1 : n - 1], ex = b[0] - a[0], ey = b[1] - a[1], wx = x - a[0], wy = y - a[1];
      const h = clamp((wx * ex + wy * ey) / (ex * ex + ey * ey), 0, 1), dx = wx - ex * h, dy = wy - ey * h;
      d = Math.min(d, dx * dx + dy * dy);
      const c1 = y >= a[1], c2 = y < b[1], c3 = ex * wy > ey * wx;
      if ((c1 && c2 && c3) || (!c1 && !c2 && !c3)) s = -s;
    }
    return s * Math.sqrt(d);
  }
  // 这个姿势实际用的掌形控制点：形体控制点 + 关键帧挪动。
  const palmCtrl = (shape, P) => shape.palm.ctrl.map((c, i) => { const d = P && P.palmD && P.palmD[i]; return d ? [c[0] + d[0], c[1] + d[1]] : c; });
  function palmGeometry(shape = SHAPE, ctrl = shape.palm.ctrl) {
    const curves = palmCurves(ctrl), line = curvesLine(curves, 24);
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const [x, y] of line) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
    const m = 40, rect = [Math.floor(x0 - m), Math.floor(y0 - m), Math.ceil(x1 - x0 + 2 * m), Math.ceil(y1 - y0 + 2 * m)];
    return { curves, line, rect, hull: line.filter((p, i) => i % 12 === 0) };
  }

  // ── 姿势 ──────────────────────────────────────────────────────────────
  // 每根手指 { spread, roll, flex: [3], fan: [3] }（度）；整只手 hand: { yaw, pitch, roll }，绕手腕转；thick 手指粗细系数；
  // seams：四道指缝笔各从哪画到哪（[s0, s1]，单位，沿笔的方向从基点量），和样例一一对上；
  // lens / rads：五根手指的长度、粗细系数（样例各张之间手指长短粗细有出入，按关键帧形变处理，姿势之间插值）；
  // seams 每道笔还可以带 [s0, s1, dx, dy, dz]：基点在手自己的坐标里挪一点（关键帧上的描线修正；掌心面把笔挪到掌心那一侧）；
  // palmS：掌在手自己的平面里横、竖各放大多少（绕掌心，关键帧形变）；cuffS：袖口整体放大多少；
  // palmD：掌形 B 样条每个控制点在手自己的平面里挪多少（掌的关键帧形变，样例各张的掌缘有局部出入）。
  const F = (spread, flex, fan = [0, 0, 0], roll = 0) => ({ spread, roll, flex: flex.slice(), fan: fan.slice() });
  const SEAMS0 = [[0, 0], [0, 0], [0, 0], [0, 0]];
  const LENS0 = [1, 1, 1, 1, 1];
  // wag：绕指根的额外摆动（度，同 spread 的方向），只转手指、不带指缝笔的下端 —— 不可用那种摆指，掌上那道分隔线不该跟着扫。
  // thumbRoot：拇指根（腕掌关节那颗球）单独的粗细系数，关键帧形变 —— 张开手的拇指根按整根拇指一起放粗会把虎口填平。
  // line：描线风格的分量（不是形体；10-02）—— curledFront：两根卷指之间沿前面那根手指的轮廓画直线（精确选择），0 = 沿两根形体的分界画沟线；
  //   thumbFront：拇指和食指叠在一起、深度差不多时，谁的轮廓压在谁上面 —— 0 = 食指在前（默认排位），1 = 拇指在前（捏合：拇指尖压在食指指腹上）。
  const clonePose = P => ({ hand: { ...P.hand }, line: { curledFront: (P.line && P.line.curledFront) || 0, thumbFront: (P.line && P.line.thumbFront) || 0 }, thick: P.thick == null ? 1 : P.thick, thumbRoot: P.thumbRoot == null ? 1 : P.thumbRoot, seams: (P.seams || SEAMS0).map(v => [v[0], v[1], v[2] || 0, v[3] || 0, v[4] || 0]), lens: (P.lens || LENS0).slice(), rads: (P.rads || LENS0).slice(), palmS: (P.palmS || [1, 1]).slice(), cuffS: P.cuffS == null ? 1 : P.cuffS, palmD: (P.palmD || []).map(v => v.slice()), ...Object.fromEntries(FINGERS.map(f => [f, { spread: P[f].spread, roll: P[f].roll, flex: P[f].flex.slice(), fan: P[f].fan.slice(), wag: P[f].wag || 0 }])) });
  const H0 = { yaw: 0, pitch: 0, roll: 0 };
  const CURLED = { middle: F(-8, [70, 95, 50]), ring: F(-4, [70, 95, 50]), pinky: F(4, [70, 95, 50]) };
  // 12 个关键姿势（初值，拟合后由 HandToonFit.poses 覆盖）。名字与样例文件一致。
  const POSES = {
    normal: { hand: H0, thick: 1, thumb: F(-38, [0, 0, 0], [0, -10, -8], 0), index: F(-14, [6, 4, 2]), ...CURLED },
    click: { hand: H0, thick: 1, thumb: F(-38, [0, 0, 0], [0, -10, -8], 0), index: F(-16, [0, 0, 0]), ...CURLED },
    open: { hand: H0, thick: 1, thumb: F(-80, [0, 0, 0], [0, 0, 0], 0), index: F(-22, [4, 4, 2]), middle: F(-4, [4, 4, 2]), ring: F(14, [4, 4, 2]), pinky: F(34, [4, 4, 2]) },
    fist: { hand: H0, thick: 1, thumb: F(-10, [30, 0, 0], [0, 10, 10], -10), index: F(-8, [75, 100, 70]), middle: F(-4, [75, 100, 70]), ring: F(0, [75, 100, 70]), pinky: F(4, [75, 100, 70]) },
    busy: { hand: H0, thick: 1, thumb: F(-60, [0, 0, 0], [0, 0, 0], 0), index: F(-14, [30, 90, 60]), ...CURLED },
    typing: { hand: H0, thick: 1, thumb: F(-60, [0, 0, 0], [0, 0, 0], 0), index: F(-14, [30, 60, 30]), middle: F(-6, [35, 60, 30]), ring: F(0, [35, 60, 30]), pinky: F(6, [35, 60, 30]) },
    text: { hand: H0, thick: 1, thumb: F(-70, [0, 0, 0], [0, 0, 0], 0), index: F(-20, [30, 60, 30], [0, 0, 0], -80), ...CURLED },
    precision: { hand: H0, thick: 1, thumb: F(-20, [40, 0, 0], [0, 30, 30], 30), index: F(-18, [0, 0, 0]), middle: F(8, [0, 0, 0]), ring: F(0, [75, 100, 70]), pinky: F(4, [75, 100, 70]) },
    pinch: { hand: H0, thick: 1, thumb: F(-50, [10, 0, 0], [0, 10, 10], 0), index: F(-20, [40, 70, 40], [0, 0, 0], -80), ...CURLED },
    magnifier: { hand: H0, thick: 1, thumb: F(-85, [0, 0, 0], [0, 0, 0], 0), index: F(-6, [0, 0, 0]), ...CURLED },
    wheelrest: { hand: H0, thick: 1, thumb: F(-60, [0, 0, 0], [0, 0, 0], 0), index: F(-2, [0, 0, 0]), middle: F(2, [0, 0, 0]), ring: F(0, [75, 100, 70]), pinky: F(4, [75, 100, 70]) },
    palm: { hand: { yaw: 180, pitch: 0, roll: 0 }, thick: 1, thumb: F(-10, [60, 0, 0], [0, 40, 40], 40), index: F(-2, [0, 0, 0]), middle: F(2, [0, 0, 0]), ring: F(0, [75, 100, 70]), pinky: F(4, [75, 100, 70]) }
  };
  // 每个样例的取景：模型坐标 → 样例像素 (s·x + tx, s·y + ty)。只用来和样例叠图对照，动画不用。
  const FRAMES = Object.fromEntries(Object.keys(POSES).map(k => [k, { s: UNIT_PX, tx: 0, ty: 0 }]));
  if (FIT && FIT.poses) for (const [k, P] of Object.entries(FIT.poses)) POSES[k] = clonePose(P);
  if (REV && REV.poses) for (const [k, P] of Object.entries(REV.poses)) POSES[k] = clonePose(Object.assign({}, POSES[k] || {}, P));
  if (FIT && FIT.frames) Object.assign(FRAMES, FIT.frames);
  // 严格只有一只白模：骨长、半径、掌形、袖口、描线全套一份，以正常选择母版为准；
  // 各关键姿势和一切动画、切换只转关节角、整只手的转向 —— 不许再用每个姿势各自的长短粗细、掌形、袖口缩放、拇指根粗细、
  // 指缝笔挪动去凑样例（那些量在切换里一插值，就是手指伸缩、变粗变细的夸张形变）。拟合数据里若还带着这些量，
  // 把母版的那份烤进形体，其余姿势的一律归一。
  (function rigidify() {
    const N = POSES.normal, th = N.thick == null ? 1 : N.thick, L = N.lens || LENS0, Rr = N.rads || LENS0;
    FINGERS.forEach((f, i) => {
      const d = SHAPE.finger[f];
      if (L[i] !== 1) d.len = d.len.map(v => v * L[i]);
      if (Rr[i] !== 1 || th !== 1 || (f === 'thumb' && (N.thumbRoot ?? 1) !== 1)) d.rad = d.rad.map((v, j) => v * Rr[i] * th * (f === 'thumb' && !j ? (N.thumbRoot ?? 1) : 1));
      if (d.metaRad != null && th !== 1) d.metaRad *= th;
    });
    if (th !== 1) SHAPE.knuckle *= th;
    if (N.palmD && N.palmD.some(v => v[0] || v[1])) SHAPE.palm.ctrl = SHAPE.palm.ctrl.map((c, i) => { const q = N.palmD[i]; return q ? [c[0] + q[0], c[1] + q[1]] : c; });
    const seams = (N.seams || SEAMS0).map(v => [v[0], v[1], v[2] || 0, v[3] || 0, v[4] || 0]);
    for (const P of Object.values(POSES)) { P.lens = LENS0.slice(); P.rads = LENS0.slice(); P.thick = 1; P.palmS = [1, 1]; P.cuffS = 1; P.thumbRoot = 1; P.palmD = SHAPE.palm.ctrl.map(() => [0, 0]); P.seams = seams.map(v => v.slice()); }
  })();

  // ── 正向运动学 ────────────────────────────────────────────────────────
  // 整只手：先绕手腕转 yaw / pitch / roll（手腕的屈伸、侧偏），再绕前臂（袖口轴，过袖口中心）转 twist（翻掌）。
  // 袖口的位置跟着整只手走，朝向只跟着 twist 和画面里的 roll 转，不跟手腕的屈伸、转身 —— 翻到掌心面时袖口开口照样朝外。
  const handQ = h => qmul(qmul(qaxis(Y, h.yaw), qaxis(X, h.pitch)), qaxis(Z, h.roll));
  // 10-01：转身（yaw）绕手的竖直中线转（shape.yawAxisX，掌和袖口之间），不绕手腕那一点 —— 原来翻到掌心时整只手往旁边甩出约四分之一手宽。
  // 袖口跟着转身「折返」地转：0° 和 180°（手背、掌心）时开口照样朝外，侧着（90°）时袖口也侧过来变窄 —— 原来侧着那几帧袖口还是全宽的椭圆，像一只靴子。
  const cuffYaw = yaw => { const y = ((yaw % 360) + 540) % 360 - 180; return Math.abs(y) <= 90 ? y : Math.sign(y) * 180 - y; };
  function handXform(h, shape = SHAPE) {
    const W = shape.wrist, C = shape.cuff.center, q0 = handQ(h), qr = qaxis(Z, h.roll), qt = qaxis(norm(shape.cuff.axis), h.twist || 0);
    const P = [shape.yawAxisX ?? W[0], W[1], W[2]], qy = qaxis(Y, h.yaw || 0), qpr = qmul(qaxis(X, h.pitch), qaxis(Z, h.roll));
    // 先绕手腕俯仰、画面里转（pitch、roll），再绕竖直中线转身（yaw）—— 和原来 yaw·pitch·roll 的转法同一个旋转，只是转身的轴挪到中线上。
    const toWorld = p => add(C, qrot(qt, sub(add(P, qrot(qy, sub(add(W, qrot(qpr, sub(p, W))), P))), C)));
    const qcy = qaxis(Y, cuffYaw(h.yaw || 0) * (shape.cuffYawFollow ?? 1));
    const toCuff = p => add(C, qrot(qt, sub(add(W, qrot(qmul(qcy, qr), sub(p, W))), C)));
    return { qh: qmul(qt, q0), qc: qmul(qt, qmul(qcy, qr)), toWorld, toCuff };
  }
  function solve(P, shape = SHAPE) {
    const { qh, qc, toWorld, toCuff } = handXform(P.hand, shape), out = { qh, qc, fingers: {}, toWorld, toCuff };
    for (const f of FINGERS) {
      const d = shape.finger[f], Pf = P[f];
      let q = qmul(qh, qmul(qaxis(Z, Pf.spread + (Pf.wag || 0)), qaxis(Y, Pf.roll))), p = toWorld(d.base);
      const joints = [p], frames = [];
      for (let j = 0; j < 3; j++) {
        q = qmul(q, qmul(qaxis(Z, Pf.fan[j]), qaxis(FLEX, Pf.flex[j])));
        frames.push(q); p = add(p, qrot(q, [0, -d.len[j] * ((P.lens || LENS0)[FINGERS.indexOf(f)] ?? 1), 0])); joints.push(p);
      }
      out.fingers[f] = { joints, frames };
    }
    return out;
  }
  // 关节处的半径：粗细系数 × 形体半径 × 屈曲鼓出（关节两边的节各屈多少取大的）。
  function radii(P, f, shape = SHAPE) {
    const r = shape.finger[f].rad, k = shape.knuckle * (P.thick == null ? 1 : P.thick), fl = P[f].flex, th = (P.thick == null ? 1 : P.thick) * ((P.rads || LENS0)[FINGERS.indexOf(f)] ?? 1);
    const bend = j => clamp01(Math.abs(j < 3 ? fl[j] : 0) / 90);
    return r.map((v, j) => v * th * (f === 'thumb' && !j ? (P.thumbRoot ?? 1) : 1) * (1 + (f === 'thumb' ? 0 : k) * Math.max(bend(j), j ? bend(j - 1) * .6 : 0)));
  }
  // 手指做成光滑的管子（shape.tube，9-30 最后一步的边缘光滑）：骨架还是三节，但画的时候每节按埃尔米特曲线细分成 n 小段 ——
  // 脊线过每个关节、在关节处切线连续（弯着的手指是一整条顺的弧，不是三截直管拼出来的折角），半径也沿线平滑过渡（关节处不起棱）；
  // tipFull 把指尖那头的收细往回拉一点（样例的指尖和指身差不多粗、是圆头）。n = 1 就是原来的三截圆头锥。
  const TUBE_MAX = 4;
  function tubeSegs(J, r, n, tau) {
    const L = [0, 1, 2].map(j => dist(J[j], J[j + 1]) || 1e-6), u = j => norm(sub(J[j + 1], J[j]));
    const dir = j => j === 0 ? u(0) : j === 3 ? u(2) : norm(add(u(j - 1), u(j)));
    const dr = j => j === 0 ? r[1] - r[0] : j === 3 ? r[3] - r[2] : (r[j + 1] - r[j - 1]) / 2;
    const out = [], rmin = Math.min(...r) * .8;
    for (let j = 0; j < 3; j++) {
      const m0 = mul(dir(j), L[j] * tau), m1 = mul(dir(j + 1), L[j] * tau), at = t => {
        const t2 = t * t, t3 = t2 * t, h00 = 2 * t3 - 3 * t2 + 1, h10 = t3 - 2 * t2 + t, h01 = -2 * t3 + 3 * t2, h11 = t3 - t2;
        return [add(add(mul(J[j], h00), mul(m0, h10)), add(mul(J[j + 1], h01), mul(m1, h11))), Math.max(rmin, r[j] * h00 + dr(j) * h10 + r[j + 1] * h01 + dr(j + 1) * h11)];
      };
      for (let k = 0; k < n; k++) { const [a, ra] = at(k / n), [b, rb] = at((k + 1) / n); out.push([...a, ra, ...b, rb]); }
    }
    return out;
  }
  // 给渲染器的场景：每根手指 per = 1 + 3n 节圆头锥（第 0 节四指是掌骨隆起、拇指占位），手掌与袖口的变换。
  // ── 指缝笔（10-04 第 9 步，）──────────────
  // 样例里相邻两根手指之间的线：从两根手指轮廓的凹口出发，顺着前面那根手指的侧边往手腕那边画一笔，直的、等宽、圆头。
  // 原来这条线是渲染器沿手指轮廓（光滑管子 + 指节圆鼓）逐像素描出来的：卷着的近节在画面里往里折、投影很短，
  // 描出来的就是指节的圆弧再顺着掌骨隆起拐个钩，无名指、小指那条常常整根消失。
  // 现在按骨架算：每对相邻手指（后面那根卷着时），在画面里求两根手指投影轮廓的交点 —— 最靠指尖那一个就是凹口 N；
  // 从 N 顺着前面那根手指近节的方向（近节投影太短时偏向整只手的指向）画一笔，长 k × 指节半径，走贴片管线（等宽、圆头、被更近的东西挡住）。
  // 这是前面那根手指侧边在手背上的那一段轮廓，只是拉直了；这几对手指之间渲染器自己的遮挡线、沟线就不再画（pairOff）。
  // 只在正面看（画面 = 手的 xy，相机不转）时对；动效台、光标都是正面。
  const PAIRS = [['index', 'middle'], ['middle', 'ring'], ['ring', 'pinky']];
  function sdCone2(p, a, b, ra, rb) {
    const pa = [p[0] - a[0], p[1] - a[1]], ba = [b[0] - a[0], b[1] - a[1]], h = ba[0] * ba[0] + ba[1] * ba[1], rr = ra - rb;
    if (h <= rr * rr + 1e-4) return Math.hypot(...(ra >= rb ? pa : [p[0] - b[0], p[1] - b[1]])) - Math.max(ra, rb);
    const q = [Math.abs(pa[0] * ba[1] - pa[1] * ba[0]) / h, (pa[0] * ba[0] + pa[1] * ba[1]) / h];
    const c = [Math.sqrt(h - rr * rr), rr], k = c[0] * q[1] - c[1] * q[0], mm = c[0] * q[0] + c[1] * q[1], nn = q[0] * q[0] + q[1] * q[1];
    if (k < 0) return Math.sqrt(h * nn) - ra;
    if (k > c[0]) return Math.sqrt(h * (nn + 1 - 2 * q[1])) - rb;
    return mm - ra;
  }
  function pairStrokes(P, S, segs, per, m, shape, render) {
    const cfg = (render.pairs) || {}, off = [0, 0, 0], decals = [];
    if (!cfg.on) return { decals, off };
    const sil = (fi, p) => { let d = 1e9; for (let j = 0; j < per; j++) { if (fi === 0 && j === 0) continue; const g = segs[fi * per + j]; d = Math.min(d, sdCone2(p, [g[0], g[1]], [g[4], g[5]], g[3], g[7])); } return d; };
    let dW = [m[1][0], m[1][1]]; { const l = Math.hypot(dW[0], dW[1]) || 1; dW = [dW[0] / l, dW[1] / l]; }   // 整只手往手腕那边
    const ks = cfg.k || [2.6, 2.1, 1.6], curlMin = cfg.curl ?? .6;
    // 手背朝人时才画（翻到掌心那面、侧着都不画）；指缝笔是手背上的线。
    const back = smooth01(.5, .85, Math.cos(((P.hand && P.hand.yaw) || 0) * D)); if (back <= .02) return { decals, off };
    PAIRS.forEach(([fa, fb], k) => {
      const ia = FINGERS.indexOf(fa), ib = FINGERS.indexOf(fb);
      const curlB = clamp01((P[fb].flex.reduce((x, v) => x + v, 0) - 120) / 100);
      if (curlB < curlMin) return;                                   // 后面那根伸着：两根手指之间是 V 口或并拢，交给渲染器
      const JA = S.fingers[fa].joints, JB = S.fingers[fb].joints, rA = radii(P, fa, shape)[1], rB = radii(P, fb, shape)[1];
      const c0 = [(JA[1][0] + JB[1][0]) / 2, (JA[1][1] + JB[1][1]) / 2], Rw = 1.4 * (rA + rB);
      // 粗找：轮廓交点里最靠指尖的那一个，而且它往指尖那边一点是在两根手指外面（在外轮廓的凹口上，不是埋在手里的交叉）
      // 起点：两个指节（中节关节）中点往指尖那边挪一点 —— 平滑地跟着骨架走，牛顿迭代从这里收敛到凹口，动起来不会在两个交点之间跳。
      const st = 5; let best = [c0[0] - dW[0] * .6 * (rA + rB), c0[1] - dW[1] * .6 * (rA + rB)];
      // 细找：牛顿迭代把两根轮廓的距离一起压到 0（连续，动起来笔头不抖）
      let N = best.slice();
      for (let it = 0; it < 12; it++) {
        const h = .25, fa = sil(ia, N), fb = sil(ib, N);
        const ax = (sil(ia, [N[0] + h, N[1]]) - sil(ia, [N[0] - h, N[1]])) / (2 * h), ay = (sil(ia, [N[0], N[1] + h]) - sil(ia, [N[0], N[1] - h])) / (2 * h);
        const bx = (sil(ib, [N[0] + h, N[1]]) - sil(ib, [N[0] - h, N[1]])) / (2 * h), by = (sil(ib, [N[0], N[1] + h]) - sil(ib, [N[0], N[1] - h])) / (2 * h);
        const det = ax * by - ay * bx; if (Math.abs(det) < 1e-3) break;
        const dx = -(by * fa - ay * fb) / det, dy = -(-bx * fa + ax * fb) / det, l = Math.hypot(dx, dy), sc = l > 3 ? 3 / l : 1;
        N = [N[0] + dx * sc, N[1] + dy * sc]; if (l < 1e-3) break;
      }
      // 收敛到的点要在两根手指的轮廓上，而且往指尖那边一点是在两根手指外面（外轮廓的凹口），否则这一对不画指缝笔
      // 往外（两根轮廓的外法线之和，也就是两根手指外面张开的方向）走一点要在两根手指外面 —— 交点在外轮廓的凹口上，不是埋在手里的交叉
      const gr = (fi, p) => { const h = .25; return [(sil(fi, [p[0] + h, p[1]]) - sil(fi, [p[0] - h, p[1]])) / (2 * h), (sil(fi, [p[0], p[1] + h]) - sil(fi, [p[0], p[1] - h])) / (2 * h)]; };
      const ga = gr(ia, N), gb = gr(ib, N); let no = [ga[0] + gb[0], ga[1] + gb[1]]; { const l = Math.hypot(no[0], no[1]) || 1; no = [no[0] / l, no[1] / l]; }
      const q = [N[0] + no[0] * 4, N[1] + no[1] * 4];

      if (Math.abs(sil(ia, N)) > 1.5 || Math.abs(sil(ib, N)) > 1.5 || sil(ia, q) <= 0 || sil(ib, q) <= 0 || Math.hypot(N[0] - c0[0], N[1] - c0[1]) > Rw || no[0] * dW[0] + no[1] * dW[1] > .3) return;
      // 方向：前面那根手指近节的投影方向（往手腕那边）；近节往画面里折得投影太短时偏向整只手的指向
      // 前面那根自己卷着时近节往画面里折，方向主要照整只手（cfg.follow 是卷指照近节的比例）；伸着的手指（正常选择的食指）照它自己的近节。
      const curlA = clamp01((P[fa].flex.reduce((x, v) => x + v, 0) - 120) / 100);
      let v = [JA[0][0] - JA[1][0], JA[0][1] - JA[1][1]]; const lv = Math.hypot(v[0], v[1]), lp = Math.hypot(...sub(JA[0], JA[1])) || 1, w = clamp01(lv / (.6 * lp)) * lerp(1, cfg.follow ?? .45, smooth01(.3, .6, curlA));
      v = lv > 1e-6 ? [v[0] / lv, v[1] / lv] : dW;
      let d = [dW[0] + (v[0] - dW[0]) * w, dW[1] + (v[1] - dW[1]) * w]; { const l = Math.hypot(d[0], d[1]) || 1; d = [d[0] / l, d[1] / l]; }
      // 贴片的深度取两根手指最靠前的表面（再往前一点）：笔画在这两根手指和它们之间的手背上，只有更靠前的东西（横过来的拇指）挡得住它。
      let z = 1e9; for (const fi of [ia, ib]) for (let j = 0; j < per; j++) { const g = segs[fi * per + j]; z = Math.min(z, g[2] - g[3], g[6] - g[7]); }
      z -= 4;
      // 两根手指之间窄缝被抹圆（blend.adj），真的外轮廓凹口在交点往指尖那边一点：笔的起点顺着 −d 往回走到抹圆后的轮廓上，笔头接在外轮廓上不悬空。
      const kb = (shape.blend && shape.blend.adj) || 6, sm = (x, y) => { const h = Math.max(kb - Math.abs(x - y), 0) / kb; return Math.min(x, y) - h * h * kb * .25; };
      for (let t = 0; t < 24; t += .5) { const q = [N[0] - d[0] * .5, N[1] - d[1] * .5]; if (sm(sil(ia, q), sil(ib, q)) > 0) break; N = q; }
      // 笔往后面那根手指那边挪 side × 外描边宽（hand-toon-gl.js 按实际描边宽挪）：前面那根的外描边画在它轮廓外面（后面那根那一侧），
      // 笔接着它往手背上走，左右要对齐。原来笔骑在前面那根的轮廓线正中，和从指尖下来的外描边并排错开半个线宽，凹口那一截成了一条半宽
      // 。
      let nb = [-d[1], d[0]]; if (nb[0] * (JB[1][0] - JA[1][0]) + nb[1] * (JB[1][1] - JA[1][1]) < 0) nb = [-nb[0], -nb[1]];
      const side = [nb[0] * (cfg.side ?? .5), nb[1] * (cfg.side ?? .5)];
      const L = ks[k] * rA;
      const E = [N[0] + d[0] * L, N[1] + d[1] * L];
      const ww = (cfg.width ?? .84) * smooth01(curlMin, curlMin + .15, curlB) * back;
      decals.push({ pts: [[N[0], N[1], z], [(N[0] + E[0]) / 2, (N[1] + E[1]) / 2, z], [E[0], E[1], z]], w: [ww, ww, ww], pair: k, side });
      off[k] = smooth01(curlMin, curlMin + .15, curlB) * back;
    });
    return { decals, off };
  }
  function scene(P, shape = SHAPE, render = RENDER) {
    const S = solve(P, shape), segs = [], W = shape.wrist, toWorld = S.toWorld;
    const T = shape.tube || {}, n = Math.max(1, Math.min(TUBE_MAX, T.n | 0 || 1)), per = 1 + 3 * n;
    for (const f of FINGERS) {
      const J = S.fingers[f].joints, r = radii(P, f, shape).slice(), d = shape.finger[f];
      if (T.tipFull) r[3] = lerp(r[3], Math.max(r[3], r[2]), T.tipFull);
      // 第 0 段：四指的掌骨隆起（手背上固定，不随屈指动）；拇指没有，照抄第一节占位（渲染器跳过）。
      if (f === 'thumb') segs.push([...J[0], r[0], ...J[1], r[1]]);
      else segs.push([...toWorld(d.meta), d.metaRad * (P.thick == null ? 1 : P.thick), ...J[0], r[0]]);
      if (n === 1) for (let j = 0; j < 3; j++) segs.push([...J[j], r[j], ...J[j + 1], r[j + 1]]);
      else segs.push(...tubeSegs(J, r, n, T.tau ?? 1));
    }
    const m = qmat(S.qh), t = toWorld([0, 0, 0]);
    // 指缝笔：基点跟着前一根手指的指根与外展走，笔在手自己的平面里顺着 dir 从 s0 画到 s1。
    // 摆指（wag）：手指之间的指缝笔是这根手指自己的边线，整根跟着摆；拇指与食指之间那一笔是掌上的分隔线，只有上端（贴着指根那头）
    // 跟着手指走、下端钉在掌上 —— 像掌上一道被拉弯的褶，不整根扫过手掌；手指往拇指那边摆时虎口收拢、交点往上走，上端顺着指边往上续一截。
    const SE = P.seams || SEAMS0, seams = (shape.seams || []).map((q, k) => {
      const J0 = S.fingers[q.a].joints[0], [a, b, dx = 0, dy = 0, dz = 0] = SE[k] || [0, 0];
      const at = (sp, s) => {
        const th0 = sp * D, c0 = Math.cos(th0), s0 = Math.sin(th0);
        const off = [q.at[0] * c0 - q.at[1] * s0 + dx, q.at[0] * s0 + q.at[1] * c0 + dy, q.at[2] + dz], base = add(J0, qrot(S.qh, off));
        const th = (sp + q.dir) * D; return add(base, mul(qrot(S.qh, [-Math.sin(th), Math.cos(th), 0]), s));
      };
      const sp = P[q.a].spread, wag = P[q.a].wag || 0;
      if (q.b !== 'thumb') {
        // 两指之间的褶长在两根手指中间的掌背上：跟着两根手指外展的平均变化转（不只跟前一根），摆指时整根跟着那根手指。
        const N0 = POSES.normal, spm = N0 ? N0[q.a].spread + ((P[q.a].spread + P[q.b].spread) - (N0[q.a].spread + N0[q.b].spread)) / 2 : sp;
        return { part: FINGERS.indexOf(q.a), T: at(spm + wag, a), B: at(spm + wag, b), len: Math.max(0, b - a) };
      }
      // 上端往指根那头多续 seamLead：线头一直接在虎口的轮廓上（不摆时也接着，免得一摆一接、一回正又断开）。
      const a2 = a - (SHAPE.seamLead ?? 6) - (SHAPE.seamReach ?? 1) * Math.max(0, -wag);
      return { part: FINGERS.indexOf(q.a), T: at(sp + wag, a2), B: at(sp, b), len: Math.max(0, b - a2) };
    });
    // 手指之间的指缝笔是折出来的褶：相邻两根手指至少有一根从指根折下去时才看得见，两根都伸直（张开手、精确选择、双指并拢）
    // 就淡掉 —— 这是白模自己的规律（跟着关节角走），不是按姿势挪线。
    (shape.seams || []).forEach((q, k) => { if (q.b === 'thumb') return; const fold = Math.max(P[q.a].flex[0], P[q.b].flex[0]); seams[k].fold = smooth01(22, 55, fold); });
    const C0 = shape.cuff, cay = norm(C0.axis), cax = norm(sub(C0.up, mul(cay, dot(C0.up, cay)))), caz = cross(cax, cay);
    // 10-06 手套：开口和筒都跟着手一起转（qh），不再用袖口软垫那套按转身折返的 qc。
    const cuffW = S.toWorld(C0.center), cm = [qrot(S.qh, cax), qrot(S.qh, cay), qrot(S.qh, caz)];
    // 袖口两笔：点按椭圆半径（加半厚）归一，跟着袖口一起转。
    const cs0 = P.cuffS == null ? 1 : P.cuffS, ex = (C0.r[0] + C0.half) * cs0, ez = (C0.r[1] + C0.half) * cs0;
    // 袖口两笔：粗的那头（贴着外轮廓的那头）顺着笔往外再伸 cuffStrokeExt（按椭圆半径归一），一直伸进外轮廓里 —— 线头和外轮廓
    // 连成一笔，不在轮廓里面留一道缝；伸出去的那截只画在掌和袖口上（mask），碰不到手指。
    const cuffExt = shape.cuffStrokeExt ?? .3;
    // 袖口两笔是手背那一面的线：转身时按手背朝人的程度渐淡，侧着、翻到掌心时不画（原来翻过去以后这两笔悬在掌心上成一道横线）。
    const back = smooth01(.35, .8, Math.cos(((P.hand && P.hand.yaw) || 0) * D));
    const cuffStrokes = (shape.cuffStrokes || []).map(q => {
      const P = q.p.map(v => v.slice()), o = q.w[0] >= q.w[2] ? 0 : 2, m1 = P[1], e = P[o], d = [e[0] - m1[0], 0, e[2] - m1[2]], l = Math.hypot(d[0], d[2]) || 1;
      P[o] = [e[0] + d[0] / l * cuffExt, e[1], e[2] + d[2] / l * cuffExt];
      return { pts: P.map(v => add(cuffW, add(add(mul(cm[0], v[0] * ex), mul(cm[1], v[1] * C0.half * cs0)), mul(cm[2], v[2] * ez)))), w: q.w.map(x => x * back), mask: 1 };
    }).filter(q => back > .02);
    // 贴在骨架上的描线统一成三点折线（指缝笔两点，中间补一个），给渲染器。
    const taper = (render.seam && render.seam.taper) ?? .35;
    const palmLines = (shape.palmLines || []).map(q => ({ pts: q.p.map(v => toWorld(v)), w: q.w.slice(), tone: q.tone || 0, mask: 1 }));
    // 很短的指缝笔（过渡里正在收掉的那几笔）按长度一起变细，不留一个墨点。
    // 指缝笔（贴片）默认关掉（10-01）：手指之间的线改由渲染器按两根手指的交界画，从轮廓凹口一路接下来、按手指高出掌面收尖，
    // 贴片画在骨架上的固定位置，和几何交界对不上，就是线头离开轮廓、一截一截断开的根源。
    const pairs = pairStrokes(P, S, segs, per, m, shape, render);
    const decals = seams.filter(q => (render.seam && render.seam.on) && q.len > 0 && (q.fold ?? 1) > 0).map(q => { const k = smooth01(1, 9, q.len) * (q.fold ?? 1); return { pts: [q.T, mul(add(q.T, q.B), .5), q.B], w: [k, k * (1 - taper * .25), k * (1 - taper)] }; }).concat(pairs.decals, cuffStrokes, palmLines);
    // 手套筒：m 三个轴（世界里：开口长轴、筒轴朝外、开口短轴），c 开口中心，o 筒起点（掌里），inner 实心那截里的一点；r、half 开口半径与卷边半径（取外框用）。
    const C = shape.cuff, G = shape.glove, cs = P.cuffS == null ? 1 : P.cuffS;
    const cuffO = sub(cuffW, mul(cm[1], G.len));
    const cuff = { m: cm, c: cuffW, o: cuffO, inner: add(cuffO, mul(cm[1], G.len * G.plug * .5)), r: [C.r[0] * cs, C.r[1] * cs], half: G.lip, glove: G };
    const pc = shape.palm.ctrl.reduce((a, p) => [a[0] + p[0] / shape.palm.ctrl.length, a[1] + p[1] / shape.palm.ctrl.length], [0, 0]);
    // curl：四指各卷了多少（0 伸直 … 1 卷紧，三节屈曲和从 120° 到 220°）—— 渲染器按它决定两指之间的沟线往下画多长（并排压在手背上的卷指沟长，伸直、张开的手指只留 V 口底一小钩）。
    const curl = FINGERS.map(f => f === 'thumb' ? 0 : clamp01((P[f].flex.reduce((x, v) => x + v, 0) - 120) / 100));
    return { segs, per, hand: { m, t }, palmS: [...(P.palmS || [1, 1]), ...pc], palmCtrl: palmCtrl(shape, P), cuff, seams, decals, curl, pairOff: pairs.off, lineCF: (P.line && P.line.curledFront) || 0, lineTF: (P.line && P.line.thumbFront) || 0, joints: Object.fromEntries(FINGERS.map(f => [f, S.fingers[f].joints])) };
  }

  // ── 距离场（与 hand-toon-gl.js 的着色器逐式对应；给测试、取外框用） ───────────
  const smin = (a, b, k) => { if (k <= 0) return Math.min(a, b); const h = Math.max(k - Math.abs(a - b), 0) / k; return Math.min(a, b) - h * h * k * .25; };
  function sdRoundCone(p, a, b, r1, r2) {
    const ba = sub(b, a), l2 = dot(ba, ba), rr = r1 - r2;
    if (l2 <= Math.max(rr * rr, 1e-8)) return dist(p, r1 >= r2 ? a : b) - Math.max(r1, r2);
    const a2 = l2 - rr * rr, il2 = 1 / l2, pa = sub(p, a), y = dot(pa, ba), z = y - l2;
    const xv = sub(mul(pa, l2), mul(ba, y)), x2 = dot(xv, xv), y2 = y * y * l2, z2 = z * z * l2, k = Math.sign(rr) * rr * rr * x2;
    if (Math.sign(z) * a2 * z2 > k) return Math.sqrt(x2 + z2) * il2 - r2;
    if (Math.sign(y) * a2 * y2 < k) return Math.sqrt(x2 + y2) * il2 - r1;
    return (Math.sqrt(x2 * a2 * il2) + y * rr) * il2 - r1;
  }
  const smooth01 = (a, b, x) => { const t = clamp01((x - a) / (b - a)); return t * t * (3 - 2 * t); };
  // 椭圆的近似有号距离（单位）：按梯度把 e − 1 换成长度。
  const sdEll = (x, z, a, b) => { const e = Math.hypot(x / a, z / b), g = Math.hypot(x / (a * a), z / (b * b)) / Math.max(e, 1e-4); return (e - 1) / Math.max(g, 1e-4); };
  // 手套筒：薄壁椭圆筒从手腕那头（半径 r × wrist）张到开口（r），末端一圈卷边，靠手掌 plug 那一截实心。灰 = 筒里面的内壁（从开口看进去）。
  function sdGlove(q, r, G) {
    const L = G.len, k = Math.pow(clamp01(q[1] / L), G.flare), a = r[0] * (G.wrist[0] + (1 - G.wrist[0]) * k), b = r[1] * (G.wrist[1] + (1 - G.wrist[1]) * k);
    const de = sdEll(q[0], q[2], a, b), ds = Math.abs(de) - G.wall, dy = Math.max(-q[1], q[1] - L);
    const shell = Math.min(Math.max(ds, dy), 0) + Math.hypot(Math.max(ds, 0), Math.max(dy, 0));
    const lip = Math.hypot(sdEll(q[0], q[2], r[0], r[1]), q[1] - L) - G.lip;
    const plug = Math.max(de, -q[1], q[1] - L * G.plug);
    const d = Math.min(shell, lip, plug), gray = smooth01(G.wall * .3, -G.wall * .3, de) * smooth01(L * G.plug - 1, L * G.plug + 2, q[1]);
    return [d, gray];
  }
  function field(sc, shape = SHAPE) {
    const hm = sc.hand.m, ht = sc.hand.t, cm = sc.cuff.m, cc = sc.cuff.c, K = shape.blend, PL = palmGeometry(shape, sc.palmCtrl || shape.palm.ctrl).line, PA = shape.palm, C = shape.cuff;
    const local = (m, c, p) => { const d = sub(p, c); return [dot(m[0], d), dot(m[1], d), dot(m[2], d)]; };
    const PS = sc.palmS || [1, 1, 0, 0], pk = Math.min(PS[0], PS[1]);
    const palm = p => {
      const q = local(hm, ht, p), s = sdLine2(PL, (q[0] - PS[2]) / PS[0] + PS[2], (q[1] - PS[3]) / PS[1] + PS[3]) * pk, wx = s + PA.half, wy = Math.abs(q[2]);
      return Math.min(Math.max(wx, wy), 0) + Math.hypot(Math.max(wx, 0), Math.max(wy, 0)) - PA.half - PA.dome * smooth01(0, 50, -s);
    };
    const cuff = p => sdGlove(local(cm, sc.cuff.o, p), sc.cuff.r, sc.cuff.glove || shape.glove)[0];
    const per = sc.per || 4, finger = (p, f) => { let d = 1e5; for (let j = f ? 0 : 1; j < per; j++) { const s = sc.segs[f * per + j]; d = smin(d, sdRoundCone(p, s.slice(0, 3), s.slice(4, 7), s[3], s[7]), f ? K.joint : K.thumbJoint); } return d; };
    // 四指离指根那一截（掌骨隆起 + 近节）有多近：1 近、0 远（与着色器 sdFingerW 一致）—— 只有指根那截按 blend.finger 并进掌里。
    const nearW = (p, f) => { let dn = 1e5, dr = 1e5; const nn = 1 + (per - 1) / 3; for (let j = 0; j < per; j++) { const s = sc.segs[f * per + j], d = sdRoundCone(p, s.slice(0, 3), s.slice(4, 7), s[3], s[7]); if (j < nn) dn = smin(dn, d, K.joint); else dr = smin(dr, d, K.joint); } return clamp01((dr - dn) / (K.fingerFarRamp ?? 8) + .5); };
    const R = K.thumbRamp, rl = Math.hypot(...R.dir);
    const kThumb = p => { const q = local(hm, ht, p); return lerp(K.thumb, K.thumbLow, smooth01(0, R.len, ((q[0] - R.at[0]) * R.dir[0] + (q[1] - R.at[1]) * R.dir[1]) / rl)); };
    const parts = p => ({ palm: palm(p), cuff: cuff(p), fingers: [0, 1, 2, 3, 4].map(f => finger(p, f)) });
    const map = p => {
      const P = parts(p), body = smin(P.palm, P.cuff, K.cuff);
      let d = body, part = P.palm < P.cuff ? 'palm' : 'cuff';
      { const df = P.fingers[0], dd = smin(body, df, kThumb(p)); if (dd < d) { d = dd; if (df < body) part = 'thumb'; } }
      let F = 1e5, best = 1e5, bi = -1;
      for (let f = 1; f < 5; f++) { const df = P.fingers[f]; if (df < best) { best = df; bi = f; } F = smin(F, df, K.adj ?? 0); }
      { const kf = bi > 0 ? lerp(K.fingerFar ?? K.finger, K.finger, nearW(p, bi)) : K.finger, dd = smin(body, F, kf); if (dd < d) { d = dd; if (best < body) part = FINGERS[bi]; } }
      return { d, part };
    };
    return { map: p => map(p).d, part: p => map(p).part, parts };
  }
  // 正视（沿 +z 看）时画面点 (x, y) 那条光线离手最近的距离：负数在轮廓里面。
  function rayGap(Fd, x, y, z0 = -160, z1 = 160) {
    let best = Infinity, at = z0;
    for (let z = z0; z <= z1; z += 3) { const d = Fd.map([x, y, z]); if (d < best) { best = d; at = z; } }
    let a = at - 3, b = at + 3;
    for (let i = 0; i < 30; i++) { const m1 = a + (b - a) * .382, m2 = a + (b - a) * .618; if (Fd.map([x, y, m1]) < Fd.map([x, y, m2])) b = m2; else a = m1; }
    return Fd.map([x, y, (a + b) / 2]);
  }
  // 手在画面里的大致外框（按骨架与掌形、袖口，加线宽），给取景用。
  function box(P, shape = SHAPE) {
    const sc = scene(P, shape), pts = [];
    for (const s of sc.segs) { pts.push([s[0], s[1], s[3]], [s[4], s[5], s[7]]); }
    const hm = sc.hand.m, ht = sc.hand.t;
    for (const q of palmGeometry(shape, sc.palmCtrl || shape.palm.ctrl).hull) for (const z of [-shape.palm.half, shape.palm.half]) pts.push([hm[0][0] * q[0] + hm[1][0] * q[1] + hm[2][0] * z + ht[0], hm[0][1] * q[0] + hm[1][1] * q[1] + hm[2][1] * z + ht[1], 0]);
    const cm = sc.cuff.m, cr = sc.cuff.r, lip = sc.cuff.half;
    for (let k = 0; k < 16; k++) { const a = k / 16 * Math.PI * 2, p = add(sc.cuff.c, add(mul(cm[0], Math.cos(a) * (cr[0] + lip)), mul(cm[2], Math.sin(a) * (cr[1] + lip)))); pts.push([p[0], p[1], lip]); }
    let b = [Infinity, Infinity, -Infinity, -Infinity];
    for (const [x, y, r] of pts) b = [Math.min(b[0], x - r), Math.min(b[1], y - r), Math.max(b[2], x + r), Math.max(b[3], y + r)];
    const w = shape.stroke; return [b[0] - w, b[1] - w, b[2] + w, b[3] + w];
  }

  // ── 两副姿势之间：关节角插值，近端先动、远端滞后 ─────────────────────────
  // opt.order[手指] = 'distal'：这根手指末节先动、近节滞后（卷起来时指尖先勾、再从指根压下去，像卷起来而不是整根往画面里倒）；
  //   'even'：三节几乎一起动（伸开时整根均匀地展开，不先把卷着的指尖翻到正对画面成一个球）；
  // opt.win[手指 | 'hand'] 该部位在 u 上的时间窗；opt.roll[手指] 这根手指绕自身轴的扭转单独的时间窗（弯着的手指一扭就横扫，
  // 扭转要放在它最直的时候做）；opt.lag 近节先动、末节滞后多少。手指的长短粗细系数、贴在这根手指上的指缝笔跟着这根手指的时间窗走，
  // 掌形、袖口、整手粗细跟着整手的时间窗走 —— 还没轮到的手指一点都不变。
  function between(A, B, u, opt = {}) {
    const a = typeof A === 'string' ? POSES[A] : A, b = typeof B === 'string' ? POSES[B] : B;
    if (u <= 0) return clonePose(a); if (u >= 1) return clonePose(b);
    const win = opt.win || {}, rwin = opt.roll || {}, lag = opt.lag == null ? .1 : opt.lag, e = opt.ease || (x => ease(x, .3)), out = { hand: {} };
    const hw = win.hand || [0, 1], hu = e(clamp01((u - hw[0]) / ((hw[1] - hw[0]) || 1)));
    for (const k of ['yaw', 'pitch', 'roll', 'twist']) out.hand[k] = lerp(a.hand[k] || 0, b.hand[k] || 0, hu);
    out.thick = lerp(a.thick == null ? 1 : a.thick, b.thick == null ? 1 : b.thick, hu);
    out.line = { curledFront: lerp((a.line && a.line.curledFront) || 0, (b.line && b.line.curledFront) || 0, hu), thumbFront: lerp((a.line && a.line.thumbFront) || 0, (b.line && b.line.thumbFront) || 0, hu) };
    out.thumbRoot = lerp(a.thumbRoot ?? 1, b.thumbRoot ?? 1, e(clamp01((u - (win.thumb || [0, 1])[0]) / (((win.thumb || [0, 1])[1] - (win.thumb || [0, 1])[0]) || 1))));
    const pa = a.palmS || [1, 1], pb = b.palmS || [1, 1]; out.palmS = [lerp(pa[0], pb[0], hu), lerp(pa[1], pb[1], hu)];
    out.cuffS = lerp(a.cuffS == null ? 1 : a.cuffS, b.cuffS == null ? 1 : b.cuffS, hu);
    const da = a.palmD || [], db = b.palmD || [], nd = Math.max(da.length, db.length);
    out.palmD = Array.from({ length: nd }, (_, i) => [lerp((da[i] || [0, 0])[0], (db[i] || [0, 0])[0], hu), lerp((da[i] || [0, 0])[1], (db[i] || [0, 0])[1], hu)]);
    const la = a.lens || LENS0, lb = b.lens || LENS0, ra = a.rads || LENS0, rb = b.rads || LENS0;
    out.lens = la.slice(); out.rads = ra.slice();
    const fu = {};
    FINGERS.forEach((f, i) => {
      // order：'distal' 末节先走、'even' 三节差不多一起、'prox+' / 'dist+' 指根 / 末节明显领先（三节错开大约一倍半）。
      const od = opt.order && opt.order[f], lg = od === 'even' ? lag * .3 : od === 'prox+' || od === 'dist+' ? Math.min(.35, lag * 2.5) : lag, [w0, w1] = win[f] || [0, 1], p = clamp01((u - w0) / ((w1 - w0) || 1)), span = 1 - 2 * lg, rev = od === 'distal' || od === 'dist+';
      const uj = [0, 1, 2].map(j => e(clamp01((p - (rev ? 2 - j : j) * lg) / span)));
      const rw = rwin[f], ur = rw ? e(clamp01((u - rw[0]) / ((rw[1] - rw[0]) || 1))) : uj[0];
      const qa = a[f], qb = b[f]; fu[f] = uj[0];
      out[f] = { spread: lerp(qa.spread, qb.spread, uj[0]), roll: lerp(qa.roll, qb.roll, ur), flex: [0, 1, 2].map(j => lerp(qa.flex[j], qb.flex[j], uj[j])), fan: [0, 1, 2].map(j => lerp(qa.fan[j], qb.fan[j], uj[j])), wag: lerp(qa.wag || 0, qb.wag || 0, uj[0]) };
      // 拇指大幅摆过去（外展差 40° 以上）时一路保持弯着：两头的屈曲取较大的那份，中途按 4u(1-u) 拱回去 ——
      // 关节角直接插值会在半路穿过「外展到一半、三节都伸直」的那一点，拇指甩成一根横着的直 L 再缩回去（10-01 审查）。
      if (f === 'thumb' && Math.abs(qb.spread - qa.spread) > 40) {
        const k = 4 * uj[0] * (1 - uj[0]);
        out[f].flex = out[f].flex.map((v, j) => v + Math.max(0, Math.max(qa.flex[j], qb.flex[j]) - v) * k);
      }
      out.lens[i] = lerp(la[i], lb[i], uj[1]); out.rads[i] = lerp(ra[i], rb[i], uj[1]);
    });
    const sa = a.seams || SEAMS0, sb = b.seams || SEAMS0, SH = SHAPE.seams || [];
    out.seams = sa.map((v, i) => { const k = SH[i] ? fu[SH[i].a] : hu; return [0, 1, 2, 3, 4].map(j => lerp(v[j] || 0, sb[i][j] || 0, k)); });
    return out;
  }
  // 按时间表取姿势：keys = [[时刻, 姿势, 进入这一把的 opt]]，首尾相接成循环。
  function timeline(keys, cycle) {
    return t => {
      t = ((t % cycle) + cycle) % cycle;
      for (let i = 0; i < keys.length - 1; i++) {
        const [t0, A] = keys[i], [t1, B, opt] = keys[i + 1];
        if (t < t1) return A === B ? clonePose(typeof A === 'string' ? POSES[A] : A) : between(A, B, (t - t0) / (t1 - t0), opt);
      }
      const last = keys[keys.length - 1][1]; return clonePose(typeof last === 'string' ? POSES[last] : last);
    };
  }

  return Object.freeze({
    FINGERS, SEAMS0, TUBE_MAX, UNIT_PX, FRAME, SHAPE, RENDER, POSES, FRAMES, F, H0,
    palmCurves, curvesLine, palmGeometry, palmCtrl, sdLine2, solve, radii, scene, field, rayGap, box, between, timeline, clonePose, deepAssign,
    math: { clamp, clamp01, lerp, smooth, ease, qaxis, qmul, qrot }
  });
})();
if (typeof module !== 'undefined') module.exports = HandToon;
