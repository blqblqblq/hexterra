"""The big network: a transformer with one token per land hex, one per player
and one for everything shared. It reads positions as `src/ai/big.rs` writes
them and predicts, for all four players, how many points are still to come, who
wins, and what area and cults bring at the end. Player 0 is the one whose move
led to the position.

It can also compare all options in a decision in one look at the position before
it; then player 0 is the one to move."""
import json
import subprocess

import torch
import torch.nn as nn
import torch.nn.functional as F

SCALE = 40.0  # points per unit of output
PER_PLAYER, SHARED = 87, 88
PASSED = 58  # of a player: 1 if they have passed, or 2 for the first to pass, 3 ...
OUTLOOK = 2  # per player: the largest area with one more building
GROW, WIN, AREA, CULTS, SIZE = range(5)  # the answers per player
SIZES = 10.0  # buildings per unit of SIZE


class Layout:
    """The map, from the Rust program, so that both sides agree."""

    def __init__(self, exe):
        d = json.loads(subprocess.run([exe, "layout"], capture_output=True, text=True, check=True).stdout)
        self.input, self.record = d["input"], d["record"]
        self.option, self.most, self.decision = d["option"], d["most"], d["decision"]
        self.lands = len(d["land"])
        rc = torch.tensor(d["land"], dtype=torch.float32)
        # Cube coordinates; odd rows are shifted half a hex to the right.
        r, c = rc[:, 0], rc[:, 1]
        q = c - (r - (r % 2)) / 2
        dq, dr = q[:, None] - q[None], r[:, None] - r[None]
        self.distance = torch.stack([dq.abs(), dr.abs(), (dq + dr).abs()]).amax(0)
        self.bridge = torch.zeros(self.lands, self.lands)
        for u, v in d["bridges"]:
            self.bridge[u, v] = self.bridge[v, u] = 1
        self.sail = self.shipping([tuple(x) for x in d["land"]])

    def shipping(self, land):
        """The shipping needed from one land hex to another: the river hexes in
        between. 0 for neighbours, 9 for too far."""
        spots = {(r, c) for r in range(9) for c in range(13 - r % 2)}

        def around(r, c):
            side = (c, c + 1) if r % 2 else (c - 1, c)
            return {(r, c - 1), (r, c + 1), *((q, k) for q in (r - 1, r + 1) for k in side)} & spots

        river, index = spots - set(land), {h: i for i, h in enumerate(land)}
        out = torch.full((len(land), len(land)), 9)
        for h, i in index.items():
            seen = edge = around(*h)
            for k in range(9):
                for x in edge - river:
                    out[i, index[x]] = min(out[i, index[x]], k)
                edge = {y for x in edge & river for y in around(*x)} - seen
                seen = seen | edge
        return out


class Block(nn.Module):
    def __init__(self, dim, heads, hidden):
        super().__init__()
        self.heads = heads
        self.norm1, self.norm2 = nn.LayerNorm(dim), nn.LayerNorm(dim)
        self.qkv = nn.Linear(dim, 3 * dim, bias=False)
        self.out = nn.Linear(dim, dim)
        self.up, self.down = nn.Linear(dim, hidden), nn.Linear(hidden, dim)

    def forward(self, x, bias):
        b, n, d = x.shape
        q, k, v = self.qkv(self.norm1(x)).view(b, n, 3, self.heads, d // self.heads).permute(2, 0, 3, 1, 4)
        a = F.scaled_dot_product_attention(q, k, v, attn_mask=bias)
        x = x + self.out(a.transpose(1, 2).reshape(b, n, d))
        return x + self.down(F.gelu(self.up(self.norm2(x))))


class Chooser(nn.Module):
    """Scores options, described as in `describe` in `src/ai/big.rs`, with what
    the network made of the position. Every option looks at the hexes it changes
    and once at the whole board."""

    CODES, COUNTS, FACTS, CHANGES, SPOTS = 8, 4, 18, 4, 4

    def __init__(self, dim, heads):
        super().__init__()
        self.heads = heads
        self.code = nn.Embedding(120, dim, padding_idx=0)
        self.what = nn.Embedding(64, dim)
        self.facts = nn.Linear(self.COUNTS + self.FACTS + self.CHANGES, dim)
        self.spot, self.state = nn.Linear(dim, dim), nn.Linear(2 * dim, dim)
        self.norm1, self.norm2, self.norm3 = nn.LayerNorm(dim), nn.LayerNorm(dim), nn.LayerNorm(dim)
        self.q, self.kv = nn.Linear(dim, dim, bias=False), nn.Linear(dim, 2 * dim, bias=False)
        self.back = nn.Linear(dim, dim)
        self.up, self.down = nn.Linear(dim, 2 * dim), nn.Linear(2 * dim, dim)
        self.score = nn.Linear(dim, 1)

    def forward(self, t, lands, options):
        """[batch, options] from the tokens and [batch, options, bytes]."""
        b, m, _ = options.shape
        d = t.shape[2]
        n = self.CODES + self.COUNTS + self.FACTS
        facts = options[..., self.CODES : n + self.CHANGES].float()
        facts = torch.cat([facts[..., : -self.CHANGES] / 8, (facts[..., -self.CHANGES :] - 128) / 8], -1)
        spots = options[..., n + self.CHANGES :].long()
        where, what = spots[..., 0::2], spots[..., 1::2]
        hexes = self.spot(t[:, :lands])
        near = hexes.gather(1, (where - 1).clamp(min=0).flatten(1)[..., None].expand(-1, -1, d))
        near = (near.view(b, m, self.SPOTS, d) + self.what(what)) * (where > 0)[..., None]
        x = self.code(options[..., : self.CODES].long()).sum(2) + self.facts(facts) + near.sum(2)
        x = x + self.state(torch.cat([t[:, lands], t[:, lands + 4]], 1))[:, None]
        q = self.q(self.norm1(x)).view(b, m, self.heads, -1).transpose(1, 2)
        k, v = self.kv(t).view(b, t.shape[1], 2, self.heads, -1).permute(2, 0, 3, 1, 4)
        a = F.scaled_dot_product_attention(q, k, v)
        x = x + self.back(a.transpose(1, 2).reshape(b, m, d))
        x = x + self.down(F.gelu(self.up(self.norm2(x))))
        return self.score(self.norm3(x))[..., 0].float()


class Far(nn.Module):
    """How far every free hex is from every player: whether they can build there
    now, and the fewest spades on the way within 1, 2 or 3 actions. An action is
    a step in shipping or a dwelling on the way; the spades for the hex itself
    do not count, those the network sees already."""

    ACTIONS, SPADES = 3, 6  # at most, and spades from 0 up to one less
    SIZE = 4 * (1 + ACTIONS * SPADES)
    MOST_SHIP = [3, 3, 0, 3, 3, 3, 3, 0, 3, 3, 3, 5, 3, 3]
    DWARVES, FAKIRS, GIANTS = 2, 7, 8
    SHIP, SHIPPING, STRONGHOLD = 22, 23, 35  # among the inputs of a player

    def __init__(self, layout):
        super().__init__()
        ways = [layout.sail <= k for k in range(9)] + [layout.distance <= k for k in (2, 3)]
        for name, x in (("ways", torch.stack(ways).float()), ("bridge", layout.bridge.clone()),
                        ("most", torch.tensor(self.MOST_SHIP))):
            self.register_buffer(name, x, persistent=False)

    @torch.no_grad()
    def forward(self, ground, built, spades, players):
        """Terrain and buildings per hex, spades [batch, hex, player] and the
        inputs per player as they are, to [batch, hex, SIZE] of 0 and 1."""
        b, n = ground.shape
        seat, kind = torch.arange(4, device=ground.device), players[..., :14].float()
        known = kind.amax(2) > 0
        kind = kind.argmax(2)
        free = ((built & 7) == 0)[:, None]
        own = (ground[:, None] >> 3 == seat[:, None]) & ~free & known[..., None]
        ends = (built[:, None] >> (4 + seat[:, None]) & 1).float()[:, :, None]
        dig = spades.transpose(1, 2)
        dig = torch.where((kind == self.GIANTS)[..., None] & (dig > 0), 2, dig)[:, :, None]
        ship, shipping = players[..., self.SHIP].long(), players[..., self.SHIPPING].long()
        most, special = self.most[kind], (kind == self.DWARVES) | (kind == self.FAKIRS)
        skip = 9 + ((kind == self.FAKIRS) & (players[..., self.STRONGHOLD] > 0)).long()

        def reached(has, s):
            """From hexes had for at most so many spades, those next to them."""
            ways = self.ways[torch.where(special, skip, (shipping + s).clamp(max=8))]
            x = has.float()
            return (x @ ways + (x * ends) @ self.bridge * ends) > 0

        had = own[:, :, None].expand(b, 4, self.SPADES, n)
        within = torch.zeros(self.ACTIONS + 1, b, 4, self.SPADES, n, dtype=torch.bool, device=ground.device)
        for s in range(self.ACTIONS + 1):
            may, has = (ship + s <= most)[..., None, None] | (s == 0), had
            for k in range(self.ACTIONS + 1 - s):
                near = reached(has, s) & free[:, :, None]
                within[s + k] |= near & may
                for d in range(4):  # a dwelling there costs its spades
                    more = near[:, :, : self.SPADES - d] & (dig == d)
                    has = has | F.pad(more, (0, 0, d, 0))
        within = within.cummax(0).values
        out = torch.cat([within[0, :, :, :1], within[1:].permute(1, 2, 0, 3, 4).flatten(2, 3)], 2)
        return out.flatten(1, 2).transpose(1, 2)


class BigNet(nn.Module):
    def __init__(self, layout, dim=256, layers=8, heads=8, hidden=None, outlook=0, answers=2, chooses=False, far=False, order=False):
        super().__init__()
        self.shape = dict(dim=dim, layers=layers, heads=heads, hidden=hidden or 4 * dim)
        self.shape.update(outlook=outlook, answers=answers, chooses=chooses, far=far, order=order)
        self.outlook = outlook
        self.lands, n = layout.lands, layout.lands + 5
        self.hex = nn.Linear(16 + 30 + 1 + 4 + 4, dim)
        self.place = nn.Parameter(torch.randn(n, dim) * 0.02)
        self.player = nn.Sequential(nn.Linear(PER_PLAYER + outlook, dim), nn.GELU(), nn.Linear(dim, dim))
        self.shared = nn.Sequential(nn.Linear(SHARED, dim), nn.GELU(), nn.Linear(dim, dim))
        self.blocks = nn.ModuleList(Block(dim, heads, self.shape["hidden"]) for _ in range(layers))
        self.norm = nn.LayerNorm(dim)
        self.head = nn.Sequential(nn.Linear(dim, dim), nn.GELU(), nn.Linear(dim, answers))
        if chooses:
            self.chooser = Chooser(dim, heads)
            # Tells the network that player 0 is still to move.
            self.turn = nn.Parameter(torch.zeros(5, dim))
        for m in self.modules():
            if isinstance(m, nn.Linear):
                nn.init.trunc_normal_(m.weight, std=0.02)
                if m.bias is not None:
                    nn.init.zeros_(m.bias)
        for b in self.blocks:
            for m in (b.out, b.down):
                nn.init.normal_(m.weight, std=0.02 / (2 * layers) ** 0.5)
        nn.init.zeros_(self.head[2].weight)
        if far:
            self.far, self.farther = Far(layout), nn.Linear(Far.SIZE, dim, bias=False)
            nn.init.zeros_(self.farther.weight)
        if order:  # of passing, which is that of the next round
            self.passes = nn.Linear(4, dim, bias=False)
            nn.init.zeros_(self.passes.weight)
        if chooses:
            nn.init.zeros_(self.chooser.score.weight)
            for m in (self.chooser.code, self.chooser.what):
                nn.init.normal_(m.weight, std=0.02)
            with torch.no_grad():
                self.chooser.code.weight[0] = 0
        # Who looks at whom, learned per layer and head. It starts with half of
        # the heads looking nearby, so the map need not be discovered.
        near = torch.zeros(layers, heads, n, n)
        for h in range(heads // 2):
            near[:, h, : self.lands, : self.lands] = -layout.distance * (0.25 * 2 ** (h % 3)) + layout.bridge
        self.near = nn.Parameter(near)
        # Spades between two colours; the eighth is a player without a faction.
        c = torch.arange(8)
        d = (c[:, None] - c[None]).abs()
        d = torch.minimum(d, 7 - d)
        d[7], d[:, 7] = 0, 0
        self.register_buffer("wheel", F.one_hot(d, 4).float(), persistent=False)
        self.register_buffer("steps", d, persistent=False)
        self.register_buffer("scale", torch.ones(4 * PER_PLAYER + SHARED))

    def set_scale(self, x):
        """Largest values seen of every dense input, to bring them to about 1."""
        n = 3 * self.lands + 4
        self.scale.copy_(1 / x[:, n : n + len(self.scale)].float().amax(0).clamp(min=1))
        # The same for all players.
        p = self.scale[: 4 * PER_PLAYER].view(4, -1)
        p.copy_(p.amin(0).expand(4, -1).clone())
        p[:, PASSED] = 1

    def grown(self, layout, far=False, order=False):
        """The same network with the outlook as input, all five answers and the
        part that compares options. It starts out ignoring the first, with zeros
        for new answers and with every option equal."""
        new = BigNet(layout, **{**self.shape, "outlook": OUTLOOK, "answers": 5, "chooses": True,
                                 "far": far or self.shape.get("far", False),
                                 "order": order or self.shape.get("order", False)})
        new.to(self.place.device)
        old, state = self.state_dict(), new.state_dict()
        for k, v in state.items():
            if k not in old:
                continue
            if v.shape == old[k].shape:
                v.copy_(old[k])
            else:
                v.zero_()
                v[tuple(slice(n) for n in old[k].shape)] = old[k]
        new.load_state_dict(state)
        return new

    def forward(self, x):
        """[batch, player, answer]: points / SCALE, for WIN a logit."""
        t = self.tokens(x)
        return self.head(t[:, self.lands : self.lands + 4]).float()

    def before(self, x):
        """What it makes of a position in which player 0 is to move; for
        `chooser`."""
        return self.tokens(x, True)

    def tokens(self, x, to_move=False):
        n = self.lands
        ground, built, reach = x[:, :n].long(), x[:, n : 2 * n].long(), x[:, 2 * n : 3 * n]
        home, dense = x[:, 3 * n : 3 * n + 4].long(), x[:, 3 * n + 4 :].float()
        whole = dense[:, : 4 * PER_PLAYER].view(-1, 4, PER_PLAYER)
        place = whole[..., PASSED, None] == 2 + torch.arange(4, device=x.device)
        whole[..., PASSED] = whole[..., PASSED].clamp(max=1)
        dense, more = dense[:, : len(self.scale)] * self.scale, dense[:, len(self.scale) :] / 16
        spades = self.wheel[(ground & 7)[:, :, None], home[:, None, :]].flatten(2)
        what = F.one_hot((ground >> 3) * 6 + (built & 7), 30)
        bits = torch.arange(4, device=x.device)
        town = (built >> 3 & 1)[..., None]
        bridge = built[..., None] >> (4 + bits) & 1
        reach = reach[..., None].long() >> bits & 1
        hexes = self.hex(torch.cat([spades, what, town, bridge, reach], -1).to(spades.dtype))
        if self.shape["far"]:
            spades_away = self.steps[(ground & 7)[:, :, None], home[:, None, :]]
            far = self.far(ground, built, spades_away, whole)
            hexes = hexes + self.farther(far.to(hexes.dtype))
        players = dense[:, : 4 * PER_PLAYER].view(-1, 4, PER_PLAYER)
        if self.outlook:
            players = torch.cat([players, more.view(-1, 4, self.outlook)], 2)
        players = self.player(players)
        if self.shape["order"]:
            players = players + self.passes(place.to(players.dtype))
        shared = self.shared(dense[:, 4 * PER_PLAYER :])[:, None]
        t = torch.cat([hexes, players, shared.to(players.dtype)], 1) + self.place
        if to_move:
            t = torch.cat([t[:, :n], t[:, n:] + self.turn], 1)
        for block, near in zip(self.blocks, self.near):
            t = block(t, near.to(t.dtype))
        return self.norm(t)
