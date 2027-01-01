"""Answers the board program: positions in, further points of all four players
out; or positions with their options in, and a score for every option out.
`src/ai/big.rs` starts it and closes the pipe when done. With --own the network
must be able to do the second.

The number that starts a question also has the number of the map. With no
positions it is about a map that is new: its layout follows, and the network is
adapted to it."""
import json
import os
import sys
from pathlib import Path

import torch

sys.path.insert(0, str(Path(__file__).parent))
from boards import SLOTS, Atlas, widen
from model import GROW, SCALE, Layout
from train import LOOK, Scorer, amp, load, look, scored

PART = 512  # positions judged at once when there are thousands
MAP = 26  # where the number of the map starts, as `MAP_SHIFT` in `src/ai/big.rs`


@torch.inference_mode()
def main():
    # Boards from before 30 December do not say how they write positions.
    given = sys.argv[sys.argv.index("--layout") + 1] if "--layout" in sys.argv else None
    original = Layout(json.loads(given) if given else str((Path(__file__).parent / "big.exe").resolve()))
    # A network that takes the map as input needs no other one for a new map.
    anywhere = torch.load(sys.argv[1], map_location="cpu", weights_only=True)["shape"].get("maps", False)
    if anywhere:
        original.atlas = Atlas([original])
    net = load(Path(sys.argv[1]), original)
    if anywhere:
        net.slots = SLOTS
        net.one_map = True  # every question is about one map
    if share := os.environ.get("CARD"):  # at most this share of the card's memory
        torch.cuda.set_per_process_memory_fraction(float(share))
    judge = {}  # the same for judging
    quick = {}  # a `Scorer` per map, for questions about thousands of positions
    maps = {0: (original, net)}
    filled = lambda x, layout: widen(x, layout.input, layout.lands, getattr(layout, "place", 0)) if anywhere else x
    if "--own" in sys.argv and not net.shape["chooses"]:
        sys.exit(f"{sys.argv[1]} cannot make its own shortlists; add a small network: BIG.pt+SMALL.net")
    read, write = sys.stdin.buffer, sys.stdout.buffer
    while len(head := read.read(4)) == 4:
        n = int.from_bytes(head, "little")
        which, n = n >> MAP & 15, n & ~(15 << MAP)
        if n == 0:
            new = Layout(json.loads(read.read(int.from_bytes(read.read(4), "little"))))
            if anywhere:
                new.place = len(maps)  # its number for the network
                net.sites.see(Atlas([m[0] for m in maps.values()] + [new]))
            maps[which] = new, maps[0][1].moved(original, new)
            write.write(bytes(4))
            write.flush()
            continue
        layout, net = maps[which]
        if n & LOOK:
            x, counts, options = (y.cuda() for y in look(read.read, n - LOOK, layout))
            x = filled(x, layout)
            if len(x) >= 1024:  # none from a board, that would wait for the compiling
                quick[which] = quick.get(which) or Scorer(net)
                said = quick[which](x, counts, options)
            else:
                said = scored(net, net.before, x, counts, options, min(len(x), 512))
            write.write(said.cpu().numpy().tobytes())
            write.flush()
            continue
        raw = bytearray(read.read(n * layout.input))
        x = torch.frombuffer(raw, dtype=torch.uint8).view(-1, layout.input).cuda()
        x = filled(x, layout)
        if n >= 2 * PART:  # compiled, for which all parts must have one size
            if which not in judge:
                judge[which] = torch.compile(net)
            x = torch.cat([x, x[:1].expand(-n % PART, -1)])
            with amp():
                grow = torch.cat([judge[which](part)[..., GROW].clone() for part in x.split(PART)])[:n]
        else:
            with amp():
                grow = torch.cat([net(part)[..., GROW] for part in x.split(2048)])
        write.write((grow * SCALE).float().cpu().numpy().tobytes())
        write.flush()


main()
