"""Human games from terra.snellman.net, from its monthly summaries to the short
form that `human` (src/bin/human.rs) rebuilds. No names of players.

    big/.venv/Scripts/python.exe big/humans.py D:/hexterra/human/events D:/hexterra/human/games.txt

Kept: 4 players, the 14 factions of the base game, nobody dropped out, and the
usual final scoring. A line `g` per game: month and number, map, order of
passing or not, extra town tiles, bonus card and round tile, the six round
tiles. Then a line `p` per player in their order of the first round: faction,
where they built in rounds 0 to 6, and what they did as round.turn.what=count."""
import gzip
import json
import sys
from collections import Counter
from functools import partial
from multiprocessing import Pool
from pathlib import Path

FACTIONS = "alchemists darklings dwarves engineers halflings cultists nomads fakirs giants chaosmagicians swarmlings mermaids witches auren".split()
CULTS = "FIRE", "WATER", "EARTH", "AIR"
TOWNS = 0, 2, 4, 1, 3, 5, 6, 7  # theirs in our order
ACTIONS = "ACT1 ACT2 ACT3 ACT4 ACT5 ACT6 BON1 BON2 FAV6 ACTA ACTC ACTE ACTG ACTN ACTS ACTW".split()
CODES = {f"action:{a}": k for k, a in enumerate(ACTIONS)}
CODES |= {"build:D": 16, "upgrade:TP": 17, "upgrade:TE": 18, "upgrade:SH": 19, "upgrade:SA": 20, "advance:ship": 21, "advance:dig": 22}
CODES |= {f"send:{c}": 23 + k for k, c in enumerate(CULTS)}
CODES |= {f"pass:BON{k + 1}": 27 + k for k in range(10)}
CODES |= {f"favor:FAV{k + 1}": 37 + k for k in range(12)}
CODES |= {f"town:TW{k + 1}": 49 + t for k, t in enumerate(TOWNS)}
CODES |= {"mermaid:connect": 57, "bridge": 58}
CODES |= {"burn": 60, "dig": 61, "leech:count": 62, "leech:pw": 63, "decline:count": 64, "vp": 65}
MAPS = {}  # filled in as they come by; `human` finds out which is which


def lines(g, name):
    glob, e = g["events"].get("global", {}), g["events"]
    seats = [f["faction"] for f in g["factions"]]
    if g["player_count"] != 4 or len(seats) != 4:
        return "players"
    if not set(seats) <= set(FACTIONS) or len(set(seats)) < 4:
        return "factions"
    if "drop-faction" in glob or any("drop" in e["faction"].get(f, {}) for f in seats):
        return "dropped"
    if any(k.startswith("scoring-") for k in glob) or "option-fire-and-ice-final-scoring" in glob:
        return "final scoring"
    tiles = [0] * 6
    for k in range(1, 10):
        for r in glob.get(f"SCORE{k}", {}).get("round", {}):
            if r != "all":
                tiles[int(r) - 1] = k
    if not all(tiles):
        return "round tiles"
    order = {}
    for f in seats:
        for k in range(1, 5):
            if "1" in e["faction"].get(f, {}).get(f"order:{k}", {}).get("round", {}):
                order[k] = f
    if sorted(order) != [1, 2, 3, 4]:
        return "order"
    on = lambda x: int(f"option-{x}" in glob)
    out = [f"g {name} {MAPS.setdefault(g.get('base_map') or 'original', len(MAPS))} {on('variable-turn-order')} {on('mini-expansion-1')} "
           f"{on('shipping-bonus')} {on('temple-scoring-tile')} " + " ".join(str(k - 1) for k in tiles)]
    for k in range(1, 5):
        f = order[k]
        built = e.get("location", {}).get(f, {}).get("round", {})
        if not built.get("0"):
            return "no places"
        what = []
        for name, x in e["faction"][f].items():
            if name in CODES:
                what += [(int(r), int(t), CODES[name], n) for r, turns in x["turn"].items() for t, n in turns.items()]
        out.append(f"p {FACTIONS.index(f)} " + "/".join(",".join(built.get(str(r), [])) for r in range(7)) + " "
                   + " ".join(f"{r}.{t}.{c}={n}" for r, t, c, n in sorted(what)))
    return out


def month(file, every):
    count, text = Counter(), []
    for k, g in enumerate(json.load(gzip.open(file))):
        if k % every:
            continue
        out = lines(g, f"{file.name[:7]}:{k}")
        count[out if isinstance(out, str) else "kept"] += 1
        if not isinstance(out, str):
            text += out
    return count, text


def main():
    folder, target = map(Path, sys.argv[1:3])
    every = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    count, files = Counter(), sorted(folder.glob("20*.json.gz"))
    with Pool(5) as pool, open(target, "w", encoding="utf-8", newline="\n") as f:
        for some, text in pool.imap(partial(month, every=every), files):
            count += some
            f.writelines(x + "\n" for x in text)
    print(dict(count))


if __name__ == "__main__":
    main()
