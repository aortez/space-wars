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
}

impl Default for MatchSettings {
    fn default() -> Self {
        Self {
            time_limit_seconds: 600,
            starfield: Starfield::default(),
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
