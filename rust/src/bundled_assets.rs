#[cfg(feature = "full")]
pub(crate) struct IconPath {
    pub(crate) data: &'static [f32],
    pub(crate) opacity: f32,
    pub(crate) stroke: Option<f32>,
}

include!(concat!(env!("OUT_DIR"), "/bundled_assets.rs"));
