"""Teaches a network that knows the original map by heart to see that from its
inputs instead, so that it can play on any map (`Sites` in `model.py`).

    big/.venv/Scripts/python.exe big/anymap.py nets/small-tiles/final.pt nets/small-maps-start --stock D:/hexterra/positions/small-tiles/for-training-small-tiles

It begins with the same answers. What it knows by heart then counts less and
less, and meanwhile it copies the answers of the network it was, in positions of
saved games. No games are played. All of that is on the original map: how to
play on others it learns with `live.py`.

A network without the inputs for the extra tiles and landscapes gets those too.
With --new-from it copies another one in positions with such things, as it has
no idea of them itself:

    big/.venv/Scripts/python.exe big/anymap.py nets/big5/final.pt nets/big6-start --new-from nets/small-tiles/final.pt \\
        --stock D:/hexterra/positions/small-tiles/for-training-small-tiles --hours 2 --batch 512 --choose 256"""
import argparse
import math
import sys
import threading
import time
from pathlib import Path

import torch

sys.path.insert(0, str(Path(__file__).parent))
from boards import widen
from model import GROW, NEWS_SHARED, SCALE, WIN, Layout
from small import feed
from train import UNKNOWN, Pool, amp, decisions, load, note, optimizers, save, split


def lead(out):
    grow = out[..., GROW].float() * SCALE
    return grow[:, 0] - grow[:, 1:].mean(1)


class Teacher:
    """The network to copy, and `other` in positions with something new."""

    def __init__(self, net, other, layout, fast=False):
        self.nets, self.end = [x for x in (net, other) if x], layout.input - layout.towns
        wrap = torch.compile if fast else lambda f: f
        self.whole, self.first = [wrap(x) for x in self.nets], [wrap(x.before) for x in self.nets]

    def pick(self, x, outs):
        if len(outs) == 1:
            return outs[0]
        new = (x[:, self.end - NEWS_SHARED + 8 : self.end - NEWS_SHARED + 10] != 0).any(1)
        return torch.where(new.view(-1, *[1] * (outs[0].dim() - 1)), outs[1].float(), outs[0].float())

    def __call__(self, x):
        return self.pick(x, [f(x) for f in self.whole])

    def scores(self, x, options):
        return self.pick(x, [n.chooser(f(x), n.lands, options) for n, f in zip(self.nets, self.first)])


def copied(out, want):
    """How far all answers are from those of the old network."""
    e = (out - want).square()
    e = e.mean(1)[:, [k for k in range(out.shape[2]) if k != WIN]].sum(1)
    more = ((lead(out) - lead(want)) / SCALE).square()
    p, q = want[..., WIN].log_softmax(1), out[..., WIN].log_softmax(1)
    return (e + more + 0.05 * (p.exp() * (p - q)).sum(1)).mean()


def chosen(scores, want, worth):
    known = worth != UNKNOWN
    p, q = (x.float().masked_fill(~known, -1e9).log_softmax(1) for x in (want, scores))
    return ((p.exp() * (p - q)) * known).sum(1).mean()


@torch.inference_mode()
def compare(net, old, layout, held, looks):
    """On games kept apart: how far its expected lead is from the old one's, in
    points; which part of the real lead each explains; how often it would make
    the same choice in one look, and the points that its choice and the old one's
    cost."""
    a, b, real = [], [], []
    for r in held.split(256):
        x, t = split(layout, r)
        with amp():
            a.append(lead(net(widen(x, layout.input, layout.lands))))
            b.append(lead(old(x)))
        real.append(torch.where(t[:, 8] != UNKNOWN, (t[:, 8] - t[:, 9]).float() / 64, torch.nan))
    a, b, real = torch.cat(a), torch.cat(b), torch.cat(real)
    text = f"lead off by {(a - b).square().mean().sqrt():.2f}"
    k = ~real.isnan()
    text += ", explains " + " ".join(f"{1 - (x[k] - real[k]).square().mean() / real[k].var():.1%}" for x in (a, b))
    same, lost, n = 0, [0, 0], 0
    for r in looks.split(256):
        x, options, worth = decisions(layout, r)
        with amp():
            s = net.chooser(net.before(widen(x, layout.input, layout.lands)), net.lands, options)
            o = old.scores(x, options)
        known, v = worth != UNKNOWN, worth.float() / 64
        v = v.masked_fill(~known, -1e9)
        first = [y.masked_fill(~known, -1e9).argmax(1, keepdim=True) for y in (s, o)]
        same += (first[0] == first[1]).sum().item()
        for k, f in enumerate(first):
            lost[k] += (v.amax(1) - v.gather(1, f)[:, 0]).sum().item()
        n += len(x)
    return text + f" | same choice {same / n:.1%}, costs {lost[0] / n:.2f} {lost[1] / n:.2f}"


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("start", type=Path)
    a.add_argument("out", type=Path)
    a.add_argument("--stock", type=Path, required=True, help="saved games on the original map, not in the wide form")
    a.add_argument("--exe", type=Path, default=Path(__file__).parent / "big-maps.exe")
    a.add_argument("--new-from", type=Path, help="network to copy in positions with extra tiles or landscapes")
    a.add_argument("--memory", type=float, default=0.85, help="most of the card's memory to use")
    a.add_argument("--hours", type=float, default=0.75)
    a.add_argument("--fade", type=float, default=0.5, help="part of the time in which what it knows by heart fades out")
    a.add_argument("--rate", type=float, default=1e-3)
    a.add_argument("--batch", type=int, default=1024)
    a.add_argument("--choose", type=int, default=512)
    a.add_argument("--choose-weight", type=float, default=0.1)
    a.add_argument("--repeat", type=float, default=3)
    a.add_argument("--report", type=float, default=3, help="minutes")
    o = a.parse_args()
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.cuda.set_per_process_memory_fraction(o.memory)
    o.out.mkdir(parents=True, exist_ok=True)
    exe = str(o.exe.resolve())
    narrow, wide = Layout(exe), Layout(exe, wide=True)
    began = load(o.start, narrow).requires_grad_(False)
    other = load(o.new_from, narrow).requires_grad_(False) if o.new_from else None
    old, answer = (Teacher(began, other, narrow, fast) for fast in (False, True))
    ready = began.grown(narrow, order=True, news=True)
    net, average = ready.anywhere(wide).train(), ready.anywhere(wide).requires_grad_(False)
    net.one_map = average.one_map = True  # the original
    opts = optimizers(net, "muon", o.rate, 0.01)
    note(o.stock, f"- {time.strftime('%F')}: training of `{o.out.as_posix()}`, only to copy `{o.start.as_posix()}` in these positions")
    pools = Pool(narrow, o.stock, "solo", 1_500_000, 40_000, "pos"), Pool(narrow, o.stock, "solo", 700_000, 20_000, "look")
    for pool in pools:
        pool.seen.clear()
        pool.lessons = 0
        threading.Thread(target=feed, args=(pool, o.repeat), daemon=True).start()
    learn, seen = torch.compile(net), torch.compile(net.before)
    while min(p.fill for p in pools) < 200_000:
        [p.take() for p in pools]
        time.sleep(0.05)
    print(f"{time.strftime('%F %H:%M')} {sum(x.numel() for x in net.parameters()) / 1e6:.2f} million weights\nminutes  learned  by heart | error while learning | on games kept apart, "
          f"without what it knows by heart, and {o.start.as_posix()} where there are two numbers", flush=True)
    start = said = time.time()
    step, sums, count = 0, torch.zeros(2, device="cuda"), 0
    while True:
        part = (time.time() - start) / 3600 / o.hours
        pace = min(1, (step + 1) / 500) * (0.01 + 0.99 * 0.5 * (1 + math.cos(math.pi * min(part, 1))))
        for x in opts:
            for g in x.param_groups:
                g["lr"] = g["top"] * pace
        heart = max(0, 1 - part / o.fade)
        for x in (net, average):
            x.sites.heart.fill_(heart)
        for p in pools:
            p.take()
        for _ in range(8):
            x, _ = split(narrow, pools[0].batch(o.batch))
            with amp():
                with torch.no_grad():
                    want = answer(x)
                out = learn(widen(x, narrow.input, narrow.lands))
            a = copied(out, want)
            x, options, worth = decisions(narrow, pools[1].batch(o.choose))
            with amp():
                with torch.no_grad():
                    want = answer.scores(x, options)
                scores = net.chooser(seen(widen(x, narrow.input, narrow.lands)), net.lands, options)
            b = chosen(scores, want, worth)
            (a + o.choose_weight * b).backward()
            torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
            for x in opts:
                x.step()
                x.zero_grad(set_to_none=True)
            step += 1
            count += 1
            sums += torch.stack([a.detach() * SCALE**2, b.detach()])
            for p, n in zip(pools, (o.batch, o.choose)):
                p.lessons += n
            with torch.no_grad():
                torch._foreach_lerp_(list(average.parameters()), list(net.parameters()), 1 - min(0.999, (step + 1) / (step + 10)))
        if not math.isfinite(sums[0].item()):
            sys.exit("the error is no longer a number")
        if part >= 1 or time.time() - said > 60 * o.report:
            average.sites.heart.fill_(0)
            print(f"{(time.time() - start) / 60:7.1f} {step * o.batch / 1e6:7.1f}M {heart:8.0%} | {sums[0].item() / count:.3f} {sums[1].item() / count:.4f} | "
                  + compare(average, old, narrow, torch.cat(pools[0].held), torch.cat(pools[1].held)), flush=True)
            sums.zero_()
            count, said = 0, time.time()
            save(o.out / ("final.pt" if part >= 1 else "latest.pt"), average)
            if part >= 1:
                print(f"{time.strftime('%F %H:%M')} done", flush=True)
                return


if __name__ == "__main__":
    main()
