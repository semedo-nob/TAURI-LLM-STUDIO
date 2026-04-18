use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use similar::TextDiff;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;

const APP_CONFIG_DIR: &str = "llm-workspace-assistant";

// Try to detect Python from environment, with fallbacks
fn get_default_python_path() -> String {
    // First check NELSON_AI_PYTHON env var
    if let Ok(path) = std::env::var("NELSON_AI_PYTHON") {
        if Path::new(&path).exists() {
            return path;
        }
    }
    // Then check common paths
    for path in &[
        "/usr/bin/python3",
        "/usr/local/bin/python3",
        "/opt/homebrew/bin/python3",
        "/home/nelson/anaconda3/bin/python3",
    ] {
        if Path::new(path).exists() {
            return path.to_string();
        }
    }
    // Default fallback
    "/usr/bin/python3".to_string()
}

fn get_default_model_path() -> String {
    std::env::var("NELSON_AI_MODEL")
        .unwrap_or_else(|_| "/home/nelson/models/gemma-2b-it-q4.gguf".to_string())
}

fn get_default_assistant_script() -> String {
    std::env::var("NELSON_AI_ASSISTANT")
        .unwrap_or_else(|_| "/home/nelson/ai-assistant/assistant.py".to_string())
}

struct WorkerBridge {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stdout: Option<BufReader<ChildStdout>>,
}

impl WorkerBridge {
    fn new() -> Self {
        Self {
            child: None,
            stdin: None,
            stdout: None,
        }
    }

    fn ensure_started(&mut self) -> Result<(), String> {
        if self.is_running() && self.stdin.is_some() && self.stdout.is_some() {
            return Ok(());
        }

        self.stop()?;

        let config = ensure_config()?;
        let python_path = config.runtime.python_path.clone();
        let model_path = config.runtime.model_path.clone();
        let assistant_script = config.runtime.assistant_script.clone();

        if !Path::new(&python_path).exists() {
            return Err(format!("Python interpreter not found at {}", python_path));
        }

        if !Path::new(&model_path).exists() {
            return Err(format!("Model file not found at {}", model_path));
        }

        if !Path::new(&assistant_script).exists() {
            return Err(format!("Assistant script not found at {}", assistant_script));
        }

        let mut child = Command::new(&python_path)
            .arg(&assistant_script)
            .arg("--bridge")
            .arg("--model")
            .arg(&model_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("Failed to start assistant process: {}", error))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed to open assistant stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to open assistant stdout".to_string())?;

        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|error| format!("Failed to read assistant startup message: {}", error))?;

        let ready: WorkerReady = serde_json::from_str(line.trim())
            .map_err(|error| format!("Invalid assistant startup payload: {}", error))?;

        if !ready.ready {
            return Err(ready.detail);
        }

        self.child = Some(child);
        self.stdin = Some(stdin);
        self.stdout = Some(reader);
        Ok(())
    }

    fn ask(&mut self, prompt: &str) -> Result<String, String> {
        self.ensure_started()?;

        let config = ensure_config()?;
        let payload = json!({
            "command": "ask",
            "prompt": prompt,
            "max_tokens": config.llm.max_tokens
        });

        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| "Assistant stdin unavailable".to_string())?;
        writeln!(stdin, "{payload}")
            .map_err(|error| format!("Failed to write assistant request: {}", error))?;
        stdin
            .flush()
            .map_err(|error| format!("Failed to flush assistant request: {}", error))?;

        let stdout = self
            .stdout
            .as_mut()
            .ok_or_else(|| "Assistant stdout unavailable".to_string())?;
        let mut line = String::new();
        stdout
            .read_line(&mut line)
            .map_err(|error| format!("Failed to read assistant response: {}", error))?;

        if line.trim().is_empty() {
            return Err("Assistant exited without returning a response".to_string());
        }

        let response: WorkerResponse = serde_json::from_str(line.trim())
            .map_err(|error| format!("Invalid assistant response: {}", error))?;

        if response.ok {
            Ok(response.content.unwrap_or_default())
        } else {
            Err(response
                .error
                .unwrap_or_else(|| "Unknown assistant error".to_string()))
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        if let Some(mut child) = self.child.take() {
            if child
                .try_wait()
                .map_err(|error| format!("Failed to inspect assistant process: {}", error))?
                .is_none()
            {
                child
                    .kill()
                    .map_err(|error| format!("Failed to stop assistant process: {}", error))?;
            }
            let _ = child.wait();
        }

        self.stdin = None;
        self.stdout = None;
        Ok(())
    }

    fn restart(&mut self) -> Result<(), String> {
        self.stop()?;
        self.ensure_started()
    }

    fn is_running(&mut self) -> bool {
        self.child
            .as_mut()
            .map(|child| child.try_wait().ok().flatten().is_none())
            .unwrap_or(false)
    }
}

impl Default for WorkerBridge {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Default)]
struct AppState {
    worker: Arc<Mutex<WorkerBridge>>,
    pending_writes: Arc<Mutex<HashMap<String, PendingWrite>>>,
    rag_cache: Arc<Mutex<HashMap<String, Vec<RagChunk>>>>,
}

#[derive(Clone)]
#[allow(dead_code)] // Used by frontend and for audit trails
struct PendingWrite {
    id: String,
    workspace: String,
    display_path: String,
    resolved_path: PathBuf,
    original_content: String,
    new_content: String,
    diff_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RagChunk {
    id: String,
    workspace: String,
    path: String,
    chunk_index: usize,
    content: String,
    terms: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct RagQueryResult {
    path: String,
    chunk_index: usize,
    score: usize,
    content: String,
}

#[derive(Debug, Clone, Serialize)]
struct RagQueryResponse {
    query: String,
    results: Vec<RagQueryResult>,
}

#[derive(Debug, Clone, Serialize)]
struct RagIndexResponse {
    workspace: String,
    file_count: usize,
    chunk_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RuntimeConfig {
    python_path: String,
    model_path: String,
    assistant_script: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LlmConfig {
    provider: String,
    api_endpoint: String,
    model: String,
    api_key: String,
    max_tokens: usize,
    temperature: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppConfig {
    llm: LlmConfig,
    runtime: RuntimeConfig,
    auto_approve: bool,
    recent_projects: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct ModelOption {
    id: String,
    provider: String,
    label: String,
    description: String,
    active: bool,
}

#[derive(Debug, Clone, Serialize)]
struct ModelListResponse {
    current_provider: String,
    current_model: String,
    options: Vec<ModelOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SwitchModelRequest {
    provider: String,
    model: String,
    api_endpoint: Option<String>,
    api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RollbackRequest {
    id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RollbackResponse {
    success: bool,
    detail: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            llm: LlmConfig {
                provider: "ollama".to_string(),
                api_endpoint: "http://localhost:11434".to_string(),
                model: "llama3.2:3b".to_string(),
                api_key: String::new(),
                max_tokens: 2048,
                temperature: 0.7,
            },
            runtime: RuntimeConfig {
                python_path: get_default_python_path(),
                model_path: get_default_model_path(),
                assistant_script: get_default_assistant_script(),
            },
            auto_approve: false,
            recent_projects: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TaskLogEntry {
    id: String,
    timestamp: String,
    action_type: String,
    description: String,
    before_state: String,
    after_state: String,
    rollback_instructions: String,
}

#[derive(Serialize)]
struct HealthStatus {
    ready: bool,
    worker_running: bool,
    python_path: String,
    model_path: String,
    assistant_script: String,
    detail: String,
}

#[derive(Serialize)]
struct AskResponse {
    content: String,
}

#[derive(Serialize)]
struct WorkerActionResponse {
    success: bool,
    detail: String,
}

#[derive(Serialize)]
struct WorkspaceFileEntry {
    path: String,
    kind: String,
}

#[derive(Serialize)]
struct WorkspaceFileContent {
    path: String,
    content: String,
}

#[derive(Serialize)]
struct WorkspaceDirectorySelection {
    path: Option<String>,
}

#[derive(Serialize)]
struct WorkspaceMutationResponse {
    path: String,
    detail: String,
}

#[derive(Serialize)]
struct WritePreviewResponse {
    pending_id: String,
    path: String,
    diff_preview: String,
    has_changes: bool,
}

#[derive(Serialize)]
struct WriteConfirmResponse {
    approved: bool,
    path: String,
    detail: String,
}

#[derive(Serialize)]
struct CommandValidation {
    allowed: bool,
    reason: String,
}

#[derive(Serialize)]
struct RecentProjectsResponse {
    projects: Vec<String>,
}

#[derive(Deserialize)]
struct WorkerReady {
    ready: bool,
    detail: String,
}

#[derive(Deserialize)]
struct WorkerResponse {
    ok: bool,
    content: Option<String>,
    error: Option<String>,
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn hash_content(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn timestamp_string() -> String {
    now_millis().to_string()
}

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")))
        .to_path_buf()
}

fn log_dir_path() -> PathBuf {
    project_root().join(".tauri_agent_logs")
}

fn log_file_path() -> PathBuf {
    log_dir_path().join("actions.jsonl")
}

fn backup_dir_path() -> PathBuf {
    log_dir_path().join("backups")
}

fn rag_dir_path() -> PathBuf {
    log_dir_path().join("rag")
}

fn ensure_log_store() -> Result<(), String> {
    fs::create_dir_all(log_dir_path())
        .map_err(|error| format!("Failed to create task log directory: {}", error))?;
    fs::create_dir_all(backup_dir_path())
        .map_err(|error| format!("Failed to create backup directory: {}", error))?;
    fs::create_dir_all(rag_dir_path())
        .map_err(|error| format!("Failed to create RAG directory: {}", error))?;
    Ok(())
}

fn log_action(
    action_type: &str,
    description: &str,
    before_state: &str,
    after_state: &str,
    rollback_instructions: &str,
) -> Result<TaskLogEntry, String> {
    ensure_log_store()?;

    let entry = TaskLogEntry {
        id: format!("log-{}", now_millis()),
        timestamp: timestamp_string(),
        action_type: action_type.to_string(),
        description: description.to_string(),
        before_state: before_state.to_string(),
        after_state: after_state.to_string(),
        rollback_instructions: rollback_instructions.to_string(),
    };

    let mut handle = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_file_path())
        .map_err(|error| format!("Failed to open task log file: {}", error))?;
    writeln!(
        handle,
        "{}",
        serde_json::to_string(&entry).map_err(|error| error.to_string())?
    )
    .map_err(|error| format!("Failed to write task log entry: {}", error))?;

    Ok(entry)
}

fn read_task_logs() -> Result<Vec<TaskLogEntry>, String> {
    ensure_log_store()?;
    let path = log_file_path();
    if !path.exists() {
        return Ok(Vec::new());
    }

    let file = fs::File::open(&path).map_err(|error| error.to_string())?;
    let reader = BufReader::new(file);
    let mut entries = Vec::new();

    for line in reader.lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let entry: TaskLogEntry =
            serde_json::from_str(&line).map_err(|error| format!("Invalid log entry: {}", error))?;
        entries.push(entry);
    }

    entries.reverse();
    Ok(entries)
}

fn config_dir_path() -> Result<PathBuf, String> {
    dirs::config_dir()
        .map(|dir| dir.join(APP_CONFIG_DIR))
        .ok_or_else(|| "Unable to determine platform config directory".to_string())
}

fn config_file_path() -> Result<PathBuf, String> {
    Ok(config_dir_path()?.join("config.toml"))
}

fn ensure_config() -> Result<AppConfig, String> {
    let config_dir = config_dir_path()?;
    fs::create_dir_all(&config_dir)
        .map_err(|error| format!("Failed to create config directory: {}", error))?;
    let config_path = config_file_path()?;

    if !config_path.exists() {
        let default = AppConfig::default();
        let content = toml::to_string_pretty(&default).map_err(|error| error.to_string())?;
        fs::write(&config_path, content)
            .map_err(|error| format!("Failed to create default config: {}", error))?;
        let _ = log_action(
            "config_change",
            "Created default application config",
            "Config file did not exist",
            &format!("Created {}", config_path.display()),
            &format!("Delete {}", config_path.display()),
        );
        return Ok(default);
    }

    let raw = fs::read_to_string(&config_path)
        .map_err(|error| format!("Failed to read config file: {}", error))?;
    toml::from_str(&raw).map_err(|error| format!("Invalid config file: {}", error))
}

fn write_config(config: &AppConfig, description: &str) -> Result<(), String> {
    let path = config_file_path()?;
    let before = if path.exists() {
        fs::read_to_string(&path).unwrap_or_default()
    } else {
        String::new()
    };
    let after = toml::to_string_pretty(config).map_err(|error| error.to_string())?;
    fs::write(&path, &after).map_err(|error| format!("Failed to write config file: {}", error))?;
    log_action(
        "config_change",
        description,
        &format!("Previous config bytes: {}", before.len()),
        &format!("New config bytes: {}", after.len()),
        &format!("Restore previous contents of {}", path.display()),
    )?;
    Ok(())
}

trait LlmProvider {
    fn provider_id(&self) -> &'static str;
    #[allow(dead_code)] // Used for future UI enhancements
    fn label(&self) -> &'static str;
    #[allow(dead_code)] // Used for future UI enhancements
    fn description(&self) -> &'static str;
    fn list_models(&self, config: &AppConfig) -> Vec<ModelOption>;
}

struct OllamaProvider;
struct OpenAiProvider;
struct LocalCppProvider;

impl LlmProvider for OllamaProvider {
    fn provider_id(&self) -> &'static str {
        "ollama"
    }

    fn label(&self) -> &'static str {
        "Ollama"
    }

    fn description(&self) -> &'static str {
        "Local Ollama server"
    }

    fn list_models(&self, config: &AppConfig) -> Vec<ModelOption> {
        let defaults = vec!["llama3.2:3b", "qwen2.5-coder:7b", "phi3:mini"];
        defaults
            .into_iter()
            .map(|model| ModelOption {
                id: format!("ollama:{}", model),
                provider: self.provider_id().to_string(),
                label: model.to_string(),
                description: format!("Served by {}", config.llm.api_endpoint),
                active: config.llm.provider == self.provider_id() && config.llm.model == model,
            })
            .collect()
    }
}

impl LlmProvider for OpenAiProvider {
    fn provider_id(&self) -> &'static str {
        "openai"
    }

    fn label(&self) -> &'static str {
        "OpenAI API"
    }

    fn description(&self) -> &'static str {
        "Cloud provider via API key"
    }

    fn list_models(&self, config: &AppConfig) -> Vec<ModelOption> {
        let defaults = vec!["gpt-4.1-mini", "gpt-4.1", "gpt-4o-mini"];
        defaults
            .into_iter()
            .map(|model| ModelOption {
                id: format!("openai:{}", model),
                provider: self.provider_id().to_string(),
                label: model.to_string(),
                description: "OpenAI hosted model".to_string(),
                active: config.llm.provider == self.provider_id() && config.llm.model == model,
            })
            .collect()
    }
}

impl LlmProvider for LocalCppProvider {
    fn provider_id(&self) -> &'static str {
        "local_cpp"
    }

    fn label(&self) -> &'static str {
        "Local llama.cpp"
    }

    fn description(&self) -> &'static str {
        "Standalone local llama.cpp binary"
    }

    fn list_models(&self, config: &AppConfig) -> Vec<ModelOption> {
        let defaults = vec![
            config.runtime.model_path.clone(),
            "~/models/codellama.gguf".to_string(),
            "~/models/qwen-coder.gguf".to_string(),
        ];
        defaults
            .into_iter()
            .map(|model| ModelOption {
                id: format!("local_cpp:{}", model),
                provider: self.provider_id().to_string(),
                label: model.clone(),
                description: "Direct local GGUF path".to_string(),
                active: config.llm.provider == self.provider_id() && config.llm.model == model,
            })
            .collect()
    }
}

fn available_providers() -> Vec<Box<dyn LlmProvider>> {
    vec![
        Box::new(OllamaProvider),
        Box::new(OpenAiProvider),
        Box::new(LocalCppProvider),
    ]
}

fn list_model_options(config: &AppConfig) -> ModelListResponse {
    let mut options = Vec::new();
    for provider in available_providers() {
        options.extend(provider.list_models(config));
    }

    ModelListResponse {
        current_provider: config.llm.provider.clone(),
        current_model: config.llm.model.clone(),
        options,
    }
}

fn add_recent_project_to_config(workspace: &str) -> Result<Vec<String>, String> {
    let mut config = ensure_config()?;
    config.recent_projects.retain(|project| project != workspace);
    config.recent_projects.insert(0, workspace.to_string());
    config.recent_projects.truncate(8);
    write_config(
        &config,
        &format!("Updated recent projects with {}", workspace),
    )?;
    Ok(config.recent_projects)
}

fn validate_workspace_path(workspace: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(workspace);
    if !path.exists() {
        return Err(format!("Workspace path does not exist: {}", workspace));
    }
    if !path.is_dir() {
        return Err(format!("Workspace path is not a directory: {}", workspace));
    }
    path.canonicalize()
        .map_err(|error| format!("Failed to resolve workspace path: {}", error))
}

fn resolve_workspace_file(workspace: &str, relative_path: &str) -> Result<PathBuf, String> {
    let root = validate_workspace_path(workspace)?;
    let candidate = root.join(relative_path);
    let canonical = if candidate.exists() {
        candidate
            .canonicalize()
            .map_err(|error| format!("Failed to resolve file path: {}", error))?
    } else {
        let parent = candidate
            .parent()
            .ok_or_else(|| "Invalid file path".to_string())?;
        let parent = parent
            .canonicalize()
            .map_err(|error| format!("Failed to resolve parent path: {}", error))?;
        parent.join(
            candidate
                .file_name()
                .ok_or_else(|| "Invalid file name".to_string())?,
        )
    };

    if !canonical.starts_with(&root) {
        return Err("File path escapes the selected workspace".to_string());
    }

    Ok(canonical)
}

fn should_skip_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            matches!(
                name,
                ".git" | "node_modules" | "dist" | "build" | "target" | "__pycache__" | ".venv"
            )
        })
        .unwrap_or(false)
}

fn visit_workspace(
    root: &Path,
    current: &Path,
    entries: &mut Vec<WorkspaceFileEntry>,
    max_entries: usize,
) -> Result<(), String> {
    if entries.len() >= max_entries || should_skip_dir(current) {
        return Ok(());
    }

    let read_dir = fs::read_dir(current)
        .map_err(|error| format!("Failed to read directory {}: {}", current.display(), error))?;

    for entry in read_dir {
        if entries.len() >= max_entries {
            break;
        }

        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        let metadata = entry.metadata().map_err(|error| error.to_string())?;
        let relative = path
            .strip_prefix(root)
            .map_err(|error| error.to_string())?
            .to_string_lossy()
            .replace('\\', "/");

        if metadata.is_dir() {
            entries.push(WorkspaceFileEntry {
                path: relative.clone(),
                kind: "dir".to_string(),
            });
            visit_workspace(root, &path, entries, max_entries)?;
        } else if metadata.is_file() {
            entries.push(WorkspaceFileEntry {
                path: relative,
                kind: "file".to_string(),
            });
        }
    }

    Ok(())
}

fn parse_hunk_header(header: &str) -> Result<usize, String> {
    let start = header
        .strip_prefix("@@ -")
        .and_then(|value| value.split(" +").next())
        .ok_or_else(|| format!("Invalid unified diff hunk header: {}", header))?;
    let start = start
        .split(',')
        .next()
        .ok_or_else(|| format!("Invalid unified diff hunk header: {}", header))?;
    let start = start
        .parse::<usize>()
        .map_err(|_| format!("Invalid unified diff line number: {}", header))?;
    Ok(start)
}

fn apply_unified_diff_to_content(original: &str, diff: &str) -> Result<String, String> {
    let original_lines: Vec<String> = original.lines().map(|line| line.to_string()).collect();
    let mut result_lines: Vec<String> = Vec::new();
    let mut source_index = 0usize;
    let diff_lines: Vec<&str> = diff.lines().collect();
    let mut index = 0usize;

    while index < diff_lines.len() {
        let line = diff_lines[index];
        if line.starts_with("@@ -") {
            let old_start = parse_hunk_header(line)?;
            let target_index = old_start.saturating_sub(1);

            while source_index < target_index && source_index < original_lines.len() {
                result_lines.push(original_lines[source_index].clone());
                source_index += 1;
            }

            index += 1;
            while index < diff_lines.len() {
                let hunk_line = diff_lines[index];
                if hunk_line.starts_with("@@ -") {
                    break;
                }
                if hunk_line.starts_with("--- ")
                    || hunk_line.starts_with("+++ ")
                    || hunk_line.starts_with("diff --git ")
                {
                    index += 1;
                    continue;
                }
                if hunk_line.starts_with('\\') {
                    index += 1;
                    continue;
                }

                let (prefix, text) = hunk_line.split_at(1);
                match prefix {
                    " " => {
                        let current = original_lines.get(source_index).ok_or_else(|| {
                            "Unified diff context exceeded file length".to_string()
                        })?;
                        if current != text {
                            return Err(format!(
                                "Unified diff context mismatch at line {}. Expected {:?}, found {:?}",
                                source_index + 1,
                                text,
                                current
                            ));
                        }
                        result_lines.push(current.clone());
                        source_index += 1;
                    }
                    "-" => {
                        let current = original_lines.get(source_index).ok_or_else(|| {
                            "Unified diff removal exceeded file length".to_string()
                        })?;
                        if current != text {
                            return Err(format!(
                                "Unified diff removal mismatch at line {}. Expected {:?}, found {:?}",
                                source_index + 1,
                                text,
                                current
                            ));
                        }
                        source_index += 1;
                    }
                    "+" => {
                        result_lines.push(text.to_string());
                    }
                    _ => {
                        return Err(format!("Unsupported unified diff line: {}", hunk_line));
                    }
                }

                index += 1;
            }
            continue;
        }

        index += 1;
    }

    while source_index < original_lines.len() {
        result_lines.push(original_lines[source_index].clone());
        source_index += 1;
    }

    let mut content = result_lines.join("\n");
    if original.ends_with('\n') || diff.contains("\n\\ No newline at end of file") {
        content.push('\n');
    }
    Ok(content)
}

fn validate_command_text(command: &str) -> CommandValidation {
    let normalized = command.trim().to_lowercase();
    let blocked = [
        "rm -rf /",
        "rm -rf ~",
        "mkfs",
        "dd if=",
        "shutdown",
        "reboot",
        "halt",
        ":(){",
    ];

    if blocked.iter().any(|fragment| normalized.contains(fragment)) {
        return CommandValidation {
            allowed: false,
            reason: "Command blocked by hardcoded safety policy".to_string(),
        };
    }

    CommandValidation {
        allowed: true,
        reason: "Command does not match the blocklist".to_string(),
    }
}

fn sanitized_backup_name(path: &str) -> String {
    path.replace(['/', '\\', ':'], "_")
}

fn build_diff_preview(original: &str, new_content: &str, path: &str) -> String {
    let diff = TextDiff::from_lines(original, new_content);
    let unified = diff
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{}", path), &format!("b/{}", path))
        .to_string();
    if unified.trim().is_empty() {
        "No changes detected.".to_string()
    } else {
        unified
    }
}

fn rag_index_path(workspace: &str) -> Result<PathBuf, String> {
    let canonical = validate_workspace_path(workspace)?;
    let name = sanitized_backup_name(&canonical.to_string_lossy());
    Ok(rag_dir_path().join(format!("{}.json", name)))
}

fn tokenize_for_rag(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric() && ch != '_' && ch != '-')
        .filter_map(|term| {
            let normalized = term.trim().to_lowercase();
            if normalized.len() >= 2 {
                Some(normalized)
            } else {
                None
            }
        })
        .collect()
}

fn should_index_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            matches!(
                extension,
                "rs"
                    | "ts"
                    | "tsx"
                    | "js"
                    | "jsx"
                    | "json"
                    | "toml"
                    | "md"
                    | "py"
                    | "yml"
                    | "yaml"
                    | "css"
                    | "html"
                    | "sql"
                    | "env"
            )
        })
        .unwrap_or(true)
}

fn chunk_text(content: &str, chunk_size: usize, overlap: usize) -> Vec<String> {
    if content.is_empty() {
        return Vec::new();
    }

    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return vec![content.to_string()];
    }

    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < lines.len() {
        let end = usize::min(start + chunk_size, lines.len());
        let chunk = lines[start..end].join("\n");
        if !chunk.trim().is_empty() {
            chunks.push(chunk);
        }
        if end == lines.len() {
            break;
        }
        start = end.saturating_sub(overlap);
    }
    chunks
}

fn collect_rag_chunks_for_workspace(workspace: &str) -> Result<Vec<RagChunk>, String> {
    let root = validate_workspace_path(workspace)?;
    let mut entries = Vec::new();
    visit_workspace(&root, &root, &mut entries, 5000)?;

    let mut chunks = Vec::new();
    for entry in entries.into_iter().filter(|entry| entry.kind == "file") {
        let resolved = resolve_workspace_file(workspace, &entry.path)?;
        if !should_index_file(&resolved) {
            continue;
        }
        let content = fs::read_to_string(&resolved).unwrap_or_default();
        for (index, chunk) in chunk_text(&content, 40, 8).into_iter().enumerate() {
            let terms = tokenize_for_rag(&chunk);
            if terms.is_empty() {
                continue;
            }
            chunks.push(RagChunk {
                id: format!("{}::{}", entry.path, index),
                workspace: workspace.to_string(),
                path: entry.path.clone(),
                chunk_index: index,
                content: chunk,
                terms,
            });
        }
    }

    Ok(chunks)
}

fn persist_rag_chunks(workspace: &str, chunks: &[RagChunk]) -> Result<(), String> {
    let path = rag_index_path(workspace)?;
    let content = serde_json::to_string_pretty(chunks).map_err(|error| error.to_string())?;
    fs::write(&path, content).map_err(|error| format!("Failed to write RAG index: {}", error))
}

fn load_rag_chunks(workspace: &str) -> Result<Vec<RagChunk>, String> {
    let path = rag_index_path(workspace)?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw =
        fs::read_to_string(&path).map_err(|error| format!("Failed to read RAG index: {}", error))?;
    serde_json::from_str(&raw).map_err(|error| format!("Invalid RAG index: {}", error))
}

fn score_rag_chunk(chunk: &RagChunk, query_terms: &[String]) -> usize {
    query_terms
        .iter()
        .map(|term| chunk.terms.iter().filter(|candidate| *candidate == term).count())
        .sum()
}

fn run_rag_query_internal(workspace: &str, query: &str, top_k: usize) -> Result<RagQueryResponse, String> {
    let query_terms = tokenize_for_rag(query);
    let chunks = load_rag_chunks(workspace)?;
    let mut results: Vec<RagQueryResult> = chunks
        .iter()
        .filter_map(|chunk| {
            let score = score_rag_chunk(chunk, &query_terms);
            if score == 0 {
                None
            } else {
                Some(RagQueryResult {
                    path: chunk.path.clone(),
                    chunk_index: chunk.chunk_index,
                    score,
                    content: chunk.content.clone(),
                })
            }
        })
        .collect();

    results.sort_by(|left, right| right.score.cmp(&left.score).then_with(|| left.path.cmp(&right.path)));
    results.truncate(top_k);

    Ok(RagQueryResponse {
        query: query.to_string(),
        results,
    })
}

fn extract_workspace_hint(prompt: &str) -> Option<String> {
    prompt
        .lines()
        .find_map(|line| line.strip_prefix("Workspace root: "))
        .map(|value| value.trim().to_string())
}

fn maybe_augment_prompt_with_rag(workspace: &str, prompt: &str) -> Result<String, String> {
    let lower = prompt.to_lowercase();
    let likely_codebase_query = [
        "codebase",
        "file",
        "function",
        "class",
        "module",
        "workspace",
        "project",
        "route",
        "component",
        "bug",
        "refactor",
    ]
    .iter()
    .any(|term| lower.contains(term));

    if !likely_codebase_query {
        return Ok(prompt.to_string());
    }

    let rag = run_rag_query_internal(workspace, prompt, 4)?;
    if rag.results.is_empty() {
        return Ok(prompt.to_string());
    }

    let mut context = String::from("Relevant workspace context:\n");
    for result in rag.results {
        context.push_str(&format!(
            "\n[{} :: chunk {} :: score {}]\n{}\n",
            result.path, result.chunk_index, result.score, result.content
        ));
    }

    Ok(format!("{}\n\nUser request:\n{}", context, prompt))
}

#[tauri::command]
fn index_workspace_rag(
    workspace: String,
    state: State<'_, AppState>,
) -> Result<RagIndexResponse, String> {
    let chunks = collect_rag_chunks_for_workspace(&workspace)?;
    persist_rag_chunks(&workspace, &chunks)?;

    let file_count = chunks
        .iter()
        .map(|chunk| chunk.path.clone())
        .collect::<std::collections::HashSet<_>>()
        .len();
    let chunk_count = chunks.len();

    {
        let mut cache = state
            .rag_cache
            .lock()
            .map_err(|_| "RAG cache lock poisoned".to_string())?;
        cache.insert(workspace.clone(), chunks);
    }

    let index_path = rag_index_path(&workspace)?;
    log_action(
        "rag_index",
        &format!(
            "Indexed workspace {} with {} files and {} chunks",
            workspace, file_count, chunk_count
        ),
        "Previous index may be stale or missing",
        &format!("index_path={} chunks={}", index_path.display(), chunk_count),
        &format!(
            "Delete {} to remove the index. It will be rebuilt on the next indexing run.",
            index_path.display()
        ),
    )?;

    Ok(RagIndexResponse {
        workspace,
        file_count,
        chunk_count,
    })
}

#[tauri::command]
fn rag_query(
    workspace: String,
    query: String,
    top_k: usize,
    state: State<'_, AppState>,
) -> Result<RagQueryResponse, String> {
    let cached = {
        let cache = state
            .rag_cache
            .lock()
            .map_err(|_| "RAG cache lock poisoned".to_string())?;
        cache.get(&workspace).cloned()
    };

    if let Some(chunks) = cached {
        let query_terms = tokenize_for_rag(&query);
        let mut results: Vec<RagQueryResult> = chunks
            .iter()
            .filter_map(|chunk| {
                let score = score_rag_chunk(chunk, &query_terms);
                if score == 0 {
                    None
                } else {
                    Some(RagQueryResult {
                        path: chunk.path.clone(),
                        chunk_index: chunk.chunk_index,
                        score,
                        content: chunk.content.clone(),
                    })
                }
            })
            .collect();
        results.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.path.cmp(&right.path))
        });
        results.truncate(top_k);
        return Ok(RagQueryResponse { query, results });
    }

    run_rag_query_internal(&workspace, &query, top_k)
}

fn queue_pending_write(
    pending_writes: &Arc<Mutex<HashMap<String, PendingWrite>>>,
    workspace: String,
    display_path: String,
    resolved_path: PathBuf,
    original_content: String,
    new_content: String,
) -> Result<WritePreviewResponse, String> {
    let diff_preview = build_diff_preview(&original_content, &new_content, &display_path);
    let has_changes = original_content != new_content;
    let pending_id = format!("pw-{}", now_millis());

    let pending = PendingWrite {
        id: pending_id.clone(),
        workspace,
        display_path: display_path.clone(),
        resolved_path,
        original_content,
        new_content,
        diff_preview: diff_preview.clone(),
    };

    let mut guard = pending_writes
        .lock()
        .map_err(|_| "Pending write lock poisoned".to_string())?;
    guard.insert(pending_id.clone(), pending);

    Ok(WritePreviewResponse {
        pending_id,
        path: display_path,
        diff_preview,
        has_changes,
    })
}

#[tauri::command]
async fn pick_workspace_directory() -> Result<WorkspaceDirectorySelection, String> {
    let selected = tauri::async_runtime::spawn_blocking(|| rfd::FileDialog::new().pick_folder())
        .await
        .map_err(|error| error.to_string())?;

    Ok(WorkspaceDirectorySelection {
        path: selected.map(|path| path.to_string_lossy().to_string()),
    })
}

#[tauri::command]
fn get_app_config() -> Result<AppConfig, String> {
    ensure_config()
}

#[tauri::command]
fn list_models() -> Result<ModelListResponse, String> {
    let config = ensure_config()?;
    Ok(list_model_options(&config))
}

#[tauri::command]
fn switch_model(request: SwitchModelRequest) -> Result<ModelListResponse, String> {
    let mut config = ensure_config()?;
    let previous_provider = config.llm.provider.clone();
    let previous_model = config.llm.model.clone();

    config.llm.provider = request.provider.clone();
    config.llm.model = request.model.clone();
    if let Some(endpoint) = request.api_endpoint {
        config.llm.api_endpoint = endpoint;
    }
    if let Some(api_key) = request.api_key {
        config.llm.api_key = api_key;
    }

    write_config(
        &config,
        &format!(
            "Switched model from {}:{} to {}:{}",
            previous_provider, previous_model, config.llm.provider, config.llm.model
        ),
    )?;
    log_action(
        "model_switch",
        &format!(
            "Switched model to {}:{}",
            config.llm.provider, config.llm.model
        ),
        &format!("previous={}::{}", previous_provider, previous_model),
        &format!("current={}::{}", config.llm.provider, config.llm.model),
        &format!(
            "Switch back to provider={} model={}",
            previous_provider, previous_model
        ),
    )?;

    Ok(list_model_options(&config))
}

#[tauri::command]
fn list_task_logs() -> Result<Vec<TaskLogEntry>, String> {
    read_task_logs()
}

#[tauri::command]
fn rollback_action(request: RollbackRequest) -> Result<RollbackResponse, String> {
    let logs = read_task_logs()?;
    let entry = logs
        .iter()
        .find(|e| e.id == request.id)
        .ok_or_else(|| format!("Action not found: {}", request.id))?
        .clone();

    match entry.action_type.as_str() {
        "file_write" => {
            // Parse backup path from rollback_instructions
            // Expected format: "Replace file with backup from /path/to/backup.bak"
            let backup_path_start = entry.rollback_instructions.rfind('/');
            let backup_path = if let Some(idx) = backup_path_start {
                entry.rollback_instructions[idx..]
                    .trim_end_matches('.')
                    .to_string()
            } else {
                return Err("Invalid rollback instructions: could not parse backup path".to_string());
            };

            // Parse original file path from description
            // Expected format: "Confirmed write to src/App.tsx"
            let original_file_hint = &entry.description;
            if !Path::new(&backup_path).exists() {
                return Err(format!("Backup file not found at {}", backup_path));
            }

            let backup_content = fs::read_to_string(&backup_path)
                .map_err(|e| format!("Failed to read backup: {}", e))?;

            // Find the original file path from before_state or description
            let original_file = if let Some(start) = original_file_hint.rfind("Confirmed write to ") {
                original_file_hint[start + 19..].to_string()
            } else {
                return Err("Could not determine original file path from action".to_string());
            };

            // Restore the file
            fs::write(&original_file, &backup_content)
                .map_err(|e| format!("Failed to restore file: {}", e))?;

            log_action(
                "rollback",
                &format!("Rolled back write to {}", original_file),
                "File had recent changes",
                &format!("Restored from {}", backup_path),
                &format!(
                    "This action cannot be un-rolled back. The previous state is lost."
                ),
            )?;

            Ok(RollbackResponse {
                success: true,
                detail: format!("File {} restored from backup", original_file),
            })
        }
        "model_switch" => {
            // Parse previous provider and model from rollback_instructions
            // Expected format: "Switch back to provider=ollama model=llama3"
            let mut previous_provider = "ollama".to_string();
            let mut previous_model = "llama3.2:3b".to_string();

            if let Some(provider_start) = entry.rollback_instructions.find("provider=") {
                if let Some(space_idx) = entry.rollback_instructions[provider_start..].find(' ') {
                    previous_provider = entry.rollback_instructions[provider_start + 9..provider_start + space_idx].to_string();
                }
            }

            if let Some(model_start) = entry.rollback_instructions.find("model=") {
                if let Some(end_idx) = entry.rollback_instructions[model_start..].find('.') {
                    previous_model = entry.rollback_instructions[model_start + 6..model_start + end_idx].to_string();
                } else {
                    previous_model = entry.rollback_instructions[model_start + 6..].to_string();
                }
            }

            // Switch back to previous model
            let mut config = ensure_config()?;
            config.llm.provider = previous_provider.clone();
            config.llm.model = previous_model.clone();

            write_config(&config, "Rolled back model switch")?;

            log_action(
                "rollback",
                &format!(
                    "Rolled back model switch to {}:{}",
                    previous_provider, previous_model
                ),
                &format!("Previous model was {}:{}", previous_provider, previous_model),
                &format!("Current model is {}:{}", config.llm.provider, config.llm.model),
                "This action cannot be un-rolled back",
            )?;

            Ok(RollbackResponse {
                success: true,
                detail: format!(
                    "Switched back to model {}:{}",
                    previous_provider, previous_model
                ),
            })
        }
        _ => Err(format!(
            "Cannot rollback action type: {} (only file_write and model_switch are supported)",
            entry.action_type
        )),
    }
}

#[tauri::command]
fn list_recent_projects() -> Result<RecentProjectsResponse, String> {
    let config = ensure_config()?;
    Ok(RecentProjectsResponse {
        projects: config.recent_projects,
    })
}

#[tauri::command]
fn add_recent_project(workspace: String) -> Result<RecentProjectsResponse, String> {
    let projects = add_recent_project_to_config(&workspace)?;
    Ok(RecentProjectsResponse { projects })
}

#[tauri::command]
fn validate_command(command: String) -> Result<CommandValidation, String> {
    let validation = validate_command_text(&command);
    let _ = log_action(
        "command",
        &format!("Validated command: {}", command),
        "Command not yet executed",
        if validation.allowed {
            "Allowed by blocklist policy"
        } else {
            "Blocked by safety policy"
        },
        "Do not execute blocked commands",
    );
    Ok(validation)
}

#[tauri::command]
fn preview_workspace_write(
    workspace: String,
    path: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<WritePreviewResponse, String> {
    let resolved = resolve_workspace_file(&workspace, &path)?;
    let original_content = if resolved.exists() {
        fs::read_to_string(&resolved)
            .map_err(|error| format!("Failed to read file {}: {}", resolved.display(), error))?
    } else {
        String::new()
    };

    queue_pending_write(
        &state.pending_writes,
        workspace,
        path,
        resolved,
        original_content,
        content,
    )
}

#[tauri::command]
fn preview_workspace_diff_apply(
    workspace: String,
    path: String,
    diff: String,
    state: State<'_, AppState>,
) -> Result<WritePreviewResponse, String> {
    let resolved = resolve_workspace_file(&workspace, &path)?;
    let original_content = if resolved.exists() {
        fs::read_to_string(&resolved)
            .map_err(|error| format!("Failed to read file {}: {}", resolved.display(), error))?
    } else {
        String::new()
    };
    let new_content = apply_unified_diff_to_content(&original_content, &diff)?;

    queue_pending_write(
        &state.pending_writes,
        workspace,
        path,
        resolved,
        original_content,
        new_content,
    )
}

#[tauri::command]
fn confirm_workspace_write(
    pending_id: String,
    approved: bool,
    state: State<'_, AppState>,
) -> Result<WriteConfirmResponse, String> {
    let pending = {
        let mut guard = state
            .pending_writes
            .lock()
            .map_err(|_| "Pending write lock poisoned".to_string())?;
        guard
            .remove(&pending_id)
            .ok_or_else(|| format!("Pending write not found: {}", pending_id))?
    };

    if !approved {
        return Ok(WriteConfirmResponse {
            approved: false,
            path: pending.display_path,
            detail: "Write cancelled".to_string(),
        });
    }

    if let Some(parent) = pending.resolved_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Failed to create parent directories: {}", error))?;
    }

    ensure_log_store()?;
    let backup_path = backup_dir_path().join(format!(
        "{}_{}.bak",
        timestamp_string(),
        sanitized_backup_name(&pending.display_path)
    ));
    fs::write(&backup_path, &pending.original_content)
        .map_err(|error| format!("Failed to write backup {}: {}", backup_path.display(), error))?;
    fs::write(&pending.resolved_path, &pending.new_content).map_err(|error| {
        format!(
            "Failed to write file {}: {}",
            pending.resolved_path.display(),
            error
        )
    })?;

    let before_hash = hash_content(&pending.original_content);
    let after_hash = hash_content(&pending.new_content);
    log_action(
        "file_write",
        &format!("Confirmed write to {}", pending.display_path),
        &format!(
            "workspace={} before_hash={} backup={}",
            pending.workspace,
            before_hash,
            backup_path.display()
        ),
        &format!("after_hash={} bytes={}", after_hash, pending.new_content.len()),
        &format!("Replace file with backup from {}.", backup_path.display()),
    )?;

    Ok(WriteConfirmResponse {
        approved: true,
        path: pending.display_path,
        detail: format!("Wrote file. Rollback backup: {}", backup_path.display()),
    })
}

#[tauri::command]
fn cancel_pending_write(
    pending_id: String,
    state: State<'_, AppState>,
) -> Result<WriteConfirmResponse, String> {
    let pending = {
        let mut guard = state
            .pending_writes
            .lock()
            .map_err(|_| "Pending write lock poisoned".to_string())?;
        guard
            .remove(&pending_id)
            .ok_or_else(|| format!("Pending write not found: {}", pending_id))?
    };

    Ok(WriteConfirmResponse {
        approved: false,
        path: pending.display_path,
        detail: "Pending write discarded".to_string(),
    })
}

#[tauri::command]
async fn check_health(state: State<'_, AppState>) -> Result<HealthStatus, String> {
    let worker = Arc::clone(&state.worker);
    let config = ensure_config()?;
    let python_path = config.runtime.python_path;
    let model_path = config.runtime.model_path;
    let assistant_script = config.runtime.assistant_script;
    let python_exists = Path::new(&python_path).exists();
    let model_exists = Path::new(&model_path).exists();
    let script_exists = Path::new(&assistant_script).exists();

    let worker_running = tauri::async_runtime::spawn_blocking(move || {
        let mut worker = worker.lock().map_err(|_| "Worker lock poisoned".to_string())?;
        Ok::<bool, String>(worker.is_running())
    })
    .await
    .map_err(|error| error.to_string())??;

    let ready = python_exists && model_exists && script_exists;
    let detail = if !python_exists {
        format!("Python runtime missing at {}", python_path)
    } else if !model_exists {
        format!("Model missing at {}", model_path)
    } else if !script_exists {
        format!("Assistant script missing at {}", assistant_script)
    } else if worker_running {
        "Assistant is running".to_string()
    } else {
        "Assistant is stopped".to_string()
    };

    Ok(HealthStatus {
        ready,
        worker_running,
        python_path,
        model_path,
        assistant_script,
        detail,
    })
}

#[tauri::command]
async fn start_llm(state: State<'_, AppState>) -> Result<WorkerActionResponse, String> {
    let worker = Arc::clone(&state.worker);
    tauri::async_runtime::spawn_blocking(move || {
        let mut worker = worker.lock().map_err(|_| "Worker lock poisoned".to_string())?;
        worker.ensure_started()
    })
    .await
    .map_err(|error| error.to_string())??;

    Ok(WorkerActionResponse {
        success: true,
        detail: "Assistant started".to_string(),
    })
}

#[tauri::command]
async fn stop_llm(state: State<'_, AppState>) -> Result<WorkerActionResponse, String> {
    let worker = Arc::clone(&state.worker);
    tauri::async_runtime::spawn_blocking(move || {
        let mut worker = worker.lock().map_err(|_| "Worker lock poisoned".to_string())?;
        worker.stop()
    })
    .await
    .map_err(|error| error.to_string())??;

    Ok(WorkerActionResponse {
        success: true,
        detail: "Assistant stopped".to_string(),
    })
}

#[tauri::command]
async fn restart_llm(state: State<'_, AppState>) -> Result<WorkerActionResponse, String> {
    let worker = Arc::clone(&state.worker);
    tauri::async_runtime::spawn_blocking(move || {
        let mut worker = worker.lock().map_err(|_| "Worker lock poisoned".to_string())?;
        worker.restart()
    })
    .await
    .map_err(|error| error.to_string())??;

    Ok(WorkerActionResponse {
        success: true,
        detail: "Assistant restarted".to_string(),
    })
}

#[tauri::command]
async fn ask_ai(prompt: String, state: State<'_, AppState>) -> Result<AskResponse, String> {
    let worker = Arc::clone(&state.worker);
    let enriched_prompt = if let Some(workspace) = extract_workspace_hint(&prompt) {
        maybe_augment_prompt_with_rag(&workspace, &prompt)?
    } else {
        prompt.clone()
    };
    let content = tauri::async_runtime::spawn_blocking(move || {
        let mut worker = worker.lock().map_err(|_| "Worker lock poisoned".to_string())?;
        worker.ask(&enriched_prompt)
    })
    .await
    .map_err(|error| error.to_string())??;

    Ok(AskResponse { content })
}

#[tauri::command]
fn list_workspace_files(workspace: String) -> Result<Vec<WorkspaceFileEntry>, String> {
    let root = validate_workspace_path(&workspace)?;
    let mut entries = Vec::new();
    visit_workspace(&root, &root, &mut entries, 2000)?;
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(entries)
}

#[tauri::command]
fn read_workspace_file(workspace: String, path: String) -> Result<WorkspaceFileContent, String> {
    let resolved = resolve_workspace_file(&workspace, &path)?;
    let content = if resolved.exists() {
        fs::read_to_string(&resolved)
            .map_err(|error| format!("Failed to read file {}: {}", resolved.display(), error))?
    } else {
        String::new()
    };
    Ok(WorkspaceFileContent { path, content })
}

#[tauri::command]
fn write_workspace_file(workspace: String, path: String, content: String) -> Result<(), String> {
    let resolved = resolve_workspace_file(&workspace, &path)?;
    if let Some(parent) = resolved.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Failed to create parent directories: {}", error))?;
    }
    fs::write(&resolved, &content)
        .map_err(|error| format!("Failed to write file {}: {}", resolved.display(), error))
}

#[tauri::command]
fn create_workspace_folder(workspace: String, path: String) -> Result<WorkspaceMutationResponse, String> {
    let resolved = resolve_workspace_file(&workspace, &path)?;
    fs::create_dir_all(&resolved)
        .map_err(|error| format!("Failed to create folder {}: {}", resolved.display(), error))?;
    let _ = log_action(
        "file_write",
        &format!("Created folder {}", path),
        "Folder did not exist",
        &format!("Created {}", resolved.display()),
        &format!("Delete folder {}", resolved.display()),
    );
    Ok(WorkspaceMutationResponse {
        path,
        detail: "Folder created".to_string(),
    })
}

#[tauri::command]
fn apply_workspace_diff(
    workspace: String,
    path: String,
    diff: String,
) -> Result<WorkspaceFileContent, String> {
    let resolved = resolve_workspace_file(&workspace, &path)?;
    let original = if resolved.exists() {
        fs::read_to_string(&resolved)
            .map_err(|error| format!("Failed to read file {}: {}", resolved.display(), error))?
    } else {
        String::new()
    };
    let updated = apply_unified_diff_to_content(&original, &diff)?;
    if let Some(parent) = resolved.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Failed to create parent directories: {}", error))?;
    }
    fs::write(&resolved, &updated)
        .map_err(|error| format!("Failed to write file {}: {}", resolved.display(), error))?;
    let _ = log_action(
        "file_write",
        &format!("Applied diff to {}", path),
        &format!("Previous bytes: {}", original.len()),
        &format!("Updated bytes: {}", updated.len()),
        &format!("Replace file with previous contents of {}", resolved.display()),
    );
    Ok(WorkspaceFileContent {
        path,
        content: updated,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = ensure_config();
    let _ = ensure_log_store();

    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            add_recent_project,
            apply_workspace_diff,
            ask_ai,
            cancel_pending_write,
            check_health,
            confirm_workspace_write,
            create_workspace_folder,
            get_app_config,
            index_workspace_rag,
            list_models,
            list_recent_projects,
            list_task_logs,
            list_workspace_files,
            pick_workspace_directory,
            preview_workspace_diff_apply,
            preview_workspace_write,
            rag_query,
            read_workspace_file,
            restart_llm,
            rollback_action,
            switch_model,
            start_llm,
            stop_llm,
            validate_command,
            write_workspace_file
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
