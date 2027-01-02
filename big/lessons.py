"""Teaches a small network with what a big one thinks of positions in the small
one's own games, from a stock that `play.py --lessons` made. What it learns for
a position is a mix of three things:

    now     what the big network thinks of that position
    later   what it thinks after the best move from there
    real    how the game ended, only where everyone played well from there on

    big/.venv/Scripts/python.exe big/lessons.py nets/small-maps/final.pt nets/small3 --stock FOLDER --mix 1,1,0 --hours 1

Options in one look are worth what the big one thinks of the positions after
them. A file `pause` in the folder makes it save and stop; the same command goes
on from there."""
import argparse
import math
import sys
import threading
import time
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
from live import compare as explains
from model import GROW, SCALE, BigNet, Layout
from small import feed
from train import Pool, amp, choice, decisions, errors, load, missed, note, optimizers, play, save, split, told

NEWS = 31  # as in big.rs


def mixed(t, flags, mix):
    """The targets of `errors`, for this mix of now, later and real."""
    t = t.float()
    now, later, real = t[:, 22:27], t[:, 27:32], torch.cat([t[:, :1], t[:, 2:6]], 1)
    share = torch.tensor(mix, device=t.device).expand(len(t), 3).clone()
    share[:, 2] *= flags & 4 > 0
    # Without a real result that says something, only the others.
    share[:, 0] += share.sum(1) == 0
    share = share / share.sum(1, keepdim=True)
    want = (torch.stack([now, later, real], 1) * share[..., None]).sum(1)
    out = t.clone()
    out[:, 0], out[:, 1], out[:, 2:6] = want[:, 0], want[:, 1:4].mean(1), want[:, 1:]
    return out


@torch.inference_mode()
def hopes(nets, layout, held):
    """In rounds 0 and 1 of well-played games kept apart: how many points per
    player each network expects too many, and the big one now and later."""
    x, t = split(layout, held)
    at = layout.input - 4 - layout.towns - NEWS - 8 - 88
    some = (x[:, at : at + 7].argmax(1) <= 1) & (held[:, layout.input] & 4 > 0)
    x, t = x[some], t[some].float() / 64
    real = torch.cat([t[:, :1], t[:, 2:5]], 1)
    out = []
    for net in nets:
        all = []
        for part in x.split(1024):
            with amp():
                all.append(net(part)[..., GROW] * SCALE)
        out.append(torch.cat(all).float())
    return " ".join(f"{(guess - real).mean().item():+.1f}" for guess in (*out, t[:, 22:26], t[:, 27:31]))


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("start", type=Path, help="the small network to go on from, and to play against")
    a.add_argument("out", type=Path)
    a.add_argument("--stock", type=Path, nargs="+", required=True, help="folders; positions of all count equally")
    a.add_argument("--mix", default="1,1,0", help="of now, later and real")
    a.add_argument("--exe", type=Path, default=Path(__file__).parent / "big-lessons.exe")
    a.add_argument("--boards", type=Path, default=Path("D:/hexterra/boards/random-1.bin"))
    a.add_argument("--helper", default="nets/run3/stopped.net")
    a.add_argument("--hours", type=float, default=1)
    a.add_argument("--rate", type=float, default=1e-3)
    a.add_argument("--batch", type=int, default=1024, help="of positions, and as many decisions")
    a.add_argument("--choose-weight", type=float, default=0.2)
    a.add_argument("--pool", type=int, default=2_000_000)
    a.add_argument("--report", type=float, default=10, help="minutes")
    a.add_argument("--every", type=float, default=30, help="minutes between matches and copies")
    a.add_argument("--setups", type=int, default=60)
    o = a.parse_args()
    mix = [float(x) for x in o.mix.split(",")]
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.cuda.set_per_process_memory_fraction(0.9)
    o.out.mkdir(parents=True, exist_ok=True)
    exe = str(o.exe.resolve())
    layout = Layout(exe, wide=True, boards=o.boards)
    latest, pause = o.out / "latest.pt", o.out / "pause"
    d = torch.load(latest, map_location="cuda", weights_only=True) if latest.exists() else None
    old = load(o.start, layout).requires_grad_(False)
    net, average = (BigNet(layout, **old.shape).cuda() for _ in range(2))
    net.load_state_dict(d["raw"] if d else old.state_dict())
    average.load_state_dict(d["net"] if d else old.state_dict())
    average.requires_grad_(False).eval()
    opts = optimizers(net, "muon", o.rate, 0.01)
    step, spent = (d["step"], d["spent"]) if d else (0, 0.0)
    for x, s in zip(opts, d["opts"] if d else []):
        x.load_state_dict(s)
    for folder in o.stock:
        note(folder, f"- {time.strftime('%F')}: training of `{o.out.as_posix()}`, mix of now, later and real {o.mix}")
    pools = [Pool(layout, o.stock, "solo", o.pool, 40_000, kind) for kind in ("les", "look")]
    for pool in pools:
        pool.seen.clear()
        pool.lessons = 0
        # Whole files in random order, all of them equally often.
        threading.Thread(target=feed, args=(pool, 1), daemon=True).start()
    ready = 0
    while ready < 60 and min(p.fill for p in pools) < o.pool:  # less than fits is fine
        before = sum(p.total for p in pools)
        time.sleep(0.2)
        [p.take() for p in pools]
        ready = 0 if sum(p.total for p in pools) > before else ready + 1
    learn, compare = torch.compile(net), torch.compile(net.before)
    print(f"{time.strftime('%F %H:%M')} {sum(x.numel() for x in net.parameters()) / 1e6:.2f} million weights, mix {o.mix}, "
          f"{pools[0].fill} positions and {pools[1].fill} decisions at first", flush=True)
    print("minutes  learned | error while learning: points, choice | points lost in one look: first, best of four | "
          "points too many expected in rounds 0 and 1: it, the one it began as, the big one now and later | "
          "explains of the real lead: it, the one it began as | matches against that one", flush=True)
    start, said = time.time() - spent, time.time()
    matched = said
    sums, count = torch.zeros(2, device="cuda"), 0

    def report(match):
        held, looks = (torch.cat(p.held) for p in pools)
        e = missed(average, layout, looks)
        text = f"{(time.time() - start) / 60:7.1f} {step * o.batch / 1e6:6.1f}M | {sums[0].item() / max(count, 1):6.2f} {sums[1].item() / max(count, 1):.3f}"
        text += f" | {e[0]:.3f} {e[1]:.3f} | {hopes((average, old), layout, held)} | {explains([average, old], layout, held)}"
        if match:
            new = ["--wide", "--extra-tiles", "--landscapes"]
            for where, more in ("original", []), ("new boards", ["--boards", o.boards]):
                for own in 1, 4:
                    text += f" | {where}, own {own}: {told(play(average, layout, exe, old, o.helper, o.setups, own=own, threads=8, more=new + more))}"
        print(text, flush=True)

    def checkpoint():
        save(latest, average, raw=net.state_dict(), step=step, spent=time.time() - start, opts=[x.state_dict() for x in opts])

    while (part := (time.time() - start) / 3600 / o.hours) < 1:
        for pool in pools:
            pool.take()
        pace = min(1, (step + 1) / 1000) * (0.01 + 0.99 * 0.5 * (1 + math.cos(math.pi * part)))
        for x in opts:
            for g in x.param_groups:
                g["lr"] = g["top"] * pace
        for _ in range(4):
            r = pools[0].batch(o.batch)
            x, t = split(layout, r)
            with amp():
                out = learn(x)
            loss, e = errors(out, mixed(t, r[:, layout.input], mix))
            loss.backward()
            x, options, worth = decisions(layout, pools[1].batch(o.batch))
            with amp():
                scores = net.chooser(compare(x), net.lands, options)
            c = choice(scores, worth)
            (o.choose_weight * c).backward()
            torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
            for x in opts:
                x.step()
                x.zero_grad(set_to_none=True)
            step += 1
            for pool in pools:
                pool.lessons += o.batch
            sums += torch.stack([e.detach(), c.detach()])
            count += 1
            with torch.no_grad():
                keep = min(0.999, (step + 1) / (step + 10))
                torch._foreach_lerp_(list(average.parameters()), list(net.parameters()), 1 - keep)
        if not math.isfinite(sums[0].item()):  # waits for the card, too
            sys.exit("the error is no longer a number")
        now, stopping = time.time(), pause.exists()
        if now - said > 60 * o.report or stopping:
            match = now - matched > 60 * o.every and not stopping
            report(match)
            checkpoint()
            sums.zero_()
            count, said = 0, time.time()
            if match:
                save(o.out / f"at-{(now - start) / 60:03.0f}.pt", average)
                matched = said
            if stopping:
                pause.unlink()
                print(f"{time.strftime('%F %H:%M')} paused", flush=True)
                return
    report(False)
    checkpoint()
    save(o.out / "final.pt", average)
    print(f"{time.strftime('%F %H:%M')} done", flush=True)


if __name__ == "__main__":
    main()
