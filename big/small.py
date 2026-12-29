"""Teaches a small transformer what a big one would do, in positions of very
many different games: of the small networks, and of its own. It is meant to be
the teacher of the next big network, so it must be good after one look.

    big/.venv/Scripts/python.exe big/small.py nets/big4/final.pt nets/small1 --dim 128 --layers 4 --heads 4 \\
        --players nets/run3/stopped.net,nets/run2/final.net --hours 6

Saves every report in `latest.pt`. A file `pause` in the folder makes it save
and stop; the same command goes on from there."""
import argparse
import math
import subprocess
import sys
import threading
import time
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
from model import GROW, OUTLOOK, SCALE, BigNet, Layout
from train import Pool, Solo, amp, choice, decisions, errors, load, missed, note, optimizers, play, save, split, told


@torch.inference_mode()
def off(net, layout, held):
    """The squared error in points on positions kept apart."""
    e = 0
    for r in held.split(4096):
        x, t = split(layout, r)
        with amp():
            out = net(x)
        e += errors(out, t)[1].item() * len(r)
    return e / len(held)


def feed(pool, repeat):
    """Reads whole files in random order, just fast enough that everything is
    learned about `repeat` times. Each has a bit of thousands of games."""
    files, given = pool.files(), 0
    while True:
        for k in np.random.permutation(len(files)):
            while len(pool.ready) > 8 or given > pool.size and given - pool.size > pool.lessons / repeat:
                time.sleep(0.05)
            x = np.fromfile(files[k], np.uint8).reshape(-1, pool.record)
            pool.add(x)
            given += len(x)


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("big", type=Path, help="the network to copy")
    a.add_argument("out", type=Path)
    a.add_argument("--weights", type=Path, help="begin with those of this small network instead of with nothing")
    a.add_argument("--players", required=True, help="small networks that play the first kind of games, with commas")
    a.add_argument("--helped", type=Path, default=Path("D:/hexterra/positions/teacher-run3/for-training-small1"))
    a.add_argument("--own", type=Path, default=Path("D:/hexterra/positions/small1/for-training-small1"))
    a.add_argument("--exe", type=Path, default=Path(__file__).parent / "big.exe")
    a.add_argument("--dim", type=int, default=128)
    a.add_argument("--layers", type=int, default=4)
    a.add_argument("--heads", type=int, default=4)
    a.add_argument("--hours", type=float, default=6)
    a.add_argument("--rate", type=float, default=2e-3)
    a.add_argument("--batch", type=int, default=1024, help="of positions, and as many decisions")
    a.add_argument("--repeat", type=float, default=4, help="learn every judged decision about so many times; the rest of the time is for judging")
    a.add_argument("--start", type=int, default=200_000, help="decisions to begin with")
    a.add_argument("--pool", type=int, default=1_000_000)
    a.add_argument("--choose-weight", type=float, default=0.2)
    a.add_argument("--own-share", type=float, default=0.4, help="its own games among what it learns")
    a.add_argument("--own-from", type=float, default=0.15, help="after this part of the time")
    a.add_argument("--tables", type=int, default=2048)
    a.add_argument("--own-tables", type=int, default=6144)
    a.add_argument("--asks", default="50,12", help="one decision in so many is asked about, for either kind")
    a.add_argument("--full", action="store_true", help="copy what the big one thinks of the positions after the options, not its one look at them")
    a.add_argument("--threads", type=int, default=9, help="of each program")
    a.add_argument("--programs", type=int, default=3, help="that play games, so that some play while others wait for answers")
    a.add_argument("--stock", action="store_true", help="learn only from what the folders hold already; nothing is played or judged")
    a.add_argument("--copies", type=float, default=30, help="minutes between copies to look back at")
    a.add_argument("--rivals", nargs="*", default=["nets/run3/stopped.net", "nets/run2/final.net"])
    a.add_argument("--report", type=float, default=10, help="minutes")
    a.add_argument("--setups", type=int, default=100)
    o = a.parse_args()
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.cuda.set_per_process_memory_fraction(0.9)
    o.out.mkdir(parents=True, exist_ok=True)
    exe = str(o.exe.resolve())
    layout = Layout(exe)
    big = load(o.big, layout)
    latest, pause = o.out / "latest.pt", o.out / "pause"
    d = torch.load(latest, map_location="cuda", weights_only=True) if latest.exists() else None
    net = BigNet(layout, o.dim, o.layers, o.heads, outlook=OUTLOOK, answers=5, chooses=True, order=True).cuda()
    if d:
        net.load_state_dict(d["raw"])
    elif o.weights:
        net.load_state_dict(load(o.weights, layout).state_dict())
    else:
        net.scale.copy_(big.scale)
    average = BigNet(layout, **net.shape).cuda().requires_grad_(False).eval()
    average.load_state_dict(d["net"] if d else net.state_dict())
    opts = optimizers(net, "muon", o.rate, 0.01)
    step, spent = (d["step"], d["spent"]) if d else (0, 0.0)
    for x, s in zip(opts, d["opts"] if d else []):
        x.load_state_dict(s)
    seed = int(time.time()) % 1_000_000
    for f in (o.helped, o.own):
        f.mkdir(parents=True, exist_ok=True)
        note(f, f"{time.strftime('%F')}: training of `{o.out.as_posix()}`, judged by `{o.big.as_posix()}`")
    prefix = f"copy{seed:06}"
    cmd = [exe, "imitate", o.helped, o.own, "--from", o.players, "--tables", o.tables // o.programs, "--own", o.own_tables // o.programs,
           "--own-from", max(0, 60 * o.hours * o.own_from - spent / 60), "--every", o.asks, "--openings", 0.1,
           "--chunk", 8192, "--threads", o.threads] + ["--full"] * o.full
    programs = [subprocess.Popen([str(c) for c in cmd + ["--prefix", f"{prefix}-{k}", "--seed", seed * 10 + k]], stdin=subprocess.PIPE,
                                 stdout=subprocess.PIPE, stderr=open(o.out / "games.log", "a"), creationflags=0x4000) for k in range(0 if o.stock else o.programs)]
    whole, before = torch.compile(big), torch.compile(big.before)
    own_look = (average, torch.compile(average.before))
    solos = [Solo(p, layout, [own_look]) for p in programs]
    for x in solos:
        x.looks = 1024
    # What the two kinds of games gave: positions and decisions. Files from
    # before a pause are read again as far as they fit.
    pools = [[Pool(layout, f, "copy", o.pool, 20_000, kind) for kind in ("pos", "look")] for f in (o.helped, o.own)]
    if o.stock:
        for pool in sum(pools, []):
            pool.seen.clear()
            pool.lessons = step * o.batch
            threading.Thread(target=feed, args=(pool, o.repeat), daemon=True).start()
    else:
        for pool in sum(pools, []):
            threading.Thread(target=pool.watch, daemon=True).start()
    learn, compare = torch.compile(net), torch.compile(net.before)
    print(f"{time.strftime('%F %H:%M')} {sum(x.numel() for x in net.parameters()) / 1e6:.2f} million weights", flush=True)
    print("minutes  learned  games  decisions of others, own | error while learning: points, choice | kept apart, others then own: "
          "points; points lost in one look: first, best of four | one look against each rival", flush=True)
    start = said = time.time() - spent
    said = time.time()
    copied = time.time()
    busy, first = [0.0, 0.0], step  # seconds of judging and of learning
    sums, count = torch.zeros(2, device="cuda"), 0

    def report():
        n = sum(int(f.read_text() or 0) for f in o.helped.glob("copy*.games"))
        text = f"{(time.time() - start) / 60:7.1f} {step * o.batch / 1e6:7.1f}M {n / 1e6:6.2f}M {pools[0][1].total / 1e6:6.2f}M {pools[1][1].total / 1e6:6.2f}M"
        text += f" | {sums[0].item() / max(count, 1):6.2f} {sums[1].item() / max(count, 1):.3f}"
        text += f" | judging {busy[0] / max(sum(busy), 1):.0%} of the time"
        for pos, looks in pools:
            if pos.held and sum(map(len, pos.held)) and looks.held and sum(map(len, looks.held)):
                e = missed(average, layout, torch.cat(looks.held))
                text += f" | {off(average, layout, torch.cat(pos.held)):6.2f}; {e[0]:.2f} {e[1]:.2f}"
        for rival in o.rivals:
            text += f" | {told(play(average, layout, exe, rival, o.rivals[0], o.setups, own=1, threads=o.threads))}"
        print(text, flush=True)

    def checkpoint():
        save(latest, average, raw=net.state_dict(), step=step, spent=time.time() - start, opts=[x.state_dict() for x in opts])

    try:
        while True:
            for pool in sum(pools, []):
                pool.take()
            if any(p.poll() is not None for p in programs):
                sys.exit("the games stopped, see games.log")
            ready = min(p.fill for p in sum(pools, []) if p is not None) >= min(o.pool, o.start) if o.stock else pools[0][1].fill >= o.start
            t = time.time()
            enough = not o.stock and (step - first) * o.batch >= o.repeat * (pools[0][1].total + pools[1][1].total)
            if not ready or enough:
                if any([x.answer(whole, big, before) for x in solos]):
                    torch.cuda.synchronize()
                    busy[0] += time.time() - t
                    if not ready:
                        start = said = time.time() - spent
                        said = time.time()
                    continue
                if not ready:
                    time.sleep(0.001)
                    continue
            part = (time.time() - start) / 3600 / o.hours
            if part >= 1:
                break
            pace = min(1, (step + 1) / 1000) * (0.01 + 0.99 * 0.5 * (1 + math.cos(math.pi * min(part, 1))))
            for x in opts:
                for g in x.param_groups:
                    g["lr"] = g["top"] * pace
            for _ in range(4):
                n = int(o.batch * o.own_share * min(1, min(a.fill for a in pools[1]) / 200_000))
                some = [torch.cat([a.batch(o.batch - n), b.batch(n)]) if n else a.batch(o.batch) for a, b in zip(*pools)]
                x, t2 = split(layout, some[0])
                with amp():
                    out = learn(x)
                loss, e = errors(out, t2)
                loss.backward()
                x, options, worth = decisions(layout, some[1])
                with amp():
                    scores = net.chooser(compare(x), net.lands, options)
                c = choice(scores, worth)
                (o.choose_weight * c).backward()
                torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
                for x in opts:
                    x.step()
                    x.zero_grad(set_to_none=True)
                step += 1
                for part, m in zip(pools, (o.batch - n, n)):
                    for pool in part:
                        pool.lessons = getattr(pool, "lessons", 0) + m
                sums += torch.stack([e.detach(), c.detach()])
                count += 1
                with torch.no_grad():
                    keep = min(0.999, (step + 1) / (step + 10))
                    torch._foreach_lerp_(list(average.parameters()), list(net.parameters()), 1 - keep)
            if not math.isfinite(sums[0].item()):  # waits for the card, too
                sys.exit("the error is no longer a number")
            busy[1] += time.time() - t
            if time.time() - said > 60 * o.report or pause.exists():
                report()
                checkpoint()
                sums.zero_()
                count, said = 0, time.time()
                if time.time() - copied > 60 * o.copies:
                    save(o.out / f"at-{(time.time() - start) / 60:03.0f}.pt", average)
                    copied = time.time()
                if pause.exists():
                    pause.unlink()
                    print(f"{time.strftime('%F %H:%M')} paused", flush=True)
                    return
        report()
        checkpoint()
        save(o.out / "final.pt", average)
        print(f"{time.strftime('%F %H:%M')} done", flush=True)
    finally:
        for p in programs:
            p.kill()


if __name__ == "__main__":
    main()
