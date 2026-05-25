use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Provider {
    #[serde(rename = "google")]
    Google,
    #[serde(rename = "openrouter")]
    OpenRouter,
    #[serde(rename = "vertex")]
    Vertex,
}

impl Provider {
    pub fn from_env(value: &str) -> Option<Self> {
        match value.to_lowercase().as_str() {
            "google" => Some(Self::Google),
            "openrouter" => Some(Self::OpenRouter),
            "vertex" | "vertex-ai" | "vertex_ai" => Some(Self::Vertex),
            _ => None,
        }
    }
}

fn default_vertex_location() -> String {
    "global".to_string()
}

fn default_vertex_model() -> String {
    "gemini-3-pro-image-preview".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub provider: Provider,
    pub api_key: String,
    pub model: String,
    #[serde(default)]
    pub debug_mode: bool,
    pub google_api_key: Option<String>,
    pub openrouter_api_key: Option<String>,
    #[serde(default)]
    pub vertex_access_token: Option<String>,
    pub google_model: String,
    pub openrouter_model: String,
    #[serde(default = "default_vertex_model")]
    pub vertex_model: String,
    #[serde(default)]
    pub vertex_project_id: String,
    #[serde(default = "default_vertex_location")]
    pub vertex_location: String,
    pub output_dir: PathBuf,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AspectPreset {
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "1:1")]
    OneToOne,
    #[serde(rename = "2:3")]
    TwoToThree,
    #[serde(rename = "3:2")]
    ThreeToTwo,
    #[serde(rename = "4:3")]
    FourToThree,
    #[serde(rename = "3:4")]
    ThreeToFour,
    #[serde(rename = "4:5")]
    FourToFive,
    #[serde(rename = "5:4")]
    FiveToFour,
    #[serde(rename = "9:16")]
    NineToSixteen,
    #[serde(rename = "16:9")]
    SixteenToNine,
    #[serde(rename = "21:9")]
    TwentyOneToNine,
}

impl AspectPreset {
    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Original => "원본 비율",
            Self::OneToOne => "1:1 정사각",
            Self::TwoToThree => "2:3 포트레이트",
            Self::ThreeToTwo => "3:2 와이드",
            Self::FourToThree => "4:3 클래식",
            Self::ThreeToFour => "3:4 클래식 포트레이트",
            Self::FourToFive => "4:5 아트 포트레이트",
            Self::FiveToFour => "5:4 아트 랜드스케이프",
            Self::NineToSixteen => "9:16 모바일",
            Self::SixteenToNine => "16:9 울트라HD",
            Self::TwentyOneToNine => "21:9 시네마",
        }
    }

    pub fn as_api_value(&self) -> Option<&'static str> {
        match self {
            Self::Original => None,
            Self::OneToOne => Some("1:1"),
            Self::TwoToThree => Some("2:3"),
            Self::ThreeToTwo => Some("3:2"),
            Self::FourToThree => Some("4:3"),
            Self::ThreeToFour => Some("3:4"),
            Self::FourToFive => Some("4:5"),
            Self::FiveToFour => Some("5:4"),
            Self::NineToSixteen => Some("9:16"),
            Self::SixteenToNine => Some("16:9"),
            Self::TwentyOneToNine => Some("21:9"),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ResolutionPreset {
    #[serde(rename = "1K")]
    OneK,
    #[serde(rename = "2K")]
    TwoK,
    #[serde(rename = "4K")]
    FourK,
}

impl ResolutionPreset {
    pub fn as_api_value(&self) -> &'static str {
        match self {
            Self::OneK => "1K",
            Self::TwoK => "2K",
            Self::FourK => "4K",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SelectedFile {
    pub id: Uuid,
    pub path: PathBuf,
    pub name: String,
    #[allow(dead_code)]
    pub size_bytes: u64,
    pub mime: String,
}

#[derive(Debug, Clone)]
pub enum JobStatus {
    #[allow(dead_code)]
    Queued,
    Running,
    Completed,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct UpscaleRequest {
    pub file: SelectedFile,
    pub prompt: String,
    pub aspect: AspectPreset,
    pub resolution: ResolutionPreset,
    pub creativity: f32,
}

#[derive(Debug, Clone)]
pub struct UpscaleResult {
    pub saved_path: PathBuf,
    #[allow(dead_code)]
    pub bytes: usize,
    #[allow(dead_code)]
    pub duration_ms: u128,
    #[allow(dead_code)]
    pub provider: Provider,
}

#[derive(Debug, Clone)]
pub struct ProgressEvent {
    pub file_id: Uuid,
    pub progress: u8,
    #[allow(dead_code)]
    pub stage: &'static str,
    pub message: String,
}
