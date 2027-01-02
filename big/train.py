"""Trains the big network on the graphics card.

    big/.venv/Scripts/python.exe big/train.py --teacher nets/run3/stopped.net \\
        --from nets/big1/final.pt --out nets/big2 --positions D:/hexterra/positions/big2

Two kinds of games feed it, each with a pool in the card's memory. A small
network, the teacher, plays very many quick ones on the processor. The big
network also plays itself, sharing the card with the training. Only few
positions of each game are used, or it learns those games by heart.

In its own games the network judges the position after each of several options.
How those compare is a lesson too: to score all options in one look at the
position before the move. After a while that makes the shortlists for its own
games, instead of a small network. In some games of both kinds someone must, or
must not, build the stronghold in round 1.

In both, players imagine extra points for a large area; that fades out during
the run. It only sways what they choose: the targets are always real points.

A file called `pause` in the --out folder makes it save and stop; the same
command with `--resume nets/big2/latest.pt` goes on from there.
"""
import argparse
import itertools
import json
import math
import queue
import subprocess
import sys
import threading
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

sys.path.insert(0, str(Path(__file__).parent))
from model import AREA, CULTS, GROW, OUTLOOK, SCALE, SIZE, SIZES, WIN, BigNet, Layout

UNKNOWN = -32768
LOOK = 1 << 30  # marks a question to compare options in one look
SHARP = 1.0  # points of lead that make an option e times as good a choice


def amp():
    return torch.autocast("cuda", torch.bfloat16)


class Pool:
    """The latest positions, in the card's memory, and some games kept apart.

    A stock of earlier files fills it first. After that every new file comes
    with `parts` times as many positions from the stock. Those are spread over all its games,
    because positions of one game are much alike."""

    def __init__(self, layout, folder, prefix, size, held=60_000, kind="pos", stock=(), parts=2):
        self.layout, self.prefix, self.size, self.kind = layout, prefix, size, kind
        self.folders = folder if isinstance(folder, list) else [folder]
        self.record = {"look": layout.decision, "les": layout.lesson}.get(kind, layout.record)
        self.data = torch.empty(size, self.record, dtype=torch.uint8, device="cuda")
        self.fill = self.at = self.total = 0
        # With no number for `held`, the games kept apart are those that came in
        # along with what the pool holds now, so that the two compare fairly.
        self.held, self.held_max, self.came = [], held, []
        self.parts = parts
        self.seen, self.ready, self.lock = set(), [], threading.Lock()
        # After a pause only the latest games are of use.
        room = size * self.record
        for f in reversed(self.files()):
            room -= f.stat().st_size
            if room < 0:
                self.seen.add(f.name)
        self.stock = self.spread(stock) if stock else None
        self.first = size if stock else 0  # still to come from the stock alone
        self.wanted = 0  # to replace with others from the stock, without new files

    def spread(self, files):
        """Parts of about a file each, endlessly: a few positions of every file,
        then a few others."""
        apart = max(1, math.ceil(sum(f.stat().st_size for f in files) / self.record / self.size))
        part = []
        for lap in itertools.count():
            for i in np.random.permutation(len(files)):
                x = np.fromfile(files[i], np.uint8).reshape(-1, self.record)
                part.append(x[lap % apart :: apart].copy())
                if sum(map(len, part)) >= 16384:
                    yield np.concatenate(part)
                    part = []
            if lap + 1 >= apart and self.first > 0:
                self.first = 0  # all of it was read, and it is less than fits

    def files(self):
        return sorted((f for d in self.folders for f in d.glob(f"{self.prefix}*.{self.kind}")), key=lambda f: f.stat().st_mtime)

    def look(self):
        """Reads new files; runs on a thread of its own."""
        found = False
        while (self.first > 0 or self.stock and self.wanted > 0) and len(self.ready) <= 8:
            if self.first <= 0:
                self.wanted -= 16384
            self.add(next(self.stock))
            found = True
        for f in self.files():
            if f.name in self.seen or len(self.ready) > 8:
                continue
            x = np.fromfile(f, np.uint8).reshape(-1, self.record)
            self.add(x)
            for _ in range(self.parts if self.stock else 0):
                self.add(next(self.stock))
            self.seen.add(f.name)
            found = True
        return found

    def add(self, x):
        # Positions of one game must not stay together in the pool.
        x = torch.from_numpy(x[np.random.permutation(len(x))])
        self.first -= len(x)
        with self.lock:
            self.ready.append(x)

    def watch(self):
        while True:
            try:
                self.look()
            except OSError as e:
                print("reading positions:", e, flush=True)
            time.sleep(1)

    def take(self):
        """Moves what was read to the card."""
        with self.lock:
            new, self.ready = self.ready, []
        for x in new:
            judge = x[:, self.layout.input] & 1 == 1
            if self.held_max is None or sum(map(len, self.held)) < self.held_max:
                self.held.append(x[judge].cuda())
                self.came.append(len(x))
            while self.held_max is None and sum(self.came) - self.came[0] > self.size:
                del self.held[0], self.came[0]
            x = x[~judge].cuda()
            self.total += len(x)
            while len(x):
                n = min(len(x), self.size - self.at)
                self.data[self.at : self.at + n] = x[:n]
                self.at = (self.at + n) % self.size
                self.fill = max(self.fill, self.at if self.at else self.size)
                x = x[n:]

    def batch(self, n, people=1.0):
        """With less than 1 for `people`, only that part of the positions that
        began from games of people counts; others come in their place."""
        if people >= 1:
            return self.data[torch.randint(self.fill, (n,), device="cuda")]
        r = self.data[torch.randint(self.fill, (2 * n,), device="cuda")]
        out = (r[:, self.layout.input] & 2 > 0) & (torch.rand(2 * n, device="cuda") >= people)
        return r[out.to(torch.uint8).argsort(stable=True)[:n]]


def split(layout, r):
    """Inputs, and the targets as numbers."""
    t = r[:, layout.input + 1 :].contiguous().view(torch.int16)
    return r[:, : layout.input], t


def errors(out, t):
    """What to make small: errors in points further, in the lead, in who wins
    and in what the end brings. Also the squared error in points."""
    grow, win = out[..., GROW], out[..., WIN]
    want = t[:, :5].float() / 64 / SCALE
    own, others = grow[:, 0], grow[:, 1:].mean(1)
    points = (own - want[:, 0]).square() + (others - want[:, 1]).square()
    lead = (own - others - want[:, 0] + want[:, 1]).square()
    known = t[:, 2] != UNKNOWN
    each = ((grow[:, 1:] - want[:, 2:5]).square().mean(1) * known).mean()
    every = torch.logsumexp(win, 1)
    p = t[:, 5].float() / 10000
    chance = -(p * (win[:, 0] - every) + (1 - p) * (torch.logsumexp(win[:, 1:], 1) - every))
    chance = (chance * (t[:, 5] != UNKNOWN)).mean()
    loss = 0.5 * points.mean() + 0.5 * lead.mean() + 0.5 * each + 0.05 * chance
    if out.shape[2] > SIZE:
        end = t[:, 10:22].float().view(-1, 3, 4) / 64
        known = t[:, 10] != UNKNOWN
        area = (out[..., AREA] - end[:, 0] / SCALE).square().mean(1)
        cults = (out[..., CULTS] - end[:, 1] / SCALE).square().mean(1)
        size = (out[..., SIZE] - end[:, 2] / SIZES).square().mean(1)
        loss = loss + ((0.5 * area + 0.25 * cults + 0.05 * size) * known).mean()
    return loss, points.mean() * SCALE**2


def decisions(layout, r):
    """Positions, their options, and what each was judged to be worth."""
    at, end = layout.input + 2, layout.input + 2 + layout.most * layout.option
    worth = r[:, end:].contiguous().view(torch.int16)
    return r[:, : layout.input], r[:, at:end].reshape(len(r), layout.most, -1), worth


def choice(scores, worth):
    """How far the scores are from choosing options by what they are worth."""
    known = worth != UNKNOWN
    want = (worth.float() / 64 / SHARP).masked_fill(~known, -1e9).log_softmax(1)
    got = scores.masked_fill(~known, -1e9).log_softmax(1)
    return ((want.exp() * (want - got)) * known).sum(1).mean()


@torch.inference_mode()
def missed(net, layout, held):
    """On decisions kept apart: points of lead lost by taking what looks best
    at once, or the best of the first four."""
    lost = torch.zeros(2, device="cuda")
    for r in held.split(1024):
        x, options, worth = decisions(layout, r)
        with amp():
            scores = net.chooser(net.before(x), net.lands, options)
        known, v = worth != UNKNOWN, worth.float() / 64
        v, scores = v.masked_fill(~known, -1e9), scores.masked_fill(~known, -1e9)
        order = v.gather(1, scores.argsort(1, descending=True))
        for k, top in enumerate((1, 4)):
            lost[k] += (v.amax(1) - order[:, :top].amax(1)).sum()
    return (lost / len(held)).tolist()


@torch.inference_mode()
def scored(net, before, x, counts, options, size=512):
    """Scores for all options, which come one position after the other. `before`
    is `net.before`, perhaps compiled for that many positions at once."""
    out, at = [], 0
    for i in range(0, len(x), size):
        part, n = x[i : i + size], counts[i : i + size].long()
        k = len(part)
        if k < size:
            part = torch.cat([part, part.new_zeros(size - k, part.shape[1])])
        with amp():
            seen = before(part)[:k]
        total = int(n.sum())
        some, first = options[at : at + total], n.cumsum(0) - n
        at += total
        scores = torch.empty(total, device=x.device)
        # Those with about as many options together, to leave little empty.
        for rows in n.argsort().split(64 * max(1, 256 // net.shape["dim"]) ** 2):
            m = torch.arange(int(n[rows].max()), device=x.device)[None]
            here = m < n[rows][:, None]
            spot = first[rows][:, None] + m * here
            with amp():
                scores[spot[here]] = net.chooser(seen[rows], net.lands, some[spot] * here[..., None])[here]
        out.append(scores)
    return torch.cat(out)


class Scorer:
    """Does the same as `scored`, for a few thousand positions at a time. Options
    do not look at each other, so long lists are cut into pieces. Those are filled
    up to a few fixed numbers, so that comparing them can be compiled as well,
    which makes that part several times as fast. Positions on the same map go
    together as far as they fill a batch: then its tables are needed only once."""

    SHAPES = (12, 1024), (24, 1024), (48, 1024)  # options, pieces

    def __init__(self, net, size=1024):
        self.net, self.size = net, size
        self.before, self.choose = torch.compile(net.before), torch.compile(net.chooser)

    def batches(self, x):
        """Rows of positions to look at together, and whether on one map."""
        if not self.net.shape.get("maps"):
            return [(rows, False) for rows in torch.arange(len(x), device=x.device).split(self.size)]
        which = x[:, -4].long() + 256 * x[:, -3].long() + 65536 * x[:, -2].long()
        order = which.argsort()
        many = which[order].unique_consecutive(return_counts=True)[1]
        out, at = [], 0
        for k in many.tolist():
            if full := k - k % self.size:
                out += [(rows, True) for rows in order[at : at + full].split(self.size)]
            at += k
        if not out:
            return [(rows, False) for rows in order.split(self.size)]
        left = torch.ones(len(x), dtype=torch.bool, device=x.device)
        left[torch.cat([rows for rows, _ in out])] = False
        left = left.nonzero()[:, 0]
        return out + [(rows, False) for rows in left.split(self.size) if len(rows)]

    def __call__(self, x, counts, options):
        n, seen, kept = counts.long(), None, self.net.one_map
        for rows, one in self.batches(x):
            part, k = x[rows], len(rows)
            if k < self.size:
                part = torch.cat([part, part.new_zeros(self.size - k, part.shape[1])])
            self.net.one_map = one
            with amp():
                t = self.before(part)[:k]
            if seen is None:
                seen = t.new_empty(len(x), *t.shape[1:])
            seen[rows] = t
        self.net.one_map = kept
        longest = self.SHAPES[-1][0]
        pieces = (n + longest - 1) // longest
        whose = torch.arange(len(x), device=x.device).repeat_interleave(pieces)
        nth = torch.arange(len(whose), device=x.device) - (pieces.cumsum(0) - pieces)[whose]
        first = (n.cumsum(0) - n)[whose] + nth * longest
        n = (n[whose] - nth * longest).clamp(max=longest)
        out, least = torch.empty(len(options), device=x.device), 0
        for most, b in self.SHAPES:
            m = torch.arange(most, device=x.device)[None]
            for rows in ((n > least) & (n <= most)).nonzero()[:, 0].split(b):
                k = len(rows)
                if k == 0:
                    continue
                full = 2 * k > b
                if full and k < b:
                    rows = torch.cat([rows, rows[:1].expand(b - k)])
                here = m < n[rows][:, None]
                spot = (first[rows][:, None] + m) * here
                some = options[spot] * here[..., None]
                with amp():
                    s = (self.choose if full else self.net.chooser)(seen[whose[rows]], self.net.lands, some)
                here, spot = here[:k], spot[:k]
                out[spot[here]] = s[:k][here]
            least = most
        return out


def look(read, n, layout):
    """Reads the rest of a question to compare options."""
    x = torch.frombuffer(bytearray(read(n * layout.input)), dtype=torch.uint8).view(n, -1)
    counts = torch.frombuffer(bytearray(read(4 * n)), dtype=torch.int32)
    options = torch.frombuffer(bytearray(read(int(counts.sum()) * layout.option)), dtype=torch.uint8)
    return x, counts, options.view(-1, layout.option)


@torch.inference_mode()
def judge(net, layout, held):
    """On games kept apart: how far off the targets are, squared and in points;
    how far off what really followed is, in the lead, for this network and the
    one that played; and how far off the points for area are."""
    sums, n, m = torch.zeros(4, device="cuda"), 0, 0
    for r in held.split(512 if net.shape.get("maps") else 4096):  # the tables of maps take much of the card
        x, t = split(layout, r)
        with amp():
            out = net(x)
        grow, t = out[..., GROW] * SCALE, t.float() / 64
        big = torch.stack([grow[:, 0], grow[:, 1:].mean(1)], 1)
        sums[0] += (big - t[:, :2]).square().sum()
        n += len(x)
        known = t[:, 8] != UNKNOWN / 64
        for k, guess in enumerate((big, t[:, 6:8])):
            e = (guess - t[:, 8:10])[known]
            sums[1 + k] += (e[:, 0] - e[:, 1]).square().sum()
        if out.shape[2] > AREA:
            sums[3] += (out[..., AREA] * SCALE - t[:, 10:14])[known].square().mean(1).sum()
        m += known.sum().item()
    return [sums[0].item() / max(n, 1)] + (sums[1:] / max(m, 1)).tolist()


@torch.inference_mode()
def play(net, layout, exe, rival, helper, setups=60, top=8, seed=1, threads=4, tables=256, own=0, more=()):
    """A match on instinct: the network picks from the small one's `top`, or
    from the `own` options that it likes best in one look; 1 is that look alone.
    The rival is the name of a bot or another big network, which then makes its
    shortlists in the same way if it can."""
    other = None if isinstance(rival, str) else rival
    cmd = [exe, "match", "big" if other else rival, "--from", helper, "--setups", setups, "--top", top]
    cmd += ["--seed", seed, "--threads", threads, "--tables", tables, "--look", own]
    cmd += more
    if other and other.shape["chooses"]:  # both the same way
        cmd += ["--rival-look", own]
    p = subprocess.Popen([str(c) for c in cmd], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    while True:
        head = p.stdout.read(4)
        if len(head) < 4:
            raise RuntimeError("the match program stopped")
        n = int.from_bytes(head, "little")
        if n == 0:
            result = json.loads(p.stdout.readline())
            p.wait()
            return result
        who, n = (other, n - 2**31) if n >= 2**31 else (net, n)
        if n & LOOK:
            x, counts, options = (y.cuda() for y in look(p.stdout.read, n - LOOK, layout))
            p.stdin.write(scored(who, who.before, x, counts, options).cpu().numpy().tobytes())
            p.stdin.flush()
            continue
        raw = bytearray(p.stdout.read(n * layout.input))
        x = torch.frombuffer(raw, dtype=torch.uint8).view(n, -1).cuda()
        out = []
        for part in x.split(1024):
            with amp():
                grow = who(part)[..., GROW]
            out.append((grow[:, 0] - grow[:, 1:].mean(1)) * SCALE)
        p.stdin.write(torch.cat(out).float().cpu().numpy().tobytes())
        p.stdin.flush()


def told(r):
    return (f"{100*r['wins']:.1f}% ±{100*r['error']:.1f}, {r['points'][0]:.1f} to {r['points'][1]:.1f}, "
            f"area {r['areas'][0]:.1f} to {r['areas'][1]:.1f}")


class Solo:
    """Answers the program in which the network plays itself, bit by bit in
    between the training."""

    SIZE, WHO = 1024, 26  # from that bit on a question says who must answer

    def __init__(self, process, layout, rivals=()):
        self.rivals = rivals  # as `net` and `before` in `answer`
        self.looks = 512  # positions at once when comparing options
        self.few = None  # the same for all but the first rival, if they get fewer questions
        self.size = self.SIZE
        self.p, self.layout, self.asked = process, layout, queue.Queue(2)
        self.x, self.out, self.at, self.done = None, [], 0, 0
        self.fast = {}  # a `Scorer` by the number of the network
        self.spent = [0.0, 0.0, 0.0]  # seconds for judging options, for positions, and for the first rival
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        while len(head := self.p.stdout.read(4)) == 4:
            n = int.from_bytes(head, "little")
            who, n = n >> self.WHO & 15, n & ~(15 << self.WHO)
            if n & LOOK:
                self.asked.put((who, *look(self.p.stdout.read, n - LOOK, self.layout)))
                continue
            raw = bytearray(self.p.stdout.read(n * self.layout.input))
            self.asked.put(torch.frombuffer(raw, dtype=torch.uint8).view(n, -1))

    @torch.inference_mode()
    def answer(self, net, average, before):
        """One more batch, if there is a question. `net` and `before` are parts
        of `average`, perhaps compiled."""
        if self.x is None:
            try:
                x = self.asked.get_nowait()
            except queue.Empty:
                return False
            if isinstance(x, tuple):
                who, *x = x
                if who:
                    average, before = self.rivals[who - 1]
                size, began = self.few if self.few and who != 1 else self.looks, time.time()
                x = [y.cuda() for y in x]
                out = self.fast[who](*x) if who in self.fast else scored(average, before, *x, size)
                out = out.cpu().numpy().tobytes()
                self.spent[2 if who == 1 else 0] += time.time() - began
                self.p.stdin.write(out)
                self.p.stdin.flush()
                self.done += len(x[0])
                return True
            self.x, self.out, self.at = x.cuda(), [], 0
        began = time.time()
        part = self.x[self.at : self.at + self.size]
        n = len(part)
        if n < self.size:  # always the same size, which compiled networks need
            part = torch.cat([part, part.new_zeros(self.size - n, part.shape[1])])
        with amp():
            out = net(part)[:n]
        self.out.append(torch.cat([out[..., GROW] * SCALE, out[..., WIN].softmax(1), out[..., SIZE] * SIZES], 1))
        self.at += n
        self.done += n
        if self.at >= len(self.x):
            out = torch.cat(self.out).float().cpu().numpy().tobytes()
            self.spent[1] += time.time() - began
            self.p.stdin.write(out)
            self.p.stdin.flush()
            self.x = None
        return True


def save(path, net, **more):
    state = {k: v.clone() for k, v in net.state_dict().items()}
    part = path.with_suffix(".part")
    torch.save(dict(net=state, shape=net.shape, **more), part)
    part.replace(path)


def load(path, layout):
    d = torch.load(path, map_location="cuda", weights_only=True)
    net = BigNet(layout, **d["shape"]).cuda()
    net.load_state_dict(d["net"])
    return net.eval()


def optimizers(net, kind, rate, decay):
    """Muon for the matrices inside the blocks, AdamW for everything else."""
    inner = [p for n, p in net.named_parameters() if n.startswith("blocks") and p.ndim == 2]
    ids = {id(p) for p in inner}
    rest = [p for p in net.parameters() if id(p) not in ids]
    small = [p for p in rest if p.ndim < 2] + [net.place]
    if net.shape.get("maps"):
        small += [net.sites.ways, net.sites.over, net.sites.back, net.sites.among]
    else:
        small.append(net.near)
    if net.shape["chooses"]:
        small += [net.turn, net.chooser.code.weight, net.chooser.what.weight]
    small_ids = {id(p) for p in small}
    large = [p for p in rest if id(p) not in small_ids]
    if kind == "adamw":
        large, inner = large + inner, []
    groups = [dict(params=large, weight_decay=decay), dict(params=small, weight_decay=0.0)]
    out = [torch.optim.AdamW(groups, rate, betas=(0.9, 0.99), fused=True)]
    if inner:
        out.append(torch.optim.Muon(inner, lr=20 * rate, weight_decay=decay, momentum=0.95))
    for o in out:
        for g in o.param_groups:
            g["top"] = g["lr"]
    return out


def note(folder, line):
    """Adds a use to the list at the end of a folder's README."""
    p = folder / "README.md"
    text = p.read_text(encoding="utf-8") if p.exists() else f"# {folder.parent.name}/{folder.name}\n\n## Used for\n\n"
    if line not in text:
        p.write_text(text.rstrip("\n") + ("\n" if text.rstrip("\n").splitlines()[-1].startswith("- ") else "\n\n") + line + "\n",
                     encoding="utf-8", newline="\n")


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--exe", default="big/big.exe")
    a.add_argument("--teacher", required=True)
    a.add_argument("--helper", help="makes the shortlists (default: the teacher)")
    a.add_argument("--rival", default="nets/run2/final.net")
    a.add_argument("--from", dest="start_from", type=Path, help="big network to go on with; also a rival")
    a.add_argument("--out", type=Path, required=True)
    a.add_argument("--positions", type=Path, help="folder for the positions (default: in --out)")
    a.add_argument("--teacher-positions", type=Path, help="folder for the teacher's (default: the same)")
    a.add_argument("--stock", type=Path, nargs="*", default=[], help="folders with games of big networks to learn from as well")
    a.add_argument("--only-stock", action="store_true", help="no games during the training: learns from the stock alone, all of it in turn")
    a.add_argument("--boards", type=Path, help="the stock is on all maps, with these random boards (`--wide`); --from must take the map as input. Matches are then "
                   "against --from and --beat, on one look, with extra tiles and landscapes")
    a.add_argument("--beat", type=Path, help="another network to play against then")
    a.add_argument("--remind", type=float, default=0, help="with --boards, on the original map: how much what the network it began as thinks counts "
                   "besides the results (30 in live.py)")
    a.add_argument("--hours", type=float, default=8)
    a.add_argument("--dim", type=int, default=256)
    a.add_argument("--layers", type=int, default=8)
    a.add_argument("--heads", type=int, default=8)
    a.add_argument("--far", action="store_true", help="also sees how many actions and spades away every hex is, see Far in model.py")
    a.add_argument("--order", action="store_true", help="also sees in which order players passed, which is the order of the next round")
    a.add_argument("--towns", action="store_true", help="with --from: also sees how strong towns are and who can found one, see towns.rs")
    a.add_argument("--batch", type=int, default=512)
    a.add_argument("--rate", type=float, default=1e-3)
    a.add_argument("--decay", type=float, default=0.01)
    a.add_argument("--optimizer", default="muon", choices=["muon", "adamw"])
    a.add_argument("--pool", type=int, default=2_000_000, help="quick games' positions in memory")
    a.add_argument("--solo-pool", type=int, default=1_200_000)
    a.add_argument("--start", type=int, default=500_000, help="positions to begin with")
    a.add_argument("--keep", type=int, default=15, help="of the quick games one position in so many")
    a.add_argument("--search", type=int, default=0, help="positions the teacher looks into")
    a.add_argument("--search-every", type=int, default=40, help="for one decision in so many")
    a.add_argument("--solo", type=float, default=0.0, help="share of the card's time for playing itself")
    a.add_argument("--solo-mix", type=float, default=0.1, help="share of those games in what it learns")
    a.add_argument("--solo-least", type=float, help="that share goes down to this if it learns games by heart (default: it stays)")
    a.add_argument("--worse", type=float, default=0.05, help="or how much larger, as a part, its error there may be than that of the network it began as")
    a.add_argument("--by-heart", type=float, default=0.35, help="how much larger, as a part, the error may be on games kept apart than on those it learns; big3 ended at 0.27")
    a.add_argument("--people-by-heart", type=float, default=0.15, help="with --boards: positions from games of people count half as often if this is larger, as a part, for them")
    a.add_argument("--slip", type=float, default=0.02, help="or if the error on all other games kept apart is this much, as a part, over the lowest it was")
    a.add_argument("--solo-keep", type=int, default=2)
    a.add_argument("--choose", type=int, default=0, help="decisions per batch for comparing options in one look")
    a.add_argument("--choose-weight", type=float, default=0.03)
    a.add_argument("--choose-pool", type=int, default=700_000)
    a.add_argument("--memory", type=float, default=0.86, help="most of the card's memory to use")
    a.add_argument("--look", type=int, default=4, help="its own shortlist for its own games, besides two at random")
    a.add_argument("--look-from", type=float, default=0.1, help="when it starts to make those, as part of the run")
    a.add_argument("--openings", type=float, default=0.0, help="share of its own games with or without a forced stronghold")
    a.add_argument("--again", type=float, default=0.0, help="share of its own games that start from a surprise")
    a.add_argument("--area", type=float, default=0.0, help="most extra points per building in the area")
    a.add_argument("--fade", type=float, nargs=2, default=[0.4, 0.7], help="when that fades out, as parts of the run")
    a.add_argument("--threads", type=int, default=9)
    a.add_argument("--every", type=float, default=40, help="minutes between matches")
    a.add_argument("--report", type=float, default=5, help="minutes between lines")
    a.add_argument("--setups", type=int, default=60)
    a.add_argument("--no-compile", action="store_true", help="for when Triton is missing; a fifth slower")
    a.add_argument("--resume", type=Path, help="a latest.pt to go on from")
    a.add_argument("--seed", type=int, default=1)
    o = a.parse_args()
    o.exe = str(Path(o.exe).resolve())

    torch.manual_seed(o.seed)
    torch.backends.cuda.matmul.allow_tf32 = True
    # When the card is full, everything becomes many times slower. Below this
    # limit it reuses memory first.
    torch.cuda.set_per_process_memory_fraction(o.memory)
    if o.boards and not (o.only_stock and o.start_from):
        sys.exit("--boards needs --only-stock and --from")
    if o.remind and not o.boards:
        sys.exit("--remind needs --boards")
    if o.boards:
        from live import compare as explains, people, remind, remind_choice  # which imports this file
    layout = Layout(o.exe, wide=bool(o.boards), boards=o.boards)
    o.out.mkdir(parents=True, exist_ok=True)
    folder = o.positions or o.out / "positions"
    lessons = o.teacher_positions or folder
    for f in {folder, lessons}:
        f.mkdir(parents=True, exist_ok=True)
    for f in {folder, lessons, *o.stock}:
        note(f, f"- {time.strftime('%F')}: training of `{o.out.as_posix()}`")
    helper = o.helper or o.teacher
    pause = o.out / "pause"
    pause.unlink(missing_ok=True)
    players = []
    d = torch.load(o.resume, map_location="cuda", weights_only=True) if o.resume else None
    spent = d["spent"] if d else 0.0
    fade = ",".join(f"{max(0, 60 * o.hours * f - spent / 60):.1f}" for f in o.fade)

    def run(what, *more, **pipes):
        cmd = [o.exe, what, lessons if what == "collect" else folder, "--area", o.area, "--fade", fade, *more]
        log = open(o.out / "games.log", "a")
        # Below normal priority, so that the computer stays usable.
        p = subprocess.Popen([str(c) for c in cmd], stderr=log, creationflags=0x4000, **{"stdout": log, **pipes})
        players.append(p)
        return p

    try:
        begin = time.time()
        # Another seed after a restart, so that the games are new ones.
        seed = int(begin) % 1_000_000
        def begin_with(pool):
            while pool.total < o.start:
                if not pool.look():
                    time.sleep(0.5)
                pool.take()
                if any(p.poll() is not None for p in players):
                    sys.exit("the games stopped, see games.log")

        if not o.only_stock:
            quick = Pool(layout, lessons, "quick", o.pool)
            more = ["--search", o.search, "--every", o.search_every]
            run("collect", "--from", o.teacher, "--threads", o.threads, "--keep", o.keep,
                "--prefix", f"quick{seed:06}", "--seed", seed, *more)
            begin_with(quick)
        # The stock: games of big/play.py or other runs, and its own before a pause.
        def own_pool(size, held, kind):
            stock = [f for d in (folder, *o.stock) for f in d.glob(f"solo*.{kind}") if f.stat().st_size]
            return Pool(layout, folder, f"solo{seed:06}", size, held, kind, stock)

        if o.only_stock:
            quick = own_pool(o.pool, 60_000, "pos")
            begin_with(quick)
        pools = [quick]
        if o.solo:
            pools.append(own_pool(o.solo_pool, None, "pos"))
        choices = own_pool(o.choose_pool, 20_000, "look") if o.choose else None
        for p in pools + [choices] * bool(choices):
            threading.Thread(target=p.watch, daemon=True).start()

        old = load(o.start_from, layout) if o.start_from else None
        beat = load(o.beat, layout) if o.beat else None
        if old:
            net = old.grown(layout, far=o.far, order=o.order, towns=o.towns).train()
        else:
            net = BigNet(layout, o.dim, o.layers, o.heads, outlook=OUTLOOK, answers=5, chooses=True, far=o.far, order=o.order).cuda()
            net.set_scale(quick.batch(200_000)[:, : layout.input])
        average = BigNet(layout, **net.shape).cuda().requires_grad_(False).eval()
        average.load_state_dict(net.state_dict())
        opts = optimizers(net, o.optimizer, o.rate, o.decay)
        step = done = 0
        if d:
            net.load_state_dict(d["raw"])
            average.load_state_dict(d["net"])
            step, done = d["step"], d["done"]
            for x, s in zip(opts, d["opts"]):
                x.load_state_dict(s)
        ready = (lambda f: f) if o.no_compile else torch.compile
        learn, answer, before, compare = ready(net), ready(average), ready(average.before), ready(net.before)
        solo = None
        if o.solo:
            own = ["--look", o.look, "--look-from", max(0, 60 * o.hours * o.look_from - spent / 60)] if o.choose else []
            p = run("solo", "--from", helper, "--threads", 3, "--tables", 512, "--keep", o.solo_keep, "--chunk", 16384,
                    "--openings", o.openings, "--again", o.again, *own,
                    "--prefix", f"solo{seed:06}", "--seed", seed + 1, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
            solo = Solo(p, layout)
        weights = sum(p.numel() for p in net.parameters())
        print(f"{time.strftime('%F %H:%M')} {weights/1e6:.1f} million weights, {quick.fill} positions to begin with, "
              f"ready in {time.time()-begin:.0f} s", flush=True)
        print("minutes  learned  quick   solo | error while learning | games kept apart, quick then solo: error, "
              "lead: this network, the one that played; area | decisions, error, points lost in one look: first, "
              "best of four | instinct: rival; network it began as, also with its own shortlist of 4 and of 1", flush=True)

        start = time.time() - spent
        last = said = time.time()
        total = 3600 * o.hours
        error, count, played, learned = torch.zeros(2, device="cuda"), 0, 0, 0
        mix, gaps = (d or {}).get("mix", o.solo_mix), []
        share, lowest = (d or {}).get("people", 1.0), (d or {}).get("lowest", math.inf)

        def brake():
            """Compares its own games that it learns with those kept apart. Too
            different means that it learns them by heart: then the teacher's
            games, of which there are many more, get a larger share."""
            nonlocal mix
            held = torch.cat(pools[-1].held) if (solo or o.only_stock) and pools[-1].held else []
            if len(held) < 5000:
                return ""
            learns = pools[-1].batch(len(held))
            sees, apart = (judge(average, layout, x)[0] for x in (learns, held))
            # Some games are harder to judge than others. The network it began as
            # learned none of these, so it tells how much harder those are.
            first = judge(old, layout, held)[0] if old else apart
            harder = first / judge(old, layout, learns)[0] if old else 1
            gaps.append((apart / sees / harder - 1, apart / first - 1))
            text = (f" | learned {sees:.2f}, kept apart {apart:.2f}, those are {harder - 1:+.0%} harder: by heart {gaps[-1][0]:+.0%}; "
                    f"the network it began as {first:.2f}: {gaps[-1][1]:+.0%}")
            gap, worse = (sum(x) / len(x) for x in zip(*gaps[-3:]))
            if o.solo_least is not None and len(gaps) >= 3:
                # A change needs time to work before the next one.
                if (gap > o.by_heart or worse > o.worse) and mix > o.solo_least:
                    mix = max(o.solo_least, mix - 0.15)
                    gaps.clear()
                elif gap < 0.6 * o.by_heart and worse < 0 and mix < o.solo_mix:
                    mix = min(o.solo_mix, mix + 0.05)
                    gaps.clear()
            return f"{text}, own games {mix:.0%}" if solo else text

        def by_heart(learns, held):
            """How much larger the error is on games kept apart than on those it
            learns, apart from how much harder they are; and how much larger
            than that of the network it began as."""
            sees, apart, easy, hard = (judge(n, layout, x)[0] for n in (average, old) for x in (learns, held))
            return (apart / sees) / (hard / easy) - 1, apart / hard - 1

        def watch_people():
            """There are few games of people, so it could learn those by heart and
            get worse at all others. At the first signs they count half as often."""
            nonlocal share, lowest
            held = torch.cat(quick.held)
            learns = quick.batch(len(held))
            some = [(x[~people(layout, x)], x[people(layout, x)]) for x in (learns, held)]
            if min(len(x) for pair in some for x in pair) < 1000:
                return ""
            other, theirs = (by_heart(some[0][k], some[1][k]) for k in (0, 1))
            gaps.append((theirs[0], other[1]))
            heart, worse = (sum(x) / len(x) for x in zip(*gaps[-2:]))
            if len(gaps) >= 2:
                if share > 0 and (heart > o.people_by_heart or worse > lowest + o.slip):
                    share = share / 2 if share > 0.2 else 0.0
                    gaps.clear()  # a change needs time to work before the next one
                lowest = min(lowest, worse)
            return (f" | by heart: people {theirs[0]:+.1%}, others {other[0]:+.1%}; error next to the network it began as: "
                    f"people {theirs[1]:+.1%}, others {other[1]:+.1%}; people count for {share:.0%}")

        def checkpoint(name):
            save(o.out / name, average, raw=net.state_dict(), step=step, done=done,
                 spent=time.time() - start, mix=mix, people=share, lowest=lowest, opts=[x.state_dict() for x in opts])

        def report(match):
            begun = time.time()
            text = f"{(time.time()-start)/60:7.1f} {done/1e6:7.1f}M"
            text += f" {quick.total/1e6:5.1f}M {pools[-1].total/1e6 if solo else 0:5.2f}M | {error[0].item()/max(count,1):6.2f}"
            for p in pools:
                if p.held and sum(map(len, p.held)):
                    e = judge(average, layout, torch.cat(p.held))
                    text += f" | {e[0]:5.2f}, {e[1]:5.1f} {e[2]:5.1f}; {e[3]:4.1f}"
            if choices and choices.held:
                e = missed(average, layout, torch.cat(choices.held))
                text += f" | {choices.total/1e6:5.2f}M {error[1].item()/max(count,1):.3f}, {e[0]:.2f} {e[1]:.2f}"
            text += watch_people() if o.boards and old and quick.held else brake()
            if o.boards and quick.held:
                nets = [average, old] + [beat] * bool(beat)
                text += " | explains, it, the one it began as, the one to beat: " + explains(nets, layout, torch.cat(quick.held))
            if match and o.boards:
                all = ["--wide", "--extra-tiles", "--landscapes"]
                for what, more in ("original", all), ("fjords", [*all, "--map", "fjords"]), ("new boards", [*all, "--boards", o.boards]):
                    for name, rival in ("start", old), ("to beat", beat):
                        if rival:
                            text += f" | {what}, {name}: " + told(play(average, layout, o.exe, rival, helper, o.setups, own=1, more=more))
            elif match:
                text += " | " + told(play(average, layout, o.exe, o.rival, helper, o.setups))
                if choices and choices.fill:
                    for k in (4, 1):
                        r = play(average, layout, o.exe, old or o.rival, helper, o.setups, own=k)
                        text += f"; own {k}: " + told(r)
                if old:
                    text += "; " + told(play(average, layout, o.exe, old, helper, o.setups))
            print(f"{text} | this took {time.time() - begun:.0f} s", flush=True)

        while True:
            part = (time.time() - start) / total
            if part >= 1:
                break
            # A short warm-up, then along a cosine to a fiftieth.
            pace = min(1, (step + 1) / 1000) * (0.02 + 0.98 * 0.5 * (1 + math.cos(math.pi * min(part, 1))))
            for x in opts:
                for g in x.param_groups:
                    g["lr"] = g["top"] * pace
            # Its own games only count for as much as there are.
            n = int(o.batch * mix * min(1, pools[-1].fill / 500_000)) if solo else 0
            r = torch.cat([quick.batch(o.batch - n), pools[-1].batch(n)]) if n else quick.batch(o.batch, share)
            x, t = split(layout, r)
            with amp():
                out = learn(x)
            loss, e = errors(out, t)
            if o.remind:
                loss = loss + o.remind * remind(old, layout, x, out, r)
            loss.backward()
            if choices and choices.fill > 20_000:
                r = choices.batch(o.choose, share)
                x, options, worth = decisions(layout, r)
                with amp():
                    scores = net.chooser(compare(x), net.lands, options)
                off = choice(scores, worth)
                more = o.remind * remind_choice(old, layout, x, options, worth, scores, r) if o.remind else 0
                (o.choose_weight * (off + more)).backward()
                error[1] += off.detach()
            torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
            for x in opts:
                x.step()
                x.zero_grad(set_to_none=True)
            step += 1
            done += o.batch
            learned += o.batch
            error[0] += e.detach()
            count += 1
            with torch.no_grad():
                keep = min(0.999, (step + 1) / (step + 10))
                torch._foreach_lerp_(list(average.parameters()), list(net.parameters()), 1 - keep)
            if solo:
                # Learning from a position takes about three times as long as
                # answering one.
                while solo.done - played < o.solo / (1 - o.solo) * 3 * learned and solo.answer(answer, average, before):
                    pass
                if learned > 100 * o.batch:  # time not used is not saved up
                    played, learned = solo.done, 0
            if step % 50 == 0:
                for p in pools + [choices] * bool(choices):
                    p.take()
                if o.only_stock:
                    # As many others as it learned from, so that all of the
                    # stock comes by equally often.
                    quick.wanted += 50 * o.batch
                    if choices:
                        choices.wanted += 50 * o.choose
                now = time.time()
                if not math.isfinite(e.item()):
                    sys.exit("the error is no longer a number")
                if any(p.poll() is not None for p in players):
                    sys.exit("the games stopped, see games.log")
                if pause.exists():
                    report(False)
                    checkpoint("latest.pt")
                    pause.unlink()
                    print(f"{time.strftime('%F %H:%M')} paused after {(time.time()-start)/60:.1f} minutes", flush=True)
                    return
                if now - said > 60 * o.report or now - last > 60 * o.every:
                    match = now - last > 60 * o.every
                    report(match)
                    checkpoint("latest.pt")
                    if match:  # to pick the best of the night from
                        save(o.out / f"at-{(now - start) / 60:03.0f}.pt", average)
                    said = time.time()
                    last = said if match else last
                    error.zero_()
                    count = 0
        report(True)
        checkpoint("latest.pt")
        save(o.out / "final.pt", average)
        print(f"{time.strftime('%F %H:%M')} done", flush=True)
    finally:
        for p in players:
            if p.poll() is None:
                p.kill()


if __name__ == "__main__":
    main()
