use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectDefinition {
    pub id: String,
    pub name: String,
    pub category: String,
    pub params: Vec<EffectParam>,
    pub shader_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectParam {
    pub id: String,
    pub label: String,
    pub param_type: ParamType,
    pub default: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ParamType { Scalar, Bool, Color, Point }

pub const BUILTIN_EFFECTS: &[&str] = &[
    "brightness", "contrast", "saturation", "blur",
    "vignette", "sepia", "grayscale", "invert",
    "noise", "pixelate", "wave", "glitch", "chromatic-aberration",
];