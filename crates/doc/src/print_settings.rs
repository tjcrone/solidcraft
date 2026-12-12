//! Saved print settings: the design's own copy of the four profiles it is sliced with (printer,
//! nozzle, filament and process), each a name and every slicer key of its kind (OrcaSlicer key
//! names, values as profile files write them), and where the design sits on the bed. The copies
//! come from the user's print library and stay the design's: a library entry changed later
//! reaches the design only when it is taken again.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{DocError, Result};

/// Most keys the legacy overrides may hold.
pub const MAX_PRINT_KEYS: usize = 200;
/// Most keys one profile may hold.
pub const MAX_PROFILE_KEYS: usize = 2000;
pub const MAX_PRINT_KEY_BYTES: usize = 64;
/// Longest text value: a profile's G-code templates are whole scripts.
pub const MAX_PRINT_VALUE_BYTES: usize = 65_536;
pub const MAX_PROFILE_NAME_BYTES: usize = 128;

/// The four kinds of profile, in the order they are listed.
pub const KINDS: [&str; 4] = ["printer", "nozzle", "filament", "process"];

/// Where the design sits on the printer's bed: millimetres from the bed's centre, and a turn
/// about Z in degrees. The default is the middle of the bed, as the design is modelled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Placement {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
}

/// Farthest from the bed's centre a placement may ask for, mm (no bed is that big).
pub const MAX_PLACEMENT_MM: f64 = 5000.0;

impl Placement {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<()> {
        for (name, v) in [("x", self.x), ("y", self.y)] {
            if !v.is_finite() || v.abs() > MAX_PLACEMENT_MM {
                return Err(DocError::Invalid(format!("placement {name} must be a finite number within {MAX_PLACEMENT_MM} mm")));
            }
        }
        if !self.rotation.is_finite() || self.rotation.abs() > 360.0 {
            return Err(DocError::Invalid("placement rotation must be a finite number of degrees within a turn".into()));
        }
        Ok(())
    }
}

/// One profile as the design holds it: the name it had in the library, and its settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    /// Slicer key to value; a value is a string, a number, a bool, or a list of those.
    pub settings: BTreeMap<String, Value>,
}

impl Profile {
    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.settings.is_empty()
    }

    /// A profile's name: what a file can be called, so it can be saved to the library as it is.
    pub fn validate_name(name: &str) -> Result<()> {
        let bad = name.trim() != name
            || name.is_empty()
            || name.len() > MAX_PROFILE_NAME_BYTES
            || name.starts_with('.')
            || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'));
        if bad {
            return Err(DocError::Invalid(format!(
                "`{}` is not a profile name (1 to {MAX_PROFILE_NAME_BYTES} bytes, no path or control characters, no leading dot or outer spaces)",
                name.chars().take(80).collect::<String>()
            )));
        }
        Ok(())
    }

    fn validate(&self, kind: &str) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        Self::validate_name(&self.name).map_err(|e| DocError::Invalid(format!("{kind}: {e}")))?;
        if self.settings.len() > MAX_PROFILE_KEYS {
            return Err(DocError::Invalid(format!("too many {kind} settings (maximum {MAX_PROFILE_KEYS})")));
        }
        for (key, value) in &self.settings {
            PrintSettings::validate_key(key)?;
            PrintSettings::validate_value(key, value)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "UncheckedSettings")]
pub struct PrintSettings {
    #[serde(skip_serializing_if = "Profile::is_empty")]
    pub printer: Profile,
    #[serde(skip_serializing_if = "Profile::is_empty")]
    pub nozzle: Profile,
    #[serde(skip_serializing_if = "Profile::is_empty")]
    pub filament: Profile,
    #[serde(skip_serializing_if = "Profile::is_empty")]
    pub process: Profile,
    /// Overrides an earlier build saved on top of settings files. They are laid over the
    /// profiles until the design takes its profiles, which folds them in and empties this.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub overlay: BTreeMap<String, Value>,
    /// Where the design sits on the bed; left out of the file when it is the bed's centre.
    #[serde(skip_serializing_if = "Placement::is_default")]
    pub placement: Placement,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct UncheckedSettings {
    printer: Profile,
    nozzle: Profile,
    filament: Profile,
    process: Profile,
    overlay: BTreeMap<String, Value>,
    placement: Placement,
}

impl TryFrom<UncheckedSettings> for PrintSettings {
    type Error = DocError;
    fn try_from(v: UncheckedSettings) -> Result<Self> {
        let settings =
            Self { printer: v.printer, nozzle: v.nozzle, filament: v.filament, process: v.process, overlay: v.overlay, placement: v.placement };
        settings.validate()?;
        Ok(settings)
    }
}

impl PrintSettings {
    /// No profiles, no overrides and the default placement: nothing to save.
    pub fn is_empty(&self) -> bool {
        self.profiles().all(|(_, p)| p.is_empty()) && self.overlay.is_empty() && self.placement.is_default()
    }

    /// The four profiles with their kinds, in [`KINDS`] order.
    pub fn profiles(&self) -> impl Iterator<Item = (&'static str, &Profile)> {
        [("printer", &self.printer), ("nozzle", &self.nozzle), ("filament", &self.filament), ("process", &self.process)].into_iter()
    }

    pub fn profile(&self, kind: &str) -> Option<&Profile> {
        match kind {
            "printer" => Some(&self.printer),
            "nozzle" => Some(&self.nozzle),
            "filament" => Some(&self.filament),
            "process" => Some(&self.process),
            _ => None,
        }
    }

    pub fn profile_mut(&mut self, kind: &str) -> Option<&mut Profile> {
        match kind {
            "printer" => Some(&mut self.printer),
            "nozzle" => Some(&mut self.nozzle),
            "filament" => Some(&mut self.filament),
            "process" => Some(&mut self.process),
            _ => None,
        }
    }

    /// Whether the design holds all four profiles.
    pub fn complete(&self) -> bool {
        self.profiles().all(|(_, p)| !p.is_empty())
    }

    /// The kind of the profile that holds `key`.
    pub fn kind_of(&self, key: &str) -> Option<&'static str> {
        self.profiles().find(|(_, p)| p.settings.contains_key(key)).map(|(kind, _)| kind)
    }

    /// Every setting the design slices with: the four profiles, then the legacy overrides.
    pub fn merged(&self) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        for (_, profile) in self.profiles() {
            out.extend(profile.settings.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        out.extend(self.overlay.iter().map(|(k, v)| (k.clone(), v.clone())));
        out
    }

    /// Lay the legacy overrides into the profiles that hold their keys; one no profile holds
    /// stays an override.
    pub fn fold_overlay(&mut self) {
        for (key, value) in std::mem::take(&mut self.overlay) {
            match self.kind_of(&key).and_then(|kind| self.profile_mut(kind)) {
                Some(profile) => {
                    profile.settings.insert(key, value);
                }
                None => {
                    self.overlay.insert(key, value);
                }
            }
        }
    }

    /// A slicer key: lower-case letters, digits and underscores, at most 64 bytes. `HRC` in
    /// `required_nozzle_HRC` is the one place OrcaSlicer's names use capitals.
    pub fn validate_key(key: &str) -> Result<()> {
        if key.is_empty() || key.len() > MAX_PRINT_KEY_BYTES || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(DocError::Invalid(format!("`{key}` is not a slicer setting name (letters, digits and underscores, at most 64 bytes)")));
        }
        Ok(())
    }

    /// A value the slicer can read: a finite number, a bool, a string, or a list of those.
    pub fn validate_value(key: &str, value: &Value) -> Result<()> {
        let scalar = |v: &Value| match v {
            Value::String(s) => s.len() <= MAX_PRINT_VALUE_BYTES && !s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
            Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
            Value::Bool(_) => true,
            _ => false,
        };
        let ok = match value {
            Value::Array(items) => items.len() <= 64 && items.iter().all(scalar),
            v => scalar(v),
        };
        if !ok {
            return Err(DocError::Invalid(format!("`{key}` must be a number, a bool, a string, or a list of those")));
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if self.overlay.len() > MAX_PRINT_KEYS {
            return Err(DocError::Invalid(format!("too many print settings (maximum {MAX_PRINT_KEYS})")));
        }
        for (key, value) in &self.overlay {
            Self::validate_key(key)?;
            Self::validate_value(key, value)?;
        }
        let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
        for (kind, profile) in self.profiles() {
            profile.validate(kind)?;
            for key in profile.settings.keys() {
                if let Some(earlier) = seen.insert(key, kind) {
                    return Err(DocError::Invalid(format!("setting `{key}` is in both the {earlier} and the {kind} profile; a setting belongs to one")));
                }
            }
        }
        self.placement.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_and_values_are_checked_on_the_way_in() {
        let ok: PrintSettings = serde_json::from_value(
            json!({"overlay": {"layer_height": "0.2", "wall_loops": 3, "enable_support": true, "nozzle_temperature": ["280"], "required_nozzle_HRC": "40"}}),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ok.overlay.len(), 5);
        for bad in [
            json!({"overlay": {"Layer Height": "0.2"}}),
            json!({"overlay": {"layer_height": {"x": 1}}}),
            json!({"overlay": {"layer_height": f64::NAN}}),
            json!({"overlay": {"layer_height": "x".repeat(MAX_PRINT_VALUE_BYTES + 1)}}),
            json!({"overlay": {"layer_height": "a\u{0}b"}}),
            json!({"overlay": {}, "other": 1}),
        ] {
            assert!(serde_json::from_value::<PrintSettings>(bad.clone()).is_err(), "{bad}");
        }
        assert!(PrintSettings::default().is_empty());
    }

    #[test]
    fn a_placement_is_saved_only_off_centre_and_checked_on_the_way_in() {
        let centred = PrintSettings::default();
        assert!(!serde_json::to_string(&centred).unwrap_or_default().contains("placement"));
        let moved: PrintSettings =
            serde_json::from_value(json!({"overlay": {}, "placement": {"x": 12.5, "y": -3.0, "rotation": 90.0}})).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(moved.placement, Placement { x: 12.5, y: -3.0, rotation: 90.0 });
        assert!(!moved.is_empty());
        for bad in [
            json!({"placement": {"x": 1e9}}),
            json!({"placement": {"x": f64::NAN}}),
            json!({"placement": {"rotation": 400.0}}),
            json!({"placement": {"z": 1.0}}),
        ] {
            assert!(serde_json::from_value::<PrintSettings>(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_four_profiles_are_saved_whole_and_a_setting_belongs_to_one() {
        let saved = json!({
            "printer": {"name": "Plus 4", "settings": {"printable_height": "280", "machine_start_gcode": "PRINT_START\nM83"}},
            "nozzle": {"name": "Tungsten carbide 0.4", "settings": {"nozzle_diameter": "0.4"}},
            "filament": {"name": "PLA Glow", "settings": {"nozzle_temperature": "220"}},
            "process": {"name": "Strength 0.16", "settings": {"layer_height": "0.16"}},
        });
        let s: PrintSettings = serde_json::from_value(saved.clone()).unwrap_or_else(|e| panic!("{e}"));
        assert!(s.complete() && s.overlay.is_empty());
        assert_eq!(s.kind_of("nozzle_diameter"), Some("nozzle"));
        assert_eq!(s.kind_of("wall_loops"), None);
        assert_eq!(s.merged().len(), 5);
        assert_eq!(serde_json::to_value(&s).unwrap_or_default(), saved, "it is written as it was read, with nothing added");
        let mut twice = saved.clone();
        twice["process"]["settings"]["nozzle_diameter"] = json!("0.6");
        let e = serde_json::from_value::<PrintSettings>(twice).map(|_| ()).unwrap_err().to_string();
        assert!(e.contains("nozzle_diameter") && e.contains("nozzle") && e.contains("process"), "{e}");
        for name in ["", " padded", "a/b", "..", "x".repeat(200).as_str()] {
            let mut bad = saved.clone();
            bad["filament"]["name"] = json!(name);
            assert!(serde_json::from_value::<PrintSettings>(bad).is_err(), "{name:?}");
        }
    }

    #[test]
    fn older_overrides_fold_into_the_profiles_that_hold_their_keys() {
        let mut s: PrintSettings = serde_json::from_value(json!({
            "filament": {"name": "PLA", "settings": {"nozzle_temperature": "220"}},
            "overlay": {"nozzle_temperature": "215", "wall_loops": "3"},
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.merged().get("nozzle_temperature"), Some(&json!("215")), "an override wins until it is folded");
        s.fold_overlay();
        assert_eq!(s.filament.settings.get("nozzle_temperature"), Some(&json!("215")));
        assert_eq!(s.overlay.keys().collect::<Vec<_>>(), ["wall_loops"], "a key no profile holds stays an override");
    }
}
