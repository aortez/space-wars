//! Persistent match and unattended-activity preferences.

use serde::{Deserialize, Deserializer, Serialize, de::IgnoredAny};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MatchSettings {
    /// Zero permits an unlimited match. Positive values are gameplay seconds.
    #[serde(deserialize_with = "match_seconds")]
    pub time_limit_seconds: u32,
    /// Brightness of the distant stars in player views.
    pub starfield: Starfield,
    /// Seed air profiles when a normal Spacewars match starts.
    pub atmospheres: bool,
    /// Set prevailing winds in occupied atmospheric layers at match start.
    pub wind: bool,
    /// Allow occasional localized gusts when air and wind are on.
    pub storms: bool,
    /// Establish grass and moss when a new material match is built.
    pub plants: bool,
    /// Seed fish in suitable lakes at match creation.
    pub wildlife: bool,
    /// Climate for lake evaporation and plant growth in the next match.
    pub climate: MatchClimate,
    /// How players begin a Spacewars match (in ships or stranded on foot with a Field Foundry).
    pub start: MatchStart,
}

impl Default for MatchSettings {
    fn default() -> Self {
        Self {
            time_limit_seconds: 600,
            starfield: Starfield::default(),
            atmospheres: true,
            wind: true,
            storms: true,
            plants: false,
            wildlife: true,
            climate: MatchClimate::default(),
            start: MatchStart::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MatchStart {
    Planetary,
    #[default]
    #[serde(other)]
    Ships,
}

impl MatchStart {
    pub const CHOICES: [Self; 2] = [Self::Ships, Self::Planetary];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ships => "Ships",
            Self::Planetary => "Planetary",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Ships => "ships",
            Self::Planetary => "planetary",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MatchClimate {
    Mild,
    Humid,
    Arid,
    Frost,
    #[default]
    #[serde(other)]
    Varied,
}

impl MatchClimate {
    pub const CHOICES: [Self; 5] = [
        Self::Varied,
        Self::Mild,
        Self::Humid,
        Self::Arid,
        Self::Frost,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Varied => "Varied",
            Self::Mild => "Mild",
            Self::Humid => "Humid",
            Self::Arid => "Arid",
            Self::Frost => "Frost",
        }
    }
}

impl MatchSettings {
    pub fn normalized(self) -> Self {
        Self {
            time_limit_seconds: self.time_limit_seconds.min(3600),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Starfield {
    Off,
    Dim,
    Bright,
    #[default]
    #[serde(other)]
    Normal,
}

impl Starfield {
    pub const CHOICES: [Self; 4] = [Self::Off, Self::Dim, Self::Normal, Self::Bright];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Dim => "Dim",
            Self::Normal => "Normal",
            Self::Bright => "Bright",
        }
    }
}

#[test]
fn match_sky_defaults_for_older_settings_and_round_trips() {
    let old: MatchSettings = toml::from_str("time_limit_seconds = 60").unwrap();
    assert_eq!(old.starfield, Starfield::Normal);
    assert!(old.atmospheres);
    assert!(old.wind);
    assert!(old.storms);
    assert!(!old.plants);
    assert!(old.wildlife);
    assert_eq!(old.climate, MatchClimate::Varied);
    let unknown: MatchSettings = toml::from_str("climate = 'future-climate'").unwrap();
    assert_eq!(unknown.climate, MatchClimate::Varied);
    for climate in MatchClimate::CHOICES {
        let settings = MatchSettings { climate, ..old };
        let stored = toml::to_string(&settings).unwrap();
        assert_eq!(
            toml::from_str::<MatchSettings>(&stored)
                .unwrap()
                .normalized(),
            settings
        );
    }
    assert!(!MatchSettings::default().plants);
    assert_eq!(
        old,
        toml::from_str("time_limit_seconds = 60\nplants = false").unwrap()
    );
    assert_eq!(old.start, MatchStart::Ships);
    let planetary: MatchSettings = toml::from_str("start = 'planetary'\nplants = true").unwrap();
    assert!(planetary.plants);
    assert_eq!(planetary.start, MatchStart::Planetary);
    assert_eq!(
        toml::from_str::<MatchSettings>(&toml::to_string(&planetary).unwrap())
            .unwrap()
            .normalized(),
        planetary
    );
    let unknown_start: MatchSettings = toml::from_str("start = 'future-mode'").unwrap();
    assert_eq!(unknown_start.start, MatchStart::Ships);
    let off: MatchSettings =
        toml::from_str("atmospheres = false\nwind = false\nstorms = false\nwildlife = false")
            .unwrap();
    assert!(!off.storms);
    assert!(!off.wildlife);
    assert!(!off.wind);
    assert!(!off.atmospheres);
    assert_eq!(
        toml::from_str::<MatchSettings>(&toml::to_string(&off).unwrap())
            .unwrap()
            .normalized(),
        off
    );
    for starfield in Starfield::CHOICES {
        let settings = MatchSettings { starfield, ..old };
        let stored = toml::to_string(&settings).unwrap();
        assert_eq!(
            toml::from_str::<MatchSettings>(&stored)
                .unwrap()
                .normalized(),
            settings
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutostartSettings {
    pub enabled: bool,
    /// Stable catalog ID; retain unknown IDs so unavailable activities are visible.
    pub activity: String,
    #[serde(deserialize_with = "idle_seconds")]
    pub delay_seconds: u32,
}

impl Default for AutostartSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            activity: "clock".into(),
            delay_seconds: 30,
        }
    }
}

impl AutostartSettings {
    pub fn normalized(&self) -> Self {
        Self {
            delay_seconds: self.delay_seconds.clamp(5, 600),
            ..self.clone()
        }
    }
}

// Invalid individual timer fields must not discard unrelated saved preferences.
#[derive(Deserialize)]
#[serde(untagged)]
enum Seconds {
    Valid(u32),
    Invalid(IgnoredAny),
}

fn match_seconds<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    Ok(match Seconds::deserialize(d)? {
        Seconds::Valid(n) => n.min(3600),
        Seconds::Invalid(_) => MatchSettings::default().time_limit_seconds,
    })
}

fn idle_seconds<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    Ok(match Seconds::deserialize(d)? {
        Seconds::Valid(n) => n.clamp(5, 600),
        Seconds::Invalid(_) => AutostartSettings::default().delay_seconds,
    })
}

/// Discrete search-budget stops for Duck and Crow in standalone Chess Watch /
/// Auto-start matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ChessStrengthStop {
    #[serde(rename = "1k")]
    Nodes1k,
    #[serde(rename = "3k")]
    Nodes3k,
    #[serde(rename = "10k")]
    Nodes10k,
    #[serde(rename = "30k")]
    Nodes30k,
    #[serde(rename = "100k")]
    Nodes100k,
    #[serde(rename = "300k")]
    Nodes300k,
    #[serde(rename = "1m")]
    Nodes1m,
}

impl ChessStrengthStop {
    pub const ALL: [Self; 7] = [
        Self::Nodes1k,
        Self::Nodes3k,
        Self::Nodes10k,
        Self::Nodes30k,
        Self::Nodes100k,
        Self::Nodes300k,
        Self::Nodes1m,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::Nodes1k => 0,
            Self::Nodes3k => 1,
            Self::Nodes10k => 2,
            Self::Nodes30k => 3,
            Self::Nodes100k => 4,
            Self::Nodes300k => 5,
            Self::Nodes1m => 6,
        }
    }

    pub const fn from_index(index: usize) -> Self {
        Self::ALL[if index < Self::ALL.len() {
            index
        } else {
            Self::ALL.len() - 1
        }]
    }

    pub const fn nodes(self) -> u64 {
        match self {
            Self::Nodes1k => 1_000,
            Self::Nodes3k => 3_000,
            Self::Nodes10k => 10_000,
            Self::Nodes30k => 30_000,
            Self::Nodes100k => 100_000,
            Self::Nodes300k => 300_000,
            Self::Nodes1m => 1_000_000,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Nodes1k => "1k",
            Self::Nodes3k => "3k",
            Self::Nodes10k => "10k",
            Self::Nodes30k => "30k",
            Self::Nodes100k => "100k",
            Self::Nodes300k => "300k",
            Self::Nodes1m => "1M",
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Nodes1k => "1k",
            Self::Nodes3k => "3k",
            Self::Nodes10k => "10k",
            Self::Nodes30k => "30k",
            Self::Nodes100k => "100k",
            Self::Nodes300k => "300k",
            Self::Nodes1m => "1m",
        }
    }

    pub fn step(self, forward: bool) -> Self {
        let index = self.index();
        let next = if forward {
            (index + 1) % Self::ALL.len()
        } else {
            (index + Self::ALL.len() - 1) % Self::ALL.len()
        };
        Self::ALL[next]
    }
}

/// Inclusive strength range for one bird in watched Chess matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChessStrengthRange {
    #[serde(deserialize_with = "strength_min")]
    pub min: ChessStrengthStop,
    #[serde(deserialize_with = "strength_max")]
    pub max: ChessStrengthStop,
}

impl Default for ChessStrengthRange {
    fn default() -> Self {
        Self {
            min: ChessStrengthStop::Nodes1k,
            max: ChessStrengthStop::Nodes100k,
        }
    }
}

impl ChessStrengthRange {
    pub const fn new(min: ChessStrengthStop, max: ChessStrengthStop) -> Self {
        if min.index() <= max.index() {
            Self { min, max }
        } else {
            Self { min: max, max: min }
        }
    }

    pub const fn normalized(self) -> Self {
        Self::new(self.min, self.max)
    }

    /// Steps the minimum bound, sliding `max` up if `min` crosses it.
    pub fn step_min(self, forward: bool) -> Self {
        let min = self.min.step(forward);
        let max = if min > self.max { min } else { self.max };
        Self { min, max }
    }

    /// Steps the maximum bound, pulling `min` down if `max` crosses it.
    pub fn step_max(self, forward: bool) -> Self {
        let max = self.max.step(forward);
        let min = if max < self.min { max } else { self.min };
        Self { min, max }
    }

    /// Selects a stop uniformly from `[min, max]` using `draw`.
    pub fn pick(self, draw: u64) -> ChessStrengthStop {
        let range = self.normalized();
        let span = range.max.index() - range.min.index() + 1;
        let offset = (draw as usize) % span;
        ChessStrengthStop::from_index(range.min.index() + offset)
    }
}

/// Persistent preferences for standalone Chess Watch / Auto-start matches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChessSettings {
    pub duck: ChessStrengthRange,
    pub crow: ChessStrengthRange,
    /// Ephemeral launch flag set by Auto-start so Chess opens straight into a
    /// live Duck vs Crow watch match without mutating saved preferences.
    #[serde(skip)]
    pub autostart_watch: bool,
}

impl ChessSettings {
    pub const fn normalized(self) -> Self {
        Self {
            duck: self.duck.normalized(),
            crow: self.crow.normalized(),
            autostart_watch: self.autostart_watch,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StrengthField {
    Valid(ChessStrengthStop),
    Invalid(IgnoredAny),
}

fn strength_min<'de, D: Deserializer<'de>>(d: D) -> Result<ChessStrengthStop, D::Error> {
    Ok(match StrengthField::deserialize(d)? {
        StrengthField::Valid(stop) => stop,
        StrengthField::Invalid(_) => ChessStrengthRange::default().min,
    })
}

fn strength_max<'de, D: Deserializer<'de>>(d: D) -> Result<ChessStrengthStop, D::Error> {
    Ok(match StrengthField::deserialize(d)? {
        StrengthField::Valid(stop) => stop,
        StrengthField::Invalid(_) => ChessStrengthRange::default().max,
    })
}

#[test]
fn chess_settings_default_normalize_and_round_trip() {
    let default = ChessSettings::default();
    assert_eq!(default.duck.min, ChessStrengthStop::Nodes1k);
    assert_eq!(default.duck.max, ChessStrengthStop::Nodes100k);
    assert_eq!(default.crow, default.duck);
    assert!(!default.autostart_watch);

    let inverted: ChessSettings =
        toml::from_str("[duck]\nmin = '300k'\nmax = '3k'\n[crow]\nmin = 'bogus'\nmax = '1m'\n")
            .unwrap();
    let normalized = inverted.normalized();
    assert_eq!(normalized.duck.min, ChessStrengthStop::Nodes3k);
    assert_eq!(normalized.duck.max, ChessStrengthStop::Nodes300k);
    assert_eq!(normalized.crow.min, ChessStrengthStop::Nodes1k);
    assert_eq!(normalized.crow.max, ChessStrengthStop::Nodes1m);

    let encoded = toml::to_string(&normalized).unwrap();
    assert!(!encoded.contains("autostart_watch"));
    assert_eq!(
        toml::from_str::<ChessSettings>(&encoded)
            .unwrap()
            .normalized(),
        normalized
    );

    // Pick always stays within [min, max] and covers every stop in the range.
    let range = ChessStrengthRange::new(ChessStrengthStop::Nodes3k, ChessStrengthStop::Nodes30k);
    let picked: Vec<_> = (0..3).map(|d| range.pick(d)).collect();
    assert_eq!(
        picked,
        vec![
            ChessStrengthStop::Nodes3k,
            ChessStrengthStop::Nodes10k,
            ChessStrengthStop::Nodes30k
        ]
    );
}
