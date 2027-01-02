"""What a network with `maps` in its shape gets to know about boards: for every
two land hexes how they lie towards each other, and for every land hex what is
around it. Worked out on the card from where land, river and colours are, so a
hundred thousand boards take seconds."""
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

HEXES, SLOTS = 125, 80  # of the grid, and the most land there is, as in `src/ai/big.rs`
COLORS = 7
FAR = 13  # distances from here on count as the last one below
SAIL = 8  # shipping needed: 0 for neighbours, up to 6, and 7 for more
WAYS = FAR * SAIL * 2  # with or without room for a bridge


def grid():
    """Row and column of all hexes, which are neighbours, and how far apart."""
    rc = [(r, c) for r in range(10) for c in range(13 - r % 2)]
    r, c = torch.tensor(rc).T
    q = c - (r - r % 2) // 2
    dq, dr = q[:, None] - q[None], r[:, None] - r[None]
    away = torch.stack([dq.abs(), dr.abs(), (dq + dr).abs()]).amax(0)
    return rc, away


RC, AWAY = grid()
AT = {h: i for i, h in enumerate(RC)}


def bridge_sites():
    """All pairs of hexes two steps apart that a bridge could join: (lower,
    higher, how many river hexes there must be in between, at least)."""
    out = []
    for u, (r, c) in enumerate(RC):
        right, left = (c + 1, c - 2) if r % 2 == 0 else (c + 2, c - 1)
        for v, least in (((r + 2, c), 1), ((r + 1, right), 2), ((r + 1, left), 2)):
            if v in AT:
                out.append((u, AT[v], least))
    return torch.tensor(out).T


class Atlas:
    """Maps by number: `pair` [map, hex, hex] is which of `WAYS` two hexes are to
    each other, `facts` [map, hex, FACTS] what is around a hex, `count` how many
    land hexes there are. The places left over are filled with zeros."""

    FACTS = 63

    def __init__(self, layouts, file=None, device="cuda"):
        """`layouts` for the first numbers, then the boards in a file."""
        land = torch.zeros(len(layouts), HEXES, dtype=torch.bool)
        river, color = land.clone(), torch.zeros(len(layouts), HEXES, dtype=torch.uint8)
        for k, x in enumerate(layouts):
            at = [AT[h] for h in x.land]
            land[k, at] = True
            color[k, at] = torch.tensor(x.start, dtype=torch.uint8)
            river[k, [AT[h] for h in x.river]] = True
        if file:
            bits = np.unpackbits(np.fromfile(Path(file), np.uint8).reshape(-1, 8, 16), axis=2, bitorder="little")
            bits = torch.from_numpy(bits)[:, :, :HEXES]
            river, land = torch.cat([river, bits[:, 0].bool()]), torch.cat([land, bits[:, 1:].bool().any(1)])
            color = torch.cat([color, bits[:, 1:].argmax(1).to(torch.uint8)])
        self.away, self.next = AWAY.to(device), (AWAY == 1).float().to(device)
        self.sites = bridge_sites().to(device)
        parts = [self.work_out(*(x.to(device) for x in some)) for some in zip(land.split(500), river.split(500), color.split(500))]
        self.pair, self.facts, self.count = (torch.cat(x) for x in zip(*parts))

    @torch.no_grad()
    def work_out(self, land, river, color):
        m, count = len(land), land.sum(1)
        hexes = land.float().argsort(dim=1, descending=True, stable=True)[:, :SLOTS]  # in order of their numbers
        real = torch.arange(SLOTS, device=land.device) < count[:, None]
        both = real[:, :, None] & real[:, None]
        spots, wet = land | river, river.float()[:, None]
        pick = lambda x: x.gather(2, hexes[:, None].expand(-1, x.shape[1], -1))  # columns: from grid to land

        # The shipping needed: through how many river hexes.
        sail = torch.full((m, SLOTS, SLOTS), SAIL - 1, device=land.device)
        edge = (self.next[hexes] > 0) & spots[:, None]
        seen = edge.clone()
        for k in range(SAIL - 1):
            sail = torch.where(pick(edge) & (sail > k), k, sail)
            edge = (edge.float() * wet @ self.next > 0) & spots[:, None] & ~seen
            seen |= edge
        away = self.away[hexes[:, :, None], hexes[:, None]].clamp(max=FAR - 1)
        u, v, least = self.sites
        between = (self.next[u] * self.next[v]).T
        may = land[:, u] & land[:, v] & (land.float() @ between == 0) & (river.float() @ between >= least)
        bridge = torch.zeros(m, HEXES, HEXES, dtype=torch.bool, device=land.device)
        bridge[:, u, v] = bridge[:, v, u] = may
        bridge = pick(bridge.gather(1, hexes[:, :, None].expand(-1, -1, HEXES)))
        pair = ((away * SAIL + sail) * 2 + bridge) * both

        c = color.gather(1, hexes).long()
        wheel = (c[:, :, None] - c[:, None]).abs()
        wheel = F.one_hot(torch.minimum(wheel, COLORS - wheel), 4).float()
        kinds = F.one_hot(c, COLORS).float()
        other = both & ~torch.eye(SLOTS, dtype=torch.bool, device=land.device)
        within = [((sail == k) & other).float() for k in range(4)] + [(bridge & other).float()]
        wets = wet[:, 0] @ self.next
        row, col = torch.tensor(RC, device=land.device).T
        top = (land | river)[:, :13].any(1).logical_not().long()[:, None]
        side = torch.minimum(col, 12 - row % 2 - col)
        margin = torch.minimum(torch.minimum(row[hexes] - top, top + 8 - row[hexes]), side[hexes])
        joined = ((sail == 0) & other | torch.eye(SLOTS, dtype=torch.bool, device=land.device)[None] & both).float()
        for _ in range(7):
            joined = (joined @ joined > 0).float()
        one = lambda x: x.float()[..., None]
        whole = torch.stack([count, river.sum(1), may.sum(1)], 1).float()
        dry, wets = within[0].sum(2), wets.gather(1, hexes)
        facts = [one(dry), one(wets), one(6 - dry - wets)]
        facts += [one(x.sum(2)) for x in within[1:4]]
        facts += [torch.einsum("mij,mijk->mik", x, wheel) for x in within]
        facts += [x @ kinds for x in within[:3]] + [kinds]
        facts += [one(((away == k) & other).sum(2)) for k in (2, 3)] + [one(within[4].sum(2))]
        facts += [one(joined.sum(2)), one(((sail < SAIL - 1) & other).sum(2)), one(margin)]
        facts += [whole[:, None].expand(-1, SLOTS, -1)]
        facts = torch.cat(facts, 2) * real[..., None]
        assert facts.shape[2] == self.FACTS and facts.min() >= 0
        return pair.to(torch.uint8), facts.to(torch.uint8), count


def widen(r, input, lands, number=0):
    """Positions of one map, and all that follows them in a record, in the form
    that is the same for all maps: `WIDE` in `src/ai/big.rs`."""
    n = len(r)
    plain = 3 * lands + 479  # what was there before the towns, with a byte per land hex, came after it
    if input > plain:
        room = r.new_zeros(n, SLOTS - lands)
        r, input = torch.cat([r[:, : plain + lands], room, r[:, plain + lands :]], 1), input + SLOTS - lands
    empty = r.new_zeros(n, 3, SLOTS - lands)
    empty[:, 0] = 4 * 8
    planes = torch.cat([r[:, : 3 * lands].view(n, 3, lands), empty], 2).flatten(1)
    which = torch.tensor(list(number.to_bytes(4, "little")), dtype=torch.uint8, device=r.device).expand(n, 4)
    return torch.cat([planes, r[:, 3 * lands : input], which, r[:, input:]], 1)
