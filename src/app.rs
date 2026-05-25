use crate::{
    config::save_config,
    design_system::{
        components::{
            Alert, AlertVariant, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
            EmptyState, Field, IconButton, Input, Progress, ProgressVariant,
            Select, SelectOption, Slider, Spinner, Stat, Switch, SwitchSize, Text, TextSize, TextTag, TextWeight, Textarea, Toast, ToastEntry, ToastVariant
        },
        theme::provide_theme,
        Icon, IconKind,
    },
    model::{
        AppConfig, AspectPreset, JobStatus, ProgressEvent, Provider, ResolutionPreset,
        SelectedFile, UpscaleRequest,
    },
    pipeline,
    preview::load_preview,
};
use crossbeam_channel::{unbounded, Receiver, Sender};
use dioxus::prelude::*;
use dioxus::html::InteractionElementOffset;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

static MAIN_CSS: Asset = asset!("/assets/main.css");
static INITIAL_CONFIG: OnceLock<AppConfig> = OnceLock::new();

pub fn set_initial_config(config: AppConfig) -> anyhow::Result<()> {
    INITIAL_CONFIG
        .set(config)
        .map_err(|_| anyhow::anyhow!("초기 설정을 중복으로 초기화할 수 없습니다"))
}

fn initial_config() -> AppConfig {
    INITIAL_CONFIG
        .get()
        .cloned()
        .expect("initial config must be set before launch")
}

#[derive(Clone)]
struct AppChannels {
    tx: Sender<UiEvent>,
    rx: Receiver<UiEvent>,
}

impl AppChannels {
    fn new() -> Self {
        let (tx, rx) = unbounded();
        Self { tx, rx }
    }
}

#[derive(Clone)]
enum UiEvent {
    Progress {
        file_id: Uuid,
        progress: u8,
        stage: String,
        message: String,
        overall: f32,
    },
    Done {
        file_id: Uuid,
        status: JobStatus,
        message: String,
        output_path: Option<PathBuf>,
        output_dimensions: Option<(u32, u32)>,
    },
    Busy(bool),
    QueueFinished {
        cancelled: bool,
        completed: usize,
    },
    ModelCatalogLoaded {
        provider: Provider,
        models: Vec<String>,
    },
    ModelCatalogFailed {
        provider: Provider,
        message: String,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScalePreset {
    X2,
    X4,
    X6,
    X8,
    X16,
}

impl ScalePreset {
    const ALL: [ScalePreset; 5] = [
        ScalePreset::X2,
        ScalePreset::X4,
        ScalePreset::X6,
        ScalePreset::X8,
        ScalePreset::X16,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::X2 => "2x",
            Self::X4 => "4x",
            Self::X6 => "6x",
            Self::X8 => "8x",
            Self::X16 => "16x",
        }
    }

    fn factor(self) -> u32 {
        match self {
            Self::X2 => 2,
            Self::X4 => 4,
            Self::X6 => 6,
            Self::X8 => 8,
            Self::X16 => 16,
        }
    }

    fn resolution(self) -> ResolutionPreset {
        match self {
            Self::X2 => ResolutionPreset::OneK,
            Self::X4 => ResolutionPreset::TwoK,
            Self::X6 => ResolutionPreset::TwoK,
            Self::X8 => ResolutionPreset::FourK,
            Self::X16 => ResolutionPreset::FourK,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkspaceSection {
    Dashboard,
    Advanced,
    Compare,
    Queue,
    Settings,
}

#[derive(Clone)]
struct FileCard {
    file: SelectedFile,
    size_label: String,
    status: JobStatus,
    message: String,
    progress: f32,
    original_dimensions: Option<(u32, u32)>,
    result_dimensions: Option<(u32, u32)>,
    original_preview_url: Option<String>,
    result_preview_url: Option<String>,
    result_path: Option<PathBuf>,
}

#[derive(Clone, Copy)]
enum ComparePane {
    Original,
    Result,
}

#[derive(Clone, Copy)]
struct CompareZoomAnchor {
    pane: ComparePane,
    x: f32,
    y: f32,
    previous_zoom: f32,
}

#[derive(Clone)]
struct AppState {
    config: AppConfig,
    files: Vec<FileCard>,
    index_map: HashMap<Uuid, usize>,
    active_section: WorkspaceSection,
    prompt: String,
    aspect: AspectPreset,
    scale: ScalePreset,
    creativity: f32,
    output_dir_input: String,
    open_after_finish: bool,
    selected_index: usize,
    compare_zoom: f32,
    busy: bool,
    cancel_requested: bool,
    cancel_flag: Option<Arc<AtomicBool>>,
    overall_progress: f32,
    log_line: String,
    current_phase: String,
    queue_started_at: Option<Instant>,
    queue_finished_at: Option<Instant>,
    completed_count: usize,
    google_model_options: Vec<String>,
    openrouter_model_options: Vec<String>,
    vertex_model_options: Vec<String>,
    google_models_loading: bool,
    openrouter_models_loading: bool,
    vertex_models_loading: bool,
}

impl AppState {
    fn from_config(config: AppConfig) -> Self {
        Self {
            output_dir_input: config.output_dir.display().to_string(),
            config,
            files: Vec::new(),
            index_map: HashMap::new(),
            active_section: WorkspaceSection::Dashboard,
            prompt: String::new(),
            aspect: AspectPreset::Original,
            scale: ScalePreset::X4,
            creativity: 0.35,
            open_after_finish: true,
            selected_index: 0,
            compare_zoom: 1.0,
            busy: false,
            cancel_requested: false,
            cancel_flag: None,
            overall_progress: 0.0,
            log_line: "준비 완료".to_string(),
            current_phase: "대기".to_string(),
            queue_started_at: None,
            queue_finished_at: None,
            completed_count: 0,
            google_model_options: default_model_options(Provider::Google),
            openrouter_model_options: default_model_options(Provider::OpenRouter),
            vertex_model_options: default_model_options(Provider::Vertex),
            google_models_loading: false,
            openrouter_models_loading: false,
            vertex_models_loading: false,
        }
    }

    fn active_model(&self) -> &str {
        match self.config.provider {
            Provider::Google => &self.config.google_model,
            Provider::OpenRouter => &self.config.openrouter_model,
            Provider::Vertex => &self.config.vertex_model,
        }
    }

    fn active_model_mut(&mut self) -> &mut String {
        match self.config.provider {
            Provider::Google => &mut self.config.google_model,
            Provider::OpenRouter => &mut self.config.openrouter_model,
            Provider::Vertex => &mut self.config.vertex_model,
        }
    }

    fn active_api_key(&self) -> &str {
        match self.config.provider {
            Provider::Google => self.config.google_api_key.as_deref().unwrap_or_default(),
            Provider::OpenRouter => self
                .config
                .openrouter_api_key
                .as_deref()
                .unwrap_or_default(),
            Provider::Vertex => self
                .config
                .vertex_access_token
                .as_deref()
                .unwrap_or_default(),
        }
    }

    fn provider_has_api_key(&self, provider: Provider) -> bool {
        match provider {
            Provider::Google => self
                .config
                .google_api_key
                .as_deref()
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false),
            Provider::OpenRouter => self
                .config
                .openrouter_api_key
                .as_deref()
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false),
            Provider::Vertex => self
                .config
                .vertex_access_token
                .as_deref()
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false),
        }
    }

    fn preferred_provider(&self) -> Provider {
        if self.provider_has_api_key(self.config.provider) {
            self.config.provider
        } else if self.provider_has_api_key(Provider::Google) {
            Provider::Google
        } else if self.provider_has_api_key(Provider::OpenRouter) {
            Provider::OpenRouter
        } else if self.provider_has_api_key(Provider::Vertex) {
            Provider::Vertex
        } else {
            self.config.provider
        }
    }

    fn sync_config(&mut self) {
        self.config.provider = self.preferred_provider();
        let trimmed = self.output_dir_input.trim();
        if !trimmed.is_empty() {
            self.config.output_dir = PathBuf::from(trimmed);
        }
        self.config.model = self.active_model().to_string();
        self.config.api_key = self.active_api_key().to_string();
    }

    fn save_current_config(&mut self) {
        self.sync_config();
        match save_config(&self.config) {
            Ok(()) => {
                self.log_line = "설정을 저장했습니다".to_string();
            }
            Err(err) => {
                self.log_line = format!("설정 저장 실패: {err}");
            }
        }
    }

    fn autosave_current_config(&mut self) {
        self.sync_config();
        if let Err(err) = save_config(&self.config) {
            self.log_line = format!("설정 저장 실패: {err}");
        }
    }

    fn set_provider_from_value(&mut self, value: &str) {
        self.config.provider = match value {
            "openrouter" => Provider::OpenRouter,
            "vertex" => Provider::Vertex,
            _ => Provider::Google,
        };
        self.autosave_current_config();
    }

    fn set_active_model(&mut self, value: &str) {
        *self.active_model_mut() = value.to_string();
        self.autosave_current_config();
    }

    fn model_options(&self, provider: Provider) -> &[String] {
        match provider {
            Provider::Google => &self.google_model_options,
            Provider::OpenRouter => &self.openrouter_model_options,
            Provider::Vertex => &self.vertex_model_options,
        }
    }

    fn model_options_mut(&mut self, provider: Provider) -> &mut Vec<String> {
        match provider {
            Provider::Google => &mut self.google_model_options,
            Provider::OpenRouter => &mut self.openrouter_model_options,
            Provider::Vertex => &mut self.vertex_model_options,
        }
    }

    fn set_model_loading(&mut self, provider: Provider, loading: bool) {
        match provider {
            Provider::Google => self.google_models_loading = loading,
            Provider::OpenRouter => self.openrouter_models_loading = loading,
            Provider::Vertex => self.vertex_models_loading = loading,
        }
    }

    fn refresh_model_catalog(&mut self, provider: Provider, tx: Sender<UiEvent>) {
        self.set_model_loading(provider, true);
        request_model_catalog(self.config.clone(), provider, tx);
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            if self.files.iter().any(|item| item.file.path == path) {
                continue;
            }
            let metadata = match std::fs::metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            let preview = load_preview(&path, 1280).ok();
            let original_dimensions = preview.as_ref().map(|item| item.dimensions);
            let original_preview_url = preview.map(|item| item.data_url);
            let name = path
                .file_name()
                .and_then(|part| part.to_str())
                .unwrap_or("image")
                .to_string();
            let id = Uuid::new_v4();
            let index = self.files.len();

            self.index_map.insert(id, index);
            self.files.push(FileCard {
                file: SelectedFile {
                    id,
                    path: path.clone(),
                    name,
                    size_bytes: metadata.len(),
                    mime: pipeline::guess_mime(&path),
                },
                size_label: format_size(metadata.len()),
                status: JobStatus::Queued,
                message: "대기 중".to_string(),
                progress: 0.0,
                original_dimensions,
                result_dimensions: None,
                original_preview_url,
                result_preview_url: None,
                result_path: None,
            });
        }

        if self.selected_index >= self.files.len() && !self.files.is_empty() {
            self.selected_index = self.files.len() - 1;
        }

        self.log_line = if self.files.is_empty() {
            "불러온 이미지가 없습니다".to_string()
        } else {
            format!("이미지 {}개를 불러왔습니다", self.files.len())
        };
    }

    fn remove_file(&mut self, id: Uuid) {
        if self.busy { return; }
        if let Some(pos) = self.files.iter().position(|f| f.file.id == id) {
            self.files.remove(pos);
            self.index_map.clear();
            for (i, f) in self.files.iter().enumerate() {
                self.index_map.insert(f.file.id, i);
            }
            if self.selected_index >= self.files.len() && !self.files.is_empty() {
                self.selected_index = self.files.len() - 1;
            } else if self.files.is_empty() {
                self.selected_index = 0;
            }
        }
    }

    fn clear_files(&mut self) {
        if self.busy {
            self.log_line = "작업 중에는 목록을 비울 수 없습니다".to_string();
            return;
        }
        self.files.clear();
        self.index_map.clear();
        self.selected_index = 0;
        self.compare_zoom = 1.0;
        self.overall_progress = 0.0;
        self.log_line = "목록을 초기화했습니다".to_string();
    }

    fn expected_result_dimensions(&self) -> Option<(u32, u32)> {
        self.current_file()
            .and_then(|file| file.original_dimensions)
            .map(|(width, height)| {
                let factor = self.scale.factor();
                (width.saturating_mul(factor), height.saturating_mul(factor))
            })
    }

    fn current_file(&self) -> Option<&FileCard> {
        self.files.get(self.selected_index)
    }

    fn current_processing_file(&self) -> Option<&FileCard> {
        self.files
            .iter()
            .find(|file| matches!(file.status, JobStatus::Running))
            .or_else(|| {
                if self.busy {
                    self.files
                        .iter()
                        .find(|file| matches!(file.status, JobStatus::Queued))
                } else {
                    None
                }
            })
    }

    fn scale_summary_text(&self) -> String {
        match self
            .current_file()
            .and_then(|file| file.original_dimensions)
        {
            Some((width, height)) => {
                let factor = self.scale.factor();
                format!(
                    "원본: {} × {} → 예상 출력: {} × {}",
                    width,
                    height,
                    width.saturating_mul(factor),
                    height.saturating_mul(factor)
                )
            }
            None => format!(
                "{} 배율을 선택했습니다. 이미지를 불러오면 예상 출력 크기를 표시합니다",
                self.scale.label()
            ),
        }
    }

    fn start_upscale(&mut self, tx: Sender<UiEvent>) {
        if self.busy {
            return;
        }
        if self.files.is_empty() {
            self.log_line = "먼저 이미지를 선택해 주세요".to_string();
            return;
        }

        self.sync_config();

        if self.config.api_key.trim().is_empty() {
            self.log_line = "API 키가 비어 있습니다. 설정에서 입력해 주세요".to_string();
            self.active_section = WorkspaceSection::Settings;
            return;
        }

        if self.config.output_dir.as_os_str().is_empty() {
            self.log_line = "출력 경로를 확인해 주세요".to_string();
            return;
        }

        let _ = save_config(&self.config);

        for file in &mut self.files {
            file.status = JobStatus::Queued;
            file.message = "대기 중".to_string();
            file.progress = 0.0;
            file.result_dimensions = None;
            file.result_preview_url = None;
            file.result_path = None;
        }

        let files_snapshot = self
            .files
            .iter()
            .map(|file| file.file.clone())
            .collect::<Vec<_>>();
        let config = self.config.clone();
        let prompt = self.prompt.clone();
        let aspect = self.aspect;
        let resolution = self.scale.resolution();
        let creativity = self.creativity;
        let cancel_flag = Arc::new(AtomicBool::new(false));

        self.cancel_flag = Some(cancel_flag.clone());
        self.busy = true;
        self.cancel_requested = false;
        self.overall_progress = 0.0;
        self.current_phase = "작업 준비".to_string();
        self.queue_started_at = Some(Instant::now());
        self.queue_finished_at = None;
        self.completed_count = 0;
        self.log_line = "업스케일을 시작합니다".to_string();

        std::thread::spawn(move || {
            let total = files_snapshot.len().max(1);
            let mut completed = 0usize;

            for (index, file) in files_snapshot.into_iter().enumerate() {
                if cancel_flag.load(Ordering::Relaxed) {
                    break;
                }

                let request = UpscaleRequest {
                    file: file.clone(),
                    prompt: prompt.clone(),
                    aspect,
                    resolution,
                    creativity,
                };

                let progress_tx = tx.clone();
                let on_progress = move |evt: ProgressEvent| {
                    let overall = (index as f32 + (evt.progress as f32 / 100.0)) / total as f32;
                    let _ = progress_tx.send(UiEvent::Progress {
                        file_id: evt.file_id,
                        progress: evt.progress,
                        stage: evt.stage.to_string(),
                        message: evt.message,
                        overall,
                    });
                };

                match pipeline::upscale(&config, request, on_progress) {
                    Ok(result) => {
                        completed += 1;
                        let output_dimensions = image::image_dimensions(&result.saved_path).ok();
                        let _ = tx.send(UiEvent::Done {
                            file_id: file.id,
                            status: JobStatus::Completed,
                            message: format!("저장됨: {}", result.saved_path.display()),
                            output_path: Some(result.saved_path),
                            output_dimensions,
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(UiEvent::Done {
                            file_id: file.id,
                            status: JobStatus::Failed(err.to_string()),
                            message: err.to_string(),
                            output_path: None,
                            output_dimensions: None,
                        });
                    }
                }
            }

            let cancelled = cancel_flag.load(Ordering::Relaxed);
            let _ = tx.send(UiEvent::Busy(false));
            let _ = tx.send(UiEvent::QueueFinished {
                cancelled,
                completed,
            });
        });
    }

    fn request_cancel(&mut self) {
        if let Some(flag) = &self.cancel_flag {
            flag.store(true, Ordering::Relaxed);
            self.cancel_requested = true;
            self.log_line = "현재 작업이 끝나는 즉시 대기열을 중단합니다".to_string();
        }
    }

    fn handle_event(&mut self, event: UiEvent) {
        match event {
            UiEvent::Progress {
                file_id,
                progress,
                stage,
                message,
                overall,
            } => {
                if let Some(index) = self.index_map.get(&file_id).copied() {
                    if let Some(file) = self.files.get_mut(index) {
                        file.progress = progress as f32 / 100.0;
                        file.status = JobStatus::Running;
                        file.message = message.clone();
                    }
                }
                self.current_phase = stage;
                self.log_line = message;
                self.overall_progress = overall;
            }
            UiEvent::Done {
                file_id,
                status,
                message,
                output_path,
                output_dimensions,
            } => {
                if let Some(index) = self.index_map.get(&file_id).copied() {
                    if let Some(file) = self.files.get_mut(index) {
                        let completed = matches!(status, JobStatus::Completed);
                        file.status = status;
                        file.message = message.clone();
                        if completed {
                            file.progress = 1.0;
                        }
                        if let Some(path) = output_path {
                            let preview = load_preview(&path, 1280).ok();
                            file.result_dimensions = output_dimensions
                                .or_else(|| preview.as_ref().map(|item| item.dimensions));
                            file.result_preview_url = preview.map(|item| item.data_url);
                            file.result_path = Some(path);
                            if completed {
                                self.completed_count += 1;
                            }
                        }
                    }
                }
                self.log_line = message;
            }
            UiEvent::Busy(flag) => {
                self.busy = flag;
                if !flag {
                    self.cancel_flag = None;
                }
            }
            UiEvent::QueueFinished {
                cancelled,
                completed,
            } => {
                self.queue_finished_at = Some(Instant::now());
                if cancelled {
                    for file in &mut self.files {
                        if matches!(file.status, JobStatus::Queued | JobStatus::Running) {
                            file.status = JobStatus::Cancelled;
                            file.message = "중단 요청으로 처리하지 않았습니다".to_string();
                        }
                    }
                    self.current_phase = "중단됨".to_string();
                    self.log_line = "대기열을 중단했습니다".to_string();
                } else if completed > 0 {
                    self.current_phase = "완료".to_string();
                    self.log_line = "모든 작업이 완료되었습니다".to_string();
                } else {
                    self.current_phase = "대기".to_string();
                }

                if completed > 0 && self.open_after_finish {
                    let _ = open_in_file_manager(&self.config.output_dir);
                }
            }
            UiEvent::ModelCatalogLoaded { provider, mut models } => {
                let selected_model = match provider {
                    Provider::Google => self.config.google_model.clone(),
                    Provider::OpenRouter => self.config.openrouter_model.clone(),
                    Provider::Vertex => self.config.vertex_model.clone(),
                };
                merge_selected_model(&mut models, &selected_model);
                *self.model_options_mut(provider) = models;
                self.set_model_loading(provider, false);
            }
            UiEvent::ModelCatalogFailed { provider, message } => {
                self.set_model_loading(provider, false);
                if self.config.provider == provider {
                    self.log_line = message;
                }
            }
        }
    }

    fn status_label(&self) -> &'static str {
        if self.busy {
            if self.cancel_requested {
                "중단 대기"
            } else {
                "업스케일링 중"
            }
        } else if self
            .files
            .iter()
            .any(|file| matches!(file.status, JobStatus::Failed(_)))
        {
            "일부 실패"
        } else if self
            .files
            .iter()
            .any(|file| matches!(file.status, JobStatus::Completed))
        {
            "완료"
        } else {
            "준비"
        }
    }

    fn timeline_text(&self) -> (String, String, String) {
        let Some(started_at) = self.queue_started_at else {
            return (
                "00:00:00".to_string(),
                "00:00:00".to_string(),
                "--:--:--".to_string(),
            );
        };

        let elapsed = self
            .queue_finished_at
            .map(|finished_at| finished_at.saturating_duration_since(started_at))
            .unwrap_or_else(|| started_at.elapsed());
        if self.queue_finished_at.is_some() {
            let elapsed_text = format_duration(elapsed);
            return (
                elapsed_text.clone(),
                "00:00:00".to_string(),
                elapsed_text,
            );
        }
        if self.overall_progress <= 0.0 {
            return (
                format_duration(elapsed),
                "--:--:--".to_string(),
                "--:--:--".to_string(),
            );
        }

        let total_seconds = elapsed.as_secs_f32() / self.overall_progress.max(0.01);
        let remaining_seconds = (total_seconds - elapsed.as_secs_f32()).max(0.0);
        let remaining = Duration::from_secs_f32(remaining_seconds);

        (
            format_duration(elapsed),
            format_duration(remaining),
            format_duration(elapsed + remaining),
        )
    }
}

pub fn app() -> Element {
    let theme = provide_theme();
    let theme_class = theme.class_name();
    let mut app = use_signal(|| AppState::from_config(initial_config()));
    let _drag_active = use_signal(|| false);
    let mut timeline_tick = use_signal(|| 0u64);
    let mut suspend_timeline_tick = use_signal(|| false);
    let mut compare_zoom_anchor = use_signal(|| None::<CompareZoomAnchor>);
    let channels = use_hook(AppChannels::new);
    let mut toast_seed = use_signal(|| 1u32);
    let mut toasts = use_signal(Vec::<ToastEntry>::new);

    use_effect(move || {
        document::eval(
            r#"
            if (!window.__nanobananaInteractionGuardsInstalled) {
                window.__nanobananaInteractionGuardsInstalled = true;

                const isEditableTarget = (target) => {
                    if (!(target instanceof Element)) return false;
                    return Boolean(target.closest('input, textarea, select, [contenteditable="true"]'));
                };

                document.addEventListener('contextmenu', (event) => {
                    event.preventDefault();
                    event.stopPropagation();
                }, { capture: true });

                document.addEventListener('selectstart', (event) => {
                    if (!isEditableTarget(event.target)) {
                        event.preventDefault();
                        event.stopPropagation();
                    }
                }, { capture: true });

                document.addEventListener('dragstart', (event) => {
                    event.preventDefault();
                    event.stopPropagation();
                }, { capture: true });

                document.addEventListener('keydown', (event) => {
                    const key = event.key ? event.key.toLowerCase() : '';
                    if (key === 'f5' || ((event.metaKey || event.ctrlKey) && key === 'r')) {
                        event.preventDefault();
                        event.stopPropagation();
                    }
                }, { capture: true });
            }
            "#,
        );
    });

    let mut push_toast = move |title: String, description: String, variant: ToastVariant| {
        let id = toast_seed();
        let mut next = toasts();
        next.push(ToastEntry {
            id,
            title,
            description,
            variant,
            leaving: false,
        });
        toast_seed.set(id + 1);
        toasts.set(next);

        spawn(async move {
            tokio::time::sleep(Duration::from_millis(3000)).await;
            let mut next = toasts();
            let Some(index) = next.iter().position(|t| t.id == id) else {
                return;
            };
            next[index].leaving = true;
            toasts.set(next);
            tokio::time::sleep(Duration::from_millis(180)).await;
            let remaining: Vec<ToastEntry> = toasts().into_iter().filter(|t| t.id != id).collect();
            toasts.set(remaining);
        });
    };

    {
        let rx = channels.rx.clone();
        let mut app = app;
        use_future(move || {
            let rx = rx.clone();
            async move {
                loop {
                    while let Ok(event) = rx.try_recv() {
                        app.write().handle_event(event);
                    }
                    tokio::time::sleep(Duration::from_millis(16)).await;
                }
            }
        });
    }

    {
        let tx = channels.tx.clone();
        let initial = initial_config();
        let mut app = app;
        use_future(move || {
            let tx = tx.clone();
            let initial = initial.clone();
            async move {
                for provider in [Provider::Google, Provider::OpenRouter, Provider::Vertex] {
                    app.write().set_model_loading(provider, true);
                    request_model_catalog(initial.clone(), provider, tx.clone());
                }
            }
        });
    }

    {
        let app = app;
        use_future(move || async move {
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if suspend_timeline_tick() {
                    continue;
                }
                let should_tick = {
                    let state = app.read();
                    state.queue_started_at.is_some() && state.queue_finished_at.is_none()
                };
                if should_tick {
                    timeline_tick += 1;
                }
            }
        });
    }

    {
        let app = app;
        use_effect(move || {
            if app.read().active_section != WorkspaceSection::Compare {
                return;
            }
            document::eval(
                r#"
                const original = document.getElementById('compare-original-scroll');
                const result = document.getElementById('compare-result-scroll');
                if (!original || !result) return;
                if (original.dataset.compareBound === 'true' && result.dataset.compareBound === 'true') return;

                let syncing = false;
                const sync = (source, target) => {
                    if (syncing) return;
                    syncing = true;
                    target.scrollLeft = source.scrollLeft;
                    target.scrollTop = source.scrollTop;
                    syncing = false;
                };

                original.addEventListener('scroll', () => sync(original, result), { passive: true });
                result.addEventListener('scroll', () => sync(result, original), { passive: true });
                const areas = [original, result];
                let dragState = null;

                const startDrag = (event, source, target) => {
                    if (event.button !== 0) return;
                    dragState = {
                        source,
                        target,
                        startX: event.clientX,
                        startY: event.clientY,
                        startLeft: source.scrollLeft,
                        startTop: source.scrollTop,
                    };
                    areas.forEach((area) => area.classList.add('is-dragging'));
                    event.preventDefault();
                };

                original.addEventListener('mousedown', (event) => startDrag(event, original, result));
                result.addEventListener('mousedown', (event) => startDrag(event, result, original));

                const stopDrag = () => {
                    if (!dragState) return;
                    dragState = null;
                    areas.forEach((area) => area.classList.remove('is-dragging'));
                };

                document.addEventListener('mousemove', (event) => {
                    if (!dragState) return;
                    const rect = dragState.source.getBoundingClientRect();
                    const withinBounds =
                        event.clientX >= rect.left &&
                        event.clientX <= rect.right &&
                        event.clientY >= rect.top &&
                        event.clientY <= rect.bottom;
                    if (!withinBounds) {
                        stopDrag();
                        return;
                    }
                    const dx = event.clientX - dragState.startX;
                    const dy = event.clientY - dragState.startY;
                    const nextLeft = dragState.startLeft - dx;
                    const nextTop = dragState.startTop - dy;
                    dragState.source.scrollLeft = nextLeft;
                    dragState.source.scrollTop = nextTop;
                    dragState.target.scrollLeft = nextLeft;
                    dragState.target.scrollTop = nextTop;
                });

                document.addEventListener('mouseup', stopDrag);

                result.scrollLeft = original.scrollLeft;
                result.scrollTop = original.scrollTop;
                original.dataset.compareBound = 'true';
                result.dataset.compareBound = 'true';
                "#,
            );
        });
    }

    {
        let mut compare_zoom_anchor = compare_zoom_anchor;
        use_effect(move || {
            let Some(anchor) = compare_zoom_anchor() else {
                return;
            };
            let pane_id = match anchor.pane {
                ComparePane::Original => "compare-original-scroll",
                ComparePane::Result => "compare-result-scroll",
            };
            let next_zoom = app.read().compare_zoom;
            document::eval(&format!(
                r#"
                const source = document.getElementById('{pane_id}');
                const original = document.getElementById('compare-original-scroll');
                const result = document.getElementById('compare-result-scroll');
                if (!source || !original || !result) return;
                const target = source === original ? result : original;
                const oldZoom = {old_zoom};
                const newZoom = {new_zoom};
                const anchorX = {anchor_x};
                const anchorY = {anchor_y};
                const contentX = (source.scrollLeft + anchorX) / oldZoom;
                const contentY = (source.scrollTop + anchorY) / oldZoom;
                const nextLeft = Math.max(0, contentX * newZoom - anchorX);
                const nextTop = Math.max(0, contentY * newZoom - anchorY);
                source.scrollLeft = nextLeft;
                source.scrollTop = nextTop;
                target.scrollLeft = nextLeft;
                target.scrollTop = nextTop;
                "#,
                pane_id = pane_id,
                old_zoom = anchor.previous_zoom,
                new_zoom = next_zoom,
                anchor_x = anchor.x,
                anchor_y = anchor.y,
            ));
            compare_zoom_anchor.set(None);
        });
    }

    let _ = timeline_tick();
    let view = app.read().clone();
    let (elapsed_text, remaining_text, _eta_text) = view.timeline_text();
    let current_status = view.status_label();
    let can_start = !view.busy && !view.files.is_empty() && !view.active_api_key().trim().is_empty();
    let can_stop = view.busy && !view.cancel_requested;

    let provider_select_options = provider_select_options();
    let dashboard_provider_tx = channels.tx.clone();
    let settings_provider_tx = channels.tx.clone();
    let google_models_tx = channels.tx.clone();
    let openrouter_models_tx = channels.tx.clone();
    let vertex_token_tx = channels.tx.clone();
    let model_select_options = view
        .model_options(view.config.provider)
        .iter()
        .map(|option| SelectOption {
            value: option.clone(),
            label: option.clone(),
        })
        .collect::<Vec<_>>();
    let aspect_select_options = aspect_options()
        .into_iter()
        .map(|aspect| SelectOption {
            value: aspect_value(aspect).to_string(),
            label: aspect_label(aspect).to_string(),
        })
        .collect::<Vec<_>>();

    rsx! {
        document::Title { "NanoBanana Upscaler" }
        document::Stylesheet { href: MAIN_CSS }

        div {
            class: "app-shell {theme_class}",

            aside { class: "app-sidebar",
                nav { class: "app-nav",
                    button {
                        class: if view.active_section == WorkspaceSection::Dashboard { "app-nav-item is-active" } else { "app-nav-item" },
                        onclick: move |_| app.write().active_section = WorkspaceSection::Dashboard,
                        Icon { kind: IconKind::BarChart, size: 18 }
                        span { "대시보드" }
                    }
                    button {
                        class: if view.active_section == WorkspaceSection::Advanced { "app-nav-item is-active" } else { "app-nav-item" },
                        onclick: move |_| app.write().active_section = WorkspaceSection::Advanced,
                        Icon { kind: IconKind::Layers, size: 18 }
                        span { "고급" }
                    }
                    button {
                        class: if view.active_section == WorkspaceSection::Compare { "app-nav-item is-active" } else { "app-nav-item" },
                        onclick: move |_| app.write().active_section = WorkspaceSection::Compare,
                        Icon { kind: IconKind::Image, size: 18 }
                        span { "비교 뷰어" }
                    }
                    button {
                        class: if view.active_section == WorkspaceSection::Queue { "app-nav-item is-active" } else { "app-nav-item" },
                        onclick: move |_| app.write().active_section = WorkspaceSection::Queue,
                        Icon { kind: IconKind::List, size: 18 }
                        span { "작업 큐" }
                        if !view.files.is_empty() {
                            span { class: "app-nav-badge", "{view.files.len()}" }
                        }
                    }
                    button {
                        class: if view.active_section == WorkspaceSection::Settings { "app-nav-item is-active" } else { "app-nav-item" },
                        onclick: move |_| app.write().active_section = WorkspaceSection::Settings,
                        Icon { kind: IconKind::Settings, size: 18 }
                        span { "환경 설정" }
                    }
                }

                div { class: "app-sidebar-spacer" }

                div { class: "app-sidebar-actions",
                    Button {
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Md,
                        full_width: true,
                        icon: Some(IconKind::Upload),
                        onclick: move |_| {
                            suspend_timeline_tick.set(true);
                            let paths = rfd::FileDialog::new()
                                .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                                .pick_files();
                            suspend_timeline_tick.set(false);
                            if let Some(paths) = paths {
                                app.write().add_paths(paths);
                            }
                        },
                        "이미지 추가"
                    }
                }

                div { class: "app-sidebar-stats",
                    div { class: "row align-center justify-between",
                        span { style: "font-size: 13px; color: var(--n600);", "총 이미지" }
                        span { style: "font-size: 14px; font-weight: 600; color: var(--n900);", "{view.files.len()}" }
                    }
                    div { class: "row align-center justify-between",
                        span { style: "font-size: 13px; color: var(--n600);", "완료됨" }
                        span { style: "font-size: 14px; font-weight: 600; color: var(--n900);", "{view.completed_count}" }
                    }
                }

                div { class: "app-sidebar-actions",
                    Button {
                        variant: if can_start { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                        size: ButtonSize::Md,
                        class: Some("app-upscale-button".to_string()),
                        full_width: true,
                        icon: if view.busy { None } else { Some(IconKind::Sparkles) },
                        onclick: {
                            let active_api_key = view.active_api_key().trim().to_string();
                            let is_files_empty = view.files.is_empty();
                            move |_| {
                                if active_api_key.is_empty() {
                                    push_toast(
                                        "API 키가 없습니다".to_string(),
                                        "환경 설정에서 API 키를 먼저 입력해주세요.".to_string(),
                                        ToastVariant::Error
                                    );
                                    app.write().active_section = WorkspaceSection::Settings;
                                    return;
                                }
                                if is_files_empty {
                                    push_toast(
                                        "이미지가 없습니다".to_string(),
                                        "먼저 이미지를 선택해주세요.".to_string(),
                                        ToastVariant::Warning
                                    );
                                    return;
                                }
                                let tx = channels.tx.clone();
                                app.write().start_upscale(tx);
                            }
                        },
                        if view.busy {
                            div { class: "row align-center gap-sm justify-center",
                                Spinner { size: 16 }
                                span { "업스케일링 중..." }
                            }
                        } else {
                            "업스케일링 시작"
                        }
                    }
                    if view.busy {
                        Button {
                            variant: if can_stop { ButtonVariant::Destructive } else { ButtonVariant::Secondary },
                            size: ButtonSize::Md,
                            full_width: true,
                            icon: Some(IconKind::Close),
                            disabled: !can_stop,
                            onclick: move |_| app.write().request_cancel(),
                            "중단"
                        }
                    }
                }
            }

            main { class: "app-main",
                div { class: "app-content",
                    if view.active_section == WorkspaceSection::Dashboard {
                        div { class: "app-dashboard-grid",
                            Card { class: Some("app-card dashboard-progress-card".to_string()), padding: Some("24px".to_string()),
                                Text { tag: TextTag::H3, size: TextSize::Xl, weight: TextWeight::Semibold, "진행 상태" }
                                if let Some(file) = view.current_processing_file() {
                                    div { class: "progress-current-file",
                                        if let Some(src) = file.original_preview_url.as_ref() {
                                            img { class: "progress-current-file__thumb", src: "{src}" }
                                        } else {
                                            div { class: "progress-current-file__thumb progress-current-file__thumb--empty" }
                                        }
                                        div { class: "progress-current-file__body",
                                            Text {
                                                size: TextSize::Sm,
                                                weight: TextWeight::Medium,
                                                tone: Some("tone-muted".to_string()),
                                                "현재 처리 중"
                                            }
                                            Text {
                                                size: TextSize::Lg,
                                                weight: TextWeight::Semibold,
                                                class: Some("progress-current-file__name".to_string()),
                                                "{file.file.name}"
                                            }
                                            Text {
                                                size: TextSize::Sm,
                                                tone: Some("tone-muted".to_string()),
                                                "{format_dimensions(file.original_dimensions)}"
                                            }
                                        }
                                    }
                                }
                                Alert {
                                    variant: status_alert_variant(current_status),
                                    title: Some(current_status.to_string()),
                                    "{view.log_line}"
                                }
                                Progress {
                                    value: (view.overall_progress * 100.0).round().clamp(0.0, 100.0) as u32,
                                    variant: status_progress_variant(current_status),
                                    show_label: true,
                                }
                            }

                            div { class: "dashboard-time-card row gap-md justify-center wrap",
                                Stat { label: "경과 시간".to_string(), value: elapsed_text.clone(), icon: Some(IconKind::Activity) }
                                Stat { label: "남은 시간".to_string(), value: remaining_text.clone(), icon: Some(IconKind::Loader) }
                            }

                            Card { class: Some("app-card dashboard-output-card".to_string()), padding: Some("24px".to_string()),
                                Field { label: Some("AI 공급자".to_string()),
                                    Select {
                                        options: provider_select_options.clone(),
                                        value: provider_value(view.config.provider).to_string(),
                                        onselect: {
                                            let tx = dashboard_provider_tx.clone();
                                            move |value: String| {
                                                let mut state = app.write();
                                                state.set_provider_from_value(&value);
                                                let provider = state.config.provider;
                                                state.refresh_model_catalog(provider, tx.clone());
                                            }
                                        },
                                    }
                                }
                                Field { label: Some("모델".to_string()),
                                    Select {
                                        options: model_select_options,
                                        value: view.active_model().to_string(),
                                        onselect: move |value: String| app.write().set_active_model(&value),
                                    }
                                }
                                Field { label: Some("출력 경로".to_string()),
                                    div { class: "row gap-sm align-center", style: "flex-wrap: nowrap;",
                                        div { style: "flex: 1; min-width: 0;",
                                            Input {
                                                value: view.output_dir_input.clone(),
                                                placeholder: Some("출력 경로".to_string()),
                                                full_width: true,
                                                oninput: move |value| app.write().output_dir_input = value,
                                            }
                                        }
                                        div { style: "flex-shrink: 0;",
                                            Button {
                                                variant: ButtonVariant::Secondary,
                                                icon: Some(IconKind::Folder),
                                                onclick: move |_| {
                                                    suspend_timeline_tick.set(true);
                                                    let path = rfd::FileDialog::new().pick_folder();
                                                    suspend_timeline_tick.set(false);
                                                    if let Some(path) = path {
                                                        let mut state = app.write();
                                                        state.output_dir_input = path.display().to_string();
                                                        state.config.output_dir = path;
                                                        state.save_current_config();
                                                    }
                                                },
                                                "찾아보기"
                                            }
                                        }
                                    }
                                }
                                div { class: "row justify-between gap-md", style: "align-items: flex-start;",
                                    div { style: "flex: 1; min-width: 0;",
                                        Text { tag: TextTag::Label, size: TextSize::Sm, weight: TextWeight::Medium, "완료 후 폴더 열기" }
                                        Text { size: TextSize::Sm, tone: Some("tone-muted".to_string()), "작업이 끝나면 결과 폴더를 자동으로 엽니다." }
                                    }
                                    div { style: "flex-shrink: 0; padding-top: 2px;",
                                        Switch {
                                            checked: view.open_after_finish,
                                            size: SwitchSize::Sm,
                                            onchange: move |checked| app.write().open_after_finish = checked,
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if view.active_section == WorkspaceSection::Advanced {
                        div { class: "app-advanced-grid",
                            Card { class: Some("app-card".to_string()), padding: Some("20px".to_string()),
                                Text { tag: TextTag::H3, size: TextSize::Xl, weight: TextWeight::Semibold, "작업 프리셋" }
                                Field { label: Some("스케일 배율".to_string()), hint: Some(view.scale_summary_text()),
                                    div { class: "row gap-sm", style: "flex-wrap: wrap;",
                                        for preset in ScalePreset::ALL {
                                            Button {
                                                key: "{preset.label()}",
                                                variant: if view.scale == preset { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                                                size: ButtonSize::Sm,
                                                onclick: move |_| app.write().scale = preset,
                                                "{preset.label()}"
                                            }
                                        }
                                    }
                                }
                                Field { label: Some("이미지 비율".to_string()),
                                    Select {
                                        options: aspect_select_options,
                                        value: aspect_value(view.aspect).to_string(),
                                        placeholder: Some("비율 선택".to_string()),
                                        onselect: move |value: String| {
                                            if let Some(aspect) = parse_aspect(&value) {
                                                app.write().aspect = aspect;
                                            }
                                        },
                                    }
                                }
                                Field { label: Some("창의도".to_string()),
                                    div { class: "row gap-md align-center", style: "flex-wrap: nowrap;",
                                        div { style: "flex: 1; min-width: 0;",
                                            Slider {
                                                value: (view.creativity * 100.0).round() as i32,
                                                min: 0,
                                                max: 100,
                                                step: 1,
                                                onchange: move |value| app.write().creativity = value as f32 / 100.0,
                                            }
                                        }
                                        div { style: "width: 76px; flex-shrink: 0;",
                                            Input {
                                                input_type: "number".to_string(),
                                                value: format!("{:.2}", view.creativity),
                                                full_width: true,
                                                oninput: move |value: String| {
                                                    if let Ok(v) = value.parse::<f32>() {
                                                        app.write().creativity = v.clamp(0.0, 1.0);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            Card { class: Some("app-card".to_string()), padding: Some("20px".to_string()),
                                Text { tag: TextTag::H3, size: TextSize::Xl, weight: TextWeight::Semibold, "보정 지시 프롬프트" }
                                Textarea {
                                    value: view.prompt.clone(),
                                    rows: 8,
                                    placeholder: Some("세부 질감, 조명, 노이즈 처리 방향을 자유롭게 입력할 수 있습니다.".to_string()),
                                    oninput: move |value| app.write().prompt = value,
                                }
                            }
                        }
                    }

                    if view.active_section == WorkspaceSection::Compare {
                        div { class: "compare-container",
                            div { class: "compare-workspace",
                                div { class: "compare-panel",
                                    div { class: "compare-panel-header", "{original_title(&view)}" }
                                    div { id: "compare-original-scroll", class: "compare-scroll-area",
                                        onwheel: move |evt: Event<WheelData>| {
                                            evt.stop_propagation();
                                            evt.prevent_default();
                                            use dioxus::html::geometry::WheelDelta;
                                            let y_change = match evt.data.delta() {
                                                WheelDelta::Pixels(p) => p.y,
                                                WheelDelta::Lines(l) => l.y * 16.0,
                                                WheelDelta::Pages(p) => p.y * 100.0,
                                            };
                                            let point = evt.data.element_coordinates();
                                            let mut state = app.write();
                                            let previous_zoom = state.compare_zoom;
                                            let zoom_factor = (1.0 - (y_change as f32) * 0.0015).clamp(0.8, 1.25);
                                            let next_zoom = (previous_zoom * zoom_factor).clamp(0.5, 10.0);
                                            if (next_zoom - previous_zoom).abs() < f32::EPSILON {
                                                return;
                                            }
                                            compare_zoom_anchor.set(Some(CompareZoomAnchor {
                                                pane: ComparePane::Original,
                                                x: point.x as f32,
                                                y: point.y as f32,
                                                previous_zoom,
                                            }));
                                            state.compare_zoom = next_zoom;
                                        },
                                        if let Some(src) = view.current_file().and_then(|file| file.original_preview_url.as_ref()) {
                                            div {
                                                class: "compare-image-container",
                                                style: "width: {view.compare_zoom * 100.0}%; height: {view.compare_zoom * 100.0}%;",
                                                img { class: "compare-image", src: "{src}", draggable: "false" }
                                            }
                                        } else {
                                            EmptyState {
                                                icon: IconKind::Image,
                                                title: "원본 이미지가 없습니다".to_string(),
                                                description: Some("이미지를 선택하면 표시됩니다.".to_string()),
                                            }
                                        }
                                    }
                                }
                                div { class: "compare-panel",
                                    div { class: "compare-panel-header", "{result_title(&view)}" }
                                    div { id: "compare-result-scroll", class: "compare-scroll-area",
                                        onwheel: move |evt: Event<WheelData>| {
                                            evt.stop_propagation();
                                            evt.prevent_default();
                                            use dioxus::html::geometry::WheelDelta;
                                            let y_change = match evt.data.delta() {
                                                WheelDelta::Pixels(p) => p.y,
                                                WheelDelta::Lines(l) => l.y * 16.0,
                                                WheelDelta::Pages(p) => p.y * 100.0,
                                            };
                                            let point = evt.data.element_coordinates();
                                            let mut state = app.write();
                                            let previous_zoom = state.compare_zoom;
                                            let zoom_factor = (1.0 - (y_change as f32) * 0.0015).clamp(0.8, 1.25);
                                            let next_zoom = (previous_zoom * zoom_factor).clamp(0.5, 10.0);
                                            if (next_zoom - previous_zoom).abs() < f32::EPSILON {
                                                return;
                                            }
                                            compare_zoom_anchor.set(Some(CompareZoomAnchor {
                                                pane: ComparePane::Result,
                                                x: point.x as f32,
                                                y: point.y as f32,
                                                previous_zoom,
                                            }));
                                            state.compare_zoom = next_zoom;
                                        },
                                        if let Some(src) = view.current_file().and_then(|file| file.result_preview_url.as_ref()) {
                                            div {
                                                class: "compare-image-container",
                                                style: "width: {view.compare_zoom * 100.0}%; height: {view.compare_zoom * 100.0}%;",
                                                img { class: "compare-image", src: "{src}", draggable: "false" }
                                            }
                                        } else {
                                            EmptyState {
                                                icon: IconKind::Sparkles,
                                                title: "결과 이미지가 없습니다".to_string(),
                                                description: Some("업스케일 완료 시 표시됩니다.".to_string()),
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "compare-zoom-floating",
                                Button {
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    onclick: move |_| app.write().compare_zoom = 1.0,
                                    "{view.compare_zoom * 100.0:.0}%"
                                }
                            }
                        }
                    }

                    if view.active_section == WorkspaceSection::Queue {
                        div { class: "queue-layout",
                            div { class: "queue-panel",
                                Card { class: Some("queue-card-fixed".to_string()), padding: Some("20px".to_string()),
                                    div { class: "row justify-between align-center", style: "margin-bottom: 16px; flex-shrink: 0;",
                                        Text { tag: TextTag::H3, size: TextSize::Xl, weight: TextWeight::Semibold, "대기열" }
                                        Button {
                                            variant: ButtonVariant::Ghost,
                                            size: ButtonSize::Sm,
                                            icon: Some(IconKind::Trash),
                                            onclick: move |_| app.write().clear_files(),
                                            "목록 전체 비우기"
                                        }
                                    }
                                    if view.files.is_empty() {
                                        div { style: "flex: 1; display: flex; align-items: center; justify-content: center; overflow-y: auto;",
                                            EmptyState {
                                                icon: IconKind::Image,
                                                title: "대기열이 비어있습니다".to_string(),
                                            }
                                        }
                                    } else {
                                        div { class: "queue-list-wrapper",
                                            div { class: "queue-list",
                                                for (index, file) in view.files.iter().enumerate() {
                                                    div {
                                                        key: "{file.file.id}",
                                                        class: if index == view.selected_index { "queue-item is-active" } else { "queue-item" },
                                                        onclick: move |_| app.write().selected_index = index,
                                                        if let Some(src) = file.original_preview_url.as_ref() {
                                                            img { class: "queue-item-thumb", src: "{src}" }
                                                        } else {
                                                            div { class: "queue-item-thumb" }
                                                        }
                                                        div { class: "queue-item-content",
                                                            div { class: "queue-item-header",
                                                                div { class: "queue-item-title", "{file.file.name}" }
                                                                Badge { variant: job_badge_variant(&file.status), "{queue_badge_label(&file.status)}" }
                                                            }
                                                            if let JobStatus::Failed(message) = &file.status {
                                                                div { class: "queue-item-error",
                                                                    div { class: "queue-item-error__text", "{message}" }
                                                                    IconButton {
                                                                        icon: Some(IconKind::Copy),
                                                                        variant: ButtonVariant::Ghost,
                                                                        label: Some("에러 복사".to_string()),
                                                                        onclick: {
                                                                            let message = message.clone();
                                                                            move |evt: Event<MouseData>| {
                                                                                evt.stop_propagation();
                                                                                if let Ok(text) = serde_json::to_string(&message) {
                                                                                    document::eval(&format!("navigator.clipboard.writeText({text});"));
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                            div { class: "queue-item-meta",
                                                                span { "{file.size_label}" }
                                                                span { "•" }
                                                                span { "{file.message}" }
                                                            }
                                                            Progress {
                                                                value: (file.progress * 100.0).round().clamp(0.0, 100.0) as u32,
                                                                variant: status_progress_variant(&status_label(&file.status)),
                                                            }
                                                        }
                                                        div { class: "queue-item-actions",
                                                            IconButton {
                                                                icon: Some(IconKind::Trash),
                                                                variant: ButtonVariant::Ghost,
                                                                label: Some("삭제".to_string()),
                                                                onclick: {
                                                                    let id = file.file.id;
                                                                    move |evt: Event<MouseData>| {
                                                                        evt.stop_propagation();
                                                                        app.write().remove_file(id);
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "queue-panel",
                                Card { class: Some("queue-card-fixed".to_string()), padding: Some("20px".to_string()),
                                    div { style: "flex-shrink: 0;",
                                        Text { tag: TextTag::H3, size: TextSize::Xl, weight: TextWeight::Semibold, "선택 항목 상세" }
                                    }
                                    if let Some(file) = view.current_file() {
                                        div { class: "queue-detail-body",
                                            if let Some(src) = file.original_preview_url.as_ref() {
                                                img { src: "{src}", style: "width: 100%; border-radius: 12px; margin: 16px 0; border: 1px solid var(--n200); background: var(--n50);" }
                                            }
                                            div { class: "detail-row",
                                                div { class: "detail-label", "파일명" }
                                                div { class: "detail-value", "{file.file.name}" }
                                            }
                                            div { class: "detail-row",
                                                div { class: "detail-label", "원본" }
                                                div { class: "detail-value", "{format_dimensions(file.original_dimensions)}" }
                                            }
                                            div { class: "detail-row",
                                                div { class: "detail-label", "결과 예상" }
                                                div { class: "detail-value", "{format_dimensions(file.result_dimensions.or_else(|| view.expected_result_dimensions()))}" }
                                            }
                                            div { class: "detail-row",
                                                div { class: "detail-label", "상태" }
                                                div { class: "detail-value", "{status_label(&file.status)}" }
                                            }
                                            div { class: "detail-row",
                                                div { class: "detail-label", "저장 위치" }
                                                div { class: "detail-value",
                                                    "{file.result_path.as_ref().map(|path| path.display().to_string()).unwrap_or_else(|| view.output_dir_input.clone())}"
                                                }
                                            }
                                        }
                                    } else {
                                        div { style: "flex: 1; display: flex; align-items: center; justify-content: center;",
                                            EmptyState {
                                                icon: IconKind::Info,
                                                title: "선택된 항목 없음".to_string(),
                                                description: Some("대기열에서 항목을 선택하세요.".to_string()),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if view.active_section == WorkspaceSection::Settings {
                        div { class: "app-settings-layout",
                            Card { class: Some("app-card app-settings-card".to_string()), padding: Some("24px".to_string()),
                                Text { tag: TextTag::H3, size: TextSize::Xl, weight: TextWeight::Semibold, "환경 설정" }
                                Text { size: TextSize::Sm, tone: Some("tone-muted".to_string()), "공급자별 API 키와 기본 모델을 관리합니다." }
                                div { class: "row gap-md app-settings-fields", style: "flex-direction: column;",
                                    Field { label: Some("공급자".to_string()),
                                        Select {
                                            options: provider_select_options.clone(),
                                            value: provider_value(view.config.provider).to_string(),
                                            onselect: {
                                                let tx = settings_provider_tx.clone();
                                                move |value: String| {
                                                    let mut state = app.write();
                                                    state.set_provider_from_value(&value);
                                                    let provider = state.config.provider;
                                                    state.refresh_model_catalog(provider, tx.clone());
                                                }
                                            },
                                        }
                                    }
                                    if view.config.provider == Provider::Google {
                                        Field { label: Some("Google API 키".to_string()),
                                            Input {
                                                value: view.config.google_api_key.clone().unwrap_or_default(),
                                                input_type: "password".to_string(),
                                                oninput: move |value| {
                                                    let mut state = app.write();
                                                    state.config.google_api_key = Some(value);
                                                    state.autosave_current_config();
                                                    state.refresh_model_catalog(Provider::Google, google_models_tx.clone());
                                                },
                                            }
                                        }
                                        div { class: "row justify-end",
                                            Button {
                                                variant: ButtonVariant::Secondary,
                                                size: ButtonSize::Sm,
                                                icon: Some(IconKind::ArrowUpRight),
                                                onclick: move |_| {
                                                    let _ = open_external_url("https://aistudio.google.com/apikey");
                                                },
                                                "Google API 키 받기"
                                            }
                                        }
                                        Field { label: Some("Google 모델".to_string()),
                                            Select {
                                                options: view.model_options(Provider::Google)
                                                    .iter()
                                                    .map(|option| SelectOption {
                                                        value: option.clone(),
                                                        label: option.clone(),
                                                    })
                                                    .collect::<Vec<_>>(),
                                                value: view.config.google_model.clone(),
                                                onselect: move |value: String| {
                                                    let mut state = app.write();
                                                    state.config.google_model = value;
                                                    state.autosave_current_config();
                                                },
                                            }
                                        }
                                    }
                                    if view.config.provider == Provider::OpenRouter {
                                        Field { label: Some("OpenRouter API 키".to_string()),
                                            Input {
                                                value: view.config.openrouter_api_key.clone().unwrap_or_default(),
                                                input_type: "password".to_string(),
                                                oninput: move |value| {
                                                    let mut state = app.write();
                                                    state.config.openrouter_api_key = Some(value);
                                                    state.autosave_current_config();
                                                    state.refresh_model_catalog(Provider::OpenRouter, openrouter_models_tx.clone());
                                                },
                                            }
                                        }
                                        div { class: "row justify-end",
                                            Button {
                                                variant: ButtonVariant::Secondary,
                                                size: ButtonSize::Sm,
                                                icon: Some(IconKind::ArrowUpRight),
                                                onclick: move |_| {
                                                    let _ = open_external_url("https://openrouter.ai/settings/keys");
                                                },
                                                "OpenRouter 키 받기"
                                            }
                                        }
                                        Field { label: Some("OpenRouter 모델".to_string()),
                                            Select {
                                                options: view.model_options(Provider::OpenRouter)
                                                    .iter()
                                                    .map(|option| SelectOption {
                                                        value: option.clone(),
                                                        label: option.clone(),
                                                    })
                                                    .collect::<Vec<_>>(),
                                                value: view.config.openrouter_model.clone(),
                                                onselect: move |value: String| {
                                                    let mut state = app.write();
                                                    state.config.openrouter_model = value;
                                                    state.autosave_current_config();
                                                },
                                            }
                                        }
                                    }
                                    if view.config.provider == Provider::Vertex {
                                        Field { label: Some("Vertex AI API 키".to_string()),
                                            Input {
                                                value: view.config.vertex_access_token.clone().unwrap_or_default(),
                                                input_type: "password".to_string(),
                                                oninput: move |value| {
                                                    let mut state = app.write();
                                                    state.config.vertex_access_token = Some(value);
                                                    state.autosave_current_config();
                                                    state.refresh_model_catalog(Provider::Vertex, vertex_token_tx.clone());
                                                },
                                            }
                                        }
                                        div { class: "row justify-end",
                                            Button {
                                                variant: ButtonVariant::Secondary,
                                                size: ButtonSize::Sm,
                                                icon: Some(IconKind::ArrowUpRight),
                                                onclick: move |_| {
                                                    let _ = open_external_url("https://console.cloud.google.com/vertex-ai/express/settings");
                                                },
                                                "Vertex API 키 받기"
                                            }
                                        }
                                        Field { label: Some("Vertex 모델".to_string()),
                                            Select {
                                                options: view.model_options(Provider::Vertex)
                                                    .iter()
                                                    .map(|option| SelectOption {
                                                        value: option.clone(),
                                                        label: option.clone(),
                                                    })
                                                    .collect::<Vec<_>>(),
                                                value: view.config.vertex_model.clone(),
                                                onselect: move |value: String| {
                                                    let mut state = app.write();
                                                    state.config.vertex_model = value;
                                                    state.autosave_current_config();
                                                },
                                            }
                                        }
                                    }
                                    div { class: "row justify-between gap-md", style: "align-items: flex-start;",
                                        div { style: "flex: 1; min-width: 0;",
                                            Text { tag: TextTag::Label, size: TextSize::Sm, weight: TextWeight::Medium, "디버그 모드" }
                                            Text { size: TextSize::Sm, tone: Some("tone-muted".to_string()), "실패 시 상태 코드와 원본 응답을 함께 표시합니다." }
                                        }
                                        div { style: "flex-shrink: 0; padding-top: 2px;",
                                            Switch {
                                                checked: view.config.debug_mode,
                                                size: SwitchSize::Sm,
                                                onchange: move |checked| {
                                                    let mut state = app.write();
                                                    state.config.debug_mode = checked;
                                                    state.autosave_current_config();
                                                },
                                            }
                                        }
                                    }
                                    div { class: "app-settings-theme-action",
                                        Button {
                                            variant: ButtonVariant::Secondary,
                                            size: ButtonSize::Sm,
                                            icon: Some(if theme.is_dark() { IconKind::Sun } else { IconKind::Moon }),
                                            onclick: move |_| theme.toggle(),
                                            if theme.is_dark() { "라이트 테마" } else { "다크 테마" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            Toast {
                toasts: toasts(),
                on_dismiss: move |id| {
                    let mut next = toasts();
                    let Some(index) = next.iter().position(|t| t.id == id) else {
                        return;
                    };
                    if next[index].leaving { return; }
                    next[index].leaving = true;
                    toasts.set(next);
                    spawn(async move {
                        tokio::time::sleep(Duration::from_millis(180)).await;
                        let remaining: Vec<ToastEntry> = toasts().into_iter().filter(|t| t.id != id).collect();
                        toasts.set(remaining);
                    });
                }
            }
        }
    }
}

fn provider_select_options() -> Vec<SelectOption> {
    vec![
        SelectOption { value: "google".to_string(), label: "Google Gemini".to_string() },
        SelectOption { value: "openrouter".to_string(), label: "OpenRouter".to_string() },
        SelectOption { value: "vertex".to_string(), label: "Google Vertex AI".to_string() },
    ]
}

fn format_dimensions(dimensions: Option<(u32, u32)>) -> String {
    dimensions
        .map(|(width, height)| format!("{width} × {height}"))
        .unwrap_or_else(|| "표시할 수 없음".to_string())
}

fn job_badge_variant(status: &JobStatus) -> BadgeVariant {
    match status {
        JobStatus::Queued => BadgeVariant::Outline,
        JobStatus::Running => BadgeVariant::Info,
        JobStatus::Completed => BadgeVariant::Success,
        JobStatus::Cancelled => BadgeVariant::Warning,
        JobStatus::Failed(_) => BadgeVariant::Error,
    }
}

fn status_alert_variant(label: &str) -> AlertVariant {
    match label {
        "업스케일링 중" => AlertVariant::Info,
        "중단 대기" => AlertVariant::Warning,
        "완료" => AlertVariant::Success,
        "일부 실패" => AlertVariant::Error,
        _ => AlertVariant::Info,
    }
}

fn status_progress_variant(label: &str) -> ProgressVariant {
    match label {
        "업스케일링 중" => ProgressVariant::Primary,
        "완료" => ProgressVariant::Success,
        "중단 대기" => ProgressVariant::Warning,
        "실패" | "일부 실패" => ProgressVariant::Error,
        _ => ProgressVariant::Primary,
    }
}

fn provider_value(provider: Provider) -> &'static str {
    match provider {
        Provider::Google => "google",
        Provider::OpenRouter => "openrouter",
        Provider::Vertex => "vertex",
    }
}

fn default_model_options(provider: Provider) -> Vec<String> {
    pipeline::default_image_models(provider)
}

fn request_model_catalog(config: AppConfig, provider: Provider, tx: Sender<UiEvent>) {
    std::thread::spawn(move || {
        let event = match pipeline::fetch_image_models(&config, provider) {
            Ok(models) => UiEvent::ModelCatalogLoaded { provider, models },
            Err(err) => UiEvent::ModelCatalogFailed {
                provider,
                message: format!("모델 목록을 가져오지 못했습니다: {err}"),
            },
        };
        let _ = tx.send(event);
    });
}

fn merge_selected_model(models: &mut Vec<String>, selected: &str) {
    if selected.trim().is_empty() {
        return;
    }
    if !models.iter().any(|value| value == selected) {
        models.insert(0, selected.to_string());
    }
}

fn aspect_options() -> [AspectPreset; 11] {
    [
        AspectPreset::Original, AspectPreset::OneToOne, AspectPreset::TwoToThree,
        AspectPreset::ThreeToTwo, AspectPreset::FourToThree, AspectPreset::ThreeToFour,
        AspectPreset::FourToFive, AspectPreset::FiveToFour, AspectPreset::NineToSixteen,
        AspectPreset::SixteenToNine, AspectPreset::TwentyOneToNine,
    ]
}

fn aspect_label(aspect: AspectPreset) -> &'static str {
    match aspect {
        AspectPreset::Original => "원본 비율",
        AspectPreset::OneToOne => "1:1",
        AspectPreset::TwoToThree => "2:3",
        AspectPreset::ThreeToTwo => "3:2",
        AspectPreset::FourToThree => "4:3",
        AspectPreset::ThreeToFour => "3:4",
        AspectPreset::FourToFive => "4:5",
        AspectPreset::FiveToFour => "5:4",
        AspectPreset::NineToSixteen => "9:16",
        AspectPreset::SixteenToNine => "16:9",
        AspectPreset::TwentyOneToNine => "21:9",
    }
}

fn aspect_value(aspect: AspectPreset) -> &'static str {
    match aspect {
        AspectPreset::Original => "original", AspectPreset::OneToOne => "1:1",
        AspectPreset::TwoToThree => "2:3", AspectPreset::ThreeToTwo => "3:2",
        AspectPreset::FourToThree => "4:3", AspectPreset::ThreeToFour => "3:4",
        AspectPreset::FourToFive => "4:5", AspectPreset::FiveToFour => "5:4",
        AspectPreset::NineToSixteen => "9:16", AspectPreset::SixteenToNine => "16:9",
        AspectPreset::TwentyOneToNine => "21:9",
    }
}

fn parse_aspect(value: &str) -> Option<AspectPreset> {
    match value {
        "original" => Some(AspectPreset::Original), "1:1" => Some(AspectPreset::OneToOne),
        "2:3" => Some(AspectPreset::TwoToThree), "3:2" => Some(AspectPreset::ThreeToTwo),
        "4:3" => Some(AspectPreset::FourToThree), "3:4" => Some(AspectPreset::ThreeToFour),
        "4:5" => Some(AspectPreset::FourToFive), "5:4" => Some(AspectPreset::FiveToFour),
        "9:16" => Some(AspectPreset::NineToSixteen), "16:9" => Some(AspectPreset::SixteenToNine),
        "21:9" => Some(AspectPreset::TwentyOneToNine),
        _ => None,
    }
}

fn status_label(status: &JobStatus) -> String {
    match status {
        JobStatus::Queued => "대기".to_string(),
        JobStatus::Running => "진행 중".to_string(),
        JobStatus::Completed => "완료".to_string(),
        JobStatus::Cancelled => "중단됨".to_string(),
        JobStatus::Failed(message) => format!("실패: {message}"),
    }
}

fn queue_badge_label(status: &JobStatus) -> &'static str {
    match status {
        JobStatus::Queued => "대기",
        JobStatus::Running => "진행 중",
        JobStatus::Completed => "완료",
        JobStatus::Cancelled => "중단됨",
        JobStatus::Failed(_) => "실패",
    }
}

fn original_title(view: &AppState) -> String {
    match view.current_file().and_then(|file| file.original_dimensions) {
        Some((width, height)) => format!("원본 이미지 ({width} × {height})"),
        None => "원본 이미지".to_string(),
    }
}

fn result_title(view: &AppState) -> String {
    match view.current_file().and_then(|file| file.result_dimensions) {
        Some((width, height)) => format!("업스케일 결과 ({width} × {height})"),
        None => match view.expected_result_dimensions() {
            Some((width, height)) => format!("업스케일 결과 예상 ({width} × {height})"),
            None => "업스케일 결과".to_string(),
        },
    }
}

fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

fn format_duration(duration: Duration) -> String {
    let total = duration.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

fn open_in_file_manager(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    { Command::new("open").arg(path).status()?; Ok(()) }
    #[cfg(target_os = "windows")]
    { Command::new("explorer").arg(path).status()?; Ok(()) }
    #[cfg(all(unix, not(target_os = "macos")))]
    { Command::new("xdg-open").arg(path).status()?; Ok(()) }
}

fn open_external_url(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    { Command::new("open").arg(url).status()?; Ok(()) }
    #[cfg(target_os = "windows")]
    { Command::new("cmd").args(["/C", "start", "", url]).status()?; Ok(()) }
    #[cfg(all(unix, not(target_os = "macos")))]
    { Command::new("xdg-open").arg(url).status()?; Ok(()) }
}
