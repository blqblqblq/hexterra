"""A big network plays itself and saves the games, without learning, as a stock
for the next training. It leaves part of the card to others.

    big/.venv/Scripts/python.exe big/play.py nets/big3/final.pt D:/hexterra/positions/big3/for-training-big4 --helper nets/run3/stopped.net

--sparse 8 gives several times as many games, with fewer positions of each;
--rivals lets other networks join in half of them.

Stops at --positions, or when the file `stop` appears in the folder."""
import argparse
import subprocess
import time
from pathlib import Path

import torch

from train import Layout, Solo, load

COMPACT = ["compact.exe", "/c", "/i", "/q", "/exe:xpress16k"]  # Windows reads these files as before

a = argparse.ArgumentParser()
a.add_argument("net", type=Path)
a.add_argument("folder", type=Path)
a.add_argument("--helper", required=True)
a.add_argument("--exe", type=Path, default=Path(__file__).parent / "big.exe")
a.add_argument("--share", type=float, default=0.5, help="of the card's time")
a.add_argument("--positions", type=float, default=1.5e6, help="the training picks some of every game")
a.add_argument("--openings", type=float, default=0.25)
a.add_argument("--again", type=float, default=0.15)
a.add_argument("--look", type=int, default=3)
a.add_argument("--sparse", type=int, default=1, help="judge and save only one move in so many, play the others after one look")
a.add_argument("--rivals", type=Path, nargs="*", default=[], help="networks with two seats in half of the games")
a.add_argument("--keep", type=int, default=2, help="of the judged positions one in so many")
a.add_argument("--tables", type=int, default=512)
a.add_argument("--chunk", type=int, default=16384, help="positions per file")
a.add_argument("--threads", type=int, default=2)
a.add_argument("--memory", type=float, default=0.4)
o = a.parse_args()
torch.cuda.set_per_process_memory_fraction(o.memory)
exe = str(o.exe.resolve())
layout = Layout(exe)
net = load(o.net, layout)
o.folder.mkdir(parents=True, exist_ok=True)
stop = o.folder / "stop"
stop.unlink(missing_ok=True)
seed = int(time.time()) % 1_000_000
cmd = [exe, "solo", o.folder, "--from", o.helper, "--threads", o.threads, "--tables", o.tables, "--keep", o.keep, "--chunk", o.chunk,
       "--openings", o.openings, "--again", o.again, "--look", o.look, "--look-from", 0, "--sparse", o.sparse, "--rivals", len(o.rivals), "--prefix", f"solo{seed:06}", "--seed", seed]
# Below normal priority, so that the computer stays usable.
p = subprocess.Popen([str(c) for c in cmd], stdin=subprocess.PIPE, stdout=subprocess.PIPE, creationflags=0x4000)
rivals = [load(x, layout) for x in o.rivals]
if missing := [str(p) for p, x in zip(o.rivals, rivals) if not x.shape["chooses"]]:
    p.kill()
    raise SystemExit(f"cannot play after one look: {', '.join(missing)}")
solo = Solo(p, layout, [(x, torch.compile(x.before)) for x in rivals])
whole, before = torch.compile(net), torch.compile(net.before)


def games():
    return sum(int(f.read_text() or 0) for f in o.folder.glob("solo*.games"))


def saved():
    return sum(f.stat().st_size for f in o.folder.glob("solo*.pos")) / layout.record


begin = said = time.time()
print(f"{time.strftime('%F %H:%M')} {saved():.0f} positions to begin with", flush=True)
try:
    while p.poll() is None and not stop.exists():
        t = time.time()
        if not solo.answer(whole, net, before):
            time.sleep(0.002)
            continue
        time.sleep((time.time() - t) * (1 - o.share) / o.share)
        if time.time() - said > 60:
            said = time.time()
            n = saved()
            print(f"{(said - begin) / 60:6.1f} minutes, {solo.done / (said - begin):.0f} answers a second, {n / 1e6:.2f}M positions, {games() / 1e3:.1f}k games", flush=True)
            if n >= o.positions:
                break
finally:
    if p.poll() is None:
        p.kill()
stop.unlink(missing_ok=True)
subprocess.run([*COMPACT, str(o.folder.resolve() / "solo*")], stdout=subprocess.DEVNULL)
print(f"{time.strftime('%F %H:%M')} done, {saved():.0f} positions, {games()} games", flush=True)
