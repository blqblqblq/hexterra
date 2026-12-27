"""Lets a big network play a match on instinct alone.

    big/.venv/Scripts/python.exe big/match.py nets/big1/final.pt nets/run2/final.net --helper nets/run3/stopped.net
"""
import argparse
from pathlib import Path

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
o = a.parse_args()
exe = str((Path(__file__).parent / "big.exe").resolve())
layout = Layout(exe)
rival = load(o.rival, layout) if o.rival.endswith(".pt") else o.rival
r = play(load(o.net, layout), layout, exe, rival, o.helper, o.setups, o.top, o.seed, o.threads, own=o.own)
print(f"{o.net} against {o.rival}, choosing from {f'its own {o.own}' if o.own else o.top or 'all'}: {r['games']} games")
print(f"  wins {told(r)} (50% is even)")
