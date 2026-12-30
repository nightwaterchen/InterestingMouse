"""三渲二卡通手光标帧自检（可复跑）：python docs/hand/tools/toon-bake/check.py [--dir 资源目录] [--out 抽查图目录]

查：
  1. 清单 32 个 SystemCursorKind 齐全（名字、组、转角、行为合法），引用的片段都在，每个片段的图集文件都在；
  2. 图集尺寸和矩形一致（矩形都在图内、互不重叠、图集不比矩形多出 GUTTER 以外的边），每帧不空、按 α 裁紧（四条边都有不透明像素）；
  3. 过渡 tr.A>B 第 0 帧和 A 组静止帧、最后一帧和 B 组静止帧按锚点对齐逐像素比（预乘后的 RGBA，报最大差和差 > 16 的像素数）；
     循环首尾接缝（最后一帧和第 0 帧）的差也报一下（应当小，但不是 0）；loop.no、loop.pen 第 0 帧要等于组静止帧（C# 会换成静止帧那一块），
     笔的两边 t0 一致；清单写全烘（all）时 skipped 必须为空；清单记了动作提示粗细参数 fx；
  4. 锚点：随机抽帧，把图块按偏移贴回画布、叠锚点十字，存 check-anchors.png；32 个态的静止帧按转角绕锚点转好、叠十字，存 check-kinds.png；
  5. 资源目录总字节数。
有失败项时退出码 1。
"""
import argparse, json, math, os, random, sys

import numpy as np
from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True   # 不在工具目录里留 __pycache__
import bake  # noqa: E402  共用默认路径、32 态表、字体

MODES = {"static", "loop", "hook", "grab", "mag", "pen"}


class Report:
    def __init__(self):
        self.fail, self.lines = [], []

    def ok(self, cond, msg):
        if not cond:
            self.fail.append(msg)
        return cond

    def info(self, msg):
        self.lines.append(msg); print(msg)


def premul(a):
    f = a.astype(np.float32); f[..., :3] *= f[..., 3:4] / 255.0; return f


def place(tile, o, frame_box):
    """把图块按偏移 o 放进以锚点为原点的公共框 frame_box = (x0, y0, x1, y1)。"""
    x0, y0, x1, y1 = frame_box
    out = np.zeros((y1 - y0, x1 - x0, 4), np.float32)
    h, w = tile.shape[:2]; ox, oy = int(round(o[0])) - x0, int(round(o[1])) - y0
    out[oy:oy + h, ox:ox + w] = premul(tile)
    return out


def diff(ta, oa, tb, ob):
    box = (min(oa[0], ob[0]), min(oa[1], ob[1]), max(oa[0] + ta.shape[1], ob[0] + tb.shape[1]), max(oa[1] + ta.shape[0], ob[1] + tb.shape[0]))
    box = tuple(int(round(v)) for v in box)
    d = np.abs(place(ta, oa, box) - place(tb, ob, box)).max(axis=2)
    return float(d.max()), int((d > 16).sum())


def main():
    bake.utf8_console()
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", default=bake.DEFAULT_OUT)
    ap.add_argument("--out", default=os.path.join(HERE, "out"))
    ap.add_argument("--samples", type=int, default=24)
    ap.add_argument("--seed", type=int, default=20261004)
    a = ap.parse_args()
    R = Report()
    m = json.load(open(os.path.join(a.dir, "toonhand.json"), encoding="utf-8"))
    clips, groups, kinds = m["clips"], m["groups"], m["kinds"]
    G = m.get("atlasGutter", bake.GUTTER)

    # 1. 32 个态
    want = bake.KIND_NAMES
    R.ok(len(want) == 32, f"程序里的 32 态表不是 32 个：{len(want)}")
    R.ok(set(kinds) == set(want), f"清单的 kind 和 SystemCursorKind 不一致：多 {sorted(set(kinds) - set(want))}，少 {sorted(set(want) - set(kinds))}")
    ref = bake.kind_table()
    for k, v in kinds.items():
        R.ok(v.get("group") in groups, f"{k} 的组 {v.get('group')} 不在 groups 里")
        R.ok(v.get("mode") in MODES, f"{k} 的 mode {v.get('mode')} 不合法")
        R.ok(isinstance(v.get("rot"), (int, float)), f"{k} 没有转角")
        for f in ("rest", "loop", "scrub"):
            if f in v:
                R.ok(v[f] in clips, f"{k}.{f} 引用的片段 {v[f]} 不存在")
        if v.get("mode") in ("loop", "pen"):
            R.ok("loop" in v, f"{k} 是 {v['mode']} 但没有 loop")
        if v.get("mode") in ("hook", "grab", "mag"):
            R.ok("scrub" in v, f"{k} 是 {v['mode']} 但没有 scrub")
        if k in ref:
            R.ok(v == ref[k], f"{k} 和规格表不一致：{v} ≠ {ref[k]}")
    for g, v in groups.items():
        R.ok(v.get("rest") in clips, f"组 {g} 的静止帧 {v.get('rest')} 不存在")
    # 10-05：顶层 typing（正在打字）—— 格式同 kinds 的一项，要和规格表一致、引用的片段都在。
    ty = m.get("typing")
    if R.ok(isinstance(ty, dict), "清单没有 typing（正在打字）"):
        R.ok({k: v for k, v in ty.items() if k != "taps"} == bake.TYPING, f"typing 和规格表不一致：{ty} ≠ {bake.TYPING}")
        R.ok(isinstance(ty.get("taps"), int) and ty["taps"] > 0, f"typing 没记一轮敲几下（taps）：{ty.get('taps')}")
        for f in ("rest", "loop"):
            R.ok(ty.get(f) in clips, f"typing.{f} 引用的片段 {ty.get(f)} 不存在")
    # 10-07：顶层 reveal（透视时的无量空处手印）—— 格式同 kinds 的一项；每个手组都要有进手印的过渡（退出时倒放）。
    rv = m.get("reveal")
    if R.ok(isinstance(rv, dict), "清单没有 reveal（透视时的无量空处手印）"):
        R.ok({k: v for k, v in rv.items() if k != "transitions"} == bake.REVEAL, f"reveal 和规格表不一致：{rv} ≠ {bake.REVEAL}")
        R.ok(rv.get("rest") in clips, f"reveal.rest 引用的片段 {rv.get('rest')} 不存在")
        R.ok(rv.get("transitions") == bake.REVEAL_PAIRS, f"reveal.transitions 应是 {len(bake.REVEAL_PAIRS)} 段 tr.X>V：{rv.get('transitions')}")
        for p in bake.REVEAL_PAIRS:
            c = clips.get(p)
            if R.ok(c is not None, f"手印过渡 {p} 没烘"):
                R.ok(c["type"] == "transition" and c["to"] == bake.REVEAL_GROUP and c["from"] == p[3:].partition(">")[0], f"{p} 的 from / to 不对")
    R.info(f"kind {len(kinds)} 个、组 {len(groups)} 个、片段 {len(clips)} 个")

    # 2. 图集与帧
    atlases, n_frames, tiles = {}, 0, {}
    for cid, c in clips.items():
        p = os.path.join(a.dir, c["atlas"])
        if not R.ok(os.path.exists(p), f"{cid} 的图集 {c['atlas']} 不存在"):
            continue
        if c["atlas"] not in atlases:
            with Image.open(p) as im:
                R.ok(im.mode == "RGBA", f"{c['atlas']} 不是 RGBA（{im.mode}）")
                atlases[c["atlas"]] = np.asarray(im.convert("RGBA"))
        A = atlases[c["atlas"]]; H, W = A.shape[:2]
        rects = {tuple(f["r"]) for f in c["frames"]}
        for (x, y, w, h) in rects:
            R.ok(x >= G and y >= G and x + w + G <= W and y + h + G <= H, f"{cid} 矩形 {(x, y, w, h)} 超出图集 {W}×{H}（含 {G} 像素缝）")
        rl = sorted(rects)
        for i in range(len(rl)):
            for j in range(i + 1, len(rl)):
                p1, p2 = rl[i], rl[j]
                if p1[0] < p2[0] + p2[2] + G and p2[0] < p1[0] + p1[2] + G and p1[1] < p2[1] + p2[3] + G and p2[1] < p1[1] + p1[3] + G:
                    R.fail.append(f"{cid} 矩形 {p1} 和 {p2} 重叠或缝不够 {G}")
        R.ok(max(x + w for x, y, w, h in rects) + G == W and max(y + h for x, y, w, h in rects) + G == H, f"{cid} 图集 {W}×{H} 比矩形外框多出了边")
        for i, f in enumerate(c["frames"]):
            x, y, w, h = f["r"]; t = A[y:y + h, x:x + w]; al = t[..., 3]
            R.ok((al > 0).sum() > 30, f"{cid} 第 {i} 帧几乎是空的（不透明像素 {(al > 0).sum()}）")
            R.ok(al[0].any() and al[-1].any() and al[:, 0].any() and al[:, -1].any(), f"{cid} 第 {i} 帧没按 α 裁紧")
            n_frames += 1
        tiles[cid] = [(A[f["r"][1]:f["r"][1] + f["r"][3], f["r"][0]:f["r"][0] + f["r"][2]], f["o"]) for f in c["frames"]]
    R.info(f"帧 {n_frames} 张、图集 {len(atlases)} 张，矩形 / 裁切 / 非空检查完")

    # 3. 过渡首尾 = 组静止帧；循环接缝
    worst = (0, "")
    trs = [cid for cid, c in clips.items() if c["type"] == "transition"]
    for cid in trs:
        c = clips[cid]; ra, rb = groups[c["from"]]["rest"], groups[c["to"]]["rest"]
        if ra not in tiles or rb not in tiles:
            continue
        d0, n0 = diff(*tiles[cid][0], *tiles[ra][0]); d1, n1 = diff(*tiles[cid][-1], *tiles[rb][0])
        R.ok(d0 <= 24 and n0 <= 20, f"{cid} 第 0 帧和 {ra} 差太多：最大 {d0:.0f}，{n0} 个像素差 > 16")
        R.ok(d1 <= 24 and n1 <= 20, f"{cid} 最后一帧和 {rb} 差太多：最大 {d1:.0f}，{n1} 个像素差 > 16")
        worst = max(worst, (max(d0, d1), cid))
        R.ok(len(c["frames"]) == math.ceil(c["duration"] * m["fps"] - 1e-6) + 1, f"{cid} 帧数和时长对不上")
    R.info(f"过渡 {len(trs)} 对：首尾与组静止帧的最大逐像素差 {worst[0]:.1f}/255（{worst[1]}）")
    skipped = m.get("transitions", {}).get("skipped", [])
    R.ok({t for t in trs if t not in bake.REVEAL_PAIRS} | set(skipped) == {f"tr.{x}>{y}" for x in bake.HANDS for y in bake.HANDS if x != y}, "烘了的过渡 + 没烘的不等于 110 对（手印的 tr.X>V 另算）")
    R.ok("tr.G>F" in clips, "抓取要用的 tr.G>F 没烘")
    # 10-04：预算 28 MiB 起 110 对全烘；清单说全烘（all）时不该有没烘的对。
    R.ok(m.get("transitions", {}).get("rule") != "all" or not skipped, f"清单写的是全烘，却有 {len(skipped)} 对没烘")
    R.info(f"过渡取舍：{m.get('transitions', {}).get('rule')}，烘了 {len(trs)} 对，没烘 {len(skipped)} 对，预算 {m.get('transitions', {}).get('budgetBytes', 0) / 1048576:g} MiB")
    # 不可用、笔这两个循环的第 0 帧，C# 当成组静止帧换成 rest 图块（CanonicalizeRestFrames）：烘出来要和组静止帧几乎相同。
    for cid in ("loop.no", "loop.pen"):
        if cid in tiles and groups.get(clips[cid]["group"], {}).get("rest") in tiles:
            rb = groups[clips[cid]["group"]]["rest"]; d0, n0 = diff(*tiles[cid][0], *tiles[rb][0])
            R.ok(d0 <= 8 and n0 == 0, f"{cid} 第 0 帧和 {rb} 不同（最大差 {d0:.0f}，{n0} 个像素差 > 16）：C# 会把它换成静止帧，按住时会跳一下")
    # 笔：静止帧和循环第 0 帧都取落笔那一刻，清单里两边记的 t0 要一致。
    if "loop.pen" in clips and "rest.P" in clips:
        R.ok(clips["loop.pen"].get("t0") is not None and clips["loop.pen"].get("t0") == clips["rest.P"].get("t0"),
             f"笔的 t0 没记或两边不一致：loop.pen {clips['loop.pen'].get('t0')}，rest.P {clips['rest.P'].get('t0')}")
    fx = m.get("fx")
    R.ok(isinstance(fx, dict) and isinstance(fx.get("minCorePx"), (int, float)) and fx.get("minCorePx") >= 0, f"清单没记动作提示的粗细参数：{fx}")
    for cid, c in clips.items():
        if c["type"] == "loop":
            R.ok(len(c["frames"]) == round(c["cycle"] * m["fps"]), f"{cid} 帧数和周期对不上")
            # 接缝（最后一帧 → 第 0 帧）的变化量应当和相邻两帧之间的变化量同一个量级（描边移一像素就有几百个像素差 > 16）。
            T = tiles[cid]; cons = [diff(*T[i], *T[i + 1])[1] for i in range(len(T) - 1)]
            ds, ns = diff(*T[-1], *T[0])
            R.ok(ns <= 1.5 * max(cons) + 20, f"{cid} 首尾接缝跳了：{ns} 个像素差 > 16，相邻帧最多 {max(cons)}")
            R.info(f"{cid}：{len(c['frames'])} 帧，首尾接缝 {ns} 个像素差 > 16（相邻帧之间最多 {max(cons)}、中位 {sorted(cons)[len(cons) // 2]}）")

    # 4. 锚点抽查图
    os.makedirs(a.out, exist_ok=True)
    rnd = random.Random(a.seed)
    pool = [(cid, i) for cid, c in clips.items() for i in range(len(c["frames"]))]
    picks = [(cid, 0) for cid in ("rest.N", "rest.L", "rest.G", "rest.F", "rest.T", "rest.X", "rest.C", "rest.M", "rest.Z", "rest.W", "rest.Pa", "rest.P") if cid in clips]
    picks += rnd.sample(pool, min(a.samples, len(pool)))
    sheet(picks, clips, tiles, os.path.join(a.out, "check-anchors.png"), zoom=3)
    kinds_sheet(kinds, clips, tiles, os.path.join(a.out, "check-kinds.png"), zoom=2)
    R.info(f"锚点抽查图：{os.path.join(a.out, 'check-anchors.png')}、{os.path.join(a.out, 'check-kinds.png')}")

    # 5. 体积
    files = sorted(os.listdir(a.dir))
    total = sum(os.path.getsize(os.path.join(a.dir, f)) for f in files)
    pngs = sum(os.path.getsize(os.path.join(a.dir, f)) for f in files if f.endswith(".png"))
    R.info(f"资源目录 {len(files)} 个文件、{total} 字节（{total / 1048576:.2f} MiB；图集 {pngs / 1048576:.2f} MiB，清单 {os.path.getsize(os.path.join(a.dir, 'toonhand.json')) / 1024:.0f} KiB）")
    R.ok(total <= bake.BUDGET, f"资源总量 {total} 超过预算 {bake.BUDGET}")
    R.ok(not any(f.lower().startswith("preview") for f in files), "总览图不应放进资源目录（会被嵌进 exe）")

    if R.fail:
        print(f"\n失败 {len(R.fail)} 项："); [print("  ✗", f) for f in R.fail[:60]]
        sys.exit(1)
    print("\n全部通过")


def cross(d, x, y, r, color=(214, 40, 30, 255)):
    d.line([x - r, y, x + r, y], fill=color, width=1); d.line([x, y - r, x, y + r], fill=color, width=1)


def sheet(picks, clips, tiles, path, zoom=3, cols=6):
    """每格：按片段外框放好锚点，把图块按偏移贴上，放大 zoom 倍（最近邻，看得清像素），叠锚点十字。"""
    cells = []
    for cid, i in picks:
        ex = clips[cid]["extent"]; t, o = tiles[cid][i]
        w, h = int(ex[2] - ex[0]) + 8, int(ex[3] - ex[1]) + 8
        c = Image.new("RGBA", (w, h), (242, 242, 240, 255)); ax, ay = 4 - ex[0], 4 - ex[1]
        c.alpha_composite(Image.fromarray(np.ascontiguousarray(t)), (int(ax + o[0]), int(ay + o[1])))
        c = c.resize((w * zoom, h * zoom), Image.NEAREST); d = ImageDraw.Draw(c)
        cross(d, ax * zoom, ay * zoom, 10 * zoom)
        d.text((4, 2), f"{cid} #{i}", fill=(30, 60, 160, 255), font=bake.font(14))
        cells.append(c)
    grid(cells, path, cols)


def kinds_sheet(kinds, clips, tiles, path, zoom=2, cols=8):
    """32 个态的静止帧：锚点放在格子正中，按转角绕锚点顺时针转（C# 的画法），叠锚点十字。"""
    cells = []
    for k, v in kinds.items():
        t, o = tiles[v["rest"]][0]; R = int(clips[v["rest"]]["radius"]) + 6
        c = Image.new("RGBA", (2 * R, 2 * R), (0, 0, 0, 0)); c.alpha_composite(Image.fromarray(np.ascontiguousarray(t)), (int(R + o[0]), int(R + o[1])))
        if v["rot"]:
            c = c.rotate(-v["rot"], resample=Image.BICUBIC, center=(R, R))
        bg = Image.new("RGBA", c.size, (242, 242, 240, 255)); bg.alpha_composite(c)
        bg = bg.resize((2 * R * zoom, 2 * R * zoom), Image.LANCZOS); d = ImageDraw.Draw(bg)
        cross(d, R * zoom, R * zoom, 12 * zoom)
        d.text((4, 2), f"{k} {v['rot']}°  {v['mode']}", fill=(30, 60, 160, 255), font=bake.font(14))
        cells.append(bg)
    grid(cells, path, cols)


def grid(cells, path, cols):
    cw = max(c.width for c in cells); ch = max(c.height for c in cells); rows = math.ceil(len(cells) / cols)
    out = Image.new("RGBA", (cw * cols, ch * rows), (255, 255, 255, 255))
    for i, c in enumerate(cells):
        out.alpha_composite(c, ((i % cols) * cw, (i // cols) * ch))
    out.convert("RGB").save(path, optimize=True)


if __name__ == "__main__":
    main()
