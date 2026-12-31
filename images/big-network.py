"""Draws `big-network.png`, the diagram of the big network, as a page. Any browser
makes a picture of that:

    python images/big-network.py diagram.html
    msedge --headless --hide-scrollbars --force-device-scale-factor=2 --window-size=1360,2110 --screenshot=FULL/PATH/big-network.png file:///FULL/PATH/diagram.html
"""
import sys
W, H = 1360, 2110
o = []
GRAY, VIOLET, GREEN, WHITE = ("#efefef", "#8a8a8a"), ("#eeecfd", "#7b6fd0"), ("#e0f3ea", "#3f9f7f"), ("#ffffff", "#c9c9d6")
DARK = {GRAY: ("#2c2c2c", "#555555"), VIOLET: ("#2e2478", "#5145ad"), GREEN: ("#04483a", "#146c55"), WHITE: ("#111111", "#444444")}
def box(x, y, w, h, c, r=16):
    o.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{c[0]}" stroke="{c[1]}" stroke-width="1.5"/>')
def text(x, y, t, size=22, color="#555555", bold=False, anchor="middle"):
    t = t.replace("&", "&amp;").replace("<", "&lt;")
    o.append(f'<text x="{x}" y="{y}" font-size="{size}" fill="{color}" text-anchor="{anchor}" font-weight="{600 if bold else 400}">{t}</text>')
def arrow(x1, y1, x2, y2):
    dx, dy = (x2 > x1) - (x2 < x1), (y2 > y1) - (y2 < y1)
    px, py = dy, dx
    o.append(f'<path d="M{x1} {y1}L{x2} {y2}M{x2-10*dx-8*px} {y2-10*dy-8*py}L{x2} {y2}L{x2-10*dx+8*px} {y2-10*dy+8*py}" fill="none" stroke="#888888" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>')
def card(x, y, w, h, c, title, sub, lines, step=33):
    box(x, y, w, h, c)
    text(x + w / 2, y + 46, title, 26, DARK[c][0], True)
    text(x + w / 2, y + 80, sub, 21, DARK[c][1])
    for i, l in enumerate(lines):
        text(x + w / 2, y + 126 + step * i, l, 21, DARK[c][1])

# What goes in.
card(40, 50, 400, 330, GRAY, "Up to 80 land hexes", "57 numbers each", ["Spades for each player", "Building and its owner", "Part of a town or not", "Bridges per player", "Who can reach it", "Special landscape"])
card(480, 50, 400, 330, GRAY, "4 players", "98 numbers each", ["Faction, points, cults", "Coins, workers, priests", "Power, income, tiles", "Buildings, towns, area", "Shipping, digging", "Order of passing"])
card(920, 50, 400, 330, GRAY, "1 for the rest", "99 numbers", ["Round, scoring tiles", "Free bonus cards, coins", "Power actions used", "Favor and town tiles", "Spaces on cult tracks", "Which extra tiles are in play"])
for x in (240, 680, 1120):
    arrow(x, 380, x, 436)
box(40, 440, 1280, 112, VIOLET)
text(680, 488, "Up to 85 tokens of 256 numbers each", 26, DARK[VIOLET][0], True)
text(680, 526, "Every hex also gets what the map says about its place", 21, DARK[VIOLET][1])

# The map.
mx, my, mw, mh = 40, 614, 380, 342
box(mx, my, mw, mh, GRAY)
text(mx + mw / 2, my + 46, "The map, as an input", 26, DARK[GRAY][0], True)
text(mx + mw / 2, my + 80, "Works for any map, 102,000 weights", 20, DARK[GRAY][1])
rows = [("Around each hex, 63 numbers", ["land, river and colours nearby,", "bridges, distance to the edge"]),
        ("Between two hexes, 208 kinds", ["distance, shipping needed,", "room for a bridge or not"])]
y = my + 130
for t, ls in rows:
    text(mx + mw / 2, y, t, 21, DARK[GRAY][0], True)
    for i, l in enumerate(ls):
        text(mx + mw / 2, y + 31 + 29 * i, l, 20, DARK[GRAY][1])
    y += 108
arrow(230, 614, 230, 556)
arrow(890, 552, 890, 610)

# The layers.
box(460, 614, 860, 342, VIOLET, 28)
text(500, 664, "8 transformer layers, one after the other", 26, DARK[VIOLET][0], True, "start")
text(500, 700, "6.3 of the 7.5 million weights", 21, DARK[VIOLET][1], False, "start")
for x, t, ls in ((490, "Attention, 8 heads", ["Every token looks at all tokens", "The map says which hexes", "pay attention to each other"]), (920, "Processing per token", ["256 to 1,024 to 256 numbers", "Works through what it collected", "Same weights for every token"])):
    box(x, 730, 370, 196, WHITE)
    text(x + 185, 776, t, 25, DARK[WHITE][0], True)
    for i, l in enumerate(ls):
        text(x + 185, 822 + 34 * i, l, 21, DARK[WHITE][1])
arrow(420, 828, 486, 828)
arrow(860, 828, 916, 828)

# The two ways to use it.
arrow(510, 956, 510, 1032); arrow(960, 956, 960, 1032)
box(40, 1036, 520, 112, GREEN); text(300, 1084, "Judging, 5 answers per player", 26, DARK[GREEN][0], True); text(300, 1122, "Position after a move, 67,000 weights", 21, DARK[GREEN][1])
box(600, 1036, 720, 112, GREEN); text(960, 1084, "One look, all moves at once", 26, DARK[GREEN][0], True); text(960, 1122, "Position before a move, 781,000 weights", 21, DARK[GREEN][1])
arrow(300, 1148, 300, 1212)
for i, (t, s) in enumerate([("1. Points still to come", "Until the end of the game"), ("2. Chance to win", "The four players together make 100%"), ("3. Final points for area", "Learned from the real result"), ("4. Final points for cults", "Learned from the real result"), ("5. Buildings in the largest area", "Learned from the real result")]):
    y = 1216 + 112 * i
    box(40, y, 520, 96, GREEN); text(300, y + 42, t, 25, DARK[GREEN][0], True); text(300, y + 76, s, 21, DARK[GREEN][1])
arrow(960, 1216, 960, 1152)
box(600, 1216, 720, 400, GRAY)
text(960, 1264, "Each possible move, 42 numbers", 26, DARK[GRAY][0], True)
for i, (n, t, s) in enumerate([(8, "Kinds of moves in this turn", "upgrade to temple, take favor tile"), (4, "Conversions", "burned power, power to workers or coins"), (18, "What the player has afterwards", "coins, workers, power, cults, area"), (4, "Difference", "in points, coins, workers and power"), (8, "Up to 4 hexes that change", "which hex, and what will be there")]):
    y = 1312 + 62 * i
    text(660, y + 12, str(n), 25, DARK[GRAY][0], True)
    text(704, y, t, 21, DARK[GRAY][0], True, "start"); text(704, y + 28, s, 20, DARK[GRAY][1], False, "start")
box(600, 1656, 720, 270, GREEN)
text(960, 1702, "What the one look does with each move", 26, DARK[GREEN][0], True)
for i, l in enumerate(["1. The 42 numbers become 1 token of 256", "2. It adds the tokens of the hexes that change", "3. It adds the player and the rest of the game", "4. It looks once at all tokens", "5. Out comes 1 score; the highest is the best move"]):
    text(632, 1748 + 37 * i, l, 21, DARK[GREEN][1], False, "start")
box(40, 1966, 1280, 96, GREEN)
text(680, 2008, "Together", 25, DARK[GREEN][0], True)
text(680, 2042, "One look picks the 4 best moves, judging picks the best of those", 21, DARK[GREEN][1])
for i, (c, t) in enumerate([(GRAY, "Input"), (VIOLET, "Shared by both"), (GREEN, "Outputs")]):
    box(40, 1812 + 42 * i, 26, 26, c, 6); text(82, 1833 + 42 * i, t, 21, "#555555", False, "start")
page = f'<!DOCTYPE html><meta charset="utf-8"><style>body{{margin:0;background:#fff}}</style><svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" font-family="Segoe UI">' + "\n".join(o) + "</svg>"
open(sys.argv[1], "w", encoding="utf-8").write(page)
