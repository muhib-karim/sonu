use crate::utils::keychain::Keychain;
use log::{debug, warn};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use specta::Type;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
#[cfg(unix)]
use tauri::Manager;
use tauri::{AppHandle, Emitter};
use tauri_plugin_store::StoreExt;

pub const APPLE_INTELLIGENCE_PROVIDER_ID: &str = "apple_intelligence";
pub const APPLE_INTELLIGENCE_DEFAULT_MODEL_ID: &str = "Apple Intelligence";

// Cloud transcription provider IDs
pub const CLOUD_PROVIDER_GROQ: &str = "groq_cloud";
pub const CLOUD_PROVIDER_DEEPGRAM: &str = "deepgram_cloud";
pub const CLOUD_PROVIDER_CUSTOM_CLOUD: &str = "custom_cloud";

#[derive(Serialize, Deserialize, Debug, Clone, Type)]
pub struct CloudTranscriptionProvider {
    pub id: String,
    pub label: String,
    pub api_endpoint: String,
    pub allow_endpoint_edit: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Type)]
pub struct CloudTranscriptionSettings {
    pub enabled: bool,
    pub provider_id: String,
    pub providers: Vec<CloudTranscriptionProvider>,
    #[serde(skip)]
    pub api_keys: HashMap<String, String>,
    pub selected_language: String,
    pub translate_to_english: bool,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq, Type)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

// Custom deserializer to handle both old numeric format (1-5) and new string format ("trace", "debug", etc.)
impl<'de> Deserialize<'de> for LogLevel {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct LogLevelVisitor;

        impl<'de> Visitor<'de> for LogLevelVisitor {
            type Value = LogLevel;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a string or integer representing log level")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<LogLevel, E> {
                match value.to_lowercase().as_str() {
                    "trace" => Ok(LogLevel::Trace),
                    "debug" => Ok(LogLevel::Debug),
                    "info" => Ok(LogLevel::Info),
                    "warn" => Ok(LogLevel::Warn),
                    "error" => Ok(LogLevel::Error),
                    _ => Err(E::unknown_variant(
                        value,
                        &["trace", "debug", "info", "warn", "error"],
                    )),
                }
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<LogLevel, E> {
                match value {
                    1 => Ok(LogLevel::Trace),
                    2 => Ok(LogLevel::Debug),
                    3 => Ok(LogLevel::Info),
                    4 => Ok(LogLevel::Warn),
                    5 => Ok(LogLevel::Error),
                    _ => Err(E::invalid_value(de::Unexpected::Unsigned(value), &"1-5")),
                }
            }
        }

        deserializer.deserialize_any(LogLevelVisitor)
    }
}

impl From<LogLevel> for tauri_plugin_log::LogLevel {
    fn from(level: LogLevel) -> Self {
        match level {
            LogLevel::Trace => tauri_plugin_log::LogLevel::Trace,
            LogLevel::Debug => tauri_plugin_log::LogLevel::Debug,
            LogLevel::Info => tauri_plugin_log::LogLevel::Info,
            LogLevel::Warn => tauri_plugin_log::LogLevel::Warn,
            LogLevel::Error => tauri_plugin_log::LogLevel::Error,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Type)]
pub struct ShortcutBinding {
    pub id: String,
    pub name: String,
    pub description: String,
    pub default_binding: String,
    pub current_binding: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Type)]
pub struct LLMPrompt {
    pub id: String,
    pub name: String,
    pub prompt: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Type)]
pub struct PostProcessProvider {
    pub id: String,
    pub label: String,
    pub base_url: String,
    #[serde(default)]
    pub allow_base_url_edit: bool,
    #[serde(default)]
    pub models_endpoint: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Type)]
#[serde(rename_all = "lowercase")]
pub enum OverlayPosition {
    None,
    Top,
    Bottom,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModelUnloadTimeout {
    #[default]
    Never,
    Immediately,
    Min2,
    Min5,
    Min10,
    Min15,
    Hour1,
    Sec5, // Debug mode only
}

/// A user-defined spoken macro: saying `phrase` inserts `replacement`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Type)]
pub struct VoiceCommand {
    pub phrase: String,
    pub replacement: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Type)]
#[serde(rename_all = "snake_case")]
pub enum PasteMethod {
    CtrlV,
    Direct,
    None,
    ShiftInsert,
    CtrlShiftV,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardHandling {
    #[default]
    DontModify,
    CopyToClipboard,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Type)]
#[serde(rename_all = "snake_case")]
pub enum RecordingRetentionPeriod {
    Never,
    PreserveLimit,
    Days3,
    Weeks2,
    Months3,
}

impl Default for PasteMethod {
    fn default() -> Self {
        // Default to CtrlV for macOS and Windows, Direct for Linux
        #[cfg(target_os = "linux")]
        return PasteMethod::Direct;
        #[cfg(not(target_os = "linux"))]
        return PasteMethod::CtrlV;
    }
}

impl ModelUnloadTimeout {
    pub fn to_minutes(self) -> Option<u64> {
        match self {
            ModelUnloadTimeout::Never => None,
            ModelUnloadTimeout::Immediately => Some(0), // Special case for immediate unloading
            ModelUnloadTimeout::Min2 => Some(2),
            ModelUnloadTimeout::Min5 => Some(5),
            ModelUnloadTimeout::Min10 => Some(10),
            ModelUnloadTimeout::Min15 => Some(15),
            ModelUnloadTimeout::Hour1 => Some(60),
            ModelUnloadTimeout::Sec5 => Some(0), // Special case for debug - handled separately
        }
    }

    pub fn to_seconds(self) -> Option<u64> {
        match self {
            ModelUnloadTimeout::Never => None,
            ModelUnloadTimeout::Immediately => Some(0), // Special case for immediate unloading
            ModelUnloadTimeout::Sec5 => Some(5),
            _ => self.to_minutes().map(|m| m * 60),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Type)]
#[serde(rename_all = "snake_case")]
pub enum SoundTheme {
    Marimba,
    Pop,
    Custom,
}

impl SoundTheme {
    fn as_str(&self) -> &'static str {
        match self {
            SoundTheme::Marimba => "marimba",
            SoundTheme::Pop => "pop",
            SoundTheme::Custom => "custom",
        }
    }

    pub fn to_start_path(self) -> String {
        format!("resources/{}_start.wav", self.as_str())
    }

    pub fn to_stop_path(self) -> String {
        format!("resources/{}_stop.wav", self.as_str())
    }
}

/* still handy for composing the initial JSON in the store ------------- */
#[derive(Serialize, Deserialize, Debug, Clone, Type)]
pub struct AppSettings {
    pub bindings: HashMap<String, ShortcutBinding>,
    pub push_to_talk: bool,
    pub audio_feedback: bool,
    #[serde(default = "default_audio_feedback_volume")]
    pub audio_feedback_volume: f32,
    #[serde(default = "default_sound_theme")]
    pub sound_theme: SoundTheme,
    #[serde(default = "default_start_hidden")]
    pub start_hidden: bool,
    #[serde(default = "default_autostart_enabled")]
    pub autostart_enabled: bool,
    #[serde(default = "default_update_checks_enabled")]
    pub update_checks_enabled: bool,
    #[serde(default = "default_model")]
    pub selected_model: String,
    #[serde(default = "default_always_on_microphone")]
    pub always_on_microphone: bool,
    #[serde(default)]
    pub selected_microphone: Option<String>,
    #[serde(default)]
    pub clamshell_microphone: Option<String>,
    #[serde(default)]
    pub selected_output_device: Option<String>,
    #[serde(default = "default_translate_to_english")]
    pub translate_to_english: bool,
    #[serde(default = "default_selected_language")]
    pub selected_language: String,
    #[serde(default = "default_overlay_position")]
    pub overlay_position: OverlayPosition,
    #[serde(default = "default_debug_mode")]
    pub debug_mode: bool,
    #[serde(default = "default_log_level")]
    pub log_level: LogLevel,
    #[serde(default)]
    pub custom_words: Vec<String>,
    #[serde(default)]
    pub model_unload_timeout: ModelUnloadTimeout,
    #[serde(default = "default_word_correction_threshold")]
    pub word_correction_threshold: f64,
    #[serde(default = "default_history_limit")]
    pub history_limit: usize,
    #[serde(default = "default_recording_retention_period")]
    pub recording_retention_period: RecordingRetentionPeriod,
    #[serde(default)]
    pub paste_method: PasteMethod,
    #[serde(default)]
    pub clipboard_handling: ClipboardHandling,
    #[serde(default = "default_post_process_enabled")]
    pub post_process_enabled: bool,
    #[serde(default = "default_post_process_provider_id")]
    pub post_process_provider_id: String,
    #[serde(default = "default_post_process_providers")]
    pub post_process_providers: Vec<PostProcessProvider>,
    #[serde(skip)]
    pub post_process_api_keys: HashMap<String, String>,
    #[serde(default = "default_post_process_models")]
    pub post_process_models: HashMap<String, String>,
    #[serde(default = "default_post_process_prompts")]
    pub post_process_prompts: Vec<LLMPrompt>,
    #[serde(default)]
    pub post_process_selected_prompt_id: Option<String>,
    #[serde(default)]
    pub mute_while_recording: bool,
    #[serde(default)]
    pub append_trailing_space: bool,
    #[serde(default = "default_app_language")]
    pub app_language: String,
    // Offline post-processing settings
    #[serde(default)]
    pub offline_post_process_enabled: bool,
    #[serde(default)]
    pub offline_llm_model: String,
    // Context-aware dictation settings
    #[serde(default = "default_context_awareness_enabled")]
    pub context_awareness_enabled: bool,
    #[serde(default)]
    pub style_selection: HashMap<String, String>,
    // Appearance settings
    #[serde(default = "default_theme_mode")]
    pub theme_mode: String,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    #[serde(default = "default_show_live_preview")]
    pub show_live_preview: bool,
    // Voice commands & macros
    #[serde(default = "default_voice_commands_enabled")]
    pub voice_commands_enabled: bool,
    #[serde(default)]
    pub voice_commands: Vec<VoiceCommand>,
    // Cloud transcription settings
    #[serde(default = "default_cloud_transcription_settings")]
    pub cloud_transcription: CloudTranscriptionSettings,
}

fn default_context_awareness_enabled() -> bool {
    true
}

fn default_theme_mode() -> String {
    "dark".to_string()
}

fn default_accent_color() -> String {
    "zinc".to_string()
}

fn default_show_live_preview() -> bool {
    true
}

fn default_voice_commands_enabled() -> bool {
    true
}

fn default_cloud_transcription_providers() -> Vec<CloudTranscriptionProvider> {
    vec![
        CloudTranscriptionProvider {
            id: CLOUD_PROVIDER_GROQ.to_string(),
            label: "Groq (Free)".to_string(),
            api_endpoint: "https://api.groq.com/openai/v1/audio/transcriptions".to_string(),
            allow_endpoint_edit: false,
        },
        CloudTranscriptionProvider {
            id: CLOUD_PROVIDER_DEEPGRAM.to_string(),
            label: "Deepgram".to_string(),
            api_endpoint: "https://api.deepgram.com/v1/listen".to_string(),
            allow_endpoint_edit: false,
        },
        CloudTranscriptionProvider {
            id: CLOUD_PROVIDER_CUSTOM_CLOUD.to_string(),
            label: "Custom / Self-Hosted".to_string(),
            api_endpoint: "http://localhost:8000/v1/audio/transcriptions".to_string(),
            allow_endpoint_edit: true,
        },
    ]
}

fn default_cloud_transcription_settings() -> CloudTranscriptionSettings {
    let providers = default_cloud_transcription_providers();
    let mut api_keys = HashMap::new();
    for provider in &providers {
        api_keys.insert(provider.id.clone(), String::new());
    }
    CloudTranscriptionSettings {
        enabled: false,
        provider_id: CLOUD_PROVIDER_GROQ.to_string(),
        providers,
        api_keys,
        selected_language: "auto".to_string(),
        translate_to_english: false,
    }
}

fn default_model() -> String {
    "".to_string()
}

fn default_always_on_microphone() -> bool {
    false
}

fn default_translate_to_english() -> bool {
    false
}

fn default_start_hidden() -> bool {
    false
}

fn default_autostart_enabled() -> bool {
    false
}

fn default_update_checks_enabled() -> bool {
    true
}

fn default_selected_language() -> String {
    "auto".to_string()
}

fn default_overlay_position() -> OverlayPosition {
    #[cfg(target_os = "linux")]
    return OverlayPosition::None;
    #[cfg(not(target_os = "linux"))]
    return OverlayPosition::Bottom;
}

fn default_debug_mode() -> bool {
    false
}

fn default_log_level() -> LogLevel {
    LogLevel::Debug
}

fn default_word_correction_threshold() -> f64 {
    0.18
}

fn default_history_limit() -> usize {
    5
}

fn default_recording_retention_period() -> RecordingRetentionPeriod {
    RecordingRetentionPeriod::PreserveLimit
}

fn default_audio_feedback_volume() -> f32 {
    1.0
}

fn default_sound_theme() -> SoundTheme {
    SoundTheme::Marimba
}

fn default_post_process_enabled() -> bool {
    false
}

fn default_app_language() -> String {
    tauri_plugin_os::locale()
        .and_then(|l| l.split(['-', '_']).next().map(String::from))
        .unwrap_or_else(|| "en".to_string())
}

fn default_post_process_provider_id() -> String {
    "openai".to_string()
}

fn default_post_process_providers() -> Vec<PostProcessProvider> {
    let mut providers = vec![
        PostProcessProvider {
            id: "openai".to_string(),
            label: "OpenAI".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".to_string()),
        },
        PostProcessProvider {
            id: "openrouter".to_string(),
            label: "OpenRouter".to_string(),
            base_url: "https://openrouter.ai/api/v1".to_string(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".to_string()),
        },
        PostProcessProvider {
            id: "anthropic".to_string(),
            label: "Anthropic".to_string(),
            base_url: "https://api.anthropic.com/v1".to_string(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".to_string()),
        },
        PostProcessProvider {
            id: "groq".to_string(),
            label: "Groq".to_string(),
            base_url: "https://api.groq.com/openai/v1".to_string(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".to_string()),
        },
        PostProcessProvider {
            id: "cerebras".to_string(),
            label: "Cerebras".to_string(),
            base_url: "https://api.cerebras.ai/v1".to_string(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".to_string()),
        },
    ];

    // Note: We always include Apple Intelligence on macOS ARM64 without checking availability
    // at startup. The availability check is deferred to when the user actually tries to use it
    // (in actions.rs). This prevents crashes on macOS 26.x beta where accessing
    // SystemLanguageModel.default during early app initialization causes SIGABRT.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        providers.push(PostProcessProvider {
            id: APPLE_INTELLIGENCE_PROVIDER_ID.to_string(),
            label: "Apple Intelligence".to_string(),
            base_url: "apple-intelligence://local".to_string(),
            allow_base_url_edit: false,
            models_endpoint: None,
        });
    }

    // Custom provider always comes last
    providers.push(PostProcessProvider {
        id: "custom".to_string(),
        label: "Custom".to_string(),
        base_url: "http://localhost:11434/v1".to_string(),
        allow_base_url_edit: true,
        models_endpoint: Some("/models".to_string()),
    });

    providers
}

fn default_post_process_api_keys() -> HashMap<String, String> {
    let mut map = HashMap::new();
    for provider in default_post_process_providers() {
        map.insert(provider.id, String::new());
    }
    map
}

fn default_model_for_provider(provider_id: &str) -> String {
    if provider_id == APPLE_INTELLIGENCE_PROVIDER_ID {
        return APPLE_INTELLIGENCE_DEFAULT_MODEL_ID.to_string();
    }
    String::new()
}

fn default_post_process_models() -> HashMap<String, String> {
    let mut map = HashMap::new();
    for provider in default_post_process_providers() {
        map.insert(
            provider.id.clone(),
            default_model_for_provider(&provider.id),
        );
    }
    map
}

fn default_post_process_prompts() -> Vec<LLMPrompt> {
    vec![LLMPrompt {
        id: "default_improve_transcriptions".to_string(),
        name: "Improve Transcriptions".to_string(),
        prompt: "Clean this transcript:\n1. Fix spelling, capitalization, and punctuation errors\n2. Convert number words to digits (twenty-five → 25, ten percent → 10%, five dollars → $5)\n3. Replace spoken punctuation with symbols (period → ., comma → ,, question mark → ?)\n4. Remove filler words (um, uh, like as filler)\n5. Keep the language in the original version (if it was french, keep it in french for example)\n\nPreserve exact meaning and word order. Do not paraphrase or reorder content.\n\nReturn only the cleaned transcript.\n\nTranscript:\n${output}".to_string(),
    }]
}

fn ensure_post_process_defaults(settings: &mut AppSettings) -> bool {
    let mut changed = false;
    for provider in default_post_process_providers() {
        if settings
            .post_process_providers
            .iter()
            .all(|existing| existing.id != provider.id)
        {
            settings.post_process_providers.push(provider.clone());
            changed = true;
        }

        if !settings.post_process_api_keys.contains_key(&provider.id) {
            settings
                .post_process_api_keys
                .insert(provider.id.clone(), String::new());
            changed = true;
        }

        let default_model = default_model_for_provider(&provider.id);
        match settings.post_process_models.get_mut(&provider.id) {
            Some(existing) => {
                if existing.is_empty() && !default_model.is_empty() {
                    *existing = default_model.clone();
                    changed = true;
                }
            }
            None => {
                settings
                    .post_process_models
                    .insert(provider.id.clone(), default_model);
                changed = true;
            }
        }
    }

    changed
}

pub const SETTINGS_STORE_PATH: &str = "settings_store.json";

pub fn get_default_settings() -> AppSettings {
    #[cfg(target_os = "windows")]
    let default_shortcut = "alt";
    #[cfg(target_os = "macos")]
    let default_shortcut = "option+space";
    #[cfg(target_os = "linux")]
    let default_shortcut = "ctrl+space";
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    let default_shortcut = "alt+space";

    let mut bindings = HashMap::new();
    bindings.insert(
        "transcribe".to_string(),
        ShortcutBinding {
            id: "transcribe".to_string(),
            name: "Transcribe".to_string(),
            description: "Converts your speech into text.".to_string(),
            default_binding: default_shortcut.to_string(),
            current_binding: default_shortcut.to_string(),
        },
    );
    bindings.insert(
        "cancel".to_string(),
        ShortcutBinding {
            id: "cancel".to_string(),
            name: "Cancel".to_string(),
            description: "Cancels the current recording.".to_string(),
            default_binding: "escape".to_string(),
            current_binding: "escape".to_string(),
        },
    );
    #[cfg(target_os = "macos")]
    let command_mode_shortcut = "cmd+shift+e";
    #[cfg(not(target_os = "macos"))]
    let command_mode_shortcut = "ctrl+shift+e";
    bindings.insert(
        "command_mode".to_string(),
        ShortcutBinding {
            id: "command_mode".to_string(),
            name: "Command Mode".to_string(),
            description: "Rewrites the selected text with your voice instructions.".to_string(),
            default_binding: command_mode_shortcut.to_string(),
            current_binding: command_mode_shortcut.to_string(),
        },
    );

    AppSettings {
        bindings,
        push_to_talk: true,
        audio_feedback: false,
        audio_feedback_volume: default_audio_feedback_volume(),
        sound_theme: default_sound_theme(),
        start_hidden: default_start_hidden(),
        autostart_enabled: default_autostart_enabled(),
        update_checks_enabled: default_update_checks_enabled(),
        selected_model: "".to_string(),
        always_on_microphone: false,
        selected_microphone: None,
        clamshell_microphone: None,
        selected_output_device: None,
        translate_to_english: false,
        selected_language: "auto".to_string(),
        overlay_position: default_overlay_position(),
        debug_mode: false,
        log_level: default_log_level(),
        custom_words: Vec::new(),
        model_unload_timeout: ModelUnloadTimeout::Never,
        word_correction_threshold: default_word_correction_threshold(),
        history_limit: default_history_limit(),
        recording_retention_period: default_recording_retention_period(),
        paste_method: PasteMethod::default(),
        clipboard_handling: ClipboardHandling::default(),
        post_process_enabled: default_post_process_enabled(),
        post_process_provider_id: default_post_process_provider_id(),
        post_process_providers: default_post_process_providers(),
        post_process_api_keys: default_post_process_api_keys(),
        post_process_models: default_post_process_models(),
        post_process_prompts: default_post_process_prompts(),
        post_process_selected_prompt_id: None,
        mute_while_recording: false,
        append_trailing_space: false,
        app_language: default_app_language(),
        offline_post_process_enabled: false,
        offline_llm_model: String::new(),
        context_awareness_enabled: default_context_awareness_enabled(),
        style_selection: HashMap::new(),
        theme_mode: default_theme_mode(),
        accent_color: default_accent_color(),
        show_live_preview: default_show_live_preview(),
        voice_commands_enabled: default_voice_commands_enabled(),
        voice_commands: Vec::new(),
        cloud_transcription: default_cloud_transcription_settings(),
    }
}

impl AppSettings {
    pub fn active_post_process_provider(&self) -> Option<&PostProcessProvider> {
        self.post_process_providers
            .iter()
            .find(|provider| provider.id == self.post_process_provider_id)
    }

    pub fn post_process_provider(&self, provider_id: &str) -> Option<&PostProcessProvider> {
        self.post_process_providers
            .iter()
            .find(|provider| provider.id == provider_id)
    }

    pub fn post_process_provider_mut(
        &mut self,
        provider_id: &str,
    ) -> Option<&mut PostProcessProvider> {
        self.post_process_providers
            .iter_mut()
            .find(|provider| provider.id == provider_id)
    }
}

/// Adds any default shortcut binding the stored settings do not have yet (a
/// settings file written before that binding existed). Bindings the user
/// already has, including customised ones, are left untouched. Returns
/// whether anything was added, so the caller knows to persist.
fn merge_default_bindings(
    settings: &mut AppSettings,
    defaults: HashMap<String, ShortcutBinding>,
) -> bool {
    let mut updated = false;
    // Written as an `entry` match rather than `contains_key` + `insert`
    // (clippy::map_entry) so the lookup happens once. `entry.key()` is used
    // for the log line so the key is not moved before it is read.
    for (key, value) in defaults {
        if let Entry::Vacant(entry) = settings.bindings.entry(key) {
            debug!("Adding missing binding: {}", entry.key());
            entry.insert(value);
            updated = true;
        }
    }
    updated
}

fn persist_settings_value(store: &tauri_plugin_store::Store<tauri::Wry>, settings: &AppSettings) {
    match serde_json::to_value(settings) {
        Ok(value) => store.set("settings", value),
        Err(e) => log::error!("Failed to serialize settings: {}", e),
    }
}

/// Restricts the persisted settings file to owner read/write (`0600`) on Unix.
#[cfg(unix)]
fn restrict_settings_file_permissions(app: &AppHandle) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(app_data) = app.path().app_data_dir() {
        let store_path = app_data.join(SETTINGS_STORE_PATH);
        if store_path.exists() {
            let _ = std::fs::set_permissions(&store_path, std::fs::Permissions::from_mode(0o600));
        }
    }
}

pub fn load_or_create_app_settings(app: &AppHandle) -> AppSettings {
    let store = match app.store(SETTINGS_STORE_PATH) {
        Ok(store) => store,
        Err(e) => {
            log::error!("Failed to initialize settings store: {e}; using defaults");
            let mut defaults = get_default_settings();
            load_api_keys_from_keychain(&mut defaults);
            return defaults;
        }
    };

    let mut settings = if let Some(settings_value) = store.get("settings") {
        // Parse the entire settings object
        match serde_json::from_value::<AppSettings>(settings_value) {
            Ok(mut settings) => {
                debug!("Found existing settings: {:?}", settings);
                let default_settings = get_default_settings();

                if merge_default_bindings(&mut settings, default_settings.bindings) {
                    debug!("Settings updated with new bindings");
                    persist_settings_value(&store, &settings);
                }

                // Load API keys from keychain
                load_api_keys_from_keychain(&mut settings);

                settings
            }
            Err(e) => {
                warn!("Failed to parse settings: {}", e);
                // Fall back to default settings if parsing fails
                let default_settings = get_default_settings();
                persist_settings_value(&store, &default_settings);
                default_settings
            }
        }
    } else {
        let default_settings = get_default_settings();
        persist_settings_value(&store, &default_settings);
        default_settings
    };

    if ensure_post_process_defaults(&mut settings) {
        persist_settings_value(&store, &settings);
    }

    #[cfg(unix)]
    restrict_settings_file_permissions(app);

    settings
}

pub fn get_settings(app: &AppHandle) -> AppSettings {
    let store = match app.store(SETTINGS_STORE_PATH) {
        Ok(store) => store,
        Err(e) => {
            log::error!("Failed to initialize settings store: {e}; using defaults");
            let mut defaults = get_default_settings();
            load_api_keys_from_keychain(&mut defaults);
            return defaults;
        }
    };

    let mut settings = if let Some(settings_value) = store.get("settings") {
        serde_json::from_value::<AppSettings>(settings_value).unwrap_or_else(|_| {
            let default_settings = get_default_settings();
            persist_settings_value(&store, &default_settings);
            default_settings
        })
    } else {
        let default_settings = get_default_settings();
        persist_settings_value(&store, &default_settings);
        default_settings
    };

    if ensure_post_process_defaults(&mut settings) {
        persist_settings_value(&store, &settings);
    }

    // Load API keys from keychain
    load_api_keys_from_keychain(&mut settings);

    settings
}

pub fn write_settings(app: &AppHandle, mut settings: AppSettings) {
    let store = match app.store(SETTINGS_STORE_PATH) {
        Ok(store) => store,
        Err(e) => {
            let msg = format!("Failed to open settings store: {e}");
            log::error!("{msg}");
            let _ = app.emit("settings-persist-error", msg);
            return;
        }
    };

    // Save API keys to keychain before removing them from the settings object.
    if let Err(e) = save_api_keys_to_keychain(&settings) {
        log::error!("Failed to persist API keys to the OS keychain: {e}");
        if let Err(emit_err) = app.emit("settings-persist-error", e.clone()) {
            log::error!("Failed to emit settings-persist-error: {emit_err}");
        }
    }

    // Clear API keys from memory after saving to keychain
    for api_key in settings.cloud_transcription.api_keys.values_mut() {
        api_key.clear();
    }
    for api_key in settings.post_process_api_keys.values_mut() {
        api_key.clear();
    }

    persist_settings_value(&store, &settings);
    let _ = store.save();
    #[cfg(unix)]
    restrict_settings_file_permissions(app);
}

/// Load API keys from the OS keychain into settings
fn load_api_keys_from_keychain(settings: &mut AppSettings) {
    let keychain = Keychain::new();

    for provider in &settings.post_process_providers {
        let account = format!("api_key_{}", provider.id);
        match keychain.get_password(&account) {
            Ok(Some(api_key)) => {
                settings
                    .post_process_api_keys
                    .insert(provider.id.clone(), api_key);
            }
            Ok(None) => {
                // No API key stored for this provider
                settings
                    .post_process_api_keys
                    .insert(provider.id.clone(), String::new());
            }
            Err(e) => {
                warn!("Failed to load API key for provider {}: {}", provider.id, e);
                settings
                    .post_process_api_keys
                    .insert(provider.id.clone(), String::new());
            }
        }
    }

    // Load cloud transcription API keys
    for provider in &settings.cloud_transcription.providers {
        let account = format!("cloud_api_key_{}", provider.id);
        match keychain.get_password(&account) {
            Ok(Some(api_key)) => {
                settings
                    .cloud_transcription
                    .api_keys
                    .insert(provider.id.clone(), api_key);
            }
            Ok(None) => {
                settings
                    .cloud_transcription
                    .api_keys
                    .insert(provider.id.clone(), String::new());
            }
            Err(e) => {
                warn!(
                    "Failed to load cloud API key for provider {}: {}",
                    provider.id, e
                );
                settings
                    .cloud_transcription
                    .api_keys
                    .insert(provider.id.clone(), String::new());
            }
        }
    }
}

/// Save API keys from settings to the OS keychain.
///
/// Returns an error describing every key that could not be persisted. Callers
/// must surface this: a silently dropped key is unrecoverable, because keys are
/// `#[serde(skip)]` and are rebuilt from the keychain on every load.
fn save_api_keys_to_keychain(settings: &AppSettings) -> Result<(), String> {
    let keychain = Keychain::new();
    let mut failures: Vec<String> = Vec::new();

    for (provider_id, api_key) in &settings.post_process_api_keys {
        if !api_key.is_empty() {
            let account = format!("api_key_{}", provider_id);
            if let Err(e) = keychain.set_password(&account, api_key) {
                failures.push(format!("post-processing key for '{provider_id}': {e}"));
            }
        }
    }

    // Save cloud transcription API keys
    for (provider_id, api_key) in &settings.cloud_transcription.api_keys {
        if !api_key.is_empty() {
            let account = format!("cloud_api_key_{}", provider_id);
            if let Err(e) = keychain.set_password(&account, api_key) {
                failures.push(format!("cloud key for '{provider_id}': {e}"));
            }
        }
    }

    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "could not save {} key(s) to the system keychain: {}",
            failures.len(),
            failures.join("; ")
        ))
    }
}

pub fn get_bindings(app: &AppHandle) -> HashMap<String, ShortcutBinding> {
    let settings = get_settings(app);

    settings.bindings
}

pub fn get_stored_binding(app: &AppHandle, id: &str) -> ShortcutBinding {
    let bindings = get_bindings(app);

    match bindings.get(id) {
        Some(binding) => binding.clone(),
        None => {
            // Previously `.unwrap()`, which aborted the process on a missing
            // binding (the release profile sets `panic = "abort"`).
            warn!("No stored binding for '{id}'; falling back to the default");
            get_default_settings()
                .bindings
                .get(id)
                .cloned()
                .unwrap_or_else(|| ShortcutBinding {
                    id: id.to_string(),
                    name: id.to_string(),
                    description: String::new(),
                    default_binding: String::new(),
                    current_binding: String::new(),
                })
        }
    }
}

pub fn get_history_limit(app: &AppHandle) -> usize {
    let settings = get_settings(app);
    settings.history_limit
}

pub fn get_recording_retention_period(app: &AppHandle) -> RecordingRetentionPeriod {
    let settings = get_settings(app);
    settings.recording_retention_period
}

#[cfg(test)]
mod appearance_tests {
    use super::*;

    #[test]
    fn appearance_defaults_match_previous_behavior() {
        let settings = get_default_settings();
        assert_eq!(settings.theme_mode, "dark");
        assert_eq!(settings.accent_color, "zinc");
        assert!(settings.show_live_preview);
        assert!(settings.context_awareness_enabled);
    }

    #[test]
    fn appearance_settings_deserialize_from_legacy_file() {
        // Simulate a settings file written before the appearance keys existed.
        let defaults = get_default_settings();
        let mut value = serde_json::to_value(&defaults).unwrap();
        let obj = value.as_object_mut().unwrap();
        obj.remove("theme_mode");
        obj.remove("accent_color");
        obj.remove("show_live_preview");

        let parsed: AppSettings = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.theme_mode, "dark");
        assert_eq!(parsed.accent_color, "zinc");
        assert!(parsed.show_live_preview);
    }
}

#[cfg(test)]
mod voice_commands_tests {
    use super::*;

    #[test]
    fn voice_commands_defaults_match_previous_behavior() {
        let settings = get_default_settings();
        assert!(settings.voice_commands_enabled);
        assert!(settings.voice_commands.is_empty());
    }

    #[test]
    fn voice_commands_deserialize_from_legacy_file() {
        // Simulate a settings file written before the voice command keys
        // existed; serde defaults must fill them in.
        let defaults = get_default_settings();
        let mut value = serde_json::to_value(&defaults).unwrap();
        let obj = value.as_object_mut().unwrap();
        obj.remove("voice_commands_enabled");
        obj.remove("voice_commands");

        let parsed: AppSettings = serde_json::from_value(value).unwrap();
        assert!(parsed.voice_commands_enabled);
        assert!(parsed.voice_commands.is_empty());
    }
}

/// Settings migration: a settings file written by any earlier release must
/// load without losing the user's choices, and the backfills that run on
/// every launch must be idempotent so the store is not rewritten each time.
#[cfg(test)]
mod migration_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_numeric_log_level_is_migrated() -> Result<(), serde_json::Error> {
        let legacy = [
            (1, LogLevel::Trace),
            (2, LogLevel::Debug),
            (3, LogLevel::Info),
            (4, LogLevel::Warn),
            (5, LogLevel::Error),
        ];
        for (stored, expected) in legacy {
            assert_eq!(serde_json::from_value::<LogLevel>(json!(stored))?, expected);
        }
        Ok(())
    }

    #[test]
    fn string_log_level_is_case_insensitive() -> Result<(), serde_json::Error> {
        assert_eq!(
            serde_json::from_value::<LogLevel>(json!("WARN"))?,
            LogLevel::Warn
        );
        assert_eq!(
            serde_json::from_value::<LogLevel>(json!("error"))?,
            LogLevel::Error
        );
        Ok(())
    }

    #[test]
    fn invalid_log_level_is_rejected() {
        for stored in [json!(0), json!(6), json!(-1), json!("verbose")] {
            assert!(
                serde_json::from_value::<LogLevel>(stored.clone()).is_err(),
                "{stored} must not parse"
            );
        }
    }

    #[test]
    fn oldest_settings_shape_fills_missing_keys_with_defaults() -> Result<(), serde_json::Error> {
        // Only the fields that have no serde default, plus a numeric log level
        // as written before the string form existed.
        let defaults = get_default_settings();
        let stored = json!({
            "bindings": defaults.bindings,
            "push_to_talk": false,
            "audio_feedback": true,
            "log_level": 4,
        });

        let parsed: AppSettings = serde_json::from_value(stored)?;

        assert!(!parsed.push_to_talk);
        assert!(parsed.audio_feedback);
        assert_eq!(parsed.log_level, LogLevel::Warn);
        assert_eq!(parsed.history_limit, default_history_limit());
        assert_eq!(parsed.selected_language, "auto");
        assert_eq!(parsed.theme_mode, default_theme_mode());
        assert!(parsed.custom_words.is_empty());
        assert_eq!(
            parsed.post_process_providers.len(),
            default_post_process_providers().len()
        );
        Ok(())
    }

    #[test]
    fn keys_from_a_newer_version_are_ignored() -> Result<(), serde_json::Error> {
        // Downgrading must not reset settings: unknown keys are tolerated.
        let mut stored = serde_json::to_value(get_default_settings())?;
        if let Some(obj) = stored.as_object_mut() {
            obj.insert("setting_from_the_future".to_string(), json!(true));
            obj.insert("history_limit".to_string(), json!(42));
        }

        let parsed: AppSettings = serde_json::from_value(stored)?;

        assert_eq!(parsed.history_limit, 42);
        Ok(())
    }

    #[test]
    fn missing_default_bindings_are_added_and_custom_ones_kept() {
        let defaults = get_default_settings().bindings;
        let mut settings = get_default_settings();
        settings.bindings.remove("command_mode");
        if let Some(transcribe) = settings.bindings.get_mut("transcribe") {
            transcribe.current_binding = "ctrl+alt+t".to_string();
        }

        assert!(merge_default_bindings(&mut settings, defaults.clone()));

        assert!(settings.bindings.contains_key("command_mode"));
        assert_eq!(
            settings
                .bindings
                .get("transcribe")
                .map(|b| b.current_binding.as_str()),
            Some("ctrl+alt+t")
        );
        // A second launch has nothing to add, so nothing is persisted.
        assert!(!merge_default_bindings(&mut settings, defaults));
    }

    #[test]
    fn fresh_defaults_need_no_post_process_backfill() {
        let mut settings = get_default_settings();
        assert!(!ensure_post_process_defaults(&mut settings));
    }

    #[test]
    fn post_process_provider_added_in_a_later_release_is_backfilled_once() {
        let mut settings = get_default_settings();
        let Some(removed) = settings.post_process_providers.pop() else {
            panic!("there must be at least one default post-process provider");
        };
        settings.post_process_api_keys.remove(&removed.id);
        settings.post_process_models.remove(&removed.id);

        assert!(ensure_post_process_defaults(&mut settings));

        assert!(settings
            .post_process_providers
            .iter()
            .any(|p| p.id == removed.id));
        assert_eq!(
            settings
                .post_process_api_keys
                .get(&removed.id)
                .map(String::as_str),
            Some("")
        );
        assert_eq!(
            settings.post_process_models.get(&removed.id),
            Some(&default_model_for_provider(&removed.id))
        );
        assert!(!ensure_post_process_defaults(&mut settings));
    }

    #[test]
    fn user_chosen_post_process_models_are_kept() {
        let mut settings = get_default_settings();
        for model in settings.post_process_models.values_mut() {
            *model = "my-model".to_string();
        }

        assert!(!ensure_post_process_defaults(&mut settings));

        assert!(settings
            .post_process_models
            .values()
            .all(|m| m == "my-model"));
    }
}
