//! The calendar, and what the time of year does to plants and people.

use super::Settlement;

/// Seconds in one season.
pub const SEASON: f32 = 120.0;
/// The first year starts a little into spring, once the snow has gone.
const HEAD_START: f32 = SEASON * 0.25;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub fn name(self) -> &'static str {
        match self {
            Season::Spring => "Spring",
            Season::Summer => "Summer",
            Season::Autumn => "Autumn",
            Season::Winter => "Winter",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Calendar {
    /// Counting from 1.
    pub year: u32,
    pub season: Season,
    /// How much of the season has passed, from 0 to 1.
    pub through: f32,
}

impl Calendar {
    pub fn at(elapsed: f32) -> Self {
        let t = (elapsed + HEAD_START) / SEASON;
        let count = t as u32;
        Self {
            year: count / 4 + 1,
            season: [
                Season::Spring,
                Season::Summer,
                Season::Autumn,
                Season::Winter,
            ][count as usize % 4],
            through: t.fract(),
        }
    }

    /// How much of the open ground lies under snow, from 0 to 1.
    pub fn snow(&self) -> f32 {
        match self.season {
            Season::Winter => ramp(self.through, 0.05, 0.35),
            Season::Spring => 1.0 - ramp(self.through, 0.0, 0.2),
            _ => 0.0,
        }
    }

    /// How many leaves broadleaf trees have, from 0 to 1.
    pub fn foliage(&self) -> f32 {
        match self.season {
            Season::Spring => ramp(self.through, 0.02, 0.25),
            Season::Summer => 1.0,
            Season::Autumn => 1.0 - ramp(self.through, 0.6, 1.0),
            Season::Winter => 0.0,
        }
    }

    /// How fast crops grow, compared with spring and summer.
    pub fn crop_growth(&self) -> f32 {
        match self.season {
            Season::Spring | Season::Summer => 1.0,
            Season::Autumn => 0.6,
            Season::Winter => 0.0,
        }
    }

    /// Whether a crop sown now still has time to ripen before the frost.
    pub fn is_sowing_time(&self) -> bool {
        match self.season {
            Season::Spring => self.snow() == 0.0,
            Season::Summer => self.through < 0.5,
            _ => false,
        }
    }

    /// Whether ripe crops should come in. They keep standing until autumn.
    pub fn is_harvest_time(&self) -> bool {
        matches!(self.season, Season::Autumn | Season::Winter)
    }

    /// Walking speed off the paths. Paths are kept clear of snow.
    pub fn pace(&self) -> f32 {
        1.0 - 0.3 * self.snow()
    }
}

impl Settlement {
    pub fn calendar(&self) -> Calendar {
        Calendar::at(self.elapsed)
    }
}

/// Rises smoothly from 0 at `from` to 1 at `to`.
pub fn ramp(x: f32, from: f32, to: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
