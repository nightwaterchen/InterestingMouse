# 三渲二卡通手光标帧

> 由 `docs/hand/tools/toon-bake/bake.py` 生成，**不要手改**。要改造型、动作或时长，改 `docs/hand/hand-toon*.js` 后重烘。
> Rust 程序从 `rust/assets/toonhand/` 加载图集和动作清单。

- 生成工具见 `docs/hand/tools/toon-bake/`。
- 帧率 48 fps；母版 2.5 像素 / 程序单位（= 0.3709 像素 / 动效台画幅单位，画幅单位 / 程序单位 = 6.74）；超采样 4；透明底，带抗锯齿。
- 共 145 个片段、4640 帧（去重后 4588 块图）；图集和清单 146 个文件，合计 27865641 字节（26.57 MiB，不含本文件）。
- 动作提示按光标尺寸加粗：黑芯在 renderScale 1.4 下最细 1.2 屏幕像素（= 5.7771 画幅单位 = 母版 2.1429 像素），比这细的提示线黑芯乘 最细 / 原宽 的系数，白边保持原宽：I 型光标 ×1.926、准心 ×1.651、点击线 ×1、墨迹 ×2.222、问号 ×1（点 ×1）。手的外描边、里线和笔本身不动；动效台 `hand-toon-fx.js` 的默认粗细不变（参数 `--fx-min-px` / `--fx-ref-scale`，`--fx-min-px 0` 照原粗细）。

## 重烘

```
python docs/hand/tools/toon-bake/bake.py              # 全部重烘到这个目录
python docs/hand/tools/toon-bake/bake.py --only "tr.N>L,rest.N"   # 只重烘几个片段，合进现有清单（> 要加引号）
python docs/hand/tools/toon-bake/bake.py --plan-only  # 只算帧数和估计体积
python docs/hand/tools/toon-bake/bake.py --fx-min-px 1.2 --fx-ref-scale 1.4   # 动作提示最细黑芯（默认值；0 = 照动效台原粗细）
python docs/hand/tools/toon-bake/check.py             # 自检
```

需要 Chrome 或 Edge、能跑 WebGL2 的显卡（ANGLE D3D11）、Python 3 + Pillow + numpy。浏览器配置目录常驻在 `%TEMP%\toon-bake-profile`（着色器缓存）。

## 文件

- `toonhand.json`：清单（组、片段、32 个光标态）。
- `<片段名>.png`：每个片段一张图集，片段名里的 `.` 和 `>` 换成 `-`（`tr.N>L` → `tr-N-L.png`）。帧按行排，宽不超过 2048，图块四周留 2 像素透明缝；逐字节相同的帧只存一份，清单里多帧指向同一矩形。
- 总览图不在这里：`docs/hand/tools/toon-bake/out/preview.png`。

## 坐标约定

- 每帧 `r = [x, y, w, h]`：图集里的整数像素矩形（已按 α 裁到最小外框）。
- 每帧 `o = [ox, oy]`：这块图左上角（像素格的角）相对锚点的偏移，母版像素。母版里锚点落在像素格角上，所以偏移是整数。
- 绘制方法：锚点放在热点像素中心 (h+0.5, h+0.5)，`RotateTransform(rot)`、`ScaleTransform(renderScale / 2.5)`，把图块画在 `o` 处。
- 每个片段另记 `extent = [左, 上, 右, 下]`（所有帧图块相对锚点的外框，母版像素）和 `radius`（离锚点最远的角），定画布用。
- 过渡 `tr.A>B` 共 N+1 帧，第 i 帧 t = i·duration/N（含两端），首帧就是 A 组静止帧、末帧就是 B 组静止帧；锚点在帧里按 smoothstep 从 A 的挪到 B 的（偏移已经算进 `o`）。
- 抓握 G/F 的 `normalIndex` 固定沿用 N 组原食指尖，取消移向掌心的位移；黑芯白边圆点标记真实点击位置，进出抓握时淡入淡出，握紧和松开时保持可见。
- 循环 N = round(cycle·fps) 帧，第 i 帧 t = (t0 + i·cycle/N) mod cycle，不含 t0 + cycle；只有笔记了 `t0`，其余 t0 = 0。
- 笔：`rest.P` 和 `loop.pen` 第 0 帧都取落笔那一刻 t0 = 0.0571 s（lift 刚落到 0、笔尖压在热点上，两帧同画面），按住时从这一帧起写字。
- 按键取帧 `k` 列出每帧的参数：`scrub.hook` 是勾指程度 0…1（七成以上带点击线），`scrub.mag` 是捏住 → L 的进度 0…1。
- 整幅转角（调整大小、分隔、滚轮八向、帮助的 −8°）不烘进帧，渲染时绕热点转（顺时针为正）。
- `rest.help` 的问号取 u = 0.5（淡入完、升到顶、还没淡出）；`rest.cross` 的准心取 k = 0.5。
- `rest.X`、`rest.C` 是规格之外补的组静止帧（C 型手、V 手，不带 I 型光标 / 准心），和过渡末帧一致。
- `loop.text` 是文本的 I 型光标闪烁：亮、灭各半轮（第 0 帧同 rest.text，后半轮同 rest.X），周期按实际时间，不跟着 1.75 倍速。
- 顶层 `typing`（loop.busy，一轮敲 6 下）不是系统光标种类：程序判断「正在打字」（键盘在打字、鼠标没在用，指针不在文字上或在文字上停了几秒）时换成它，格式同 kinds 的一项；按打字速度播（一下键敲一下），停手就停住，动鼠标才换回去。
- `scrub.tap` 是正常选择的点按（空白处点击）：正常手食指勾 0…1，七成以上带点击线。
- 时长都是实际秒数：动效台 10-05 起整体按 1.75 倍速（`hand-toon-switch.js` 的 SPEED），过渡、循环、笔的 t0 都已经除过。

## 组

| 组 | 姿势 | 锚点类型 | 锚点（画幅单位） | 组静止帧 |
|---|---|---|---|---|
| N | normal | index | 89.18, 16.38 | rest.N |
| L | click | index | 96.59, 10.79 | rest.L |
| G | open | normalIndex | 89.18, 16.38 | rest.G |
| F | fist | normalIndex | 89.18, 16.38 | rest.F |
| T | typing | index | 101.13, 85.43 | rest.T |
| X | text | gap | 54.25, 128.37 | rest.X |
| C | precision | vgap | 114.51, 25.64 | rest.C |
| M | zoomPinch | pinch | 49.84, 152.58 | rest.M |
| Z | pinch | pinch | 98.79, 93.53 | rest.Z |
| W | wheelrest | origin | 101.19, 6.14 | rest.W |
| Pa | palm | palm | 166.84, 187.39 | rest.Pa |
| P | （笔） | pen | 150, 250 | rest.P |
| V | voidSign | index | 172.06, 32.95 | rest.V |

## 过渡取舍

- 规则：全部 110 对都烘了（全烘总量 28.96 MiB ≤ 预算 32 MiB）。
- 烘了 110 对；没烘：无。没烘的对和涉及笔（P）的切换由渲染器交叉淡入（0.25 s，笔 0.35 s）。

## 32 个光标态

| kind | 组 | 转角 | 静止帧 | 行为 | 片段 |
|---|---|---|---|---|---|
| Normal | N | 0 | rest.N | hook | scrub.tap |
| Busy | T | 0 | rest.T | loop | loop.bgBusy |
| BackgroundBusy | T | 0 | rest.T | loop | loop.bgBusy |
| Text | X | 0 | rest.text | loop | loop.text |
| Cross | C | 0 | rest.cross | static |  |
| Help | N | -8 | rest.help | static |  |
| No | N | 0 | rest.N | loop | loop.no |
| UpArrow | L | 0 | rest.L | hook | scrub.hook |
| ResizeNwSe | Z | -45 | rest.Z | static |  |
| ResizeNeSw | Z | 45 | rest.Z | static |  |
| ResizeWe | Z | 90 | rest.Z | static |  |
| ResizeNs | Z | 0 | rest.Z | static |  |
| SplitWe | Z | 90 | rest.Z | static |  |
| SplitNs | Z | 0 | rest.Z | static |  |
| Link | L | 0 | rest.L | hook | scrub.hook |
| Move | G | 0 | rest.G | grab | tr.G>F |
| Grab | G | 0 | rest.G | grab | tr.G>F |
| Grabbing | G | 0 | rest.G | grab | tr.G>F |
| CustomLink | L | 0 | rest.L | hook | scrub.hook |
| WheelRest | W | 0 | rest.W | static |  |
| WheelPanNorth | Pa | 0 | rest.Pa | static |  |
| WheelPanNorthEast | Pa | 45 | rest.Pa | static |  |
| WheelPanEast | Pa | 90 | rest.Pa | static |  |
| WheelPanSouthEast | Pa | 135 | rest.Pa | static |  |
| WheelPanSouth | Pa | 180 | rest.Pa | static |  |
| WheelPanSouthWest | Pa | -135 | rest.Pa | static |  |
| WheelPanWest | Pa | -90 | rest.Pa | static |  |
| WheelPanNorthWest | Pa | -45 | rest.Pa | static |  |
| Handwriting | P | 0 | rest.P | pen | loop.pen |
| LocationSelect | L | 0 | rest.L | hook | scrub.hook |
| PersonSelect | L | 0 | rest.L | hook | scrub.hook |
| Magnifier | M | 0 | rest.M | mag | scrub.mag |
