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

from boards import SLOTS, WAYS, Atlas

SCALE = 40.0  # points per unit of output
PER_PLAYER, SHARED = 87, 88
PASSED = 58  # of a player: 1 if they have passed, or 2 for the first to pass, 3 ...
OUTLOOK = 2  # per player: the largest area with one more building
NEWS_PLAYER, NEWS_SHARED = 5, 11  # the extra tiles, special landscapes and turn order, see `big.rs`
TOWN_PLAYER = 16  # how strong towns are and who can found one, see `towns.rs`; also a byte per land hex
GROW, WIN, AREA, CULTS, SIZE = range(5)  # the answers per player
SIZES = 10.0  # buildings per unit of SIZE


class Layout:
    """The map, from the Rust program, so that both sides agree."""

    MAPS = "original", "fire-ice-1", "fire-ice-2", "loon-lakes", "fjords"  # by number

    def __init__(self, exe, map=None, wide=False, boards=None):
        """`exe` is the program to ask, or what it said. With `wide` positions
        of all maps have one size, and it has an `atlas` of the real ones and the
        random ones in the file `boards`."""
        d = exe
        if not isinstance(exe, dict):
            ask = [exe, "layout"] + (["--map", map] if map else []) + ["--wide"] * wide
            d = json.loads(subprocess.run(ask, capture_output=True, text=True, check=True).stdout)
        self.input, self.record = d["input"], d["record"]
        self.option, self.most, self.decision = d["option"], d["most"], d["decision"]
        self.towns = d.get("towns", 0)  # bytes about towns after the news; older programs don't have those
        self.lesson = d.get("lesson")  # `Taught` in big.rs; older programs don't have those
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
        self.land, self.river = [tuple(x) for x in d["land"]], {tuple(x) for x in d["river"]}
        self.sail = self.shipping(self.land, self.river)
        self.slots, self.start, self.number = d.get("slots", self.lands), d.get("start"), d.get("map", 0)
        self.atlas = Atlas([Layout(exe, m) for m in self.MAPS], boards) if wide else None

    def pairs(self):
        """What every two hexes are to each other, wherever they lie: the
        distance, the shipping needed, whether a bridge fits, and how many rows
        and half columns lie between them. [pairs, facts] of 0 and 1."""
        r, c = torch.tensor(self.land).T
        x = 2 * c + r % 2
        down, right = r[:, None] - r[None], x[:, None] - x[None]
        one = lambda v, n: F.one_hot(v.long().clamp(0, n - 1).flatten(), n)
        step = one((down + 9) * 60 + right + 30, 19 * 60)
        return torch.cat([one(self.distance, 14), one(self.sail, 10), one(self.bridge, 2), step], 1).float()

    def shipping(self, land, river):
        """The shipping needed from one land hex to another: the river hexes in
        between. 0 for neighbours, 9 for too far."""
        spots = river | set(land)

        def around(r, c):
            side = (c, c + 1) if r % 2 else (c - 1, c)
            return {(r, c - 1), (r, c + 1), *((q, k) for q in (r - 1, r + 1) for k in side)} & spots

        index = {h: i for i, h in enumerate(land)}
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
    OLD, ALL = 120, 130  # moves without and with the extra tiles and special landscapes
    # For networks that do not know those moves: what comes closest, or nothing.
    # Taking the tenth card, passing with it, a landscape, one with a sandstorm,
    # a coin instead of power, points for a town, or steps on a cult for it.
    CLOSEST = 0, 0, 27, 76, 84, 0, 106, 107, 108, 109

    def __init__(self, dim, heads, news=False, maps=False):
        super().__init__()
        self.heads, self.news, self.maps = heads, news, maps
        self.code = nn.Embedding(self.ALL if news else self.OLD, dim, padding_idx=0)
        self.register_buffer("closest", torch.tensor([*range(self.OLD), *self.CLOSEST]), persistent=False)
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
        mask = (t[:, None, None, :, 0] != 0) if self.maps else None  # nothing where there is no hex
        n = self.CODES + self.COUNTS + self.FACTS
        facts = options[..., self.CODES : n + self.CHANGES].float()
        facts = torch.cat([facts[..., : -self.CHANGES] / 8, (facts[..., -self.CHANGES :] - 128) / 8], -1)
        spots = options[..., n + self.CHANGES :].long()
        where, what = spots[..., 0::2], spots[..., 1::2]
        codes = options[..., : self.CODES].long()
        if not self.news:  # a landscape is a dwelling, and one on a river nowhere
            codes = self.closest[codes]
            where = where * (what != 63)
            what = torch.where(what >= 56, what - 48, what)
        hexes = self.spot(t[:, :lands])
        near = hexes.gather(1, (where - 1).clamp(min=0).flatten(1)[..., None].expand(-1, -1, d))
        near = (near.view(b, m, self.SPOTS, d) + self.what(what)) * (where > 0)[..., None]
        x = self.code(codes).sum(2) + self.facts(facts) + near.sum(2)
        x = x + self.state(torch.cat([t[:, lands], t[:, lands + 4]], 1))[:, None]
        q = self.q(self.norm1(x)).view(b, m, self.heads, -1).transpose(1, 2)
        k, v = self.kv(t).view(b, t.shape[1], 2, self.heads, -1).permute(2, 0, 3, 1, 4)
        a = F.scaled_dot_product_attention(q, k, v, attn_mask=mask)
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


class Sites(nn.Module):
    """What a network that plays on any map makes of the map: something to add
    to every hex, and who looks at whom. In the place of `place` and `near`."""

    def __init__(self, atlas, dim, layers, heads):
        super().__init__()
        self.layers, self.heads = layers, heads
        self.around = nn.Sequential(nn.Linear(Atlas.FACTS, dim), nn.GELU(), nn.Linear(dim, dim))
        self.ways = nn.Parameter(torch.zeros(WAYS, layers * heads))  # hexes at hexes
        self.fro = nn.Linear(Atlas.FACTS, layers * heads, bias=False)  # at a hex like this
        # The players and the shared token: hexes at them, they at hexes and at
        # each other.
        self.over, self.back = nn.Parameter(torch.zeros(layers, heads, 5)), nn.Parameter(torch.zeros(layers, heads, 5))
        self.among = nn.Parameter(torch.zeros(layers, heads, 5, 5))
        self.register_buffer("scale", torch.ones(Atlas.FACTS))
        # What a network knew by heart of the original map, on top of all this
        # while it unlearns that, see `anymap.py`.
        self.by_heart = False
        self.see(atlas)

    def see(self, atlas):
        """From now on numbers of maps are those of this atlas."""
        for name in ("pair", "facts", "count"):
            self.register_buffer(name, getattr(atlas, name), persistent=False)

    def forward(self, which):
        """For numbers of maps [batch]: [batch, hexes, dim], who looks at whom
        [layers, batch, heads, tokens, tokens], and which hexes there are."""
        b = len(which)
        facts = self.facts[which].float() * self.scale
        real = torch.arange(SLOTS, device=which.device) < self.count[which][:, None]
        place = self.around(facts)
        split = lambda x: x.view(*x.shape[:-1], self.layers, self.heads)
        # In 16 bits if the rest is: this is by far the largest thing there is.
        small = lambda x: x.to(place.dtype)
        land = split(F.embedding(self.pair[which].int(), small(self.ways))).permute(3, 0, 4, 1, 2)
        fro = split(self.fro(facts)).permute(2, 0, 3, 1)[:, :, :, None] + self.back[:, None, :, :, None]
        to = self.over[:, None, :, None].expand(-1, b, -1, SLOTS, -1)
        among = self.among[:, None].expand(-1, b, -1, -1, -1)
        near = torch.cat([torch.cat([land, small(to)], 4), torch.cat([small(fro), small(among)], 4)], 3)
        if self.by_heart:
            known = (which == 0).float() * self.heart
            place = place + small(known[:, None, None] * self.place0)
            near = near + small(known[None, :, None, None, None] * self.near0[:, None])
        nowhere = F.pad(~real, (0, 5))[None, :, None, None]
        return place, near.masked_fill(nowhere, -1e4), real


class BigNet(nn.Module):
    one_map = False  # with `maps`: whether all positions of a batch are on the same one, which saves much memory
    def __init__(self, layout, dim=256, layers=8, heads=8, hidden=None, outlook=0, answers=2, chooses=False, far=False, order=False, news=False, maps=False, towns=False):
        super().__init__()
        self.shape = dict(dim=dim, layers=layers, heads=heads, hidden=hidden or 4 * dim)
        self.shape.update(outlook=outlook, answers=answers, chooses=chooses, far=far, order=order, news=news, maps=maps, towns=towns)
        self.outlook = outlook
        self.slots = layout.slots  # hexes in a position, some of them perhaps empty
        self.lands = SLOTS if maps else layout.lands
        n = self.lands + 5
        self.hex = nn.Linear(16 + 30 + 1 + 4 + 4, dim)
        self.place = nn.Parameter(torch.randn(5 if maps else n, dim) * 0.02)
        self.player = nn.Sequential(nn.Linear(PER_PLAYER + outlook, dim), nn.GELU(), nn.Linear(dim, dim))
        self.shared = nn.Sequential(nn.Linear(SHARED, dim), nn.GELU(), nn.Linear(dim, dim))
        self.blocks = nn.ModuleList(Block(dim, heads, self.shape["hidden"]) for _ in range(layers))
        self.norm = nn.LayerNorm(dim)
        self.head = nn.Sequential(nn.Linear(dim, dim), nn.GELU(), nn.Linear(dim, answers))
        if chooses:
            self.chooser = Chooser(dim, heads, news, maps)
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
        if news:
            self.landmarks = nn.Linear(2, dim, bias=False)
            self.news_player = nn.Linear(NEWS_PLAYER, dim, bias=False)
            self.news_shared = nn.Linear(NEWS_SHARED, dim, bias=False)
            for m in (self.landmarks, self.news_player, self.news_shared):
                nn.init.zeros_(m.weight)
        if towns:
            # Of every hex the power and the buildings of its group, or for an empty one
            # of what a dwelling would join; that adds up with the rest of the hex.
            self.groups = nn.Embedding(2 * (32 + 8), dim)
            self.town_player = nn.Sequential(nn.Linear(TOWN_PLAYER, dim), nn.GELU(), nn.Linear(dim, dim))
            nn.init.zeros_(self.groups.weight)
            nn.init.zeros_(self.town_player[2].weight)
            nn.init.zeros_(self.town_player[2].bias)
        if chooses:
            nn.init.zeros_(self.chooser.score.weight)
            for m in (self.chooser.code, self.chooser.what):
                nn.init.normal_(m.weight, std=0.02)
            with torch.no_grad():
                self.chooser.code.weight[0] = 0
        # Who looks at whom, learned per layer and head. It starts with half of
        # the heads looking nearby, so the map need not be discovered.
        if maps:
            self.sites = Sites(layout.atlas, dim, layers, heads)
        else:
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

    def grown(self, layout, far=False, order=False, news=False, towns=False):
        """The same network with the outlook as input, all five answers and the
        part that compares options. It starts out ignoring the first, with zeros
        for new answers and with every option equal. With `news` it also gets
        the extra tiles, special landscapes and turn order as inputs, which it
        ignores at first; new moves begin as what is most like them."""
        if self.shape.get("maps"):  # made from one that has all of it
            towns = towns or self.shape.get("towns", False)
            new = BigNet(layout, **{**self.shape, "towns": towns}).to(self.place.device)
            # What is missing is only what begins without effect.
            new.load_state_dict({**new.state_dict(), **self.state_dict()})
            return new
        new = BigNet(layout, **{**self.shape, "outlook": OUTLOOK, "answers": 5, "chooses": True,
                                 "far": far or self.shape.get("far", False),
                                 "order": order or self.shape.get("order", False),
                                 "news": news or self.shape.get("news", False)})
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
        if new.shape["news"] and not self.shape.get("news") and self.shape["chooses"]:
            with torch.no_grad():
                code, what = new.chooser.code.weight, new.chooser.what.weight
                code[Chooser.OLD :] = code[list(Chooser.CLOSEST)]
                code[120] = code[16:25].mean(0)  # the tenth card: like any other
                code[121] = code[64:73].mean(0)
                code[103:106] = code[98:103].mean(0)  # the extra town tiles, too
                what[56:63], what[63] = what[8:15].clone(), 0
        return new

    @torch.no_grad()
    def anywhere(self, layout):
        """The same network with the map as an input. What it knew by heart of
        the original one is split: what follows from how hexes lie, and the
        rest, which goes on top as far as `sites.heart` says. With 1 its answers
        are the same as before."""
        new = BigNet(layout, **{**self.shape, "maps": True}).to(self.place.device)
        state, old = new.state_dict(), self.state_dict()
        for k in state:
            if k in old and k != "place":
                state[k].copy_(old[k])
        n, s = self.lands, new.sites
        near, place = old["near"].float(), old["place"]
        new.place.copy_(place[n:])
        s.scale.copy_(1 / s.facts.float().amax((0, 1)).clamp(min=1))
        nn.init.zeros_(s.around[2].weight)
        nn.init.zeros_(s.fro.weight)
        s.around[2].bias.copy_(place[:n].mean(0))
        s.over.copy_(near[:, :, :n, n:].mean(2))
        s.back.copy_(near[:, :, n:, :n].mean(3))
        s.among.copy_(near[:, :, n:, n:])
        # First a rule for distance, shipping and bridges apart, then what
        # every way had besides that, as far as there are enough of them.
        way = s.pair[0, :n, :n].long().flatten()
        table = near[:, :, :n, :n].flatten(2).flatten(0, 1).T
        every = torch.arange(WAYS, device=way.device)
        parts = torch.cat([F.one_hot(every // 16, WAYS // 16), F.one_hot(every // 2 % 8, 8), F.one_hot(every % 2, 2)], 1).float()
        a, mean = parts[way], table.mean(0)
        rule = torch.linalg.solve(a.T @ a + 0.3 * torch.eye(a.shape[1], device=a.device), a.T @ (table - mean))
        out = parts @ rule + mean
        left, many = torch.zeros_like(out), torch.bincount(way, minlength=WAYS)[:, None]
        left.index_add_(0, way, table - out[way])
        s.ways.copy_(out + left / (many + 3))
        s.register_buffer("place0", place.new_zeros(SLOTS, place.shape[1]), persistent=False)
        s.register_buffer("near0", near.new_zeros(*near.shape[:2], SLOTS + 5, SLOTS + 5), persistent=False)
        s.register_buffer("heart", near.new_ones(()), persistent=False)
        s.place0[:n] = place[:n] - place[:n].mean(0)
        guess = s(torch.zeros(1, dtype=torch.long, device=way.device))[1][:, 0].float()
        at = torch.cat([torch.arange(n), torch.arange(SLOTS, SLOTS + 5)]).to(way.device)
        s.near0[:, :, at[:, None], at] = near - guess[:, :, at[:, None], at]
        s.by_heart = True
        return new.eval()

    @torch.no_grad()
    def moved(self, old, new):
        """The same network for another map, without learning anything. It knows
        its own map by heart in two places: `place`, what is special about every
        hex, and `near`, who looks at whom. On another map every hex gets the
        average of the first. For the second, whatever depends only on how two
        hexes lie towards each other is worked out from the old map and filled
        in on the new one. If only the colours differ, nothing changes: those
        are inputs."""
        if self.shape.get("maps"):
            return self
        if (old.land, old.river) == (new.land, new.river):
            net = BigNet(new, **self.shape)
            net.load_state_dict(self.state_dict())
            return net.to(self.place.device).train(self.training)
        n, k = self.lands, new.lands
        state = {name: v.detach().cpu().clone() for name, v in self.state_dict().items()}
        near, place = state["near"].float(), state["place"]
        table = near[:, :, :n, :n].flatten(2).flatten(0, 1).T  # [pairs, layers * heads]
        mean, a, b = table.mean(0), old.pairs(), new.pairs()
        # Exact steps count only for what distance, shipping and bridges leave
        # unexplained: there are many, and few pairs to learn each from.
        doubt = torch.full((a.shape[1],), 3.0)
        doubt[:26] = 0.3
        rule = torch.linalg.solve(a.T @ a + doubt.diag(), a.T @ (table - mean))
        out = near.new_zeros(*near.shape[:2], k + 5, k + 5)
        out[:, :, :k, :k] = (b @ rule + mean).T.view(*near.shape[:2], k, k)
        out[:, :, :k, k:] = near[:, :, :n, n:].mean(2, keepdim=True)
        out[:, :, k:, :k] = near[:, :, n:, :n].mean(3, keepdim=True)
        out[:, :, k:, k:] = near[:, :, n:, n:]
        state["near"] = out.to(state["near"].dtype)
        state["place"] = torch.cat([place[:n].mean(0, keepdim=True).expand(k, -1), place[n:]])
        net = BigNet(new, **self.shape)
        net.load_state_dict(state)
        return net.to(self.place.device).train(self.training)

    def forward(self, x):
        """[batch, player, answer]: points / SCALE, for WIN a logit."""
        t = self.tokens(x)
        return self.head(t[:, self.lands : self.lands + 4]).float()

    def before(self, x):
        """What it makes of a position in which player 0 is to move; for
        `chooser`."""
        return self.tokens(x, True)

    def tokens(self, x, to_move=False):
        n, s = self.lands, self.slots
        ground, built, reach = x[:, :n].long(), x[:, s : s + n].long(), x[:, 2 * s : 2 * s + n]
        home, dense = x[:, 3 * s : 3 * s + 4].long(), x[:, 3 * s + 4 :].float()
        whole = dense[:, : 4 * PER_PLAYER].view(-1, 4, PER_PLAYER)
        place = whole[..., PASSED, None] == 2 + torch.arange(4, device=x.device)
        whole[..., PASSED] = whole[..., PASSED].clamp(max=1)
        news = dense[:, len(self.scale) + 4 * OUTLOOK :]  # nothing in positions from before
        dense, more = dense[:, : len(self.scale)] * self.scale, dense[:, len(self.scale) : len(self.scale) + 4 * OUTLOOK] / 16
        spades = self.wheel[(ground & 7)[:, :, None], home[:, None, :]].flatten(2)
        what = F.one_hot((ground >> 3 & 7) * 6 + (built & 7), 30)
        bits = torch.arange(4, device=x.device)
        town = (built >> 3 & 1)[..., None]
        bridge = built[..., None] >> (4 + bits) & 1
        reach = reach[..., None].long() >> bits & 1
        hexes = self.hex(torch.cat([spades, what, town, bridge, reach], -1).to(spades.dtype))
        if self.shape["news"]:
            marks = torch.stack([ground >> 6 & 1, ground >> 7 & 1], -1)
            hexes = hexes + self.landmarks(marks.to(hexes.dtype))
        if self.shape["far"]:
            spades_away = self.steps[(ground & 7)[:, :, None], home[:, None, :]]
            far = self.far(ground & 63, built, spades_away, whole)
            hexes = hexes + self.farther(far.to(hexes.dtype))
        players = dense[:, : 4 * PER_PLAYER].view(-1, 4, PER_PLAYER)
        if self.outlook:
            players = torch.cat([players, more.view(-1, 4, self.outlook)], 2)
        players = self.player(players)
        if self.shape["order"]:
            players = players + self.passes(place.to(players.dtype))
        shared = self.shared(dense[:, 4 * PER_PLAYER :])[:, None]
        if self.shape["news"]:
            each, rest = news[:, : 4 * NEWS_PLAYER], news[:, 4 * NEWS_PLAYER : 4 * NEWS_PLAYER + NEWS_SHARED]
            players = players + self.news_player(each.view(-1, 4, NEWS_PLAYER).to(players.dtype))
            shared = shared + self.news_shared(rest.to(shared.dtype))[:, None]
        if self.shape.get("towns"):
            at = 3 * s + 4 + len(self.scale) + 4 * OUTLOOK + 4 * NEWS_PLAYER + NEWS_SHARED
            group, each = x[:, at : at + n].int(), x[:, at + s : at + s + 4 * TOWN_PLAYER]
            empty = 40 * ((built & 7) == 0)
            marks = self.groups(empty + (group & 31)) + self.groups(empty + 32 + (group >> 5))
            hexes = hexes + marks.to(hexes.dtype) * (group > 0)[..., None]
            players = players + self.town_player(each.reshape(-1, 4, TOWN_PLAYER).to(players.dtype) / 8)
        if self.shape.get("maps"):
            which = x[:, -4].long() + 256 * x[:, -3].long() + 65536 * x[:, -2].long()
            place, nears, real = self.sites(which[:1] if self.one_map else which)
            t = torch.cat([hexes + place, torch.cat([players, shared.to(players.dtype)], 1) + self.place], 1)
        else:
            t, nears = torch.cat([hexes, players, shared.to(players.dtype)], 1) + self.place, self.near
        if to_move:
            t = torch.cat([t[:, :n], t[:, n:] + self.turn], 1)
        for block, near in zip(self.blocks, nears):
            t = block(t, near.to(t.dtype))
        t = self.norm(t)
        return t * F.pad(real, (0, 5), value=True)[..., None] if self.shape.get("maps") else t
