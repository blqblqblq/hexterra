"""Matches with several big networks at a table, up to four different ones.

    big/.venv/Scripts/python.exe big/party.py A.pt B.pt,look=4 C.pt,look=4,strong=10 --setups 300

After the name of a network: `look`, the length of its own shortlist (1, the
usual, plays what looks best at once), and what it is after when it judges
those (`Taste` in `src/ai/taste.rs`). Prints per network its share of the wins
(25% is even), points and place, and how often it ends before each other one
(50% is even). `--auction`: everyone starts with the points that an auction gives,
by what these networks think of the seats. `--save FILE` keeps how every game ended."""
import argparse
import json
import math
import subprocess
from pathlib import Path

import torch

from model import GROW, SCALE, SIZE, SIZES, WIN, Layout
from train import LOOK, amp, load, look, scored

WHO = 26
FACTIONS = ("Alchemists Darklings Dwarves Engineers Halflings Cultists Nomads Fakirs Giants Chaos-Magicians Swarmlings Mermaids "
            "Witches Auren").split()  # numbers as in src/data.rs


def mean(per_setup):
    """The mean over setups of (sum, count), and its standard error."""
    s = sum(a for a, _ in per_setup.values())
    n = sum(b for _, b in per_setup.values())
    if not n:
        return None
    m = s / n
    e = math.sqrt(sum((a - m * b) ** 2 for a, b in per_setup.values())) / n
    return m, e


class Table:
    def __init__(self):
        self.all = {}

    def add(self, key, setup, value):
        a, b = self.all.setdefault(key, {}).get(setup, (0.0, 0))
        self.all[key][setup] = (a + value, b + 1)

    def __call__(self, *key):
        return mean(self.all.get(key, {}))


@torch.inference_mode()
def party(nets, guests, layout, exe, setups=300, seed=1, threads=8, tables=512, more=()):
    """`nets` in the order of `guests`, texts such as "4,strong=10"."""
    cmd = [exe, "party", "--from", "none", "--setups", setups, "--seed", seed, "--threads", threads, "--tables", tables]
    for g in guests:
        cmd += ["--guest", g]
    p = subprocess.Popen([str(c) for c in [*cmd, *more]], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    while True:
        head = p.stdout.read(4)
        if len(head) < 4:
            raise RuntimeError("the match program stopped")
        n = int.from_bytes(head, "little")
        if n == 0:
            result = json.loads(p.stdout.readline())
            p.wait()
            return result
        net, n = nets[n >> WHO & 15], n & ~(15 << WHO)
        if n & LOOK:
            x, counts, options = (y.cuda() for y in look(p.stdout.read, n - LOOK, layout))
            out = scored(net, net.before, x, counts, options)
        else:
            x = torch.frombuffer(bytearray(p.stdout.read(n * layout.input)), dtype=torch.uint8).view(n, -1).cuda()
            out = []
            for part in x.split(512):
                with amp():
                    y = net(part)
                out.append(torch.cat([y[..., GROW] * SCALE, y[..., WIN].softmax(1), y[..., SIZE] * SIZES], 1))
            out = torch.cat(out).float()
        p.stdin.write(out.cpu().numpy().tobytes())
        p.stdin.flush()


def tables(names, games):
    """What came out, as text."""
    t, n = Table(), len(names)
    for setup, who, _, points, towns, area, *_ in games:
        top = max(points)
        shares = [(x == top) / points.count(top) for x in points]
        for i, a in enumerate(who):
            others = [x for k, x in enumerate(points) if k != i]
            t.add(("wins", a), setup, shares[i])
            t.add(("points", a), setup, points[i])
            t.add(("place", a), setup, 1 + sum(x > points[i] for x in others) + 0.5 * others.count(points[i]))
            t.add(("towns", a), setup, towns[i])
            t.add(("area", a), setup, area[i])
            for k, b in enumerate(who):
                if a != b:
                    t.add(("before", a, b), setup, (points[i] > points[k]) + 0.5 * (points[i] == points[k]))
    wide = max(map(len, names)) + 2
    show = lambda r, f: f.format(*r) if r else ""
    lines = [f"{len(games)} games", f"{'':{wide}}{'wins':>14}{'points':>9}{'place':>7}{'towns':>7}{'area':>6}"]
    percent = lambda r: f"{100 * r[0]:.1f}% ±{100 * r[1]:.1f}" if r else "-"
    for a, name in enumerate(names):
        lines.append(f"{name:{wide}}{percent(t('wins', a)):>14}{t('points', a)[0]:9.1f}{t('place', a)[0]:7.2f}{t('towns', a)[0]:7.2f}{t('area', a)[0]:6.1f}")
    if n > 1:
        lines += ["", "ends before (row before column)", " " * wide + "".join(f"{chr(65 + k):>14}" for k in range(n))]
        for a, name in enumerate(names):
            lines.append(f"{chr(65 + a)} {name:{wide - 2}}" + "".join(f"{percent(t('before', a, b)):>14}" for b in range(n)))
    return "\n".join(lines)


def factions(games):
    """How well every faction does, best first."""
    t = Table()
    for setup, _, which, points, towns, area, starts, *_ in games:
        for i, f in enumerate(which):
            t.add(("lead", f), setup, points[i] - (sum(points) - points[i]) / 3)
            t.add(("points", f), setup, points[i])
            t.add(("starts", f), setup, starts[i])
            t.add(("wins", f), setup, (points[i] == max(points)) / points.count(max(points)))
    order = sorted((f for f in range(14) if t("lead", f)), key=lambda f: -t("lead", f)[0])
    return "\n".join(f"{FACTIONS[f]:16} lead {t('lead', f)[0]:+6.1f} ±{t('lead', f)[1]:.1f}  points {t('points', f)[0]:6.1f}  began with {t('starts', f)[0]:4.1f}  wins {100 * t('wins', f)[0]:5.1f}% ±{100 * t('wins', f)[1]:.1f}"
                     for f in order)


def strongholds(names, games):
    """How often every network builds the stronghold of a faction in round 1, and ever."""
    t = Table()
    for setup, who, which, *_, rounds in games:
        for a, f, r in zip(who, which, rounds):
            t.add(("first", a, f), setup, r == 1)
            t.add(("ever", a, f), setup, r > 0)
    show = lambda a, f: f"{100 * t('first', a, f)[0]:5.0f}%{100 * t('ever', a, f)[0]:5.0f}%" if t("first", a, f) else "          -"
    lines = ["stronghold in round 1, and in the whole game", " " * 16 + "".join(f"{x[:13]:>14}" for x in names)]
    return "\n".join(lines + [f"{FACTIONS[f]:16}" + "".join(f"{show(a, f):>14}" for a in range(len(names))) for f in range(14)])


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("nets", nargs="+")
    a.add_argument("--setups", type=int, default=300, help="four games each")
    a.add_argument("--seed", type=int, default=31)
    a.add_argument("--threads", type=int, default=8)
    a.add_argument("--exe", type=Path, default=Path(__file__).parent / "big-styles.exe")
    a.add_argument("--clockwise", action="store_true")
    a.add_argument("--extra-tiles", action="store_true")
    a.add_argument("--landscapes", action="store_true")
    a.add_argument("--auction", action="store_true")
    a.add_argument("--map")
    a.add_argument("--boards", type=Path)
    a.add_argument("--save", type=Path)
    a.add_argument("--factions", action="store_true", help="also how well every faction does")
    a.add_argument("--strongholds", action="store_true", help="also how often everyone builds their stronghold in round 1")
    o = a.parse_args()
    exe = str(o.exe.resolve())
    layout, base = Layout(exe, o.map, wide=True, boards=o.boards), Layout(exe)
    nets, guests, names, loaded = [], [], [], {}
    for text in o.nets:
        path, *rest = text.split(",")
        length = [x[5:] for x in rest if x.startswith("look=")] or ["1"]
        taste = [x for x in rest if not x.startswith("look=")]
        guests.append(",".join([length[0], *taste]))
        if path not in loaded:
            if torch.load(path, map_location="cpu", weights_only=True)["shape"].get("maps"):
                loaded[path] = load(path, layout)
            elif o.boards:
                raise SystemExit(f"{path} can only play on one map at a time")
            else:
                loaded[path] = load(path, base).moved(base, layout).eval()
        nets.append(loaded[path])
        name = Path(path).parent.name if Path(path).stem == "final" else Path(path).stem
        names.append(" ".join([name, *([f"own {length[0]}"] if length[0] != "1" else []), *taste]))
    more = ["--wide"]
    more += ["--map", o.map] * bool(o.map) + ["--boards", o.boards] * bool(o.boards) + ["--auction"] * o.auction
    more += ["--clockwise"] * o.clockwise + ["--extra-tiles"] * o.extra_tiles + ["--landscapes"] * o.landscapes
    games = party(nets, guests, layout, exe, o.setups, o.seed, o.threads, more=more)
    if o.save:
        o.save.write_text(json.dumps(dict(names=names, games=games)))
    print(tables(names, games), flush=True)
    if o.factions:
        print("\n" + factions(games), flush=True)
    if o.strongholds:
        print("\n" + strongholds(names, games), flush=True)


if __name__ == "__main__":
    main()
