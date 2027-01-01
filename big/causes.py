"""Why did networks that learn from their own games get weaker? (1 Jan 2027)
Short trainings from the same network with one change at a time (`ARMS`), then matches against it.
    python big/causes.py FOLDER same-real,same-big6,... RESULTS [STEPS]
FOLDER gets the networks. The games of small3-real and style-plain must still be on D:."""
import sys, math, time, copy, threading
from pathlib import Path
import numpy as np, torch
sys.path.insert(0, "big")
from model import GROW, SCALE, BigNet, Layout
from train import UNKNOWN, amp, choice, decisions, errors, load, missed, optimizers, play, save, split, told
from live import remind, remind_choice
import live
torch.backends.cuda.matmul.allow_tf32 = True
exe = str(Path("big/big-styles.exe").resolve()); B = Path("D:/hexterra/boards/random-1.bin"); H = "nets/run3/stopped.net"
layout = Layout(exe, wide=True, boards=B); D = Path("D:/hexterra/positions")
S = Path(sys.argv[1]); which = sys.argv[2].split(","); out = open(sys.argv[3], "a", encoding="utf-8")
def say(*x):
    print(*x, flush=True); print(*x, file=out, flush=True)
def read(folder, kind, record, want):
    fs = sorted(folder.glob(f"solo*.{kind}")); fs = [fs[i] for i in np.random.default_rng(1).permutation(len(fs))]
    got, n = [], 0
    for f in fs:
        x = np.fromfile(f, np.uint8).reshape(-1, record); got.append(x); n += len(x)
        if n >= want: break
    x = torch.from_numpy(np.concatenate(got)); j = x[:, layout.input] & 1 == 1
    return x[~j], x[j]
les = D / "small3-real/for-training-small3"; own = D / "style-plain/for-training-style-plain"
_, yard = read(les, "les", layout.lesson, 2_000_000); _, yardlook = read(les, "look", layout.decision, 1_500_000)
yard, yardlook = yard[:40000].cuda(), yardlook[:20000].cuda()
yt = yard[:, layout.input + 1:].contiguous().view(torch.int16)
@torch.inference_mode()
def yards(net):
    """Off from big6's judgement of the lead and from the real lead (points), explained part, one look by big6's judgement."""
    g = []
    for p in yard.split(1024):
        with amp(): g.append(net(p[:, :layout.input])[..., GROW].float() * SCALE)
    g = torch.cat(g); lead = g[:, 0] - g[:, 1:].mean(1); t = yt.float() / 64
    b = t[:, 22] - t[:, 23:26].mean(1); k = yt[:, 8] != UNKNOWN; real = (t[:, 8] - t[:, 9])
    return f"lead off from big6 {((lead-b)**2).mean().sqrt():.2f}, explains real lead {1-((lead-real)[k]**2).mean()/real[k].var():.1%}, one look loses {missed(net, layout, yardlook)[0]:.3f}"
def match(net, old, setups=100):
    text = []
    for where, more in ("original", []), ("new boards", ["--boards", B]):
        for o in 1, 4:
            r = play(net, layout, exe, old, H, setups, own=o, threads=10, more=["--wide", "--extra-tiles", "--landscapes", *more])
            text.append(f"{where} own {o}: {100*r['wins']:.1f} ±{100*r['error']:.1f}")
    return " | ".join(text)
def result_as_target(t, lead_only=False):
    """What `teach` put there: what really followed (with its own later guesses for 1% a move)."""
    return t[:, :22]
def now_as_target(t):
    o = t[:, :22].float().clone(); n = t[:, 22:27].float(); o[:, 0], o[:, 1], o[:, 2:6] = n[:, 0], n[:, 1:4].mean(1), n[:, 1:]; return o
def half(t):
    a, b = t[:, :22].float(), now_as_target(t); return torch.where(a == UNKNOWN, a, (a + b) / 2)
#        start         stock  target  rate  values choice remind
ARMS = {
 "as-it-was":  ("small3", "own", "real", 5e-4, 1, 1, 0),
 "step-10th":  ("small3", "own", "real", 5e-5, 1, 1, 0),
 "no-choice":  ("small3", "own", "real", 5e-4, 1, 0, 0),
 "choice-only":("small3", "own", "real", 5e-4, 0, 1, 0),
 "reminder":   ("small3", "own", "real", 5e-4, 1, 1, 30),
 "same-real":  ("small3-real", "les", "real", 5e-4, 1, 1, 0),
 "same-big6":  ("small3-real", "les", "now", 5e-4, 1, 1, 0),
 "good-real":  ("small3-real", "good", "real", 5e-4, 1, 1, 0),
 "same-half":  ("small3-real", "les", "half", 5e-4, 1, 1, 0),
}
live.usual = lambda layout, x: torch.ones(len(x), dtype=torch.bool, device=x.device)  # everywhere, not only the original map
live.people = lambda layout, r: torch.zeros(len(r), dtype=torch.bool, device=r.device)
if "yards" in which:
    for n in "small-maps", "small3-real", "small3", "style-plain", "style-winner", "big6":
        say(f"{n:12} {yards(load(Path(f'nets/{n}/final.pt'), layout))}")
STEPS, N, M = int(sys.argv[4]) if len(sys.argv) > 4 else 3000, 1024, 512
stock = {}
for arm in which:
    if arm not in ARMS: continue
    start, kind, target, rate, values, chooses, rem = ARMS[arm]
    if kind not in stock:
        stock.clear(); torch.cuda.empty_cache()
        f, k, rec = (own, "pos", layout.record) if kind == "own" else (les, "les", layout.lesson)
        p = read(f, k, rec, 2_300_000 if kind != "good" else 7_000_000)[0]
        if kind == "good": p = p[p[:, layout.input] & 4 > 0]
        stock[kind] = [p[:2_300_000].cuda(), read(f, "look", layout.decision, 700_000)[0].cuda()]
    pos, looks = stock[kind]
    if kind == 'good': say(f'good-real: {len(pos)} positions')
    torch.manual_seed(1)
    old = load(Path(f"nets/{start}/final.pt"), layout).requires_grad_(False)
    net, average = (BigNet(layout, **old.shape).cuda() for _ in range(2))
    net.load_state_dict(old.state_dict()); average.load_state_dict(old.state_dict()); average.requires_grad_(False).eval()
    opts = optimizers(net, "muon", rate, 0.01); learn, seen = torch.compile(net), torch.compile(net.before)
    t0, sums, c0 = time.time(), torch.zeros(2, device="cuda"), 0
    for step in range(STEPS):
        pace = min(1, (step + 1) / 300) * (0.02 + 0.98 * 0.5 * (1 + math.cos(math.pi * step / STEPS)))
        for o in opts:
            for g in o.param_groups: g["lr"] = g["top"] * pace
        if values:
            r = pos[torch.randint(len(pos), (N,), device="cuda")]; x, t = split(layout, r)
            t = result_as_target(t) if target == "real" else now_as_target(t) if target == "now" else half(t)
            with amp(): y = learn(x)
            loss, e = errors(y, t)
            if rem: loss = loss + rem * remind(old, layout, x, y, r)
            loss.backward(); sums[0] += e.detach()
        if chooses:
            r = looks[torch.randint(len(looks), (M,), device="cuda")]; x, options, worth = decisions(layout, r)
            with amp(): sc = net.chooser(seen(x), net.lands, options)
            c = choice(sc, worth); more = rem * remind_choice(old, layout, x, options, worth, sc, r) if rem else 0
            (0.1 * (c + more)).backward(); sums[1] += c.detach()
        torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
        for o in opts: o.step(); o.zero_grad(set_to_none=True)
        with torch.no_grad():
            torch._foreach_lerp_(list(average.parameters()), list(net.parameters()), 1 - min(0.999, (step + 1) / (step + 10)))
        if step in (500, 1500): print(arm, step, f"{time.time()-t0:.0f} s", yards(average), flush=True)
    say(f"{arm:12} from {start}, {STEPS*N/1e6:.1f}M, {(time.time()-t0)/60:.1f} min, error {sums[0].item()/STEPS:.1f} {sums[1].item()/STEPS:.3f} | {yards(average)}")
    save(S / f"why-{arm}.pt", average)
    say(f"{'':12} against {start}: {match(average, old)}  ({(time.time()-t0)/60:.1f} min)")
