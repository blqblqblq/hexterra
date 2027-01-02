# To do

## Today (26 December)
- [x] Test pausing and resuming in the new `big/train.py`.
- [x] 8-hour training of `nets/big2`, done at 21:46 (log `nets/big2.log`): 76.8%
      ±0.9 against the hour 8 bot, 63.1% ±0.9 against the first big network.

## Tomorrow (27 December)
- [x] Look at the result of big2. It doesn't learn games by heart: error 19.7
      on games it learned from, 19.6 on new ones, both still falling slowly.
- [x] Let big2 judge the user's digging game (`games/2026-12-26-digging.txt`): two
      digging upgrades in round 4. On instinct it dislikes them as much as hour
      8 did (lead 6.0 before, -5.2 after). In 200 replays each by big2 they cost
      only 3.1 ±0.6 points of lead against a trading house first (hour 8: 6.3),
      so its instinct still undervalues cheap spades: a test for big3.
- [ ] **Look once, then compare all options.** Built on 26 Dec and learning in
      `nets/big3` (27 Dec, 00:07 to about 08:30, see CLAUDE.md). In a trial of 10
      minutes its own shortlist of 4 already did as well as the small network's
      8 (43% and 42% against big2, ±4). Finished: 54.3% ±0.9 with its own 4,
      50.1% with the small network's 8. Used on the board and when reading ahead
      since 27 Dec (`own_choice` in `src/ai/search.rs`). Still to do: measure
      what it gains when reading ahead.
- [x] **A small copy of big3**: no use. On instinct 50.3% ±0.7 against its
      teacher (four times as wide: 50.8%). With 0.1 seconds each, reading 4,100
      positions against 28, it won 37.8% ±4.0 against big3 (120 games). The user
      dropped the small networks on 27 Dec.
- [ ] **Measure the areas in human-style setups.** Finished big2, no nudge, only
      games with one neighbouring pair on the colour wheel (the best possible
      with 4 players, and what people pick). Good players: the largest area is
      often about 15 (the user's estimate). Practice games of big2 at 3.5 hours:
      12.7 with one pair, 12.4 with two, 12.1 with three.

## Next: judgement and first look must agree (the user, 27 Dec)
- [ ] The user's idea: what big3 expects of a position should equal what it expects
      after the best move there. In its own games it nearly does: the jump per
      decision is 0.25 on average, spread 1.1, above 3.4 in 1 of 100. In the user's
      Witches game it does not: before the first town of round 6 it expects
      -13.9, while its own first look puts a move with a town on top, judged
      +0.3. So teach the judgement of a position the best of its options
      (`Chooser` data has both), next to the real results, which must stay.
  - And start more practice games from positions with such a jump.
  - It does not help against mistakes that stay the same from move to move, like
    the Swarmlings stronghold: big3 -11.6 before, -19.2 after; its first look
    puts it 29th of 75. Digging with Chaos Magicians: 25th of 54, 6.9 to 0.4.
    Big2 and big3 hardly differ in these games (`games/2026-12-27-big2-big3.html`).
    Those need unusual openings and longer play from there.

## Next: why the stronghold in round 1 stays undervalued (27 Dec)
- Test with 100 setups, Swarmlings, lead with a stronghold in round 1 minus
  without: big2 -15.0 at first glance, -3.1 ±1.4 played out; big3 -7.8 and 0.0
  ±1.5. So last night's forced openings halved the mistake.
- In big3's own practice games of the last hours, from round 1 on with that
  stronghold: expected growth of the lead -18.4, taught -15.8, really -9.0 ±0.4
  (without: -11.5, -11.7, -11.6). Only 17% of what is taught in round 1 comes
  from the real result (`LAMBDA` 0.96 per decision in `src/ai/big.rs`), and only
  1 in 2,600 positions is of this kind.
- [x] Teach positions after a forced opening the real result; keep more of them;
      always judge the stronghold as an option in round 1. Trained for an hour as
      `nets/big3-openings` (27 Dec). Stronghold minus none, at first glance / played out:
      Swarmlings -1.0 / -1.6 ±1.6 (big3 -7.8 / 0.0), chosen in 47% (6%);
      Witches -6.3 / -11.7 ±1.7 (big3 -13.4 / -7.9 ±1.8), chosen in 15% (0%);
      Halflings -27.5 / -27.5 and Darklings -52.5 / -55.5 stay bad. In the user's
      game the stronghold is now first of 75 in its first look.
  - The price: 48.4% ±0.9 against big3 and 48.6% ±1.2 against big2 (big3: 54.3%).
  - The jump before the Witches' town is still there: -18.3 against -4.5 for the
    best move. An hour with few such positions changed nothing.
- [ ] Big4, `sh big/run4.sh`: this recipe for a night, with 25% forced games and
      15% that begin again at or before a surprise. Ready; waits for the user's go.
- [ ] Later, on its own: a higher `LAMBDA` (0.98).
- [ ] **Practice games that start from positions of people** (the user, 28 and 30 Dec).
      Bots avoid what they undervalue, so they never learn what it is worth, and
      matches between bots don't show it. The worry: there are only some 71,000
      games, so big6 could learn those by heart. So:
      1. [x] Rebuild the games of four from Snellman's monthly files (30 Dec): 71,000, on
             average 112 of some 140 turns each. How: `CODE.md`, "Games of people".
      2. [x] Small-maps begins at a random turn of a random game, and plays on in its
             own way: `sh big/run-small-maps-people.sh`. What the people did later and
             how it ended is not used, so every position has a result of its own. The
             move of the person is among the options compared. 8M moments to begin from,
             some 1.5M games: few are used twice.
      3. [x] Big6 learned from about 5M such positions next to those of small-maps' own
             games. Its log has a separate number for "from people", on games kept apart.
             Some 70 positions per human game (4 per game of its own), so watch that it
             does not learn those by heart and get worse elsewhere (the user): a brake
             does that by itself, see `CODE.md`, "Brake for games of people".
             Done 31 Dec: a gap of 2% between games learned from and kept apart, the brake
             never acted. It explains 79.9% of the lead there, big6-start and small-maps 78.1%.
      4. [ ] Judge it by the jumps in the user's own saved games too, not only by matches.
      Not used: the final scoring of Fire & Ice, games in which somebody dropped out,
      and factions of the expansion. Player names are left out. Full logs are closed to
      programs on that site; Board Game Arena's terms forbid it altogether.
- [ ] **Small3: copies what big6 thinks one well-chosen move later** (the user, 30 Dec; may
      start by itself once big6 is done and its matches are fine). From small-maps, in its games.
      Why: the evaluation climbs during a game. In the 9 finished saved games players ended
      21.4 (+-2.4) points above what was expected at the start, 9.3 in round 2, 3.0 in round 5.
      The leads add up to 0, so that is about points; in lead every step of its own brings the
      mover +0.19 (+-0.03) on average, and 4% of them over 3 points.
      Tested (30 Dec, `nets/results/climb.txt`, 24 games of small2-full): 16.3 (+-1.0) points
      on instinct, 18.4 (+-1.0) reading 100 ahead. So thinking time explains some 2 of it.
      Position 1, the best move after reading ahead, position 2: big6's judgement of 2 is
      what small3 learns for 1. Mix with the usual judgement of 1 (`guess` in a record can
      hold that, `truth` the real result, so one stock serves every mix).
      Watch out for:
      - One move later takes away the jump at that move, but little of the climb over the
        whole game: big6 is too low about position 2 as well. The probable cause is that it learned from
        practice games with odd moves and without reading ahead. For that, also learn
        real results of games that are played well.
      - The highest of many uncertain judgements is too high on average. The user does not
        mind some of that (30 Dec): now it is far too low, later runs can correct it. So a
        mix may expect up to 3 points per player too many at the start of a game; over 5 is
        too much: then less of "one move later" (these two numbers are Claude's).
      - Real results only from games that are played well: no odd moves (the user agrees).
      - The stronghold in round 1 (the user): for the six factions of `Opening::LIKELY`
        (Swarmlings, Witches, Auren, Nomads, Giants, Alchemists) it may be good, and it is
        undervalued. If only moves the bots like are learned from, the rest goes up and it
        is never built again. So `--openings 0.25` (big6's games have 0.1), all six about
        equally often (now 3, 3, 2, 2, 1, 1). For the other eight it is bad, and the
        networks know: never forced, and no longer always compared (`shorten` does that for
        all factions now; the user, 30 Dec). For the six it always is. The positions that
        follow get the same lessons, one move later too. The position before a forced one does not
        learn from what came after it, but from the best option. Per mix and per faction:
        what it thinks of the stronghold and how often it builds one by choice, next to
        small-maps.
      Built 31 Dec: `big/lessons.py`, `sh big/run-small3-games.sh` (the stock, a fifth of it going
      on from games of people), then `sh big/run-small3-mixes.sh`. The best move is the best of
      6 to 10 options as big6 judges them, so one move of reading ahead, not more yet.
      First compare on the same stock, an hour each: usual, one move later, half and half,
      and with real results. Judge by: jumps per own move, points and lead off per round,
      and matches.
      Done (31 Dec, logs `nets/small3-*.log`, `nets/results/small3-mixes.txt`): all four beat
      small-maps, 57 to 59% over four kinds of matches (+-0.7), and are even with each other on
      one look. With their own 4 the one that also learned real results wins most: 27.8% +-0.9
      on the original and 25.7% +-0.8 on new boards, where 25% is even. It also expects the least
      too few points and is closest about the lead before round 1. So the full training goes on
      from small3-real with mix 1,1,1: `sh big/run-small3-more-games.sh`, `sh big/run-small3.sh`.
      The full small3 is done (1 Jan, log `nets/small3-full.log`, 7M positions more, 4 hours):
      with its own 4 it ends before small3-real 54%, before big6 52.1% +-0.9 on the original
      and 53.6% +-1.0 on random boards. So it is at least as good as its teacher. What it expects
      still rises as much as before during a game: +14.6 points from round 0, lead off by 10.4.
      The good ones of the four are all kept (`nets/small3-now`, `-later`, `-both`, `-real`; 4.5 MB each).
- [x] **A fixed group of opponents for every new network** (the user, 31 Dec): is it better in
      general, or only against the one before it? Matches against each of the four small3 mixes
      that is good, and next to those against networks that learned another way, because the four
      come from the same network and the same games: small-maps, big6 and, in the base game on the
      original map, big5 and small2-full. Every network the same setups, on the original map and on
      new random boards; one table of all against all. Better in general is: ahead of the one before
      it against most of the others too. Start with the four themselves once they are done.
      At one table with `big/party.py`.
      Done for small3 (1 Jan, `sh big/run-group.sh`, 80 minutes for the matches, `nets/results/small3-group.txt`;
      for a later one `NEW=nets/small4/final.pt`): better in general. It ends before every other
      network in all six tables (+-1.1 to 1.6 a pair): the four mixes 51 to 55% on one look and 54 to 59%
      with its own 4 (4 of the 34 pairs are within the error, such as small3-later 50.6%), small-maps
      53 to 70%, big6 61 to 65% and 52 to 55%. Base game: big5 63.4% and 53.0%, small2-full 55.1%
      and 57.7%, big4 68.6% and 65.9%. The closest are big5 and big6 with their own 4.
- [ ] **Auction starts are the default from 31 Dec on** (the user: that is how the game is generally
      played; every network must be able to play with it). Practice games of new trainings:
      `--starts 0.75`: three quarters begin with the points that an auction gives, by what the
      judge thinks of the seats in that game (`auction_points` in `big.rs`), a few points off at
      random. In one of ten everyone gets as many fewer
      as it takes for the lowest to have mostly 0 to 5 (`practice_points`; the user: a light
      nudge, and the game stays fair).
      In 6,000 random setups the lowest start at the table was 5 or less in 1 to 3%, 10 or less
      in 4 to 9% and 15 or less in 12 to 20%, half of the time below about 23. The rest has 20 each. Matches:
      `party.py --auction`, next to some with 20 each. It matters
      most for networks that play to win: with 20 each a weak faction has hardly a chance, so
      they learned who wins from unfair games.
- [ ] **Practice games with forced spade upgrades** (the user, 1 Jan). Built that day
      (`src/ai/digs.rs`, `--digs`); first see what it costs the forced player (`examples/spades.rs`),
      then a short training, with the user's upgrade of round 4 as a test. If forced players do very
      badly, the user wants to see some positions.
      The user's Swarmlings (`games/2027-01-01-swarmlings.json`) upgraded digging in rounds 3 and 4. It is
      rarely strong, but the networks see it so seldom early on that they may not know when it is.
      Rules, from the user:
      - One or two upgrades in a game, by one player. Before round 5 very rarely, except for Halflings and
        Alchemists, or for others when round 4 pays for spades. Never in the first rounds: that ruins the game.
      - Only once the player can afford it (5 coins, 2 workers, 1 priest; Halflings 1 coin). Until then
        the player counts coins as worth extra, so that it chooses coin income and saves up. Only the
        choices, as with areas in big2: what it learns stays the real points.
      - My addition: learn only from what comes after the upgrade, as `Opening` does, and from a judge that
        knows it. Copying big6 teaches no more than big6 knows, so first see what comes out of the
        test of a better judge (`big/deeper.py`).
      What it costs (1 Jan, small3, 3,000 games with and without from the same start, `nets/results/forced-spades.txt`,
      points of lead): -4.8 +-0.2 for everyone; Halflings and Alchemists -3.2 +-0.5. The others once in round 3
      -6.8 +-1.2, round 4 -4.5 +-0.8, round 5 -4.1 +-0.4, round 6 -3.4 +-0.3; twice in rounds 3 and 4 -13.8 +-1.6,
      in 5 and 6 -6.2 +-0.5. Normal enough to learn from. The free games had 0.6 upgrades themselves.
      Short trainings (1 Jan): 12 minutes from small3 on 375,000 positions, with forced upgrades in half of the
      games (`nets/test-digs`) and with none (`nets/test-plain`). No difference. On positions kept apart after
      an upgrade all of them, small3 and big6 too, are right on average: 0.0 +-0.1 points off in
      round 6, 0.7 +-0.6 in round 5, -1.1 +-1.5 in rounds 3 and 4 (88 only); nor is the one closer to the results
      than the other. They judge the user's upgrade of round 4 as before (-0.7, -1.1; played out +7.5
      +-0.5). In the game against the Alchemists (`games/2027-01-01-halflings-alchemists.json`) all four upgrades, of
      both players, were what small3 wanted itself. So nothing to gain here; the bridge is the better lead.
      Two more misjudged moments from that game (`nets/results/disagree-halflings-alchemists-1-jan.txt`): the Halflings'
      2 water instead of 1 earth with the sanctuary in round 1, judged -5.2, played out -0.5 +-0.5 (even); and the
      Alchemists digging F7 and F5 with two spades in round 1, rather than building on E4, judged -2.1, played
      out +13.5 +-1.1. Worth a look together with the bridge: what do these have in common?
      What is known (1 Jan, positions of small3-real, 283 files, judged by big6):
      - Of the players other than Halflings, Alchemists and Dwarves 1% have an upgrade in round 3, 3% in
        round 4, 6% in round 5 and 18% in round 6.
      - There big6 is not too gloomy: after one upgrade the real lead came out 0.2 to 0.5 points
        lower than it expected in rounds 3 to 5, after two upgrades 0.3 to 0.5 higher in rounds 4 and 5. But these are
        upgrades that the network itself liked.
      - The user's two upgrades played out against the favourite of small3, in points of lead
        (small3 400 games a move, big6 300): round 3 -7.4 +-0.5 and -8.7 +-0.7, small3 thought -8.0: fair.
        Round 4 +7.0 +-0.5 and -0.4 +-0.6, small3 thought -1.3: depends on who plays on, so unclear.
      - The bridge A3-C1 in round 5 was the real surprise: small3 thought it 13.5 points worse than building on A2,
        played out it was +9.3 +-0.5 better by small3 and +11.8 +-0.5 by big6.
        After it the user placed the Swarmlings' landscape on A2, which brought an 11-point town tile at
        once. Perhaps it does not see that a bridge prepares this; not looked into yet. Same kind of
        blind spot as the waiting Dwarves and "Towns that are ready but not founded yet".
        All in `nets/results/disagree-swarmlings-1-jan.txt`.
      - **Why** (1 Jan, no training): the bridge merged two loose buildings into the town that was there (4 buildings,
        now 6). Normally that costs the second town. But the Swarmlings' landscape gives a town another tile when it is
        twice as strong as needed, and that was so. small3 judges as if that rule were not there: the same bridge
        with landscapes off is judged -14.5 and is really -17.0 +-0.7; with landscapes on -13.7 and really +9.1 +-0.8.
        Once the landscape is there, its expected lead jumps by some 20 points.
        What may be the cause: no input tells how strong a town is that was already founded (`best_group` only counts
        loose groups), only how many tiles it has. And it is rare in practice games.
      - Is it wider than this? 500 random decisions of small3 with another option played out: judged -5.2, really
        -5.1 on average, so no general bias, but 3 points off per decision beyond luck. Bridges in general
        (401) are judged right: +0.2 +-0.2. Options after which a town is ready for the next turn
        (366) are 0.8 +-0.2 points better than it thinks. (`examples/blind.rs`, results in `nets/results/blind`.)
      - The Alchemists' F7 and F5 are something else, no single jump: after building on E4 the expected lead
        sinks slowly from +7 to -3 during rounds 1 to 3. At the end the area is 7.7 buildings against 11.0 and brings
        2.1 points against 9.9. So it seems not to see so early that E4 leaves the buildings apart. One example only.
      - [x] What big6 thinks (2 Jan, small3's games, `foresight-big6.txt`): founding a town with the landscape raises its expected
            lead by 2.2 +-0.6 on average (21 times in 200 games), other towns by about 0.9. So it has the blind spot too.
      - [ ] How often it happens to the Swarmlings: the first count (2 Jan) was wrong. `blind` left out options judged
            over 15 points worse, and this kind is judged 14 to 17 worse, so 1 was left of 1,000 games. Mended for
            `ONLY=grow`; run it with small3 and big7 once the card is free.
      - [ ] Whether the bot finds the bridge when it reads ahead.
      - [x] Inputs for how strong the towns are and what one more building would join, and practice games in
            which the Swarmlings must do this: in big7 (2 Jan).
- [ ] **Networks with very different styles** (the user, 31 Dec; the PC may train until 1 Jan, 11:00,
      without asking).
      As opponents for the group above, and perhaps against landing in a local optimum.
      1. [x] Three or four different networks at one table (the user finds this interesting).
             Built 31 Dec: `big/party.py`, `src/ai/party.rs`.
      2. [ ] Play to win, revisited. The pilot of 25 Dec (`nets/pilot-win.log`: 48.1% with weight 0.7,
             45.9% for winning only, 49.9% with 0.5) was one hour with an old small network that had to
             learn from nothing who wins. The transformers have always predicted that, and the points
             of all four players. So first test without training: big6 or small3 with its own 4 judges by
             another goal (`Value::new` in `search.rs`), against itself with the usual one:
             - the chance of winning, mixed with the lead (`win=0.3`, `0.5`, `0.7`, `1`; exists);
             - softer: own points minus a weighted average of the others, weights
               exp(points / T). T very large is the lead of now, T very small looks only at the strongest.
               With T = 10 and others at leads of +20, +5 and -15 they count for 80%, 18% and 2%.
               Built 31 Dec (`strong=T`). Try T = 5, 10, 20.
             Done with big6 (31 Dec, `sh big/run-goals.sh`, `nets/results/goals.txt`, 2,400 games a
             table, +-0.8, 25% is even): only winning is weaker (21.7% with auction starts, 23.2% with
             20 each); `win=0.3` and `0.6` make no clear difference (27.2% and 25.5%, 26.1% and 24.7%);
             nor does `strong` (23.9% to 26.3% with auction starts; T = 20 got 28.6% with 20 each, but
             25.4% with an auction). So no goal is better without training.
             The same with small3 (1 Jan, `nets/results/goals-small3.txt`, 6,000 games a table, +-0.5):
             the 28.6% did not come back. `strong=20` 25.6% with an auction and 25.1% with 20 each, the usual
             goal 25.7% and 25.3%; 10 and 5 end a bit further back (47% and 46% before the usual one). But
             `win=0.3` and `0.6` win a bit more: 25.5% and 25.8% against 24.2% with an auction, 25.5% and
             25.6% against 23.9% with 20 each, for as many points. Small, some 1.5 points, and big6 did
             not show it. Only winning: 24.5% and 25.0%, fewer points.
             Judge by wins, not by points. The shortlist is still made for the usual lead, so a small
             gain counts. The goal that does best gets a training, so that the one look learns it too.
      3. [x] A town lover and an area lover: imagined extra points per town, or per building in the
             largest area (built 31 Dec: `Taste` in `src/ai/taste.rs`, `--taste town=5`). Known from big2: up to 1 point per
             building costs nothing, 2 or more makes it weaker, and the style is gone once the nudge
             fades. So here it stays on, in training and in matches, and the one look learns the choices
             with it. `sh big/run-styles.sh` trained both, one that plays to win, one for which the
             strongest opponents count more, and one with the usual goal to compare with. The points it expects include the extra ones, so that it plans for them. Watch that they do not become too weak:
             beating a bad player says little.
             Done 1 Jan, 66 minutes each from small3 (`nets/style-*.log`, `nets/results/styles.txt`; six at
             one table with auction starts, 3,600 games per table, each pair +-1.2):
             - The training itself cost the most: `style-plain`, with the usual goal, ends before small3
               only 39% and 40% of the time on one look and 27% and 28% with its own 4. Not the
               goals, so this says nothing bad about them. Why: see the next point.
             - Against `style-plain` (original and random boards, one look, then own 4):
               towns 50.1, 50.7, 51.3, 50.2%, with 0.25 more towns per game: the style costs nothing.
               winner 48.8, 47.6, 51.1, 51.0%: even. leader 48.3, 50.6, 48.2, 48.6%: even or a bit less.
               areas 45.9, 45.5, 47.7, 46.6%: some 4 points weaker, for 2 more buildings in the area.
             Kept as opponents, but all are too weak to replace small3.
             **Why the plain one got weaker** (the user asked, 1 Jan; `big/causes.py`, results in
             `nets/results/why-weaker.txt`): seven trainings of 3,000 steps (7 minutes) with one change
             each, then 600 games per kind of match against the network it began as. Mean of the original
             map and new boards, +-1.2:
             | Began as | Learned from | One look | Own 4 |
             |---|---|---|---|
             | small3-real | big6's judgement | 50.9 | 50.3 |
             | small3-real | the real results, same positions | 50.7 | 43.7 |
             | small3-real | real results, only where all played well from there (more games, too) | 49.4 | 48.5 |
             | small3 | as style-plain did | 43.2 | 44.1 |
             | small3 | that, with `--remind 30` | 48.8 | 50.8 |
             | small3 | that, with steps of a tenth | 49.0 | 53.0 |
             - Shown: real results as the target damage the judgement of a network that is this good already.
               One result says little (error 86 squared points against 3.6 for big6's judgement) and includes
               the odd moves of practice games. Too large steps for that, and nothing that held it back.
             - Likely: learning to pick from its own judgement, which was getting worse, cost the one look.
               Picks taught by big6 kept it level, but those tests began from another network.
             - Not the cause: the goals, learning by heart (each position 1.4 times here), the positions or
               auction starts (big6 as the teacher on the same ones did no harm).
             - Not tested: odd moves apart, longer runs. None of the seven got clearly better: 53.0 is 2.4
               times its error, the best of many numbers.
      4. [ ] The same styles without the loss (my idea, 1 Jan; not decided): let big6 judge with the goal
             of the style and learn from that with `lessons.py`, as small3 did. It should work at once for winner
             and leader; for towns and areas big6 does not know the extra points to come.
      5. [ ] Idea of 1 Jan, not decided: `win=0.3` or `0.6` as the usual goal when small3 compares its own
             4 or reads ahead (see 2), first tested at the 1 second of thinking on the board. A milder
             leader is not worth a training: see 2.
      6. [ ] `strong=20` on the board (the user, 1 Jan: with thinking it should play more naturally, for instance
             where to build a trading house without giving the leader power). Built that day as a box, off at
             first. The matches of 2 were without reading ahead; still to do: one with, `FILE@N` against
             `FILE@N,strong=20`, judged by wins.
         [x] Only from round 4 on, when the scores are more settled (the user, 1 Jan). Built: `from=4` in `party.py` with
             `--exe big/big-from.exe`. 2,400 games at one table, own 4, auction starts (2 Jan, `nets/results/goals-from.txt`), wins:
             usual goal 23.5%, `strong=20` 24.8%, `strong=20,from=4` 25.9%, `strong=10,from=4` 25.8%, all +-0.7. Ends before the
             usual goal 50.8 +-0.8% of the time (`strong=20,from=4`) and before `strong=20` all game 52.4 +-0.8%. So perhaps 2 more
             wins in 100, no proof yet: about twice the error, and the best of three tries.
         [ ] The same with more games, or with reading ahead, before the board's box counts only from round 4 on.
- [ ] **Who is right where the user and the network disagree** (the user, 30 Dec). Copying
      the user's games would be learned by heart (664 decisions). Instead `examples/disagree.rs`
      plays both moves out, 300 games each, and the results decide.
      1. [x] small-maps on the 10 saved games (30 Dec, `nets/results/disagree-small-maps.txt`):
             it preferred another move by over 1 point in 160 of 664 decisions, by 3.1 on
             average. Played out, the user's moves were as good: -0.08 +-0.26 points of
             lead. The user clearly right (2 standard errors) 48 times, the network 47, unclear 65.
             Where the network was over 5 points sure (20 times): -1.1 +-1.1. A hint that it
             thinks too much of temples: of 15 it wanted, 2 were clearly right and 8 wrong.
      2. [x] The same with big6 once it is trained: as a second judge about the same moments,
             and with its own disagreements.
         Leave out `games/2026-12-30-dwarves.json`: there the user mostly played what the
         bot advised after 30 to 60 seconds, so it does not show how they play.
             Done 31 Dec on 12 games (`nets/results/disagree-big6.txt` and
             `disagree-small-maps-31-dec.txt`; moments that two saved games share count once).
             Where big6 disagreed (184 times): the user clearly right 50, big6 62, on average
             -0.14 +-0.24 for the user's move. Where small-maps did (193): 65, 55 and +0.25
             +-0.25. So perhaps a bit better than small-maps, but still no better than the
             user on one look. In the Dwarves game big6 too wants the town at once.
      3. [x] The same with small3: is it right about these moments more often than small-maps?
             Judge by the same played games for both, or the player decides the answer.
             Done 1 Jan (`sh big/run-group.sh`, the four files `nets/results/disagree-small3-*`; 300 games a
             move, small-maps and small3 each played all of them out once). A little better than
             small-maps, still even with the user:
             - It wants another move in 178 places, small-maps in 193. In small3's the user's move
               brings -0.32 +-0.24 points of lead (small-maps plays it out) or +0.03 +-0.22 (small3
               does); in small-maps' +0.25 +-0.25 and +0.59 +-0.24.
             - Its guess of the difference is off by 3.9 to 4.4 points, small-maps' by 4.0 to 5.1, big6's by 3.9
               to 4.6. But it still overrates its favourite: 2.8 points better, it thinks, while the
               games say about 0.
             - The wait with the town (below): it too wants the town at once, by 2.8 points
               (small-maps 4.0, big6 3.4). Only waiting, without the rest of the user's plan, is played out
               even: -0.7 +-0.6. So the blind spot is still there: it does not see the plan.
      4. [ ] Then perhaps let the moments where the user was right be practised from.
      A blind spot to test big6 and small3 on (the user, 30 Dec): waiting with a town.
      `games/2026-12-30-dwarves-temple.json`, round 4, at the priest to fire. small-maps founds
      a town at once. The user's plan: priest to water for the spade, no town in round 4, then
      the first favor tile is fire 2, which founds two towns in round 5. Played out 300 times:
      lead 8.0 +-0.4 against 2.1 +-0.4. Only waiting, with the priest to fire: 3.5 +-0.4.
      Played by the user (`games/2026-12-30-dwarves-wait.json`, won 144 to 141) small-maps expected
      a lead of about 0 until late in round 6, and it became 19.7. The jump of +10.7 is at the
      town with F6: a turn earlier it did not see that the double dig and the town both fit.
      Before small3: make a new copy of `big` for its games, with the new rule for the
      second spade (`CLAUDE.md`) and the better ways to pay (`Payment` in `plan.rs`).
      The first 2.5M positions all start with 20 points. The games added after that, for the
      full training, mostly have auction starts (the user, 31 Dec), so small3-auction may not
      be needed any more.
      A move that needs a follow-up the bot does not see looks worse here than it is.
      Against landing in a local optimum (asked by the user, 30 Dec; not planned yet): a
      network that predicts people's moves takes a seat in some practice games or proposes
      moves; imagined extra points for towns, shipping and so on, per player and game, as
      with areas. The results of the games stay the targets.
- [x] **Teach a network the extra tiles, the special landscapes and both turn orders**
      (the user, 29 Dec). Built that evening: inputs, codes for the moves, mixed practice
      games, forced tries, and playing while learning (`big/live.py`; how it works is in
      `CODE.md`). Done 29 Dec: `sh big/run-small-tiles.sh`, 2 hours from small2-full,
      log `nets/small-tiles.log`. On one look against small2-full, 1,800 games each: base game
      50.3% ±0.9, clockwise 51.1% ±0.9, tiles 72.5% ±1.0, landscapes 56.1% ±1.0, both
      77.4% ±1.0. Most of the gain came in the first half hour.
      A first run (`nets/small-tiles-first`) was stopped after 33 minutes: tiles 65.7%,
      tiles and landscapes 73.1%, but base game 44.4% (600 games each, one look).
  - Good if it clearly beats small2-full with the tiles, and stays at about 50% without.
  - Two trials of 10 minutes, one look against small2-full, 900 games each, ±1.4:
    base game 43.9%, tiles 51.4%, tiles and landscapes 57.5%; then with reminders of the
    base game (`--remind`) and half the learning rate 48.7%, 57.2% and 64.2%. Changed
    both at once, so which of the two helped is not known. The second one again, 1,200
    games each, ±1.2: base game 48.5%, clockwise 47.3%, tiles 59.6%, tiles and
    landscapes 65.0%. The reminders left out clockwise games.
  - Strength of the reminder, 1,000 steps on the games of the first run, then 1,500 games
    against small2-full, base game and tiles with landscapes: 2: 45.7% and 73.2%; 10, also
    clockwise: 47.7% and 74.9%; 30, also clockwise (chosen): 49.5% ±1.0 and 73.6% ±1.1.
  - How often it uses them, 12,000 games against itself without forced tries, seen halfway
    round 6: landscape 51% of players (Fakirs 97%, Giants 95%, Mermaids 92%, Alchemists
    88%; Engineers 20%, Halflings 8%, Darklings 6%, Chaos Magicians 3%); bonus card 9 held
    by someone in about half of the later rounds; town tiles taken: 2 keys 73%,
    11 points 63%, shipping 23% of its copies.
  - [ ] Still to do: what each is worth when played out, and whether the factions that
        hardly place their landscape are right.
  - About 60,000 human games have all five tiles; none have the landscapes.
  - The small `.net` networks can't learn this: no use as teachers here.
- [ ] **One small network for any board** (the user, 29 Dec; steps and order are theirs,
      the details below a proposal). Now `place` and `near` know the original map by
      heart; `moved` only adapts them, see "Other maps" in `CLAUDE.md`.
  1. [x] Teach it the new tiles on the original map (small-tiles, above).
  2. [x] A way to give it any board. Done 29 Dec (`Sites`, `Atlas`; see "Any map" in
         `CODE.md`). It was proposed so: `near` (who looks at whom) no longer
         learned per pair of hexes, but looked up from what two hexes are to each
         other: distance, shipping needed, bridge or not. `place` replaced by facts per
         hex: river, edge, land around it. Land hexes stay the tokens; the number may
         differ (77, Fjords 80), so filled up to a maximum and masked. The map is kept
         once on the card with a number, not sent with every position.
  3. [x] Done 30 Dec in half an hour: `sh big/run-small-maps.sh`, log
         `nets/small-maps-start.log`. On one look against small-tiles, 1,800 games: base
         game 49.0% ±0.8, tiles and landscapes 51.0% ±0.9. On maps neither ever saw, 600
         games, against small-tiles as `moved` adapts it: Fire & Ice side 1 60.2% ±2.0,
         side 2 49.6% ±1.6, Loon Lakes 58.6% ±1.9, Fjords 60.4% ±1.8. Train the new inputs on the original map only, until it is as good as the
         network from step 1. That one is the teacher (`small.py --full`): both see the
         same position, and the new one is corrected towards its answer. To begin
         close: keep what it knows by heart as a correction on top of the new inputs,
         and fade that out while it copies. Measured on small2-full, 1,500 base
         positions, expected lead (spread 13.6 points): without `place` it is off by 4.4
         points, with `near` from distance, shipping and bridge by 1.7, both 4.7. So
         `place` holds most of what it knows of the map.
  4. [x] A builder of random boards that could be real ones (29 Dec; the user likes the
         boards): `random_map` in `src/builder.rs`, all rules in `flaw` there. 1 in 4 has
         lakes, the others one or two rivers. Page: `images/random-boards.html`.
         100,000 boards take some 9 minutes of one thread.
  - The user, 30 Dec, 01:00: when step 5 is done, a further training may start on top of that
    network without asking; how is decided from the results. Code and networks of this work may be committed and pushed (the user, 30 Dec).
    If the small network no longer improves: let it play games to train big5 on, for big6.
  5. [x] Done 30 Dec, 4 hours (`big/run-small-maps.sh`, log `nets/small-maps.log`): `live.py`
         on all five real boards, 16% of the games each, and 20% on random ones. On one
         look against small-maps-start: original 50.5% ±0.8, with tiles and landscapes
         52.7% ±0.9, Fire & Ice 61.4% ±1.3 and 56.3% ±1.2, Loon Lakes 64.4% ±1.2, Fjords
         64.3% ±1.4, random boards that it never practised on 60.1% ±0.8. It did not
         learn boards by heart: it explains the lead no worse on new ones. On the new
         boards it levelled off after some 100 minutes, so now it makes games for big6.
- [x] **Big6** (the user, 30 Dec): big5 has never seen the tiles, landscapes or other maps.
  1. [x] The same inputs as small-maps, with the same answers at first (30 Dec).
  2. [x] Done 30 Dec in two hours: `sh big/run-big6-start.sh`, log `nets/big6-start.log`. It
         copies big5, and small-tiles where there are extra tiles or landscapes: there
         small-tiles explains 71% of the final lead, big5 65%. On one look against big5,
         original base game, 50.3% ±1.1, with its own 4 50.2% ±1.3; against small-tiles with
         tiles and landscapes 50.5% ±1.1; against small-maps on Fjords 39.0% ±1.6, as it has
         only seen the original map.
  3. [x] Games of small-maps on all maps: `sh big/run-small-maps-games.sh`, 16.2M positions
         on 30 Dec until 23:00; besides those the games it learned from itself, 7.2M positions.
  4. [x] Learn from both, some 8 hours: `sh big/run-big6.sh`, from big6-start, log
         `nets/big6.log`. The user agreed (30 Dec): starts that evening. Tried for 25
         minutes on 30 Dec, resuming too. It learns from real results, as big5 can't judge what
         is new to it. `--remind 30`: on the original map it also stays close to what big6-start
         thinks. After 10 minutes the part of the lead it explained there was 0.3 points under
         big6-start with it, 0.7 without; on the other maps it made no difference (one try
         each). It may also hold it back there: if big6 does not beat big5 on the original
         map, go on with less.
         Done 31 Dec, 07:11 (strength: `CLAUDE.md`). Its judgement is clearly better than
         small-maps' on every map, its one look only as good. On the original map it is
         hardly better than big5 (51.6% ±0.9), perhaps because of that reminder.
- [ ] **Look for the fairest board** (the user, 29 Dec), once a network plays any board
      well: let it play many games on each of many random boards and keep those where all
      14 factions score about equally. First measure the same on the five real boards,
      to compare with. Fair as this bot plays: a faction it plays badly looks weak on
      every board. Check the best few again with new games, as the best of many is
      partly luck.
- [ ] **Tell the big networks how the turn order is determined**: the input is there since
      29 Dec, see above. Then all fitting human games can be used, whichever they chose:
      some 70,000 instead of 61,000. All games up to and including big4's are clockwise.
- [ ] Last step, once a big network is strong enough: a training on games with only
      good moves (no 2% random moves, lowest temperature), so that their cost goes
      out of the evaluations. Until then the random moves stay (the user, 28 Dec).
      Keep the result only if it wins a match against the network it came from.
- [x] **Better practice games than the teacher's** (the user, 27 Dec; done: small1 plays
      about 95 games a second and big5 learned from those). It gives 70 to
      75% of what is learned, but plays much worse than big3. First measure how
      many games a second big3 plays on its one look alone (now some 6 judgements
      per decision, 3 games a second; the teacher 330). Then try trainings with
      less or none of the teacher's games. If that is too slow: copy big3 into a
      small transformer with a `Chooser`, on the graphics card; copying it into
      the old kind of small network did not work.

## Next: big5
- [x] Done on 29 Dec with `--order`, on 4.66M games of small1 in the new turn order
      instead of games by big4: 59.9% ±1.0 against big4 with its own 4.
- [ ] Measure what the new turn order does to how well big4 judges positions.
- [ ] The distances (`--far`) did not help in 45 minutes: 49.9% ±0.9.

## Next: factions and auction
- [ ] If the areas are still too small there: use more setups with one
      neighbouring pair in the next training (now 15% of the games).
- [ ] **Big3**, decided by the user on 26 Dec. In the training of 27 Dec: all but
      the auction, which waits for a later one. The parts:
  - choosing moves directly ("Look once" above), not only judging positions;
  - games that start with the faction auction (below);
  - again a nudge towards large areas and many buildings at first, tapering off
    towards the end, so the network finds the switch from building to points
    itself. The nudge of big2 (0 to 2 per building in the area) worked only
    while it was on: largest area 12.5 in practice games, 11.8 once it had
    faded. Try a few strengths briefly first, and fade more slowly. Losing matches while the
    nudge is on is fine; judge at the end, against big2 without a nudge.
  - practice games that start with unusual openings, such as a stronghold in
    round 1 or 2 (added 26 Dec). The teacher never had one that early with
    Swarmlings in 2,664 games, and undervalues it: in the user's game it expected
    a lead of -17.4 where 700 replays ended at -7.7. First check whether big2
    has the same blind spot. Afterwards compare the win rate of Swarmlings,
    now the weakest faction (4% for the hour 8 bot, 25% is even).
    How (the user, 26 Dec): in part of the practice games, force a player to
    build the stronghold in round 1, or forbid it, for every faction; the rest
    of the game is played freely. Learn only from positions after the forced
    choice, and don't teach the move prediction that the forced move was good.
    Measured with big2 on 26 Dec: points of lead a stronghold in round 1 gains,
    from the first moment it is possible, at first glance and played out (150
    setups each, about ±1.3): Giants +1, +19; Alchemists +3, +12 (but see the
    flaw with points below); Swarmlings -15, -1; Auren -5, -5; Witches -23,
    -10; Nomads -14, -16; all others clearly worse, -24 to -57. With 5 points
    per stronghold in round 1 (240 new setups, ±2.2; without in brackets):
    Giants +21 (+19), Alchemists +19 (+10), Auren 0 (-7), Swarmlings -4 (-1),
    Witches -6 (-13), Nomads -9 (-16). So practise it
    most with Giants, Swarmlings, Witches and Alchemists.
  - Why the nudge may work: in 800,000 round 6 positions of big2, a player's lead is
    3.4 points higher per extra building (same faction). First in area with
    15+ ends 18.9 ahead, with 13 it is 15.4. Being ahead in points and
    having more buildings hardly go together (correlation 0.2). At an equal
    score in round 4, one more building still means 2.2 points more lead at the
    end. No proof yet: it doesn't compare different choices in one position.
  - May help too: go back to round 3 or 4 of games with a large area and play
    on from there many times. Don't just repeat those games: that teaches too
    much optimism.
- [x] Does big2 have the Swarmlings blind spot too? Yes
      (`games/2026-12-26-swarmlings.json`, the user in seat 1, won with 159). Its
      instinct puts the stronghold in round 1 (move 47) at a lead of -22 and a
      temple at -12. In 150 replays each by big2 itself the stronghold ended at
      +2.9 ±0.9 and the temple at -9.9 ±0.7. A clear test for big3.
- [x] **Alchemists can pay with points first** (`src/ai/plan.rs`, 26 Dec).
      Before, the bots could only do so when all power was gone, burning
      included, so they never saw what experts do a lot (the user).
      Big2 hardly uses it yet (2.4 points a game instead of 0.9, lead +0.4
      ±0.4): it has to learn this in training. Its Alchemists upgrade digging
      0.4 times a game, its Halflings 2 times.
  - Also test, from the user: Alchemists and Halflings should upgrade digging
    and dig a lot in the round that pays 2 points per spade.
- [x] **Power is no longer wasted** (`src/ai/plan.rs`, 26 Dec, from the user).
      Before passing, bots can convert just enough power to lose no income, or
      everything into coins, workers or a priest. With room for fewer than 4
      power, they can turn 1 or 2 into coins before an action, so power from
      neighbours still fits. In the last round, passing converts all of it.
      No gain yet with big2 on instinct (1,200 games, both changes against
      neither): 49.7% ±0.9 wins, lead -0.1 ±0.1, though it picks a new option
      twice a game. Measure again after big3.
- [x] New `big/big.exe` for big3, so its practice games have both.
- [ ] **Towns that are ready but not founded yet** (`games/2026-12-26-witches.json`,
      the user as Witches, seat 3, lost 136 to 138 against big2). The user kept two
      towns for round 6 (5 points per town, and 5 more for Witches). Big2's
      instinct missed them, even one move away: lead -14.8 at the start of round
      6, while its own 100 replays from there ended at +10.5 ±0.3.
  - In big2's own games towns are priced in well (jump of 1.4 on average), also
    by bridge or with a sanctuary, so what is special here is not known yet.
  - Ideas for big3: tell the network which players can found a town with one
    more move (like the outlook inputs for area), and start some practice games
    from positions in the user's saved games. Test on this game and the other two.
- [x] **Faction auction**, in the engine and on the board, so a bad faction at
      the start is made up for in points. Rules, from the user (26 Dec):
  - Four factions go up for auction. Three choices in the board's drop-down:
    each player picks one (the usual way), fully random, or random with only
    one neighbouring pair.
  - A faction is worth 40 starting points instead of 20. Players take turns;
    a bid means accepting fewer points for a faction (35, then 34, ...).
  - Whoever is outbid bids again, on the same faction or on any other.
  - It ends as soon as every faction has a bid, usually when someone who was
    outbid takes the last one for 40. Everyone starts with the points they bid.
  - The seat (turn order) comes with the faction, so bids cover that too.
  - Bots can bid with the network: its predicted points per faction say how
    many points each one is worth.
  - Also in the next training. When bots choose for free (a quarter of the
    practice games) they nearly always take brown, black, gray and green or red.
  - Planned for after big6 and small3 (the user, 30 Dec), to compare their own play with
    the bots on equal terms. Someone can end up with 0 points; power is then limited by
    the points to pay for it, which `leech_gain` already does.
  - Needed in the engine: starting points per seat, now `START_VP` for all; the bidding as
    a phase before the first dwellings; the board; saved games.
  - A bot takes the faction with the most expected points after its bid, so no training
    just for bidding. Better than one look: play the start out a few hundred times.
  - But all practice games began with 20 points for everyone, so no network has seen a
    round 1 with 0 to 10, where power can't be paid for. Decided by the user on 30 Dec:
    first small3 with normal starts, then build the auction, then **small3-auction**, a
    shorter training from small3 on its own games. In part of those one or two players
    start low, mostly with 0 to 5 points, sometimes 6 to 12, the others with 20 to 40, or
    as a real auction ends; from 20 on nobody runs out of points to pay for power. Before
    that, count in saved games how much players spend on power early on, to see where low
    begins. The rest are normal games, so that it doesn't forget those. Learn from the real
    results, as big6 has not seen low starts either. Afterwards: does what it expects with
    0, 5, 10, 20 and 40 points fit how such games end, and is it still as good as small3
    in the normal game?
  - Built 1 Jan for the board: `src/auction.rs`, how it works is in `CODE.md`. Small3 and big6 bid
    in one look, and go to 0 at once for a faction over 40 points better than the worst (the user). Chosen while building: whoever is outbid waits until their turn around the table; an
    offer held at 0 can't be taken; who picks first has seat 1 on offer. Not done: play the start
    out to bid better, and the small3-auction training (about half of what small3 learned had
    auction starts already).
  - Measure the user by their lead rather than by wins, without the bot's advice.

## Big7 (2 Jan 2027, the user: keep the card busy while asleep)
- [x] Games by small3 on all maps, half of them with auction starts (`sh big/run-big7-games.sh`): 12.0M positions, and 3.5M that go on
      from games of people. Done 2 Jan, 11:55.
- [ ] Running since 2 Jan, 11:56:
      8 hours from big6 on those (`sh big/run-big7.sh`, log `nets/big7.log`, final matches included). Small3 plays better
      than big6 by now, so its games can teach a big network more, as small1's did for big5 and small-maps' for big6.
- [ ] New inputs about towns (`src/ai/towns.rs`), for the bridge that small3 misjudged. Afterwards: does big7 see that
      bridge (the Swarmlings' A3-C3 in round 5: judged -13.7, really +9.1 +-0.8), and is it closer with `ONLY=grow` and `ONLY=town` of
      `examples/blind.rs`?
- [ ] Then small4 from small3 with big7 as the judge, as small3 from big6 (`run-small3*.sh`).

## A better judge: big6 reading ahead (done 2 Jan 2027, results in `nets/results/deeper.txt`)
- [x] 119,121 positions judged both ways. Reading ahead explains 74.4% of the real lead, one look at the position 73.6%:
      a real difference (squared error -1.95 +-0.07) but a small one.
- [x] Two short trainings from small3 (1,000 steps) on the same positions: learning from reading ahead beats learning from
      first sight (51.8% +-0.7 with its own 4, 51.0% +-0.7 on one look), but both became weaker than small3 itself
      (own 4: 45.0% and 44.4% +-1.0). So no reason for a long training with it: judging this way is slow, the
      gain is small, and with so few positions small3 gets worse. First a better big network (big7).

## The best lambda, worked out rather than trained (agreed with the user, 2 Jan 2027: after small4, to choose lambda for big8)
- [ ] From some 2,000 positions of different games, all rounds equally, let small4 play each on 100 times and keep the judgement
      of every position on the way, by the network that will judge big8's games (big7 or small4). The average of the 100 is what a position is worth. Each of those games also gives the target
      that the position would have had, for every lambda: which is closest on average, and does that differ per round?
      Compare a target with the average of the other 99, and square the misses. A guess: under an hour of the card.
      Measure apart: how far the judge is off on average, and how much luck there is, per round and per distance.
- [ ] The catch: this finds the best lambda for a single lesson. Luck averages out over many lessons, mistakes of a judge do not,
      so in training the best is higher. So use it for the shape over the rounds and for which values to try, and then
      train two or three copies on the same games with different ones.

## Digging halfway with workers (the user, 2 Jan 2027)
- [x] The bots could not do it, so neither could the advice. Now they can, one step at a time, when digging is
      upgraded twice: towards their own colour, or out of an opponent's colour (to block). Offered in 3.4% of all
      decisions, 11 options on top of about 90. `examples/halves.rs`, small3 at all seats, from the first such
      dig on with against without (results in `nets/results/halves-small3.txt`), lead in the games it came up in:

      | | games with it | lead there | over all games |
      |---|---|---|---|
      | all factions, one look | 7.9% | -0.2 +-0.3 | -0.01 +-0.02 |
      | all factions, own 4 | 7.5% | 0.0 +-0.2 | 0.00 +-0.02 |
      | all, the best one always judged | 8.9% | -0.4 +-0.3 | -0.03 +-0.03 |
      | Dwarves, own 4 | 2.6% | +0.7 +-0.3 | +0.02 +-0.01 |
      | Dwarves at any digging level, own 4 | 8.0% | +1.0 +-0.2 | +0.08 +-0.02 |

      So blocking like this gains nothing yet, but small3 never practised it. Not measured: reading ahead.
- [x] Dwarves and Fakirs get 4 points per tunnel or flight, so with those they may at any digging level (the
      user). Own 4, 2,000 games each, other ones than above: Dwarves 9.4% of games, lead there +1.0 +-0.2, over
      all +0.10 +-0.02; Fakirs 11.4%, +0.5 +-0.2, over all +0.05 +-0.02. Nearly always in round 6.
- [ ] See whether blocking gains something once a network has practised with it (any new training has it,
      with a new copy of `big.exe`).

## Later
- [ ] Ask whether `D:/hexterra/positions/teacher-run3/for-training-big1` (32 GB, old format) can go.
- [ ] Measure how much 1 second of thinking adds for the big network.
- [ ] **Keep what was read** (29 Dec): built, `Memory` in `src/ai/search.rs`, a
      box on the board. All three bots share one tree, go on from the part below
      the move played, and read on while the person thinks. While it does, 16
      options of the person get lines by how often the user plays the first
      favourite, the second and so on (`PERSON`): 22,000 instead of 140 positions
      were of use after the third favourite. "Show best move" starts from it and
      adds to it (`Memory::advise`), and so does the ? next to every move, which
      compares that move with the 3 best others. Still to do: measure what it
      gains.
- [ ] **Fuller groups of lines** (29 Dec, `Settings::group`, now 128; 0 is the old
      way): 2.5 times as many lines per second. A match of 150 games at 500 lines
      against 200 hit its limit of 45 minutes without a result. Repeat it in
      small parts (`ai match A@500,group=128 A@200,group=0`).
- [ ] **A shortlist as long as needed** (the user, 29 Dec), after that: options up
      to 90% of the softmax of the first look, instead of always 4. At least 2 or
      3 because of blind spots, at most about 12, and with softer percentages: the
      first look is too sure of itself. Low priority: the search already spends
      few lines on bad options, and the best of 4 costs only 0.02 points. What is
      left is speed, as fewer positions are scored: perhaps a fifth more lines.
- [ ] Let training use several graphics cards: one learns, the others play.
- [ ] Let the bots play for the win instead of the lead.
- [ ] Add the results of run 3 and the big network to the experiments document.
