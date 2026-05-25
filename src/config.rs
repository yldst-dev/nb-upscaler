use crate::model::{AppConfig, Provider};
use anyhow::{Context, Result};
use directories::{ProjectDirs, UserDirs};
use std::{fs, path::PathBuf};

fn config_path() -> Result<PathBuf> {
    let proj = ProjectDirs::from("dev", "nanobanana", "upscaler")
        .context("프로젝트 설정 경로를 가져오지 못했습니다")?;
    let mut path = proj.config_dir().to_path_buf();
    fs::create_dir_all(&path).ok();
    path.push("config.json");
    Ok(path)
}

fn default_google_model() -> String {
    "gemini-3-pro-image-preview".to_string()
}

fn default_openrouter_model() -> String {
    "google/gemini-2.5-flash-image".to_string()
}

fn default_vertex_model() -> String {
    "gemini-3-pro-image-preview".to_string()
}

fn preferred_provider(
    current: Provider,
    google_api_key: Option<&str>,
    openrouter_api_key: Option<&str>,
    vertex_api_key: Option<&str>,
) -> Provider {
    let has_google = google_api_key.map(|value| !value.trim().is_empty()).unwrap_or(false);
    let has_openrouter = openrouter_api_key.map(|value| !value.trim().is_empty()).unwrap_or(false);
    let has_vertex = vertex_api_key.map(|value| !value.trim().is_empty()).unwrap_or(false);

    let current_has_key = match current {
        Provider::Google => has_google,
        Provider::OpenRouter => has_openrouter,
        Provider::Vertex => has_vertex,
    };

    if current_has_key {
        current
    } else if has_google {
        Provider::Google
    } else if has_openrouter {
        Provider::OpenRouter
    } else if has_vertex {
        Provider::Vertex
    } else {
        current
    }
}

pub fn load_config() -> Result<AppConfig> {
    dotenv::dotenv().ok();

    let provider = std::env::var("IMAGE_PROVIDER")
        .ok()
        .and_then(|v| Provider::from_env(&v))
        .unwrap_or(Provider::Google);

    let stored = config_path()
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok());

    let google_api_key = stored
        .as_ref()
        .and_then(|c| c.google_api_key.clone())
        .or_else(|| std::env::var("GEMINI_API_KEY").ok());

    let openrouter_api_key = stored
        .as_ref()
        .and_then(|c| c.openrouter_api_key.clone())
        .or_else(|| std::env::var("OPENROUTER_API_KEY").ok());

    let google_model = stored
        .as_ref()
        .map(|c| c.google_model.clone())
        .unwrap_or_else(|| {
            std::env::var("GEMINI_IMAGE_MODEL").unwrap_or_else(|_| default_google_model())
        });

    let openrouter_model = stored
        .as_ref()
        .map(|c| c.openrouter_model.clone())
        .unwrap_or_else(|| {
            std::env::var("OPENROUTER_MODEL").unwrap_or_else(|_| default_openrouter_model())
        });

    let vertex_access_token = stored
        .as_ref()
        .and_then(|c| c.vertex_access_token.clone())
        .or_else(|| std::env::var("VERTEX_AI_API_KEY").ok())
        .or_else(|| std::env::var("GOOGLE_API_KEY").ok())
        .or_else(|| std::env::var("VERTEX_AI_ACCESS_TOKEN").ok());

    let vertex_model = stored
        .as_ref()
        .map(|c| c.vertex_model.clone())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            std::env::var("VERTEX_AI_MODEL").unwrap_or_else(|_| default_vertex_model())
        });

    let vertex_project_id = stored
        .as_ref()
        .map(|c| c.vertex_project_id.clone())
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var("VERTEX_AI_PROJECT_ID").ok())
        .or_else(|| std::env::var("GOOGLE_CLOUD_PROJECT").ok())
        .unwrap_or_default();

    let vertex_location = stored
        .as_ref()
        .map(|c| c.vertex_location.clone())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| std::env::var("VERTEX_AI_LOCATION").unwrap_or_else(|_| "global".to_string()));

    let provider = preferred_provider(
        provider,
        google_api_key.as_deref(),
        openrouter_api_key.as_deref(),
        vertex_access_token.as_deref(),
    );

    let model = match provider {
        Provider::Google => google_model.clone(),
        Provider::OpenRouter => openrouter_model.clone(),
        Provider::Vertex => vertex_model.clone(),
    };

    let api_key = match provider {
        Provider::Google => google_api_key.clone().unwrap_or_default(),
        Provider::OpenRouter => openrouter_api_key.clone().unwrap_or_default(),
        Provider::Vertex => vertex_access_token.clone().unwrap_or_default(),
    };

    let output_dir = if let Ok(dir) = std::env::var("OUTPUT_DIR") {
        PathBuf::from(dir)
    } else {
        let user_dirs = UserDirs::new().context("사용자 디렉터리를 가져오지 못했습니다")?;
        let mut pictures = user_dirs
            .picture_dir()
            .unwrap_or(user_dirs.home_dir())
            .to_path_buf();
        pictures.push("NanoBanana");
        pictures
    };

    Ok(AppConfig {
        provider,
        api_key,
        model,
        debug_mode: stored.as_ref().map(|c| c.debug_mode).unwrap_or(false),
        google_api_key,
        openrouter_api_key,
        vertex_access_token,
        google_model,
        openrouter_model,
        vertex_model,
        vertex_project_id,
        vertex_location,
        output_dir,
    })
}

pub fn save_config(config: &AppConfig) -> Result<()> {
    let path = config_path()?;
    let content = serde_json::to_string_pretty(config)?;
    fs::write(path, content).context("설정 파일 저장 실패")?;
    Ok(())
}
