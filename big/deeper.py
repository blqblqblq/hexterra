"""Does a small network learn more from a big one that reads ahead? Two short trainings on
the same positions of `examples/deeper.rs`: `sight` learns what the big one thinks at first
sight, `ahead` what it thinks after reading ahead. Then matches, all on the original map.
    python big/deeper.py DATA OUT RESULTS [start=nets/small3/final.pt] [steps=1000] [rate=2e-4] [setups=300]
While there is a file `pause` in OUT it waits."""
import math
import sys
import time
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
from boards import widen
from model import GROW, SCALE, BigNet, Layout
from train import amp, choice, decisions, errors, load, missed, optimizers, play, save, split

data, out, results = (Path(x) for x in sys.argv[1:4])
more = dict(x.split("=") for x in sys.argv[4:])
STEPS, RATE, SETUPS = int(more.get("steps", 1000)), float(more.get("rate", 2e-4)), int(more.get("setups", 300))
START, INPUT, LANDS, WARM = Path(more.get("start", "nets/small3/final.pt")), 710, 77, 100
N = int(more.get("batch", 1024))
ARMS = {"sight": (22, "solo"), "ahead": (32, "read")}  # where the judgement stands, and which options


def wait():
    while (out / "pause").exists():
        time.sleep(2)


def say(text):
    print(text, flush=True)
    with open(results, "a", encoding="utf-8") as f:
        print(text, file=f)


def read(pattern, size):
    x = np.concatenate([np.fromfile(f, np.uint8).reshape(-1, size) for f in sorted(data.glob(pattern))])
    x = torch.from_numpy(x).cuda()
    held = x[:, INPUT] & 1 == 1
    return [torch.cat([widen(p, INPUT, LANDS) for p in part.split(65536)]) for part in (x[~held], x[held])]


def lead(x):
    return x[:, 0] - x[:, 1:4].mean(1)


@torch.inference_mode()
def measured(net, layout, held, looks):
    """On games kept apart: how far its lead is from both judgements, which part of the
    real lead it explains, and what one look loses by both."""
    x, t = split(layout, held)
    t = t.float() / 64
    with amp():
        said = lead(torch.cat([net(p)[..., GROW] for p in x.split(1024)]).float() * SCALE)
    real = t[:, 8] - t[:, 9]
    off = [(said - lead(t[:, at : at + 4])).square().mean().sqrt().item() for at in (22, 32)]
    lost = [missed(net, layout, looks[k])[0] for k in ("solo", "read")]
    return (f"lead off from first sight {off[0]:.2f}, from reading ahead {off[1]:.2f}; "
            f"explains {1 - ((said - real).square().mean() / real.var()).item():.1%}; "
            f"one look loses {lost[0]:.3f} by first sight, {lost[1]:.3f} by reading ahead")


def main():
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.cuda.set_per_process_memory_fraction(float(more.get("card", 0.8)))
    out.mkdir(parents=True, exist_ok=True)
    exe, helper = str(Path("big/big-styles.exe").resolve()), "nets/run3/stopped.net"
    layout = Layout(exe, wide=True, boards=Path("D:/hexterra/boards/random-1.bin"))
    pos, held = read("solo*.deep", INPUT + 1 + 44 + 30)
    looks, apart = {}, {}
    for k in "solo", "read":
        looks[k], apart[k] = read(f"{k}*.look", 1240)
    old = load(START, layout).requires_grad_(False)
    say(f"== {time.strftime('%F %H:%M')} from {START}, {len(pos)} positions, {len(held)} apart, {STEPS} steps, rate {RATE}")
    say(f"{'before':6} {measured(old, layout, held, apart)}")
    made = {}
    for arm, (at, which) in ARMS.items():
        torch.manual_seed(1)  # the same positions in the same order
        net, average = (BigNet(layout, **old.shape).cuda() for _ in range(2))
        net.load_state_dict(old.state_dict())
        average.load_state_dict(old.state_dict())
        average.requires_grad_(False).eval()
        opts = optimizers(net, "muon", RATE, 0.01)
        learn, seen = torch.compile(net), torch.compile(net.before)
        sums = torch.zeros(2, device="cuda")
        for step in range(STEPS):
            wait()
            pace = min(1, (step + 1) / WARM) * (0.02 + 0.98 * 0.5 * (1 + math.cos(math.pi * step / STEPS)))
            for o in opts:
                for g in o.param_groups:
                    g["lr"] = g["top"] * pace
            x, t = split(layout, pos[torch.randint(len(pos), (N,), device="cuda")])
            want = t[:, :22].float().clone()
            judged = t[:, at : at + 4].float()
            want[:, 0], want[:, 1], want[:, 2:5] = judged[:, 0], judged[:, 1:].mean(1), judged[:, 1:]
            with amp():
                y = learn(x)
            loss, e = errors(y, want)
            loss.backward()
            x, options, worth = decisions(layout, looks[which][torch.randint(len(looks[which]), (N,), device="cuda")])
            with amp():
                scores = net.chooser(seen(x), net.lands, options)
            c = choice(scores, worth)
            (0.2 * c).backward()
            sums += torch.stack([e.detach(), c.detach()])
            torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
            for o in opts:
                o.step()
                o.zero_grad(set_to_none=True)
            with torch.no_grad():
                keep = min(0.99, (step + 1) / (step + 10))
                torch._foreach_lerp_(list(average.parameters()), list(net.parameters()), 1 - keep)
        say(f"{arm:6} error {sums[0].item() / STEPS:.2f}, choice {sums[1].item() / STEPS:.3f}; {measured(average, layout, held, apart)}")
        save(out / f"{arm}.pt", average)
        made[arm] = average
    new = ["--extra-tiles", "--landscapes", "--wide"]
    for a, b in ("ahead", "sight"), ("ahead", "small3"), ("sight", "small3"):
        text = []
        for own in 1, 4:
            wait()
            r = play(made[a], layout, exe, made.get(b, old), helper, SETUPS * (2 if b == "sight" else 1), own=own, threads=10, more=new)
            text.append(f"own {own}: {100 * r['wins']:.1f} ±{100 * r['error']:.1f}")
        say(f"{a} against {b}: {', '.join(text)}  {time.strftime('%H:%M')}")


main()
