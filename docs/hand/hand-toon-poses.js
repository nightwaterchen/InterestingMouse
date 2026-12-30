/* 鼠标手 · 三渲二 10-01 修订层：按矢量版（9-24 动效台）重摆的关键姿势、全套共用的形体修订。
 * 载入顺序：hand-toon-fit.js（9-30 按样例拟合的生成文件，不手改）→ 本文件 → hand-toon.js（先套拟合，再套这里）。
 * 仍然严格只有一只白模：形体（shape）是全套共用的一份，改了所有姿势一起变；姿势（poses）只有关节角和整手转向。
 *   shape.finger.thumb：拟合出来的拇指骨长只有 [23, 8.8, 16]、指尖半径 12.5 —— 掌侧折着时看不出来，一张开就是一截短桩
 *   （张开手、放大镜的 L、文本 C 的下颚都走样）。按矢量版的拇指（约食指的七成长、和四指一样粗的圆头）重定。 */
'use strict';
var HandToonPoses = {
  shape: {
    finger: {
      // base（10-02）：拇指根往下挪约手高的一成（原来 [82.6, 170.9]）—— 样例的拇指从掌的更低处长出、斜向左上，
      //   虎口比四指根低一截；原来拇指根贴着食指根，拇指上沿几乎水平地接到食指上，虎口高了一成。
      thumb: { base: [86, 198, -5.38], len: [30, 25, 22], rad: [23, 19, 18, 17] },
      // 四指加粗（全套共用）：拟合出来的四指比矢量版细两三成（中指还比食指细），张开手像鸡爪、并拢的两指中间夹一条黑缝；
      // 照矢量版的胖香肠手，中指和食指一样粗，无名指、小指依次略细。
      index: { rad: [22, 21.6, 21.2, 20.6] }, middle: { rad: [22, 21.6, 21.2, 20.6] },
      ring: { rad: [20.8, 20.4, 20, 19.4] }, pinky: { rad: [19.4, 19, 18.6, 18] }
    },
    // 弯着的关节鼓出的量（每 90° 屈曲）0.24 → 0.12：卷着的指节不再一个大一个小地鼓成肿块。
    knuckle: .12,
    // 手指细分小段之间的并合 4 → 1.5、拇指 9 → 3：每个接头鼓出 k/4，伸直的手指边上一鼓一收成了波浪。
    // 描线：外轮廓 7.0、里线 5.8（原来 7.4 / 7.0）—— 矢量版外轮廓约手高的 2.4%、里线是外轮廓的八成多；原来的里线粗了四分之一。
    stroke: 7.0, inner: 5.8,
    // 拇指根并进掌里的量（原来手腕那头 18.5）：并得太多，拇指和掌、和食指粘成一团（放大镜、打字的拇指）；
    // adj：四指之间窄到 6 单位以内的缝抹平成一条交界线（并拢的两指中段不再一会儿是黑带、一会儿断开）。
    // fingerFar：四指的中、末节并进掌里的量（指根那一截还是 12）—— 卷在掌心上的指尖不再被圆滑地抹进掌里，边上照样出线（掌心手的卷指认得出来）。
    // thumb：拇指前半截并进的量（拟合值 −7.33 是负的，等于硬接，和后半截圆滑并合之间在轮廓上留一个折角、灰带错一个台阶）。
    // thumbRamp.at 跟着拇指根一起往下挪（拇指根并进掌里的量从这里沿 dir 渐变）。
    blend: { thumb: 3, thumbLow: 12, adj: 6, fingerFar: 3, fingerFarRamp: 8, joint: 1.5, thumbJoint: 3, thumbRamp: { at: [100, 177], dir: [-0.4, 0.92], len: 50 } },
    // 掌形：虎口那一角（第 10、11 个控制点，原来 [91, 147]、[108, 125]）往掌里收，让出拇指根下移以后露出来的那块肩，虎口才是深的。
    palm: { ctrl: [[263.623, 138.08], [268.14, 184.582], [256.123, 229.184], [227.957, 253.806], [143.966, 253.185], [128.747, 269.312], [83.106, 240.767], [69.884, 212.796], [65.482, 176.838], [100, 168], [114, 136], [157.25, 115.021], [200.102, 116.9]] },
    // 掌心的两道掌纹（只在掌心面看得见）：两指根下面一小段「‿」、拇指下方往掌心下部的生命线；避开掌心手里拇指和卷指盖住的地方。
    // 原来第一道是折返的 V 字、线宽 1.2，掌心面画成两三道粗黑斜杠，是「翻过来看不出是什么」的原因之一。
    // 三个点几乎在一条弧上（中点只偏 3–4 单位）：原来第二道中点偏得多，画出来是一个带硬折角的「ㄑ」。
    palmLines: [
      { p: [[132, 136, 30], [146, 139, 30], [160, 136, 30]], w: [.25, .45, .25], tone: .25 },
      { p: [[118, 196, 30], [135, 213, 30], [146, 238, 30]], w: [.25, .45, .2], tone: .25 }
    ],
    // 转身的竖直轴：掌的中线和袖口之间（手腕那一点在 x 190，偏到掌的右边）。
    yawAxisX: 172,
  },
  // 贴片（袖口两笔、掌纹）只画在没被挡住的掌、袖口上：前面挡着的东西浅过 12 单位就不画（原来 40，手指压在掌纹上时掌纹会画到手指身上）。
  // lineBias：拇指那一侧 16 → 0，拇指和食指之间的分隔线从凹口画下来短短一笔（矢量版那一笔很短；原来口底往掌里拖一道长线、
  //   拇指藏起来时绕拇指根弯进一道 C 形钩）；lineOpt：伸直的手指手背上那段按近节方向接（指根处不折台阶）、拇指按每节自己的粗细量。
  // layer：手指之间的线改成按前后层次的遮挡 ——
  //   前面那根手指的轮廓接着画到后面那根上（T 字接头），后面那根的轮廓碰到它就断；谁在前按骨架深度，差不多深时按排位
  //   （食指 > 中指 > 无名指 > 小指，拇指排在食指后面，每差一位 rank 单位）；手指并进掌里就收掉，V 口底越过接头最多 tick 单位。
  //   原来那种沿两指等距线从 V 口往掌里拖的线（lineBias / margin）不再画。参数含义见 hand-toon-gl.js 的 uLayer。
  // pairs（10-04 第 9 步，）：食指-中指、中指-无名指、无名指-小指之间（后面那根卷着时）
  //   按骨架算一笔「指缝笔」—— 两根手指投影轮廓的凹口 N 起，顺着前面那根手指近节的方向（卷指偏向整只手的指向，follow）画 k × 指节半径，
  //   直的、等宽（width × 贴片线宽 = 里线宽）、圆头；这几对之间渲染器自己的遮挡线、沟线不再画。见 hand-toon.js pairStrokes。
  render: { seam: { tol: 12 }, pairs: { on: 1, k: [2.1, 1.7, 1.15], follow: .45, curl: .6, width: .84 }, edges: { lineBias: [12, 0], lineOpt: [1, 1, 0],
    // seam（10-02）：两根手指挤在一起的沟 —— 按画线部位号的交界、只在两边都真的鼓出掌面时画；两根都卷着（拳头、正常选择的三个卷指）时
    //   沟往下多画一截（fromCurled / fullCurled），并且这一对之间不再画遮挡线（curledCut）：遮挡线骑在前一根的轮廓上、沟线在两指正中，
    //   两套线接在一起会错半个线宽成台阶、分叉。
    layer: { on: 1, front: 'hybrid', gap: [1, 5], width: 1, sink: 0, sinkB: 0, sinkBRamp: .8, rank: 20, thumbRank: 1.5, tick: 14, minK: .25,
      // minCurl / shift：一伸一卷的一对（精确选择中指压无名指）不画沟线、只留遮挡线；
      //   沟线往深的那根手指那边挪半个线宽，和前面那根手指的外轮廓对齐 —— 原来两套线、外轮廓和沟线在凹口错半个线宽，接成小台阶、小钩。
      seam: { on: 1, biased: 1, from: 2, full: 8, fromCurled: -11, fullCurled: -5, curledCut: .5, minCurl: .3, shift: 1 },
      // curledFront：两根卷指之间不沿两根形体的分界画（分界贴着后面那根指节的边，投到画面是 S 形），
      //   改沿前面那根手指自己的轮廓往下画 —— 管子的侧边是直的，埋进手背的那截也照画（minZ），走到指根的圆头就停，离后面那根超过 reach 收尖。
      //   只在姿势带 line.curledFront 时用（现在只有精确选择；切换时按姿势插值）：正常选择、握拳这些三根卷指挤在一起的，沿分界画的沟线更像样例。
      curledFront: { curl: .5, reach: 20, taper: .3, minZ: -1.2 } } } },
  poses: {
    normal: {hand: {yaw: -9, pitch: -4.75, roll: 0, twist: 0}, thumb: {spread: -36, roll: 7, flex: [20, 40, 34], fan: [0, -4.7, -2.3]}, index: {spread: -12, roll: -10, flex: [5, 9, 0], fan: [0, 0, 0]}, middle: {spread: -13, roll: -6, flex: [58, 100, 55], fan: [0, 0, 0]}, ring: {spread: -7, roll: -2, flex: [80, 100, 55], fan: [0, 0, 0]}, pinky: {spread: -5, roll: 0, flex: [86, 100, 60], fan: [0, 0, 0]}},
    click: {hand: {yaw: -9, pitch: -4.75, roll: 0, twist: 0}, thumb: {spread: -36, roll: 7, flex: [20, 40, 34], fan: [0, -4.7, -2.3]}, index: {spread: -12, roll: 8, flex: [0, 0, 0], fan: [0, 0, 0]}, middle: {spread: -13, roll: -6, flex: [58, 100, 55], fan: [0, 0, 0]}, ring: {spread: -7, roll: -2, flex: [80, 100, 55], fan: [0, 0, 0]}, pinky: {spread: -5, roll: 0, flex: [86, 100, 60], fan: [0, 0, 0]}},
    open: {hand: {yaw: 1, pitch: -2, roll: 7, twist: 0}, thumb: {spread: -48, roll: 0, flex: [32, 19.2, 9.6], fan: [0, -6, -6]}, index: {spread: -20.3, roll: 0, flex: [21, 12.6, 6.3], fan: [0, -5.8, -7.7]}, middle: {spread: -4, roll: 0, flex: [19, 11.4, 5.7], fan: [0, -2.5, -3.3]}, ring: {spread: 29.5, roll: 0, flex: [34.5, 20.7, 10.4], fan: [0, -3, -4]}, pinky: {spread: 56, roll: 0, flex: [39, 23.4, 11.7], fan: [0, -2.3, -3]}},
    fist: {hand: {yaw: -2.59, pitch: 12, roll: 1.77, twist: 0}, thumb: {spread: -55.2, roll: 130.1, flex: [28.1, 53.3, -10], fan: [0, 20, -20]}, index: {spread: -14, roll: -5, flex: [40, 100, 93], fan: [0, 0, 0]}, middle: {spread: -28, roll: -3, flex: [76, 102, 72], fan: [0, 0, 0]}, ring: {spread: 0, roll: 0, flex: [107, 104, 70], fan: [0, 0, 0]}, pinky: {spread: 6, roll: 3, flex: [104.4, 106, 68], fan: [0, 0, 0]}},
    typing: {hand: {yaw: -13.81, pitch: -16.2, roll: 2.17, twist: 0}, thumb: {spread: -19.6, roll: 79.2, flex: [-0.9, 15.4, -3.5], fan: [0, -25.2, -27.7]}, index: {spread: -12.36, roll: 9.36, flex: [5.72, 58.31, 8.46], fan: [0, 0, 0]}, middle: {spread: 19.18, roll: -15, flex: [57.73, 73.7, 40.18], fan: [0, 0, 0]}, ring: {spread: -0.01, roll: 15.6, flex: [68.72, 81.65, 40], fan: [0, 0, 0]}, pinky: {spread: 7.52, roll: -4.19, flex: [61.77, 115, 40], fan: [0, 0, 0]}},
    text: {hand: {yaw: -9, pitch: -4.75, roll: 0, twist: 0}, thumb: {spread: -71, roll: 10, flex: [34, 15, 34], fan: [0, 5, 0]}, index: {spread: 2, roll: -85, flex: [5, 52, 52], fan: [0, 0, 0]}, middle: {spread: -13, roll: -6, flex: [58, 100, 55], fan: [0, 0, 0]}, ring: {spread: -7, roll: -2, flex: [80, 100, 55], fan: [0, 0, 0]}, pinky: {spread: -5, roll: 0, flex: [86, 100, 60], fan: [0, 0, 0]}},
    precision: {line: {curledFront: 1}, hand: {yaw: -9, pitch: -7.75, roll: -2.2, twist: 0}, thumb: {spread: -30, roll: 30, flex: [52.4, 66, 60], fan: [0, -6, 0]}, index: {spread: -19, roll: 0, flex: [5.8, 0, 0], fan: [0, 0, 0]}, middle: {spread: -6, roll: 0, flex: [2, 0, 0], fan: [0, 0, 0]}, ring: {spread: 5, roll: 3, flex: [60, 100, 65], fan: [0, 0, 0]}, pinky: {spread: 10, roll: 0, flex: [65, 105, 65], fan: [0, 0, 0]}},
    pinch: {hand: {yaw: -8, pitch: -4.87, roll: 12, twist: 0}, thumb: {spread: -53.1, roll: 53.3, flex: [7.8, 18.6, 9.6], fan: [0, 25, 25]}, index: {spread: -3.6, roll: -79.7, flex: [-3.1, 60, 84.1], fan: [0, 0, 0]}, middle: {spread: -13, roll: -6, flex: [58, 100, 55], fan: [0, 0, 0]}, ring: {spread: -7, roll: -2, flex: [80, 100, 55], fan: [0, 0, 0]}, pinky: {spread: -5, roll: 0, flex: [86, 100, 60], fan: [0, 0, 0]}},
    magnifier: {hand: {yaw: -9, pitch: -4.75, roll: 0, twist: 0}, thumb: {spread: -70, roll: 0, flex: [16, 10, 10], fan: [0, 0, -6]}, index: {spread: -3, roll: 0, flex: [8, 2, 0], fan: [0, 0, 0]}, middle: {spread: -13, roll: -6, flex: [58, 100, 55], fan: [0, 0, 0]}, ring: {spread: -7, roll: -2, flex: [80, 100, 55], fan: [0, 0, 0]}, pinky: {spread: -5, roll: 0, flex: [86, 100, 60], fan: [0, 0, 0]}},
    zoomPinch: {hand: {yaw: -9, pitch: -4.75, roll: 0, twist: 0}, thumb: {spread: -70.6, roll: 23.4, flex: [35, 42.3, 10], fan: [0, 0, -6]}, index: {spread: -46.2, roll: -30.6, flex: [23.7, 35.1, 35.6], fan: [0, 0, 0]}, middle: {spread: -13, roll: -6, flex: [58, 100, 55], fan: [0, 0, 0]}, ring: {spread: -7, roll: -2, flex: [80, 100, 55], fan: [0, 0, 0]}, pinky: {spread: -5, roll: 0, flex: [86, 100, 60], fan: [0, 0, 0]}},
    wheelrest: {hand: {yaw: -9, pitch: -4.75, roll: 0, twist: 0}, thumb: {spread: -36, roll: 7, flex: [20, 40, 34], fan: [0, -4.7, -2.3]}, index: {spread: -12, roll: -10, flex: [5, 9, 0], fan: [0, 0, 0]}, middle: {spread: -22, roll: -10, flex: [5, 9, 0], fan: [0, 0, 0]}, ring: {spread: -7, roll: -2, flex: [80, 100, 55], fan: [0, 0, 0]}, pinky: {spread: -5, roll: 0, flex: [86, 100, 60], fan: [0, 0, 0]}},
    palm: {hand: {yaw: 195, pitch: -10, roll: 13.6, twist: 0}, thumb: {spread: -55.5, roll: 18.6, flex: [112, -6.2, 41.3], fan: [0, 9.7, 5.3]}, index: {spread: -12, roll: 0, flex: [0, 4, 2], fan: [0, 0, 0]}, middle: {spread: -22, roll: 0, flex: [0, 4, 2], fan: [0, 0, 0]}, ring: {spread: 34.5, roll: -2, flex: [79.4, 87.8, 4.7], fan: [0, 0, 0]}, pinky: {spread: 42.2, roll: 0, flex: [62.2, 86.4, 18.2], fan: [0, 0, 0]}},
    palmTurn: {hand: {yaw: 100, pitch: -6, roll: 1.5, twist: 0}, thumb: {spread: -44.7, roll: 38.2, flex: [113.4, -2.8, 19.8], fan: [0, -2.1, 1.6]}, index: {spread: -12, roll: 0, flex: [0, 4, 2], fan: [0, 0, 0]}, middle: {spread: -22, roll: 0, flex: [0, 4, 2], fan: [0, 0, 0]}, ring: {spread: 34.5, roll: -2, flex: [79.4, 87.8, 4.7], fan: [0, 0, 0]}, pinky: {spread: 42.2, roll: 0, flex: [62.2, 86.4, 18.2], fan: [0, 0, 0]}},
    voidSign: {hand: {yaw: -82.8, pitch: 16.2, roll: -0.9, twist: 0}, thumb: {spread: -40.6, roll: 5.8, flex: [-5, 32, -4.5], fan: [0, 0, 0]}, index: {spread: 31.1, roll: -13.6, flex: [36.3, 0, 0], fan: [0, 0, 0]}, middle: {spread: -25.4, roll: -31.5, flex: [-8, 53.5, 28], fan: [0, 0, 0]}, ring: {spread: 10.4, roll: 0, flex: [93.4, 73.9, 21.9], fan: [0, 0, 0]}, pinky: {spread: 30, roll: 0, flex: [87, 60, 20], fan: [0, 0, 0]}}
  }
};
if (typeof module !== 'undefined') module.exports = HandToonPoses;
