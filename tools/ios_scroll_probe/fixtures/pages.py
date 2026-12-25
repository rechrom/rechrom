"""Produce offline HTML and matching native drawing instructions from one layout.

Coordinates are CSS pixels / points in a half viewport. A negative right
boundary is relative to its right edge. All content scrolls in normal flow.
"""
from html import escape
import json
import math
from pathlib import Path
import struct
import sys
import zlib

MODES = ("ruler", "article", "feed", "heavy")
ROW = 80
PALETTES = [
    ("d2ebef", "ffcd83", "5f98a2", "1b4e62"),
    ("e6e2ff", "ffa58c", "9c88ba", "4b457e"),
    ("fee4bf", "f89c64", "cf836c", "784653"),
    ("c8eddf", "f2da82", "63a696", "185961"),
    ("c8e3ff", "ffcf73", "5881b2", "293e68"),
    ("ffe3d7", "ff9872", "aa7190", "57365d"),
]
STORIES = [
    ("01  /  海边手记", "潮水中的小岛", "At low tide", "清晨六时，潮水退去。", "石滩上露出一条小径。", "沿着潮线走。", "留意水位", "日落前返回"),
    ("02  /  山谷来信", "山脊上的风", "Along the ridge", "林间小路渐渐变窄。", "雾散时，能看见海湾。", "听松树的声音。", "穿过松林", "在山顶休息"),
    ("03  /  湖上日记", "蓝色的清晨", "Before sunrise", "桨尖划破平静的湖面。", "第一束光落在对岸。", "在光里等一等。", "检查船桨", "绕过芦苇荡"),
    ("04  /  远方风景", "最后一班船", "The last ferry", "码头只剩一盏黄灯。", "远处传来汽笛声。", "向海风挥手。", "收好船票", "登上甲板"),
]
AUTHORS = ["Lin · 林", "Hana", "Josh", "Mira", "Ming · 明", "Kai"]


def landscape(path, index):
    """Small, deterministic RGB test texture. No imaging package or network."""
    colors = [bytes.fromhex(c) for c in PALETTES[index % len(PALETTES)]]
    w, h = 360, 216
    pixels = bytearray()
    for y in range(h):
        pixels.append(0)
        for x in range(w):
            band = index * 1.7
            color = colors[0]
            if (x - (72 + 43 * (index % 6)))**2 + (y - 62)**2 < 35**2:
                color = colors[1]
            if y > 118 + 26 * math.sin(x / 48 + band) + 6 * math.sin(x / 15):
                color = colors[2]
            if y > 157 + 34 * math.sin(x / 71 - band):
                color = colors[3]
            if y > 185 and (y + index) % 7 == 0 and (x + y * 3) % 94 < 30:
                color = colors[2]
            pixels.extend(color)

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))


def section(mode, n):
    """Return drawable boxes in paint order. Text has an explicit line box."""
    left, right = 13, -34
    items = []

    def box(kind, x, y, end, h, **attrs):
        items.append(dict(kind=kind, x=x, y=y, end=end, h=h, **attrs))

    def text(value, y, size=12, weight=400, color="26394f", x=left, end=right, tag="p"):
        box("text", x, y, end, size + 7, text=value, size=size, weight=weight, color=color, tag=tag)

    def photo(idx, x, y, end, height, radius=8):
        box("image", x, y, end, height, radius=radius, image=f"bay{idx % 12}.png",
            sky=int(PALETTES[idx % len(PALETTES)][0], 16))

    story = STORIES[n % len(STORIES)]
    if mode == "article":
        text(story[0], 10, 10, 600, "267265")
        text(story[1], 31, 18, 700, tag="h2")
        text(story[2], 56, 11, 400, "536c7b")
        photo(n, left, 82, right, 90)
        text(story[3], 182)
        text(story[4], 202)
        box("fill", left, 230, right, 30, color="e0eee9", radius=5)
        text(story[5], 236, 11, 600, "166458", left + 6, tag="blockquote")
        for i in range(2):
            text("•  " + story[6+i], 267 + i*20, 11, tag="li")
    else:
        box("card", 9, 7, -32, 306, color="ffffff", radius=13)
        photo(n+2, 18, 19, 46, 28, 14)
        text(AUTHORS[n % len(AUTHORS)], 15, 12, 700, x=52, end=-38)
        text(f"FIELD  /  {n+1:03}", 33, 9, 400, "627688", x=52, end=-38)
        photo(n, 17, 57, -40, 110)
        text(story[1], 176, 15, 700, x=18, end=-38, tag="h3")
        text(story[3], 201, 11, x=18, end=-38)
        text(story[4], 220, 11, x=18, end=-38)
        if mode == "heavy":
            box("glass", 17, 57, -40, 110, radius=8)
            box("wave", 24, 121, -47, 33)
            for i in range(3):
                photo(n+i+3, 18+i*32, 262, 46+i*32, 28, 6)
        else:
            box("fill", 18, 253, -42, 1, color="e6edf4", radius=0)
            text("♡   %02d     ·     %02d min" % (n % 99 + 1, n % 12 + 1),
                 268, 11, 600, "3269a5", x=18, end=-38)
    return items


def element(item, heavy):
    x, end, y, h = (item[k] for k in ("x", "end", "y", "h"))
    kind = item["kind"]
    css = f"left:{x}px;top:{y}px;height:{h}px;"
    css += f"right:{-end}px;" if end < 0 else f"width:{end-x}px;"
    css += f"border-radius:{item.get('radius', 0)}px;"
    if kind == "text":
        tag = item["tag"]
        css += f"color:#{item['color']};font-size:{item['size']}px;font-weight:{item['weight']};line-height:{h}px"
        value = f'<{tag} style="{css}">{escape(item["text"])}</{tag}>'
        return f"<ul>{value}</ul>" if tag == "li" else value
    if kind == "image":
        image = f'<img width="360" height="216" src="{item["image"]}" alt="">'
        if heavy:
            image = f'<div class="clip">{image}</div>'
        return f'<figure style="{css}">{image}</figure>'
    if kind == "wave":
        return (f'<div class="wave" style="{css}"><svg width="100%" height="100%" '
                'viewBox="0 0 100 33" preserveAspectRatio="none">'
                '<path d="M0 22 L20 8 L41 25 L67 6 L82 18 L100 4" stroke="white" '
                'fill="none" stroke-width="2"/></svg></div>')
    if "color" in item:
        css += "background:#" + item["color"]
    return f'<div class="{kind}" style="{css}"></div>'


CSS = """
*{margin:0;padding:0;border:0;box-sizing:border-box}
html{scrollbar-width:none}
body{font-family:Arial,sans-serif;color:#14283f;background:#f4f7fa}
main{position:relative}
article{width:50%;margin-left:50%;position:relative;overflow:hidden}
article>*:not(ul),li,main>i{position:absolute;overflow:hidden;white-space:nowrap}
ul{list-style:none}
img,.clip{display:block;width:100%;height:100%}
.clip{border-radius:inherit;overflow:hidden;transform:translateZ(0)}
.card{box-shadow:0 3px 6px rgba(20,45,80,.12)}
.glass{opacity:.68;background:linear-gradient(180deg,rgba(16,25,65,0),rgba(18,26,79,.79));will-change:transform}
.wave{opacity:.86;transform:translateZ(0);will-change:opacity}
.number{width:100%;text-align:center;font:700 22px/80px monospace;color:#2458ab}
b{right:20px;width:8px;height:80px}
em{left:2px;width:4px;height:3px}
"""


def generate(out):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    for i in range(12):
        landscape(out / f"bay{i}.png", i)
    for mode in MODES:
        boxes = [] if mode == "ruler" else [section(mode, n) for n in range(96)]
        (out/f"{mode}.json").write_text(json.dumps(boxes, ensure_ascii=False), encoding="utf-8")
        for rows in (13, 384):
            parts = ['<!doctype html><meta charset="utf-8"><meta name="viewport" '
                     'content="width=device-width,initial-scale=1,minimum-scale=1,maximum-scale=1,user-scalable=no">'
                     f'<title>Scroll Probe · {mode}</title><style>{CSS}</style><main>']
            for i in range(0, rows, 4):
                count = min(4, rows-i)
                parts.append(f'<article style="height:{count*ROW}px">')
                if boxes:
                    parts.extend(element(item, mode == "heavy") for item in boxes[i//4])
                for j in range(count):
                    index = i + j
                    if not boxes:
                        color = ("eff5ff", "dfeaff")[index % 2]
                        parts.append(f'<div class="number" style="top:{j*ROW}px;background:#{color}">{index:03}</div>')
                    # Same positioning context as the page, never fixed or sticky.
                    color = f"rgb({32+6*(index%32)},{60+12*(index//32)},193)"
                    parts.append(f'<b style="top:{j*ROW}px;background:{color}"></b>'
                                 f'<em style="top:{j*ROW}px;background:rgb(241,{44+3*(index%64)},125)"></em>')
                parts.append("</article>")
            # This stamp is anchored at the ACTUAL bottom of the flow.
            # A 12pt height difference moves the stamp by 12pt at the top.
            parts.append(f'<i style="left:4px;width:8px;bottom:{rows*ROW-4}px;height:4px;'
                         'background:rgb(229,71,107)"></i></main>')
            page = "".join(parts)
            (out/f"{mode}-{rows}.html").write_text(page, encoding="utf-8")
            # Separate, explicit scheduling controls. None of the four
            # normal workloads load a script or change content after load.
            if rows == 384:
                blocking = ("<script>document.addEventListener('touchmove',function(e){"
                            "window.lastMoveCancelable=e.cancelable},{passive:false})</script>")
                busy = ("<script>function load(t){let sum=0;for(let i=0;i<12000;i++)sum+=Math.sin(t+i);"
                        "document.body.style.color=sum>0?'#375073':'#112233';requestAnimationFrame(load)}"
                        "requestAnimationFrame(load)</script>")
                for suffix, script in (("blocking", blocking), ("loaded", busy),
                                       ("blocking-loaded", blocking + busy)):
                    (out/f"{mode}-384-{suffix}.html").write_text(page + script, encoding="utf-8")


if __name__ == "__main__":
    generate(sys.argv[1])
