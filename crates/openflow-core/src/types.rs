use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type LayerId = Uuid;
pub type EffectId = String;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl std::ops::Add for Point {
    type Output = Point;
    fn add(self, other: Point) -> Point {
        Point { x: self.x + other.x, y: self.y + other.y }
    }
}

impl std::ops::Sub for Point {
    type Output = Point;
    fn sub(self, other: Point) -> Point {
        Point { x: self.x - other.x, y: self.y - other.y }
    }
}

impl std::ops::Mul<f64> for Point {
    type Output = Point;
    fn mul(self, scalar: f64) -> Point {
        Point { x: self.x * scalar, y: self.y * scalar }
    }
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
#[serde(rename_all = "camelCase")]
pub struct Keyframe<T> {
    pub time: f64,
    pub value: T,
    pub easing: EasingType,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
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
#[serde(rename_all = "camelCase")]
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

impl Layer {
    pub fn new(name: &str, layer_type: LayerType) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.to_string(),
            layer_type,
            enabled: true,
            locked: false,
            visible: true,
            start_time: 0.0,
            duration: 5.0,
            animation: LayerAnimation::default(),
            blend_mode: BlendMode::Normal,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            width: 1920.0,
            height: 1080.0,
            rotation_z: 0.0,
            media_path: None,
            text_content: None,
            font_size: None,
            color: None,
            shape_type: None,
            fill: None,
        }
    }

    /// Frames covered by this layer at the given fps.
    pub fn frame_span(&self, fps: f64) -> (f64, f64) {
        (self.start_time * fps, (self.start_time + self.duration) * fps)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BlendMode {
    Normal, Multiply, Screen, Overlay,
    Darken, Lighten, ColorDodge, ColorBurn,
    HardLight, SoftLight, Difference, Exclusion,
    Hue, Saturation, Color, Luminosity,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Composition {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
    pub background_color: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveEffect {
    pub effect_id: EffectId,
    pub params: std::collections::HashMap<String, serde_json::Value>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
    }

    pub fn add_layer(&mut self, layer: Layer) -> Layer {
        self.layers.push(layer.clone());
        layer
    }

    pub fn remove_layer(&mut self, id: LayerId) -> bool {
        let before = self.layers.len();
        self.layers.retain(|l| l.id != id);
        self.layers.len() != before
    }

    pub fn touch(&mut self) {
        self.updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    }
}