use crate::{
    model::{
        AppConfig, AspectPreset, ProgressEvent, Provider, ResolutionPreset, UpscaleRequest,
        UpscaleResult,
    },
    prompt::build_prompt,
};
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use mime_guess::MimeGuess;
use std::{path::Path, time::Duration};
use time::format_description::well_known::Iso8601;

const OPENROUTER_ENDPOINT: &str = "https://openrouter.ai/api/v1/chat/completions";
const OPENROUTER_MODELS_ENDPOINT: &str = "https://openrouter.ai/api/v1/models";
const VERTEX_AI_ENDPOINT: &str = "https://aiplatform.googleapis.com/v1";
const GEMINI_MODELS_ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/models";
const VERTEX_PUBLISHER_MODELS_ENDPOINT: &str =
    "https://aiplatform.googleapis.com/v1beta1/publishers/google/models";

pub fn upscale(
    config: &AppConfig,
    request: UpscaleRequest,
    mut on_progress: impl FnMut(ProgressEvent) + Send + 'static,
) -> Result<UpscaleResult> {
    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 5,
        stage: "queued",
        message: "작업 대기열에 추가됨".to_string(),
    });

    let file_bytes = std::fs::read(&request.file.path)
        .with_context(|| format!("이미지 읽기 실패: {}", request.file.path.display()))?;

    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 15,
        stage: "reading",
        message: "이미지 로딩 중…".to_string(),
    });

    match config.provider {
        Provider::Google => upscale_google(config, request, file_bytes, &mut on_progress),
        Provider::OpenRouter => upscale_openrouter(config, request, file_bytes, &mut on_progress),
        Provider::Vertex => upscale_vertex(config, request, file_bytes, &mut on_progress),
    }
}

pub fn fetch_image_models(config: &AppConfig, provider: Provider) -> Result<Vec<String>> {
    let models = match provider {
        Provider::Google => fetch_google_image_models(config)?,
        Provider::OpenRouter => fetch_openrouter_image_models(config)?,
        Provider::Vertex => fetch_vertex_image_models(config)?,
    };

    if models.is_empty() {
        Ok(default_image_models(provider))
    } else {
        Ok(models)
    }
}

fn aspect_to_str(aspect: AspectPreset) -> Option<&'static str> {
    aspect.as_api_value()
}

fn nearest_supported_aspect_ratio(width: u32, height: u32) -> Option<&'static str> {
    if width == 0 || height == 0 {
        return None;
    }

    let target = width as f32 / height as f32;
    [
        "1:1", "2:3", "3:2", "3:4", "4:3", "4:5", "5:4", "9:16", "16:9", "21:9",
    ]
    .into_iter()
    .min_by(|left, right| {
        let left_ratio = parse_ratio(left);
        let right_ratio = parse_ratio(right);
        (left_ratio - target)
            .abs()
            .partial_cmp(&(right_ratio - target).abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

fn parse_ratio(value: &str) -> f32 {
    let mut parts = value.split(':');
    let width = parts
        .next()
        .and_then(|part| part.parse::<f32>().ok())
        .unwrap_or(1.0);
    let height = parts
        .next()
        .and_then(|part| part.parse::<f32>().ok())
        .unwrap_or(1.0);
    width / height
}

fn resolution_to_str(resolution: ResolutionPreset) -> &'static str {
    resolution.as_api_value()
}

fn api_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(180))
        .pool_idle_timeout(Duration::from_secs(30))
        .tcp_keepalive(Duration::from_secs(30))
        .http1_only()
        .build()
        .context("HTTP 클라이언트 초기화 실패")
}

fn send_with_retry(
    build_request: impl Fn() -> Result<reqwest::blocking::RequestBuilder>,
    prefix: &str,
    debug_mode: bool,
) -> Result<reqwest::blocking::Response> {
    let mut last_error = None;

    for _ in 0..2 {
        let request = build_request()?;
        match request.send() {
            Ok(response) => return Ok(response),
            Err(err) => last_error = Some(err),
        }
    }

    let err = last_error.expect("retry loop must capture an error");
    Err(request_failure_message(prefix, &err, debug_mode))
}

fn error_chain_text(err: &dyn std::error::Error) -> String {
    let mut chain = Vec::new();
    let mut current = err.source();
    while let Some(source) = current {
        chain.push(source.to_string());
        current = source.source();
    }
    chain.join(" | caused_by: ")
}

fn request_failure_message(prefix: &str, err: &reqwest::Error, debug_mode: bool) -> anyhow::Error {
    if debug_mode {
        let chain = error_chain_text(err);
        if chain.is_empty() {
            anyhow!("{prefix}: {err}")
        } else {
            anyhow!("{prefix}: {err} | caused_by: {chain}")
        }
    } else {
        anyhow!("{prefix}")
    }
}

fn api_error_message(prefix: &str, status: reqwest::StatusCode, body: &serde_json::Value, debug_mode: bool) -> anyhow::Error {
    let message = body
        .get("error")
        .and_then(|value| value.get("message"))
        .and_then(|value| value.as_str())
        .unwrap_or(prefix);
    if debug_mode {
        anyhow!("{prefix} (HTTP {status}): {message} | body={body}")
    } else {
        anyhow!("{prefix}: {message}")
    }
}

fn fetch_google_image_models(config: &AppConfig) -> Result<Vec<String>> {
    let api_key = config.google_api_key.as_deref().unwrap_or_default().trim();
    if api_key.is_empty() {
        return Ok(default_image_models(Provider::Google));
    }

    let client = reqwest::blocking::Client::new();
    let response = client
        .get(GEMINI_MODELS_ENDPOINT)
        .query(&[("pageSize", "1000"), ("key", api_key)])
        .send()
        .context("Google 모델 목록 요청 실패")?;

    let status = response.status();
    let body = response
        .json::<serde_json::Value>()
        .context("Google 모델 목록 응답 파싱 실패")?;

    if !status.is_success() {
        let message = body
            .get("error")
            .and_then(|value| value.get("message"))
            .and_then(|value| value.as_str())
            .unwrap_or("Google 모델 목록 조회 실패");
        return Err(anyhow!("Google 모델 목록 조회 실패: {}", message));
    }

    Ok(normalize_model_ids(
        body.get("models")
            .and_then(|value| value.as_array())
            .into_iter()
            .flatten()
            .filter_map(|model| {
                let supported = model
                    .get("supportedGenerationMethods")
                    .and_then(|value| value.as_array())
                    .map(|methods| {
                        methods.iter().any(|method| {
                            method
                                .as_str()
                                .map(|value| value.eq_ignore_ascii_case("generateContent"))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false);
                if !supported {
                    return None;
                }

                let id = model
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .trim_start_matches("models/")
                    .to_string();
                if id.is_empty() {
                    return None;
                }

                let display_name = model
                    .get("displayName")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_lowercase();
                let lowered_id = id.to_lowercase();
                if lowered_id.contains("image")
                    || lowered_id.contains("nano")
                    || display_name.contains("image")
                    || display_name.contains("nano banana")
                {
                    Some(id)
                } else {
                    None
                }
            })
            .collect(),
    ))
}

fn fetch_openrouter_image_models(config: &AppConfig) -> Result<Vec<String>> {
    let client = reqwest::blocking::Client::new();
    let mut request = client
        .get(OPENROUTER_MODELS_ENDPOINT)
        .query(&[("output_modalities", "image")]);
    if let Some(api_key) = config.openrouter_api_key.as_deref().filter(|value| !value.trim().is_empty()) {
        request = request.bearer_auth(api_key.trim());
    }

    let response = request.send().context("OpenRouter 모델 목록 요청 실패")?;
    let status = response.status();
    let body = response
        .json::<serde_json::Value>()
        .context("OpenRouter 모델 목록 응답 파싱 실패")?;

    if !status.is_success() {
        let message = body
            .get("error")
            .and_then(|value| value.get("message"))
            .and_then(|value| value.as_str())
            .unwrap_or("OpenRouter 모델 목록 조회 실패");
        return Err(anyhow!("OpenRouter 모델 목록 조회 실패: {}", message));
    }

    Ok(normalize_model_ids(
        body.get("data")
            .and_then(|value| value.as_array())
            .into_iter()
            .flatten()
            .filter_map(|model| {
                let supports_image = model
                    .get("architecture")
                    .and_then(|value| value.get("output_modalities"))
                    .and_then(|value| value.as_array())
                    .map(|modalities| {
                        modalities.iter().any(|item| {
                            item.as_str()
                                .map(|value| value.eq_ignore_ascii_case("image"))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false);
                if !supports_image {
                    return None;
                }

                let id = model
                    .get("id")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let lowered_id = id.to_lowercase();
                if lowered_id.starts_with("google/gemini") && lowered_id.contains("image") {
                    Some(id.to_string())
                } else {
                    None
                }
            })
            .collect(),
    ))
}

fn fetch_vertex_image_models(config: &AppConfig) -> Result<Vec<String>> {
    let credential = config
        .vertex_access_token
        .as_deref()
        .unwrap_or_default()
        .trim();
    if credential.is_empty() {
        return Ok(default_image_models(Provider::Vertex));
    }

    let client = reqwest::blocking::Client::new();
    let mut request = client
        .get(VERTEX_PUBLISHER_MODELS_ENDPOINT)
        .query(&[("pageSize", "1000"), ("listAllVersions", "true")]);
    if credential.starts_with("AIza") {
        request = request.query(&[("key", credential)]);
    } else {
        request = request.bearer_auth(credential);
    }
    let response = match request.send() {
        Ok(response) => response,
        Err(_) => return Ok(default_image_models(Provider::Vertex)),
    };

    let status = response.status();
    let body = response
        .json::<serde_json::Value>()
        .context("Vertex AI 모델 목록 응답 파싱 실패")?;

    if !status.is_success() {
        return Ok(default_image_models(Provider::Vertex));
    }

    Ok(normalize_model_ids(
        body.get("publisherModels")
            .and_then(|value| value.as_array())
            .into_iter()
            .flatten()
            .filter_map(|model| {
                let name = model
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let id = name
                    .strip_prefix("publishers/google/models/")
                    .unwrap_or(name)
                    .to_string();
                if id.is_empty() {
                    return None;
                }

                let display_name = model
                    .get("displayName")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_lowercase();
                let lowered_id = id.to_lowercase();
                if lowered_id.contains("image")
                    || lowered_id.contains("nano")
                    || display_name.contains("image")
                    || display_name.contains("nano banana")
                {
                    Some(id)
                } else {
                    None
                }
            })
            .collect(),
    ))
}

fn normalize_model_ids(mut models: Vec<String>) -> Vec<String> {
    models.retain(|value| !value.trim().is_empty());
    models.sort();
    models.dedup();
    models
}

pub fn default_image_models(provider: Provider) -> Vec<String> {
    match provider {
        Provider::Google => vec![
            "gemini-3-pro-image-preview".to_string(),
            "gemini-2.5-flash-image-preview".to_string(),
        ],
        Provider::OpenRouter => vec![
            "google/gemini-3.1-flash-image-preview".to_string(),
            "google/gemini-2.5-flash-image".to_string(),
        ],
        Provider::Vertex => vec![
            "gemini-3-pro-image-preview".to_string(),
            "gemini-3.1-flash-image-preview".to_string(),
            "gemini-2.5-flash-image".to_string(),
        ],
    }
}

fn upscale_google(
    config: &AppConfig,
    request: UpscaleRequest,
    file_bytes: Vec<u8>,
    on_progress: &mut impl FnMut(ProgressEvent),
) -> Result<UpscaleResult> {
    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 30,
        stage: "uploading",
        message: "Gemini API로 업로드 중…".to_string(),
    });

    let base64_image = base64::engine::general_purpose::STANDARD.encode(&file_bytes);

    let aspect = aspect_to_str(request.aspect);
    let prompt = build_prompt(aspect, &request.prompt);

    let mut generation_config = serde_json::json!({
        "temperature": request.creativity,
    });

    if config
        .model
        .to_lowercase()
        .contains("gemini-3-pro-image-preview")
    {
        let mut image_config = serde_json::Map::new();
        if let Some(aspect_ratio) = aspect {
            image_config.insert(
                "aspectRatio".to_string(),
                serde_json::Value::String(aspect_ratio.to_string()),
            );
        }
        image_config.insert(
            "imageSize".to_string(),
            serde_json::Value::String(resolution_to_str(request.resolution).to_string()),
        );
        if let Some(obj) = generation_config.as_object_mut() {
            obj.insert(
                "imageConfig".to_string(),
                serde_json::Value::Object(image_config),
            );
        }
    }

    let payload = serde_json::json!({
        "contents": [{
            "role": "user",
            "parts": [
                { "inlineData": { "mimeType": request.file.mime, "data": base64_image }},
                { "text": prompt }
            ]
        }],
        "generationConfig": generation_config
    });

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
        config.model, config.api_key
    );

    let client = api_client()?;
    let resp = send_with_retry(
        || Ok(client.post(&url).json(&payload)),
        "Gemini API 요청 실패",
        config.debug_mode,
    )?;

    let status = resp.status();
    let body = resp
        .json::<serde_json::Value>()
        .context("Gemini 응답 파싱 실패")?;

    if !status.is_success() {
        return Err(api_error_message("Gemini API 오류", status, &body, config.debug_mode));
    }

    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 65,
        stage: "processing",
        message: "Gemini가 이미지를 재구성하는 중…".to_string(),
    });

    let inline_data = extract_inline_data(&body)
        .ok_or_else(|| anyhow!("Gemini가 결과 이미지를 반환하지 않았습니다"))?;
    let output_bytes = base64::engine::general_purpose::STANDARD
        .decode(inline_data.data.as_bytes())
        .context("결과 base64 디코드 실패")?;

    let saved_path = save_output(
        &config.output_dir,
        &request.file.name,
        request.aspect,
        &output_bytes,
        &inline_data.mime,
    )?;

    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 100,
        stage: "completed",
        message: "업스케일 완료".to_string(),
    });

    Ok(UpscaleResult {
        saved_path,
        bytes: output_bytes.len(),
        duration_ms: 0,
        provider: Provider::Google,
    })
}

fn upscale_openrouter(
    config: &AppConfig,
    request: UpscaleRequest,
    file_bytes: Vec<u8>,
    on_progress: &mut impl FnMut(ProgressEvent),
) -> Result<UpscaleResult> {
    let base64_image = base64::engine::general_purpose::STANDARD.encode(&file_bytes);
    let data_url = format!("data:{};base64,{}", request.file.mime, base64_image);
    let aspect = aspect_to_str(request.aspect);
    let prompt = build_prompt(aspect, &request.prompt);

    let mut payload = serde_json::json!({
        "model": config.model,
        "messages": [
            { "role": "system", "content": crate::prompt::UPSCALE_INSTRUCTION },
            { "role": "user", "content": [
                { "type": "text", "text": prompt },
                { "type": "image_url", "image_url": { "url": data_url } }
            ]}
        ],
        "modalities": ["image", "text"]
    });

    if let Some(aspect_ratio) = aspect {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "image_config".to_string(),
                serde_json::json!({ "aspect_ratio": aspect_ratio }),
            );
        }
    }

    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 35,
        stage: "uploading",
        message: "OpenRouter API로 업로드 중…".to_string(),
    });

    let client = api_client()?;
    let resp = send_with_retry(
        || Ok(client.post(OPENROUTER_ENDPOINT).bearer_auth(&config.api_key).json(&payload)),
        "OpenRouter 요청 실패",
        config.debug_mode,
    )?;

    let status = resp.status();
    let body = resp
        .json::<serde_json::Value>()
        .context("OpenRouter 응답 파싱 실패")?;

    if !status.is_success() {
        return Err(api_error_message("OpenRouter API 오류", status, &body, config.debug_mode));
    }

    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 70,
        stage: "processing",
        message: "OpenRouter가 이미지를 생성하는 중…".to_string(),
    });

    let image_data_url = extract_openrouter_data_url(&body)
        .ok_or_else(|| anyhow!("이미지 데이터를 찾을 수 없습니다"))?;
    let (output_bytes, output_mime) =
        data_url_to_bytes(&image_data_url).context("data URL 디코드 실패")?;

    let saved_path = save_output(
        &config.output_dir,
        &request.file.name,
        request.aspect,
        &output_bytes,
        &output_mime,
    )?;

    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 100,
        stage: "completed",
        message: "업스케일 완료".to_string(),
    });

    Ok(UpscaleResult {
        saved_path,
        bytes: output_bytes.len(),
        duration_ms: 0,
        provider: Provider::OpenRouter,
    })
}

fn upscale_vertex(
    config: &AppConfig,
    request: UpscaleRequest,
    file_bytes: Vec<u8>,
    on_progress: &mut impl FnMut(ProgressEvent),
) -> Result<UpscaleResult> {
    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 30,
        stage: "uploading",
        message: "Vertex AI로 업로드 중…".to_string(),
    });

    let base64_image = base64::engine::general_purpose::STANDARD.encode(&file_bytes);
    let aspect = match request.aspect {
        AspectPreset::Original => image::image_dimensions(&request.file.path)
            .ok()
            .and_then(|(width, height)| nearest_supported_aspect_ratio(width, height)),
        _ => aspect_to_str(request.aspect),
    };
    let prompt = build_prompt(aspect, &request.prompt);

    let mut image_config = serde_json::Map::new();
    if let Some(aspect_ratio) = aspect {
        image_config.insert(
            "aspectRatio".to_string(),
            serde_json::Value::String(aspect_ratio.to_string()),
        );
    }
    image_config.insert(
        "imageSize".to_string(),
        serde_json::Value::String(resolution_to_str(request.resolution).to_string()),
    );
    image_config.insert(
        "imageOutputOptions".to_string(),
        serde_json::json!({
            "mimeType": "image/png"
        }),
    );

    let payload = serde_json::json!({
        "contents": [{
            "role": "USER",
            "parts": [
                { "inlineData": { "mimeType": request.file.mime, "data": base64_image }},
                { "text": prompt }
            ]
        }],
        "generationConfig": {
            "responseModalities": ["TEXT", "IMAGE"],
            "temperature": request.creativity,
            "imageConfig": image_config
        }
    });

    let client = api_client()?;
    let use_legacy_vertex = !config.vertex_project_id.trim().is_empty()
        && !config.vertex_location.trim().is_empty()
        && config.api_key.trim().starts_with("ya29.");

    let resp = if use_legacy_vertex {
        let url = format!(
            "{}/projects/{}/locations/{}/publishers/google/models/{}:generateContent",
            VERTEX_AI_ENDPOINT,
            config.vertex_project_id,
            config.vertex_location,
            config.model
        );
        send_with_retry(
            || Ok(client.post(&url).bearer_auth(&config.api_key).json(&payload)),
            "Vertex AI 요청 실패",
            config.debug_mode,
        )?
    } else {
        let url = format!(
            "{}/publishers/google/models/{}:generateContent",
            VERTEX_AI_ENDPOINT,
            config.model
        );
        send_with_retry(
            || Ok(client.post(&url).query(&[("key", config.api_key.as_str())]).json(&payload)),
            "Vertex AI Express Mode 요청 실패",
            config.debug_mode,
        )?
    };

    let status = resp.status();
    let body = resp
        .json::<serde_json::Value>()
        .context("Vertex AI 응답 파싱 실패")?;

    if !status.is_success() {
        return Err(api_error_message("Vertex AI API 오류", status, &body, config.debug_mode));
    }

    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 70,
        stage: "processing",
        message: "Vertex AI가 이미지를 생성하는 중…".to_string(),
    });

    let inline_data = extract_inline_data(&body)
        .ok_or_else(|| anyhow!("Vertex AI가 결과 이미지를 반환하지 않았습니다"))?;
    let output_bytes = base64::engine::general_purpose::STANDARD
        .decode(inline_data.data.as_bytes())
        .context("Vertex AI 결과 base64 디코드 실패")?;

    let saved_path = save_output(
        &config.output_dir,
        &request.file.name,
        request.aspect,
        &output_bytes,
        &inline_data.mime,
    )?;

    on_progress(ProgressEvent {
        file_id: request.file.id,
        progress: 100,
        stage: "completed",
        message: "업스케일 완료".to_string(),
    });

    Ok(UpscaleResult {
        saved_path,
        bytes: output_bytes.len(),
        duration_ms: 0,
        provider: Provider::Vertex,
    })
}

fn extract_inline_data(body: &serde_json::Value) -> Option<InlineData> {
    let candidate = body.get("candidates")?.get(0)?;
    let parts = candidate.get("content")?.get("parts")?.as_array()?;
    for p in parts {
        if let Some(data) = p.get("inlineData").or_else(|| p.get("inline_data")) {
            let data_str = data.get("data")?.as_str()?.to_string();
            let mime = data
                .get("mimeType")
                .or_else(|| data.get("mime_type"))
                .and_then(|v| v.as_str())
                .unwrap_or("image/png")
                .to_string();
            return Some(InlineData {
                data: data_str,
                mime,
            });
        }
    }
    None
}

fn extract_openrouter_data_url(body: &serde_json::Value) -> Option<String> {
    let choices = body.get("choices")?.as_array()?;
    let first = choices.get(0)?;
    let content = first.get("message")?.get("content")?.as_array()?;
    for part in content {
        if let Some(url) = part
            .get("image_url")
            .and_then(|v| v.get("url"))
            .and_then(|v| v.as_str())
        {
            return Some(url.to_string());
        }
    }
    None
}

fn data_url_to_bytes(data_url: &str) -> Result<(Vec<u8>, String)> {
    let comma = data_url
        .find(',')
        .ok_or_else(|| anyhow!("잘못된 data URL"))?;
    let (meta_part, data_part) = data_url.split_at(comma + 1);
    let mime = meta_part
        .strip_prefix("data:")
        .and_then(|value| value.split(';').next())
        .filter(|value| !value.is_empty())
        .unwrap_or("image/png")
        .to_string();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_part.as_bytes())
        .context("base64 디코드 실패")?;
    Ok((bytes, mime))
}

fn save_output(
    output_dir: &Path,
    original_name: &str,
    aspect: AspectPreset,
    bytes: &[u8],
    mime: &str,
) -> Result<std::path::PathBuf> {
    std::fs::create_dir_all(output_dir).context("출력 디렉터리 생성 실패")?;

    let stamp = time::OffsetDateTime::now_utc()
        .format(&Iso8601::DEFAULT)
        .unwrap_or_else(|_| "now".into());

    let safe_name = Path::new(original_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let aspect_tag = aspect
        .as_api_value()
        .unwrap_or("original")
        .replace(':', "x");
    let extension = output_extension(mime);
    let filename = format!(
        "{}-{}-{}.{}",
        safe_name,
        aspect_tag,
        stamp.replace(':', "-"),
        extension,
    );
    let mut full = output_dir.to_path_buf();
    full.push(filename);

    let mut file = std::fs::File::create(&full)
        .with_context(|| format!("{} 파일 생성 실패", full.display()))?;
    use std::io::Write;
    file.write_all(bytes)
        .with_context(|| format!("{} 파일 저장 실패", full.display()))?;
    Ok(full)
}

fn output_extension(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "png",
    }
}

#[derive(Debug)]
struct InlineData {
    data: String,
    #[allow(dead_code)]
    mime: String,
}

pub fn guess_mime(path: &Path) -> String {
    MimeGuess::from_path(path)
        .first()
        .map(|m| m.essence_str().to_string())
        .unwrap_or_else(|| "image/png".to_string())
}
