"""Turns a finished game on Board Game Arena into a saved game of our board.

Save the page of the finished game from the browser (Ctrl+S, "Webpage, Complete")
with the whole move list in it and the site in Dutch. Nothing is fetched from
the site: its terms forbid programs that do. Then, with the page or its folder:

    board.exe --port 7901 --bot greedy
    big/.venv/Scripts/python.exe big/bga.py PAGE.html games/NAME.json --port 7901

The moves are played on that board, as a person would enter them, so the rules
are checked too. Hexes have the same names there as here. The log does not say which bonus cards were taken: those that
fit the coins, income, actions and points that it does give are tried. After
every turn the points of all players must be those of the log. No names of players
end up in the saved game. A line of the log that is not known here stops it."""
import argparse
import html
import json
import re
import urllib.request
from collections import Counter, namedtuple
from pathlib import Path

# In our order of the factions, as the site calls them in Dutch.
FACTIONS = "Alchemisten Moeraswezens Dwergen Ingenieurs Halflingen Cultisten Nomaden Fakirs Reuzen Chaostovenaars Zeewezens Meerminnen Heksen Auren".split()
COLORS = {"desert": "yellow", "plains": "brown", "swamp": "black", "lakes": "blue", "forest": "green", "mountains": "gray", "wasteland": "red"}
CULTS = {"Vuur": "fire", "Water": "water", "Aarde": "earth", "Lucht": "air"}
BUILDINGS = {"Handelshuis": "trading house", "Tempel": "temple", "Volkburcht": "stronghold", "Heiligdom": "sanctuary"}
# The numbers of the site for its tiles, in our order.
ROUNDS = [int(k) - 1 for k in "7 8 1 6 2 4 5 3 9".split()]
CARDS = [int(k) - 1 for k in "5 6 3 4 2 9 8 1 7 10".split()]
SPADE_CARD, CULT_CARD = 0, 1
POINT_CARDS = {5, 6, 8, 9}
TOWNS = {5: 0, 6: 1, 7: 2, 8: 3, 9: 4, 2: 5, 4: 6, 11: 7}
POWER = [(r"om \[1 Priests\] te verzamelen", "1 priest"), (r"om \[2 Workers\] te verzamelen", "2 workers"), (r"om \[7 Coins\] te verzamelen", "7 coins")]
POWER += [(r"om \[1 Spades\] te krijgen", "1 spade"), (r"om \[2 Spades\] te krijgen", "2 spades")]

Line = namedtuple("Line", "move who text")


# ----------------------------------------------------------------- the page

def page_of(path):
    """The part of a saved page that has the game in it: a file of its own."""
    path = Path(path)
    beside = [path, path.with_name(path.stem + "_files") / "terramystica.html", path / "terramystica.html"]
    for p in beside:
        if p.is_file():
            text = p.read_text("utf-8", errors="replace")
            if 'id="logs"' in text and "completesetup(" in text:
                return text
    raise SystemExit(f"no game found in {path} or the folder next to it")


def lines_of(page):
    """The log, oldest first. Amounts become [3 Workers], kinds of ground [ forest]."""
    parts = re.split(r'(?=<div class="log [^"]*" id="log_\d+")', page[page.index('id="logs"'):])[1:]
    out = []
    for p in parts:
        number = int(re.search(r'id="log_(\d+)"', p)[1])
        move = re.search(r'data-move-id="(\d+)"', p[:300])
        p = re.sub(r'<div class="timestamp">.*?</div>', "", p[p.index('<div class="roundedbox">'):])
        if move:
            p = re.sub(r'<div class="tmlogs_icon" title="([^"]*)">\s*<div class="[^"]*"[^>]*>([^<]*)</div>\s*</div>', r"[\2 \1]", p)
            text = html.unescape(re.sub(r"<[^>]*>", "", re.sub(r"<!--.*?-->", "", p)))
            out.append((number, int(move[1]), re.sub(r"\s+", " ", text).strip()))
    return [(m, t) for _, m, t in sorted(out)]


def start_of(page):
    """What the page knew when it began, and who was looking at it."""
    at = page.index("completesetup(")
    me = re.search(r'completesetup\(\s*"[^"]*",\s*"[^"]*",\s*\d+,\s*(\d+)', page[at:])[1]
    return json.JSONDecoder().raw_decode(page[page.index('{"game_version"', at):])[0], me


# ------------------------------------------------------------------ the log

def without_cancelled(lines):
    """Leaves out what a player took back, with the power others got from it."""
    out = []
    for x in lines:
        if "annuleert zijn/haar zet" not in x.text:
            out.append(x)
            continue
        mine = lambda y: y.who == x.who and not is_power(y.text)
        k = len(out)
        while k and (mine(out[k - 1]) or is_power(out[k - 1].text)):
            k -= 1
        tail = out[k:]
        # Cancelling goes back to the last thing that was over.
        over = [i for i, y in enumerate(tail) if mine(y) and "weigert Conversies" in y.text]
        cut = over[-1] + 1 if over else 0
        gone = {h for y in tail[cut:] if mine(y) for h in hexes(y.text)}
        keep = [y for y in tail[cut:] if not mine(y) and not gone & set(hexes(y.text))]
        out = out[:k] + tail[:cut] + keep
    return out


def is_power(text):
    return "via gebouwen" in text or "Krachtwinst door Gebouwen" in text


def hexes(text):
    return re.findall(r"\[((?:R~)?[A-I]\d+)\]", text)


def points_in(text):
    n = sum(int(k) for k in re.findall(r"\[(\d+) VP\]", text))
    return -n if "betaalt [" in text and "en krijgt" in text else n


class Turn:
    """What one player did in a row: moves as our board writes them."""

    def __init__(self, who):
        self.who, self.moves, self.points, self.acted = who, [], 0, None
        self.card = None  # coins on the bonus card taken, once passed
        self.passed = self.card_points = self.cults = False


def conversions(text):
    """`besteedt` power, priests and workers for workers and coins."""
    spent, got = text.split("ontvangt:")
    power, priests, workers = (int(re.search(rf"\[(\d+) {w}\]", spent)[1]) for w in ("Power", "Priests", "Workers"))
    to_priest, made, coins = (int(re.search(rf"\[(\d+) {w}\]", got)[1]) for w in ("Priests", "Workers", "Coins"))
    from_power = made - priests
    if from_power < 0 or power != 5 * to_priest + 3 * from_power + coins - workers:
        raise SystemExit(f"these conversions don't add up: {text}")
    out = ["convert 5 power to 1 priest"] * to_priest + ["convert 1 priest to 1 worker"] * priests
    out += ["convert 3 power to 1 worker"] * from_power + ["convert 1 power to 1 coin"] * (coins - workers)
    return out + ["convert 1 worker to 1 coin"] * workers


class Log:
    def __init__(self, page):
        data, me = start_of(page)
        self.names = {p["name"]: k for k, p in data["players"].items()}
        spaces = data["board_terrain_spaces"].values()
        self.ground = {(int(s["bts_y"]), int(s["bts_x"])): s["bts_terrain"] for s in spaces}
        self.rounds = [ROUNDS.index(int(t["scoring_type"]) - 1) for _, t in by_number(data["scoring_tiles"])]
        self.cards = [CARDS.index(int(t["bonus_type"]) - 1) for _, t in by_number(data["bonus_cards"])]
        raw = lines_of(page)
        text = "\n".join(t for _, t in raw)
        self.extra = "Mini-uitbreidingen: Aan" in text
        for what in ("Landschapsuitbreiding", "Vuur en IJs - Eindwaarderingstegels", "Vuur en IJs - Volken"):
            if f"{what}: Aan" in text:
                raise SystemExit(f"{what} can't be read yet")
        seats, self.points = {}, {}
        for name, faction, seat in re.findall(r"^(.*) selecteerde het volk (.+?) op .* positie #(\d)$", text, re.M):
            seats[faction] = (int(seat) - 1, name)
        self.seat = {name: seat for seat, name in seats.values()}
        for name, faction, vp in re.findall(r"^(.*) speelt het (.+?)-Volk \(met \[(\d+) VP\] Start-OP\)$", text, re.M):
            self.seat[name], self.points[seats[faction][0]] = seats[faction][0], int(vp)
        self.factions = [FACTIONS.index(f) for f, _ in sorted(seats.items(), key=lambda s: s[1])]
        self.points = [self.points.get(k, 20) for k in range(4)]
        self.human = next(s for n, s in self.seat.items() if self.names[n] == me)
        lines = [Line(m, self.who(t), t) for m, t in raw]
        begin = next(k for k, x in enumerate(lines) if "plaatst een Nederzetting" in x.text)
        end = next(k for k, x in enumerate(lines) if "Eindwaardering ~" in x.text)
        self.final = Counter({k: 0 for k in range(4)})
        for x in lines[end:]:
            if x.who is not None:
                self.final[x.who] += points_in(x.text)
        self.read(without_cancelled(lines[begin:end]))

    def who(self, text):
        for name, seat in self.seat.items():
            if text.startswith(name + " "):
                return seat

    def read(self, lines):
        """`turns` in order; `power` has per hex and player what they did with the
        offers there; `income` per round what everyone got at its start."""
        self.turns, self.power, self.income = [], {}, []
        turn, held, between = None, [], False
        for x in lines:
            t = x.text
            if x.who is None:
                turn, held = None, []
                if "Opschoonfase" in t or "Inkomensfase" in t:
                    if not between:
                        self.income.append([Counter() for _ in range(4)])
                    between = True
                elif "Actiefase" in t:
                    between = False
                elif not re.search("Overgebleven Bonuskaarten|laatste ronde", t):
                    raise SystemExit(f"unknown line: {t}")
                continue
            if is_power(t):
                if "begrensd" not in t:
                    yes = "weigert kracht" not in t
                    offers = self.power.setdefault((hexes(t)[0], x.who), [])
                    offers.append((yes, points_in(t)))
                continue
            if between and re.search(r"\((Inkomen|Elementenbonus|Cult bonus|Elementbonus)\)", t):
                for n, what in re.findall(r"\[(\d+) (\w+)\]", t):
                    self.income[-1][x.who][what] += int(n)
                continue
            if turn is None or turn.who != x.who:
                turn = Turn(x.who)
                turn.cults = between
                self.turns.append(turn)
            moves, main = self.moves(t, turn)
            new = main and turn.acted is not None and (x.move != turn.acted or turn.passed)
            if new:
                # Conversions with the same number belong to what comes after.
                mine = held if held and held[0][0] == x.move else []
                if mine:
                    del turn.moves[len(turn.moves) - sum(len(m) for _, m in mine):]
                turn = Turn(x.who)
                turn.moves = [m for _, ms in mine for m in ms]
                self.turns.append(turn)
            if main:
                turn.acted, held = x.move, []
                if t.find(" past") >= 0:
                    turn.passed = True
            elif moves and re.match(r"(convert|burn)", moves[0]):
                held.append((x.move, moves))
            if "kiest 1" in t:
                coins = re.search(r"\[(\d+) Coins\]", t)
                turn.card = int(coins[1]) if coins else 0
            if "(Bonuskaart)" in t:
                turn.card_points = True
            turn.points += points_in(t)
            turn.moves += moves

    def moves(self, t, turn):
        """The moves of a line, and whether it begins an action."""
        at = hexes(t)
        cult = next((c for k, c in CULTS.items() if f"Element {k}" in t), None)
        if m := re.search(r"offert \[(\d+) Power\] in schaal 2", t):
            return ["burn 1 power"] * int(m[1]), False
        if "aantal Conversies uit" in t:
            return conversions(t), False
        if "plaatst een Nederzetting" in t:
            return [f"place {at[0]}"], True
        if "kiest 1" in t:
            return ["card"], turn.acted is None
        if re.search(r" past( en wordt de startspeler in de volgende ronde)?$", t):
            return [], True
        if m := re.search(r"op tot een (\w+) voor", t):
            return [f"upgrade {at[0]} to {BUILDINGS[m[1]]}"], True
        if "transformeert een terreinveld" in t:
            color = COLORS[re.findall(r"\[ (\w+)\]", t)[1]]
            first = ["stronghold: 2 spades"] if "(Burcht van de Reuzen)" in t else []
            first += ["bonus card spade"] if "(Bonuskaart-actie)" in t else []
            return first + [f"transform {at[0]} to {color}"], True
        if "bouwt een nederzetting" in t:
            if turn.moves and turn.moves[-1].startswith(f"transform {at[0]} "):
                turn.moves[-1] += " and build"
                return [], False
            return [f"build {at[0]}"], True
        if "besteedt" in t and "Kracht-actie" in t:
            return ["power: " + next(name for what, name in POWER if re.search(what, t))], True
        if m := re.search(r"to build a Bridge \(Power action\) \[(\w+)-(\w+)\]", t):
            return [f"bridge {m[1]}-{m[2]}"], True
        if "zendt een priester" in t:
            return [f"priest to {cult} " + ("back" if "krijgt hem dan terug" in t else "stays")], True
        if "elementenspoor" in t:
            steps = re.search(r"\[(\d+) Cult of", t)[1]
            if "(Gunsttegel-actie)" in t:
                return [f"favor tile step on {cult}"], True
            if "(Bonuskaart-actie)" in t:
                return [f"bonus card step on {cult}"], True
            return ([f"favor {steps} {cult}"] if "(Gunsttegel)" in t else []), False
        if re.search(r"vooruit op het Scheepsspoor", t):
            return ["advance shipping"], True
        if "op het Wisselspoor" in t:
            return ["advance digging"], True
        if "sticht een stad" in t:
            return [f"found town across {at[0]}"] if "rivierveld" in t else [], False
        if re.search(r"\(Stad bonus\)|plaats vooruit op elk van de 4", t):
            return [f"town {TOWNS[int(re.search(r'\[(\d+) VP\]', t)[1])] + 1} "], False
        rest = r"weigert Conversies|weigert voorlopig|neemt een Gunsttegel|\((Scoretegel bonus|Gunsttegel Bonus|Bonuskaart|Tunnelbouw|Town bonus|Heksen-vaardigheid)\)"
        if re.search(rest, t):
            return [], False
        raise SystemExit(f"unknown line: {t}")


def by_number(tiles):
    return sorted(tiles.items(), key=lambda t: int(t[0]))


# ------------------------------------------------------------- on our board

class Stuck(Exception):
    pass


class Table:
    def __init__(self, port):
        self.url = f"http://127.0.0.1:{port}"
        self.played = 0

    def ask(self, path):
        with urllib.request.urlopen(urllib.request.Request(self.url + path, method="POST")) as r:
            self.s = json.load(r)

    def new(self, log):
        part = lambda key, all: f"&{key}=" + ",".join(map(str, all))
        query = part("factions", log.factions) + part("points", log.points) + part("rounds", log.rounds) + part("cards", log.cards)
        for k in range(5):
            self.ask(f"/new?mirror=1&map={k}&seat={log.human}&extra={int(log.extra)}&landscapes=0" + query)
            names = list(COLORS)
            ours = {(r - self.s["top"] + 1, c + 1): "river" if x == -1 else names[x] for r, c, x, *_ in self.s["hexes"] if x > -2}
            if ours == log.ground:
                return
        raise SystemExit("our board does not have this map")

    def texts(self):
        return [(o["pay"], o["text"]) for o in self.s["options"]]

    def play(self, k):
        before = self.s["version"]
        self.ask(f"/move?i={k}&v={before}")
        if self.s["version"] == before:
            raise Stuck("the board refused a move")
        self.played += 1

    def find(self, want):
        """The option for a move of the log, without paying by converting first."""
        plain = [(k, t) for k, (pay, t) in enumerate(self.texts()) if not pay]
        if want.startswith("priest to "):
            head = want.rsplit(" ", 1)[0] + " for "
            steps = {int(t[len(head):]): k for k, t in plain if t.startswith(head)}
            if want.endswith("back"):
                return steps.get(1)
            return steps.get(max((n for n in steps if n > 1), default=0))
        if want.startswith("bridge "):
            a, b = want[7:].split("-")
            fits = lambda t: t in (f"power 3: bridge {a}-{b}", f"power 3: bridge {b}-{a}")
        elif want.startswith("power: "):
            fits = lambda t: re.fullmatch(r"power \d: " + want[7:], t)
        elif want.startswith("favor ") and "step" not in want:
            fits = lambda t: re.fullmatch(rf"favor \d+ \({want[6:]}(;.*)?\)", t)
        elif want.startswith("town "):
            fits = lambda t: t.startswith(want)
        else:
            fits = lambda t: t == want
        return next((k for k, t in plain if fits(t)), None)


class Player:
    """Plays the log, and goes back when a bonus card turns out to be wrong."""

    def __init__(self, log, table):
        self.log, self.t = log, table
        self.k, self.left = 0, None  # the turn, and its moves still to play
        self.points = list(log.points)
        self.offers = {key: list(all) for key, all in log.power.items()}
        self.last = []  # the hexes built on lately, newest first
        self.rounds = 0

    def kept(self):
        return self.k, self.left and list(self.left), list(self.points), {k: list(v) for k, v in self.offers.items()}, list(self.last), self.rounds, self.t.played

    def back_to(self, kept):
        self.k, left, points, offers, last, self.rounds, played = kept
        self.left, self.points, self.last = left and list(left), list(points), list(last)
        self.offers = {k: list(v) for k, v in offers.items()}
        while self.t.played > played:
            self.t.ask("/undo")
            self.t.played -= 1

    def fits(self, card):
        """Whether the cards taken can be right, from what the log says later."""
        seat = self.log.turns[self.k].who
        later = self.log.turns[self.k + 1:]
        for turn in later:
            if turn.who != seat or turn.cults:
                continue
            for m in turn.moves:
                if m == "bonus card spade" and card != SPADE_CARD or m.startswith("bonus card step") and card != CULT_CARD:
                    return False
            if turn.passed:
                return turn.card_points == (card in POINT_CARDS)
        return True

    def cards(self):
        """The bonus cards that can have been taken now: (option, card)."""
        turn, out = self.log.turns[self.k], []
        for k, (pay, t) in enumerate(self.t.texts()):
            m = re.match(r"(?:pass, take|bonus) (\d+) \(", t)
            if m and not pay:
                card = int(m[1]) - 1
                if self.t.s["coins"][card] == turn.card and self.fits(card):
                    out.append((k, card))
        return out

    def run(self):
        choices, farthest, back = [], (0, ""), False
        while back or not self.t.s["over"]:
            try:
                if back:
                    self.back_to(choices[-1][0])
                elif (todo := self.step()) is None:
                    continue
                elif todo:
                    choices.append((self.kept(), todo))
                else:
                    raise Stuck("no bonus card fits")
                back = False
                self.take(choices)
            except Stuck as e:
                farthest, back = max(farthest, (self.k, str(e))), True
                while choices and not choices[-1][1]:
                    choices.pop()
                if not choices:
                    k, why = farthest
                    turn = self.log.turns[min(k, len(self.log.turns) - 1)]
                    raise SystemExit(f"stuck in turn {k} of {len(self.log.turns)}, seat {turn.who + 1}, {turn.moves}: {why}")

    def take(self, choices):
        option, _ = choices[-1][1].pop(0)
        self.left.remove("card")
        self.move(option)

    def move(self, option):
        """Plays an option, and checks the income if a round begins with it."""
        text = self.t.texts()[option][1]
        steps = len(self.t.s["steps"])
        if m := re.match(r"(?:build|upgrade|transform|place) (\w+)", text):
            self.last.insert(0, m[1])
        self.t.play(option)
        for s in self.t.s["steps"][steps:]:
            if s["title"].startswith("Cult rewards"):
                self.got = [[0] * 4 for _ in range(4)]
            if s["title"] == "Income" and s["round"] == 0:
                self.got = [[0] * 4 for _ in range(4)]
            if s["title"] in ("Cult rewards", "Income", "Cult rewards and income"):
                for seat, c in enumerate(s["change"]):
                    if c:
                        amounts, before, after = c
                        gained = amounts[1:4] + [after[1] + 2 * after[2] - before[1] - 2 * before[2]]
                        self.got[seat] = [a + b for a, b in zip(self.got[seat], gained)]
            if s["title"].lower().endswith("income"):
                want = self.log.income[self.rounds]
                self.rounds += 1
                for seat, (got, w) in enumerate(zip(self.got, want)):
                    full = got[3] < w["Power"] and self.t.s["players"][seat]["bowls"][0] + self.t.s["players"][seat]["bowls"][1] > 0
                    if got[:3] != [w["Coins"], w["Workers"], w["Priests"]] or got[3] > w["Power"] or full:
                        raise Stuck(f"income of round {self.rounds}, seat {seat + 1}: {got}, the log says {dict(w)}")

    def step(self):
        """Plays one move; or gives the bonus cards to choose from."""
        t, texts = self.t, [x for _, x in self.t.texts()]
        seat = t.s["mover"]
        if "decline power" in texts:
            for h in self.last:
                if self.offers.get((h, seat)):
                    yes, points = self.offers[h, seat].pop(0)
                    self.points[seat] += points
                    want = "accept power" if yes else "decline power"
                    return self.move(texts.index(want))
            raise Stuck(f"the log does not say what seat {seat + 1} did with power")
        if self.left is None:
            if self.k >= len(self.log.turns):
                raise Stuck("the log is over, but not the game")
            turn = self.log.turns[self.k]
            self.left = list(turn.moves)
            if turn.passed and "card" not in self.left:
                self.left.append("pass")
            self.points[turn.who] += turn.points
        turn = self.log.turns[self.k]
        if seat == turn.who:
            if self.left and self.left[0] == "card":
                return self.cards()
            for m in self.left:
                option = t.find(m)
                if option is not None:
                    self.left.remove(m)
                    return self.move(option)
        if self.left:
            raise Stuck(f"seat {seat + 1} must move; can't play {self.left}")
        # Nothing is left of this turn.
        for done in ("end turn", "stop"):
            if seat == turn.who and done in texts:
                return self.move(texts.index(done))
        self.next_turn()

    def next_turn(self):
        points = [p["vp"] for p in self.t.s["players"]]
        if points != self.points:
            raise Stuck(f"points {points}, the log says {self.points}")
        self.k, self.left = self.k + 1, None


def main():
    p = argparse.ArgumentParser()
    p.add_argument("page")
    p.add_argument("out")
    p.add_argument("--port", type=int, required=True, help="of a board that nobody plays on: its game is lost")
    a = p.parse_args()
    log, table = Log(page_of(a.page)), Table(a.port)
    if Path(a.out).exists():
        raise SystemExit(f"{a.out} is there already")
    table.new(log)
    player = Player(log, table)
    player.run()
    s = table.s
    for turn in log.turns[player.k + 1:]:
        raise SystemExit(f"the game is over, but not the log: {turn.moves}")
    ends = [x["vp"] for x in s["players"]]
    want = [p + log.final[k] for k, p in enumerate(player.points)]
    for k, x in enumerate(s["players"]):
        print(f"{x['faction']:16} {log.points[k]:3} at the start, {ends[k]:3} at the end, {want[k]:3} in the log" + (" <- you" if k == log.human else ""))
    if ends != want:
        raise SystemExit("the results differ, so nothing is saved")
    s["bookmarks"] = []
    Path(a.out).write_text(json.dumps(s, separators=(",", ":")), "utf-8")
    print(f"{len(log.turns)} turns, saved in {a.out}")


if __name__ == "__main__":
    main()
