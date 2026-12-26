use crate::files::Files;
use crate::map::Tick;
use easel_net::{Result, Value};

/// Where Easel keeps the settings of a game, below the public folder.
const SETTINGS: &str = "game-settings.json";
/// What the settings can say. Anything else counts as the first one, as it does in the game.
const RATES: [u32; 2] = [60, 30];

/// How many steps a game takes in a second. There is one for its physics, rules and prediction, and it stays
/// the same for as long as a server runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TickRate(u32);

impl Default for TickRate {
    fn default() -> Self {
        Self(RATES[0])
    }
}

impl TickRate {
    pub fn new(per_second: f64) -> Self {
        let known = RATES.into_iter().find(|&rate| f64::from(rate) == per_second);
        known.map_or_else(Self::default, Self)
    }

    /// The one that a game has. Those from before there was a setting have no such file, or say nothing.
    pub(crate) fn of(files: &Files) -> Result<Self> {
        let Some(bytes) = files.find(SETTINGS)? else {
            return Ok(Self::default());
        };
        let settings: Value =
            serde_json::from_slice(&bytes).map_err(|error| format!("{SETTINGS} is not valid: {error}"))?;
        Ok(settings["tickRate"].as_f64().map_or_else(Self::default, Self::new))
    }

    pub fn per_second(self) -> u32 {
        self.0
    }

    /// Seconds that a step takes.
    pub fn dt(self) -> f32 {
        1.0 / self.0 as f32
    }

    /// The time at which a step begins.
    pub fn seconds(self, tick: Tick) -> f64 {
        f64::from(tick) * f64::from(self.dt())
    }

    /// How many steps some seconds take.
    pub fn steps(self, seconds: f32) -> Tick {
        (seconds / self.dt()).round() as Tick
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_from_the_settings_of_the_game() {
        let rate = |json: Option<&str>| {
            let mut files = Files::given();
            if let Some(json) = json {
                files.add(SETTINGS, json.as_bytes().to_vec());
            }
            TickRate::of(&files).map(TickRate::per_second).map_err(|error| error.to_string())
        };
        assert_eq!(rate(Some(r#"{ "width": 1280, "tickRate": 30 }"#)), Ok(30));
        assert_eq!(rate(Some(r#"{ "tickRate": 60 }"#)), Ok(60));
        // As `gameSettings` of Easel reads them.
        for other in [None, Some("{}"), Some(r#"{ "tickRate": 45 }"#), Some(r#"{ "tickRate": "30" }"#)] {
            assert_eq!(rate(other), Ok(60), "{other:?}");
        }
        assert!(rate(Some("{")).unwrap_err().starts_with("game-settings.json is not valid"));
    }

    #[test]
    fn counts_in_seconds() {
        for (rate, second, third) in [(60.0, 60, 20), (30.0, 30, 10)] {
            let rate = TickRate::new(rate);
            assert_eq!((rate.steps(1.0), rate.steps(1.0 / 3.0)), (second, third));
            assert!((rate.seconds(second * 100) - 100.0).abs() < 0.0001);
        }
    }
}
