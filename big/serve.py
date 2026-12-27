"""Answers the board program: positions in, further points of all four players
out; or positions with their options in, and a score for every option out.
`src/ai/big.rs` starts it and closes the pipe when done. With --own the network
must be able to do the second."""
import sys
from pathlib import Path

import torch

sys.path.insert(0, str(Path(__file__).parent))
from model import GROW, SCALE, Layout
from train import LOOK, amp, load, look, scored


@torch.inference_mode()
def main():
    layout = Layout(str((Path(__file__).parent / "big.exe").resolve()))
    net = load(Path(sys.argv[1]), layout)
    if "--own" in sys.argv and not net.shape["chooses"]:
        sys.exit(f"{sys.argv[1]} cannot make its own shortlists; add a small network: BIG.pt+SMALL.net")
    read, write = sys.stdin.buffer, sys.stdout.buffer
    while len(head := read.read(4)) == 4:
        n = int.from_bytes(head, "little")
        if n & LOOK:
            x, counts, options = (y.cuda() for y in look(read.read, n - LOOK, layout))
            write.write(scored(net, net.before, x, counts, options, min(len(x), 512)).cpu().numpy().tobytes())
            write.flush()
            continue
        raw = bytearray(read.read(n * layout.input))
        x = torch.frombuffer(raw, dtype=torch.uint8).view(-1, layout.input).cuda()
        with amp():
            grow = torch.cat([net(part)[..., GROW] for part in x.split(2048)])
        write.write((grow * SCALE).float().cpu().numpy().tobytes())
        write.flush()


main()
