"""A big network plays itself and saves the games, without learning, as a stock
for the next training. It leaves part of the card to others.

    big/.venv/Scripts/python.exe big/play.py nets/big3/final.pt D:/hexterra/positions/big3/for-training-big4 --helper nets/run3/stopped.net

--sparse 8 gives several times as many games, with fewer positions of each;
--rivals lets other networks join in half of them.

With --player a small, fast network plays instead, and the big one judges one
move in --sparse of it; --rivals and --guests then join a fifth of the games:

    big/.venv/Scripts/python.exe big/play.py nets/big4/final.pt D:/hexterra/positions/small1/for-training-big5 \\
        --helper nets/run3/stopped.net --player nets/small1/final.pt --sparse 40 --keep 1 --again 0 --programs 3 --threads 4 \\
        --tables 12288 --rivals nets/big3/final.pt --guests nets/run3/stopped.net,nets/run2/final.net --share 1 --memory 0.9

A network that takes the map as input plays on all maps with --boards, with --mix
for the extra tiles and landscapes, as in `live.py`; --quick lets it play most
moves after one look, all at once:

    big/.venv/Scripts/python.exe big/play.py nets/small-maps/final.pt D:/hexterra/positions/small-maps/for-training-big6 \\
        --helper nets/run3/stopped.net --exe big/big-maps.exe --boards D:/hexterra/boards/random-1.bin --mix --tries 0.3 --trace 0.99 \\
        --quick --look 4 --sparse 100 --keep 1 --again 0 --openings 0.1 --programs 3 --threads 3 --tables 12288 --share 1

With --lessons that player learns from it later, with `lessons.py`: of one position
in --sparse the big one says what it thinks of it now and after the best move
(`run-small3-games.sh`).

Stops at --positions, or when the file `stop` appears in the folder."""
import argparse
import subprocess
import time
from pathlib import Path

import torch

from train import Layout, Scorer, Solo, load

COMPACT = ["compact.exe", "/c", "/i", "/q", "/exe:xpress16k"]  # Windows reads these files as before

a = argparse.ArgumentParser()
a.add_argument("net", type=Path)
a.add_argument("folder", type=Path)
a.add_argument("--helper", required=True)
a.add_argument("--exe", type=Path, default=Path(__file__).parent / "big.exe")
a.add_argument("--share", type=float, default=0.5, help="of the card's time")
a.add_argument("--positions", type=float, default=1.5e6, help="the training picks some of every game")
a.add_argument("--openings", type=float, default=0.25)
a.add_argument("--digs", type=float, default=0, help="with --lessons: share of the games in which someone must upgrade digging")
a.add_argument("--again", type=float, default=0.15)
a.add_argument("--look", type=int, default=3)
a.add_argument("--sparse", type=int, default=1, help="judge and save only one move in so many, play the others after one look")
a.add_argument("--rivals", type=Path, nargs="*", default=[], help="networks with two seats in half of the games")
a.add_argument("--player", type=Path, help="plays, so that the big network only judges")
a.add_argument("--guests", default="", help="small networks that join, with --player")
a.add_argument("--programs", type=int, default=1, help="that share the tables, so that some play while others wait")
a.add_argument("--games", type=float, default=1e12, help="stops after so many")
a.add_argument("--keep", type=int, default=2, help="of the judged positions one in so many")
a.add_argument("--tables", type=int, default=512)
a.add_argument("--batch", type=int, default=512, help="positions at once when comparing options")
a.add_argument("--few", type=int, default=192, help="the same for the big networks with --player")
a.add_argument("--chunk", type=int, default=16384, help="positions per file")
a.add_argument("--threads", type=int, default=2)
a.add_argument("--memory", type=float, default=0.4)
a.add_argument("--boards", type=Path, help="play on all maps, on these random ones too")
a.add_argument("--random", type=float, default=0.2, help="share of the games on those")
a.add_argument("--mix", action="store_true", help="games with and without the extra tiles, landscapes and the old turn order")
a.add_argument("--tries", type=float, default=0, help="share of those with something new in which a player must try that")
a.add_argument("--trace", type=float, help="what is left of the real result after each move")
a.add_argument("--quick", action="store_true", help="choose in one look with a `Scorer`, for a network that plays alone")
a.add_argument("--human", type=Path, help="games of people, made by `human`: every game begins from a moment in one of those")
a.add_argument("--from-human", type=float, default=1, help="share of the games that do")
a.add_argument("--lessons", action="store_true", help="with --player: save what the net thinks of positions now and after the best move")
a.add_argument("--starts", type=float, default=0, help="share of the games in which players start with the points that an auction gives, by what this network thinks of the seats, instead of 20 each")
a.add_argument("--taste", default="", help="what everyone plays for, see `Taste` in src/ai/taste.rs")
a.add_argument("--clockwise", action="store_true", help="the old turn order")
o = a.parse_args()
torch.cuda.set_per_process_memory_fraction(o.memory)
exe = str(o.exe.resolve())
layout = Layout(exe, wide=bool(o.boards), boards=o.boards)
net = load(o.net, layout)
o.folder.mkdir(parents=True, exist_ok=True)
stop = o.folder / "stop"
stop.unlink(missing_ok=True)
seed = int(time.time()) % 1_000_000
if o.player:
    o.rivals.insert(0, o.player)
cmd = [exe, "solo", o.folder, "--from", o.helper, "--threads", o.threads, "--tables", o.tables // o.programs, "--keep", o.keep, "--chunk", o.chunk,
       "--openings", o.openings, "--again", o.again, "--look", o.look, "--look-from", 0, "--sparse", o.sparse, "--rivals", len(o.rivals)] + ["--guests", o.guests] * bool(o.player) + ["--clockwise"] * o.clockwise
if o.mix:
    cmd += ["--mix", "--tries", o.tries]
if o.trace:
    cmd += ["--trace", o.trace]
if o.human:
    cmd += ["--human", o.human, "--from-human", o.from_human]
if o.lessons:
    cmd += ["--lessons"] + ["--digs", o.digs] * (o.digs > 0)
if o.starts:
    cmd += ["--starts", o.starts]
if o.taste:
    cmd += ["--taste", o.taste]
if o.boards:
    cmd += ["--wide", "--boards", o.boards, "--random", o.random]
# Below normal priority, so that the computer stays usable.
programs = [subprocess.Popen([str(c) for c in cmd + ["--prefix", f"solo{seed:06}-{k}", "--seed", seed * 10 + k]],
                             stdin=subprocess.PIPE, stdout=subprocess.PIPE, creationflags=0x4000) for k in range(o.programs)]
rivals = [load(x, layout) for x in o.rivals]
if missing := [str(p) for p, x in zip(o.rivals, rivals) if not x.shape["chooses"]]:
    [p.kill() for p in programs]
    raise SystemExit(f"cannot play after one look: {', '.join(missing)}")
rivals = [(x, torch.compile(x.before)) for x in rivals]
if o.player:
    player = Scorer(rivals[0][0], o.batch)
solos = [Solo(p, layout, rivals) for p in programs]
for x in solos:
    x.looks = o.batch
    if o.player:  # little is judged at a time, and filling up costs as much as the real thing
        x.few, x.size, x.fast = o.few, 512 if net.shape.get("maps") else 1024, {1: player}
if o.quick:
    quick = Scorer(net, o.batch)
    for x in solos:
        x.fast = {0: quick}
whole, before = torch.compile(net), torch.compile(net.before)


def games():
    return sum(int(f.read_text() or 0) for f in o.folder.glob("solo*.games"))


def spent(k):
    return f"{sum(x.spent[k] for x in solos) / (time.time() - begin):.0%}"


def saved():
    kind, size = (".les", layout.lesson) if o.lessons else (".pos", layout.record)
    return sum(f.stat().st_size for f in o.folder.glob("solo*" + kind)) / size


begin = said = time.time()
print(f"{time.strftime('%F %H:%M')} {saved():.0f} positions to begin with", flush=True)
try:
    while all(p.poll() is None for p in programs) and not stop.exists():
        t = time.time()
        if not any([x.answer(whole, net, before) for x in solos]):
            time.sleep(0.002)
            continue
        time.sleep((time.time() - t) * (1 - o.share) / o.share)
        if time.time() - said > 30:
            said = time.time()
            n = saved()
            print(f"{(said - begin) / 60:6.1f} minutes, {sum(x.done for x in solos) / (said - begin):.0f} answers a second, {n / 1e6:.2f}M positions, {games() / 1e3:.1f}k games; time: playing {spent(2)}, judging and guests {spent(0)}, values {spent(1)}", flush=True)
            if n >= o.positions or games() >= o.games:
                break
finally:
    for p in programs:
        if p.poll() is None:
            p.kill()
stop.unlink(missing_ok=True)
subprocess.run([*COMPACT, str(o.folder.resolve() / "solo*")], stdout=subprocess.DEVNULL)
print(f"{time.strftime('%F %H:%M')} done, {saved():.0f} positions, {games()} games", flush=True)
