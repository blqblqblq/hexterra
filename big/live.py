"""Trains a network on the games it plays against itself meanwhile, in which the
extra tiles, the special landscapes and the turn order differ (`mixed` in
`src/ai/big.rs`). It learns from what really followed, so it can learn what no
network knows yet; `small.py` only copies.

    big/.venv/Scripts/python.exe big/live.py nets/small2-full/final.pt nets/small-tiles --hours 2

With --boards the games are on all maps: a fifth on random boards from that
file, the others on the five real ones. The network must take the map as input
(`anymap.py`).

Playing and learning take turns on the card: it learns every position about
`--repeat` times, and plays the rest of the time. Saves every report in
`latest.pt`. A file `pause` in the folder makes it save and stop; the same
command goes on from there."""
import argparse
import math
import subprocess
import sys
import threading
import time
from pathlib import Path

import torch

sys.path.insert(0, str(Path(__file__).parent))
from model import GROW, NEWS_SHARED, SCALE, BigNet, Layout
from train import UNKNOWN, Pool, Scorer, Solo, amp, choice, decisions, errors, load, missed, note, optimizers, play, save, split, told

KINDS = "plain", "tiles", "landscapes", "both"
PLACES = "original", "4 other maps", "boards", "new boards"  # the last never come up in practice
HELD_BOARDS = 2000  # as in `src/ai/big.rs`


def news(layout, x):
    """The news of all, before the towns and the number of the map."""
    end = layout.input - 4 * (layout.atlas is not None) - layout.towns
    return x[:, end - NEWS_SHARED : end]


def kind(layout, x):
    """Which of KINDS every position is, or with more maps of PLACES."""
    if layout.atlas and len(layout.atlas.count) > 5:
        which = number(x)
        return (which > 0).long() + (which >= 5).long() + (which >= len(layout.atlas.count) - HELD_BOARDS).long()
    shared = news(layout, x)
    return shared[:, 8].long() + 2 * shared[:, 9].long()


def number(x):
    return x[:, -4].long() + 256 * x[:, -3].long() + 65536 * x[:, -2].long()


@torch.inference_mode()
def compare(nets, layout, held):
    """On positions of games kept apart, per kind and network: which part of the
    differences in the final lead it explains. A fair number for two networks,
    as neither of them learned from these games."""
    text = []
    x, t = split(layout, held)
    known, kinds = t[:, 8] != UNKNOWN, kind(layout, x)
    names = [*(PLACES if layout.atlas and len(layout.atlas.count) > 5 else KINDS), "from people"]
    kinds = kinds.masked_fill(people(layout, held), len(names) - 1)
    for k, name in enumerate(names):
        some = known & (kinds == k)
        if some.sum() < 200:
            continue
        real = (t[some, 8] - t[some, 9]).float() / 64
        off = []
        for net in nets:
            guess = []
            for part in x[some].split(1024):
                with amp():
                    grow = net(part)[..., GROW] * SCALE
                guess.append(grow[:, 0] - grow[:, 1:].mean(1))
            off.append(1 - (torch.cat(guess) - real).square().mean().item() / real.var().item())
        text.append(f"{name} " + " ".join(f"{e:.1%}" for e in off))
    return ", ".join(text)


def people(layout, r):
    """Records of games that began from a moment in one of people."""
    return r[:, layout.input] & 2 > 0


def usual(layout, x):
    """Positions that the network it began as plays well already: base games, in
    either turn order, or with more maps whatever is on the original one."""
    if layout.atlas:
        return number(x) == 0
    return (news(layout, x)[:, 8:10] == 0).all(1)


def remind(old, layout, x, out, r):
    """How far it is from the old network's judgement in those, which is
    more precise than what one real result says. Not in games that began with
    people: there is much in those that it does not know yet."""
    some = (usual(layout, x) & ~people(layout, r)).nonzero()[:, 0]
    with torch.no_grad(), amp():
        want = old(x[some])[..., GROW]
    return (out[some][..., GROW] - want).square().mean(1).sum() / len(x)


def remind_choice(old, layout, x, options, worth, scores, r):
    """The same for choosing in one look."""
    some = (usual(layout, x) & ~people(layout, r)).nonzero()[:, 0]
    with torch.no_grad(), amp():
        want = old.chooser(old.before(x[some]), old.lands, options[some])
    known = worth[some] != UNKNOWN
    want = want.masked_fill(~known, -1e9).log_softmax(1)
    got = scores[some].masked_fill(~known, -1e9).log_softmax(1)
    return ((want.exp() * (want - got)) * known).sum() / len(x)


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("start", type=Path, help="the network to go on from, and the one to beat")
    a.add_argument("out", type=Path)
    a.add_argument("--games", type=Path, help="folder for the games (default: D:/hexterra/positions/NAME/for-training-NAME)")
    a.add_argument("--helper", default="nets/run3/stopped.net", help="small network that matches need")
    a.add_argument("--exe", type=Path, default=Path(__file__).parent / "big-tiles.exe")
    a.add_argument("--boards", type=Path, help="random boards from `big boards`; the last 2,000 are only to judge by")
    a.add_argument("--random", type=float, default=0.2, help="share of the games on those")
    a.add_argument("--hours", type=float, default=2)
    a.add_argument("--rate", type=float, default=5e-4)
    a.add_argument("--batch", type=int, default=1024, help="of positions")
    a.add_argument("--choose", type=int, default=512, help="decisions with every batch")
    a.add_argument("--choose-weight", type=float, default=0.1)
    a.add_argument("--repeat", type=float, default=4, help="learn every position about so many times")
    a.add_argument("--remind", type=float, default=30, help="in base games, how much what the network it began as thinks counts besides the results; 0 for not")
    a.add_argument("--start-with", type=int, default=100_000, help="positions before it learns")
    a.add_argument("--pool", type=int, default=1_500_000)
    a.add_argument("--choose-pool", type=int, default=700_000)
    a.add_argument("--sparse", type=int, default=40, help="judges and saves one move in so many; the others are played after one look")
    a.add_argument("--look", type=int, default=4, help="options it judges then, besides two at random and what is new")
    a.add_argument("--tries", type=float, default=0.3, help="share of the games with something new in which a player must try that")
    a.add_argument("--openings", type=float, default=0.1, help="share of the games with or without a forced stronghold")
    a.add_argument("--trace", type=float, default=0.99, help="what is left of the real result after each move, against its own later guess")
    a.add_argument("--starts", type=float, default=0, help="share of the games in which players start with the points that an auction gives, by what this network thinks of the seats, instead of 20 each")
    a.add_argument("--taste", default="", help="what everyone plays for, see `Taste` in src/ai/taste.rs; then --remind 0, or it is pulled back")
    a.add_argument("--tables", type=int, default=12288)
    a.add_argument("--programs", type=int, default=3, help="that play games, so that some play while others wait for answers")
    a.add_argument("--threads", type=int, default=3, help="of each program")
    a.add_argument("--memory", type=float, default=0.8, help="most of the card's memory to use")
    a.add_argument("--report", type=float, default=5, help="minutes")
    a.add_argument("--every", type=float, default=30, help="minutes between matches")
    a.add_argument("--setups", type=int, default=100)
    o = a.parse_args()
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.cuda.set_per_process_memory_fraction(o.memory)
    o.out.mkdir(parents=True, exist_ok=True)
    name = o.out.name
    games = o.games or Path(f"D:/hexterra/positions/{name}/for-training-{name}")
    games.mkdir(parents=True, exist_ok=True)
    if not (games / "README.md").exists():
        (games / "README.md").write_text(
            f"# {games.parent.name}/{games.name}\n\n**Played by:** `{o.out.as_posix()}` against itself while it was learning, from `{o.start.as_posix()}` on.\n\n"
            + f"On all maps, {o.random:.0%} of the games on random boards from `{o.boards.as_posix()}`. " * bool(o.boards) +
            "Games with and without the extra tiles and special landscapes and in both turn orders, mixed (`mixed` in `src/ai/big.rs`); "
            f"about one move in {o.sparse} is judged and saved. Made by `big/live.py`.\n\n## Used for\n\n", encoding="utf-8", newline="\n")
    note(games, f"- {time.strftime('%F')}: training of `{o.out.as_posix()}`")
    exe = str(o.exe.resolve())
    layout = Layout(exe, wide=bool(o.boards), boards=o.boards)
    old = load(o.start, layout)
    latest, pause = o.out / "latest.pt", o.out / "pause"
    pause.unlink(missing_ok=True)
    d = torch.load(latest, map_location="cuda", weights_only=True) if latest.exists() else None
    net = old.grown(layout, order=True, news=True).train()
    if d:
        net.load_state_dict(d["raw"])
    average = BigNet(layout, **net.shape).cuda().requires_grad_(False).eval()
    average.load_state_dict(d["net"] if d else net.state_dict())
    opts = optimizers(net, "muon", o.rate, 0.01)
    step, spent = (d["step"], d["spent"]) if d else (0, 0.0)
    for x, s in zip(opts, d["opts"] if d else []):
        x.load_state_dict(s)
    seed = int(time.time()) % 1_000_000
    prefix = f"solo{seed:06}"
    cmd = [exe, "solo", games, "--from", o.helper, "--mix", "--tries", o.tries, "--openings", o.openings, "--trace", o.trace, "--look", o.look,
           "--look-from", 0, "--sparse", o.sparse, "--keep", 1, "--tables", o.tables // o.programs, "--threads", o.threads, "--chunk", 8192]
    if o.boards:
        cmd += ["--wide", "--boards", o.boards, "--random", o.random]
    if o.starts or o.taste:
        cmd += ["--starts", o.starts, "--taste", o.taste]
    # Below normal priority, so that the computer stays usable.
    programs = [subprocess.Popen([str(c) for c in cmd + ["--prefix", f"{prefix}-{k}", "--seed", seed * 10 + k]], stdin=subprocess.PIPE,
                                 stdout=subprocess.PIPE, stderr=open(o.out / "games.log", "a"), creationflags=0x4000) for k in range(o.programs)]
    whole, before, player = torch.compile(average), torch.compile(average.before), Scorer(average)
    solos = [Solo(p, layout) for p in programs]
    for x in solos:
        x.fast = {0: player}
    # Files from before a pause are read again as far as they fit.
    positions = Pool(layout, games, "solo", o.pool, 60_000, "pos")
    looks = Pool(layout, games, "solo", o.choose_pool, 20_000, "look")
    for pool in (positions, looks):
        threading.Thread(target=pool.watch, daemon=True).start()
    learn, seen = torch.compile(net), torch.compile(net.before)
    print(f"{time.strftime('%F %H:%M')} {sum(x.numel() for x in net.parameters()) / 1e6:.2f} million weights", flush=True)
    print("minutes  learned  new positions, games | error while learning: points, choice | time spent playing | part of the final lead it explains on games kept "
          f"apart, this network then {o.start.as_posix()} | points lost in one look: first, best of four | one look against {o.start.as_posix()}", flush=True)
    start, first, fresh = time.time() - spent, step, 0
    said = matched = time.time()
    playing, learning = 0.0, 0.0
    sums, count = torch.zeros(2, device="cuda"), 0

    def report(match):
        n = sum(int(f.read_text() or 0) for f in games.glob("solo*.games"))
        text = f"{(time.time() - start) / 60:7.1f} {step * o.batch / 1e6:7.1f}M {positions.total / 1e6:6.2f}M {n / 1e3:7.1f}k"
        text += f" | {sums[0].item() / max(count, 1):6.2f} {sums[1].item() / max(count, 1):.3f} | {playing / max(playing + learning, 1):.0%}"
        if positions.held:
            text += " | " + compare((average, old), layout, torch.cat(positions.held))
        if looks.held and sum(map(len, looks.held)):
            e = missed(average, layout, torch.cat(looks.held))
            text += f" | {e[0]:.2f} {e[1]:.2f}"
        if match:
            matches = ("plain", []), ("tiles", ["--extra-tiles"]), ("both", ["--extra-tiles", "--landscapes"])
            if o.boards:
                all = ["--wide", "--extra-tiles", "--landscapes"]
                matches = ("original", all), ("fjords", [*all, "--map", "fjords"]), ("new boards", [*all, "--boards", o.boards])
            for what, more in matches:
                r = play(average, layout, exe, old, o.helper, o.setups, own=1, threads=o.threads * 2, more=more)
                text += f" | {what} {told(r)}"
        print(text, flush=True)

    def checkpoint():
        save(latest, average, raw=net.state_dict(), step=step, spent=time.time() - start, opts=[x.state_dict() for x in opts])

    try:
        while True:
            for pool in (positions, looks):
                pool.take()
            if any(p.poll() is not None for p in programs):
                sys.exit("the games stopped, see games.log")
            t, ready = time.time(), positions.fill >= o.start_with
            if ready and not fresh:
                # Only now the time begins. What it had to begin with counts as new.
                start, said, matched, fresh = t - spent, t, t, 1
                first = step
            if not ready or (step - first) * o.batch >= o.repeat * positions.total:
                if any([x.answer(whole, average, before) for x in solos]):
                    torch.cuda.synchronize()
                    playing += time.time() - t
                else:
                    time.sleep(0.001)
            else:
                part = (time.time() - start) / 3600 / o.hours
                # A short warm-up, then along a cosine to a fiftieth.
                pace = min(1, (step + 1) / 1000) * (0.02 + 0.98 * 0.5 * (1 + math.cos(math.pi * min(part, 1))))
                for x in opts:
                    for g in x.param_groups:
                        g["lr"] = g["top"] * pace
                for _ in range(4):
                    r = positions.batch(o.batch)
                    x, t2 = split(layout, r)
                    with amp():
                        out = learn(x)
                    loss, e = errors(out, t2)
                    if o.remind:
                        loss = loss + o.remind * remind(old, layout, x, out, r)
                    loss.backward()
                    sums[0] += e.detach()
                    if looks.fill >= 10_000:
                        r = looks.batch(o.choose)
                        x, options, worth = decisions(layout, r)
                        with amp():
                            scores = net.chooser(seen(x), net.lands, options)
                        c = choice(scores, worth)
                        more = o.remind * remind_choice(old, layout, x, options, worth, scores, r) if o.remind else 0
                        (o.choose_weight * (c + more)).backward()
                        sums[1] += c.detach()
                    torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
                    for x in opts:
                        x.step()
                        x.zero_grad(set_to_none=True)
                    step += 1
                    count += 1
                    with torch.no_grad():
                        keep = min(0.999, (step + 1) / (step + 10))
                        torch._foreach_lerp_(list(average.parameters()), list(net.parameters()), 1 - keep)
                if not math.isfinite(sums[0].item()):  # waits for the card, too
                    sys.exit("the error is no longer a number")
                learning += time.time() - t
                # The games go on in turn, or they would all wait for the learning.
                t = time.time()
                if any([x.answer(whole, average, before) for x in solos]):
                    playing += time.time() - t
            if not ready:
                continue
            over = time.time() - start >= 3600 * o.hours
            if over or pause.exists() or time.time() - said > 60 * o.report:
                match = over or time.time() - matched > 60 * o.every
                report(match and not pause.exists())
                checkpoint()
                sums.zero_()
                count, said, playing, learning = 0, time.time(), 0.0, 0.0
                if match:
                    matched = time.time()
                    save(o.out / f"at-{(time.time() - start) / 60:03.0f}.pt", average)
                if over:
                    break
                if pause.exists():
                    pause.unlink()
                    print(f"{time.strftime('%F %H:%M')} paused", flush=True)
                    return
        save(o.out / "final.pt", average)
        print(f"{time.strftime('%F %H:%M')} done", flush=True)
    finally:
        for p in programs:
            if p.poll() is None:
                p.kill()


if __name__ == "__main__":
    main()
