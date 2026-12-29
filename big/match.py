"""Lets a big network play a match on instinct alone.

    big/.venv/Scripts/python.exe big/match.py nets/big1/final.pt nets/run2/final.net --helper nets/run3/stopped.net
"""
import argparse
from pathlib import Path

import torch

from train import Layout, load, play, told

a = argparse.ArgumentParser()
a.add_argument("net", type=Path)
a.add_argument("rival", help="a bot, or another big network (.pt)")
a.add_argument("--helper", required=True, help="small network that makes the shortlist")
a.add_argument("--top", type=int, default=8, help="options on that list; 0 for all")
a.add_argument("--own", type=int, default=0, help="its own shortlist in one look instead, this long; 1 is that look alone")
a.add_argument("--setups", type=int, default=300)
a.add_argument("--seed", type=int, default=31)
a.add_argument("--threads", type=int, default=8)
a.add_argument("--exe", type=Path, default=Path(__file__).parent / "big.exe")
a.add_argument("--clockwise", action="store_true", help="the old turn order")
a.add_argument("--extra-tiles", action="store_true", help="with the extra town tiles, bonus card and round tile")
a.add_argument("--landscapes", action="store_true", help="with the special landscapes")
a.add_argument("--map", help="another map than the original, by name")
a.add_argument("--boards", type=Path, help="on random boards from this file that never came up in practice, another one for every setup")
o = a.parse_args()
exe = str(o.exe.resolve())
layout, more = Layout(exe), []


def takes_maps(path):
    return bool(torch.load(path, map_location="cpu", weights_only=True)["shape"].get("maps"))


def ready(path):
    """A network for this match. One that knows its map by heart is adapted to
    another one, without learning."""
    if takes_maps(path):
        return load(path, layout)
    if o.boards:
        raise SystemExit(f"{path} can only play on one map at a time")
    base = Layout(exe)
    return load(path, base).moved(base, layout).eval()


if o.map or o.boards or any(takes_maps(p) for p in (o.net, o.rival) if str(p).endswith(".pt")):
    layout = Layout(exe, o.map, wide=True, boards=o.boards)
    more = ["--wide"] + ["--map", o.map] * bool(o.map) + ["--boards", o.boards] * bool(o.boards)
rival = ready(o.rival) if o.rival.endswith(".pt") else o.rival
r = play(ready(o.net), layout, exe, rival, o.helper, o.setups, o.top, o.seed, o.threads, own=o.own, more=more + ["--clockwise"] * o.clockwise + ["--extra-tiles"] * o.extra_tiles + ["--landscapes"] * o.landscapes)
print(f"{o.net} against {o.rival}, choosing from {f'its own {o.own}' if o.own else o.top or 'all'}: {r['games']} games")
print(f"  wins {told(r)} (50% is even)")
