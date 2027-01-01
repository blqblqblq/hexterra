//! What a player is after: normally the largest lead over the average of the
//! others, but opponents that play for something else teach other things.

use super::bot::won;
use crate::data::ROUNDS;
use crate::*;

/// What a certain win is worth in points, when playing for the win. In a close
/// game one point more or less then matters about as much as it does otherwise.
pub const WIN_POINTS: f32 = 40.0;

/// Everything 0 is the usual game.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Taste {
    /// Extra points for every town.
    pub town: f32,
    /// Extra points at the end for every building in the largest area.
    pub area: f32,
    /// How much the strongest opponents count: those who will end with so many
    /// points more count e times as much. 0 for all of them equally.
    pub strong: f32,
    /// How much the chance of winning counts, against the points.
    pub win: f32,
    /// The first round in which `strong` and `win` count, see `at`; before that the usual
    /// lead. Only `party.rs` looks at it.
    /// Early on nobody knows yet who will be the strongest (the user's idea).
    pub from: u8,
}

impl Taste {
    /// Reads `town=5,win=0.5`; an empty text is the usual game.
    pub fn parse(text: &str) -> Result<Taste, String> {
        let mut out = Taste::default();
        for part in text.split(',').filter(|p| !p.is_empty()) {
            let bad = || format!("not a taste: {part}");
            let (name, value) = part.split_once('=').ok_or_else(bad)?;
            let value = value.parse::<f32>().ok().filter(|x| x.is_finite() && *x >= 0.0);
            let value = value.ok_or_else(bad)?;
            match name {
                "town" => out.town = value,
                "area" => out.area = value,
                "strong" => out.strong = value,
                "win" if value <= 1.0 => out.win = value,
                "from" if value.fract() == 0.0 && value <= ROUNDS as f32 => out.from = value as u8,
                _ => return Err(bad()),
            }
        }
        Ok(out)
    }

    /// What counts for a decision in this round.
    pub fn at(&self, round: u8) -> Taste {
        match round >= self.from {
            true => *self,
            false => Taste { strong: 0.0, win: 0.0, ..*self },
        }
    }

    /// Points so far, as this taste counts them. The area only counts at the
    /// end, like its real points.
    pub fn points(&self, s: &State, q: usize) -> f32 {
        let p = &s.players()[q];
        let mut out = p.vp as f32 + self.town * p.towns as f32;
        if self.area > 0.0 && s.is_over() {
            out += self.area * p.network_size() as f32;
        }
        out
    }

    /// Whether points mean something else than in the rules.
    pub fn counts_differently(&self) -> bool {
        self.town > 0.0 || self.area > 0.0
    }

    /// What `s` is worth to a player, in points, if everyone still gets
    /// `further` points and this is the player's chance of winning.
    pub fn worth(&self, s: &State, seat: usize, further: [f32; 4], win: f32) -> f32 {
        let end: [f32; 4] = std::array::from_fn(|q| self.points(s, q) + further[q]);
        let others = (0..4).filter(|&q| q != seat);
        let theirs = if self.strong > 0.0 {
            // From the highest, or the numbers get too large.
            let top = others.clone().map(|q| end[q]).fold(f32::NEG_INFINITY, f32::max);
            let weight = |q: usize| ((end[q] - top) / self.strong).exp();
            others.clone().map(|q| weight(q) * end[q]).sum::<f32>()
                / others.map(weight).sum::<f32>()
        } else {
            others.map(|q| end[q]).sum::<f32>() / 3.0
        };
        let win = if s.is_over() { won(s, seat) } else { win };
        (1.0 - self.win) * (end[seat] - theirs) + self.win * WIN_POINTS * win
    }
}
