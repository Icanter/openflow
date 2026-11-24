use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type LayerId = Uuid;
pub type EffectId = String;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EasingType {
    Linear,
    EaseInQuad, EaseOutQuad, EaseInOutQuad,
    EaseInCubic, EaseOutCubic, EaseInOutCubic,
    EaseInExpo, EaseOutExpo, EaseInOutExpo,
    EaseInBack, EaseOutBack, EaseInOutBack,
    EaseInElastic, EaseOutElastic, EaseInOutElastic,
    EaseInBounce, EaseOutBounce, EaseInOutBounce,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Keyframe<T> {
    pub time: f64,
    pub value: T,
    pub easing: EasingType,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerAnimation {
    pub position: Vec<Keyframe<Point>>,
    pub scale: Vec<Keyframe<Point>>,
    pub rotation: Vec<Keyframe<f64>>,
    pub opacity: Vec<Keyframe<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LayerType {
    Video, Image, Text, Shape, Audio, Null,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub layer_type: LayerType,
    pub enabled: bool,
    pub locked: bool,
    pub visible: bool,
    pub start_time: f64,
    pub duration: f64,
    pub animation: LayerAnimation,
    pub blend_mode: BlendMode,
    pub x: f64, pub y: f64, pub z: f64,
    pub width: f64, pub height: f64,
    pub rotation_z: f64,
    pub media_path: Option<String>,
    pub text_content: Option<String>,
    pub font_size: Option<f64>,
    pub color: Option<String>,
    pub shape_type: Option<String>,
    pub fill: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BlendMode {
    Normal, Multiply, Screen, Overlay,
    Darken, Lighten, ColorDodge, ColorBurn,
    HardLight, SoftLight, Difference, Exclusion,
    Hue, Saturation, Color, Luminosity,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Composition {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
    pub background_color: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveEffect {
    pub effect_id: EffectId,
    pub params: std::collections::HashMap<String, serde_json::Value>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: LayerId,
    pub name: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub composition: Composition,
    pub layers: Vec<Layer>,
    pub effects: Vec<ActiveEffect>,
}

impl Project {
    pub fn new(name: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.to_string(),
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(),
            updated_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(),
            composition: Composition {
                width: 1920, height: 1080, fps: 30.0, duration: 10.0,
                background_color: "#000000".to_string(),
                name: name.to_string(),
            },
            layers: Vec::new(),
            effects: Vec::new(),
        }
    }
}