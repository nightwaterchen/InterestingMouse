use serde_json::Value;

pub(crate) const ENABLED_KEY: &str = "mouseTrailEnabled";
pub(crate) const STYLE_KEY: &str = "mouseTrailStyle";
pub(crate) const LINE_COLOR_KEY: &str = "mouseTrailLineColor";
pub(crate) const DEFAULT_ENABLED: bool = true;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TrailLineColor {
    #[default]
    Default,
    Cyan,
    Green,
    Gold,
    Orange,
    Red,
    Violet,
    Graphite,
}

impl TrailLineColor {
    pub(crate) const ALL: [Self; 8] = [
        Self::Default,
        Self::Cyan,
        Self::Green,
        Self::Gold,
        Self::Orange,
        Self::Red,
        Self::Violet,
        Self::Graphite,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Cyan => "Cyan",
            Self::Green => "Green",
            Self::Gold => "Gold",
            Self::Orange => "Orange",
            Self::Red => "Red",
            Self::Violet => "Violet",
            Self::Graphite => "Graphite",
        }
    }

    pub(crate) fn rgb(self) -> u32 {
        match self {
            Self::Default => 0x6597c4,
            Self::Cyan => 0x38b2ac,
            Self::Green => 0x4ca973,
            Self::Gold => 0xd99b38,
            Self::Orange => 0xe07648,
            Self::Red => 0xd95862,
            Self::Violet => 0x8c6fd1,
            Self::Graphite => 0x7a828c,
        }
    }

    pub(crate) fn argb(self) -> u32 {
        0xff00_0000 | self.rgb()
    }

    pub(crate) fn label(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Default, false) => "雾蓝",
            (Self::Default, true) => "Slate blue",
            (Self::Cyan, false) => "青",
            (Self::Cyan, true) => "Cyan",
            (Self::Green, false) => "绿",
            (Self::Green, true) => "Green",
            (Self::Gold, false) => "金",
            (Self::Gold, true) => "Gold",
            (Self::Orange, false) => "橙",
            (Self::Orange, true) => "Orange",
            (Self::Red, false) => "红",
            (Self::Red, true) => "Red",
            (Self::Violet, false) => "紫",
            (Self::Violet, true) => "Violet",
            (Self::Graphite, false) => "石墨",
            (Self::Graphite, true) => "Graphite",
        }
    }

    pub(crate) fn read(settings: &Value) -> Self {
        let value = super::get_ci(settings, LINE_COLOR_KEY);
        if let Some(index) = value.and_then(Value::as_u64) {
            return Self::ALL.get(index as usize).copied().unwrap_or_default();
        }
        let name = value.and_then(Value::as_str).unwrap_or_default().trim();
        Self::ALL
            .into_iter()
            .find(|c| name.eq_ignore_ascii_case(c.name()))
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TrailStyle {
    #[default]
    Line,
    Circuit,
    Sparks,
}

impl TrailStyle {
    pub(crate) const ALL: [Self; 3] = [Self::Line, Self::Circuit, Self::Sparks];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::Circuit => "Circuit",
            Self::Sparks => "Sparks",
        }
    }

    pub(crate) fn read(settings: &Value) -> Self {
        let name = super::get_ci(settings, STYLE_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if name.eq_ignore_ascii_case("Geometry") || name.eq_ignore_ascii_case("Sketch") {
            return Self::Sparks;
        }
        Self::ALL
            .into_iter()
            .find(|style| name.eq_ignore_ascii_case(style.name()))
            .unwrap_or_default()
    }
}
