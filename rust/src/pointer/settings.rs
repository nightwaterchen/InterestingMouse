use super::field;
use serde_json::Value;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, RwLock,
};

// Settings read by the presenter, cursor renderer, music and motion portal.
// Use their case-insensitive lookup so legacy field names resolve the same way.
const KEYS: &[&str] = &[
    "AnimatedCursorEnabled",
    "AstraBackground",
    "AstraMusicEnabled",
    "AstraMusicIdleSeconds",
    "AstraPhotoPath",
    "CursorAccentRgb",
    "CursorBodyRgb",
    "CursorOutlineRgb",
    "CursorScalePercent",
    "CursorTheme",
    super::trail::ENABLED_KEY,
    super::trail::STYLE_KEY,
    super::trail::LINE_COLOR_KEY,
    "CustomCursorShapes",
    "CustomCursorStyles",
    "MusicEffect",
    "MusicLooks",
    "MusicScalePercent",
    "SparkStartTurns",
    "PortalCompleteTurns",
    "SparkReadyPercent",
    "RingStartPercent",
    "SparkLeadSeconds",
    "PortalFadeInSeconds",
    "RingSparkAmountPercent",
    "FlyingSparkAmountPercent",
    "ParticleMotionPercent",
    "PortalScalePercent",
    "MinimumRenderedRadius",
    "MaximumRenderedRadius",
    "RingThicknessPercent",
    "RingBrightnessPercent",
    "InteriorBrightnessPercent",
    "SwirlSpeedPercent",
    "SparkBrightnessPercent",
    "FlyingSparkLifetimePercent",
    "TipSparkLifetimePercent",
    "TipSparkArcDegrees",
    "SparkFadeInPercent",
    "SparkFadeOutStartPercent",
    "PortalHoldSeconds",
    "PortalFadeOutSeconds",
    "MinimumFitTurns",
    "DirectionConsistencyPercent",
    "MovementGapSeconds",
    "InvalidTrailSeconds",
    "MinimumGestureRadius",
    "MaximumGestureRadius",
    "RadialTolerancePercent",
    "MaximumStrokeCornerDegrees",
    "GeometryResponseSeconds",
    "FormedGeometryResponseSeconds",
    "OpacityRiseSeconds",
];

/// The UI publishes only the settings that the pointer thread consumes.
pub(crate) struct PointerSettings {
    data: RwLock<Arc<Value>>,
    revision: AtomicU64,
}

impl PointerSettings {
    pub(crate) fn new(data: &Value) -> Self {
        Self {
            data: RwLock::new(Self::snapshot_data(data)),
            revision: AtomicU64::new(0),
        }
    }

    fn snapshot_data(data: &Value) -> Arc<Value> {
        Arc::new(Value::Object(
            KEYS.iter()
                .filter_map(|&key| field(data, key).map(|value| (key.into(), value.clone())))
                .collect(),
        ))
    }

    /// Called by the UI thread after it finishes applying a frame's changes.
    pub(crate) fn publish(&self, data: &Value) -> bool {
        let mut current = self.data.write().expect("pointer settings snapshot");
        if KEYS.iter().all(|&key| current.get(key) == field(data, key)) {
            return false;
        }
        *current = Self::snapshot_data(data);
        self.revision.fetch_add(1, Ordering::Release);
        true
    }

    pub(crate) fn snapshot(&self) -> (u64, Arc<Value>) {
        let current = self.data.read().expect("pointer settings snapshot");
        (self.revision.load(Ordering::Relaxed), Arc::clone(&current))
    }

    pub(crate) fn refresh(&self, revision: u64) -> Option<(u64, Arc<Value>)> {
        if self.revision.load(Ordering::Acquire) == revision {
            return None;
        }
        let current = self.data.try_read().ok()?;
        Some((self.revision.load(Ordering::Relaxed), Arc::clone(&current)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn changes_to_nested_music_and_legacy_portal_fields_publish() {
        let mut data = json!({"MusicLooks":{"contourBackground":1},"pOrTaLsCaLePeRcEnT":110});
        let settings = PointerSettings::new(&data);
        let (revision, initial) = settings.snapshot();
        assert_eq!(
            field(&initial, "MusicLooks").unwrap()["contourBackground"],
            1
        );
        assert_eq!(field(&initial, "PortalScalePercent").unwrap(), &json!(110));

        data["MusicLooks"]["contourBackground"] = json!(2);
        assert!(settings.publish(&data));
        let (revision, music) = settings.refresh(revision).unwrap();
        assert_eq!(field(&music, "MusicLooks").unwrap()["contourBackground"], 2);

        data["pOrTaLsCaLePeRcEnT"] = json!(140);
        assert!(settings.publish(&data));
        let (_, portal) = settings.refresh(revision).unwrap();
        assert_eq!(field(&portal, "PortalScalePercent").unwrap(), &json!(140));
    }

    #[test]
    fn trail_toggle_and_style_reach_the_presenter_snapshot() {
        use crate::pointer::trail::{TrailStyle, ENABLED_KEY, STYLE_KEY};

        let mut data = crate::settings::defaults();
        let settings = PointerSettings::new(&data);
        let (initial_revision, initial) = settings.snapshot();
        assert!(!super::super::boolean(&initial, ENABLED_KEY, true));
        data[ENABLED_KEY] = json!(true);
        data[STYLE_KEY] = json!("Sketch");
        assert!(settings.publish(&data));
        let (revision, updated) = settings.refresh(initial_revision).unwrap();
        assert!(super::super::boolean(&updated, ENABLED_KEY, false));
        assert_eq!(TrailStyle::read(&updated), TrailStyle::Sparks);
        assert!(!settings.publish(&data));
        assert!(settings.refresh(revision).is_none());
        data[ENABLED_KEY] = json!(false);
        assert!(settings.publish(&data));
        let (_, off) = settings.refresh(revision).unwrap();
        assert!(!super::super::boolean(&off, ENABLED_KEY, true));

        // Both retired names resolve to the new third trail.
        data[STYLE_KEY] = json!("Geometry");
        assert_eq!(TrailStyle::read(&data), TrailStyle::Sparks);
    }
}
