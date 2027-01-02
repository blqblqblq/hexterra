# Code map

What a new session would otherwise look up in the code. `CLAUDE.md` loads this
file by itself. Trust it for planning; before changing something, read only the
part of the code named here. **Update it in the same change** when a format, a
program, a size or a script changes. It names functions, not line numbers.
Written 29 Dec 2026 from the code and the logs.

## Files

| File | What |
|---|---|
| `src/state.rs` (2,400 lines) | `Config`, `Extra`, `State`, `Player`, `Pending`; all rules, moves and scoring |
| `src/data.rs` | every number: factions, round tiles, bonus cards, favor and town tiles |
| `src/board.rs` | maps as 128-bit masks, `MAPS`, colours, bridges |
| `src/builder.rs` | random boards: `random_map`, the rules in `flaw` (the real boards pass them), 5 ms per board on one thread; `big boards FILE` writes many to a file |
| `src/auction.rs` | `Auction`: bids for the factions before a game, without a `State`; `Dealt`: how the four get on offer; `choice`: what a bot bids |
| `src/moves.rs` | `Move` (4 bytes) and its text form |
| `src/ai/plan.rs` | `plans`: every sensible complete decision (a `Plan`: action, conversions, follow-ups). Since 2 Jan 2027 with digging upgraded twice also one step at a time without reaching the own colour (`useful`, `digs_halfway`): towards it, or out of an opponent's colour. Dwarves and Fakirs may at any level by tunnel or carpet, for the 4 points. No practice games had that yet. Since then too power for no points is always taken (`free_power`, the user), except with Cultists in the game or when Nomads can have a coin. `Payment::cover` finds at most three ways to pay for an action (`First`), four for Alchemists; since 30 Dec none that is simply worse than another (`payments_waste_nothing` tries them all) |
| `src/ai/features.rs` | inputs of the small `.net` networks; its dense part is also input of the `.pt` ones |
| `src/ai/big.rs` | everything of the `.pt` networks on the Rust side: inputs, options, practice games, matches, the link to Python |
| `src/ai/taste.rs` | `Taste`: what a player is after: extra points per town or building in the area, the strongest opponents counting more, the chance of winning |
| `src/ai/towns.rs` | inputs about towns (2 Jan 2027): how strong every group of buildings is, who can found a town or get another tile with one action |
| `src/ai/digs.rs` | `Digs`: practice games in which a player must upgrade digging, and saves up for it first (`big solo --lessons --digs X`, `play.py --digs`) |
| `src/ai/deeper.rs`, `examples/deeper.rs`, `big/deeper.py` | does a small network learn more from a big one that reads ahead (`study_all` in `search.rs`)? Positions judged both ways, then two short trainings and matches |
| `src/ai/party.rs` | matches with several big networks at a table, with `big/party.py` |
| `src/ai/human.rs` | games of people: `rebuild` works out the moves, `Human::moment` gives a position from one |
| `src/ai/search.rs` | reading ahead, `Memory` (what is kept between turns), `advise` (Show best move) |
| `src/ai/bot.rs` | `Bot::parse`: names such as `FILE@200,width=8` |
| `src/ai/arena.rs` | matches; `config()` is the game setup of ALL training and matches |
| `src/ai/net.rs`, `train.rs`, `dataset.rs`, `greedy.rs` | the old small networks, their training, the hand-written yardstick |
| `src/bin/big.rs`, `ai.rs`, `human.rs`, `board.rs` + `board.html`, `src/main.rs` | the programs; `USAGE` at the top of each lists its options |
| `big/model.py` | the network: `Layout`, `Block`, `Chooser`, `Far` (unused), `BigNet` |
| `big/train.py` | trains from real results of games; also `Pool`, `Solo`, `load`, `save`, `play`, used by the others |
| `big/small.py` | trains a small transformer to copy a bigger one |
| `big/live.py` | trains a network on its own games while it plays them, with the new tiles and on all maps |
| `big/boards.py` | what a network gets to know about a map: `Atlas`, tables on the card; `widen` |
| `big/anymap.py` | turns a network that knows the original map by heart into one that takes the map as input |
| `big/lessons.py` | trains a small network with what a big one thinks of positions now and one move later, and real results (small3) |
| `big/causes.py` | short trainings with one change each, then matches: which part of a training does harm |
| `big/play.py` | a network plays itself and saves games, without learning; `--boards --mix --quick` as in `live.py` |
| `big/humans.py` | the monthly files of terra.snellman.net in a short form, without names |
| `big/bga.py` | a finished game on Board Game Arena, from the page saved by hand (Dutch), to a saved game of the board; see "Games from Board Game Arena" |
| `big/party.py` | up to four different networks at a table, each with its own goal: `A.pt B.pt,look=4,strong=10`; `--auction`, `--factions`, `--strongholds` (how often who builds it in round 1) |
| `big/match.py`, `serve.py`, `label.py` | a match; answers for boards and `ai` (`CARD=0.2` in the environment: at most that share of the card); positions for copying into a `.net` |
| `examples/` | `jumps` (surprises), `climb` (whether what a network expects rises during a game, on instinct or reading ahead), `disagree` (plays out a person's move and the network's favourite from saved games, to see who was right; with `ONLY="text"` only moves with that text, with `AGAINST="text"` against the best option with that text; also games with an auction or copied from elsewhere, with or without one. It judges the moves of the seat in `human`: change that number in a copy of the file for another player; `TRACE=1` also shows what the network expects after each of the next decisions), `blind` (what a network judges wrongly: plays out its favourite and another option in many positions, and prints per decision in what the two differ; `ONLY=bridge`, `landtown`, `town` or `grow`), `foresight` (how much its own expected lead rises with its own move, by kind of move: what it did not see coming), `spades` (what it costs to be forced to upgrade digging: the same games with and without), `halves` (the same for digging halfway with workers, from the first time on), `pace` (lines per second), `persistent`, `digging`, `bench`, `boards` (a page of random boards) |

## The engine

- `State` is plain data that is copied, never undone. `legal_moves` fills a list,
  `apply` plays, `settle` goes on until someone has to choose. Rounds:
  `start_round`, `next_turn`, `pass`, `end_round`.
- Open choices (favor tile, town tile, power from neighbours, spades) are a stack
  of `Pending`; the top one decides `to_move()`.
- Factions 0 to 13: Alchemists, Darklings, Dwarves, Engineers, Halflings, Cultists,
  Nomads, Fakirs, Giants, Chaos Magicians, Swarmlings, Mermaids, Witches, Auren.
  Colours 0 to 6: yellow, brown, black, blue, green, gray, red.
- Base tiles come first, extra ones after them: round tiles 0-7 and 8 (temples),
  bonus cards 0-8 and 9 (points for shipping), town tiles 0-4 and 5 (2 keys),
  6 (shipping), 7 (11 points).
- Special landscape: `Player::landscape` is its hex or `NONE`; `landscape_open`
  tells whether it may be placed; `Config::landscapes` puts them in play.
- `Player::carpet` is the Fakirs' extra range from town tiles.

## The transformer networks (`.pt`)

| | dim | layers | heads | weights | sees order of passing |
|---|---|---|---|---|---|
| big1, big2 | 256 | 8 | 8 | 7.0M | no; no `Chooser` either |
| big3, big3-openings, big4 | 256 | 8 | 8 | 7.8M | no |
| big5 | 256 | 8 | 8 | 7.8M | yes |
| small1, small2, small2-full, small-tiles (with `news`) | 128 | 4 | 4 | 1.2M | yes |
| big6-start, big6 (with `news` and `maps`) | 256 | 8 | 8 | 7.5M | yes |
| small-maps-start, small-maps, the small3 ones (with `news` and `maps`) | 128 | 4 | 4 | 1.1M | yes |

All use the same code and files, so anything made for `big` works for `small`.
Do not confuse them with the old small networks (`.net`), which run on the processor.

- **82 tokens:** 77 land hexes, 4 players (player 0 is the one it looks from), 1 shared.
- **Two ways to use it.** Judging: `forward` on the position after a move gives per
  player `GROW` (points to come / 40), `WIN`, `AREA`, `CULTS`, `SIZE`. One look:
  `before` + `Chooser` scores all options at once from the position before the move.
- "Own 4" in a match: one look picks 4, judging picks the best of those. "Own 1":
  only the one look.
- Without `maps` in its shape it knows the original map by heart in `place` and `near`;
  `moved` adapts it. With `maps` (small-maps) both come from the map: see below.
- `grown` adds inputs or answers that start at zero. New inputs must come after
  the existing ones, or it mixes up what was learned.

### Format of a position (`encode` in `src/ai/big.rs`, read by `tokens` in `model.py`)
One byte per input, 851 in all on the original map (710 before 2 Jan 2027, without the towns; 679 before 29 Dec, evening):

| Bytes | What |
|---|---|
| 77 | ground: colour + 8 × owner (4 = nobody) + 64 for a special landscape here + 128 for one on a river next to it |
| 77 | building 0-5 (none, dwelling, trading house, temple, stronghold, sanctuary) + 8 if in a town + 16 << owner of a bridge end |
| 77 | who can reach it: 1 << player |
| 4 | home colours (7 = none) |
| 4 × 87 | per player, `player` in `features.rs`; the counts in its comments are the positions |
| 88 | shared, `shared` in `features.rs` |
| 4 × 2 | largest area possible with one more building: anywhere, and without spades |
| 4 × 5 | news per player: holds card 9, carpet, landscape placed, could place it now, tiles of the town with the Swarmlings' one |
| 11 | news shared: temple round tile now, next, later; card 9 free, its coins; town tiles 5, 6, 7 left; tiles in play, landscapes in play, clockwise |

| 77 | towns, per hex: power of the group of buildings there (up to 31) + 32 x their number (up to 7); on an empty hex in reach of the player it looks from, of what a dwelling there would join |
| 4 × 16 | towns, per player: see `TOWN_PLAYER` in `towns.rs` |

Only networks with `towns` in their shape (big7) see those two; `grown(layout, towns=True)` adds them without changing any answer,
`train.py --towns` does that. Why: networks up to small3 did not see what a bridge did for the Swarmlings' town with the landscape
(off by over 20 points). `Task::Grow` lets Swarmlings practise that in a third of their games with landscapes and `--tries`.

In a base game with the usual turn order the news is all zeros (`write_news`).
The three kinds of extra tiles have one input: all in play or none.

- `.pos` record, 896 bytes (755 before 2 Jan 2027, 724 before 29 Dec): input, 1 byte flags (1 = kept apart to judge by), 22
  numbers of 16 bits (targets, in 64ths of a point; see `TARGETS` and `write`).
- `.look` record, 1381 bytes (1240, 1209): input, flags, number of options, 12 options of 42
  bytes with their value (2 bytes each).
- An option (`describe`): 8 move codes, 4 counts of conversions, 18 facts
  afterwards, 4 differences, 4 changed hexes. Move codes are in `code`:
  1-119, and 120-129 for card 9 (take, pass), landscape, sandstorm with it, coin
  instead of power, `TownPoints`, `TownCult`. Hex kind 7 is a landscape, 63 land next
  to one on a river. `Chooser.CLOSEST` tells networks without `news` what comes closest.
- `big layout` prints the sizes; Python reads them from there (`Layout`). Boards give
  them to `serve.py` themselves (`--layout`), so `big.exe` need not match.
- Saved positions from before do not fit the new sizes: use them with the old copy of
  `big.exe`, or add zeros after byte 679.
- Other sizes must change on both sides: `PER_PLAYER`, `SHARED` in `features.rs`
  and `model.py`. The small `.net` files depend on them too.

- `.les` record, 932 bytes (788 before 2 Jan 2027; only wide), from `solo --lessons`: as `.pos` with the real result as
  the target, then 10 numbers: every player's further points and the chance of winning as the
  big network sees them now, and the same after the best move (`Taught`, `learn_from` in
  `big.rs`). Bit 4 of the flags: everyone played well from here on, so the result counts.
  The small network plays; being judged does not change its game.

### Any map: `maps` in the shape (30 Dec)
- `State` and `Player` hold a reference to their `Map` (`On`); `map_of(number)` finds one:
  0-4 are `MAPS`, from 5 on the random boards of the file that `load_boards` read
  (128 bytes each: river, then the start of every colour). The last 2,000 (`HELD_BOARDS`) are
  only for games to judge by and for matches.
- `big ... --wide` (`WIDE`): positions of all maps have one size, 867 bytes (records 912 and
  1397; before 2 Jan 2027 723, 768 and 1253): room for 80 land hexes, those left over as empty land, and the number of the map
  in 4 bytes at the end. Without it nothing changed. `widen` in `boards.py` makes wide ones
  of saved ones. Boards send the usual form, and `serve.py` widens it. From 1,024 positions in one question on (no board does that) it uses a `Scorer`: 5 times as fast.
- `Atlas` works out per map, from land, river and colours: `pair`, what two hexes are to
  each other (distance, shipping, bridge: 208 kinds), and `facts`, 63 counts of what is
  around a hex. 102,000 maps take 5 seconds and 1.2 GB on the card. `Sites` in `model.py`
  makes `place` and `near` from those, per position; that table takes most of the memory, so
  judge few positions at once (512). `BigNet.one_map`: all positions are on one map, one table. Tokens of hexes that are not there are 0 and hidden.
- `BigNet.anywhere` turns a network into such a one with the same answers: what does not
  follow from the inputs stays on top (`by_heart`, `heart` 1 to 0) while `anymap.py` fades it out.
- Random boards: `D:/hexterra/boards/random-1.bin`, 102,000 (`big boards FILE --count N --seed 1`).

### News: the extra tiles, landscapes and turn order
- Only networks with `news` in their shape see these inputs: `grown(layout, news=True)`
  adds them to any network, at first without effect. big1 to big5, small1, small2 and
  small2-full do not have them: for those a landscape is a dwelling.
- `arena::config` has them off. `big match --extra-tiles --landscapes --clockwise` (and
  `match.py`) turn them on; `big solo --mix` draws them per game (`mixed`): 25% plain,
  35% tiles, 30% both, 10% only landscapes, and 30% of all clockwise.
- `--tries X`: in that share of the games with something new a player must once take
  card 9, a given new town tile or place the landscape (`Try`). Moves before it do not
  learn from what came after (`cut` in `teach`). The best option of each new kind is
  always among those compared (`is_new`, `shorten`).
- Still not seen, without `maps`: on other maps everything that `moved` can't work out.

## Training: six programs

| Program | Learns from | Used for |
|---|---|---|
| `big/train.py` | real results mixed with its own later guesses (`teach`, `LAMBDA` 0.96) | big1 to big5 |
| `big/live.py` | the same, from games that it plays meanwhile; all kinds mixed | small-tiles, small-maps |
| `big/anymap.py` | the answers of the network it was, in saved games on the original map; `--new-from`: of another one where there are new things | small-maps-start |
| `big/small.py` | what a stronger network thinks; no results | small1, small2, small2-full |
| `big/lessons.py` | a mix (`--mix now,later,real`) of a big network's judgement of a position, the same after the best move, and the result | small3 |
| `ai train` | as the first, on the processor | the `.net` networks |

- What a position learns (`teach` in `big.rs`), TD(lambda): the real points up to later positions of the game, and from there what
  the judge expected. Only judged positions become lessons and count as such a later one: with `--sparse 60` about 7 of the 220
  decisions of a game. `trace`^(decisions from here to the last judged position) is left of the real result: 0.96 (`LAMBDA`) up to
  big5, 0.99 (`--trace`) in everything since small-tiles, so for big6 and big7. With 1 in 60 that is some 60% real on average, 30% in
  the first quarter of a game and 90% in the last (worked out, 2 Jan). So who judges matters for judging too, not only for the one
  look. Only the real result: rounds 1 to 3 after a forced stronghold. `lessons.py` does not use this but `--mix`.
- `train.py --boards FILE` (with `--only-stock --from`): the saved games are on all maps, in
  the wide form (big6). Its log says per kind of map which part of the lead it explains, next
  to the network it began as and the one of `--beat`; its matches are on one look. It learns
  about 2,000 positions a second; a report takes 80 seconds, its matches at least 5 minutes.
  `--remind` is as in `live.py`, for whatever is on the original map.
- Brake for games of people (the user, 30 Dec): with `--boards` every report compares, for
  those and for all others, the error on games learned from and on games kept apart ("by
  heart"; some 1% is noise). Over 15% for people (`--people-by-heart`), or the error on the
  others kept apart 2% over its lowest (`--slip`), both as the mean of two reports: people
  count half as often, down to 0. It never goes up again by itself; kept in `latest.pt`.
- `train.py --only-stock --stock FOLDER` learns from saved games only (big5);
  `--from FILE` goes on from a network and keeps its size (only done with big ones
  so far); `--order` adds that input.
- `play.py JUDGE FOLDER --player SMALL --sparse 65 --keep 1` makes such a stock: the
  small one plays, the judge rates about 1 move in 65.
- `small.py --full`: options are worth what the big one thinks of the positions
  after them. That made small2-full much better than small2 (own look otherwise).
- **Copying only teaches what the big one knows.** For anything new to all networks
  (extra tiles, landscapes) use real results: `live.py`.
- `live.py` learns every position about 4 times and plays the rest of the time. All games
  start at once, so the first lines come after a few minutes; that time does not count.
  Its log: which part of the final lead it explains per kind of game, next to the network
  it began as, on games neither learned from; then matches against that one.
- `live.py --remind 30`: in base games, both turn orders, it also stays close to what the
  network it began as thinks (`remind`, `remind_choice`). With 2, and not in clockwise
  games, it slowly forgot the base game: 44.4% after half an hour. How far it drifts
  shows within 1,000 steps on saved games, so settings can be compared in minutes.
- `live.py --boards FILE`: a fifth of the games on random boards, the others on the five real
  ones. Then its log is per map, "boards" against "new boards" shows whether it learns
  boards by heart, and it is reminded in all games on the original map.
- `Scorer` in `train.py` (own games, one look) cuts long lists of options into pieces of 48 and
  looks at positions on the same map together: 29,000 answers a second instead of 18,000 (30 Dec),
  the same answers. The card is the limit: two programs that feed it, or more games at once, are no faster.
- Speed: small1 played about 95 games a second with big4 judging (4.66M games, 14.7M
  positions in all). Small2-full took 2 hours, small1 and big5 8 hours each.
- Every run: `nets/NAME.log`, `nets/NAME/final.pt`, `latest.pt` to go on from, copies
  `at-MIN.pt`. Pause: a file `pause` in `nets/NAME`. Making games stops at a file
  `stop` in its own folder.
- The scripts `big/run-*.sh` hold the exact commands and end with the final matches. Small3:
  `run-small3-games.sh`, `run-small3-mixes.sh`, `run-small3-more-games.sh`, `run-small3.sh` (log
  `nets/small3-full.log`); styles: `run-goals.sh` (no training), `run-styles.sh`.
  A new network against the fixed group of older ones, and the disagreement test: `NEW=nets/NAME/final.pt sh big/run-group.sh` (two hours).

### Goals and auction starts (31 Dec)
- `--taste` of `big solo` (`play.py`, `live.py`) and per network in `party.py`: `town=X`, `area=X`
  (points that the network also learns to expect; the chance of winning stays that of the real game),
  `strong=T` (an opponent who will end with T more points counts e times as much), `win=0..1`, `from=R` (`strong` and `win` only count from round R on; only in `party.py`, with
  `--exe big/big-from.exe`). A
  network that learned with `town` must also play its matches with it, or its judgement forgets
  the towns it has. The one look has its goal from the training.
- `--starts X`: that share of the games begins with the points that an auction gives. Network 0
  says what every seat will end with; `auction_points` lets the worst begin with 40 and the
  others with as many fewer as they are better, in practice games up to 4 points off at random, and in one of ten everyone gets
  as many fewer as it takes for the lowest to have 0 to 5, sometimes 6 to 10 (`practice_points`).
  In `party.py --auction` all networks at the table judge that together.

### Games of people (30 Dec)
- `D:/hexterra/human`: `events/` has the 166 monthly files of terra.snellman.net,
  `games.txt` what `humans.py` keeps of them (71,000 games of four), `rebuilt.txt` what
  `human` makes of that: six lines a game, the last one the moves (their number in the
  list of legal ones, so a change to the order of `legal_moves` spoils the file; then
  run `human` again, an hour). Its very last game never ends: stop the program when the file no longer grows.
- The files tell per player and turn what was done and the points, and where was built,
  but not which building was upgraded, bridges, cults or conversions. `rebuild` keeps the
  40 ways that fit best, turn by turn. Where none fits, the player gets some goods or
  ground (`richer`, some 4 times a game). Of the games since 2020 40% come out whole,
  mostly within 3 points of the real result; the others stop somewhere, on average after 112 turns.
- Before 2020 priests sent to a cult were not written down: guessed.
- That site also allows more with the second spade (`Config::loose_spades`). `rebuild` turns
  that on, so `rebuilt.txt` stays valid; `moment` turns it off for what is played from there.
- Two things that site allows and the engine does not: spades on one hex that do not make
  it your colour, with a dwelling on another in the same action; and Mermaids founding a
  town across the river right after their action. Only `rebuild` allows them (`Part`).
- `big solo --human FILE` (`play.py --human`): every game begins at a moment of one of
  those. Bit 2 of the flags of a record marks them; training reports them as "from
  people" and does not `--remind` there.

## Programs and their copies

`big/*.exe` are copies of the built `big` program, not in git. The first five
have the old format (679, 724, 1209), the others the one of 29 Dec (710, 755, 1240), except `big-towns.exe`.

| Copy | Can do more than the one before | Used by |
|---|---|---|
| `big.exe` | | `serve.py`, so boards and `ai`; default of the Python programs |
| `big-new.exe` | `--sparse` | |
| `big-copy.exe` | `imitate`, `--clockwise` | small1, small2 |
| `big-games.exe` | `solo --guests`: a small network plays, the big one only judges | small1's games, big5 |
| `big-full.exe` | `imitate --full` | small2-full |
| `big-tiles.exe` | new format, `--map`, `--extra-tiles`, `--landscapes`, `--mix`, `--tries`, `--trace` | small-tiles, `live.py` |
| `big-maps.exe` | `boards`, `--wide`, `--boards`, `--random` | small-maps, `anymap.py` |
| `big-human.exe` | `solo --human` | `run-small-maps-people.sh` |
| `big-styles.exe` | `party`, `--taste`, `--starts` | everything from 31 Dec on |
| `big-from.exe` | the goal `from=R`, later than `big-lessons.exe` | `party.py` with `from` |
| `big-towns.exe` | 2 Jan 2027: inputs about towns (so another format: 851, 896, 1381), digging halfway, 1 power for no points is always taken | big7 and its games |
| `big-lessons.exe` | `solo --lessons`; the first with the new rule for the second spade and the better payments | small3 |

Use `--exe big/big-maps.exe` for matches (`--map NAME`, `--boards FILE`); it works for all networks, old ones too. Give a new copy its own name instead of
replacing one that a script uses.

How the two sides talk: Rust writes a number of 32 bits (how many positions, or
bit 30 `LOOK` for comparing options; bits 26-29 the map for boards, or which
network must answer in practice games; bit 31 the rival in matches), then the
positions; Python writes back the answers.

    # build all programs (short path, or linking fails)
    CARGO_TARGET_DIR="$LOCALAPPDATA/Temp/hexterra" cargo build --release
    # board; needs big/.venv for a .pt file
    "$LOCALAPPDATA/Temp/hexterra/release/board.exe" --bot nets/small2-full/final.pt --think 1
    # match on instinct, 6 games per setup
    big/.venv/Scripts/python.exe big/match.py A.pt B.pt --helper nets/run3/stopped.net --exe big/big-tiles.exe --setups 300 --own 1

## The board

`board.rs` serves `board.html` (built into the program: rebuild after a change) on
port 7878. `GET /state` is everything as JSON and also the format of saved games;
`POST /move /bid /undo /bookmark /back /forget /new /open /browse /quit /restart /pause /next /persistent /chase /hint /ask /stop /review`, `GET /whole /start /deal`. One thread,
`play_bots`, plays the bots. `Game::open` replays a saved game from its log text, so
changing how moves are written breaks old games. `Setup` is what a new game begins with. "Extra tiles" and "landscapes" are
two separate boxes for a new game, both on by default (the user, 29 Dec); only here,
not in training and matches.

**Starting screen** (2 Jan 2027, the user): three ways in, import a replay, a game against bots, mirror a game. It is
there while `Game::idle`; `/state` then only has `idle`, `maps`, `version` and `seed` (`told`), and the bots' thread
waits. The program begins with it unless `--game` or an option for a new game is given. `BOTS` are the networks to
choose from. `Shared::seated` is who plays now, with the thinking time; `bot=` and `think=` of `/new` and `/open` change
it (`Shared::begin`, which starts a network without holding the game, 3 to 10 seconds). The one before stops by itself
once nobody holds it. `/browse?kind=saved|bga` opens a file window of Windows (`CHOOSE`, a PowerShell script) because a
page can't see the folder next to a saved page; `/open?file=` reads the file, for `.html` with `big/bga.py` and a
second board of its own (`from_arena`). A finished game opens looking back. `/quit?save=NAME` writes
`games/NAME.json`, never over another, and clears the bookmarks. `unsaved` in `/state` is whether the person did
something since the game was opened (`Game::mark`): only then the page offers to save. Against bots the form begins
with an auction of four random factions, a random turn in it and Fire & Ice side 2 (the user).

**Bookmarks** (1 Jan 2027): `Game::bookmarks` holds whole copies of the game, only in memory: they
stay with a new game and are gone when the program stops. `go_to` first keeps the place that is left
as a bookmark, the last of those only. To put a new build in place of a running board: rename its
`board.exe`, build, save `/state`, and start with `--game`; that loses the bookmarks.

**Auction** (1 Jan 2027; on by default here only, `--auction pick|random|pair|none`): while
`Game::in_auction`, `state` is the coming game with everyone at 20 points and nothing played, its
seats are what is on offer, and `human` is the person's turn in the auction (`Setup::place`). The
last bid sets `human` to the seat the person won and calls `State::start_with`; from there on it is a
normal game. `auction_turn` lets the bots pick and bid: an offer is worth what the network
expects that seat to end with (`outlook`, one look, everyone at 20) plus the points of the
lowest step down, or 0 at once if that seat is over 40 points better than the worst. That ends within 1 or 2 points of `auction_points`. In `/state`, `auction` has
`[player, offer, points]` per bid, where a player is a turn in the auction and an offer a
seat; `Game::open` does them again, so undo goes back into the auction. `human` is the seat won, once
it is over. Games from before have no `auction`.

**Minding the leader** (the user, 1 Jan 2027): `Game::chase`, a box on the page (`POST /chase?on=1`), off at
first, only with a big network, for the bots and the advice. It sets `Settings::strong` to `CHASE` (20), the same
goal as `Taste::strong`: own points minus the others' average with weights exp((points - highest of those three) / 20).
Reading ahead then assumes that everybody plays like that. Elsewhere: `FILE.pt@200,strong=20`. Advice has both:
`lead`, and `worth`, which the page shows and sorts by while the box is on. It is not in saved games.

**Advice** (2 Jan 2027, the user): no time limit, unless `--hint` gives one. `advise` in `search.rs` goes over
all options again and again, each pass twice as long, until `stop`, all is known (`End`), or there is no room. All
that is read for a big network is in the thread `play_bots`, so that together it stays under `MEMORY` (2 GB,
`positions_kept`: 448,000 at 4 options, 4.4 KB each); a fifth of that is kept free for advice. When full, it forgets the
trees of the worst options and goes on with the best ones (`make_room`). Once asked for in a game (or after "Play on from
here") the page asks again by itself at every turn of the person (`follows` in `board.html`), until its box is unticked.

**Looking back** (2 Jan 2027): `Game::look_at(n)` (`POST /review?at=N`, without `at` back to the end) makes the
`Game` as it was before decision n of the finished game; `Review::whole` has all of it, for the graph. `Game::turns`
puts entries that belong together in one decision (`decided`); only ending a turn is none. Nobody can play
meanwhile (`options` is empty). `look_back` works out the advice, with `About::Played`: what was played is read as far as
the best four. Going on to the next decision (`on=1`, the right arrow) keeps the lines
read from there on, as persistent thinking does; any other step begins anew (the user; `Review::since`). `Game::play_on` (`POST /resume`) goes on from there and keeps the finished game as a bookmark. In a
mirrored game that sets `Game::resumed`: from then on the bots play the other seats (`Game::mirrors` is false; the
page gets `mirror` as null and keeps it as `copy`). `Game::origin` has the finished game and that decision, for
`to_origin` (`POST /origin`, "Back to analysis"); only in memory, so for a game opened from a file `--from FILE@MOVE` has to say it. Use `GET /whole` to save a game while it is open like this.

**Mirroring a game from elsewhere** (1 Jan 2027): `Setup::mirror` holds a `Mirror`: factions, starting
points, round tiles and bonus cards. `Mirror::read` checks them, for `POST /new?mirror=1&...` (400 with
`error` if it can't be) as well as for saved games. With `auction=2` the person also enters everyone's bids
on those four factions, with `auction=1` who picks which one too; without it there is no auction, and
`points` counts. In `/state`, `auction.advice` is what a bot would bid now. `Game::enters` says whether the
person decides what happens now: in such a game always, otherwise only in their own turn; use it instead
of comparing with `human`, which stays the person's own seat. Every entry goes into `history`, and
`Game::decision` and `Memory` belong to whoever is to move. `GET /deal` gives the form its names and a
random start. In `/state`, `mirror` is null or that set-up; files from before do not have it. "Extra
tiles" then only means the town tiles: the extra bonus card and round tile are in play if they are
chosen. Always the usual rule for the second spade (the user).

### Games from Board Game Arena (2 Jan 2027)
The user saves the page of the finished game with Ctrl+S ("Webpage, Complete"); the game is in
`PAGE_files/terramystica.html`. **No program may fetch anything from that site** (its terms). The starting screen
imports that page; by hand, with a second board whose game may be lost (`board.exe --port 7901 --bot greedy`):
`big/.venv/Scripts/python.exe big/bga.py PAGE.html games/NAME.json --port 7901`, one second. Open the result
with `--game` and a network: it has the evaluation and an opinion of every decision.
- Its names of hexes are ours too since 2 Jan 2027, see `CLAUDE.md`.
- The log does not say which bonus card was taken. `Player` tries the cards that fit the coins on
  them, their actions and their points, and goes back if the income of the next round is wrong.
- After every turn all points must be those of the log, and the results too, or nothing is saved.
- Its auction (everyone bids on all at once) is left out: the game begins with the points it gave.
- Known: only the lines of games seen so far (Witches, Mermaids, Giants, Dwarves). Any other line stops
  it with "unknown line"; add it in `Log.moves`. Landscapes and Fire & Ice can't be read.

## Tests

`cargo test`, without `--release`: the test profile is optimised. Building takes
about 15 seconds, `ai` and `big` 25 to 30 each, the others 2 or less; run them side
by side with `--test NAME`. Per file:
`--lib` (forced tries and upgrades; not run by `--test NAME`), `rules` (55 tests, one small position per rule), `random` (whole random games with checks,
also with extra tiles and landscapes), `replay` (two real games from Snellman's site),
`styles` (goals, auction starts, several networks at a table), `human` (one real game rebuilt), `ai` (plans, `.net` networks, search), `big` (inputs, practice games, matches,
`Memory`; without a graphics card), `wide` (all maps and random boards), `towns` (what networks are told about towns against the rules), `board` (maps, masks and random boards),
`auction` (bids, bots that bid, starting with 0 points). In the board program itself (`--bin board`):
saved games with and without an auction open again, undo through the bids, bookmarks, mirrored games
(every seat decides, undo, saving, wrong set-ups), and all files in `games/` still open.
