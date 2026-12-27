"""Lets a big network judge positions for a small one to copy, with `ai fit`.

    big/.venv/Scripts/python.exe big/label.py nets/big3/final.pt D:/hexterra/labels.dat \\
        --players nets/run3/stopped.net,nets/run2/final.net --positions 10000000
"""
import argparse
import subprocess
import time
from pathlib import Path

import torch

from model import GROW, SCALE, SIZE, SIZES, WIN
from train import Layout, amp, load


@torch.inference_mode()
def main():
    a = argparse.ArgumentParser()
    a.add_argument("net", type=Path)
    a.add_argument("file")
    a.add_argument("--players", required=True, help="small networks that play the games, with commas")
    a.add_argument("--positions", type=int, default=10_000_000)
    a.add_argument("--threads", type=int, default=8)
    a.add_argument("--seed", type=int, default=77)
    o = a.parse_args()
    exe = str((Path(__file__).parent / "big.exe").resolve())
    layout = Layout(exe)
    net, size = load(o.net, layout), 2048
    answers = torch.compile(net)
    cmd = [exe, "label", o.file, "--from", o.players, "--positions", o.positions, "--threads", o.threads,
           "--seed", o.seed, "--tables", 400]
    p = subprocess.Popen([str(c) for c in cmd], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    start = said = time.time()
    done = 0
    while len(head := p.stdout.read(4)) == 4:
        n = int.from_bytes(head, "little")
        x = torch.frombuffer(bytearray(p.stdout.read(n * layout.input)), dtype=torch.uint8).view(n, -1).cuda()
        out = []
        for part in x.split(size):
            k = len(part)
            if k < size:  # always the same size, which compiled networks need
                part = torch.cat([part, part.new_zeros(size - k, part.shape[1])])
            with amp():
                y = answers(part)[:k]
            out.append(torch.cat([y[..., GROW] * SCALE, y[..., WIN].softmax(1), y[..., SIZE] * SIZES], 1))
        p.stdin.write(torch.cat(out).float().cpu().numpy().tobytes())
        p.stdin.flush()
        done += n
        if time.time() - said > 120:
            said = time.time()
            print(f"{(said-start)/60:5.1f} minutes: {done/1e6:.1f}M positions", flush=True)
    if p.wait():
        raise SystemExit("the games stopped")


main()
