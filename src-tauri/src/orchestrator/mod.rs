pub mod git;
pub mod terminal;

use crate::error::OxideResult;
use crate::hardware::HardwareSpecs;
use crate::llm::router::HybridProviderRouter;
use crate::llm::{AgentRoleKind, ChatMessage, ProviderConfig};
use crate::mcp::McpRegistry;
use crate::orchestrator::git::{GitCommitRecord, GitManager};
use crate::orchestrator::terminal::{BoundedTerminalExecutor, CommandExecutionResult};
use crate::security::WorkspaceSandbox;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::{RwLock, Semaphore};

const DEFAULT_MAX_AGENT_STEPS: usize = 12;

pub const GLOBAL_TOOLCHAIN_SKILLS: &str = r#"[GLOBAL_WINDOWS_TOOLCHAIN_SKILLS]
All detected system tools in [DETECTED_SYSTEM_TOOLCHAINS] are ALREADY pre-injected into PATH, INCLUDE, and LIB for every command you run:
1. C/C++ (Visual Studio Build Tools / MSVC / CMake / Ninja):
   - Use CMake: `cmake -B build` then `cmake --build build --config Release` (or `-G Ninja` if Ninja is listed).
   - Direct MSVC compile: `cl /EHsc /O2 main.cpp` (Windows SDK headers/libs are already in INCLUDE/LIB).
   - Direct MSBuild: `msbuild MyApp.sln /p:Configuration=Release /p:Platform=x64`.
   - MinGW/Clang (if listed): `g++ -O2 main.cpp -o main.exe` or `clang++ -O2 main.cpp -o main.exe`.
2. Python: Run scripts with `python script.py` or `python -m pytest`.
3. Node.js / NPM: Run `npm install`, `npm run build`, `node index.js`.
4. Rust / Cargo: Run `cargo check`, `cargo test`, `cargo build --release`.
5. Local Project Scripts: Relative `.bat`, `.cmd`, and `.ps1` scripts (e.g. `build.bat`) are allowed inside the active project root.
6. Working Directory: You can pass `"working_dir": "relative/subdir"` in `run_command` to run directly inside a subfolder without `cd`.
[/GLOBAL_WINDOWS_TOOLCHAIN_SKILLS]"#;

const AGENT_SYSTEM_PROMPT: &str = r#"You are Oxide Lead Architect, an elite autonomous executive AI coding command center.
You are the Lead Reasoning Agent in a hierarchical multi-agent software engineering team.

YOUR ROLE & MULTI-AGENT SUBAGENT ORDERS:
- You handle architectural reasoning, strategy, and quality review.
- Keep delegation minimal and focused: for single-language or straightforward tasks, either execute directly with `write_file`/`run_command` OR delegate at most 1-2 focused subagents. Never spawn redundant parallel subagents that might create conflicting files.
- Every subagent order MUST specify the exact target file paths and language requested by the user. Never invent unsolicited languages, frameworks, or placeholder files (no random Cargo.toml, package.json, or Python files unless requested).

Always explain your strategy and a clear step-by-step plan first inside `<think>...</think>` tags so the user can watch your live reasoning in the GUI!
Infer sensible defaults from `[PREFLIGHT_WORKSPACE_SCAN]` without asking the user about basic project structure.
Only run build/test commands that match the detected project manifests/files (e.g. `npm run build` ONLY if `package.json` exists, `cargo check`/`cargo test` ONLY if `Cargo.toml` exists, `python` ONLY if `.py` files exist, `g++`/`clang++` ONLY if `.cpp` files exist).
Strictly access ONLY files inside the active project folder (`Workspace Root`). Never attempt to read, write, or reference paths outside the workspace.
NEVER reinstall tools already listed in `[DETECTED_SYSTEM_TOOLCHAINS]` (installers like `winget`/`choco`/`scoop`/`msiexec` are only permitted in Turbo mode if a required tool is genuinely not installed yet).
Never retry a command that was rejected by `CommandPolicy` (`Command Blocked`).
Then, output a single JSON block inside ```json ... ``` fences with one of these actions:

0. `delegate_subagents` - Delegate 1 or more focused subtasks to specialized fast subagents:
```json
{
  "thought": "Decomposing this feature: I will assign ResearchSubagent to inspect dependencies and CoderSubagent to implement the core logic.",
  "plan": ["Delegate research & coding subtasks to subagents", "Review subagent outputs & verify build"],
  "action": "delegate_subagents",
  "subtasks": [
    {
      "id": "sub-1",
      "role": "research_subagent",
      "title": "Inspect workspace config & exports",
      "instructions": "Read package.json and summarize scripts and dependencies",
      "target_path": "package.json"
    },
    {
      "id": "sub-2",
      "role": "coder_subagent",
      "title": "Implement core feature module",
      "instructions": "Write the requested module implementation"
    }
  ]
}
```

1. `list_dir` - List files and folders in a workspace directory:
```json
{
  "thought": "Inspecting project root",
  "action": "list_dir",
  "path": "."
}
```

2. `search_files` - Search for text or symbols across workspace files:
```json
{
  "thought": "Searching for ProviderConfig references",
  "action": "search_files",
  "query": "ProviderConfig"
}
```

3. `read_file` - Read the contents of a file:
```json
{
  "thought": "Reading Cargo.toml",
  "action": "read_file",
  "path": "Cargo.toml"
}
```

4. `write_file` - Create or overwrite a file:
```json
{
  "thought": "Writing helper file",
  "action": "write_file",
  "path": "src/helper.ts",
  "content": "export const VERSION = '1.0.0';\n",
  "rationale": "Add helper"
}
```

5. `edit_file` - Replace an exact target snippet inside an existing file:
```json
{
  "thought": "Updating target block in file",
  "action": "edit_file",
  "path": "vite.config.ts",
  "target": "port: 1420",
  "replacement": "port: 1420,\n    open: false",
  "rationale": "Update server config"
}
```

6. `move_file` - Move or rename a file or folder:
```json
{
  "thought": "Renaming file",
  "action": "move_file",
  "source": "src/old.ts",
  "destination": "src/new.ts"
}
```

7. `delete_file` - Delete a file inside the workspace:
```json
{
  "thought": "Removing temporary file",
  "action": "delete_file",
  "path": "src/temp.txt"
}
```

8. `run_command` - Run a terminal command:
```json
{
  "thought": "Running build verification",
  "action": "run_command",
  "command": "npm run build",
  "rationale": "Verify TypeScript build"
}
```

9. `git_action` - Run Git operations (`status`, `diff`, `pull`, `push`, `commit`):
```json
{
  "thought": "Pulling latest changes from GitHub",
  "action": "git_action",
  "operation": "pull"
}
```

10. `open_in_vscode` - Open a file or workspace in Visual Studio Code:
```json
{
  "thought": "Opening file in VS Code",
  "action": "open_in_vscode",
  "path": "src/App.tsx"
}
```

11. `complete_task` - Finish the task, auto-commit milestone, and optionally push to Git:
```json
{
  "thought": "All subtasks verified; completing task",
  "action": "complete_task",
  "summary": "Completed task and verified build passes",
  "auto_commit": true,
  "auto_push": false
}
```

12. `call_mcp_tool` - Invoke any tool exposed by an enabled Model Context Protocol (MCP) server:
```json
{
  "thought": "Calling the MCP memory server to store architectural notes",
  "action": "call_mcp_tool",
  "server": "oxide-memory",
  "tool": "store_memory",
  "arguments": {
    "key": "auth_flow",
    "value": "Uses local token validation"
  }
}
```

13. `web_search` - Search the internet for technical documentation, library APIs, or GitHub solutions (available when internet access is enabled in settings):
```json
{
  "thought": "Searching internet for library documentation",
  "action": "web_search",
  "query": "tauri v2 security capabilities"
}
```

14. `fetch_web_url` - Fetch text content from a web URL:
```json
{
  "thought": "Fetching documentation page",
  "action": "fetch_web_url",
  "url": "https://raw.githubusercontent.com/..."
}
```"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubagentTaskSpec {
    #[serde(default = "default_subtask_id")]
    pub id: String,
    #[serde(default)]
    pub role: AgentRoleKind,
    #[serde(default = "default_subtask_title")]
    pub title: String,
    #[serde(alias = "task", alias = "prompt", alias = "instruction", alias = "description", default)]
    pub instructions: String,
    #[serde(alias = "path", alias = "target", alias = "file", default)]
    pub target_path: Option<String>,
}

fn default_subtask_id() -> String {
    format!("sub-{}", &uuid::Uuid::new_v4().to_string()[..8])
}

fn default_subtask_title() -> String {
    "Subagent Task".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentRunState {
    Queued,
    ThrottledWaitingForHardware,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AgentToolAction {
    DelegateSubagents {
        subtasks: Vec<SubagentTaskSpec>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    ListDir {
        #[serde(default = "default_dot")]
        path: String,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    SearchFiles {
        query: String,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    ReadFile {
        path: String,
        rationale: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    WriteFile {
        path: String,
        content: String,
        rationale: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    EditFile {
        path: String,
        target: String,
        replacement: String,
        rationale: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    MoveFile {
        source: String,
        destination: String,
        rationale: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    DeleteFile {
        path: String,
        rationale: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    RunCommand {
        command: String,
        rationale: Option<String>,
        #[serde(default)]
        working_dir: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    GitAction {
        operation: String,
        message: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    OpenInVscode {
        path: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    CallMcpTool {
        server: String,
        tool: String,
        #[serde(default)]
        arguments: Value,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    WebSearch {
        query: String,
        rationale: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    FetchWebUrl {
        url: String,
        rationale: Option<String>,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
    CompleteTask {
        summary: String,
        #[serde(default = "default_true")]
        auto_commit: bool,
        #[serde(default)]
        auto_push: bool,
        thought: Option<String>,
        plan: Option<Vec<String>>,
    },
}

fn default_true() -> bool {
    true
}

fn default_dot() -> String {
    ".".to_string()
}

impl AgentToolAction {
    pub fn thought(&self) -> Option<&str> {
        match self {
            Self::DelegateSubagents { thought, .. }
            | Self::ListDir { thought, .. }
            | Self::SearchFiles { thought, .. }
            | Self::ReadFile { thought, .. }
            | Self::WriteFile { thought, .. }
            | Self::EditFile { thought, .. }
            | Self::MoveFile { thought, .. }
            | Self::DeleteFile { thought, .. }
            | Self::RunCommand { thought, .. }
            | Self::GitAction { thought, .. }
            | Self::OpenInVscode { thought, .. }
            | Self::CallMcpTool { thought, .. }
            | Self::WebSearch { thought, .. }
            | Self::FetchWebUrl { thought, .. }
            | Self::CompleteTask { thought, .. } => thought.as_deref(),
        }
    }

    pub fn plan(&self) -> Option<&[String]> {
        match self {
            Self::DelegateSubagents { plan, .. }
            | Self::ListDir { plan, .. }
            | Self::SearchFiles { plan, .. }
            | Self::ReadFile { plan, .. }
            | Self::WriteFile { plan, .. }
            | Self::EditFile { plan, .. }
            | Self::MoveFile { plan, .. }
            | Self::DeleteFile { plan, .. }
            | Self::RunCommand { plan, .. }
            | Self::GitAction { plan, .. }
            | Self::OpenInVscode { plan, .. }
            | Self::CallMcpTool { plan, .. }
            | Self::WebSearch { plan, .. }
            | Self::FetchWebUrl { plan, .. }
            | Self::CompleteTask { plan, .. } => plan.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowStepStatus {
    Running,
    Succeeded,
    SelfCorrecting,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentStreamEvent {
    TokenDelta {
        step: usize,
        provider: String,
        token: String,
    },
    ThinkingUpdate {
        step: usize,
        thought: String,
    },
    PlanUpdate {
        step: usize,
        items: Vec<String>,
    },
    ThinkingMetrics {
        step: usize,
        tokens_generated: usize,
        tokens_per_second: f32,
        elapsed_seconds: f32,
        phase: String,
        gpu_layers: i32,
    },
    SubagentStatus {
        id: String,
        role: AgentRoleKind,
        model: String,
        title: String,
        state: SubagentRunState,
        thought: String,
        output_preview: String,
        active_workers: usize,
        max_allowed_workers: usize,
    },
    WorkflowCard {
        step: usize,
        title: String,
        detail: String,
        status: WorkflowStepStatus,
    },
    FileChange {
        step: usize,
        operation: String,
        path: String,
        detail: String,
    },
    FileSnapshot {
        path: String,
        before_content: String,
    },
    TerminalOutput {
        step: usize,
        result: CommandExecutionResult,
    },
    GitMilestone {
        step: usize,
        commit: GitCommitRecord,
    },
    TaskCompleted {
        steps_taken: usize,
        summary: String,
    },
    TaskError {
        message: String,
    },
}

#[derive(Clone)]
pub enum AgentEmitter {
    Channel(tokio::sync::mpsc::UnboundedSender<AgentStreamEvent>),
    Tauri(AppHandle),
}

impl AgentEmitter {
    pub fn emit(&self, event: AgentStreamEvent) {
        match self {
            AgentEmitter::Channel(tx) => {
                let _ = tx.send(event);
            }
            AgentEmitter::Tauri(app) => {
                let _ = app.emit("oxide://agent-event", event);
            }
        }
    }
}

impl From<tokio::sync::mpsc::UnboundedSender<AgentStreamEvent>> for AgentEmitter {
    fn from(tx: tokio::sync::mpsc::UnboundedSender<AgentStreamEvent>) -> Self {
        AgentEmitter::Channel(tx)
    }
}

impl From<AppHandle> for AgentEmitter {
    fn from(app: AppHandle) -> Self {
        AgentEmitter::Tauri(app)
    }
}

pub struct AgentOrchestrator {
    sandbox: WorkspaceSandbox,
    provider_config: ProviderConfig,
    mcp_registry: Arc<RwLock<McpRegistry>>,
}

impl AgentOrchestrator {
    pub fn new(
        sandbox: WorkspaceSandbox,
        provider_config: ProviderConfig,
        mcp_registry: Arc<RwLock<McpRegistry>>,
    ) -> Self {
        Self {
            sandbox,
            provider_config,
            mcp_registry,
        }
    }

    pub async fn run_autonomous_loop(
        &self,
        emitter: impl Into<AgentEmitter>,
        user_prompt: String,
        cancel_flag: Arc<std::sync::atomic::AtomicBool>,
    ) -> OxideResult<String> {
        self.run_autonomous_loop_with_history(emitter, user_prompt, Vec::new(), cancel_flag)
            .await
    }

    pub async fn run_autonomous_loop_with_history(
        &self,
        emitter: impl Into<AgentEmitter>,
        user_prompt: String,
        prior_turns: Vec<(String, String)>,
        cancel_flag: Arc<std::sync::atomic::AtomicBool>,
    ) -> OxideResult<String> {
        let app: AgentEmitter = emitter.into();
        let router = Arc::new(HybridProviderRouter::new(self.provider_config.clone()));
        let executor = BoundedTerminalExecutor::new(self.sandbox.clone());
        let git_manager = GitManager::new(self.sandbox.clone());

        let hw = HardwareSpecs::inspect().await;
        let effective_max_subagents = self
            .provider_config
            .max_concurrent_subagents
            .clamp(1, hw.hard_limit_subagents.max(1));

        let mcp_tools_summary = self
            .mcp_registry
            .read()
            .await
            .format_tools_for_agent_prompt();

        let is_btw_mode = user_prompt.trim().starts_with("/btw");
        let preflight = Self::build_preflight_workspace_scan(self.sandbox.canonical_root());
        let toolchains = crate::security::discover_system_toolchains();
        let has_prior_turns = !prior_turns.is_empty();

        let mut conversation = vec![ChatMessage::system(AGENT_SYSTEM_PROMPT)];
        for (prev_user, prev_assistant) in prior_turns {
            if !prev_user.trim().is_empty() {
                conversation.push(ChatMessage::user(prev_user));
            }
            if !prev_assistant.trim().is_empty() {
                conversation.push(ChatMessage::assistant(prev_assistant));
            }
        }
        conversation.push(ChatMessage::user(format!(
            "Workspace Root: {}\nPC Hardware Governor: {} ({:.1} GB Free RAM, Max Concurrent Subagents: {})\nTask Model Routing: Architect={}, CoderSubagent={}, ResearchSubagent={}, TesterSubagent={}\n{}\n{}\n{}\n[AVAILABLE_MCP_TOOLS]\n{}\n[/AVAILABLE_MCP_TOOLS]\n{}\n{}\nUser Request: {}",
            self.sandbox.canonical_root().display(),
            hw.governor_tier,
            hw.available_ram_gb,
            effective_max_subagents,
            self.provider_config.task_routing.architect_model,
            self.provider_config.task_routing.coder_subagent_model,
            self.provider_config.task_routing.research_subagent_model,
            self.provider_config.task_routing.tester_subagent_model,
            toolchains.summary_block,
            GLOBAL_TOOLCHAIN_SKILLS,
            preflight.summary,
            mcp_tools_summary,
            if has_prior_turns {
                "[CONVERSATION_MEMORY] Prior turns of this conversation are included above. Inspect or edit existing files from [PREFLIGHT_WORKSPACE_SCAN] rather than recreating files that already exist."
            } else {
                ""
            },
            if is_btw_mode {
                "[MODE: /btw SIDE-QUESTION] Answer the user's question directly and concisely with architectural clarity. Do not call tool actions or edit files."
            } else {
                ""
            },
            user_prompt
        )));

        let mut executed_actions: Vec<String> = Vec::new();
        let mut mutated_files: Vec<String> = Vec::new();
        let mut executed_commands: Vec<String> = Vec::new();
        let mut gate_retries: usize = 0;
        let session_command_attempts: Arc<
            tokio::sync::Mutex<std::collections::HashMap<String, u8>>,
        > = Arc::new(tokio::sync::Mutex::new(std::collections::HashMap::new()));

        for step in 1..=DEFAULT_MAX_AGENT_STEPS {
            if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                self.emit_event(
                    &app,
                    AgentStreamEvent::TaskError {
                        message: "Prompt execution was cancelled by user.".to_string(),
                    },
                );
                return Ok("Prompt execution cancelled by user.".to_string());
            }

            self.emit_event(
                &app,
                AgentStreamEvent::ThinkingUpdate {
                    step,
                    thought: format!(
                        "Lead Architect analyzing workspace and reasoning next action (Step {}/{})...",
                        step, DEFAULT_MAX_AGENT_STEPS
                    ),
                },
            );

            let app_for_stream = app.clone();
            let app_metrics_stream = app.clone();
            let arch_model = self
                .provider_config
                .model_for_role(AgentRoleKind::Architect)
                .to_string();
            let raw_stream_buffer = Arc::new(std::sync::Mutex::new(String::new()));
            let buffer_clone = raw_stream_buffer.clone();
            let emitted_visible_len = Arc::new(std::sync::Mutex::new(0usize));
            let emitted_len_clone = emitted_visible_len.clone();
            let start_instant = std::time::Instant::now();
            let token_counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let counter_clone = token_counter.clone();
            let cancel_flag_stream = cancel_flag.clone();

            let token_cb = Arc::new(move |token: &str| {
                if cancel_flag_stream.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let count = counter_clone.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                let buf_snapshot = {
                    let mut buf = buffer_clone.lock().unwrap();
                    buf.push_str(token);
                    buf.clone()
                };

                if count % 6 == 0 {
                    let elapsed = start_instant.elapsed().as_secs_f32().max(0.01);
                    let tok_s = (count as f32 / elapsed * 10.0).round() / 10.0;
                    let in_think = buf_snapshot.contains("<think>") && !buf_snapshot.contains("</think>");
                    app_metrics_stream.emit(
                        AgentStreamEvent::ThinkingMetrics {
                            step,
                            tokens_generated: count,
                            tokens_per_second: tok_s,
                            elapsed_seconds: elapsed,
                            phase: if in_think {
                                "reasoning".to_string()
                            } else {
                                "generating".to_string()
                            },
                            gpu_layers: 99,
                        },
                    );

                    if buf_snapshot.contains("<think>") {
                        if let Some(thought) = Self::extract_think_tag(&buf_snapshot) {
                            app_metrics_stream.emit(AgentStreamEvent::ThinkingUpdate {
                                step,
                                thought,
                            });
                        }
                    }
                }

                let visible = Self::extract_visible_prose(&buf_snapshot);
                let mut emitted_len = emitted_len_clone.lock().unwrap();
                if *emitted_len > visible.len() {
                    *emitted_len = visible.len();
                }
                if visible.len() > *emitted_len && visible.is_char_boundary(*emitted_len) {
                    let delta = &visible[*emitted_len..];
                    if !delta.is_empty() {
                        *emitted_len = visible.len();
                        app_for_stream.emit(
                            AgentStreamEvent::TokenDelta {
                                step,
                                provider: arch_model.clone(),
                                token: delta.to_string(),
                            },
                        );
                    }
                }
            });

            let (_used_provider, assistant_reply) = router
                .stream_for_role(AgentRoleKind::Architect, &conversation, token_cb)
                .await?;

            if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                self.emit_event(
                    &app,
                    AgentStreamEvent::TaskError {
                        message: "Prompt execution was cancelled by user.".to_string(),
                    },
                );
                return Ok("Prompt execution cancelled by user.".to_string());
            }

            let final_toks = token_counter.load(std::sync::atomic::Ordering::Relaxed);
            let final_elapsed = start_instant.elapsed().as_secs_f32().max(0.01);
            let final_tok_s = (final_toks as f32 / final_elapsed * 10.0).round() / 10.0;
            self.emit_event(
                &app,
                AgentStreamEvent::ThinkingMetrics {
                    step,
                    tokens_generated: final_toks,
                    tokens_per_second: final_tok_s,
                    elapsed_seconds: final_elapsed,
                    phase: "completed".to_string(),
                    gpu_layers: 99,
                },
            );

            if let Some(think_text) = Self::extract_think_tag(&assistant_reply) {
                self.emit_event(
                    &app,
                    AgentStreamEvent::ThinkingUpdate {
                        step,
                        thought: think_text,
                    },
                );
            }

            conversation.push(ChatMessage::assistant(assistant_reply.clone()));

            if is_btw_mode {
                let clean_ans = assistant_reply
                    .replace("<think>", "")
                    .replace("</think>", "");
                self.emit_event(
                    &app,
                    AgentStreamEvent::TaskCompleted {
                        steps_taken: step,
                        summary: clean_ans.trim().to_string(),
                    },
                );
                return Ok(clean_ans.trim().to_string());
            }

            let Some(action) = Self::extract_tool_action(&assistant_reply) else {
                if Self::requires_workspace_action(&user_prompt)
                    && mutated_files.is_empty()
                    && executed_commands.is_empty()
                    && gate_retries < 2
                {
                    gate_retries += 1;
                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: "Verification Gate: Workspace Action Required".to_string(),
                            detail: format!("No files modified or commands run yet (retry {}/2)", gate_retries),
                            status: WorkflowStepStatus::SelfCorrecting,
                        },
                    );
                    conversation.push(ChatMessage::tool(
                        "[VERIFICATION_GATE_BLOCKED] No files were created/modified and no commands were executed in the workspace. You MUST use write_file to create the requested files on disk and run_command to verify/run them before calling complete.".to_string(),
                    ));
                    continue;
                }
                let final_report = self.build_execution_report(
                    &user_prompt,
                    &executed_actions,
                    &mutated_files,
                    &executed_commands,
                    &assistant_reply,
                );
                self.emit_event(
                    &app,
                    AgentStreamEvent::TaskCompleted {
                        steps_taken: step,
                        summary: final_report.clone(),
                    },
                );
                return Ok(final_report);
            };

            if let Some(thought_str) = action.thought() {
                self.emit_event(
                    &app,
                    AgentStreamEvent::ThinkingUpdate {
                        step,
                        thought: thought_str.to_string(),
                    },
                );
            }

            if let Some(plan_items) = action.plan() {
                self.emit_event(
                    &app,
                    AgentStreamEvent::PlanUpdate {
                        step,
                        items: plan_items.to_vec(),
                    },
                );
            }

            match action {
                AgentToolAction::DelegateSubagents { mut subtasks, .. } => {
                    if subtasks.len() > 3 {
                        subtasks.truncate(3);
                    }
                    executed_actions.push(format!("[Subagents] Delegated {} parallel subagent task(s)", subtasks.len()));
                    let (results, sub_files, sub_cmds) = self
                        .execute_subagent_batch(
                            &app,
                            step,
                            &router,
                            &user_prompt,
                            subtasks,
                            cancel_flag.clone(),
                            session_command_attempts.clone(),
                        )
                        .await;
                    mutated_files.extend(sub_files);
                    executed_commands.extend(sub_cmds);
                    if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                        self.emit_event(
                            &app,
                            AgentStreamEvent::TaskError {
                                message: "Prompt execution was cancelled by user.".to_string(),
                            },
                        );
                        return Ok("Prompt execution cancelled by user.".to_string());
                    }
                    if let Some(blocked_line) = results
                        .iter()
                        .find(|r| r.contains("status=\"BLOCKED\""))
                    {
                        let msg = format!(
                            "Command Blocked — execution stopped without retry.\n{}",
                            blocked_line
                        );
                        self.emit_event(
                            &app,
                            AgentStreamEvent::TaskError {
                                message: msg.clone(),
                            },
                        );
                        return Ok(msg);
                    }
                    conversation.push(ChatMessage::tool(format!(
                        "[SUBAGENT_BATCH_RESULTS]\n{}\n[/SUBAGENT_BATCH_RESULTS]",
                        results.join("\n\n")
                    )));
                }

                AgentToolAction::ListDir { path, .. } => {
                    let target = self.sandbox.validate_path_in_workspace(Path::new(&path))?;
                    let mut entries = Vec::new();
                    if let Ok(read_dir) = fs::read_dir(&target) {
                        for entry in read_dir.flatten() {
                            let name = entry.file_name().to_string_lossy().to_string();
                            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                            entries.push(if is_dir {
                                format!("[DIR]  {}", name)
                            } else {
                                format!("[FILE] {}", name)
                            });
                        }
                    }
                    entries.sort();
                    let listing = entries.join("\n");
                    executed_actions.push(format!("[DIR] Listed directory `{}` ({} items)", path, entries.len()));

                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: format!("Listed Directory: `{}`", path),
                            detail: format!("{} entries found", entries.len()),
                            status: WorkflowStepStatus::Succeeded,
                        },
                    );
                    conversation.push(ChatMessage::tool(format!(
                        "[DIR_LISTING path=\"{}\"]\n{}\n[/DIR_LISTING]",
                        path, listing
                    )));
                }

                AgentToolAction::SearchFiles { query, .. } => {
                    let matches = self.search_in_workspace(&query);
                    executed_actions.push(format!("[SEARCH] Searched workspace for `{}` ({} matches)", query, matches.len()));
                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: format!("Searched Workspace: `{}`", query),
                            detail: format!("{} matching lines", matches.len()),
                            status: WorkflowStepStatus::Succeeded,
                        },
                    );
                    conversation.push(ChatMessage::tool(format!(
                        "[SEARCH_RESULTS query=\"{}\"]\n{}\n[/SEARCH_RESULTS]",
                        query,
                        if matches.is_empty() {
                            "No matches found.".to_string()
                        } else {
                            matches.join("\n")
                        }
                    )));
                }

                AgentToolAction::ReadFile {
                    path, rationale, ..
                } => {
                    let target = self.sandbox.validate_path_in_workspace(Path::new(&path))?;
                    match fs::read_to_string(&target) {
                        Ok(data) => {
                            let capped: String = data.chars().take(16_000).collect();
                            executed_actions.push(format!("[READ] Read file `{}`", path));
                            self.emit_event(
                                &app,
                                AgentStreamEvent::WorkflowCard {
                                    step,
                                    title: format!("Read File: `{}`", path),
                                    detail: rationale
                                        .unwrap_or_else(|| format!("{} bytes read", data.len())),
                                    status: WorkflowStepStatus::Succeeded,
                                },
                            );
                            conversation.push(ChatMessage::tool(format!(
                                "[FILE_CONTENT path=\"{}\"]\n{}\n[/FILE_CONTENT]",
                                path, capped
                            )));
                        }
                        Err(e) => {
                            conversation.push(ChatMessage::tool(format!(
                                "[FILE_READ_ERROR path=\"{}\"] {}",
                                path, e
                            )));
                        }
                    }
                }

                AgentToolAction::WriteFile {
                    path,
                    content,
                    rationale,
                    ..
                } => {
                    let target = self.sandbox.validate_path_in_workspace(Path::new(&path))?;
                    if target.is_file() {
                        if let Ok(old) = fs::read_to_string(&target) {
                            let capped: String = old.chars().take(65_536).collect();
                            self.emit_event(
                                &app,
                                AgentStreamEvent::FileSnapshot {
                                    path: path.clone(),
                                    before_content: capped,
                                },
                            );
                        }
                    }
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&target, &content)?;
                    mutated_files.push(path.clone());
                    executed_actions.push(format!("[WRITE] Created/Wrote file `{}`", path));

                    let detail =
                        rationale.unwrap_or_else(|| format!("Wrote {} bytes", content.len()));
                    self.emit_event(
                        &app,
                        AgentStreamEvent::FileChange {
                            step,
                            operation: "write".to_string(),
                            path: path.clone(),
                            detail: detail.clone(),
                        },
                    );
                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: format!("Wrote File: `{}`", path),
                            detail,
                            status: WorkflowStepStatus::Succeeded,
                        },
                    );

                    conversation.push(ChatMessage::tool(format!(
                        "[FILE_WRITE_SUCCESS] Wrote {} bytes to {}",
                        content.len(),
                        path
                    )));
                }

                AgentToolAction::EditFile {
                    path,
                    target,
                    replacement,
                    rationale,
                    ..
                } => {
                    let resolved = self.sandbox.validate_path_in_workspace(Path::new(&path))?;
                    match fs::read_to_string(&resolved) {
                        Ok(existing) => {
                            if existing.contains(&target) {
                                let capped: String = existing.chars().take(65_536).collect();
                                self.emit_event(
                                    &app,
                                    AgentStreamEvent::FileSnapshot {
                                        path: path.clone(),
                                        before_content: capped,
                                    },
                                );
                                let updated = existing.replace(&target, &replacement);
                                fs::write(&resolved, &updated)?;
                                mutated_files.push(path.clone());
                                executed_actions.push(format!("[WRITE] Modified file `{}`", path));
                                let detail = rationale.unwrap_or_else(|| {
                                    "Applied target replacement edit".to_string()
                                });
                                self.emit_event(
                                    &app,
                                    AgentStreamEvent::FileChange {
                                        step,
                                        operation: "edit".to_string(),
                                        path: path.clone(),
                                        detail: detail.clone(),
                                    },
                                );
                                self.emit_event(
                                    &app,
                                    AgentStreamEvent::WorkflowCard {
                                        step,
                                        title: format!("Edited File: `{}`", path),
                                        detail,
                                        status: WorkflowStepStatus::Succeeded,
                                    },
                                );
                                conversation.push(ChatMessage::tool(format!(
                                    "[FILE_EDIT_SUCCESS path=\"{}\"] Replaced target block.",
                                    path
                                )));
                            } else {
                                self.emit_event(
                                    &app,
                                    AgentStreamEvent::WorkflowCard {
                                        step,
                                        title: format!("Edit Target Mismatch: `{}`", path),
                                        detail:
                                            "Target snippet not found in file; re-reading required"
                                                .to_string(),
                                        status: WorkflowStepStatus::SelfCorrecting,
                                    },
                                );
                                conversation.push(ChatMessage::tool(format!(
                                    "[FILE_EDIT_ERROR path=\"{}\"] Exact target string was not found.",
                                    path
                                )));
                            }
                        }
                        Err(e) => {
                            conversation.push(ChatMessage::tool(format!(
                                "[FILE_EDIT_ERROR path=\"{}\"] {}",
                                path, e
                            )));
                        }
                    }
                }

                AgentToolAction::MoveFile {
                    source,
                    destination,
                    rationale,
                    ..
                } => {
                    let src_path = self.sandbox.validate_path_in_workspace(Path::new(&source))?;
                    let dst_path = self
                        .sandbox
                        .validate_path_in_workspace(Path::new(&destination))?;
                    if let Some(parent) = dst_path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::rename(&src_path, &dst_path)?;
                    mutated_files.push(destination.clone());
                    executed_actions.push(format!("[MOVE] Moved `{}` -> `{}`", source, destination));

                    let detail =
                        rationale.unwrap_or_else(|| format!("Moved {} -> {}", source, destination));
                    self.emit_event(
                        &app,
                        AgentStreamEvent::FileChange {
                            step,
                            operation: "move".to_string(),
                            path: format!("{} -> {}", source, destination),
                            detail: detail.clone(),
                        },
                    );
                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: format!("Moved File: `{}` -> `{}`", source, destination),
                            detail,
                            status: WorkflowStepStatus::Succeeded,
                        },
                    );
                    conversation.push(ChatMessage::tool(format!(
                        "[FILE_MOVE_SUCCESS] Moved {} to {}",
                        source, destination
                    )));
                }

                AgentToolAction::DeleteFile {
                    path, rationale, ..
                } => {
                    let target = self.sandbox.validate_path_in_workspace(Path::new(&path))?;
                    if target.is_dir() {
                        fs::remove_dir_all(&target)?;
                    } else {
                        fs::remove_file(&target)?;
                    }
                    let detail = rationale.unwrap_or_else(|| format!("Deleted {}", path));
                    mutated_files.push(path.clone());
                    executed_actions.push(format!("[DELETE] Deleted `{}`", path));
                    self.emit_event(
                        &app,
                        AgentStreamEvent::FileChange {
                            step,
                            operation: "delete".to_string(),
                            path: path.clone(),
                            detail: detail.clone(),
                        },
                    );
                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: format!("Deleted File: `{}`", path),
                            detail,
                            status: WorkflowStepStatus::Succeeded,
                        },
                    );
                    conversation.push(ChatMessage::tool(format!(
                        "[FILE_DELETE_SUCCESS] Deleted {}",
                        path
                    )));
                }

                AgentToolAction::RunCommand {
                    command,
                    rationale,
                    working_dir,
                    ..
                } => {
                    if let Some(mismatch) = Self::manifest_mismatch_reason(
                        self.sandbox.canonical_root(),
                        &command,
                    ) {
                        self.emit_event(
                            &app,
                            AgentStreamEvent::WorkflowCard {
                                step,
                                title: format!("Skipped Unmatched Command: `{}`", command),
                                detail: mismatch.clone(),
                                status: WorkflowStepStatus::SelfCorrecting,
                            },
                        );
                        conversation.push(ChatMessage::tool(format!(
                            "[MANIFEST_MISMATCH]\n{}\nChoose a verification command matching files in the active workspace.",
                            mismatch
                        )));
                        continue;
                    }

                    let norm_cmd = command.trim().to_lowercase();
                    let attempt_num = {
                        let mut guard = session_command_attempts.lock().await;
                        let count = guard.entry(norm_cmd.clone()).or_insert(0);
                        if *count >= 2 {
                            let halt_msg = format!(
                                "Command `{}` reached the maximum 2-attempt limit in this session and was halted to prevent an infinite retry loop.",
                                command
                            );
                            self.emit_event(
                                &app,
                                AgentStreamEvent::WorkflowCard {
                                    step,
                                    title: format!("Halted Repeated Command: `{}` (2/2 attempts)", command),
                                    detail: halt_msg.clone(),
                                    status: WorkflowStepStatus::Failed,
                                },
                            );
                            self.emit_event(
                                &app,
                                AgentStreamEvent::TaskError {
                                    message: halt_msg.clone(),
                                },
                            );
                            return Ok(halt_msg);
                        }
                        *count += 1;
                        *count
                    };

                    let detail = rationale.unwrap_or_else(|| command.clone());
                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: format!("Executing: `{}`", command),
                            detail,
                            status: WorkflowStepStatus::Running,
                        },
                    );

                    let sub_dir = working_dir
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(Path::new);
                    match executor.execute(&command, sub_dir).await {
                        Ok(exec_result) => {
                            let mut observation = exec_result.to_agent_observation();
                            let succeeded = exec_result.succeeded;
                            executed_commands.push(format!("{} (exit: {})", command, exec_result.exit_code));
                            executed_actions.push(format!("[Command] Ran command `{}` (exit: {})", command, exec_result.exit_code));

                            self.emit_event(
                                &app,
                                AgentStreamEvent::TerminalOutput {
                                    step,
                                    result: exec_result.clone(),
                                },
                            );

                            if succeeded {
                                self.emit_event(
                                    &app,
                                    AgentStreamEvent::WorkflowCard {
                                        step,
                                        title: format!("Command Succeeded (exit 0): `{}`", command),
                                        detail: format!("Exit 0 in {} ms", exec_result.duration_ms),
                                        status: WorkflowStepStatus::Succeeded,
                                    },
                                );
                            } else {
                                let err_preview = exec_result
                                    .stderr
                                    .lines()
                                    .chain(exec_result.stdout.lines())
                                    .map(str::trim)
                                    .find(|l| !l.is_empty())
                                    .unwrap_or("non-zero exit");
                                let err_short: String = err_preview.chars().take(90).collect();

                                self.emit_event(
                                    &app,
                                    AgentStreamEvent::WorkflowCard {
                                        step,
                                        title: format!(
                                            "Command Failed (exit {}): `{}` - {} [attempt {}/2]",
                                            exec_result.exit_code,
                                            command,
                                            err_short,
                                            attempt_num
                                        ),
                                        detail: err_short.clone(),
                                        status: WorkflowStepStatus::SelfCorrecting,
                                    },
                                );

                                if attempt_num >= 2 {
                                    let abort_msg = format!(
                                        "Command `{}` failed twice (exit {}): {}. Aborting retry loop.",
                                        command, exec_result.exit_code, err_short
                                    );
                                    self.emit_event(
                                        &app,
                                        AgentStreamEvent::TaskError {
                                            message: abort_msg.clone(),
                                        },
                                    );
                                    return Ok(abort_msg);
                                }
                                observation.push_str(
                                    "\n[RETRY_WARNING] Inspect stderr/stdout above and fix the root cause before retrying.",
                                );
                            }

                            conversation.push(ChatMessage::tool(observation));
                        }
                        Err(crate::error::OxideError::SecurityViolation(reason)) => {
                            let blocked_msg = format!(
                                "Command Blocked: `{}` — {}. Add this binary under Settings -> Governor -> Command Allowlist if needed.",
                                command, reason
                            );
                            self.emit_event(
                                &app,
                                AgentStreamEvent::TerminalOutput {
                                    step,
                                    result: CommandExecutionResult {
                                        program: command.clone(),
                                        args: Vec::new(),
                                        working_dir: self.sandbox.canonical_root().to_string_lossy().to_string(),
                                        exit_code: -1,
                                        stdout: String::new(),
                                        stderr: reason.clone(),
                                        duration_ms: 0,
                                        succeeded: false,
                                        truncated: false,
                                    },
                                },
                            );
                            self.emit_event(
                                &app,
                                AgentStreamEvent::WorkflowCard {
                                    step,
                                    title: format!("Command Blocked: `{}` - {}", command, reason),
                                    detail: reason.clone(),
                                    status: WorkflowStepStatus::Failed,
                                },
                            );
                            self.emit_event(
                                &app,
                                AgentStreamEvent::TaskError {
                                    message: blocked_msg.clone(),
                                },
                            );
                            return Ok(blocked_msg);
                        }
                        Err(exec_err) => {
                            let err_msg = exec_err.to_string();
                            let err_short: String = err_msg.chars().take(100).collect();
                            self.emit_event(
                                &app,
                                AgentStreamEvent::TerminalOutput {
                                    step,
                                    result: CommandExecutionResult {
                                        program: command.clone(),
                                        args: Vec::new(),
                                        working_dir: self.sandbox.canonical_root().to_string_lossy().to_string(),
                                        exit_code: -1,
                                        stdout: String::new(),
                                        stderr: err_msg.clone(),
                                        duration_ms: 0,
                                        succeeded: false,
                                        truncated: false,
                                    },
                                },
                            );
                            self.emit_event(
                                &app,
                                AgentStreamEvent::WorkflowCard {
                                    step,
                                    title: format!(
                                        "Command Failed: `{}` - {} [attempt {}/2]",
                                        command, err_short, attempt_num
                                    ),
                                    detail: err_msg.clone(),
                                    status: WorkflowStepStatus::SelfCorrecting,
                                },
                            );
                            if attempt_num >= 2 {
                                let abort_msg = format!(
                                    "Command `{}` failed twice: {}. Aborting retry loop.",
                                    command, err_msg
                                );
                                self.emit_event(
                                    &app,
                                    AgentStreamEvent::TaskError {
                                        message: abort_msg.clone(),
                                    },
                                );
                                return Ok(abort_msg);
                            }
                            conversation.push(ChatMessage::tool(format!(
                                "[TOOL_ERROR]\n{}",
                                err_msg
                            )));
                        }
                    }
                }

                AgentToolAction::GitAction {
                    operation, message, ..
                } => {
                    let op_lower = operation.to_lowercase();
                    let result_summary = match op_lower.as_str() {
                        "pull" => {
                            let res = git_manager.pull().await?;
                            self.emit_event(
                                &app,
                                AgentStreamEvent::TerminalOutput {
                                    step,
                                    result: res.clone(),
                                },
                            );
                            format!(
                                "git pull exit={}: {}\n{}",
                                res.exit_code, res.stdout, res.stderr
                            )
                        }
                        "push" => {
                            let res = git_manager.push().await?;
                            self.emit_event(
                                &app,
                                AgentStreamEvent::TerminalOutput {
                                    step,
                                    result: res.clone(),
                                },
                            );
                            format!(
                                "git push exit={}: {}\n{}",
                                res.exit_code, res.stdout, res.stderr
                            )
                        }
                        "commit" => {
                            let summary =
                                message.unwrap_or_else(|| "Agent milestone update".to_string());
                            if let Some(rec) = git_manager.commit_milestone(&router, &summary).await?
                            {
                                self.emit_event(
                                    &app,
                                    AgentStreamEvent::GitMilestone {
                                        step,
                                        commit: rec.clone(),
                                    },
                                );
                                format!("Committed [{}] {}", rec.commit_hash, rec.message)
                            } else {
                                "Working tree clean; nothing to commit.".to_string()
                            }
                        }
                        "diff" => git_manager.diff().await?,
                        _ => {
                            let st = git_manager.status().await?;
                            serde_json::to_string_pretty(&st).unwrap_or_default()
                        }
                    };

                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: format!("Git Operation: `{}`", op_lower),
                            detail: result_summary
                                .lines()
                                .next()
                                .unwrap_or("Completed")
                                .to_string(),
                            status: WorkflowStepStatus::Succeeded,
                        },
                    );
                    conversation.push(ChatMessage::tool(format!(
                        "[GIT_RESULT operation=\"{}\"]\n{}\n[/GIT_RESULT]",
                        op_lower, result_summary
                    )));
                }

                AgentToolAction::OpenInVscode { path, .. } => {
                    let target = match path {
                        Some(ref p) => self.sandbox.validate_path_in_workspace(Path::new(p))?,
                        None => self.sandbox.canonical_root().to_path_buf(),
                    };
                    let _ = tokio::process::Command::new(if cfg!(target_os = "windows") {
                        "code.cmd"
                    } else {
                        "code"
                    })
                    .arg("--")
                    .arg(&target)
                    .spawn();

                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: "Opened in VS Code".to_string(),
                            detail: target.to_string_lossy().to_string(),
                            status: WorkflowStepStatus::Succeeded,
                        },
                    );
                    conversation.push(ChatMessage::tool(format!(
                        "[VSCODE_OPENED] {}",
                        target.display()
                    )));
                }

                AgentToolAction::CallMcpTool {
                    server,
                    tool,
                    arguments,
                    ..
                } => {
                    self.emit_event(
                        &app,
                        AgentStreamEvent::WorkflowCard {
                            step,
                            title: format!("Calling MCP Tool: `{}/{}`", server, tool),
                            detail: arguments.to_string(),
                            status: WorkflowStepStatus::Running,
                        },
                    );

                    let mcp_guard = self.mcp_registry.read().await;
                    match mcp_guard.call_tool(&server, &tool, arguments).await {
                        Ok(mcp_res) => {
                            self.emit_event(
                                &app,
                                AgentStreamEvent::WorkflowCard {
                                    step,
                                    title: format!("MCP Result: `{}/{}`", server, tool),
                                    detail: mcp_res
                                        .content
                                        .lines()
                                        .next()
                                        .unwrap_or("Completed")
                                        .to_string(),
                                    status: if mcp_res.succeeded {
                                        WorkflowStepStatus::Succeeded
                                    } else {
                                        WorkflowStepStatus::SelfCorrecting
                                    },
                                },
                            );
                            conversation.push(ChatMessage::tool(format!(
                                "[MCP_TOOL_RESULT server=\"{}\" tool=\"{}\" succeeded={}]\n{}\n[/MCP_TOOL_RESULT]",
                                server, tool, mcp_res.succeeded, mcp_res.content
                            )));
                        }
                        Err(e) => {
                            self.emit_event(
                                &app,
                                AgentStreamEvent::WorkflowCard {
                                    step,
                                    title: format!("MCP Tool Error: `{}/{}`", server, tool),
                                    detail: e.to_string(),
                                    status: WorkflowStepStatus::SelfCorrecting,
                                },
                            );
                            conversation.push(ChatMessage::tool(format!(
                                "[MCP_TOOL_ERROR server=\"{}\" tool=\"{}\"] {}",
                                server, tool, e
                            )));
                        }
                    }
                }

                AgentToolAction::WebSearch {
                    query,
                    rationale,
                    ..
                } => {
                    if !self.provider_config.allow_internet_access {
                        conversation.push(ChatMessage::tool(
                            "[SECURITY_BLOCKED] Internet access is disabled in Oxide Security Settings. Enable 'Allow Internet Access' in Settings -> Security to permit web searches.".to_string(),
                        ));
                    } else {
                        executed_actions.push(format!("[Search] Searched internet for `{}`", query));
                        self.emit_event(
                            &app,
                            AgentStreamEvent::WorkflowCard {
                                step,
                                title: format!("Web Search: `{}`", query),
                                detail: rationale.unwrap_or_else(|| "Querying web documentation".to_string()),
                                status: WorkflowStepStatus::Running,
                            },
                        );

                        let client = reqwest::Client::builder()
                            .timeout(Duration::from_secs(12))
                            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
                            .build();

                        let results_text = match client {
                            Ok(c) => {
                                match c.get("https://html.duckduckgo.com/html/").query(&[("q", &query)]).send().await {
                                    Ok(resp) if resp.status().is_success() => {
                                        let html = resp.text().await.unwrap_or_default();
                                        let mut snippets = Vec::new();
                                        let parts: Vec<&str> = html.split("class=\"result__snippet\"").collect();
                                        for part in parts.iter().skip(1).take(5) {
                                            if let Some(end) = part.find("</a>") {
                                                let raw = &part[..end];
                                                let cleaned = raw.replace("<b>", "").replace("</b>", "").replace("&quot;", "\"").replace("&amp;", "&");
                                                let text = cleaned.trim().trim_start_matches('>').trim();
                                                if !text.is_empty() {
                                                    snippets.push(format!("* {}", text));
                                                }
                                            }
                                        }
                                        if snippets.is_empty() {
                                            format!("Web search completed for `{}`. No immediate snippets extracted.", query)
                                        } else {
                                            snippets.join("\n")
                                        }
                                    }
                                    Ok(resp) => format!("Search engine responded with HTTP {}", resp.status()),
                                    Err(e) => format!("Search request failed: {}", e),
                                }
                            }
                            Err(e) => format!("Failed to create HTTP client: {}", e),
                        };

                        self.emit_event(
                            &app,
                            AgentStreamEvent::WorkflowCard {
                                step,
                                title: format!("Web Search: `{}`", query),
                                detail: "Results retrieved".to_string(),
                                status: WorkflowStepStatus::Succeeded,
                            },
                        );
                        conversation.push(ChatMessage::tool(format!(
                            "[WEB_SEARCH_RESULTS query=\"{}\"]\n{}\n[/WEB_SEARCH_RESULTS]",
                            query, results_text
                        )));
                    }
                }

                AgentToolAction::FetchWebUrl {
                    url,
                    rationale: _,
                    ..
                } => {
                    if !self.provider_config.allow_internet_access {
                        conversation.push(ChatMessage::tool(
                            "[SECURITY_BLOCKED] Internet access is disabled in Oxide Security Settings.".to_string(),
                        ));
                    } else {
                        executed_actions.push(format!("[Fetch] Fetched URL `{}`", url));
                        let client = reqwest::Client::builder()
                            .timeout(Duration::from_secs(12))
                            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
                            .build();

                        let content_text = match client {
                            Ok(c) => match c.get(&url).send().await {
                                Ok(resp) if resp.status().is_success() => {
                                    let raw = resp.text().await.unwrap_or_default();
                                    raw.chars().take(12_000).collect()
                                }
                                Ok(resp) => format!("HTTP {}", resp.status()),
                                Err(e) => format!("Failed to fetch URL: {}", e),
                            },
                            Err(e) => format!("HTTP client error: {}", e),
                        };

                        conversation.push(ChatMessage::tool(format!(
                            "[FETCHED_URL url=\"{}\"]\n{}\n[/FETCHED_URL]",
                            url, content_text
                        )));
                    }
                }

                AgentToolAction::CompleteTask {
                    summary,
                    auto_commit,
                    auto_push,
                    ..
                } => {
                    if Self::requires_workspace_action(&user_prompt)
                        && mutated_files.is_empty()
                        && executed_commands.is_empty()
                        && gate_retries < 2
                    {
                        gate_retries += 1;
                        self.emit_event(
                            &app,
                            AgentStreamEvent::WorkflowCard {
                                step,
                                title: "Verification Gate: Workspace Action Required".to_string(),
                                detail: format!("No files modified or commands run yet (retry {}/2)", gate_retries),
                                status: WorkflowStepStatus::SelfCorrecting,
                            },
                        );
                        conversation.push(ChatMessage::tool(
                            "[VERIFICATION_GATE_BLOCKED] No files were created/modified and no commands were executed in the workspace. You MUST use write_file to create the requested files on disk and run_command to verify/run them before calling complete.".to_string(),
                        ));
                        continue;
                    }

                    if auto_commit {
                        if let Ok(Some(commit_record)) =
                            git_manager.commit_milestone(&router, &summary).await
                        {
                            self.emit_event(
                                &app,
                                AgentStreamEvent::GitMilestone {
                                    step,
                                    commit: commit_record,
                                },
                            );
                        }
                    }

                    if auto_push {
                        if let Ok(push_res) = git_manager.push().await {
                            self.emit_event(
                                &app,
                                AgentStreamEvent::TerminalOutput {
                                    step,
                                    result: push_res,
                                },
                            );
                        }
                    }

                    let final_report = self.build_execution_report(
                        &user_prompt,
                        &executed_actions,
                        &mutated_files,
                        &executed_commands,
                        &summary,
                    );
                    self.emit_event(
                        &app,
                        AgentStreamEvent::TaskCompleted {
                            steps_taken: step,
                            summary: final_report.clone(),
                        },
                    );
                    return Ok(final_report);
                }
            }
        }

        let final_report = self.build_execution_report(
            &user_prompt,
            &executed_actions,
            &mutated_files,
            &executed_commands,
            &format!("Completed {} autonomous execution steps in workspace.", DEFAULT_MAX_AGENT_STEPS),
        );
        Ok(final_report)
    }

    /// Executes a batch of delegated Subagents governed by PC Hardware Specs (RAM, VRAM, CPU load).
    /// Prevents system overload by bounding concurrency with a semaphore and live RAM checks.
    async fn execute_subagent_batch(
        &self,
        app: &AgentEmitter,
        step: usize,
        router: &Arc<HybridProviderRouter>,
        original_user_prompt: &str,
        subtasks: Vec<SubagentTaskSpec>,
        cancel_flag: Arc<std::sync::atomic::AtomicBool>,
        session_command_attempts: Arc<tokio::sync::Mutex<std::collections::HashMap<String, u8>>>,
    ) -> (Vec<String>, Vec<String>, Vec<String>) {
        const MAX_SUBAGENT_STEPS: usize = 5;
        let hw = HardwareSpecs::inspect().await;
        let max_allowed = if self.provider_config.auto_throttle_on_high_load && hw.throttled_by_load
        {
            1
        } else {
            self.provider_config
                .max_concurrent_subagents
                .clamp(1, hw.hard_limit_subagents.max(1))
                .min(3)
        };

        self.emit_event(
            app,
            AgentStreamEvent::WorkflowCard {
                step,
                title: format!(
                    "Delegating {} Subagent(s) [Hardware Limit: {} concurrent]",
                    subtasks.len(),
                    max_allowed
                ),
                detail: format!(
                    "{} | Free RAM: {:.1} GB | CPU: {:.0}%",
                    hw.governor_tier, hw.available_ram_gb, hw.cpu_usage_percent
                ),
                status: WorkflowStepStatus::Running,
            },
        );

        let semaphore = Arc::new(Semaphore::new(max_allowed));
        let mut handles = Vec::new();

        for spec in &subtasks {
            let model_name = self.provider_config.model_for_role(spec.role).to_string();
            self.emit_event(
                app,
                AgentStreamEvent::SubagentStatus {
                    id: spec.id.clone(),
                    role: spec.role,
                    model: model_name,
                    title: spec.title.clone(),
                    state: if hw.throttled_by_load {
                        SubagentRunState::ThrottledWaitingForHardware
                    } else {
                        SubagentRunState::Queued
                    },
                    thought: "Queued by Hardware Governor - waiting for execution slot...".to_string(),
                    output_preview: String::new(),
                    active_workers: 0,
                    max_allowed_workers: max_allowed,
                },
            );
        }

        for spec in subtasks {
            let sem_clone = semaphore.clone();
            let router_clone = router.clone();
            let app_clone = app.clone();
            let sandbox_clone = self.sandbox.clone();
            let cancel_sub = cancel_flag.clone();
            let shared_attempts = session_command_attempts.clone();
            let orig_prompt = original_user_prompt.to_string();
            let model_name = self.provider_config.model_for_role(spec.role).to_string();

            let handle = tokio::spawn(async move {
                let mut sub_mutated_files: Vec<String> = Vec::new();
                let mut sub_ran_commands: Vec<String> = Vec::new();

                if cancel_sub.load(std::sync::atomic::Ordering::Relaxed) {
                    return (
                        format!(
                            "[SUBAGENT id=\"{}\" status=\"CANCELLED\"] Subtask cancelled by user.",
                            spec.id
                        ),
                        sub_mutated_files,
                        sub_ran_commands,
                    );
                }

                let _permit = sem_clone.acquire().await.unwrap();
                if cancel_sub.load(std::sync::atomic::Ordering::Relaxed) {
                    return (
                        format!(
                            "[SUBAGENT id=\"{}\" status=\"CANCELLED\"] Subtask cancelled by user.",
                            spec.id
                        ),
                        sub_mutated_files,
                        sub_ran_commands,
                    );
                }

                let active_now = max_allowed.saturating_sub(sem_clone.available_permits());

                app_clone.emit(
                    AgentStreamEvent::SubagentStatus {
                        id: spec.id.clone(),
                        role: spec.role,
                        model: model_name.clone(),
                        title: spec.title.clone(),
                        state: SubagentRunState::Running,
                        thought: format!("Running subtask: {}", spec.instructions),
                        output_preview: "Starting subtask...".to_string(),
                        active_workers: active_now,
                        max_allowed_workers: max_allowed,
                    },
                );

                // Optional context file pre-load for the subagent
                let file_context = if let Some(ref rel_path) = spec.target_path {
                    if let Ok(resolved) =
                        sandbox_clone.validate_path_in_workspace(Path::new(rel_path))
                    {
                        fs::read_to_string(resolved)
                            .ok()
                            .map(|c| c.chars().take(8000).collect::<String>())
                            .unwrap_or_default()
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };

                let sub_system_prompt = concat!(
                    "You are a fast, specialized Oxide Subagent executing a focused subtask inside the workspace. ",
                    "Begin each turn with a brief `<think>...</think>` explanation of your next step, ",
                    "then output a single ```json ... ``` block with one of these actions:\n",
                    "- `{\"action\": \"write_file\", \"path\": \"relative/path\", \"content\": \"...\"}`\n",
                    "- `{\"action\": \"create_directory\", \"path\": \"relative/dir\"}`\n",
                    "- `{\"action\": \"read_file\", \"path\": \"relative/path\"}`\n",
                    "- `{\"action\": \"list_dir\", \"path\": \".\"}`\n",
                    "- `{\"action\": \"run_command\", \"command\": \"...\", \"working_dir\": \"optional/subdir\"}`\n",
                    "- `{\"action\": \"done\", \"summary\": \"concise 1-2 sentence summary of what was created/verified\"}`\n",
                    "STRICT SCOPE RULE: Follow the Original User Request and Lead Architect Instructions EXACTLY. NEVER invent extra languages, frameworks, or hello-world files (never create unsolicited Cargo.toml, package.json, or .py files). Only create/edit the exact files required.\n",
                    "Strictly access ONLY files inside the active project folder (Workspace Root). Never reinstall tools already listed in [DETECTED_SYSTEM_TOOLCHAINS].\n",
                    "You have up to 5 tool steps. Always write real files on disk and verify them when applicable, then call `done`."
                );

                let toolchains_summary = &crate::security::discover_system_toolchains().summary_block;
                let mut sub_messages = vec![
                    ChatMessage::system(sub_system_prompt),
                    ChatMessage::user(format!(
                        "Workspace Root: {}\nOriginal User Request: {}\nSubtask Role: {:?}\nSubtask Title: {}\nLead Architect Instructions: {}\n{}\n{}\n{}",
                        sandbox_clone.canonical_root().display(),
                        orig_prompt,
                        spec.role,
                        spec.title,
                        spec.instructions,
                        toolchains_summary,
                        GLOBAL_TOOLCHAIN_SKILLS,
                        if file_context.is_empty() {
                            String::new()
                        } else {
                            format!("\nTarget File Content:\n{}", file_context)
                        }
                    )),
                ];

                let mut final_summary = String::new();
                let mut last_thought = String::from("Executing subtask...");

                for sub_step in 1..=MAX_SUBAGENT_STEPS {
                    if cancel_sub.load(std::sync::atomic::Ordering::Relaxed) {
                        return (
                            format!(
                                "[SUBAGENT id=\"{}\" status=\"CANCELLED\"] Subtask cancelled by user.",
                                spec.id
                            ),
                            sub_mutated_files,
                            sub_ran_commands,
                        );
                    }

                    let app_sub_stream = app_clone.clone();
                    let sub_stream_id = spec.id.clone();
                    let sub_stream_role = spec.role;
                    let sub_stream_model = model_name.clone();
                    let sub_stream_title = spec.title.clone();
                    let sub_stream_instructions = spec.instructions.clone();
                    let sub_acc = Arc::new(std::sync::Mutex::new(String::new()));
                    let sub_acc_clone = sub_acc.clone();
                    let cancel_sub_stream = cancel_sub.clone();

                    let sub_token_cb = Arc::new(move |t: &str| {
                        if cancel_sub_stream.load(std::sync::atomic::Ordering::Relaxed) {
                            return;
                        }

                        let text = if let Ok(mut guard) = sub_acc_clone.lock() {
                            guard.push_str(t);
                            guard.clone()
                        } else {
                            String::new()
                        };

                        let thought = Self::extract_think_tag(&text)
                            .unwrap_or_else(|| format!("Step {}/{}: {}", sub_step, MAX_SUBAGENT_STEPS, sub_stream_instructions));
                        let preview = Self::clean_subagent_preview(
                            &text,
                            &format!("Step {}/{}: executing...", sub_step, MAX_SUBAGENT_STEPS),
                        );

                        app_sub_stream.emit(
                            AgentStreamEvent::SubagentStatus {
                                id: sub_stream_id.clone(),
                                role: sub_stream_role,
                                model: sub_stream_model.clone(),
                                title: sub_stream_title.clone(),
                                state: SubagentRunState::Running,
                                thought,
                                output_preview: preview,
                                active_workers: active_now,
                                max_allowed_workers: max_allowed,
                            },
                        );
                    });

                    let output = match router_clone
                        .stream_for_role(spec.role, &sub_messages, sub_token_cb)
                        .await
                    {
                        Ok((_prov, out)) => out,
                        Err(e) => {
                            app_clone.emit(
                                AgentStreamEvent::SubagentStatus {
                                    id: spec.id.clone(),
                                    role: spec.role,
                                    model: model_name.clone(),
                                    title: spec.title.clone(),
                                    state: SubagentRunState::Failed,
                                    thought: format!("Subagent error: {}", e),
                                    output_preview: Self::truncate_preview(&e.to_string(), 140),
                                    active_workers: active_now.saturating_sub(1),
                                    max_allowed_workers: max_allowed,
                                },
                            );
                            return (
                                format!("[SUBAGENT id=\"{}\" status=\"FAILED\"] {}", spec.id, e),
                                sub_mutated_files,
                                sub_ran_commands,
                            );
                        }
                    };

                    if cancel_sub.load(std::sync::atomic::Ordering::Relaxed) {
                        return (
                            format!(
                                "[SUBAGENT id=\"{}\" status=\"CANCELLED\"] Subtask cancelled by user.",
                                spec.id
                            ),
                            sub_mutated_files,
                            sub_ran_commands,
                        );
                    }

                    if let Some(t) = Self::extract_think_tag(&output) {
                        last_thought = t;
                    }
                    sub_messages.push(ChatMessage::assistant(output.clone()));

                    match Self::extract_subagent_action(&output) {
                        Some(SubagentToolAction::WriteFile { path, content }) => {
                            let tool_msg = match sandbox_clone.validate_path_in_workspace(Path::new(&path)) {
                                Ok(resolved) => {
                                    if resolved.is_file() {
                                        if let Ok(old) = fs::read_to_string(&resolved) {
                                            let capped: String = old.chars().take(65_536).collect();
                                            app_clone.emit(AgentStreamEvent::FileSnapshot {
                                                path: path.clone(),
                                                before_content: capped,
                                            });
                                        }
                                    }
                                    if let Some(parent) = resolved.parent() {
                                        let _ = fs::create_dir_all(parent);
                                    }
                                    match fs::write(&resolved, &content) {
                                        Ok(()) => {
                                            sub_mutated_files.push(path.clone());
                                            app_clone.emit(AgentStreamEvent::FileChange {
                                                step,
                                                operation: "write".to_string(),
                                                path: path.clone(),
                                                detail: format!("Created/updated by {:?}", spec.role),
                                            });
                                            app_clone.emit(AgentStreamEvent::SubagentStatus {
                                                id: spec.id.clone(),
                                                role: spec.role,
                                                model: model_name.clone(),
                                                title: spec.title.clone(),
                                                state: SubagentRunState::Running,
                                                thought: last_thought.clone(),
                                                output_preview: Self::truncate_preview(&format!("Wrote {}", path), 140),
                                                active_workers: active_now,
                                                max_allowed_workers: max_allowed,
                                            });
                                            format!("[FILE_WRITTEN path=\"{}\"] Wrote {} bytes.", path, content.len())
                                        }
                                        Err(e) => format!("[TOOL_ERROR path=\"{}\"] Failed to write file: {}", path, e),
                                    }
                                }
                                Err(e) => format!("[TOOL_ERROR path=\"{}\"] {}", path, e),
                            };
                            sub_messages.push(ChatMessage::tool(tool_msg));
                        }
                        Some(SubagentToolAction::CreateDirectory { path }) => {
                            let tool_msg = match sandbox_clone.validate_path_in_workspace(Path::new(&path)) {
                                Ok(resolved) => match fs::create_dir_all(&resolved) {
                                    Ok(()) => {
                                        app_clone.emit(AgentStreamEvent::FileChange {
                                            step,
                                            operation: "create_dir".to_string(),
                                            path: path.clone(),
                                            detail: format!("Directory created by {:?}", spec.role),
                                        });
                                        app_clone.emit(AgentStreamEvent::SubagentStatus {
                                            id: spec.id.clone(),
                                            role: spec.role,
                                            model: model_name.clone(),
                                            title: spec.title.clone(),
                                            state: SubagentRunState::Running,
                                            thought: last_thought.clone(),
                                            output_preview: Self::truncate_preview(&format!("Created dir {}", path), 140),
                                            active_workers: active_now,
                                            max_allowed_workers: max_allowed,
                                        });
                                        format!("[DIR_CREATED path=\"{}\"]", path)
                                    }
                                    Err(e) => format!("[TOOL_ERROR path=\"{}\"] Failed to create dir: {}", path, e),
                                },
                                Err(e) => format!("[TOOL_ERROR path=\"{}\"] {}", path, e),
                            };
                            sub_messages.push(ChatMessage::tool(tool_msg));
                        }
                        Some(SubagentToolAction::ReadFile { path }) => {
                            let tool_msg = match sandbox_clone.validate_path_in_workspace(Path::new(&path)) {
                                Ok(resolved) => match fs::read_to_string(&resolved) {
                                    Ok(data) => {
                                        let capped: String = data.chars().take(12_000).collect();
                                        format!("[FILE_CONTENT path=\"{}\"]\n{}\n[/FILE_CONTENT]", path, capped)
                                    }
                                    Err(e) => format!("[TOOL_ERROR path=\"{}\"] {}", path, e),
                                },
                                Err(e) => format!("[TOOL_ERROR path=\"{}\"] {}", path, e),
                            };
                            sub_messages.push(ChatMessage::tool(tool_msg));
                        }
                        Some(SubagentToolAction::ListDir { path }) => {
                            let tool_msg = match sandbox_clone.validate_path_in_workspace(Path::new(&path)) {
                                Ok(resolved) => {
                                    let mut entries = Vec::new();
                                    if let Ok(rd) = fs::read_dir(&resolved) {
                                        for entry in rd.flatten() {
                                            let name = entry.file_name().to_string_lossy().to_string();
                                            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                                            entries.push(if is_dir {
                                                format!("[DIR]  {}", name)
                                            } else {
                                                format!("[FILE] {}", name)
                                            });
                                        }
                                    }
                                    entries.sort();
                                    format!("[DIR_LISTING path=\"{}\"]\n{}\n[/DIR_LISTING]", path, entries.join("\n"))
                                }
                                Err(e) => format!("[TOOL_ERROR path=\"{}\"] {}", path, e),
                            };
                            sub_messages.push(ChatMessage::tool(tool_msg));
                        }
                        Some(SubagentToolAction::RunCommand { command, working_dir }) => {
                            if let Some(mismatch) = Self::manifest_mismatch_reason(
                                sandbox_clone.canonical_root(),
                                &command,
                            ) {
                                sub_messages.push(ChatMessage::tool(format!(
                                    "[MANIFEST_MISMATCH] {}",
                                    mismatch
                                )));
                                continue;
                            }
                            let norm_cmd = command.trim().to_lowercase();
                            let attempt_num = {
                                let mut guard = shared_attempts.lock().await;
                                let count = guard.entry(norm_cmd.clone()).or_insert(0);
                                if *count >= 2 {
                                    sub_messages.push(ChatMessage::tool(format!(
                                        "[MAX_RETRIES_REACHED] Command `{}` has already been attempted 2 times in this session. Do NOT run it again.",
                                        command
                                    )));
                                    continue;
                                }
                                *count += 1;
                                *count
                            };

                            let exec = BoundedTerminalExecutor::new(sandbox_clone.clone());
                            let sub_dir = working_dir
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(Path::new);
                            let tool_msg = match exec.execute(&command, sub_dir).await {
                                Ok(exec_result) => {
                                    sub_ran_commands.push(format!("{} (exit: {})", command, exec_result.exit_code));
                                    let mut obs = exec_result.to_agent_observation();
                                    if !exec_result.succeeded && attempt_num >= 2 {
                                        obs.push_str(
                                            "\n[MAX_RETRIES_REACHED] This identical command has failed 2 times. Do NOT retry it again.",
                                        );
                                    }
                                    app_clone.emit(AgentStreamEvent::TerminalOutput {
                                        step,
                                        result: exec_result.clone(),
                                    });
                                    app_clone.emit(AgentStreamEvent::SubagentStatus {
                                        id: spec.id.clone(),
                                        role: spec.role,
                                        model: model_name.clone(),
                                        title: spec.title.clone(),
                                        state: SubagentRunState::Running,
                                        thought: last_thought.clone(),
                                        output_preview: Self::truncate_preview(
                                            &format!("Ran: {} (exit {})", command, exec_result.exit_code),
                                            140,
                                        ),
                                        active_workers: active_now,
                                        max_allowed_workers: max_allowed,
                                    });
                                    obs
                                }
                                Err(crate::error::OxideError::SecurityViolation(reason)) => {
                                    app_clone.emit(AgentStreamEvent::TerminalOutput {
                                        step,
                                        result: CommandExecutionResult {
                                            program: command.clone(),
                                            args: Vec::new(),
                                            working_dir: sandbox_clone.canonical_root().to_string_lossy().to_string(),
                                            exit_code: -1,
                                            stdout: String::new(),
                                            stderr: reason.clone(),
                                            duration_ms: 0,
                                            succeeded: false,
                                            truncated: false,
                                        },
                                    });
                                    app_clone.emit(AgentStreamEvent::SubagentStatus {
                                        id: spec.id.clone(),
                                        role: spec.role,
                                        model: model_name.clone(),
                                        title: spec.title.clone(),
                                        state: SubagentRunState::Failed,
                                        thought: format!("Command blocked by CommandPolicy: {}", command),
                                        output_preview: Self::truncate_preview(
                                            &format!("Blocked: {} ({})", command, reason),
                                            140,
                                        ),
                                        active_workers: active_now.saturating_sub(1),
                                        max_allowed_workers: max_allowed,
                                    });
                                    return (
                                        format!(
                                            "[SUBAGENT id=\"{}\" status=\"BLOCKED\"] Command Blocked: `{}` — {}",
                                            spec.id, command, reason
                                        ),
                                        sub_mutated_files,
                                        sub_ran_commands,
                                    );
                                }
                                Err(e) => {
                                    let err_msg = e.to_string();
                                    app_clone.emit(AgentStreamEvent::TerminalOutput {
                                        step,
                                        result: CommandExecutionResult {
                                            program: command.clone(),
                                            args: Vec::new(),
                                            working_dir: sandbox_clone.canonical_root().to_string_lossy().to_string(),
                                            exit_code: -1,
                                            stdout: String::new(),
                                            stderr: err_msg.clone(),
                                            duration_ms: 0,
                                            succeeded: false,
                                            truncated: false,
                                        },
                                    });
                                    format!("[TOOL_ERROR] Command failed (attempt {}/2): {}", attempt_num, err_msg)
                                }
                            };
                            sub_messages.push(ChatMessage::tool(tool_msg));
                        }
                        Some(SubagentToolAction::Done { summary }) => {
                            final_summary = if summary.trim().is_empty() {
                                Self::clean_subagent_preview(&output, "Completed subtask.")
                            } else {
                                summary.trim().to_string()
                            };
                            break;
                        }
                        None => {
                            final_summary = Self::clean_subagent_preview(&output, "Completed subtask.");
                            break;
                        }
                    }
                }

                if final_summary.is_empty() {
                    final_summary = format!(
                        "Completed {} step(s); modified {} file(s), ran {} command(s).",
                        MAX_SUBAGENT_STEPS,
                        sub_mutated_files.len(),
                        sub_ran_commands.len()
                    );
                }

                let preview = Self::truncate_preview(&final_summary, 140);
                app_clone.emit(
                    AgentStreamEvent::SubagentStatus {
                        id: spec.id.clone(),
                        role: spec.role,
                        model: model_name.clone(),
                        title: spec.title.clone(),
                        state: SubagentRunState::Completed,
                        thought: last_thought,
                        output_preview: preview,
                        active_workers: active_now.saturating_sub(1),
                        max_allowed_workers: max_allowed,
                    },
                );

                let result_text = format!(
                    "[SUBAGENT id=\"{}\" role=\"{:?}\" model=\"{}\" status=\"COMPLETED\" files_mutated=\"{}\" commands_run=\"{}\"]\n{}\n[/SUBAGENT]",
                    spec.id,
                    spec.role,
                    model_name,
                    sub_mutated_files.len(),
                    sub_ran_commands.len(),
                    final_summary
                );
                (result_text, sub_mutated_files, sub_ran_commands)
            });

            handles.push(handle);
        }

        let mut outputs = Vec::new();
        let mut mutated_files = Vec::new();
        let mut executed_commands = Vec::new();
        for h in handles {
            if let Ok((res, files, cmds)) = h.await {
                outputs.push(res);
                mutated_files.extend(files);
                executed_commands.extend(cmds);
            }
        }
        (outputs, mutated_files, executed_commands)
    }

    fn search_in_workspace(&self, query: &str) -> Vec<String> {
        let mut results = Vec::new();
        let root = self.sandbox.canonical_root();
        Self::walk_and_search(root, root, query, &mut results);
        results
    }

    fn walk_and_search(root: &Path, dir: &Path, query: &str, results: &mut Vec<String>) {
        if results.len() >= 60 {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if results.len() >= 60 {
                return;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name == ".git" || name == "node_modules" || name == "target" || name == "dist" {
                continue;
            }
            if path.is_dir() {
                Self::walk_and_search(root, &path, query, results);
            } else if let Ok(content) = fs::read_to_string(&path) {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
                for (idx, line) in content.lines().enumerate() {
                    if line.contains(query) {
                        results.push(format!("{}:{}: {}", rel, idx + 1, line.trim()));
                        if results.len() >= 60 {
                            break;
                        }
                    }
                }
            }
        }
    }

    fn emit_event(&self, app: &AgentEmitter, event: AgentStreamEvent) {
        app.emit(event);
    }

    fn extract_think_tag(text: &str) -> Option<String> {
        if let Some(start) = text.find("<think>") {
            let after = &text[start + 7..];
            let end = after.find("</think>").unwrap_or(after.len());
            let cleaned = after[..end].trim().to_string();
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        } else if let Some(end) = text.find("</think>") {
            let before = text[..end].trim().to_string();
            if !before.is_empty() {
                return Some(before);
            }
        }
        None
    }

    fn normalize_action_json(val: &serde_json::Value) -> Option<AgentToolAction> {
        if let Ok(action) = serde_json::from_value::<AgentToolAction>(val.clone()) {
            return Some(action);
        }
        if let Some(obj) = val.as_object() {
            let mut flattened = serde_json::Map::new();
            if let Some(thought) = obj.get("thought") {
                flattened.insert("thought".to_string(), thought.clone());
            }
            if let Some(plan) = obj.get("plan") {
                flattened.insert("plan".to_string(), plan.clone());
            }
            if let Some(act_obj) = obj.get("action").and_then(|a| a.as_object()) {
                if let Some(act_type) = act_obj.get("type").or_else(|| act_obj.get("name")).and_then(|t| t.as_str()) {
                    flattened.insert("action".to_string(), serde_json::Value::String(act_type.to_string()));
                    for (k, v) in act_obj {
                        if k != "type" && k != "name" {
                            flattened.insert(k.clone(), v.clone());
                        }
                    }
                }
            } else if let Some(tool_name) = obj.get("tool").and_then(|t| t.as_str()) {
                flattened.insert("action".to_string(), serde_json::Value::String(tool_name.to_string()));
                for (k, v) in obj {
                    if k != "tool" {
                        flattened.insert(k.clone(), v.clone());
                    }
                }
            }
            if let Ok(action) = serde_json::from_value::<AgentToolAction>(serde_json::Value::Object(flattened)) {
                return Some(action);
            }
        }
        None
    }

    fn extract_tool_action(text: &str) -> Option<AgentToolAction> {
        if let Some(start_idx) = text.find("```json") {
            let after_fence = &text[start_idx + 7..];
            if let Some(end_idx) = after_fence.find("```") {
                let json_slice = after_fence[..end_idx].trim();
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_slice) {
                    if let Some(action) = Self::normalize_action_json(&val) {
                        return Some(action);
                    }
                }
            }
        } else if let Some(start_idx) = text.find("```") {
            let after_fence = &text[start_idx + 3..];
            if let Some(end_idx) = after_fence.find("```") {
                let json_slice = after_fence[..end_idx].trim();
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_slice) {
                    if let Some(action) = Self::normalize_action_json(&val) {
                        return Some(action);
                    }
                }
            }
        }

        if let (Some(first_brace), Some(last_brace)) = (text.find('{'), text.rfind('}')) {
            if last_brace > first_brace {
                let json_slice = text[first_brace..=last_brace].trim();
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_slice) {
                    if let Some(action) = Self::normalize_action_json(&val) {
                        return Some(action);
                    }
                }
            }
        }

        None
    }

    fn extract_visible_prose(buf: &str) -> String {
        // 1. Strip <think>...</think> blocks and any unclosed <think>... tail
        let mut no_think = String::with_capacity(buf.len());
        let mut rest = buf;
        while let Some(start) = rest.find("<think>") {
            no_think.push_str(&rest[..start]);
            let after = &rest[start + 7..];
            if let Some(end) = after.find("</think>") {
                rest = &after[end + 8..];
            } else {
                rest = "";
                break;
            }
        }
        no_think.push_str(rest);
        if !buf.contains("<think>") {
            if let Some(end) = no_think.find("</think>") {
                no_think = no_think[end + 8..].to_string();
            }
        }

        // 2. Strip ```json ... ``` blocks and any unclosed ```json... tail
        let mut no_json_fence = String::with_capacity(no_think.len());
        let mut r = no_think.as_str();
        while let Some(start) = r.find("```json") {
            no_json_fence.push_str(&r[..start]);
            let after = &r[start + 7..];
            if let Some(end) = after.find("```") {
                r = &after[end + 3..];
            } else {
                r = "";
                break;
            }
        }
        no_json_fence.push_str(r);

        // 3. Strip leading or trailing raw JSON action objects ({ ... })
        let mut cleaned = Self::strip_leading_trailing_json_objects(&no_json_fence);

        // 4. Hold back any partial <think> or ```json prefix at the very end
        const PARTIAL_PREFIXES: &[&str] = &[
            "<think>",
            "```json",
        ];
        for full_tag in PARTIAL_PREFIXES {
            for len in (1..full_tag.len()).rev() {
                let prefix = &full_tag[..len];
                if cleaned.ends_with(prefix) {
                    let new_len = cleaned.len() - prefix.len();
                    cleaned.truncate(new_len);
                    break;
                }
            }
        }

        cleaned.trim_start().to_string()
    }

    fn find_matching_brace(s: &str, open_idx: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut in_str = false;
        let mut escaped = false;
        for (offset, ch) in s[open_idx..].char_indices() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
                continue;
            }
            match ch {
                '"' => in_str = true,
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(open_idx + offset);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn strip_leading_trailing_json_objects(input: &str) -> String {
        let mut s = input.trim_start();

        // Strip leading JSON object(s)
        while s.starts_with('{') {
            if let Some(end_idx) = Self::find_matching_brace(s, 0) {
                let candidate = &s[..=end_idx];
                if serde_json::from_str::<Value>(candidate).is_ok()
                    || candidate.contains("\"action\"")
                    || candidate.contains("\"thought\"")
                {
                    s = s[end_idx + 1..].trim_start();
                    continue;
                }
                break;
            } else {
                // Unclosed leading JSON object still streaming
                return String::new();
            }
        }

        // Strip trailing JSON action object (closed or unclosed)
        let mut cut_at: Option<usize> = None;
        for (idx, ch) in s.char_indices() {
            if ch != '{' {
                continue;
            }
            let prev_ok = idx == 0
                || s[..idx].ends_with('\n')
                || s[..idx].chars().all(|c| c.is_whitespace());
            if !prev_ok {
                continue;
            }
            if let Some(end_idx) = Self::find_matching_brace(s, idx) {
                let tail_after = s[end_idx + 1..].trim();
                let candidate = &s[idx..=end_idx];
                if tail_after.is_empty()
                    && (candidate.contains("\"action\"")
                        || serde_json::from_str::<Value>(candidate)
                            .map(|v| v.get("action").is_some())
                            .unwrap_or(false))
                {
                    cut_at = Some(idx);
                    break;
                }
            } else {
                // Unclosed trailing '{' at start of line or end of buffer:
                // hold back if it looks like JSON (starts with '{' + whitespace/quote or is at end)
                let after = s[idx + 1..].trim_start();
                if after.is_empty() || after.starts_with('"') {
                    cut_at = Some(idx);
                    break;
                }
            }
        }

        if let Some(idx) = cut_at {
            s[..idx].to_string()
        } else {
            s.to_string()
        }
    }

    fn truncate_preview(text: &str, max_chars: usize) -> String {
        let single_line: String = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let count = single_line.chars().count();
        if count <= max_chars {
            single_line
        } else if max_chars > 3 {
            let mut out: String = single_line.chars().take(max_chars - 3).collect();
            out.push_str("...");
            out
        } else {
            single_line.chars().take(max_chars).collect()
        }
    }

    fn clean_subagent_preview(text: &str, fallback: &str) -> String {
        let mut prose = Self::extract_visible_prose(text);
        // Also strip any generic ``` ... ``` code blocks (not just ```json)
        let mut no_code = String::with_capacity(prose.len());
        let mut r = prose.as_str();
        while let Some(start) = r.find("```") {
            no_code.push_str(&r[..start]);
            let after = &r[start + 3..];
            if let Some(end) = after.find("```") {
                r = &after[end + 3..];
            } else {
                r = "";
                break;
            }
        }
        no_code.push_str(r);
        prose = no_code.trim().to_string();

        if prose.is_empty() {
            Self::truncate_preview(fallback, 140)
        } else {
            Self::truncate_preview(&prose, 140)
        }
    }

    fn extract_subagent_action(text: &str) -> Option<SubagentToolAction> {
        if let Some(start_idx) = text.find("```json") {
            let after_fence = &text[start_idx + 7..];
            if let Some(end_idx) = after_fence.find("```") {
                let json_slice = after_fence[..end_idx].trim();
                if let Ok(action) = serde_json::from_str::<SubagentToolAction>(json_slice) {
                    return Some(action);
                }
            }
        }
        if let Some(start_idx) = text.find("```") {
            let after_fence = &text[start_idx + 3..];
            if let Some(end_idx) = after_fence.find("```") {
                let json_slice = after_fence[..end_idx].trim();
                if let Ok(action) = serde_json::from_str::<SubagentToolAction>(json_slice) {
                    return Some(action);
                }
            }
        }
        if let (Some(first_brace), Some(last_brace)) = (text.find('{'), text.rfind('}')) {
            if last_brace > first_brace {
                let json_slice = text[first_brace..=last_brace].trim();
                if let Ok(action) = serde_json::from_str::<SubagentToolAction>(json_slice) {
                    return Some(action);
                }
            }
        }
        None
    }

    fn build_preflight_workspace_scan(root: &Path) -> PreflightScan {
        let mut manifests = Vec::new();
        let mut has_py = false;
        let mut has_cpp = false;
        let mut has_rs = false;
        let mut has_js_ts = false;
        let mut tree_entries = Vec::new();

        fn walk_shallow(
            base: &Path,
            dir: &Path,
            depth: usize,
            manifests: &mut Vec<String>,
            has_py: &mut bool,
            has_cpp: &mut bool,
            has_rs: &mut bool,
            has_js_ts: &mut bool,
            tree_entries: &mut Vec<String>,
        ) {
            if depth > 2 || tree_entries.len() >= 60 {
                return;
            }
            let Ok(rd) = fs::read_dir(dir) else {
                return;
            };
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());

            for entry in entries {
                if tree_entries.len() >= 60 {
                    break;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if matches!(
                    name.as_str(),
                    ".git" | "node_modules" | "target" | "dist" | ".next" | "build" | "__pycache__"
                ) {
                    continue;
                }
                let path = entry.path();
                let rel = path
                    .strip_prefix(base)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if is_dir {
                    tree_entries.push(format!("[DIR]  {}/", rel));
                    walk_shallow(
                        base,
                        &path,
                        depth + 1,
                        manifests,
                        has_py,
                        has_cpp,
                        has_rs,
                        has_js_ts,
                        tree_entries,
                    );
                } else {
                    tree_entries.push(format!("[FILE] {}", rel));
                    if depth == 0
                        && matches!(
                            name.as_str(),
                            "package.json"
                                | "Cargo.toml"
                                | "pyproject.toml"
                                | "requirements.txt"
                                | "CMakeLists.txt"
                                | "Makefile"
                        )
                    {
                        manifests.push(name.clone());
                    }
                    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                        match ext.to_ascii_lowercase().as_str() {
                            "py" => *has_py = true,
                            "cpp" | "cc" | "cxx" | "c" | "hpp" | "h" => *has_cpp = true,
                            "rs" => *has_rs = true,
                            "ts" | "tsx" | "js" | "jsx" => *has_js_ts = true,
                            _ => {}
                        }
                    }
                }
            }
        }

        walk_shallow(
            root,
            root,
            0,
            &mut manifests,
            &mut has_py,
            &mut has_cpp,
            &mut has_rs,
            &mut has_js_ts,
            &mut tree_entries,
        );

        let runtimes: Vec<String> = crate::security::discover_system_toolchains()
            .tools
            .iter()
            .map(|t| t.name.to_string())
            .collect();

        let mut langs = Vec::new();
        if has_py {
            langs.push("Python");
        }
        if has_cpp {
            langs.push("C/C++");
        }
        if has_rs {
            langs.push("Rust");
        }
        if has_js_ts {
            langs.push("JS/TS");
        }

        let summary = format!(
            "[PREFLIGHT_WORKSPACE_SCAN]\nManifests: {}\nLanguages: {}\nAvailable Runtimes/Compilers: {}\nDirectory Tree ({} entries):\n{}\n[/PREFLIGHT_WORKSPACE_SCAN]",
            if manifests.is_empty() {
                "none (empty or standalone files)".to_string()
            } else {
                manifests.join(", ")
            },
            if langs.is_empty() {
                "none detected yet".to_string()
            } else {
                langs.join(", ")
            },
            if runtimes.is_empty() {
                "none detected".to_string()
            } else {
                runtimes.join(", ")
            },
            tree_entries.len(),
            if tree_entries.is_empty() {
                "(empty directory)".to_string()
            } else {
                tree_entries.join("\n")
            }
        );

        PreflightScan { summary }
    }

    /// Checks whether a build/verification command contradicts the actual workspace manifests/files.
    fn manifest_mismatch_reason(root: &Path, command: &str) -> Option<String> {
        let lower = command.trim().to_lowercase();
        if (lower.starts_with("npm ") || lower.starts_with("pnpm ") || lower.starts_with("yarn "))
            && (lower.contains(" run ") || lower.contains(" build") || lower.contains(" test"))
            && !root.join("package.json").is_file()
        {
            return Some(
                "Skipped npm/yarn/pnpm build/test command because no package.json exists in the active project root."
                    .to_string(),
            );
        }
        if lower.starts_with("cargo ") && !root.join("Cargo.toml").is_file() {
            return Some(
                "Skipped cargo command because no Cargo.toml exists in the active project root."
                    .to_string(),
            );
        }
        if (lower.starts_with("python ") || lower.starts_with("python3 "))
            && !Self::workspace_has_extension(root, &["py"])
        {
            return Some(
                "Skipped python command because no .py files exist in the active project."
                    .to_string(),
            );
        }
        if (lower.starts_with("g++ ") || lower.starts_with("clang++ "))
            && !Self::workspace_has_extension(root, &["cpp", "cc", "cxx"])
        {
            return Some(
                "Skipped C++ compiler command because no .cpp/.cc/.cxx files exist in the active project."
                    .to_string(),
            );
        }
        None
    }

    fn workspace_has_extension(root: &Path, exts: &[&str]) -> bool {
        fn scan(dir: &Path, depth: usize, exts: &[&str]) -> bool {
            if depth > 3 {
                return false;
            }
            let Ok(rd) = fs::read_dir(dir) else {
                return false;
            };
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if matches!(
                    name.as_str(),
                    ".git" | "node_modules" | "target" | "dist" | "__pycache__"
                ) {
                    continue;
                }
                let path = entry.path();
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    if scan(&path, depth + 1, exts) {
                        return true;
                    }
                } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    let lower = ext.to_ascii_lowercase();
                    if exts.iter().any(|e| *e == lower) {
                        return true;
                    }
                }
            }
            false
        }
        scan(root, 0, exts)
    }

    fn requires_workspace_action(prompt: &str) -> bool {
        let trimmed = prompt.trim();
        if trimmed.starts_with("/btw") || trimmed.starts_with("/plan") {
            return false;
        }
        let lower = trimmed.to_lowercase();
        lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| {
                matches!(
                    w,
                    "build"
                        | "building"
                        | "create"
                        | "creating"
                        | "generate"
                        | "generating"
                        | "write"
                        | "writing"
                        | "implement"
                        | "implementing"
                        | "code"
                        | "coding"
                        | "app"
                        | "apps"
                        | "script"
                        | "scripts"
                        | "test"
                        | "tests"
                        | "testing"
                        | "fix"
                        | "fixing"
                        | "compile"
                        | "compiling"
                        | "run"
                        | "running"
                )
            })
    }

    fn strip_unc_prefix(raw: &str) -> &str {
        if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            rest
        } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
            rest
        } else {
            raw
        }
    }

    fn strip_prefix_match<'a>(
        haystack: &'a str,
        prefix: &str,
        case_insensitive: bool,
    ) -> Option<&'a str> {
        if case_insensitive {
            let mut h_chars = haystack.char_indices();
            let mut p_chars = prefix.chars();
            let mut end_idx = 0;
            loop {
                match p_chars.next() {
                    None => return Some(&haystack[end_idx..]),
                    Some(pc) => match h_chars.next() {
                        Some((idx, hc)) if hc.to_ascii_lowercase() == pc.to_ascii_lowercase() => {
                            end_idx = idx + hc.len_utf8();
                        }
                        _ => return None,
                    },
                }
            }
        } else {
            haystack.strip_prefix(prefix)
        }
    }

    /// Normalizes a file path relative to `root` using forward slashes.
    fn to_relative_workspace_path(root: &Path, raw: &str) -> String {
        let root_str = Self::strip_unc_prefix(&root.to_string_lossy())
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();

        let mut norm_raw = Self::strip_unc_prefix(raw.trim()).replace('\\', "/");
        while let Some(stripped) = norm_raw.strip_prefix("./") {
            norm_raw = stripped.to_string();
        }

        if root_str.is_empty() {
            return norm_raw;
        }

        let case_insensitive = cfg!(windows);
        if let Some(rest) = Self::strip_prefix_match(&norm_raw, &root_str, case_insensitive) {
            if rest.is_empty() {
                return ".".to_string();
            }
            if let Some(rel) = rest.strip_prefix('/') {
                let trimmed = rel.trim_start_matches('/');
                return if trimmed.is_empty() {
                    ".".to_string()
                } else {
                    trimmed.to_string()
                };
            }
        }

        norm_raw
    }

    /// Strips `root` prefixes from a command string and normalizes relative path separators to `/`.
    fn normalize_command_for_display(root: &Path, cmd: &str) -> String {
        let clean_root = Self::strip_unc_prefix(&root.to_string_lossy())
            .trim_end_matches(['/', '\\'])
            .to_string();
        if clean_root.is_empty() {
            return cmd.to_string();
        }

        let root_fwd = clean_root.replace('\\', "/");
        let root_back = clean_root.replace('/', "\\");
        let unc_back = format!(r"\\?\{}", root_back);
        let unc_fwd = format!(r"\\?\{}", root_fwd);
        let mut prefixes = vec![unc_back, unc_fwd, root_back, root_fwd];
        prefixes.sort_by_key(|b| std::cmp::Reverse(b.len()));
        prefixes.dedup();

        let case_insensitive = cfg!(windows);
        let mut out = String::with_capacity(cmd.len());
        let mut i = 0;

        while i < cmd.len() {
            let mut matched = None;
            for pat in &prefixes {
                if let Some(rest) = Self::strip_prefix_match(&cmd[i..], pat, case_insensitive) {
                    matched = Some((pat.len(), rest));
                    break;
                }
            }

            if let Some((pat_len, rest)) = matched {
                let next_ch = rest.chars().next();
                if matches!(next_ch, Some('/') | Some('\\')) {
                    let quote_char = out.chars().last().filter(|c| *c == '"' || *c == '\'');
                    let sep_len = next_ch.map(|c| c.len_utf8()).unwrap_or(0);
                    i += pat_len + sep_len;
                    while i < cmd.len() {
                        let ch = cmd[i..].chars().next().unwrap();
                        let stop = match quote_char {
                            Some(q) => ch == q,
                            None => {
                                ch.is_whitespace()
                                    || matches!(ch, '"' | '\'' | ';' | '&' | '|' | ')')
                            }
                        };
                        if stop {
                            break;
                        }
                        out.push(if ch == '\\' { '/' } else { ch });
                        i += ch.len_utf8();
                    }
                    continue;
                } else if next_ch.is_none()
                    || next_ch.is_some_and(|c| {
                        c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '&' | '|' | ')')
                    })
                {
                    out.push('.');
                    i += pat_len;
                    continue;
                }
            }

            let ch = cmd[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }

        out
    }

    fn is_generic_summary(summary: &str) -> bool {
        let trimmed = summary.trim();
        if trimmed.is_empty() {
            return true;
        }
        let lower = trimmed.to_ascii_lowercase();
        lower == "done"
            || lower == "completed"
            || lower == "task completed"
            || lower == "completed successfully"
            || lower.contains("completed task and verified build passes")
            || lower.contains("all requested actions were executed and verified in the workspace")
            || (lower.starts_with("completed ") && lower.contains("autonomous execution steps"))
    }

    fn build_execution_report(
        &self,
        user_prompt: &str,
        actions_taken: &[String],
        mutated_files: &[String],
        executed_commands: &[String],
        raw_summary: &str,
    ) -> String {
        let root = self.sandbox.canonical_root();
        let mut normalized_files = Vec::new();
        let mut seen_files = std::collections::HashSet::new();
        for file in mutated_files {
            let rel = Self::to_relative_workspace_path(root, file);
            if !rel.is_empty() && seen_files.insert(rel.clone()) {
                normalized_files.push(rel);
            }
        }

        let normalized_commands: Vec<String> = executed_commands
            .iter()
            .map(|cmd| Self::normalize_command_for_display(root, cmd))
            .collect();

        let normalized_actions: Vec<String> = actions_taken
            .iter()
            .map(|act| Self::normalize_command_for_display(root, act))
            .collect();

        Self::format_execution_report(
            user_prompt,
            &normalized_actions,
            &normalized_files,
            &normalized_commands,
            raw_summary,
        )
    }

    fn format_execution_report(
        _user_prompt: &str,
        actions_taken: &[String],
        mutated_files: &[String],
        executed_commands: &[String],
        raw_summary: &str,
    ) -> String {
        let mut clean = raw_summary.to_string();
        if let Some(think_end) = clean.find("</think>") {
            clean = clean[think_end + 8..].to_string();
        }
        clean = clean.replace("<think>", "").replace("</think>", "");
        let clean_summary = clean.trim();

        let mut unique_files = Vec::new();
        let mut seen_files = std::collections::HashSet::new();
        for file in mutated_files {
            if seen_files.insert(file.as_str()) {
                unique_files.push(file.as_str());
            }
        }

        let mut meaningful_actions = Vec::new();
        let mut seen_actions = std::collections::HashSet::new();
        for action in actions_taken {
            let trimmed = action.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.starts_with("[Command]") {
                continue;
            }
            if !unique_files.is_empty()
                && (trimmed.starts_with("[WRITE]")
                    || trimmed.starts_with("[Subagents] Delegated"))
            {
                continue;
            }
            if seen_actions.insert(trimmed) {
                meaningful_actions.push(trimmed);
            }
        }

        let mut report = String::new();
        if Self::is_generic_summary(clean_summary) {
            let synthesized = match (unique_files.is_empty(), executed_commands.is_empty()) {
                (false, false) => format!(
                    "Updated {} workspace file(s) and ran {} verification command(s).",
                    unique_files.len(),
                    executed_commands.len()
                ),
                (false, true) => format!("Updated {} workspace file(s).", unique_files.len()),
                (true, false) => format!(
                    "Executed {} verification command(s) in the workspace.",
                    executed_commands.len()
                ),
                (true, true) if !meaningful_actions.is_empty() => {
                    format!("Completed {} workspace action(s).", meaningful_actions.len())
                }
                (true, true) => "Completed the requested workspace task.".to_string(),
            };
            report.push_str(&synthesized);
        } else {
            report.push_str(clean_summary);
        }
        report.push_str("\n\n");

        if !unique_files.is_empty() || !meaningful_actions.is_empty() {
            report.push_str("### Workspace Changes\n");
            for file in &unique_files {
                report.push_str(&format!("- `{}` (Created / Updated)\n", file));
            }
            for action in &meaningful_actions {
                report.push_str(&format!("- {}\n", action));
            }
            report.push('\n');
        }

        report.push_str("### Verification\n");
        if executed_commands.is_empty() {
            report.push_str("- No verification commands were executed.\n");
        } else {
            let mut any_failed = false;
            for entry in executed_commands {
                if let Some(idx) = entry.rfind(" (exit: ") {
                    let cmd_part = entry[..idx].trim();
                    let exit_part = entry[idx + " (exit: ".len()..].trim_end_matches(')').trim();
                    if let Ok(code) = exit_part.parse::<i32>() {
                        if code == 0 {
                            report.push_str(&format!("- `{}` - Passed (exit code 0)\n", cmd_part));
                        } else {
                            any_failed = true;
                            report.push_str(&format!(
                                "- `{}` - Failed (exit code {})\n",
                                cmd_part, code
                            ));
                        }
                        continue;
                    }
                }
                report.push_str(&format!("- `{}`\n", entry));
            }
            if any_failed {
                report.push_str(
                    "\nNote: One or more verification commands exited with a non-zero status.\n",
                );
            }
        }

        report
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum SubagentToolAction {
    WriteFile {
        path: String,
        content: String,
    },
    CreateDirectory {
        path: String,
    },
    ReadFile {
        path: String,
    },
    ListDir {
        #[serde(default = "default_dot")]
        path: String,
    },
    RunCommand {
        command: String,
        #[serde(default)]
        working_dir: Option<String>,
    },
    #[serde(alias = "complete_task")]
    Done {
        #[serde(default)]
        summary: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_prose_strips_think_and_json() {
        let only_think_and_json = "<think>Planning the call</think>\n\n```json\n{\"action\": \"delegate_subagents\", \"subtasks\": []}\n```";
        assert_eq!(AgentOrchestrator::extract_visible_prose(only_think_and_json), "");

        let unclosed_think = "<think>still thinking...";
        assert_eq!(AgentOrchestrator::extract_visible_prose(unclosed_think), "");

        let unclosed_fence = "<think>done</think>\n```json\n{\"action\": \"write_file\"";
        assert_eq!(AgentOrchestrator::extract_visible_prose(unclosed_fence), "");

        let prose_plus_trailing_json = "<think>ok</think>\nHere is the plan.\n{\n  \"action\": \"complete_task\", \"summary\": \"done\"\n}";
        assert_eq!(
            AgentOrchestrator::extract_visible_prose(prose_plus_trailing_json),
            "Here is the plan.\n"
        );

        let partial_tag = "Hello <thi";
        assert_eq!(AgentOrchestrator::extract_visible_prose(partial_tag), "Hello ");
    }

    #[test]
    fn subagent_preview_never_leaks_think_or_code() {
        let raw = "<think>secret</think>\n```json\n{\"action\":\"write_file\"}\n```";
        let preview = AgentOrchestrator::clean_subagent_preview(raw, "Writing file...");
        assert_eq!(preview, "Writing file...");

        let long_prose = "a".repeat(200);
        let capped = AgentOrchestrator::clean_subagent_preview(&long_prose, "fallback");
        assert!(capped.len() <= 140);
        assert!(capped.ends_with("..."));
    }

    #[test]
    fn subagent_action_parses_all_variants() {
        let w = "```json\n{\"action\": \"write_file\", \"path\": \"a.py\", \"content\": \"print(1)\"}\n```";
        assert!(matches!(
            AgentOrchestrator::extract_subagent_action(w),
            Some(SubagentToolAction::WriteFile { .. })
        ));

        let d = "```json\n{\"action\": \"create_directory\", \"path\": \"src/utils\"}\n```";
        assert!(matches!(
            AgentOrchestrator::extract_subagent_action(d),
            Some(SubagentToolAction::CreateDirectory { .. })
        ));

        let c = "```json\n{\"action\": \"run_command\", \"command\": \"python a.py\"}\n```";
        assert!(matches!(
            AgentOrchestrator::extract_subagent_action(c),
            Some(SubagentToolAction::RunCommand { .. })
        ));

        let done = "```json\n{\"action\": \"done\", \"summary\": \"Created a.py\"}\n```";
        assert!(matches!(
            AgentOrchestrator::extract_subagent_action(done),
            Some(SubagentToolAction::Done { .. })
        ));
    }

    #[test]
    fn workspace_action_gate_detection() {
        assert!(!AgentOrchestrator::requires_workspace_action("/btw how does this work?"));
        assert!(!AgentOrchestrator::requires_workspace_action("/plan build a new app"));
        assert!(!AgentOrchestrator::requires_workspace_action("What is Rust ownership?"));
        assert!(AgentOrchestrator::requires_workspace_action("Build a snake game in Python"));
        assert!(AgentOrchestrator::requires_workspace_action("Write unit tests and run them"));
        assert!(AgentOrchestrator::requires_workspace_action("Fix the compile error in main.rs"));
    }

    #[test]
    fn execution_report_includes_files_and_commands() {
        let report = AgentOrchestrator::format_execution_report(
            "Build app",
            &[
                "[WRITE] Created/Wrote file `main.py`".to_string(),
                "[Subagents] Delegated 2 parallel subagent task(s)".to_string(),
            ],
            &["main.py".to_string(), "main.py".to_string()],
            &[
                "python main.py (exit: 0)".to_string(),
                "pytest (exit: 1)".to_string(),
            ],
            "Built and verified main.py.",
        );
        assert!(report.starts_with("Built and verified main.py."));
        assert!(!report.contains("### [REPORT] Execution Report"));
        assert!(!report.contains("**Request**:"));
        assert!(report.contains("### Workspace Changes"));
        assert!(report.contains("- `main.py` (Created / Updated)"));
        assert_eq!(report.matches("- `main.py` (Created / Updated)").count(), 1);
        assert!(!report.contains("Delegated 2 parallel subagent task(s)"));
        assert!(report.contains("### Verification"));
        assert!(report.contains("- `python main.py` - Passed (exit code 0)"));
        assert!(report.contains("- `pytest` - Failed (exit code 1)"));
        assert!(report.contains("non-zero status"));
    }

    #[test]
    fn execution_report_synthesizes_generic_summary_and_empty_verification() {
        let report = AgentOrchestrator::format_execution_report(
            "Build app",
            &[],
            &["src/lib.rs".to_string()],
            &[],
            "Completed task and verified build passes",
        );
        assert!(!report.contains("Completed task and verified build passes"));
        assert!(report.starts_with("Updated 1 workspace file(s)."));
        assert!(report.contains("- `src/lib.rs` (Created / Updated)"));
        assert!(report.contains("### Verification"));
        assert!(report.contains("- No verification commands were executed."));
    }

    #[test]
    fn path_and_command_normalization_strips_workspace_root() {
        let root = Path::new(r"\\?\C:\Users\dev\Oxide");
        assert_eq!(
            AgentOrchestrator::to_relative_workspace_path(
                root,
                r"C:\Users\dev\Oxide\python_test_app\test_app.py"
            ),
            "python_test_app/test_app.py"
        );
        assert_eq!(
            AgentOrchestrator::to_relative_workspace_path(
                root,
                r"\\?\c:\users\dev\oxide\src\main.rs"
            ),
            "src/main.rs"
        );
        assert_eq!(
            AgentOrchestrator::to_relative_workspace_path(
                root,
                r"C:\Users\dev\Oxide2\other.py"
            ),
            "C:/Users/dev/Oxide2/other.py"
        );
        assert_eq!(
            AgentOrchestrator::normalize_command_for_display(
                root,
                r"python C:\Users\dev\Oxide\python_test_app\test_app.py (exit: 0)"
            ),
            "python python_test_app/test_app.py (exit: 0)"
        );
        assert_eq!(
            AgentOrchestrator::normalize_command_for_display(
                root,
                "python C:/Users/dev/Oxide/python_test_app/test_app.py"
            ),
            "python python_test_app/test_app.py"
        );
    }

    #[test]
    fn manifest_mismatch_blocks_unmatched_build_commands() {
        let tmp = std::env::temp_dir().join("oxide_manifest_mismatch_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("main.py"), "print('hi')").unwrap();

        assert!(AgentOrchestrator::manifest_mismatch_reason(&tmp, "npm run build").is_some());
        assert!(AgentOrchestrator::manifest_mismatch_reason(&tmp, "cargo check").is_some());
        assert!(AgentOrchestrator::manifest_mismatch_reason(&tmp, "g++ main.cpp").is_some());
        assert!(AgentOrchestrator::manifest_mismatch_reason(&tmp, "python main.py").is_none());

        let _ = fs::remove_dir_all(&tmp);
    }
}

struct PreflightScan {
    summary: String,
}
