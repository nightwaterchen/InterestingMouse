"""三渲二卡通手光标烘帧（卡通手光标主题规格 §3–§5，2026-10-04）。

起 tools/toon-fit/serve.py（静态托管 docs/hand + POST /__save）和一个无界面 Chrome / Edge（ANGLE D3D11、显卡渲染），
用常驻配置目录 %TEMP%\\toon-bake-profile（着色器缓存命中后每帧 10–25 ms；第一次冷编译约 1 分钟），
打开 tools/toon-bake/bake.html，一次会话把全部片段逐帧画完（每帧一张透明 PNG 存进临时工作目录），然后在这里：
按 α 裁到最小外框 → 逐字节去重 → 每个片段拼一张图集（按行排，宽不超过 2048，图块之间留 2 像素透明缝）→ 写 toonhand.json、README.md →
按 28 MiB 预算决定过渡对的取舍（全烘超了就只留 9 个主组两两 + N↔W、W↔Pa、N↔Pa；10-04 起预算 28 MiB，110 对全烘约 25 MiB）→ 出总览 preview.png。

用法：
  python docs/hand/tools/toon-bake/bake.py [--out 目录] [--fps 48] [--master 2.5] [--only "tr.N>L,rest.N"] [--plan-only] [--fx-min-px 1.2] [--fx-ref-scale 1.4]
  --out       输出目录，默认 rust/assets/toonhand/
              （只放资源的程序集 InterestingMouse.ToonHandAssets，第一次读卡通手清单时才加载它：主题用到卡通手时后台预热，或第一次展开「卡通手」「自定义」子菜单画缩略图时）
  --only      只重烘这几个片段，合进已有的 toonhand.json（不重新按预算取舍）。值一定要加引号：Git Bash 和 PowerShell 里
              不加引号的 > 是输出重定向（会只烘 tr.N，还在当前目录留下一个叫 L,rest.N 的文件）
  --plan-only 只算帧数、画布和估计体积（隔 --sample 帧抽画几张估 PNG 字节），结果写 tools/toon-bake/out/plan.json，不动输出目录
  --preview   总览图路径，默认 tools/toon-bake/out/preview.png（不放进资源目录：资源程序集按 Assets\\toonhand\\*.png 嵌入）
  --fx-min-px / --fx-ref-scale
              动作提示（I 型光标、准心、点击线、问号、墨迹）的黑芯在 renderScale = fx-ref-scale 下最细多少屏幕像素，默认 1.2 / 1.4
              （母版 2.5 下约 2.14 像素 = 5.78 画幅单位）。比这细的提示线按 最细 / 原宽 的系数加粗黑芯，白边保持原宽；
              手的描线和笔本身不动，动效台 hand-toon-fx.js 的默认粗细也不动。--fx-min-px 0 就照动效台原粗细烘
自检：python docs/hand/tools/toon-bake/check.py
"""
import argparse, concurrent.futures, hashlib, io, json, math, os, re, shutil, socket, subprocess, sys, tempfile, time

import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
HAND = os.path.abspath(os.path.join(HERE, "..", ".."))                    # docs/hand
REPO = os.path.abspath(os.path.join(HAND, "..", ".."))
SERVE = os.path.join(HAND, "tools", "toon-fit", "serve.py")
# 只放资源的程序集 InterestingMouse.ToonHandAssets：帧不进主程序集，第一次读卡通手清单时才加载它
DEFAULT_OUT = os.path.join(REPO, "rust", "assets", "toonhand")
DEFAULT_PREVIEW = os.path.join(HERE, "out", "preview.png")
PROFILE = os.path.join(tempfile.gettempdir(), "toon-bake-profile")
CHROMES = [r"C:\Program Files\Google\Chrome\Application\chrome.exe", r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"]
PORT = 8831
ATLAS_MAX_W = 2048
GUTTER = 2                        # 图块四周的透明缝：GDI+ 高质量缩放按源矩形取样时会读到矩形外 1–2 像素
BUDGET = 32 * 1024 * 1024  # 图集预算
FX_MIN_PX, FX_REF_SCALE = 1.2, 1.4   # 动作提示黑芯：renderScale 1.4 下最细 1.2 屏幕像素（见 bake.js 文件头）
HANDS = ["N", "L", "G", "F", "T", "X", "C", "M", "Z", "W", "Pa"]
MAIN = ["N", "L", "G", "F", "T", "X", "C", "M", "Z"]
EXTRA_PAIRS = [("N", "W"), ("W", "N"), ("W", "Pa"), ("Pa", "W"), ("N", "Pa"), ("Pa", "N")]
# 10-07 无量空处手印（透视时）：组 V，只烘 11 段单向 tr.X>V（X ∈ HANDS），退出透视时程序倒着播；不参与 110 对的取舍、超预算也不丢。
REVEAL_GROUP = "V"
REVEAL_PAIRS = [f"tr.{x}>{REVEAL_GROUP}" for x in HANDS]
CLIP_FILE = re.compile(r"^(rest|loop|scrub|tr)-[A-Za-z]+(-[A-Za-z]+)?\.png$")


def file_of(cid):
    return cid.replace(".", "-").replace(">", "-")


def priority_pair(a, b):
    return (a in MAIN and b in MAIN) or (a, b) in EXTRA_PAIRS


# ── 32 个 SystemCursorKind（SystemCursorScope.cs 的枚举顺序，不含 None）→ 组、整幅转角、静止帧、行为（规格 §2）──
PANS = [("North", 0), ("NorthEast", 45), ("East", 90), ("SouthEast", 135), ("South", 180), ("SouthWest", -135), ("West", -90), ("NorthWest", -45)]


def kind_table():
    K = {}

    def k(name, group, rot, rest, mode, **extra):
        K[name] = dict(group=group, rot=rot, rest=rest, mode=mode, **extra)
    link = dict(scrub="scrub.hook")
    # 10-05 第二版：正常选择也按下勾指，和链接同一套节奏，帧是正常手的 scrub.tap。
    k("Normal", "N", 0, "rest.N", "hook", scrub="scrub.tap")
    # 忙和在后台工作都是五指慢敲；原来忙的快敲 loop.busy 给 TYPING（正在打字）。
    k("Busy", "T", 0, "rest.T", "loop", loop="loop.bgBusy")
    k("BackgroundBusy", "T", 0, "rest.T", "loop", loop="loop.bgBusy")
    # C 口里的 I 型光标要更明显地闪 —— 亮、灭各 0.53 s 的两帧循环（第 0 帧就是 rest.text）。
    k("Text", "X", 0, "rest.text", "loop", loop="loop.text")
    k("Cross", "C", 0, "rest.cross", "static")
    k("Help", "N", -8, "rest.help", "static")
    k("No", "N", 0, "rest.N", "loop", loop="loop.no")
    k("UpArrow", "L", 0, "rest.L", "hook", **link)
    # 八向捏合以原手为准——上下不转，左右顺时针 90°，左上 / 右下逆时针 45°，右上 / 左下顺时针 45°；
    # 左右窗格（SplitWe）用左右的手，上下窗格（SplitNs）用上下的手。和 hand-toon-states.js 的 RESIZE_ROT 一致。
    k("ResizeNwSe", "Z", -45, "rest.Z", "static")
    k("ResizeNeSw", "Z", 45, "rest.Z", "static")
    k("ResizeWe", "Z", 90, "rest.Z", "static")
    k("ResizeNs", "Z", 0, "rest.Z", "static")
    k("SplitWe", "Z", 90, "rest.Z", "static")
    k("SplitNs", "Z", 0, "rest.Z", "static")
    k("Link", "L", 0, "rest.L", "hook", **link)
    # 移动、抓取、抓紧都先是张开手，按下才按握拳进度握成拳。
    grab = dict(scrub="tr.G>F")
    k("Move", "G", 0, "rest.G", "grab", **grab)
    k("Grab", "G", 0, "rest.G", "grab", **grab)
    k("Grabbing", "G", 0, "rest.G", "grab", **grab)
    k("CustomLink", "L", 0, "rest.L", "hook", **link)
    k("WheelRest", "W", 0, "rest.W", "static")
    for d, rot in PANS:
        k("WheelPan" + d, "Pa", rot, "rest.Pa", "static")
    k("Handwriting", "P", 0, "rest.P", "pen", loop="loop.pen")
    k("LocationSelect", "L", 0, "rest.L", "hook", **link)
    k("PersonSelect", "L", 0, "rest.L", "hook", **link)
    k("Magnifier", "M", 0, "rest.M", "mag", scrub="scrub.mag")
    return K


KIND_NAMES = list(kind_table().keys())

#
# 不是系统光标种类，是程序自己判断的状态（键盘在打字、鼠标没在用）：清单顶层 typing 一项，格式同 kinds 的一项。
# 10-05 第二版：程序按打字速度播（一下键敲一下手指），清单另记 taps = 这段循环一轮敲几下（bake.js 从 BUSY_ORDER 数出来）。
TYPING = dict(group="T", rot=0, rest="rest.T", mode="loop", loop="loop.busy")
# 也不是系统光标种类：清单顶层 reveal 一项，格式同 kinds 的一项；
# transitions = 各手组进手印的过渡（退出时倒放同一段）。
REVEAL = dict(group=REVEAL_GROUP, rot=0, rest="rest." + REVEAL_GROUP, mode="static")


# ── 浏览器会话 ──────────────────────────────────────────────────────────
def pick_port():
    s = socket.socket()
    try:
        s.bind(("127.0.0.1", PORT)); return PORT
    except OSError:
        s.close(); s = socket.socket(); s.bind(("127.0.0.1", 0)); return s.getsockname()[1]
    finally:
        s.close()


def kill_tree(p):
    if p.poll() is None:
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(p.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        p.wait(5)
    except Exception:
        pass


def run_browser(work, query, timeout, browser=None):
    port = pick_port()
    srv = subprocess.Popen([sys.executable, SERVE, str(port), work], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    chrome = browser or next((c for c in CHROMES if os.path.exists(c)), None)
    if not chrome:
        sys.exit("找不到 Chrome / Edge")
    for _ in range(50):
        try:
            socket.create_connection(("127.0.0.1", port), .2).close(); break
        except OSError:
            time.sleep(.1)
    os.makedirs(PROFILE, exist_ok=True)
    url = f"http://127.0.0.1:{port}/tools/toon-bake/bake.html?{query}"
    br = subprocess.Popen([chrome, "--headless=new", "--use-angle=d3d11", "--enable-gpu", "--ignore-gpu-blocklist",
                           f"--user-data-dir={PROFILE}", "--no-first-run", "--no-default-browser-check", "--disable-extensions",
                           "--disable-background-timer-throttling", "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows",
                           "--window-size=800,600", "--remote-debugging-port=0", url], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    done, err = os.path.join(work, "done.json"), os.path.join(work, "error.txt")
    t0, last, ok = time.time(), 0, False
    print(f"浏览器会话：{url}（配置目录 {PROFILE}）", flush=True)
    try:
        while time.time() - t0 < timeout:
            if os.path.exists(err):
                time.sleep(.3); print(open(err, encoding="utf-8", errors="replace").read(), file=sys.stderr); break
            if os.path.exists(done):
                time.sleep(.3); ok = True; break
            if time.time() - last > 10:
                last = time.time(); n = sum(1 for f in os.listdir(work) if f.endswith(".png"))
                print(f"  {time.time() - t0:5.0f} s  已存 {n} 帧", flush=True)
            time.sleep(.25)
        else:
            print("超时", file=sys.stderr)
        if ok:
            time.sleep(1.5)   # 让浏览器把着色器缓存写完再关
    finally:
        kill_tree(br); kill_tree(srv)
    if not ok:
        sys.exit(1)
    meta = json.load(open(os.path.join(work, "meta.json"), encoding="utf-8"))
    info = json.load(open(done, encoding="utf-8"))
    info["sessionSeconds"] = time.time() - t0
    return meta, info


# ── 裁切、去重、拼图集 ────────────────────────────────────────────────────
def load_rgba(path):
    with Image.open(path) as im:
        a = np.asarray(im.convert("RGBA")).copy()
    a[a[..., 3] == 0] = 0          # 全透明处的颜色清零（压得更小，也让逐字节去重只看看得见的像素）
    return a


def crop(a):
    al = a[..., 3]
    ys, xs = np.nonzero(al.any(axis=1))[0], np.nonzero(al.any(axis=0))[0]
    if not len(ys):
        return None, None
    y0, y1, x0, x1 = ys[0], ys[-1] + 1, xs[0], xs[-1] + 1
    edge = bool(al[0].any() or al[-1].any() or al[:, 0].any() or al[:, -1].any())
    return a[y0:y1, x0:x1], (int(x0), int(y0), edge)


def png_bytes(a, optimize=True):
    b = io.BytesIO(); Image.fromarray(a).save(b, "PNG", optimize=optimize); return b.getvalue()


def pack(tiles):
    """按行排：每块左上留 GUTTER，满 ATLAS_MAX_W 换行。返回 (宽, 高, 每块 (x, y, w, h))。"""
    x = y = GUTTER; row = 0; width = 0; rects = []
    for t in tiles:
        h, w = t.shape[:2]
        if x + w + GUTTER > ATLAS_MAX_W and x > GUTTER:
            x = GUTTER; y += row + GUTTER; row = 0
        rects.append((x, y, w, h)); x += w + GUTTER; row = max(row, h); width = max(width, x)
    return width, y + row + GUTTER, rects


def build_clip(job):
    """一个片段：读帧 → 裁 → 去重 → 拼图集写到 stage 目录。返回清单要的数据。"""
    work, stage, c = job
    tiles, keys, frames, edges = [], {}, [], []
    for i in range(c["n"]):
        a = load_rgba(os.path.join(work, f"f_{c['file']}_{i:03d}.png"))
        t, pos = crop(a)
        if t is None:
            raise RuntimeError(f"{c['id']} 第 {i} 帧是空的")
        x0, y0, edge = pos
        if edge:
            edges.append(i)
        h = hashlib.sha1(t.tobytes() + repr(t.shape).encode()).hexdigest()
        if h not in keys:
            keys[h] = len(tiles); tiles.append(t)
        frames.append((keys[h], x0 - c["ax"], y0 - c["ay"]))
    W, H, rects = pack(tiles)
    atlas = np.zeros((H, W, 4), np.uint8)
    for t, (x, y, w, h) in zip(tiles, rects):
        atlas[y:y + h, x:x + w] = t
    name = c["file"] + ".png"
    data = png_bytes(atlas)
    with open(os.path.join(stage, name), "wb") as f:
        f.write(data)
    out = []
    for ti, ox, oy in frames:
        x, y, w, h = rects[ti]
        out.append({"r": [x, y, w, h], "o": [num(ox), num(oy)]})
    return {"id": c["id"], "atlas": name, "size": [W, H], "bytes": len(data), "frames": out, "unique": len(tiles), "edges": edges}


def num(v, nd=2):
    v = round(float(v), nd)
    return int(v) if v == int(v) else v


def extent(frames):
    """片段所有帧图块相对锚点的外框 [左, 上, 右, 下]（母版像素）和离锚点最远的角（渲染时按它和转角定画布）。"""
    x0 = min(f["o"][0] for f in frames); y0 = min(f["o"][1] for f in frames)
    x1 = max(f["o"][0] + f["r"][2] for f in frames); y1 = max(f["o"][1] + f["r"][3] for f in frames)
    rad = max(math.hypot(x, y) for f in frames for x in (f["o"][0], f["o"][0] + f["r"][2]) for y in (f["o"][1], f["o"][1] + f["r"][3]))
    return [num(x0), num(y0), num(x1), num(y1)], num(rad)


# ── 清单 ─────────────────────────────────────────────────────────────────
def git(*args):
    try:
        return subprocess.run(["git", "--no-optional-locks", *args], cwd=REPO, capture_output=True, text=True, encoding="utf-8").stdout.strip()
    except Exception:
        return ""


ONLY_NAME = re.compile(r"^(rest|loop|scrub)\.[A-Za-z]+$|^tr\.[A-Za-z]+>[A-Za-z]+$")


def valid_pair(name):
    """tr.A>B 的 A、B 都得是手组，而且不同。"""
    a, _, b = name[3:].partition(">")
    return a in HANDS and (b in HANDS or b == REVEAL_GROUP) and a != b


def source_info():
    """docs/hand 里最后一个改过动效台源码的提交（烘帧工具自己这个目录不算），以及烘的时候源码有没有未提交的改动。"""
    h = git("log", "-1", "--format=%h", "--", "docs/hand", ":(exclude)docs/hand/tools/toon-bake")
    dirty = git("status", "--porcelain", "--", "docs/hand", ":(exclude)docs/hand/tools/toon-bake")
    return h or "unknown", bool(dirty)


def clip_entry(c, built):
    e = {"atlas": built["atlas"], "type": c["type"], "group": c["group"]}
    if c["type"] == "transition":
        e.update({"from": c["from"], "to": c["to"], "duration": num(c["duration"], 4)})
    if c["type"] == "loop":
        e["cycle"] = num(c["cycle"], 4)
    if "t0" in c:                  # 笔：静止帧和循环第 0 帧取落笔那一刻（第 i 帧 t = (t0 + i·cycle/N) mod cycle）
        e["t0"] = num(c["t0"], 4)
    if c["type"] == "scrub":
        e["k"] = [num(f["k"], 4) for f in c["frames"]]
    if "u" in c:
        e["u"] = c["u"]
    if "k" in c and c["type"] == "rest":
        e["k"] = c["k"]
    e["extent"], e["radius"] = extent(built["frames"])
    e["frames"] = built["frames"]
    return e


def dump_manifest(m):
    """顶层一项一行，groups / clips / kinds 每个条目一行（文件小、diff 看得清）。"""
    lines = ["{"]
    items = list(m.items())
    for idx, (k, v) in enumerate(items):
        tail = "," if idx < len(items) - 1 else ""
        if isinstance(v, dict) and k in ("groups", "clips", "kinds"):
            lines.append(f' "{k}": {{')
            sub = list(v.items())
            for j, (kk, vv) in enumerate(sub):
                lines.append(f'  {json.dumps(kk, ensure_ascii=False)}: {json.dumps(vv, ensure_ascii=False, separators=(",", ":"))}' + ("," if j < len(sub) - 1 else ""))
            lines.append(" }" + tail)
        else:
            lines.append(f' "{k}": {json.dumps(v, ensure_ascii=False, separators=(", ", ": "))}{tail}')
    lines.append("}")
    return "\n".join(lines) + "\n"


def rel_or_abs(path):
    """相对仓库根的路径（/ 分隔）；在别的盘上（--out / --preview 指到临时目录时）就写绝对路径。"""
    try:
        return os.path.relpath(path, REPO).replace("\\", "/")
    except ValueError:
        return os.path.abspath(path).replace("\\", "/")


def write_text(path, s):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(s)


# ── 总览图 ───────────────────────────────────────────────────────────────
def font(size):
    try:
        return ImageFont.load_default(size=size)
    except TypeError:
        return ImageFont.load_default()


def make_preview(out_dir, m, path, scale=.4, max_w=2400):
    """所有片段逐帧小图：一个片段一段，左边片段名，浅灰底，锚点小红点。"""
    LABEL, PAD, GAP = 150, 3, 6
    f12, cache, blocks = font(12), {}, []
    for cid, c in m["clips"].items():
        ex = c["extent"]
        cw = int(math.ceil((ex[2] - ex[0]) * scale)) + 2 * PAD; ch = int(math.ceil((ex[3] - ex[1]) * scale)) + 2 * PAD
        cols = max(1, (max_w - LABEL) // cw); rows = int(math.ceil(len(c["frames"]) / cols))
        blocks.append((cid, c, cw, ch, cols, rows))
    H = sum(b[5] * b[3] + GAP for b in blocks) + GAP
    W = max(LABEL + min(len(b[1]["frames"]), b[4]) * b[2] for b in blocks) + GAP
    img = Image.new("RGBA", (W, H), (236, 236, 233, 255)); d = ImageDraw.Draw(img)
    y = GAP
    for bi, (cid, c, cw, ch, cols, rows) in enumerate(blocks):
        if bi % 2:
            d.rectangle([0, y - GAP // 2, W, y + rows * ch + GAP // 2 - 1], fill=(228, 228, 224, 255))
        sub = c["type"] + (f" {c['duration']:.2f}s" if "duration" in c else f" {c['cycle']:.2f}s" if "cycle" in c else "")
        d.text((6, y + 2), cid, fill=(40, 40, 40, 255), font=f12)
        d.text((6, y + 17), f"{len(c['frames'])} f  {sub}", fill=(110, 110, 110, 255), font=f12)   # 默认字体没有中文
        if c["atlas"] not in cache:
            with Image.open(os.path.join(out_dir, c["atlas"])) as im:
                cache[c["atlas"]] = im.convert("RGBA").convert("RGBa")   # 预乘后再缩，半透明边不发黑
        atlas, ex = cache[c["atlas"]], c["extent"]
        for i, fr in enumerate(c["frames"]):
            gx = LABEL + (i % cols) * cw; gy = y + (i // cols) * ch
            ax = gx + PAD - ex[0] * scale; ay = gy + PAD - ex[1] * scale
            x, yy, w, h = fr["r"]
            t = atlas.crop((x, yy, x + w, yy + h))
            tw, th = max(1, round(w * scale)), max(1, round(h * scale))
            t = t.resize((tw, th), Image.LANCZOS).convert("RGBA")
            img.alpha_composite(t, (int(round(ax + fr["o"][0] * scale)), int(round(ay + fr["o"][1] * scale))))
            d.ellipse([ax - 1.6, ay - 1.6, ax + 1.6, ay + 1.6], fill=(214, 40, 30, 255))
        y += rows * ch + GAP
    os.makedirs(os.path.dirname(path), exist_ok=True)
    img.convert("RGB").quantize(256).save(path, optimize=True)   # 给人看的总览，调色板 PNG 小得多
    return img.size


# ── README ───────────────────────────────────────────────────────────────
def readme(m, total, files, preview_rel):
    tr = m["transitions"]
    kinds = m["kinds"]
    rows = "\n".join(f"| {k} | {v['group']} | {v['rot']} | {v['rest']} | {v['mode']} | {v.get('loop') or v.get('scrub') or ''} |" for k, v in kinds.items())
    groups = "\n".join(f"| {g} | {v['pose'] or '（笔）'} | {v['hot']} | {v['anchor'][0]}, {v['anchor'][1]} | {v['rest']} |" for g, v in m["groups"].items())
    skipped = "、".join(tr["skipped"]) if tr["skipped"] else "无"
    budget = tr["budgetBytes"] / 1048576
    fx = m.get("fx") or {}
    fac = fx.get("factors") or {}
    fx_line = (f"- 动作提示按光标尺寸加粗：黑芯在 renderScale {fx.get('refRenderScale')} 下最细 {fx.get('minCorePx')} 屏幕像素"
               f"（= {fx.get('minCoreLabUnits')} 画幅单位 = 母版 {fx.get('minCoreMasterPx')} 像素），比这细的提示线黑芯乘 最细 / 原宽 的系数，白边保持原宽："
               f"I 型光标 ×{fac.get('ibeam')}、准心 ×{fac.get('cross')}、点击线 ×{fac.get('click')}、墨迹 ×{fac.get('ink')}、问号 ×{fac.get('question')}（点 ×{fac.get('questionDot')}）。"
               "手的外描边、里线和笔本身不动；动效台 `hand-toon-fx.js` 的默认粗细不变（参数 `--fx-min-px` / `--fx-ref-scale`，`--fx-min-px 0` 照原粗细）。") if fx else "- 动作提示照动效台原粗细。"
    pen_t0 = (m["clips"].get("loop.pen") or {}).get("t0")
    return f"""# 三渲二卡通手光标帧

> 由 `docs/hand/tools/toon-bake/bake.py` 生成，**不要手改**。要改造型、动作或时长，改 `docs/hand/hand-toon*.js` 后重烘。
> Rust 程序从 `rust/assets/toonhand/` 加载图集和动作清单。

- 来源：docs/hand 的提交 `{m['source']}`{'（烘的时候 docs/hand 有未提交改动）' if m.get('sourceDirty') else ''}（清单不记生成时间：同一份源码重烘，图集和清单逐字节不变）。
- 帧率 {m['fps']} fps；母版 {m['masterScale']} 像素 / 程序单位（= {m['pxPerLabUnit']} 像素 / 动效台画幅单位，画幅单位 / 程序单位 = {m['labUnitsPerAppUnit']}）；超采样 4；透明底，带抗锯齿。
- 共 {len(m['clips'])} 个片段、{sum(len(c['frames']) for c in m['clips'].values())} 帧（去重后 {m['stats']['uniqueFrames']} 块图）；图集和清单 {files} 个文件，合计 {total} 字节（{total / 1048576:.2f} MiB，不含本文件）。
{fx_line}

## 重烘

```
python docs/hand/tools/toon-bake/bake.py              # 全部重烘到这个目录
python docs/hand/tools/toon-bake/bake.py --only "tr.N>L,rest.N"   # 只重烘几个片段，合进现有清单（> 要加引号）
python docs/hand/tools/toon-bake/bake.py --plan-only  # 只算帧数和估计体积
python docs/hand/tools/toon-bake/bake.py --fx-min-px 1.2 --fx-ref-scale 1.4   # 动作提示最细黑芯（默认值；0 = 照动效台原粗细）
python docs/hand/tools/toon-bake/check.py             # 自检
```

需要 Chrome 或 Edge、能跑 WebGL2 的显卡（ANGLE D3D11）、Python 3 + Pillow + numpy。浏览器配置目录常驻在 `%TEMP%\\toon-bake-profile`（着色器缓存）。

## 文件

- `toonhand.json`：清单（组、片段、32 个光标态）。
- `<片段名>.png`：每个片段一张图集，片段名里的 `.` 和 `>` 换成 `-`（`tr.N>L` → `tr-N-L.png`）。帧按行排，宽不超过 {ATLAS_MAX_W}，图块四周留 {GUTTER} 像素透明缝；逐字节相同的帧只存一份，清单里多帧指向同一矩形。
- 总览图不在这里：`{preview_rel}`。

## 坐标约定

- 每帧 `r = [x, y, w, h]`：图集里的整数像素矩形（已按 α 裁到最小外框）。
- 每帧 `o = [ox, oy]`：这块图左上角（像素格的角）相对锚点的偏移，母版像素。母版里锚点落在像素格角上，所以偏移是整数。
- 绘制方法：锚点放在热点像素中心 (h+0.5, h+0.5)，`RotateTransform(rot)`、`ScaleTransform(renderScale / {m['masterScale']})`，把图块画在 `o` 处。
- 每个片段另记 `extent = [左, 上, 右, 下]`（所有帧图块相对锚点的外框，母版像素）和 `radius`（离锚点最远的角），定画布用。
- 过渡 `tr.A>B` 共 N+1 帧，第 i 帧 t = i·duration/N（含两端），首帧就是 A 组静止帧、末帧就是 B 组静止帧；锚点在帧里按 smoothstep 从 A 的挪到 B 的（偏移已经算进 `o`）。
- 抓握 G/F 的 `normalIndex` 固定沿用 N 组原食指尖，取消移向掌心的位移；黑芯白边圆点标记真实点击位置，进出抓握时淡入淡出，握紧和松开时保持可见。
- 循环 N = round(cycle·fps) 帧，第 i 帧 t = (t0 + i·cycle/N) mod cycle，不含 t0 + cycle；只有笔记了 `t0`，其余 t0 = 0。
- 笔：`rest.P` 和 `loop.pen` 第 0 帧都取落笔那一刻 t0 = {pen_t0 if pen_t0 is not None else '?'} s（lift 刚落到 0、笔尖压在热点上，两帧同画面），按住时从这一帧起写字。
- 按键取帧 `k` 列出每帧的参数：`scrub.hook` 是勾指程度 0…1（七成以上带点击线），`scrub.mag` 是捏住 → L 的进度 0…1。
- 整幅转角（调整大小、分隔、滚轮八向、帮助的 −8°）不烘进帧，渲染时绕热点转（顺时针为正）。
- `rest.help` 的问号取 u = {m['clips']['rest.help'].get('u', '?') if 'rest.help' in m['clips'] else '?'}（淡入完、升到顶、还没淡出）；`rest.cross` 的准心取 k = 0.5。
- `rest.X`、`rest.C` 是规格之外补的组静止帧（C 型手、V 手，不带 I 型光标 / 准心），和过渡末帧一致。
- `loop.text` 是文本的 I 型光标闪烁：亮、灭各半轮（第 0 帧同 rest.text，后半轮同 rest.X），周期按实际时间，不跟着 1.75 倍速。
- 顶层 `typing`（{m['typing']['loop']}，一轮敲 {m['typing'].get('taps')} 下）不是系统光标种类：程序判断「正在打字」（键盘在打字、鼠标没在用，指针不在文字上或在文字上停了几秒）时换成它，格式同 kinds 的一项；按打字速度播（一下键敲一下），停手就停住，动鼠标才换回去。
- `scrub.tap` 是正常选择的点按（空白处点击）：正常手食指勾 0…1，七成以上带点击线。
- 时长都是实际秒数：动效台 10-05 起整体按 1.75 倍速（`hand-toon-switch.js` 的 SPEED），过渡、循环、笔的 t0 都已经除过。

## 组

| 组 | 姿势 | 锚点类型 | 锚点（画幅单位） | 组静止帧 |
|---|---|---|---|---|
{groups}

## 过渡取舍

- 规则：{'全部 110 对都烘了（全烘总量 ' + format(tr['allPairsBytes'] / 1048576, '.2f') + f' MiB ≤ 预算 {budget:g} MiB）' if tr['rule'] == 'all' else '全烘总量 ' + format(tr['allPairsBytes'] / 1048576, '.2f') + f' MiB 超过预算 {budget:g} MiB，只留 9 个主组两两 72 对 + N↔W、W↔Pa、N↔Pa'}。
- 烘了 {len(tr['baked'])} 对；没烘：{skipped}。没烘的对和涉及笔（P）的切换由渲染器交叉淡入（0.25 s，笔 0.35 s）。

## 32 个光标态

| kind | 组 | 转角 | 静止帧 | 行为 | 片段 |
|---|---|---|---|---|---|
{rows}
"""


# ── 主流程 ───────────────────────────────────────────────────────────────
def plan_report(meta, info, work, path):
    rows, total_all, total_pri, frames_all = [], 0, 0, 0
    for c in meta["clips"]:
        sizes = []
        for f in os.listdir(work):
            if f.startswith("s_" + c["file"] + "_") and f.endswith(".png"):
                t, _ = crop(load_rgba(os.path.join(work, f)))
                if t is not None:
                    sizes.append(len(png_bytes(t)) - 57)
        est = int(sum(sizes) / max(1, len(sizes)) * c["n"]) + 57 + 40 * c["n"]   # 每帧再算 40 字节清单
        rows.append({"id": c["id"], "type": c["type"], "n": c["n"], "canvas": [c["W"], c["H"]], "duration": c.get("duration"), "estBytes": est})
        frames_all += c["n"]; total_all += est
        if c["type"] != "transition" or c["to"] == REVEAL_GROUP or priority_pair(c["from"], c["to"]):
            total_pri += est
    tr = [r for r in rows if r["type"] == "transition"]
    rep = {"fps": meta["fps"], "masterScale": meta["masterScale"], "clips": len(rows), "frames": frames_all,
           "transitionPairs": len(tr), "transitionFrames": sum(r["n"] for r in tr), "transitionSeconds": round(sum(r["duration"] for r in tr), 3),
           "estAllBytes": total_all, "estPriorityBytes": total_pri, "budget": BUDGET,
           "decision": "全烘 110 对" if total_all <= BUDGET else "只烘优先 78 对", "renderMsPerFrame": round(info["renderMs"] / max(1, info["frames"] - 1), 2),
           "firstFrameMs": round(info["firstMs"]), "gpu": info["gpu"], "rows": rows}
    os.makedirs(os.path.dirname(path), exist_ok=True)
    write_text(path, json.dumps(rep, ensure_ascii=False, indent=1) + "\n")
    print(f"片段 {len(rows)}，帧 {frames_all}（过渡 {rep['transitionPairs']} 对 {rep['transitionFrames']} 帧，{rep['transitionSeconds']} s）")
    print(f"估计体积：全烘 {total_all / 1048576:.2f} MiB，只烘优先对 {total_pri / 1048576:.2f} MiB，预算 {BUDGET / 1048576:.0f} MiB → {rep['decision']}")
    print(f"抽画 {info['frames']} 帧，首帧 {info['firstMs']:.0f} ms，其后平均 {rep['renderMsPerFrame']} ms/帧；GPU：{info['gpu']}")
    print("计划写到", path)


def utf8_console():
    """输出被管道接走时按 UTF-8 写（Windows 默认按系统代码页，中文会乱码）。"""
    for s in (sys.stdout, sys.stderr):
        try:
            s.reconfigure(encoding="utf-8")
        except Exception:
            pass


def main():
    utf8_console()
    ap = argparse.ArgumentParser(description="三渲二卡通手光标烘帧")
    ap.add_argument("--out", default=DEFAULT_OUT)
    # 10-05：动画整体 1.75 倍速以后改烘 48 帧/秒 —— 每帧走的量和原来 1 倍速、30 帧/秒差不多（快了不跳），110 对全烘约 26 MiB，在预算内（60 帧/秒要 32.7 MiB）。
    ap.add_argument("--fps", type=float, default=48)
    ap.add_argument("--master", type=float, default=2.5)
    ap.add_argument("--only", default="")
    ap.add_argument("--plan-only", action="store_true")
    ap.add_argument("--sample", type=int, default=6, help="--plan-only 时隔几帧抽画一张估体积")
    ap.add_argument("--preview", default=DEFAULT_PREVIEW)
    ap.add_argument("--timeout", type=float, default=1800)
    ap.add_argument("--browser", default=None)
    ap.add_argument("--keep-work", action="store_true", help="留下临时工作目录（逐帧 PNG）")
    ap.add_argument("--fx-min-px", type=float, default=FX_MIN_PX, help="动作提示黑芯在 --fx-ref-scale 下最细多少屏幕像素；0 = 照动效台原粗细")
    ap.add_argument("--fx-ref-scale", type=float, default=FX_REF_SCALE, help="--fx-min-px 按哪个 renderScale 算")
    a = ap.parse_args()
    if a.fx_min_px < 0 or a.fx_ref_scale <= 0:
        sys.exit("--fx-min-px 不能为负，--fx-ref-scale 要大于 0")
    only = [s.strip() for s in a.only.split(",") if s.strip()]
    bad = [s for s in only if not ONLY_NAME.match(s) or (s.startswith("tr.") and not valid_pair(s))]
    if bad:
        # 在起浏览器之前就挡住：最常见的是命令行里没给 > 加引号，shell 把它当成重定向，这里只收到 tr.N 之类的半截名字。
        sys.exit(f"--only 里有不认识的片段名：{', '.join(bad)}。过渡写成 tr.A>B（A、B ∈ {' '.join(HANDS)}），"
                 "其余是 rest.* / loop.* / scrub.*；整个值要加引号，例如 --only \"tr.N>L,rest.N\"（不加引号 > 会被当成重定向）。")
    work = tempfile.mkdtemp(prefix="toon-bake-")
    try:
        from urllib.parse import urlencode
        qs = {"fps": a.fps, "master": a.master, "fxMinPx": a.fx_min_px, "fxRef": a.fx_ref_scale}
        if only:
            qs["only"] = ",".join(only)
        if a.plan_only:
            qs.update(plan=1, sample=a.sample)
        meta, info = run_browser(work, urlencode(qs), a.timeout, a.browser)
        if a.plan_only:
            plan_report(meta, info, work, os.path.join(HERE, "out", "plan.json"))
            return
        print(f"画完 {info['frames']} 帧：首帧 {info['firstMs']:.0f} ms（含着色器编译），其后平均 {info['renderMs'] / max(1, info['frames'] - 1):.1f} ms/帧，"
              f"浏览器会话 {info['sessionSeconds']:.0f} s；GPU：{info['gpu']}", flush=True)
        if info.get("regrown"):
            print("放宽过画布的片段：", ", ".join(info["regrown"]))
        stage = os.path.join(work, "atlas"); os.makedirs(stage)
        t0 = time.time()
        with concurrent.futures.ProcessPoolExecutor(max_workers=max(2, (os.cpu_count() or 4) - 2)) as ex:
            built = dict(zip([c["id"] for c in meta["clips"]], ex.map(build_clip, [(work, stage, c) for c in meta["clips"]])))
        edges = {k: v["edges"] for k, v in built.items() if v["edges"]}
        if edges:
            raise RuntimeError(f"有帧碰到画布边：{edges}")
        print(f"裁切、去重、拼图集 {time.time() - t0:.0f} s", flush=True)

        os.makedirs(a.out, exist_ok=True)
        mpath = os.path.join(a.out, "toonhand.json")
        old = json.load(open(mpath, encoding="utf-8")) if only and os.path.exists(mpath) else None
        src, dirty = source_info()
        clips = dict(old["clips"]) if old else {}
        for c in meta["clips"]:
            clips[c["id"]] = clip_entry(c, built[c["id"]])
        groups = {g: dict(v, anchor=[num(v["anchor"][0]), num(v["anchor"][1])], rest="rest." + g) for g, v in meta["groups"].items()}
        seq = {c["id"]: i for i, c in enumerate(meta["clips"])}
        for i, cid in enumerate(old["clips"] if old else []):
            seq.setdefault(cid, 10000 + i)
        clips = dict(sorted(clips.items(), key=lambda kv: (["rest", "loop", "scrub", "tr"].index(kv[0].split(".")[0]), seq.get(kv[0], 99999))))

        # 预算：全部过渡都烘了的话按实际字节判断；超了就去掉非优先对。
        def size_of(cid):
            if cid in built:
                return built[cid]["bytes"]
            p = os.path.join(a.out, clips[cid]["atlas"]); return os.path.getsize(p) if os.path.exists(p) else 0
        all_pairs = [f"tr.{x}>{y}" for x in HANDS for y in HANDS if x != y]
        manifest_est = 120 * sum(len(c["frames"]) for c in clips.values()) // 3
        all_bytes = sum(size_of(cid) for cid in clips) + manifest_est
        if old:
            rule = old.get("transitions", {}).get("rule", "partial")
            all_pairs_bytes = old.get("transitions", {}).get("allPairsBytes", all_bytes)
        else:
            rule = "all" if all_bytes <= BUDGET else "priority"
            all_pairs_bytes = all_bytes
            if rule == "priority":
                for cid in list(clips):
                    c = clips[cid]
                    if c["type"] == "transition" and c["to"] != REVEAL_GROUP and not priority_pair(c["from"], c["to"]):
                        del clips[cid]
        baked = [p for p in all_pairs if p in clips]
        skipped = [p for p in all_pairs if p not in clips]

        # 写文件：先拷图集（--only 时只拷重烘的），全量时清掉旧的、不在清单里的图集。
        for cid in clips:
            if cid in built:
                shutil.copyfile(os.path.join(stage, built[cid]["atlas"]), os.path.join(a.out, built[cid]["atlas"]))
        keep = {c["atlas"] for c in clips.values()}
        for f in os.listdir(a.out):
            if CLIP_FILE.match(f) and f not in keep:
                os.remove(os.path.join(a.out, f))
        fx = meta.get("fx")
        if old and old.get("fx") != fx:
            print(f"注意：这次的动作提示粗细 {fx} 和已有清单的 {old.get('fx')} 不同，没重烘的片段仍是旧粗细；要统一请全量重烘", file=sys.stderr)
        m = {
            "version": 1, "generator": "docs/hand/tools/toon-bake", "source": src, "sourceDirty": dirty,
            "fps": num(a.fps), "masterScale": num(a.master), "labUnitsPerAppUnit": 6.74, "pxPerLabUnit": num(a.master / 6.74, 4),
            "atlasGutter": GUTTER, "preview": rel_or_abs(a.preview),
            "fx": fx,
            "groups": groups, "clips": clips, "kinds": kind_table(), "typing": dict(TYPING, taps=meta["typingTaps"]),
            "reveal": dict(REVEAL, transitions=[p for p in REVEAL_PAIRS if p in clips]),
            "transitions": {"rule": rule, "baked": baked, "skipped": skipped, "budgetBytes": BUDGET, "allPairsBytes": all_pairs_bytes,
                            "ruleText": f"全烘总量 ≤ {BUDGET / 1048576:g} MiB 就 110 对全烘（all），否则只留 9 个主组两两 72 对 + N↔W、W↔Pa、N↔Pa（priority）",
                            "fallback": "交叉淡入 0.25 s（涉及笔 0.35 s）"},
            "stats": {},
        }
        uniq = sum(built[c]["unique"] for c in built if c in clips)
        if old:
            uniq += sum(old.get("stats", {}).get("uniqueByClip", {}).get(c, 0) for c in clips if c not in built)
        m["stats"] = {"frames": sum(len(c["frames"]) for c in clips.values()), "uniqueFrames": uniq,
                      "uniqueByClip": {c: (built[c]["unique"] if c in built else (old or {}).get("stats", {}).get("uniqueByClip", {}).get(c, 0)) for c in clips}}   # 耗时、显卡只打印不进清单：重烘时清单不该跟着变
        write_text(mpath, dump_manifest(m))
        files = [f for f in os.listdir(a.out) if f.endswith(".png")] + ["toonhand.json"]
        total = sum(os.path.getsize(os.path.join(a.out, f)) for f in files)
        write_text(os.path.join(a.out, "README.md"), readme(m, total, len(files), m["preview"]))
        files.append("README.md"); total = sum(os.path.getsize(os.path.join(a.out, f)) for f in files)
        print(f"清单 {mpath}：{len(clips)} 个片段、{m['stats']['frames']} 帧（去重后 {uniq} 块），过渡 {len(baked)} 对（{rule}），"
              f"资产 {len(files)} 个文件 {total / 1048576:.2f} MiB（全烘 {all_pairs_bytes / 1048576:.2f} MiB）")
        size = make_preview(a.out, m, a.preview)
        print(f"总览 {a.preview}（{size[0]}×{size[1]}）")
    finally:
        if a.keep_work:
            print("工作目录留着：", work)
        else:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
