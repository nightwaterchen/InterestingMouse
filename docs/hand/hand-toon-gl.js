/* 三渲二手套的渲染器（WebGL2；2026-09-29 按新样例重做）。
 * 第一遍光线步进（距离场），每个像素写两张图：颜色（白、灰、外轮廓）和 G 缓冲（部位号、深度、法线）。
 *   外轮廓：光线没打中手，按它离手最近的距离画 —— 离表面不到一条线宽就是墨（正交投影下这就是到轮廓的屏幕距离，线宽处处一样）。
 *   灰：两道月牙（掌左下宽、右缘窄；按手自己的坐标量侧转，转手时不会整片变灰）；指缝右侧的细灰条是前面那根手指挡住左上前方的光；
 *     袖口里面一块灰。
 * 里面的线在屏幕上做（三渲二常用的部位号描线）：相邻像素部位不同、前面那块比后面那块浅过 gap（遮挡），
 *   或者两块表面在交线上折过 crease 角（两根手指贴在一起），就在交界处放一个种子；跳跃泛洪（JFA）求每个像素到最近种子的距离，
 *   遮挡线只长在后面那块上（和外轮廓一样画在前一块的外面），宽度一整条外描边、线头自然是圆的 —— 样例里指缝、拇指、袖口那几笔就是这样。
 *   前后两块并得很顺（手指根并进掌、拇指根、袖口中段）的地方深度连续、法线也连续，不出线。
 * 手指之间的线（10-02 起，render.edges.layer）不走部位号交界，按前后层次画遮挡：每根手指投到画面上的轮廓 + 骨架深度，
 *   前面那根的轮廓接着画到后面那根上（T 字接头），后面那根碰到它就断；手指并进掌里就收掉。详见第一遍的 uLayer 一段。
 * 掌的外形是一条闭合三次 B 样条，先烘成一张二维距离纹理，步进时双线性取值再拉成圆边厚片。 */
"use strict";
const HandToonView = (() => {
  const INK = [0x14 / 255, 0x14 / 255, 0x13 / 255], WHITE = [0xfd / 255, 0xfd / 255, 0xfd / 255], GRAY = [0xd1 / 255, 0xd2 / 255, 0xd5 / 255];
  const VS = `#version 300 es
in vec2 aPos; out vec2 vUv;
void main(){ vUv = aPos * .5 + .5; gl_Position = vec4(aPos, 0., 1.); }`;
  const BAKE = `#version 300 es
precision highp float;
in vec2 vUv; uniform sampler2D uLine; uniform int uN; uniform vec4 uRect; uniform vec2 uC[64]; uniform int uNC;
out vec4 o;
vec2 bz(int i, float t){ float s = 1. - t; return s * s * s * uC[i * 4] + 3. * s * s * t * uC[i * 4 + 1] + 3. * s * t * t * uC[i * 4 + 2] + t * t * t * uC[i * 4 + 3]; }
vec2 bz1(int i, float t){ float s = 1. - t; return 3. * s * s * (uC[i * 4 + 1] - uC[i * 4]) + 6. * s * t * (uC[i * 4 + 2] - uC[i * 4 + 1]) + 3. * t * t * (uC[i * 4 + 3] - uC[i * 4 + 2]); }
vec2 bz2(int i, float t){ return 6. * (1. - t) * (uC[i * 4 + 2] - 2. * uC[i * 4 + 1] + uC[i * 4]) + 6. * t * (uC[i * 4 + 3] - 2. * uC[i * 4 + 2] + uC[i * 4 + 1]); }
void main(){
  vec2 p = uRect.xy + vUv * uRect.zw;
  float d = 1e10;
  for(int i = 0; i < 16; i++){
    if(i >= uNC) break;
    float bt = 0., bd = 1e10;
    for(int k = 0; k <= 24; k++){ float t = float(k) / 24.; vec2 q = bz(i, t) - p; float e = dot(q, q); if(e < bd){ bd = e; bt = t; } }
    for(int k = 0; k < 6; k++){ vec2 q = bz(i, bt) - p, a = bz1(i, bt); float f = dot(q, a), g = dot(a, a) + dot(q, bz2(i, bt)); if(abs(g) > 1e-6) bt = clamp(bt - f / g, 0., 1.); }
    vec2 q = bz(i, bt) - p; d = min(d, dot(q, q));
  }
  float s = 1.;
  for(int i = 0; i < 2048; i++){
    if(i >= uN) break;
    int j = i == 0 ? uN - 1 : i - 1;
    vec2 a = texelFetch(uLine, ivec2(i, 0), 0).xy, b = texelFetch(uLine, ivec2(j, 0), 0).xy, e = b - a, w = p - a;
    bvec3 c = bvec3(p.y >= a.y, p.y < b.y, e.x * w.y > e.y * w.x);
    if(all(c) || all(not(c))) s = -s;
  }
  o = vec4(s * sqrt(d), 0., 0., 1.);
}`;
  // ── 第一遍：光线步进 → 颜色 + G 缓冲 ─────────────────────────────────────
  const MARCH = `#version 300 es
precision highp float;
in vec2 vUv;
uniform vec4 uBox;
uniform mat3 uCam; uniform vec3 uPivot; uniform vec2 uRoll;   // 整幅画面绕 pivot 顺时针转（cos, sin）
uniform vec4 uA[65], uB[65];  // 每根手指 uPer 段：掌骨隆起（拇指没有，跳过）、三节指骨各细分成 n 小段（光滑的管子，n ≤ 4）
uniform int uPer;
uniform vec4 uFB[5];
uniform vec4 uAll;
uniform mat3 uHandM; uniform vec3 uHandT;
uniform sampler2D uPalm; uniform vec4 uPalmRect; uniform vec2 uPalmSize; uniform float uPalmH, uDome;
uniform vec4 uPalmS;          // 掌的关键帧缩放：横、竖倍数，绕手自己平面里的掌心 (z, w)
uniform mat3 uCuffM; uniform vec3 uCuffC; uniform vec3 uCuff;   // 手套筒（10-06）：三个轴（开口长轴、筒轴朝外、开口短轴）、筒起点（掌里）、开口两个半径 + 筒长
uniform vec4 uGlove; uniform vec2 uGlove2;                        // 手腕那头的半径倍数 xy、张开快慢、壁厚（半）；卷边半径、实心那截的比例
uniform vec4 uK; uniform vec4 uKT; uniform float uKTLow; uniform float uKJT; uniform float uKA;
uniform vec2 uKFar;   // 四指中、末节并进掌里的量，和从近节过渡过去的宽度（单位）：只有指根那一截圆滑地并进掌里，卷在掌心上的指尖不并，边上照样出线
uniform float uW, uPx;
uniform vec2 uLineBias;              // 画线用的部位号：手指、拇指按原始距离减去这么多（单位）跟掌比 —— 手指之间的线顺着交界往手背上多走一截
uniform vec3 uInk, uWhite, uGray;
uniform vec4 uDecal[30];             // 贴在骨架上的描线（指缝笔、袖口两笔、掌纹）：每条三个点，xyz + 该点线宽（相对里线宽，0 表示这条不画）
uniform float uDecalTone[10];        // 每条的深浅：0 墨 … 1 白（掌纹是深灰）
uniform float uDecalMask[10];        // 1：只画在掌 / 袖口上（袖口两笔往外伸进外轮廓里接上，伸出去的那截不能画到手指上）
uniform vec3 uSeam;                  // 里线宽（单位）、（空）、遮挡容差
uniform vec4 uLayer;                 // 手指之间的遮挡线：x 开关、y 前后差从这么多起出线、z 到这么多满宽、w 线宽（单位）
uniform vec3 uPairOff;               // 食指-中指、中指-无名指、无名指-小指这三对之间改画指缝笔（hand-toon.js pairStrokes）：渲染器自己的遮挡线、沟线不画
uniform vec4 uLayerC;                // 食指到小指各卷了多少（0 伸直 … 1 卷紧）
uniform vec4 uCF;                    // 两根卷指之间（layer.curledFront）：x 这一帧的分量（姿势的 line.curledFront，0–1，切换时插值）、y 卷过多少算卷指、z 线沿前面那根的轮廓最多画到离后面那根多远（单位）、w 线头收尖占这段的比例
                                     // —— 两根卷指之间不再沿两根形体的分界画沟线（分界贴着后面那根指节的边，是弯的），改沿前面那根手指自己的轮廓往下画（管子侧边，直的）
uniform vec2 uCF2;                   // x：卷指之间的线沿前面那根的轮廓画到它高出掌面这么多（× 半径，可以是负的：埋进手背）为止
uniform float uLineProx;             // 画线部位号里，卷过这么多的手指只按掌骨 + 近节量（1 = 不用）
uniform vec2 uLayerC2;               // x：两根都卷过它时这对手指之间不画遮挡线、交给沟线（两套线错半个线宽接上会成台阶）；y 开关
uniform vec4 uLayer2;                // x：V 口底的小钩最多越过后面那根手指的轮廓多远（单位）；y：1 = 前后差按 'surface' 量；z：粗细系数低于它的零碎不画；w：后面那根手指露出掌面从 uLayerK.w 起再走多少（× 半径）到满宽
uniform vec4 uLayerK;                // x 按排位让前后（每差一位多少单位：食指在中指前、中指在无名指前……）、y 拇指的排位、z 前面那根手指露出掌面至少多少才画（× 半径）、w 后面那根手指的同一门槛
layout(location = 0) out vec4 oColor;
layout(location = 1) out vec4 oG;    // 部位号（0 没打中、1 掌、2–6 拇指到小指、7 袖口）、画面深度、画面法线 xy
layout(location = 3) out vec4 oL;    // 手指之间的遮挡线（单独一张：合成时去掉孤立的碎点）
layout(location = 2) out vec4 oD;    // 贴在骨架上的描线（指缝笔等）盖了多少墨：叠里线时它附近的部位交界线让给它，不画成双线
float smin(float a, float b, float k){ if(k <= 0.) return min(a, b); float h = max(k - abs(a - b), 0.) / k; return min(a, b) - h * h * k * .25; }
float sdRoundCone(vec3 p, vec3 a, vec3 b, float r1, float r2){
  r1 = max(r1, 0.); r2 = max(r2, 0.);
  vec3 ba = b - a; float l2 = dot(ba, ba); float rr = r1 - r2;
  if(l2 <= max(rr * rr, 1e-8)) return length(p - (r1 >= r2 ? a : b)) - max(r1, r2);
  float a2 = l2 - rr * rr; float il2 = 1. / l2;
  vec3 pa = p - a; float y = dot(pa, ba); float z = y - l2;
  vec3 xv = pa * l2 - ba * y; float x2 = dot(xv, xv); float y2 = y * y * l2; float z2 = z * z * l2;
  float k = sign(rr) * rr * rr * x2;
  if(sign(z) * a2 * z2 > k) return sqrt(x2 + z2) * il2 - r2;
  if(sign(y) * a2 * y2 < k) return sqrt(x2 + y2) * il2 - r1;
  return (sqrt(x2 * a2 * il2) + y * rr) * il2 - r1;
}
float palm2(vec2 q){
  vec2 u = (q - uPalmRect.xy) / uPalmRect.zw * uPalmSize - .5, c = clamp(u, vec2(0.), uPalmSize - 1.);
  ivec2 i = ivec2(floor(c)), j = min(i + ivec2(1), ivec2(uPalmSize) - ivec2(1)); vec2 f = c - vec2(i);
  float a = texelFetch(uPalm, i, 0).x, b = texelFetch(uPalm, ivec2(j.x, i.y), 0).x, cc = texelFetch(uPalm, ivec2(i.x, j.y), 0).x, d = texelFetch(uPalm, j, 0).x;
  float v = mix(mix(a, b, f.x), mix(cc, d, f.x), f.y);
  float out_ = length((u - c) / uPalmSize * uPalmRect.zw);
  return out_ > 0. ? sqrt(v * v + out_ * out_) : v;
}
vec3 handLocal(vec3 p){ return transpose(uHandM) * (p - uHandT); }
float sdPalm(vec3 p){
  vec3 q = handLocal(p);
  float s = palm2((q.xy - uPalmS.zw) / uPalmS.xy + uPalmS.zw) * min(uPalmS.x, uPalmS.y);
  vec2 w = vec2(s + uPalmH, abs(q.z));
  return min(max(w.x, w.y), 0.) + length(max(w, 0.)) - uPalmH - uDome * smoothstep(0., 50., -s);
}
// 椭圆的近似有号距离（单位）：按梯度把 e − 1 换成长度。
float sdEll(vec2 q, vec2 r){ float e = length(q / r); float g = length(q / (r * r)) / max(e, 1e-4); return (e - 1.) / max(g, 1e-4); }
// 手套筒（与 hand-toon.js 的 sdGlove 逐式对应）：薄壁椭圆筒从手腕那头张到开口，末端一圈卷边，靠手掌那一截实心；
// 返回 (距离, 灰)：灰 = 筒里面的内壁（从开口看进去）。原来的袖口软垫（实心椭圆片 + 开口里按位置画的一块灰）不用了。
vec2 sdCuff(vec3 p){
  vec3 q = transpose(uCuffM) * (p - uCuffC);
  float L = uCuff.z, k = pow(clamp(q.y / L, 0., 1.), uGlove.z);
  vec2 r = uCuff.xy * mix(uGlove.xy, vec2(1.), k);
  float de = sdEll(q.xz, r), ds = abs(de) - uGlove.w, dy = max(-q.y, q.y - L);
  float shell = min(max(ds, dy), 0.) + length(max(vec2(ds, dy), 0.));
  float lip = length(vec2(sdEll(q.xz, uCuff.xy), q.y - L)) - uGlove2.x;
  float plug = max(max(de, -q.y), q.y - L * uGlove2.y);
  float d = min(min(shell, lip), plug);
  float gray = (1. - smoothstep(-uGlove.w * .3, uGlove.w * .3, de)) * smoothstep(L * uGlove2.y - 1., L * uGlove2.y + 2., q.y);
  return vec2(d, gray);
}
float sdFinger(vec3 p, int f){ float df = 1e5, k = f == 0 ? uKJT : uK.w; for(int j = 0; j < 13; j++){ if(j >= uPer) break; if(f == 0 && j == 0) continue; int s = f * uPer + j; df = smin(df, sdRoundCone(p, uA[s].xyz, uB[s].xyz, uA[s].w, uB[s].w), k); } return df; }
// 四指：距离 + 「这一点离指根那一截（掌骨隆起 + 近节）有多近」的权重（1 = 近节那头，0 = 中、末节那头）。
vec2 sdFingerW(vec3 p, int f){
  float dn = 1e5, dr = 1e5; int nn = 1 + (uPer - 1) / 3;
  for(int j = 0; j < 13; j++){ if(j >= uPer) break; int s = f * uPer + j; float d = sdRoundCone(p, uA[s].xyz, uB[s].xyz, uA[s].w, uB[s].w); if(j < nn) dn = smin(dn, d, uK.w); else dr = smin(dr, d, uK.w); }
  return vec2(smin(dn, dr, uK.w), clamp((dr - dn) / max(uKFar.y, 1e-3) + .5, 0., 1.));
}
float kThumb(vec3 p){ vec2 q = handLocal(p).xy - uKT.xy; return mix(uK.y, uKTLow, smoothstep(0., uKT.w, dot(q, vec2(cos(uKT.z), sin(uKT.z))))); }
// 返回 (距离, 灰, 部位号, 高出量)。部位号按「哪一块的原始形体离这点最近」定（不看并合）：两根手指之间的交界就是两根原始手指的
// 等距线，从轮廓的凹口一路连到它们并进掌里的地方。高出量 = 掌（含袖口）的原始距离 − 这根手指的原始距离：手指鼓出掌面多少，
// 并进掌里的那一圈趋近 0 —— 手指之间的线按它收尖（手指在掌上冒头的那一截有线，没进掌里就渐细收掉，不在掌上留一截断头）。
vec4 map(vec3 p){
  float palm = sdPalm(p); vec2 cf = sdCuff(p);
  float body = smin(palm, cf.x, uK.z), raw = min(palm, cf.x);
  float d = body, part = palm < cf.x ? 0. : 6., mat = palm < cf.x ? 0. : cf.y, m = 0.;
  { float k = kThumb(p);
    if(length(p - uFB[0].xyz) - uFB[0].w <= body + k){ float df = sdFinger(p, 0); d = min(d, smin(body, df, k)); if(df < raw){ raw = df; part = 1.; mat = 0.; m = min(palm, cf.x) - df; } } }
  // 四指先相互并一下（uKA：两指之间窄到这个量级的缝抹平），再并进掌里。
  float F = 1e5, best = 1e5, wb = 1.; int bi = -1;
  for(int f = 1; f < 5; f++){
    if(length(p - uFB[f].xyz) - uFB[f].w > body + uK.x + uKA) continue;
    vec2 dw = sdFingerW(p, f); float df = dw.x; if(df < best){ best = df; bi = f; wb = dw.y; } F = smin(F, df, uKA);
  }
  if(bi > 0){ d = min(d, smin(body, F, mix(uKFar.x, uK.x, wb))); if(best < raw){ part = float(bi + 1); mat = 0.; m = min(palm, cf.x) - best; } }
  return vec4(d, mat, part, m);
}
float sd(vec3 p){ return map(p).x; }
// 画线用的部位号与高出量（只在打中的那一点算一次）：手指、拇指的原始距离先减去 uLineBias 再跟掌（含袖口）比，谁近算谁。
// 指节在手背上的那一截本来被掌盖过去（掌是一块厚片），这样手指之间的交界会从轮廓的凹口顺着两根手指一直往手背上走一截，
// 像样例那样从凹口画下去的指缝线；走到哪里收尖由高出量定（= 掌的距离 − 这根手指减过的距离，到这一块的边上归零）。
// 遮挡线仍按真实部位号（g.x）判断，不受这里影响。返回 (部位号：1 掌 / 袖口、2 拇指、3–6 食指到小指, 高出量)。
// 手指在这里按「骨架折线 + 一样粗」的胶囊量（不带关节鼓包、半径不变）：两根手指之间的等距线因此是顺的，不跟着指节的鼓包拐来拐去。
// uLineOpt.x：四指手背上那一段（掌骨隆起）按近节的方向往回接（1）还是照掌骨隆起本来的方向（0）—— 掌骨隆起差不多竖着，
//   手指一外展，骨架在指根折一个角，两指之间的等距线就在指根高度折出一个台阶（食指—中指那道线的 S 折）；
// uLineOpt.y：拇指按每一节自己的粗细量（1，拇指从根到尖变细）还是整根按根部的粗细（0，横压在手背上的拇指四周会被线围成一圈）。
uniform vec3 uLineOpt;
float sdLineFinger(vec3 p, int f){
  float d = 1e5, r = uA[f * uPer + 1].w;
  // 卷着的手指（卷过 uLineProx）只按掌骨隆起 + 近节量：中、末节卷到下面看不见，算进来会让两根卷指之间的等距线在指节处拐弯（精确选择无名指和小指之间的小钩）。
  int nLast = f > 0 && uLineProx < 1. && uLayerC[f - 1] > uLineProx ? 1 + (uPer - 1) / 3 : 13;
  for(int j = 0; j < 13; j++){ if(j >= uPer || j >= nLast) break; if(f == 0 && j == 0) continue; int s = f * uPer + j;
    vec3 a = uA[s].xyz, b = uB[s].xyz;
    // 只对伸在画面里的手指这样接（近节越朝画面里卷，越照掌骨隆起本来的方向 —— 卷着的指节包在手背上的那一截本来就是掌骨的方向）。
    if(f > 0 && j == 0 && uLineOpt.x > .5){ vec3 dir = normalize(uB[s + 1].xyz - uA[s + 1].xyz); float w = clamp(1. - abs(dot(dir, uHandM[2])) * 2., 0., 1.); a = mix(a, b - dir * length(b - a), w); }
    vec3 ba = b - a, pa = p - a; float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0., 1.);
    float rr = f == 0 && uLineOpt.y > .5 ? mix(uA[s].w, uB[s].w, h) - r : 0.;
    d = min(d, length(pa - ba * h) - rr); }
  return d - r;
}
vec2 lineInfo(vec3 p){
  float body = min(sdPalm(p), sdCuff(p).x), bestV = body, part = 1.;
  float dT = sdLineFinger(p, 0) - uLineBias.y; if(dT < bestV){ bestV = dT; part = 2.; }
  for(int f = 1; f < 5; f++){ float df = sdLineFinger(p, f) - uLineBias.x; if(df < bestV){ bestV = df; part = float(f + 2); } }
  return vec2(part, body - bestV);
}
vec3 normalAt(vec3 p, float e){
  vec2 k = vec2(e, -e);
  return normalize(k.xyy * sd(p + k.xyy) + k.yyx * sd(p + k.yyx) + k.yxy * sd(p + k.yxy) + k.xxx * sd(p + k.xxx));
}
float closest(vec3 ro, vec3 rd, float a, float b){
  const float g = .381966;
  float c = a + (b - a) * g, d = b - (b - a) * g, fc = sd(ro + rd * c), fd = sd(ro + rd * d);
  for(int i = 0; i < 12; i++){
    if(fc < fd){ b = d; d = c; fd = fc; c = a + (b - a) * g; fc = sd(ro + rd * c); }
    else { a = c; c = d; fc = fd; d = b - (b - a) * g; fd = sd(ro + rd * d); }
  }
  return min(fc, fd);
}
float cover(float w, float m){ return w <= 0. ? 0. : clamp((w - m) / uPx + .5, 0., 1.) * clamp(w / uPx, 0., 1.); }
vec3 toView(vec3 q){ return transpose(uCam) * (q - uPivot) + uPivot; }
// 手指投到画面上的轮廓（2D 圆头锥的并：正交投影下一串球扫出来的管子，轮廓就是投影后的一串圆扫出来的形状）：
// 返回 (画面上到轮廓的有号距离, 最近那一点的骨架深度)。
float cro2(vec2 a, vec2 b){ return a.x * b.y - a.y * b.x; }
float sdCone2(vec2 p, vec2 pa, vec2 pb, float ra, float rb, out float hh){
  p -= pa; pb -= pa; float h = dot(pb, pb);
  hh = clamp(dot(p, pb) / max(h, 1e-6), 0., 1.);
  float b = ra - rb;
  if(h <= b * b + 1e-4) return length(p - (ra >= rb ? vec2(0.) : pb)) - max(ra, rb);
  vec2 q = vec2(abs(dot(p, vec2(pb.y, -pb.x))), dot(p, pb)) / h;
  vec2 c = vec2(sqrt(h - b * b), b);
  float k = cro2(c, q), m = dot(c, q), n = dot(q, q);
  if(k < 0.) return sqrt(h * n) - ra;
  if(k > c.x) return sqrt(h * (n + 1. - 2. * q.y)) - rb;
  return m - ra;
}
// 返回 (画面上到轮廓的有号距离, 最近那一点的骨架深度, 这一点高出掌面多少, 这一点的半径)：高出量 = 骨架点到掌的距离 + 手指半径
// （这一截手指的管子露出掌面多少；并进掌里的指根是负的）。
vec4 tube2(vec2 xy, int f){
  float best = 1e5, z = 0.; vec3 P = vec3(0.); float r = 0.;
  for(int j = 0; j < 13; j++){ if(j >= uPer) break; if(f == 0 && j == 0) continue; int s = f * uPer + j;
    vec3 a = toView(uA[s].xyz), b = toView(uB[s].xyz); float hh, d = sdCone2(xy, a.xy, b.xy, uA[s].w, uB[s].w, hh);
    if(d < best){ best = d; z = mix(a.z, b.z, hh); P = mix(uA[s].xyz, uB[s].xyz, hh); r = mix(uA[s].w, uB[s].w, hh); } }
  return vec4(best, z, best < 1e4 ? (min(sdPalm(P), sdCuff(P).x) + r) / max(r, 1.) : -1., r);
}
// 这一点离手指 f 的投影轮廓最近的地方是不是落在整根手指的两个端头上（指根那头的圆头、指尖的圆头）—— 是就返回 1。
// 卷指之间的线只沿管子的侧边画（直的），走到指根的圆头就停（不绕着圆头拐成 J 钩）。
float tubeCap(vec2 xy, int f){
  float best = 1e5, cap = 0.; int j0 = f == 0 ? 1 : 0;
  for(int j = 0; j < 13; j++){ if(j >= uPer) break; if(j < j0) continue; int s = f * uPer + j;
    vec3 a = toView(uA[s].xyz), b = toView(uB[s].xyz); float hh, d = sdCone2(xy, a.xy, b.xy, uA[s].w, uB[s].w, hh);
    if(d < best){ best = d; cap = (j == j0 && hh < .001) || (j == uPer - 1 && hh > .999) ? 1. : 0.; } }
  return cap;
}
float rankOf(int f){ return f == 0 ? uLayerK.y : float(f); }
// 贴在骨架上的描线：三点折线投到画面，线宽沿线插值、两头圆；只画在没被更浅的东西挡住的表面上（打中点不比线浅过容差）。
float seg2(vec2 p, vec2 a, vec2 b, out float h){ vec2 pa = p - a, ba = b - a; h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0., 1.); return length(pa - ba * h); }
vec2 decalInk(vec2 xy, float zHit, int part){
  float ink = 0., tone = 0.;
  for(int k = 0; k < 10; k++){
    vec4 P0 = uDecal[k * 3], P1 = uDecal[k * 3 + 1], P2 = uDecal[k * 3 + 2];
    if(P0.w <= 0. && P1.w <= 0. && P2.w <= 0.) continue;
    if(uDecalMask[k] > .5 && part != 0 && part != 6) continue;
    vec3 A = toView(P0.xyz), B = toView(P1.xyz), C = toView(P2.xyz);
    float h1, h2, d1 = seg2(xy, A.xy, B.xy, h1), d2 = seg2(xy, B.xy, C.xy, h2);
    float w1 = uSeam.x * mix(P0.w, P1.w, h1), w2 = uSeam.x * mix(P1.w, P2.w, h2);
    float c = 0.;
    if(zHit >= mix(A.z, B.z, h1) - uSeam.z) c = max(c, cover(w1 * .5, d1));
    if(zHit >= mix(B.z, C.z, h2) - uSeam.z) c = max(c, cover(w2 * .5, d2));
    if(c > ink){ ink = c; tone = uDecalTone[k]; }
  }
  return vec2(ink, tone);
}
void main(){
  vec2 xy = uBox.xy + vec2(vUv.x, 1. - vUv.y) * uBox.zw;
  xy = uPivot.xy + mat2(uRoll.x, -uRoll.y, uRoll.y, uRoll.x) * (xy - uPivot.xy);   // 画面顺时针转 roll：取逆时针转回去的那一点
  vec3 ro = uPivot + uCam * (vec3(xy, -600.) - uPivot), rd = uCam * vec3(0., 0., 1.);
  vec3 oc = ro - uAll.xyz; float bq = dot(oc, rd), cq = dot(oc, oc) - uAll.w * uAll.w, disc = bq * bq - cq;
  bool hit = false; vec4 hm = vec4(0.);
  float gm = 1e5, t = 0., t1 = 0.;
  float near = uW + 2. * uPx;
  if(disc >= 0.){
    float t0 = max(0., -bq - sqrt(disc)); t1 = -bq + sqrt(disc); t = t0;
    float s1 = 1e5, s2 = 1e5, ta = t0, tb = t0, sampleMin = 1e5, sampleAt = t0, sampleBefore = t0;
    for(int i = 0; i < 320; i++){
      vec4 m = map(ro + rd * t); float s = m.x;
      if(s < .004){ hit = true; hm = m; break; }
      if(s < sampleMin){ sampleMin = s; sampleAt = t; sampleBefore = tb; }
      if(s2 > s1 && s > s1 && s1 < near) gm = min(gm, closest(ro, rd, ta, t));
      ta = tb; tb = t; s2 = s1; s1 = s;
      t += max(s * .9, .02);
      if(t > t1) break;
    }
    if(!hit && sampleMin < min(near, gm)){ gm = sampleMin; gm = min(gm, closest(ro, rd, sampleBefore, min(t1, sampleAt + near))); }
  }
  if(!hit){
    float a = gm < 1e4 ? cover(uW, gm) : 0.;
    oColor = vec4(0.); oG = vec4(0., 1e4, 0., 0.); oD = vec4(0., 0., 0., a); oL = vec4(0.);
    return;
  }
  vec3 p = ro + rd * t; int part = int(hm.z + .5);
  // 擦着轮廓打中的像素：往里走几步看最深到哪，没多深就是轮廓边上；穿出去以后没再打中就是外轮廓（墨），后面还有东西就留白（里线在后一遍画）。
  float cov = 1., outside = 1., fin = 0., tf = t;
  for(int k = 1; k <= 5; k++){ float tt = t + float(k * k) * .5, s = sd(ro + rd * tt); if(s < fin){ fin = s; tf = tt; } }
  if(fin > -3. * uPx){ fin = min(fin, closest(ro, rd, t, t + 14.)); cov = clamp(-fin / uPx + .5, 0., 1.); }
  if(cov < 1.){
    float tt = tf; bool back = false, out_ = false;
    for(int i = 0; i < 200; i++){
      float s = sd(ro + rd * tt);
      if(!out_){ if(s > .05) out_ = true; tt += max(abs(s), .3); }
      else { if(s < .01){ back = true; break; } tt += max(s * .9, .05); }
      if(tt > t1) break;
    }
    outside = back ? 0. : 1.;
  }
  // 颜色只放底色（白、袖口里的灰），墨单独记在 oD.w：外轮廓压进这一像素的那一份 + 贴在骨架上的描线。墨最后统一抹圆（INK）再叠上去。
  vec3 surf = mix(uWhite, uGray, hm.y);   // 袖口里面那块灰；别的灰在叠线那一遍按屏幕错位做
  float fa = outside > .5 ? cov : 1.;
  vec3 fill = outside > .5 ? surf : mix(uWhite, surf, cov);
  vec2 dk = decalInk(xy, t - 600., part);
  // 手指之间的线：按前后层次画遮挡 ——
  // 画面上落在 A 手指轮廓外侧一条线宽之内、底下看到的是另一根手指 B（或者 B 刚并进去的掌面），而 A 的骨架比 B 的骨架浅过门槛
  // （同样深时按排位：食指在中指前、中指在无名指前、无名指在小指前），A 就挡在 B 前面：把 A 的轮廓接着画到 B 上，
  // 和外轮廓一样画在 A 的外面、等宽 —— 前面那根的轮廓顺着连下来，后面那根的轮廓碰到它就断（T 字接头）。
  // B 沉进掌里（骨架比掌面深过半径的一部分）、A 自己沉进掌里，线就收掉；手指压在掌面上（指尖搁在掌心）按 A 高出掌面多少画。
  float lay = 0.;
  if(uLayer.x > .5){
    float zh = t - 600.;
    vec4 TT[5] = vec4[5](tube2(xy, 0), tube2(xy, 1), tube2(xy, 2), tube2(xy, 3), tube2(xy, 4));
    int vis = part >= 1 && part <= 5 ? part - 1 : -1;
    for(int a = 0; a < 5; a++){
      vec4 A = TT[a];
      // 不在 A 轮廓外侧一条线宽内，或 A 这一截并进掌里了（底下直接看到的就是 B 时放宽：A 刚从掌里冒出来、紧挨着 B 的那一截照样算 —— 线从接头处连着画，不断成一截浮着的短线）。
      float aMin = vis >= 0 ? uLayerK.z - uLayer2.w : uLayerK.z;
      // 卷指（layer.curledFront）：可见的只有指节那一包，往下那截管子埋在手背里 —— 照样沿它的轮廓画（两根卷指之间的那道沟在手背上的样子），
      // 只要后面那根卷指就在旁边；高出掌面的门槛放到 uCF2.x，不管它是不是在看到的表面后面。B 不是卷指时下面照原来的规矩再查一遍。
      bool aCurl = uCF.x > .02 && a >= 1 && uLayerC[max(a - 1, 0)] > uCF.y;
      float aMinR = aCurl ? min(aMin, uCF2.x) : aMin;
      // 卷指的轮廓外侧、看到的却还是 A 自己（两根卷指在凹口处并合的那一圈圆角）：当作底下是掌，往下找旁边的卷指 —— 线从凹口一路连下来，不断开。
      int visA = a == vis && aCurl ? -1 : vis;
      if(A.x <= 0. || A.x > uLayer.w + 2. * uPx || (a == vis && !aCurl) || A.z < aMinR) continue;
      bool hidden = A.y - A.w > zh + uLayer.z;   // A 这一截整个在看到的表面背后（卷到掌心那面的指尖）：被挡住了
      if(hidden && !aCurl) continue;
      // 底下那一层：看到的是哪根手指就是它；看到的是掌（并合的圆角），就是轮廓罩住这一点、露出掌面的最浅那根手指。
      // V 口底下（两根手指的管子没叠上、中间是掌的圆角）：离 B 的轮廓不到 uLayer2.x 的地方也算在 B 上，线顺着 A 的轮廓越过 V 口底再走一小段（样例 V 口底的那一小钩），走远就渐细收掉。
      float zb = 1e5, rb = 0., tip = 1.; bool cp = false;
      if(visA >= 0) { zb = TT[visA].y; rb = rankOf(visA); cp = aCurl && visA >= 1 && uLayerC[max(visA - 1, 0)] > uCF.y; }
      else for(int b = 0; b < 5; b++){ if(b == a) continue; vec4 B = TT[b];
        bool bc = aCurl && b >= 1 && uLayerC[max(b - 1, 0)] > uCF.y;
        float reach = bc ? uCF.z * uCF.x : uLayer2.x;
        if(B.x > reach || B.y >= zb) continue;
        // 罩在 B 的轮廓里（两根手指叠着）：按 B 露出掌面多少收尖；在 B 的轮廓外（V 口底，中间是掌的圆角）：只按离 B 的轮廓多远收尖，走出 uLayer2.x 就没了。
        // 两根卷指：沿 A 的轮廓一直画到离 B 的轮廓 uCF.z 为止，只在最后 uCF.w 那一段收尖（线是直的、等宽的）。
        float tb = B.x <= 0. ? smoothstep(uLayerK.w, uLayerK.w + uLayer2.w, B.z) : bc ? 1. - smoothstep(reach * (1. - uCF.w), reach, B.x) : (1. - smoothstep(0., uLayer2.x, B.x)) * step(-.5, B.z);
        if(tb > .01){ zb = B.y; rb = rankOf(b); tip = tb; cp = bc; } }
      if((hidden || A.z < aMin) && !cp) continue;
      if(cp && (hidden || A.z < aMin) && tubeCap(xy, a) > .5) continue;   // 埋着的那截只画侧边，不绕指根的圆头
      if(zb < 1e4 && a >= 1 && rb >= 1. && rb <= 4.){ int lo = min(a, int(rb + .5)), hi = max(a, int(rb + .5)); if(hi == lo + 1 && uPairOff[lo - 1] > .5) continue; }
      float front;
      // 前后差的两种量法（layer.front）：
      //   'depth'：B 的骨架深度 − A 的骨架深度 + 排位加成（A 比 B 浅才画）；
      //   'surface'：不看 B 的深度，只看 A 自己 —— A 这一截整截浮在掌面上（高出 1.5 个半径）、骨架比看到的表面浅过门槛才画。
      //   'hybrid'（默认，10-02 第 5 步）：底下直接看到的就是 B（真叠着）时按 'depth'，别的地方（V 口底、并合的圆角）按 'surface' ——
      //     真叠着的地方前面那根手指的轮廓一路连到它并进掌里（精确选择中指压无名指、正常选择食指压中指），V 口底不往掌里拖线。
      //   10-02 实测和 11 张样例的里线吻合（合计）：hybrid 6.11 > surface 6.05；surface 是第 2–4 步时一处 if / else 接错意外得出的。
      float floatFront = A.z > 1.5 ? zh - A.y - uLayer.z : -1.;   // 底下只有掌：A 整截浮在掌面上（指尖搁在掌心、横过掌面的拇指）才画
      if(zb < 1e4) front = uLayer2.y > .5 && !(uLayer2.y > 1.5 && visA >= 0) && !cp ? floatFront : zb - A.y + uLayerK.x * (rb - rankOf(a));
      else front = floatFront;
      // 两根都卷着的手指之间交给沟线（seam.curledCut）。
      if(zb < 1e4 && !cp && uLayerC2.y > .5 && a >= 1 && rb >= 1. && rb <= 4. && min(uLayerC[a - 1], uLayerC[int(rb + .5) - 1]) > uLayerC2.x) continue;
      if(front <= uLayer.y) continue;
      // 线头：A 或 B 快并进掌里时渐细收掉（高出量从门槛起再走 0.25 个半径到满宽）。
      float fade = cp ? smoothstep(aMinR, aMinR + .25, A.z) : smoothstep(aMin, aMin + .25, A.z);
      // 粗细系数太小的零碎（门槛上下的小片）不画：线要么够粗、要么没有，不留孤立的小墨点。
      float k = smoothstep(uLayer.y, uLayer.z, front) * fade * tip; if(k < uLayer2.z) continue;
      lay = max(lay, cover(uLayer.w * k, A.x));
    }
  }
  vec2 li = lineInfo(p);
  oColor = vec4(fill * fa, fa); oD = vec4(dk.x * cov, clamp(li.y / 40., 0., 1.), li.x / 8., max((1. - cov) * outside, dk.x * cov)); oL = vec4(lay * cov, 0., 0., 1.);

  // G 缓冲的法线用真表面（小步长）：两块硬接的地方（手指挨手指）法线要跳，灰用的大步长法线会把折痕抹平。
  vec3 nv = transpose(uCam) * normalAt(p, .25);
  oG = vec4(float(part + 1), t - 600., nv.xy);
}`;
  // ── 第二遍：在部位交界放种子 ─────────────────────────────────────────────
  // 种子：(x, y) 交界的位置（两个像素中心的中点，像素坐标）、前面那块的深度、类型（1 遮挡：只往后面那块长；2 折痕：两边各长半条）。
  // 种子：(x, y) 交界的位置（两个像素中心的中点，像素坐标）、两块的部位号（小号 × 8 + 大号）、线的浓度 v（0–1，线宽 = 满宽 × v）。
  // 线是骑在交界上的一条等宽的线，只有浓度决定它在哪里收尖：
  //   · 两根手指（含拇指）之间：一直有线（并排的指节、并拢的两指、手指叠在手指上），只按两边手指高出掌面多少收尖 ——
  //     指节冒头的地方是满宽，从轮廓的凹口一路接下来；并进掌里的地方渐细收掉。不再按深度差开关（深度差在门槛上下晃就是断断续续的虚线）。
  //   · 手指压在掌上、袖口压在掌上：按遮挡（前后两块的深度差）定，从门槛起渐粗；并得很顺的地方深度连续，不出线。
  const SEED = `#version 300 es
precision highp float;
uniform vec3 uLineOpt;
uniform float uLayerOn;   // 手指之间改用按前后层次的遮挡线（第一遍画）：这里不再按画线部位号（带偏移、会拖进掌里）给两根手指之间放种子
uniform vec4 uSeamF;     // 两根手指挤在一起时的沟（10-02，拳头的指节缝）：x 开关、y 四指 / z 拇指画线部位号的偏移（换回真实高出量用）、w 1 = 按画线部位号找交界
uniform vec4 uSeamFK;    // 沟线：两边手指都高出掌面从 x 起出线、到 y 满宽（单位）；两根都卷着时改从 z 起、到 w 满宽
uniform vec4 uCurl;      // 食指到小指各卷了多少（0 伸直 … 1 卷紧）
uniform vec2 uSeamCF;         // layer.curledFront 开着时（x），两根都卷过 y 的手指之间不画沟线（交给沿前面那根轮廓的遮挡线）
uniform vec3 uPairOffS;       // 同 uPairOff（这三对之间不放沟线种子）
uniform float uSeamMinCurl;   // 一根卷过这么多、另一根没有（伸直的手指压卷指）：这一对不画沟线，交给遮挡线 —— 两套线错半个线宽接上会成台阶
uniform vec2 uSeamShift;      // 沟线往深的那根手指那边挪多少（× 半个线宽，像素）、两根前后差到多少（单位）挪满 —— 外轮廓画在前面那根的外面，
                              // 沟线原来骑在交界正中，两者在凹口接上时错半个线宽成一个小钩（精确选择无名指和小指之间）
uniform sampler2D uG, uD; uniform vec4 uEdge;   // 遮挡：深度差从 x 起出线、到 y 满宽；手指之间：高出掌面从 z 起出线、到 w 满宽（单位）
out vec4 o;
void main(){
  ivec2 p = ivec2(gl_FragCoord.xy), sz = textureSize(uG, 0);
  vec4 g = texelFetch(uG, p, 0);
  o = vec4(-1e5, -1e5, 0., 0.);
  if(g.x < .5) return;
  vec4 dg = texelFetch(uD, p, 0); float mg = dg.y * 40.;
  int a = int(g.x + .5), la = int(dg.z * 8. + .5);
  float best = 1e9; bool isSeam = false;
  for(int dy = -1; dy <= 1; dy++) for(int dx = -1; dx <= 1; dx++){
    if(dx == 0 && dy == 0) continue;
    ivec2 q = p + ivec2(dx, dy); if(any(lessThan(q, ivec2(0))) || any(greaterThanEqual(q, sz))) continue;
    vec4 h = texelFetch(uG, q, 0);
    if(h.x < .5) continue;
    int b = int(h.x + .5);
    vec4 dh = texelFetch(uD, q, 0); int lb = int(dh.z * 8. + .5);
    // 掌和袖口之间不从这里描：袖口上沿在手腕正中压着掌，按遮挡会横贯手腕画一道；样例只在两侧各有一小笔（袖口两笔贴在袖口上画）。
    float gap = abs(g.y - h.y), v = a != b && !(min(a, b) == 1 && max(a, b) == 7) ? smoothstep(uEdge.x, uEdge.y, gap) : 0.;
    // 两个像素在画线的部位号里属于同一根手指（指节在手背上并进掌的那一圈）：真实部位号的交界只是并合处的几何边，不是遮挡，
    // 除非真的前后叠开很远，否则不出线 —— 不然这里冒出来的一小截会和指缝线错开半个线宽接上，成了 S 折、回勾。
    if(la == lb && la >= 2) v *= smoothstep(uEdge.y * 1.6, uEdge.y * 2.6, gap);
    float pair = float(min(a, b) * 8 + max(a, b));
    if(uLayerOn > .5 && min(a, b) >= 2 && max(a, b) <= 6){
      v = 0.;
      // 真实部位号（没加偏移，谁的原始形体离得近算谁）的交界：两根手指真挤在一起的那条沟。只在两边都鼓出掌面的地方画 ——
      // 拳头的指节缝从凹口往下、到两根手指并进手背为止；张开手的 V 口底两根手指之间是掌，这里没有交界，不会拖进掌里。
      if(uSeamF.x > .5 && uSeamF.w < .5 && a != b){
        float pa = la == a ? mg - (la == 2 ? uSeamF.z : uSeamF.y) : 0., pb = lb == b ? dh.y * 40. - (lb == 2 ? uSeamF.z : uSeamF.y) : 0.;
        v = smoothstep(uSeamFK.x, uSeamFK.y, min(pa, pb));
      }
    }
    // 另一种（uSeamF.w = 1）：按画线部位号（手指往掌上多认一截）的交界，但只在两边手指真的高出掌面（高出量减掉那截偏移）时画 ——
    // 拳头里近节压在手背上，真实部位号判成掌，交界只剩指节顶上一点；这样从凹口顺着两指之间一直画到手指沉进手背为止。
    if(uLayerOn > .5 && uSeamF.x > .5 && uSeamF.w > .5 && la != lb && la >= 2 && lb >= 2){
      float pa = mg - (la == 2 ? uSeamF.z : uSeamF.y), pb = dh.y * 40. - (lb == 2 ? uSeamF.z : uSeamF.y);
      float c = la >= 3 && lb >= 3 ? min(uCurl[la - 3], uCurl[lb - 3]) : 0.;
      float vf = smoothstep(mix(uSeamFK.x, uSeamFK.z, c), mix(uSeamFK.y, uSeamFK.w, c), min(pa, pb));
      if(la >= 3 && lb >= 3 && c < uSeamMinCurl && max(uCurl[la - 3], uCurl[lb - 3]) >= uSeamMinCurl) vf = 0.;
      if(uSeamCF.x > .02 && la >= 3 && lb >= 3 && c > uSeamCF.y) vf *= 1. - uSeamCF.x;   // 一伸一卷的一对（伸直的压卷着的）
      if(la >= 3 && lb >= 3){ int lo = min(la, lb) - 2, hi = max(la, lb) - 2; if(hi == lo + 1 && uPairOffS[lo - 1] > .5) vf = 0.; }
      if(vf > v){ isSeam = true; v = vf; pair = float(min(la, lb) * 8 + max(la, lb)); }
    }
    // uLineOpt.z：两根手指之间的线按两边高出量的较小者（0）还是平均（1）收尖 —— 一根正往掌里折（中指卷下去的半路）时，较小者让整段线提前收掉、断开。
    if(uLayerOn < .5 && la != lb && la >= 2 && lb >= 2){ float mh = dh.y * 40., vf = smoothstep(uEdge.z, uEdge.w, mix(min(mg, mh), .5 * (mg + mh), uLineOpt.z)); if(vf > v){ v = vf; pair = float(min(la, lb) * 8 + max(la, lb)); } }
    if(v <= .002) continue;
    float dd = float(dx * dx + dy * dy);
    if(dd < best || (dd == best && v > o.w)){
      best = dd; vec2 m = (vec2(p) + vec2(q)) * .5 + .5;
      if(isSeam && uSeamShift.x > 0.){ float gz = h.y - g.y; m += normalize(vec2(dx, dy)) * sign(gz) * uSeamShift.x * smoothstep(0., uSeamShift.y, abs(gz)); }
      o = vec4(m, pair, v); }
    isSeam = false;
  }
}`;
  // ── 跳跃泛洪：每个像素记住最近的种子 ─────────────────────────────────────
  const JFA = `#version 300 es
precision highp float;
uniform sampler2D uS; uniform int uStep; uniform float uWpx;
out vec4 o;
// 比的是「到种子的距离 − 这颗种子的半宽」：粗的线不会被旁边一颗细种子（线头、浅遮挡）抢走像素、在线上咬出缺口。
void main(){
  ivec2 p = ivec2(gl_FragCoord.xy), sz = textureSize(uS, 0);
  vec2 c = gl_FragCoord.xy; vec4 best = texelFetch(uS, p, 0); float bd = best.w > 0. ? distance(c, best.xy) - uWpx * .5 * best.w : 1e9;
  for(int dy = -1; dy <= 1; dy++) for(int dx = -1; dx <= 1; dx++){
    ivec2 q = p + ivec2(dx, dy) * uStep; if(any(lessThan(q, ivec2(0))) || any(greaterThanEqual(q, sz))) continue;
    vec4 s = texelFetch(uS, q, 0); if(s.w <= 0.) continue;
    float d = distance(c, s.xy) - uWpx * .5 * s.w; if(d < bd){ bd = d; best = s; }
  }
  o = best;
}`;
  // ── 种子的浓度沿线抹匀：每个种子取周围一小圈同一对部位的种子浓度的平均 —— 光线步进的零碎误差会让浓度一格高一格低，
  // 线就一截粗一截细；抹匀以后沿线是连贯的，要么一直有、要么顺着渐细收掉。
  const SMOOTH = `#version 300 es
precision highp float;
uniform sampler2D uS; uniform int uR;
out vec4 o;
void main(){
  ivec2 p = ivec2(gl_FragCoord.xy), sz = textureSize(uS, 0);
  vec4 s = texelFetch(uS, p, 0); o = s;
  if(s.w <= 0.) return;
  float sum = 0., n = 0.;
  for(int dy = -8; dy <= 8; dy++){ if(abs(dy) > uR) continue; for(int dx = -8; dx <= 8; dx++){ if(abs(dx) > uR || dx * dx + dy * dy > uR * uR) continue;
    ivec2 q = p + ivec2(dx, dy); if(any(lessThan(q, ivec2(0))) || any(greaterThanEqual(q, sz))) continue;
    vec4 t = texelFetch(uS, q, 0); if(t.w > 0. && abs(t.z - s.z) < .5){ sum += t.w; n += 1.; } } }
  // 周围同一对部位的种子太少：这是一个孤立的点、一小截（指尖刚冒出来一点的遮挡、零碎的误差），不是一条线 —— 去掉，不然泛洪时它会占掉一片、在旁边的线上咬缺口。
  o.w = n < float(uR) ? 0. : max(sum / max(n, 1.), .003);
}`;
  // ── 第三遍：把里线叠到颜色上 ───────────────────────────────────────────
  const COMPOSE = `#version 300 es
precision highp float;
uniform sampler2D uC, uG, uS, uD, uL; uniform float uWpx; uniform vec4 uEdge2; uniform vec3 uInk;  // 线宽（像素）；遮挡线宽随深度差：从 x 起 y 满、最细 z 倍；折痕线宽倍数 w
uniform float uFade;   // 遮挡线从这么浅（深度差，单位）开始长，宽度从零渐粗到 x 处的最细宽
uniform int uDebug;   // 1 部位号，2 深度，3 法线，4 种子
uniform vec4 uRimA, uRimB;   // 两道月牙：画面错位（像素，x 右 y 下）、上在哪些部位（z：掌+拇指 1；w：四指 1）
uniform vec3 uCastO;         // 指缝细灰条：画面错位（像素）、开关
uniform vec3 uGrayK;         // 灰 / 白（每个通道）
layout(location = 0) out vec4 o;    // 底色（白、灰），预乘
layout(location = 1) out vec4 oI;   // 墨的覆盖率（外轮廓、里线、描线），下一步抹圆
float bgAt(vec2 q){ ivec2 i = ivec2(floor(q)), sz = textureSize(uG, 0); if(any(lessThan(i, ivec2(0))) || any(greaterThanEqual(i, sz))) return 1.; return texelFetch(uG, i, 0).x < .5 ? 1. : 0.; }
// 整只手往 o 那边挪一截，挪过去以后盖不住的那一圈就是月牙（三个样本抹一点边）。
float rim(vec2 p, vec2 o){ if(dot(o, o) < .01) return 0.; vec2 q = vec2(o.x, -o.y), n = vec2(-q.y, q.x) / max(length(q), 1e-4) * .5; return (bgAt(p - q) + bgAt(p - q + n) + bgAt(p - q - n)) / 3.; }
// 里线在这一点的半宽（像素）：骑在交界上、两边各长一半，满宽处处一样，只在线头按浓度渐细（浓度已沿线抹匀，相邻像素挑到不同种子也不会一截粗一截细）。
float lineW(vec4 g, vec4 s){ return uWpx * .5 * clamp(s.w, 0., 1.); }
bool lineAt(vec2 q){
  ivec2 i = ivec2(floor(q)), sz = textureSize(uG, 0);
  if(any(lessThan(i, ivec2(0))) || any(greaterThanEqual(i, sz))) return false;
  vec4 g = texelFetch(uG, i, 0), s = texelFetch(uS, i, 0);
  if(g.x < .5 || s.w <= 0.) return false;
  return distance(vec2(i) + .5, s.xy) < lineW(g, s) - .5;
}
void main(){
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec4 c = texelFetch(uC, p, 0), g = texelFetch(uG, p, 0), s = texelFetch(uS, p, 0);
  float ink0 = texelFetch(uD, p, 0).w;
  // 遮挡线：一圈（2.2 条线宽外）上碰得到墨（连着外轮廓、别的线，或者它自己是一条够长的线）—— 一圈都空着的是总长不到两条线宽、又不连着别处的碎点 / 短截，不画
  // （圈要大过两颗挨着的碎点之间的距离，否则它们会互相碰到）。
  { float l = texelFetch(uL, p, 0).x;
    if(l > 0.){ ivec2 sz = textureSize(uD, 0); float rr = 2.2 * uWpx; int hit = 0;
      for(int k = 0; k < 24; k++){ float an = float(k) * .2617994; ivec2 q = clamp(p + ivec2(round(rr * vec2(cos(an), sin(an)))), ivec2(0), sz - 1);
        if(max(texelFetch(uD, q, 0).w, texelFetch(uL, q, 0).x) > .5) hit++; }
      if(hit > 0) ink0 = max(ink0, l); } }
  o = c; oI = vec4(ink0, 0., 0., 1.);
  if(uDebug > 0 && uDebug != 6) oI = vec4(0.);   // 6：照常画、只是不抹圆（看原始的墨）
  if(g.x > .5 && (uDebug == 0 || uDebug == 6)){
    int id = int(g.x + .5); float gr = 0.;
    bool pt = id == 1 || id == 2, fg = id >= 3 && id <= 6;
    if((pt && uRimA.z > .5) || (fg && uRimA.w > .5)) gr = max(gr, rim(gl_FragCoord.xy, uRimA.xy));
    if((pt && uRimB.z > .5) || (fg && uRimB.w > .5)) gr = max(gr, rim(gl_FragCoord.xy, uRimB.xy));
    if(fg && uCastO.z > .5){
      vec2 q = gl_FragCoord.xy - vec2(uCastO.x, -uCastO.y); ivec2 qi = ivec2(floor(q));
      vec4 h = texelFetch(uG, clamp(qi, ivec2(0), textureSize(uG, 0) - 1), 0);
      if(h.x > 1.5 && h.x < 6.5 && abs(h.x - g.x) > .5 && h.x < g.x && h.y < g.y - .5) gr = 1.;
    }
    o.rgb = mix(o.rgb, o.rgb * uGrayK, gr);
  }
  c = o;
  if(uDebug == 1){ vec3 P[8] = vec3[8](vec3(1.), vec3(.85), vec3(.9,.4,.3), vec3(.3,.7,.3), vec3(.3,.4,.9), vec3(.9,.8,.2), vec3(.7,.3,.8), vec3(.4,.8,.9)); o = g.x < .5 ? vec4(0.) : vec4(P[int(g.x + .5) % 8], 1.); return; }
  if(uDebug == 2){ o = g.x < .5 ? vec4(0.) : vec4(vec3(fract((g.y + 600.) / 40.)), 1.); return; }
  if(uDebug == 3){ o = g.x < .5 ? vec4(0.) : vec4(g.z * .5 + .5, g.w * .5 + .5, .5, 1.); return; }
  // 8：白模（不画描线）—— 按法线打一盏左上前方的灯，前面的东西在后面的东西上投一圈软影（看前后层次），摆姿势时看体积用。
  if(uDebug == 8){ if(g.x < .5){ o = vec4(0.); return; }
    vec3 n = vec3(g.z, g.w, sqrt(max(0., 1. - g.z * g.z - g.w * g.w))); float sh = .62 + .38 * max(dot(n, normalize(vec3(-.45, -.55, .7))), 0.);
    ivec2 sz = textureSize(uG, 0); float occ = 0.;
    for(int k = 0; k < 16; k++){ float an = float(k) * .3927; for(int r = 1; r <= 3; r++){ ivec2 q = clamp(p + ivec2(round(float(r) * 1.6 * uWpx * vec2(cos(an), sin(an)))), ivec2(0), sz - 1);
      vec4 h = texelFetch(uG, q, 0); if(h.x > .5 && h.y < g.y - 6.) occ += 1. / float(r); } }
    o = vec4(vec3(sh * (1. - .32 * clamp(occ / 10., 0., 1.))), 1.); return; }
  if(uDebug == 7){ float d = s.w > 0. ? distance(gl_FragCoord.xy, s.xy) : 99.; o = g.x < .5 ? vec4(0.) : vec4(s.w, d < lineW(g, s) ? 1. : 0., fract(s.z / 7.), 1.); return; }
  if(uDebug == 5){ float m = texelFetch(uD, p, 0).y * 40.; o = g.x < .5 ? vec4(0.) : vec4(fract(m / 4.), m / 40., g.x > 1.5 && g.x < 6.5 ? .6 : 0., 1.); return; }
  if(uDebug == 4){ vec4 s0 = texelFetch(uS, p, 0); float d = s0.w > 0. ? distance(gl_FragCoord.xy, s0.xy) : 99.; o = vec4(d < 1. ? mix(vec3(1.,.8,.2), vec3(1.,0.,0.), s0.w) : c.rgb, 1.); return; }
  if(g.x < .5) return;
  // 泛洪每个像素只记得一颗最近的种子；两条线挨得近时会互相抢像素、在线上咬出缺口。这一点的墨取周围一圈像素各自记住的种子里最浓的那一份（几条线的并）。
  float a = 0.;
  { vec2 c0 = gl_FragCoord.xy; ivec2 sz = textureSize(uS, 0);
    for(int k = 0; k < 17; k++){
      vec2 off = k == 0 ? vec2(0.) : (k < 9 ? .5 : 1.) * uWpx * vec2(cos(float(k) * .785398), sin(float(k) * .785398));
      ivec2 qi = clamp(ivec2(floor(c0 + off)), ivec2(0), sz - 1); vec4 sq = texelFetch(uS, qi, 0); if(sq.w <= 0.) continue;
      float wq = lineW(g, sq); if(wq < .3) continue;   // 细到看不见的线头不画（不留灰点）
      float aq = clamp(wq - distance(c0, sq.xy) + .5, 0., 1.); if(aq > a){ a = aq; s = sq; } } }
  if(a <= 0.) return;
  // 附近已经有贴在骨架上的描线：交界线让给它，免得两笔并排成双线、夹出白缝和小方框。
  // （孤立的墨点、碎线头在抹匀那一遍按种子数去掉了；这里不再按圈上有没有线去判 —— 那样会把贴着外轮廓的短短一截指缝线也删掉，线和轮廓之间断开。）
  { float rr = uWpx * 1.1 + 1.; if(texelFetch(uD, p, 0).x > .3) return;
    for(int k = 0; k < 12; k++){ float an = float(k) * .5235988; for(int m = 1; m <= 2; m++){ vec2 q = gl_FragCoord.xy + rr * float(m) * .5 * vec2(cos(an), sin(an)); ivec2 qi = ivec2(floor(q)), sz = textureSize(uD, 0);
      if(all(greaterThanEqual(qi, ivec2(0))) && all(lessThan(qi, sz)) && texelFetch(uD, qi, 0).x > .3) return; } } }
  oI.x = max(ink0, a);
}`;
  const DOWN = `#version 300 es
precision highp float;
in vec2 vUv; uniform sampler2D uC; uniform vec2 uPx; uniform int uS;
out vec4 o;
void main(){
  vec4 acc = vec4(0.); float n = 0.;
  for(int y = 0; y < 4; y++){ if(y >= uS) break; for(int x = 0; x < 4; x++){ if(x >= uS) break;
    acc += texture(uC, vUv + (vec2(float(x), float(y)) - (float(uS) - 1.) * .5) * uPx); n += 1.; } }
  o = acc / n;
}`;
  // ── 墨抹圆：所有的墨（外轮廓、里线、描线）合成一张覆盖率，高斯抹一下再按 0.5 取回边（重新抗锯齿）——
  // 比线宽小的毛刺、鼓包、线头接外轮廓处的小疙瘩和缝都被抹平：线边是顺的、等宽的，交接处圆滑地连成一笔，接近矢量描边。
  const BLUR = `#version 300 es
precision highp float;
uniform sampler2D uI; uniform vec2 uDir; uniform float uSig, uStep; uniform int uN;
out vec4 o;
void main(){
  ivec2 p = ivec2(gl_FragCoord.xy); vec2 sz = vec2(textureSize(uI, 0));
  float acc = 0., ws = 0.;
  for(int i = -48; i <= 48; i++){ if(i < -uN || i > uN) continue; float x = float(i) * uStep, w = exp(-.5 * x * x / (uSig * uSig));
    acc += texture(uI, (vec2(p) + .5 + uDir * x) / sz).x * w; ws += w; }
  o = vec4(acc / ws, 0., 0., 1.);
}`;
  const INKS = `#version 300 es
precision highp float;
uniform sampler2D uF, uB; uniform vec3 uInk; uniform float uK;   // uK = σ·√(2π)（像素）：抹过的覆盖率在 0.5 处每像素变化 1/uK，按它拉回一像素宽的抗锯齿
out vec4 o;
void main(){
  ivec2 p = ivec2(gl_FragCoord.xy); vec4 f = texelFetch(uF, p, 0); float b = texelFetch(uB, p, 0).x;
  float k = uK > 0. ? clamp((b - .5) * max(uK, 1.) + .5, 0., 1.) : b;   // max(uK, 1)：抹得很轻时（uK < 1）没墨的地方不能被拉出一层灰
  o = vec4(f.rgb * (1. - k) + uInk * k, f.a * (1. - k) + k);
}`;
  // 输出到画布时换底色（导出有底色的图用）。
  const COPY = `#version 300 es
precision highp float;
in vec2 vUv; uniform sampler2D uC; uniform float uBg;
out vec4 o;
void main(){ vec4 c = texture(uC, vUv); o = uBg > .5 ? vec4(c.rgb + (1. - c.a), 1.) : c; }`;

  function create(canvas, options = {}) {
    const HT = options.model || HandToon;
    const gl = canvas.getContext('webgl2', { premultipliedAlpha: true, antialias: false, preserveDrawingBuffer: true });
    if (!gl) throw new Error('这台机器的浏览器不支持 WebGL2');
    if (!gl.getExtension('EXT_color_buffer_float')) throw new Error('这台机器的浏览器不能渲染到浮点纹理（EXT_color_buffer_float）');
    const prog = (fs) => {
      const p = gl.createProgram();
      for (const [type, src] of [[gl.VERTEX_SHADER, VS], [gl.FRAGMENT_SHADER, fs]]) {
        const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s);
        if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
        gl.attachShader(p, s);
      }
      gl.bindAttribLocation(p, 0, 'aPos'); gl.linkProgram(p);
      if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
      const u = {}; const n = gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS);
      for (let i = 0; i < n; i++) { const info = gl.getActiveUniform(p, i), name = info.name.replace(/\[0\]$/, ''); u[name] = gl.getUniformLocation(p, info.name); }
      return { p, u };
    };
    const P0 = prog(BAKE), P1 = prog(MARCH), PS = prog(SEED), PM = prog(SMOOTH), PJ = prog(JFA), PC = prog(COMPOSE), PD = prog(DOWN), PY = prog(COPY), PB = prog(BLUR), PI = prog(INKS);
    const vb = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, vb); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const vao = gl.createVertexArray(); gl.bindVertexArray(vao); gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    const tex2D = (w, h, ifmt, fmt, type, data = null, linear = false) => { const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t); gl.texImage2D(gl.TEXTURE_2D, 0, ifmt, w, h, 0, fmt, type, data); const f = linear ? gl.LINEAR : gl.NEAREST; for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, f], [gl.TEXTURE_MAG_FILTER, f], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v); return t; };
    const fbo = (...ts) => { const f = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, f); ts.forEach((t, i) => gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0 + i, gl.TEXTURE_2D, t, 0)); gl.drawBuffers(ts.map((_, i) => gl.COLOR_ATTACHMENT0 + i)); return f; };
    const fullscreen = () => gl.drawArrays(gl.TRIANGLES, 0, 3);
    // 掌的距离纹理按控制点缓存（关键帧形变让每个姿势的掌形不同；过渡中每帧都变就每帧重烘，缓存留最近 16 个）。
    const palmCache = new Map();
    function bakePalm(shape, res, ctrl = shape.palm.ctrl) {
      const key = ctrl.map(p => p[0].toFixed(2) + ',' + p[1].toFixed(2)).join(';') + '|' + res;
      if (palmCache.has(key)) { const hit = palmCache.get(key); palmCache.delete(key); palmCache.set(key, hit); return hit; }
      const G = HT.palmGeometry(shape, ctrl), PR = G.rect, SZ = [Math.max(2, Math.round(PR[2] * res)), Math.max(2, Math.round(PR[3] * res))];
      if (G.curves.length > 16) throw new Error('掌形控制点最多 16 个');
      if (palmCache.size >= 16) { const [k0, old] = palmCache.entries().next().value; gl.deleteTexture(old.tex); palmCache.delete(k0); }
      const line = tex2D(G.line.length, 1, gl.RG32F, gl.RG, gl.FLOAT, new Float32Array(G.line.flat()));
      const t = tex2D(SZ[0], SZ[1], gl.R32F, gl.RED, gl.FLOAT), f = fbo(t);
      gl.viewport(0, 0, SZ[0], SZ[1]); gl.useProgram(P0.p); gl.bindVertexArray(vao);
      gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, line); gl.uniform1i(P0.u.uLine, 0);
      gl.uniform1i(P0.u.uN, G.line.length); gl.uniform4f(P0.u.uRect, PR[0], PR[1], PR[2], PR[3]);
      const C = G.curves; gl.uniform2fv(P0.u.uC, C.flat(2).concat(new Array((16 - C.length) * 8).fill(0))); gl.uniform1i(P0.u.uNC, C.length);
      fullscreen();
      gl.bindFramebuffer(gl.FRAMEBUFFER, null); gl.deleteFramebuffer(f); gl.deleteTexture(line);
      const palm = { tex: t, rect: PR, size: SZ, hull: G.hull }; palmCache.set(key, palm);
      return palm;
    }
    // 画布大小 × 超采样倍数的一套中间纹理。
    let T = null;
    function targets(W, H) {
      if (T && T.W === W && T.H === H) return T;
      if (T) { for (const t of [T.color, T.g, T.dm, T.lay, T.s0, T.s1, T.out, T.fill, T.ink, T.inkA, T.inkB]) gl.deleteTexture(t); for (const f of [T.fMarch, T.fS0, T.fS1, T.fOut, T.fComp, T.fInkA, T.fInkB]) gl.deleteFramebuffer(f); }
      const color = tex2D(W, H, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE), g = tex2D(W, H, gl.RGBA32F, gl.RGBA, gl.FLOAT);
      const s0 = tex2D(W, H, gl.RGBA32F, gl.RGBA, gl.FLOAT), s1 = tex2D(W, H, gl.RGBA32F, gl.RGBA, gl.FLOAT), out = tex2D(W, H, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, null, true);
      const dm = tex2D(W, H, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE), lay = tex2D(W, H, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE);
      const fill = tex2D(W, H, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE), ink = tex2D(W, H, gl.RGBA16F, gl.RGBA, gl.HALF_FLOAT, null, true);
      const inkA = tex2D(W, H, gl.RGBA16F, gl.RGBA, gl.HALF_FLOAT, null, true), inkB = tex2D(W, H, gl.RGBA16F, gl.RGBA, gl.HALF_FLOAT, null, true);
      T = { W, H, color, g, dm, lay, s0, s1, out, fill, ink, inkA, inkB, fMarch: fbo(color, g, dm, lay), fS0: fbo(s0), fS1: fbo(s1), fOut: fbo(out), fComp: fbo(fill, ink), fInkA: fbo(inkA), fInkB: fbo(inkB) };
      return T;
    }
    // curledFront 的分量：姿势切换时只在快到精确选择的最后三成才起作用（中途手指已经在往拳头、正常选择卷，沿埋着的轮廓画会冒碎点）。
    const cfWeight = sc => { const w = Math.max(0, Math.min(1, ((sc.lineCF || 0) - .7) / .3)); return w * w * (3 - 2 * w); };
    const flatM = m => [m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1], m[2][2]];
    // view: { box: [x, y, w, h]（画幅单位）, yaw, pitch（看的方向，度）, pivot, stroke, ss, background, shape, render, palmRes }
    function draw(sc, view) {
      const shape = view.shape || HT.SHAPE, R = view.render || HT.RENDER;
      const ss = Math.max(1, Math.min(4, Math.round(view.ss || options.ss || 1)));
      const pm = bakePalm(shape, view.palmRes || options.palmRes || 3, sc.palmCtrl || shape.palm.ctrl);
      const Wc = canvas.width, Hc = canvas.height, Wi = Wc * ss, Hi = Hc * ss, TT = targets(Wi, Hi);
      const box = view.box, pivot = view.pivot || [box[0] + box[2] / 2, box[1] + box[3] / 2, 0];
      const cy = Math.cos((view.yaw || 0) * Math.PI / 180), sy = Math.sin((view.yaw || 0) * Math.PI / 180), cp = Math.cos((view.pitch || 0) * Math.PI / 180), sp = Math.sin((view.pitch || 0) * Math.PI / 180);
      const cam = [cy, 0, -sy, sy * sp, cp, cy * sp, sy * cp, -sp, cy * cp];
      const unit = box[2] / Wi, stroke = view.stroke || shape.stroke, inner = shape.inner * stroke / shape.stroke;
      gl.bindVertexArray(vao); gl.viewport(0, 0, Wi, Hi);
      // 第一遍
      gl.bindFramebuffer(gl.FRAMEBUFFER, TT.fMarch); gl.useProgram(P1.p); let u = P1.u;
      gl.clearBufferfv(gl.COLOR, 0, [0, 0, 0, 0]); gl.clearBufferfv(gl.COLOR, 1, [0, 1e4, 0, 0]); gl.clearBufferfv(gl.COLOR, 2, [0, 0, 0, 0]); gl.clearBufferfv(gl.COLOR, 3, [0, 0, 0, 0]);
      gl.uniform4f(u.uBox, box[0], box[1], box[2], box[3]);
      gl.uniformMatrix3fv(u.uCam, false, cam); gl.uniform3fv(u.uPivot, pivot);
      const roll = (view.roll || 0) * Math.PI / 180, cr = Math.cos(roll), sr = Math.sin(roll); gl.uniform2f(u.uRoll, cr, sr);
      const A = [], B = [], FB = [];
      for (const s of sc.segs) { A.push(s[0], s[1], s[2], s[3]); B.push(s[4], s[5], s[6], s[7]); }
      for (let f = 0; f < 5; f++) {
        const per = sc.per || 4, seg = sc.segs.slice(f * per + (f ? 0 : 1), f * per + per), pts = seg.flatMap(s => [[s[0], s[1], s[2], s[3]], [s[4], s[5], s[6], s[7]]]);
        const c = [0, 1, 2].map(i => pts.reduce((a, p) => a + p[i], 0) / pts.length);
        FB.push(...c, Math.max(...pts.map(p => Math.hypot(p[0] - c[0], p[1] - c[1], p[2] - c[2]) + p[3])) + 2);
      }
      gl.uniform4fv(u.uA, A); gl.uniform4fv(u.uB, B); gl.uniform4fv(u.uFB, FB); gl.uniform1i(u.uPer, sc.per || 4);
      {
        const pts = [], hm = sc.hand.m, ht = sc.hand.t, z = shape.palm.half + shape.palm.dome;
        for (let f = 0; f < 5; f++) pts.push([FB[f * 4], FB[f * 4 + 1], FB[f * 4 + 2], FB[f * 4 + 3]]);
        for (const q of pm.hull) for (const zz of [-z, z]) pts.push([hm[0][0] * q[0] + hm[1][0] * q[1] + hm[2][0] * zz + ht[0], hm[0][1] * q[0] + hm[1][1] * q[1] + hm[2][1] * zz + ht[1], hm[0][2] * q[0] + hm[1][2] * q[1] + hm[2][2] * zz + ht[2], 2]);
        const cr = sc.cuff.r || shape.cuff.r, ch = sc.cuff.half || shape.cuff.half, G = sc.cuff.glove || shape.glove;
        pts.push([...sc.cuff.c, Math.max(cr[0], cr[1]) + ch + 2]);
        if (sc.cuff.o) { const mid = sc.cuff.c.map((v, i) => (v + sc.cuff.o[i]) / 2); pts.push([...mid, G.len / 2 + Math.max(cr[0], cr[1]) + ch + 2]); }
        const c = [0, 1, 2].map(i => pts.reduce((a, p) => a + p[i], 0) / pts.length);
        gl.uniform4f(u.uAll, c[0], c[1], c[2], Math.max(...pts.map(p => Math.hypot(p[0] - c[0], p[1] - c[1], p[2] - c[2]) + p[3])) + stroke + 4 * unit + 2);
      }
      gl.uniformMatrix3fv(u.uHandM, false, flatM(sc.hand.m)); gl.uniform3fv(u.uHandT, sc.hand.t);
      gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, pm.tex); gl.uniform1i(u.uPalm, 0);
      gl.uniform4f(u.uPalmRect, pm.rect[0], pm.rect[1], pm.rect[2], pm.rect[3]); gl.uniform2f(u.uPalmSize, pm.size[0], pm.size[1]);
      gl.uniform1f(u.uPalmH, shape.palm.half); gl.uniform1f(u.uDome, shape.palm.dome);
      { const q = sc.palmS || [1, 1, 0, 0]; gl.uniform4f(u.uPalmS, q[0], q[1], q[2], q[3]); }
      gl.uniformMatrix3fv(u.uCuffM, false, flatM(sc.cuff.m)); gl.uniform3fv(u.uCuffC, sc.cuff.o);
      { const cr = sc.cuff.r, G = sc.cuff.glove || shape.glove; gl.uniform3f(u.uCuff, cr[0], cr[1], G.len); gl.uniform4f(u.uGlove, G.wrist[0], G.wrist[1], G.flare, G.wall); gl.uniform2f(u.uGlove2, G.lip, G.plug); }
      const k = shape.blend, kt = k.thumbRamp; gl.uniform4f(u.uK, k.finger, k.thumb, k.cuff, k.joint); gl.uniform1f(u.uKA, k.adj ?? 0); gl.uniform2f(u.uKFar, k.fingerFar ?? k.finger, k.fingerFarRamp ?? 8);
      gl.uniform4f(u.uKT, kt.at[0], kt.at[1], Math.atan2(kt.dir[1], kt.dir[0]), kt.len); gl.uniform1f(u.uKTLow, k.thumbLow); gl.uniform1f(u.uKJT, k.thumbJoint);
      gl.uniform1f(u.uW, stroke); gl.uniform1f(u.uPx, unit);
      { const lb = (R.edges && R.edges.lineBias) || [6, 10]; gl.uniform2f(u.uLineBias, lb[0], lb[1]); }
      { const lo = (R.edges && R.edges.lineOpt) || [0, 0, 0]; gl.uniform3f(u.uLineOpt, lo[0], lo[1], lo[2]); }
      gl.uniform3fv(u.uInk, INK); gl.uniform3fv(u.uWhite, WHITE); gl.uniform3fv(u.uGray, GRAY);
      { const L = (R.edges && R.edges.layer) || null; gl.uniform4f(u.uLayer, L && L.on ? 1 : 0, L ? L.gap[0] : 0, L ? L.gap[1] : 1, (L && L.width || 1) * inner);
        gl.uniform4f(u.uLayer2, L ? L.tick ?? 0 : 0, L && L.front === 'surface' ? 1 : L && L.front === 'hybrid' ? 2 : 0, L ? L.minK ?? 0 : 0, L ? L.sinkBRamp ?? .25 : .25);
        { const cu = sc.curl || [0, 0, 0, 0, 0], sf = L && L.seam; gl.uniform4f(u.uLayerC, cu[1], cu[2], cu[3], cu[4]); gl.uniform2f(u.uLayerC2, sf && sf.curledCut != null ? sf.curledCut : 1, sf && sf.on && sf.biased && sf.curledCut != null ? 1 : 0); }
        { const cf = L && L.curledFront; gl.uniform4f(u.uCF, cf ? cfWeight(sc) : 0, cf ? cf.curl ?? .5 : .5, cf ? cf.reach ?? 20 : 20, cf ? cf.taper ?? .3 : .3); }
        gl.uniform2f(u.uCF2, L && L.curledFront ? L.curledFront.minZ ?? -.6 : -.6, 0);
        gl.uniform1f(u.uLineProx, L && L.seam && L.seam.proxOnly != null ? L.seam.proxOnly : 1);
        // 拇指的排位：姿势的 line.thumbFront 从默认（1.5，食指在前）往 thumbFrontRank（0.5，拇指在前）插。
        const tr0 = L ? L.thumbRank ?? 1.5 : 1.5, tr1 = L ? L.thumbFrontRank ?? .5 : .5, tf = Math.max(0, Math.min(1, sc.lineTF || 0));
        { const po = sc.pairOff || [0, 0, 0]; gl.uniform3f(u.uPairOff, po[0], po[1], po[2]); }
        gl.uniform4f(u.uLayerK, L ? L.rank ?? 3 : 3, tr0 + (tr1 - tr0) * tf, L ? L.sink ?? .6 : .6, L ? L.sinkB ?? L.sink ?? .6 : .6); }
      {
        const D = [], Tn = [], dl = sc.decals || [];
        for (let k = 0; k < 10; k++) { const q = dl[k], sx = q && q.side ? q.side[0] * stroke : 0, sy = q && q.side ? q.side[1] * stroke : 0;   // side：画面里按外描边宽挪（指缝笔）
          for (let j = 0; j < 3; j++) q ? D.push(q.pts[j][0] + sx, q.pts[j][1] + sy, q.pts[j][2], Math.max(0, q.w[j])) : D.push(0, 0, 0, 0); Tn.push(q && q.tone || 0); }
        gl.uniform4fv(u.uDecal, D); gl.uniform1fv(u.uDecalTone, Tn); gl.uniform1fv(u.uDecalMask, dl.slice(0, 10).map(q => q && q.mask ? 1 : 0).concat(new Array(Math.max(0, 10 - dl.length)).fill(0)));
        const q = R.seam || {}; gl.uniform3f(u.uSeam, (q.width ?? 1) * inner, 0, q.tol ?? 40);
      }
      fullscreen();
      // 种子
      const E = R.edges || {}, gap0 = E.gap ?? 2.5, creaseCos = Math.cos((E.crease ?? 60) * Math.PI / 180);
      const fade0 = E.fade ?? gap0;   // 遮挡线从这么浅开始长（宽度从零起），到 1.6 倍才是原来的最细宽 —— 线头自然收尖，门槛附近冒出来的碎段细得看不见
      gl.bindFramebuffer(gl.FRAMEBUFFER, TT.fS0); gl.useProgram(PS.p);
      gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, TT.g); gl.uniform1i(PS.u.uG, 0);
      gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, TT.dm); gl.uniform1i(PS.u.uD, 1); gl.activeTexture(gl.TEXTURE0);
      { const oc = E.occ || [gap0, gap0 * 1.6 + .4], mg = E.margin || [2, 8]; gl.uniform4f(PS.u.uEdge, oc[0], oc[1], mg[0], mg[1]); }
      { const lo = E.lineOpt || [0, 0, 0]; gl.uniform3f(PS.u.uLineOpt, lo[0], lo[1], lo[2]); }
      gl.uniform1f(PS.u.uLayerOn, E.layer && E.layer.on ? 1 : 0);
      { const L = E.layer || {}, sf = L.seam || null, lb = E.lineBias || [6, 10]; gl.uniform4f(PS.u.uSeamF, sf && sf.on ? 1 : 0, lb[0], lb[1], sf && sf.biased ? 1 : 0); const f0 = sf ? sf.from ?? 2 : 2, f1 = sf ? sf.full ?? 8 : 8; gl.uniform4f(PS.u.uSeamFK, f0, f1, sf ? sf.fromCurled ?? f0 : f0, sf ? sf.fullCurled ?? f1 : f1);
        const cu = sc.curl || [0, 0, 0, 0, 0]; gl.uniform4f(PS.u.uCurl, cu[1], cu[2], cu[3], cu[4]); gl.uniform1f(PS.u.uSeamMinCurl, sf ? sf.minCurl ?? 0 : 0); { const po = sc.pairOff || [0, 0, 0]; gl.uniform3f(PS.u.uPairOffS, po[0], po[1], po[2]); } { const cf = L.curledFront; gl.uniform2f(PS.u.uSeamCF, cf ? cfWeight(sc) : 0, cf ? cf.curl ?? .5 : .5); }
        gl.uniform2f(PS.u.uSeamShift, sf && sf.shift ? sf.shift * .5 * inner / unit : 0, sf ? sf.shiftFull ?? 4 : 4); }
      fullscreen();
      // 种子的浓度沿线抹匀（s0 → s1），再跳跃泛洪
      const Wpx = inner / unit, steps = [];
      gl.bindFramebuffer(gl.FRAMEBUFFER, TT.fS1); gl.useProgram(PM.p); gl.bindTexture(gl.TEXTURE_2D, TT.s0); gl.uniform1i(PM.u.uS, 0);
      gl.uniform1i(PM.u.uR, Math.max(2, Math.min(8, Math.round(Wpx * 1.2)))); fullscreen();
      for (let s = 1 << Math.ceil(Math.log2(Math.max(2, Wpx + 3))); s >= 1; s >>= 1) steps.push(s);
      steps.push(1);
      let src = TT.s1, dstF = TT.fS0, dst = TT.s0;
      gl.useProgram(PJ.p); gl.uniform1i(PJ.u.uS, 0); gl.uniform1f(PJ.u.uWpx, Wpx);
      for (const s of steps) {
        gl.bindFramebuffer(gl.FRAMEBUFFER, dstF); gl.bindTexture(gl.TEXTURE_2D, src); gl.uniform1i(PJ.u.uStep, s); fullscreen();
        [src, dst] = [dst, src]; dstF = dst === TT.s1 ? TT.fS1 : TT.fS0;
      }
      // 叠线（底色 → fill，墨 → ink）
      gl.bindFramebuffer(gl.FRAMEBUFFER, TT.fComp); gl.useProgram(PC.p);
      gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, TT.color); gl.uniform1i(PC.u.uC, 0);
      gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, TT.g); gl.uniform1i(PC.u.uG, 1);
      gl.activeTexture(gl.TEXTURE2); gl.bindTexture(gl.TEXTURE_2D, src); gl.uniform1i(PC.u.uS, 2);
      gl.activeTexture(gl.TEXTURE3); gl.bindTexture(gl.TEXTURE_2D, TT.dm); gl.uniform1i(PC.u.uD, 3);
      gl.activeTexture(gl.TEXTURE4); gl.bindTexture(gl.TEXTURE_2D, TT.lay); gl.uniform1i(PC.u.uL, 4);
      gl.uniform1f(PC.u.uWpx, Wpx); gl.uniform1i(PC.u.uDebug, view.debug || 0); gl.uniform1f(PC.u.uFade, fade0);
      { const A = R.rimA || { off: [7, -5], palm: 1, fingers: 0 }, B = R.rimB || { off: [-5, 0], palm: 1, fingers: 0 }, Cs = R.castStrip || { off: [-5, 0], on: 1 };
        // 错位跟着画面一起转（样例转过的图，灰也跟着转）。
        const px = o => [(cr * o[0] - sr * o[1]) / unit, (sr * o[0] + cr * o[1]) / unit], a = px(A.off), b = px(B.off), c = px(Cs.off);
        gl.uniform4f(PC.u.uRimA, a[0], a[1], A.palm, A.fingers); gl.uniform4f(PC.u.uRimB, b[0], b[1], B.palm, B.fingers);
        gl.uniform3f(PC.u.uCastO, c[0], c[1], Cs.on); gl.uniform3f(PC.u.uGrayK, GRAY[0] / WHITE[0], GRAY[1] / WHITE[1], GRAY[2] / WHITE[2]); } gl.uniform4f(PC.u.uEdge2, gap0, E.full ?? 8, E.thin ?? .8, E.creaseWidth ?? 1); gl.uniform3fv(PC.u.uInk, INK);
      fullscreen();
      // 墨抹圆：横、竖两遍高斯（σ = inkSmooth × 里线宽），再按 0.5 取回边叠到底色上 → out
      { const sig = (R.inkSmooth ?? .28) * Wpx * (view.debug ? 0 : 1), n = Math.min(48, Math.ceil(3 * sig)), st = n ? 3 * sig / n : 1;
        gl.useProgram(PB.p); gl.uniform1i(PB.u.uI, 0); gl.uniform1f(PB.u.uSig, Math.max(sig, .01)); gl.uniform1i(PB.u.uN, sig > .4 ? n : 0); gl.uniform1f(PB.u.uStep, st);
        gl.activeTexture(gl.TEXTURE0);
        gl.bindFramebuffer(gl.FRAMEBUFFER, TT.fInkA); gl.bindTexture(gl.TEXTURE_2D, TT.ink); gl.uniform2f(PB.u.uDir, 1, 0); fullscreen();
        gl.bindFramebuffer(gl.FRAMEBUFFER, TT.fInkB); gl.bindTexture(gl.TEXTURE_2D, TT.inkA); gl.uniform2f(PB.u.uDir, 0, 1); fullscreen();
        gl.bindFramebuffer(gl.FRAMEBUFFER, TT.fOut); gl.useProgram(PI.p);
        gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, TT.fill); gl.uniform1i(PI.u.uF, 0);
        gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, TT.inkB); gl.uniform1i(PI.u.uB, 1);
        gl.uniform3fv(PI.u.uInk, INK); gl.uniform1f(PI.u.uK, sig > .4 ? sig * Math.sqrt(2 * Math.PI) : 0); fullscreen(); }
      gl.activeTexture(gl.TEXTURE0);
      // 到画布
      gl.bindFramebuffer(gl.FRAMEBUFFER, null); gl.viewport(0, 0, Wc, Hc);
      if (ss > 1) {
        gl.useProgram(PD.p); gl.bindTexture(gl.TEXTURE_2D, TT.out); gl.uniform1i(PD.u.uC, 0);
        gl.uniform2f(PD.u.uPx, 1 / Wi, 1 / Hi); gl.uniform1i(PD.u.uS, ss);
        gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT); fullscreen();
        if (view.background) { /* 超采样时底色在导出处理 */ }
      } else {
        gl.useProgram(PY.p); gl.bindTexture(gl.TEXTURE_2D, TT.out); gl.uniform1i(PY.u.uC, 0); gl.uniform1f(PY.u.uBg, view.background ? 1 : 0);
        gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT); fullscreen();
      }
      return { cam, pivot };
    }
    function project(p, cam, pivot) {
      const d = [p[0] - pivot[0], p[1] - pivot[1], p[2] - pivot[2]];
      return [cam[0] * d[0] + cam[1] * d[1] + cam[2] * d[2] + pivot[0], cam[3] * d[0] + cam[4] * d[1] + cam[5] * d[2] + pivot[1]];
    }
    return { draw, project, gl };
  }
  return Object.freeze({ create, INK, WHITE, GRAY });
})();
if (typeof module !== 'undefined') module.exports = HandToonView;
