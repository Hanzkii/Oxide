pub mod command_center;
pub mod model_hub;
pub mod settings_view;
pub mod sidebars;
pub mod state;
pub mod terminal_view;
pub mod theme;

use crate::commands::workspace::WorkspaceFileEntry;
use crate::error::OxideResult;
use crate::gui::command_center::{CommandCenterView, FilePreviewAction, ModelPreset};
use crate::gui::model_hub::ModelHubView;
use crate::gui::settings_view::{render_settings_modal, SettingsTab, SettingsViewState};
use crate::gui::sidebars::{LeftSidebarActions, SidebarsView};
use crate::gui::state::*;
use crate::gui::terminal_view::TerminalViewState;
use crate::gui::theme::*;
use crate::hardware::HardwareSpecs;
use crate::llm::ProviderKind;
use crate::orchestrator::git::GitStatusSummary;
use crate::orchestrator::{AgentOrchestrator, AgentStreamEvent};
use crate::updater::{
    check_for_github_updates, install_github_update_standalone, UpdateInstallResult, UpdateStatus,
};
use crate::AppState;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct OxideApp {
    state: Arc<AppState>,
    tokio_handle: tokio::runtime::Handle,

    // Navigation & Modal Views
    current_view: MainView,
    prev_view: MainView,
    view_anim_start: Instant,
    welcome_anim_start: Instant,
    show_settings_modal: bool,
    sidebar_state: SidebarState,
    prev_screen_w: f32,
    auto_collapsed_left: bool,
    auto_collapsed_right: bool,

    // Child Feature States
    settings_view_state: SettingsViewState,
    model_hub_view: ModelHubView,
    terminal_view_state: TerminalViewState,
    sessions_file: StudioSessionsFile,
    active_conv_id: Option<String>,

    // Workspace & Files
    workspace_path: String,
    files: Vec<WorkspaceFileEntry>,
    selected_file_path: Option<String>,
    selected_file_content: Option<String>,
    file_snapshots: std::collections::HashMap<String, String>,
    active_model_preset: ModelPreset,

    // Hardware Specs & Async Channel
    hardware: Option<HardwareSpecs>,
    last_hw_refresh: Instant,
    hw_rx: Option<tokio::sync::oneshot::Receiver<HardwareSpecs>>,

    // Native Engine & Routing
    native_engine_running: bool,
    active_model_name: String,
    last_health_check: Instant,
    health_rx: Option<tokio::sync::oneshot::Receiver<bool>>,

    // Folder Picker Channel
    browse_rx: Option<tokio::sync::oneshot::Receiver<OxideResult<Option<String>>>>,

    // Auto-Updater Channel
    update_status: Option<UpdateStatus>,
    is_checking_update: bool,
    update_rx: Option<tokio::sync::oneshot::Receiver<OxideResult<UpdateStatus>>>,
    install_update_rx: Option<tokio::sync::oneshot::Receiver<OxideResult<UpdateInstallResult>>>,

    // Agent Stream Execution
    user_input: String,
    is_running: bool,
    current_running_prompt: String,
    current_thought: String,
    thinking_metrics: Option<(f32, f32, usize, String, i32)>, // (elapsed_s, tok_s, count, phase, gpu_layers)
    streaming_token_buffer: String,
    plan_items: Vec<String>,
    workflow_cards: Vec<WorkflowCardItem>,
    subagents: Vec<SubagentItem>,
    conversation_history: Vec<ConversationTurn>,
    event_rx: Option<tokio::sync::mpsc::UnboundedReceiver<AgentStreamEvent>>,

    // Terminal & Logs
    terminal_logs: Vec<String>,
    git_status: Option<GitStatusSummary>,

    // Status Banner
    status_banner: Option<(String, bool)>, // (message, is_error)
}

impl OxideApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        state: Arc<AppState>,
        tokio_handle: tokio::runtime::Handle,
    ) -> Self {
        // Apply modern dark theme visuals to egui context
        theme::configure_visuals(&cc.egui_ctx);

        let initial_ws = {
            let guard = state.sandbox.blocking_read();
            guard
                .as_ref()
                .map(|sb| sb.canonical_root().to_string_lossy().to_string())
                .unwrap_or_else(|| {
                    std::env::current_dir()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_else(|_| ".".to_string())
                })
        };

        let initial_config = { state.provider_config.blocking_read().clone() };
        let active_model = initial_config.task_routing.architect_model.clone();

        let mut sessions_file = StudioSessionsFile::load_from_disk();
        let fallback_time = chrono::Local::now().format("%H:%M").to_string();
        for conv in &mut sessions_file.conversations {
            if conv.updated_at.trim().is_empty() || conv.updated_at == "now" {
                conv.updated_at = fallback_time.clone();
            }
        }
        if sessions_file.projects.is_empty() && !initial_ws.is_empty() {
            let proj_name = Path::new(&initial_ws)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Default Workspace".to_string());
            let proj_id = uuid::Uuid::new_v4().to_string();
            sessions_file.projects.push(ProjectWorkspace {
                id: proj_id.clone(),
                name: proj_name,
                path: initial_ws.clone(),
            });
            sessions_file.active_project_id = Some(proj_id);
            sessions_file.save_to_disk();
        }

        // Sync initial workspace and sandbox to the persisted active project
        let active_proj_path = sessions_file
            .active_project_id
            .as_ref()
            .and_then(|aid| sessions_file.projects.iter().find(|p| &p.id == aid))
            .map(|p| p.path.clone())
            .filter(|p| Path::new(p).is_dir());
        let initial_ws = if let Some(proj_path) = active_proj_path {
            let cfg_snap = state.provider_config.blocking_read().clone();
            if let Ok(sb) = crate::security::WorkspaceSandbox::new(
                PathBuf::from(&proj_path),
                crate::security::CommandPolicy::from_provider_config(&cfg_snap),
            ) {
                let canon = sb.canonical_root().to_string_lossy().to_string();
                *state.sandbox.blocking_write() = Some(sb);
                canon
            } else {
                proj_path
            }
        } else {
            initial_ws
        };

        let mut sidebar_state = SidebarState::default();
        if let Some(lc) = sessions_file.left_collapsed {
            sidebar_state.left_collapsed = lc;
        }
        if let Some(rc) = sessions_file.right_collapsed {
            sidebar_state.right_collapsed = rc;
        }
        let active_model_preset = sessions_file
            .selected_model_preset
            .as_deref()
            .map(ModelPreset::from_key)
            .unwrap_or(ModelPreset::Balanced14B7B);

        let mut app = Self {
            state: state.clone(),
            tokio_handle: tokio_handle.clone(),

            current_view: MainView::CommandCenter,
            prev_view: MainView::CommandCenter,
            view_anim_start: Instant::now(),
            welcome_anim_start: Instant::now(),
            show_settings_modal: false,
            sidebar_state,
            prev_screen_w: 0.0_f32,
            auto_collapsed_left: false,
            auto_collapsed_right: false,

            settings_view_state: SettingsViewState::new(&initial_config),
            model_hub_view: ModelHubView::default(),
            terminal_view_state: TerminalViewState::default(),
            sessions_file,
            active_conv_id: None,

            workspace_path: initial_ws,
            files: Vec::new(),
            selected_file_path: None,
            selected_file_content: None,
            file_snapshots: std::collections::HashMap::new(),
            active_model_preset,

            hardware: None,
            last_hw_refresh: Instant::now() - Duration::from_secs(10),
            hw_rx: None,

            native_engine_running: false,
            active_model_name: active_model,
            last_health_check: Instant::now() - Duration::from_secs(10),
            health_rx: None,

            browse_rx: None,
            update_status: None,
            is_checking_update: false,
            update_rx: None,
            install_update_rx: None,

            user_input: String::new(),
            is_running: false,
            current_running_prompt: String::new(),
            current_thought: String::new(),
            thinking_metrics: None,
            streaming_token_buffer: String::new(),
            plan_items: Vec::new(),
            workflow_cards: Vec::new(),
            subagents: Vec::new(),
            conversation_history: Vec::new(),
            event_rx: None,

            terminal_logs: Vec::new(),
            git_status: None,

            status_banner: None,
        };

        app.refresh_workspace_files();
        app.trigger_hardware_refresh();
        app.trigger_engine_health_check();
        app
    }

    fn refresh_workspace_files(&mut self) {
        let dir = PathBuf::from(&self.workspace_path);
        if !dir.is_dir() {
            return;
        }

        let mut entries = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.')
                    || name == "node_modules"
                    || name == "target"
                    || name == "dist"
                {
                    continue;
                }
                let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                entries.push(WorkspaceFileEntry {
                    name: name.clone(),
                    relative_path: name,
                    is_dir,
                    size_bytes,
                });
            }
        }
        entries.sort_by(|a, b| {
            if a.is_dir != b.is_dir {
                b.is_dir.cmp(&a.is_dir)
            } else {
                a.name.to_lowercase().cmp(&b.name.to_lowercase())
            }
        });
        self.files = entries;

        // Refresh Git status asynchronously
        let state = self.state.clone();
        self.tokio_handle.spawn(async move {
            let sandbox_opt = { state.sandbox.read().await.clone() };
            if let Some(sb) = sandbox_opt {
                let git_mgr = crate::orchestrator::git::GitManager::new(sb);
                let _ = git_mgr.status().await;
            }
        });
    }

    fn trigger_hardware_refresh(&mut self) {
        if self.hw_rx.is_some() {
            return;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.hw_rx = Some(rx);
        self.last_hw_refresh = Instant::now();
        self.tokio_handle.spawn(async move {
            let specs = HardwareSpecs::inspect().await;
            let _ = tx.send(specs);
        });
    }

    fn trigger_engine_health_check(&mut self) {
        if self.health_rx.is_some() {
            return;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.health_rx = Some(rx);
        self.last_health_check = Instant::now();
        self.tokio_handle.spawn(async move {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_millis(800))
                .build()
                .unwrap();
            let is_up = client
                .get("http://127.0.0.1:11435/health")
                .send()
                .await
                .map(|r| r.status().is_success())
                .unwrap_or(false);
            let _ = tx.send(is_up);
        });
    }

    fn toggle_native_engine(&mut self) {
        if self.native_engine_running {
            crate::commands::agent::stop_native_engine_sync();
            self.native_engine_running = false;
            self.status_banner = Some(("Native engine stopped.".to_string(), false));
        } else {
            let state = self.state.clone();
            self.tokio_handle.spawn(async move {
                let config = state.provider_config.read().await.clone();
                let _ = crate::commands::agent::ensure_native_engine_running(&config).await;
            });
            self.status_banner = Some(("Starting native engine on port 11435...".to_string(), false));
        }
    }

    fn trigger_check_update(&mut self) {
        if self.is_checking_update || self.update_rx.is_some() {
            return;
        }
        self.is_checking_update = true;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.update_rx = Some(rx);
        self.tokio_handle.spawn(async move {
            let res = check_for_github_updates().await;
            let _ = tx.send(res);
        });
    }

    fn trigger_install_update(&mut self) {
        if self.install_update_rx.is_some() {
            return;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.install_update_rx = Some(rx);
        self.tokio_handle.spawn(async move {
            let res = install_github_update_standalone().await;
            let _ = tx.send(res);
        });
    }

    fn start_new_conversation(&mut self) {
        self.active_conv_id = None;
        self.conversation_history.clear();
        self.current_thought.clear();
        self.streaming_token_buffer.clear();
        self.plan_items.clear();
        self.workflow_cards.clear();
        self.subagents.clear();
        self.status_banner = None;
        self.welcome_anim_start = Instant::now();
        self.current_view = MainView::CommandCenter;
    }

    fn trigger_run_agent(&mut self) {
        if self.is_running {
            return;
        }

        let prompt = self.user_input.trim().to_string();
        if prompt.is_empty() {
            return;
        }

        if prompt == "/clear" {
            self.user_input.clear();
            self.start_new_conversation();
            return;
        }

        if let Some(cid) = self.active_conv_id.clone() {
            if let Some(conv) = self.sessions_file.conversations.iter_mut().find(|c| c.id == cid) {
                if conv.title == "New Conversation" || conv.title.trim().is_empty() {
                    conv.title = auto_title_from_prompt(&prompt);
                    self.sessions_file.save_to_disk();
                }
            }
        }

        self.user_input.clear();
        self.current_running_prompt = prompt.clone();
        self.current_thought.clear();
        self.thinking_metrics = None;
        self.streaming_token_buffer.clear();
        self.plan_items.clear();
        self.workflow_cards.clear();
        self.is_running = true;
        self.status_banner = None;

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.event_rx = Some(rx);

        let state = self.state.clone();
        let cancel_flag = self.state.cancel_flag.clone();
        cancel_flag.store(false, Ordering::Relaxed);
        let active_ws_path = PathBuf::from(&self.workspace_path);
        let prior_turns: Vec<(String, String)> = self
            .conversation_history
            .iter()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|t| {
                (
                    t.user_prompt.clone(),
                    t.assistant_reply.chars().take(2000).collect::<String>(),
                )
            })
            .collect();

        self.tokio_handle.spawn(async move {
            let config = state.provider_config.read().await.clone();
            if config.active_provider == ProviderKind::OxideNative {
                let _ = crate::commands::agent::ensure_native_engine_running(&config).await;
            }

            // Always bind WorkspaceSandbox to the currently selected active project path
            let sandbox = if active_ws_path.is_dir() {
                match crate::security::WorkspaceSandbox::new(
                    active_ws_path.clone(),
                    crate::security::CommandPolicy::from_provider_config(&config),
                ) {
                    Ok(sb) => {
                        *state.sandbox.write().await = Some(sb.clone());
                        sb
                    }
                    Err(e) => {
                        let _ = tx.send(AgentStreamEvent::TaskError {
                            message: format!(
                                "Failed to open project workspace '{}': {}",
                                active_ws_path.display(),
                                e
                            ),
                        });
                        return;
                    }
                }
            } else {
                match state.sandbox.read().await.clone() {
                    Some(sb) => sb,
                    None => {
                        let _ = tx.send(AgentStreamEvent::TaskError {
                            message: "No active workspace configured. Please select a project directory.".to_string(),
                        });
                        return;
                    }
                }
            };

            let mcp_registry = state.mcp_registry.clone();
            let orchestrator = AgentOrchestrator::new(sandbox, config, mcp_registry);
            let _ = orchestrator
                .run_autonomous_loop_with_history(tx, prompt, prior_turns, cancel_flag)
                .await;
        });
    }

    fn trigger_cancel_agent(&mut self) {
        self.state.cancel_flag.store(true, Ordering::Relaxed);
        self.status_banner = Some(("Cancelling prompt execution...".to_string(), false));
    }
}

impl eframe::App for OxideApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Poll async hardware receiver
        if let Some(mut rx) = self.hw_rx.take() {
            match rx.try_recv() {
                Ok(specs) => {
                    self.hardware = Some(specs);
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                    self.hw_rx = Some(rx);
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {}
            }
        }

        // Poll async engine health receiver
        if let Some(mut rx) = self.health_rx.take() {
            match rx.try_recv() {
                Ok(is_up) => {
                    self.native_engine_running = is_up;
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                    self.health_rx = Some(rx);
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {}
            }
        }

        // Poll async folder picker receiver
        if let Some(mut rx) = self.browse_rx.take() {
            match rx.try_recv() {
                Ok(res) => {
                    if let Ok(Some(chosen)) = res {
                        self.workspace_path = chosen.clone();
                        let state = self.state.clone();
                        let chosen_path = PathBuf::from(&chosen);
                        self.tokio_handle.spawn(async move {
                            let cfg = state.provider_config.read().await.clone();
                            let sb = crate::security::WorkspaceSandbox::new(
                                chosen_path,
                                crate::security::CommandPolicy::from_provider_config(&cfg),
                            ).ok();
                            *state.sandbox.write().await = sb;
                        });

                        // Register project in sessions file
                        let proj_name = Path::new(&chosen)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Project".to_string());
                        let proj_id = uuid::Uuid::new_v4().to_string();
                        self.sessions_file.projects.push(ProjectWorkspace {
                            id: proj_id.clone(),
                            name: proj_name,
                            path: chosen.clone(),
                        });
                        self.sessions_file.active_project_id = Some(proj_id);
                        self.sessions_file.save_to_disk();

                        self.refresh_workspace_files();
                    }
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                    self.browse_rx = Some(rx);
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {}
            }
        }

        // Poll async update checker receiver
        if let Some(mut rx) = self.update_rx.take() {
            match rx.try_recv() {
                Ok(res) => {
                    self.is_checking_update = false;
                    if let Ok(status) = res {
                        self.update_status = Some(status);
                    }
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                    self.update_rx = Some(rx);
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                    self.is_checking_update = false;
                }
            }
        }

        // Poll async install update receiver
        if let Some(mut rx) = self.install_update_rx.take() {
            match rx.try_recv() {
                Ok(res) => {
                    match res {
                        Ok(inst) => {
                            self.status_banner = Some((inst.message, false));
                        }
                        Err(e) => {
                            self.status_banner = Some((format!("Update install failed: {}", e), true));
                        }
                    }
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                    self.install_update_rx = Some(rx);
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {}
            }
        }

        // Poll incoming agent stream events
        let mut events = Vec::new();
        if let Some(ref mut rx) = self.event_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }

        for ev in events {
            match ev {
                AgentStreamEvent::TokenDelta { token, .. } => {
                    self.streaming_token_buffer.push_str(&token);
                }
                AgentStreamEvent::ThinkingUpdate { thought, .. } => {
                    self.current_thought = thought;
                }
                AgentStreamEvent::ThinkingMetrics {
                    tokens_generated,
                    tokens_per_second,
                    elapsed_seconds,
                    phase,
                    gpu_layers,
                    ..
                } => {
                    self.thinking_metrics = Some((
                        elapsed_seconds,
                        tokens_per_second,
                        tokens_generated,
                        phase,
                        gpu_layers,
                    ));
                }
                AgentStreamEvent::PlanUpdate { items, .. } => {
                    self.plan_items = items;
                }
                AgentStreamEvent::SubagentStatus {
                    id,
                    role,
                    model,
                    title,
                    state,
                    thought,
                    output_preview,
                    active_workers,
                    max_allowed_workers,
                } => {
                    if let Some(item) = self.subagents.iter_mut().find(|s| s.id == id) {
                        item.state = state;
                        item.thought = thought;
                        item.output_preview = output_preview;
                        item.active_workers = active_workers;
                        item.max_allowed_workers = max_allowed_workers;
                    } else {
                        self.subagents.push(SubagentItem {
                            id,
                            role,
                            model,
                            title,
                            state,
                            thought,
                            output_preview,
                            active_workers,
                            max_allowed_workers,
                        });
                    }
                }
                AgentStreamEvent::WorkflowCard {
                    step,
                    title,
                    detail,
                    status,
                } => {
                    if let Some(card) = self
                        .workflow_cards
                        .iter_mut()
                        .find(|c| c.step == step && c.title == title)
                    {
                        card.status = status;
                        card.detail = detail;
                    } else {
                        self.workflow_cards.push(WorkflowCardItem {
                            step,
                            title,
                            detail,
                            status,
                        });
                    }
                }
                AgentStreamEvent::FileSnapshot {
                    path,
                    before_content,
                } => {
                    let norm = path.replace('\\', "/");
                    self.file_snapshots.entry(norm).or_insert(before_content);
                }
                AgentStreamEvent::FileChange {
                    operation,
                    path,
                    detail,
                    ..
                } => {
                    self.refresh_workspace_files();
                    crate::gui::terminal_view::append_log_line(
                        &mut self.terminal_logs,
                        format!("[FILE {}] {} ({})", operation, path, detail),
                    );
                }
                AgentStreamEvent::TerminalOutput { result, .. } => {
                    let cmd_str = if result.args.is_empty() {
                        result.program.clone()
                    } else {
                        format!("{} {}", result.program, result.args.join(" "))
                    };
                    let first_out = result
                        .stdout
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .unwrap_or("");
                    let summary_tail = if result.succeeded && !first_out.is_empty() {
                        format!(": {}", first_out.chars().take(120).collect::<String>())
                    } else {
                        String::new()
                    };
                    crate::gui::terminal_view::append_log_line(
                        &mut self.terminal_logs,
                        format!(
                            "[CMD] {} (cwd: {}) -> Exit {}{}",
                            cmd_str, result.working_dir, result.exit_code, summary_tail
                        ),
                    );
                    if !result.stdout.trim().is_empty() {
                        crate::gui::terminal_view::append_log_line(&mut self.terminal_logs, &result.stdout);
                    }
                    if !result.stderr.trim().is_empty() {
                        for line in result.stderr.lines() {
                            crate::gui::terminal_view::append_log_line(
                                &mut self.terminal_logs,
                                format!("[STDERR] {}", line),
                            );
                        }
                    }
                }
                AgentStreamEvent::TaskCompleted { summary, .. } => {
                    self.is_running = false;
                    self.refresh_workspace_files();
                    let turn = ConversationTurn {
                        user_prompt: self.current_running_prompt.clone(),
                        thought: self.current_thought.clone(),
                        thinking_metrics: self.thinking_metrics.take(),
                        plan: std::mem::take(&mut self.plan_items),
                        workflow_steps: std::mem::take(&mut self.workflow_cards),
                        assistant_reply: summary,
                        subagents: self.subagents.clone(),
                    };
                    self.conversation_history.push(turn);
                    self.current_thought.clear();
                    self.streaming_token_buffer.clear();
                    self.status_banner = Some(("Task completed successfully.".to_string(), false));

                    // Persist updated conversation with clean local timestamp
                    let conv_id = self
                        .active_conv_id
                        .get_or_insert_with(|| uuid::Uuid::new_v4().to_string())
                        .clone();
                    let title = self
                        .conversation_history
                        .first()
                        .map(|t| {
                            let prompt = t.user_prompt.trim();
                            if prompt.chars().count() > 32 {
                                let truncated: String = prompt.chars().take(32).collect();
                                format!("{}...", truncated)
                            } else {
                                prompt.to_string()
                            }
                        })
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "Session".to_string());
                    let updated_at = chrono::Local::now().format("%H:%M").to_string();
                    let turns_dto = self
                        .conversation_history
                        .iter()
                        .map(|t| t.to_dto())
                        .collect();

                    if let Some(existing) = self
                        .sessions_file
                        .conversations
                        .iter_mut()
                        .find(|c| c.id == conv_id)
                    {
                        existing.title = title;
                        existing.updated_at = updated_at.clone();
                        existing.turns = turns_dto;
                    } else {
                        self.sessions_file.conversations.insert(
                            0,
                            SavedConversation {
                                id: conv_id.clone(),
                                project_id: self
                                    .sessions_file
                                    .active_project_id
                                    .clone()
                                    .unwrap_or_default(),
                                title,
                                updated_at: updated_at.clone(),
                                turns: turns_dto,
                            },
                        );
                    }
                    for conv in &mut self.sessions_file.conversations {
                        if conv.updated_at.trim().is_empty() || conv.updated_at == "now" {
                            conv.updated_at = updated_at.clone();
                        }
                    }
                    self.sessions_file.active_conv_id = Some(conv_id);
                    self.sessions_file.save_to_disk();
                }
                AgentStreamEvent::TaskError { message } => {
                    self.is_running = false;
                    self.status_banner = Some((message, true));
                }
                _ => {}
            }
        }

        // Periodic background refreshes
        if self.last_hw_refresh.elapsed() > Duration::from_secs(6) {
            self.trigger_hardware_refresh();
        }
        if self.last_health_check.elapsed() > Duration::from_secs(3) {
            self.trigger_engine_health_check();
        }

        // Keep repainting if tasks are active
        if self.is_running
            || self.hw_rx.is_some()
            || self.health_rx.is_some()
            || self.model_hub_view.active_download.is_some()
            || self.terminal_view_state.is_running_cmd
        {
            ctx.request_repaint();
        } else if self.native_engine_running {
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        // Keep active_model_name synced with settings
        let cfg_model = self.settings_view_state.draft_config.task_routing.architect_model.clone();
        if !cfg_model.is_empty() {
            self.active_model_name = cfg_model;
        }

        // Escape key closes settings modal
        // Global keyboard shortcuts (Ctrl+N, Ctrl+B, Ctrl+J, Esc)
        let (ctrl_n, ctrl_b, ctrl_j, esc_pressed) = ctx.input(|i| {
            (
                i.modifiers.ctrl && i.key_pressed(egui::Key::N),
                i.modifiers.ctrl && i.key_pressed(egui::Key::B),
                i.modifiers.ctrl && i.key_pressed(egui::Key::J),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if ctrl_n {
            self.start_new_conversation();
        }
        if ctrl_b {
            self.sidebar_state.left_collapsed = !self.sidebar_state.left_collapsed;
            self.auto_collapsed_left = false;
            self.sessions_file.left_collapsed = Some(self.sidebar_state.left_collapsed);
            self.sessions_file.save_to_disk();
        }
        if ctrl_j {
            self.current_view = if self.current_view == MainView::TerminalLogs {
                MainView::CommandCenter
            } else {
                MainView::TerminalLogs
            };
        }
        if esc_pressed {
            if self.show_settings_modal {
                self.show_settings_modal = false;
            } else if self.selected_file_content.is_some() {
                self.selected_file_content = None;
                self.selected_file_path = None;
            } else if self.is_running {
                self.trigger_cancel_agent();
            }
        }

        // Persist window size changes cleanly
        let sr = ctx.screen_rect();
        if sr.width() >= 480.0 && sr.height() >= 420.0 {
            let prev_w = self.sessions_file.window_width.unwrap_or(0.0);
            let prev_h = self.sessions_file.window_height.unwrap_or(0.0);
            if (sr.width() - prev_w).abs() > 24.0 || (sr.height() - prev_h).abs() > 24.0 {
                self.sessions_file.window_width = Some(sr.width());
                self.sessions_file.window_height = Some(sr.height());
                self.sessions_file.save_to_disk();
            }
        }

        let screen_w = ctx.screen_rect().width();
        // Auto-collapse sidebars below 900px so CentralPanel retains >= 360px readable width,
        // and restore them when widened back >= 1024px (respecting manual toggles).
        if (self.prev_screen_w == 0.0_f32 || self.prev_screen_w >= 900.0_f32)
            && screen_w < 900.0_f32
        {
            if !self.sidebar_state.left_collapsed {
                self.sidebar_state.left_collapsed = true;
                self.auto_collapsed_left = true;
            }
            if !self.sidebar_state.right_collapsed {
                self.sidebar_state.right_collapsed = true;
                self.auto_collapsed_right = true;
            }
        } else if self.prev_screen_w > 0.0_f32
            && self.prev_screen_w < 1024.0_f32
            && screen_w >= 1024.0_f32
        {
            if self.auto_collapsed_left {
                self.sidebar_state.left_collapsed = false;
                self.auto_collapsed_left = false;
            }
            if self.auto_collapsed_right {
                self.sidebar_state.right_collapsed = false;
                self.auto_collapsed_right = false;
            }
        }
        self.prev_screen_w = screen_w;
        let max_sidebar_w = (screen_w * 0.36_f32).max(1.0_f32);

        // TOP HEADER BAR (Minimal, clean obsidian bar)
        egui::TopBottomPanel::top("top_header")
            .frame(header_frame())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Oxide logo mark
                    let (logo_rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                    draw_oxide_logo(ui.painter(), logo_rect.center(), 15.0, TEXT_PRIMARY);

                    ui.add_space(4.0);

                    // Left sidebar toggle button
                    if icon_button(ui, 24.0, draw_icon_sidebar)
                        .on_hover_text("Toggle Sidebar")
                        .clicked()
                    {
                        self.sidebar_state.left_collapsed = !self.sidebar_state.left_collapsed;
                        self.auto_collapsed_left = false;
                    }

                    ui.add_space(4.0);

                    // Minimal view switcher
                    let cur = self.current_view;
                    ui.scope(|ui| {
                        ui.spacing_mut().button_padding = if screen_w < 720.0_f32 {
                            egui::vec2(6.0_f32, 4.0_f32)
                        } else {
                            egui::vec2(12.0_f32, 6.0_f32)
                        };
                        if ui
                            .selectable_label(
                                cur == MainView::CommandCenter,
                                egui::RichText::new("Chat").size(14.0),
                            )
                            .clicked()
                        {
                            self.current_view = MainView::CommandCenter;
                        }
                        if ui
                            .selectable_label(
                                cur == MainView::ModelHub,
                                egui::RichText::new("Model Hub").size(14.0),
                            )
                            .clicked()
                        {
                            self.current_view = MainView::ModelHub;
                        }
                        if ui
                            .selectable_label(
                                cur == MainView::TerminalLogs,
                                egui::RichText::new("Terminal").size(14.0),
                            )
                            .clicked()
                        {
                            self.current_view = MainView::TerminalLogs;
                        }
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Right sidebar toggle
                        if icon_button(ui, 24.0, draw_icon_sidebar)
                            .on_hover_text("Toggle Inspector Panel")
                            .clicked()
                        {
                            self.sidebar_state.right_collapsed = !self.sidebar_state.right_collapsed;
                            self.auto_collapsed_right = false;
                        }

                        ui.add_space(4.0);

                        // Engine status indicator & click to toggle
                        let (dot_color, status_text) = if self.native_engine_running {
                            (
                                ACCENT_GREEN,
                                if screen_w < 680.0_f32 {
                                    "Online"
                                } else {
                                    "Engine Online"
                                },
                            )
                        } else {
                            (
                                TEXT_MUTED,
                                if screen_w < 680.0_f32 {
                                    "Standby"
                                } else {
                                    "Engine Standby"
                                },
                            )
                        };
                        let resp = ui
                            .horizontal(|ui| {
                                let (dot_rect, r) =
                                    ui.allocate_exact_size(egui::vec2(14.0_f32, 14.0_f32), egui::Sense::click());
                                if self.native_engine_running || self.is_running {
                                    let time_sec = ctx.input(|i| i.time);
                                    let pulse = 0.5_f32 + 0.5_f32 * ((time_sec * 3.2_f64).sin() as f32);
                                    let halo_r = 4.5_f32 + 3.0_f32 * pulse;
                                    let halo_alpha = (25.0_f32 + 45.0_f32 * (1.0_f32 - pulse)) as u8;
                                    let halo_color = egui::Color32::from_rgba_unmultiplied(
                                        dot_color.r(),
                                        dot_color.g(),
                                        dot_color.b(),
                                        halo_alpha,
                                    );
                                    ui.painter().circle_stroke(
                                        dot_rect.center(),
                                        halo_r,
                                        egui::Stroke::new(1.5_f32, halo_color),
                                    );
                                }
                                ui.painter().circle_filled(dot_rect.center(), 4.0_f32, dot_color);
                                if screen_w >= 500.0_f32 {
                                    let lbl = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(status_text).small().color(TEXT_SECONDARY),
                                        )
                                        .sense(egui::Sense::click()),
                                    );
                                    r.union(lbl)
                                } else {
                                    r
                                }
                            })
                            .inner;
                        if resp.on_hover_text(format!("{status_text} — Click to start or stop Oxide Native Engine")).clicked() {
                            self.toggle_native_engine();
                        }

                        // Subtle update button if available
                        if let Some(ref upd) = self.update_status {
                            if upd.update_available {
                                let btn = egui::Button::new(
                                    egui::RichText::new(format!("Update {}", upd.latest_version))
                                        .small()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(ACCENT_BLUE)
                                .rounding(egui::Rounding::same(6.0));
                                if ui.add(btn).clicked() {
                                    self.trigger_install_update();
                                }
                            }
                        } else if self.is_checking_update {
                            ui.add(egui::Spinner::new().size(13.0));
                        }

                        // Subtle RAM / VRAM readout with animated usage bar
                        if let Some(ref hw) = self.hardware {
                            let used_ram = (hw.total_ram_gb - hw.available_ram_gb).max(0.0_f32);
                            let raw_ratio = if hw.total_ram_gb > 0.0_f32 {
                                (used_ram / hw.total_ram_gb).clamp(0.0_f32, 1.0_f32)
                            } else {
                                0.0_f32
                            };
                            let anim_ratio = ctx.animate_value_with_time(
                                egui::Id::new("ram_bar_ratio"),
                                raw_ratio,
                                0.25_f32,
                            );
                            let bar_color = if anim_ratio > 0.85_f32 {
                                ACCENT_AMBER
                            } else {
                                ACCENT_CYAN
                            };
                            let hw_text = if screen_w < 640.0_f32 {
                                String::new()
                            } else if screen_w < 860.0_f32 {
                                format!("RAM {:.0}/{:.0}G", used_ram, hw.total_ram_gb)
                            } else if hw.gpu_vram_gb > 0.1_f32 {
                                format!(
                                    "RAM {:.1}/{:.0}G | VRAM {:.0}G",
                                    used_ram, hw.total_ram_gb, hw.gpu_vram_gb
                                )
                            } else {
                                format!("RAM {:.1}/{:.0}G", used_ram, hw.total_ram_gb)
                            };
                            if !hw_text.is_empty() {
                                ui.label(egui::RichText::new(&hw_text).small().color(TEXT_MUTED));
                            }
                            if screen_w >= 460.0_f32 {
                                let bar_tip = format!(
                                    "RAM {:.1}/{:.0}G | VRAM {:.0}G",
                                    used_ram, hw.total_ram_gb, hw.gpu_vram_gb
                                );
                                draw_mini_usage_bar(ui, anim_ratio, 46.0_f32, 6.0_f32, bar_color);
                                let _ = bar_tip;
                            }
                        }
                    });
                });
            });

        // CENTERED SETTINGS MODAL OVERLAY
        if self.show_settings_modal {
            render_settings_modal(
                ctx,
                &mut self.settings_view_state,
                self.state.clone(),
                &self.tokio_handle,
                &mut self.show_settings_modal,
            );
        }

        // LEFT COLLAPSIBLE SIDEBAR (Smooth animated collapse/expand)
        let left_desired_w = (screen_w * 0.24_f32)
            .clamp(180.0_f32, 235.0_f32)
            .min(max_sidebar_w);
        let left_target_w = if self.sidebar_state.left_collapsed {
            0.0_f32
        } else {
            left_desired_w
        };
        let left_w = ctx.animate_value_with_time(
            egui::Id::new("left_sidebar_anim_w"),
            left_target_w,
            0.16_f32,
        );
        if left_w > 4.0_f32 {
            let left_panel = egui::SidePanel::left("left_sidebar").frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_COLOR))
                    .inner_margin(egui::Margin::symmetric(10.0_f32, 10.0_f32)),
            );
            let left_min_w = 180.0_f32.min(max_sidebar_w);
            let left_max_w = 340.0_f32.min(max_sidebar_w);
            let left_panel = if (left_w - left_desired_w).abs() < 1.0_f32 {
                left_panel
                    .resizable(true)
                    .default_width(left_desired_w)
                    .width_range(left_min_w..=left_max_w)
            } else {
                left_panel.resizable(false).exact_width(left_w.min(max_sidebar_w))
            };
            left_panel.show(ctx, |ui| {
                    let mut actions = LeftSidebarActions::default();

                    SidebarsView::render_left_sidebar(
                        ui,
                        &mut self.sidebar_state,
                        self.current_view,
                        &mut self.workspace_path,
                        &self.files,
                        &mut self.selected_file_path,
                        &mut self.selected_file_content,
                        &mut self.sessions_file,
                        &mut self.conversation_history,
                        &mut self.active_conv_id,
                        &mut actions,
                    );

                    if actions.new_conversation {
                        let fallback_time = chrono::Local::now().format("%H:%M").to_string();
                        for conv in &mut self.sessions_file.conversations {
                            if conv.updated_at.trim().is_empty() || conv.updated_at == "now" {
                                conv.updated_at = fallback_time.clone();
                            }
                        }
                        self.active_conv_id = None;
                        self.conversation_history.clear();
                        self.current_thought.clear();
                        self.streaming_token_buffer.clear();
                        self.plan_items.clear();
                        self.workflow_cards.clear();
                        self.subagents.clear();
                        self.status_banner = None;
                        self.welcome_anim_start = Instant::now();
                        self.current_view = MainView::CommandCenter;
                    }
                    if actions.open_model_hub {
                        self.current_view = MainView::ModelHub;
                    }
                    if actions.toggle_terminal {
                        if self.current_view == MainView::TerminalLogs {
                            self.current_view = MainView::CommandCenter;
                        } else {
                            self.current_view = MainView::TerminalLogs;
                        }
                    }
                    if actions.open_settings {
                        self.show_settings_modal = true;
                    }
                    if actions.open_files_tab {
                        self.sidebar_state.right_collapsed = false;
                        ctx.data_mut(|d| {
                            d.insert_temp(egui::Id::new("oxide_right_sidebar_files_tab"), true)
                        });
                    }
                    if actions.project_changed {
                        self.selected_file_path = None;
                        self.selected_file_content = None;
                        let state = self.state.clone();
                        let chosen_path = PathBuf::from(&self.workspace_path);
                        self.tokio_handle.spawn(async move {
                            let cfg = state.provider_config.read().await.clone();
                            let sb = crate::security::WorkspaceSandbox::new(
                                chosen_path,
                                crate::security::CommandPolicy::from_provider_config(&cfg),
                            )
                            .ok();
                            *state.sandbox.write().await = sb;
                        });
                        self.refresh_workspace_files();
                    }
                    if actions.open_folder_clicked {
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        self.browse_rx = Some(rx);
                        self.tokio_handle.spawn(async move {
                            let res = crate::commands::workspace::pick_folder_dialog().await;
                            let _ = tx.send(res);
                        });
                    }
                    if actions.refresh_files_clicked {
                        self.refresh_workspace_files();
                    }
                });
        }

        // Track view switch animation and welcome entrance timer
        if self.current_view != self.prev_view {
            self.prev_view = self.current_view;
            self.view_anim_start = Instant::now();
        }
        let view_t = ease_out_cubic((self.view_anim_start.elapsed().as_secs_f32() / 0.16_f32).min(1.0_f32));
        let slide_y = (1.0_f32 - view_t) * 6.0_f32;
        if view_t < 1.0_f32 {
            ctx.request_repaint();
        }
        let welcome_elapsed = self.welcome_anim_start.elapsed().as_secs_f32();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("oxide_welcome_start"), welcome_elapsed));

        // VIEW ROUTING
        match self.current_view {
            MainView::CommandCenter => {
                // Right collapsible inspector sidebar (Smooth animated collapse/expand)
                let right_desired_w = (screen_w * 0.27_f32)
                    .clamp(200.0_f32, 270.0_f32)
                    .min(max_sidebar_w);
                let right_target_w = if self.sidebar_state.right_collapsed {
                    0.0_f32
                } else {
                    right_desired_w
                };
                let right_w = ctx.animate_value_with_time(
                    egui::Id::new("right_sidebar_anim_w"),
                    right_target_w,
                    0.16_f32,
                );
                if right_w > 4.0_f32 {
                    let right_panel = egui::SidePanel::right("right_sidebar").frame(
                        egui::Frame::none()
                            .fill(BG_PANEL)
                            .stroke(egui::Stroke::new(1.0_f32, BORDER_COLOR))
                            .inner_margin(egui::Margin::symmetric(10.0_f32, 10.0_f32)),
                    );
                    let right_min_w = 200.0_f32.min(max_sidebar_w);
                    let right_max_w = 400.0_f32.min(max_sidebar_w);
                    let right_panel = if (right_w - right_desired_w).abs() < 1.0_f32 {
                        right_panel
                            .resizable(true)
                            .default_width(right_desired_w)
                            .width_range(right_min_w..=right_max_w)
                    } else {
                        right_panel.resizable(false).exact_width(right_w.min(max_sidebar_w))
                    };
                    right_panel.show(ctx, |ui| {
                            let mut refresh_files_clicked = false;
                            SidebarsView::render_right_sidebar(
                                ui,
                                &mut self.sidebar_state,
                                &self.workspace_path,
                                &self.files,
                                &mut self.selected_file_path,
                                &mut self.selected_file_content,
                                &self.subagents,
                                &self.hardware,
                                &mut refresh_files_clicked,
                            );
                            if refresh_files_clicked {
                                self.refresh_workspace_files();
                            }
                        });
                }

                // Floating bottom composer dock
                egui::TopBottomPanel::bottom("bottom_composer_dock")
                    .frame(
                        egui::Frame::none()
                            .fill(BG_DARK)
                            .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
                    )
                    .show(ctx, |ui| {
                        if self.sidebar_state.terminal_drawer_open {
                            ui.scope(|ui| {
                                ui.set_max_height(190.0);
                                self.terminal_view_state.render(
                                    ui,
                                    self.state.clone(),
                                    &self.tokio_handle,
                                    &mut self.terminal_logs,
                                    &self.git_status,
                                );
                            });
                            ui.add_space(6.0);
                        }

                        let mut on_run_clicked = false;
                        let mut on_cancel_clicked = false;
                        let mut on_model_clicked = false;
                        let mut on_preset_selected = None;

                        CommandCenterView::render_composer(
                            ui,
                            &mut self.user_input,
                            self.is_running,
                            &self.active_model_name,
                            self.active_model_preset,
                            &self.workspace_path,
                            &self.files,
                            &self.git_status,
                            &self.status_banner,
                            &mut on_run_clicked,
                            &mut on_cancel_clicked,
                            &mut on_model_clicked,
                            &mut on_preset_selected,
                        );

                        if let Some(preset) = on_preset_selected {
                            self.active_model_preset = preset;
                            self.sessions_file.selected_model_preset = Some(preset.key().to_string());
                            self.sessions_file.save_to_disk();
                            let mut cfg = self.state.provider_config.blocking_write();
                            match preset {
                                ModelPreset::Fast7B => {
                                    let m = "Qwen2.5-Coder-7B-Instruct-abliterated-Q4_K_M.gguf".to_string();
                                    cfg.active_provider = crate::llm::ProviderKind::OxideNative;
                                    cfg.oxide_native_model = Some(m.clone());
                                    cfg.task_routing.architect_model = m.clone();
                                    cfg.task_routing.coder_subagent_model = m.clone();
                                    cfg.task_routing.research_subagent_model = m.clone();
                                    cfg.task_routing.tester_subagent_model = m.clone();
                                    self.active_model_name = m;
                                }
                                ModelPreset::Balanced14B7B => {
                                    let arch = "qwen2.5-coder-14b-instruct-abliterated.gguf".to_string();
                                    let worker = "Qwen2.5-Coder-7B-Instruct-abliterated-Q4_K_M.gguf".to_string();
                                    cfg.active_provider = crate::llm::ProviderKind::OxideNative;
                                    cfg.oxide_native_model = Some(arch.clone());
                                    cfg.task_routing.architect_model = arch.clone();
                                    cfg.task_routing.coder_subagent_model = worker.clone();
                                    cfg.task_routing.research_subagent_model = worker.clone();
                                    cfg.task_routing.tester_subagent_model = worker;
                                    self.active_model_name = arch;
                                }
                                ModelPreset::CloudMax => {
                                    if cfg.anthropic_api_key.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false) {
                                        cfg.active_provider = crate::llm::ProviderKind::Anthropic;
                                        self.active_model_name = cfg.anthropic_model.clone();
                                    } else if cfg.openai_api_key.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false) {
                                        cfg.active_provider = crate::llm::ProviderKind::OpenAi;
                                        self.active_model_name = cfg.openai_model.clone();
                                    } else {
                                        cfg.enable_cloud_fallback = true;
                                    }
                                }
                            }
                            let _ = crate::commands::agent::save_provider_config(&cfg);
                            self.settings_view_state.draft_config = cfg.clone();
                        }

                        if on_run_clicked {
                            self.trigger_run_agent();
                        }
                        if on_cancel_clicked {
                            self.trigger_cancel_agent();
                        }
                        if on_model_clicked {
                            self.settings_view_state.active_tab = SettingsTab::Models;
                            self.show_settings_modal = true;
                        }
                    });

                // Central Command Center Canvas
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none()
                            .fill(BG_DARK)
                            .inner_margin(egui::Margin {
                                left: 16.0_f32,
                                right: 16.0_f32,
                                top: 12.0_f32 + slide_y,
                                bottom: 12.0_f32,
                            }),
                    )
                    .show(ctx, |ui| {
                        let mut quick_action = None;
                        let mut open_file = None;
                        let mut file_preview_action = FilePreviewAction::None;
                        let mut run_in_terminal = None;

                        CommandCenterView::render_central_area(
                            ui,
                            self.is_running,
                            &self.current_running_prompt,
                            &self.current_thought,
                            &self.thinking_metrics,
                            &self.streaming_token_buffer,
                            &self.plan_items,
                            &self.workflow_cards,
                            &self.conversation_history,
                            &self.selected_file_path,
                            &self.selected_file_content,
                            &self.file_snapshots,
                            &mut quick_action,
                            &mut open_file,
                            &mut file_preview_action,
                            &mut run_in_terminal,
                        );

                        match file_preview_action {
                            FilePreviewAction::None => {}
                            FilePreviewAction::Close => {
                                self.selected_file_content = None;
                                self.selected_file_path = None;
                            }
                            FilePreviewAction::Accept(path) => {
                                self.file_snapshots.remove(&path.replace('\\', "/"));
                                self.status_banner = Some((format!("Accepted changes in {}", path), false));
                            }
                            FilePreviewAction::Revert(path) => {
                                let norm = path.replace('\\', "/");
                                if let Some(old_content) = self.file_snapshots.remove(&norm) {
                                    let full = std::path::Path::new(&self.workspace_path).join(&norm);
                                    if std::fs::write(&full, &old_content).is_ok() {
                                        self.selected_file_content = Some(old_content);
                                        self.refresh_workspace_files();
                                        self.status_banner = Some((format!("Reverted {}", norm), false));
                                    }
                                }
                            }
                        }

                        if let Some(cmd_text) = run_in_terminal {
                            let first_cmd = cmd_text
                                .lines()
                                .map(str::trim)
                                .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//"))
                                .unwrap_or(cmd_text.trim())
                                .to_string();
                            if !first_cmd.is_empty() {
                                self.current_view = MainView::TerminalLogs;
                                self.terminal_view_state.execute_command(
                                    first_cmd,
                                    self.state.clone(),
                                    &self.tokio_handle,
                                    &mut self.terminal_logs,
                                );
                            }
                        }

                        if let Some(rel_path) = open_file {
                            self.selected_file_path = Some(rel_path.clone());
                            self.selected_file_content = crate::gui::sidebars::read_file_preview(
                                &std::path::Path::new(&self.workspace_path).join(&rel_path),
                            );
                        }

                        if let Some(prompt) = quick_action {
                            self.user_input = prompt;
                            if !self.user_input.trim().ends_with("/plan") {
                                self.trigger_run_agent();
                            }
                        }
                    });
            }

            MainView::ModelHub => {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none()
                            .fill(BG_DARK)
                            .inner_margin(egui::Margin {
                                left: 16.0_f32,
                                right: 16.0_f32,
                                top: 16.0_f32 + slide_y,
                                bottom: 16.0_f32,
                            }),
                    )
                    .show(ctx, |ui| {
                        let vram_gb = self.hardware.as_ref().map(|h| h.gpu_vram_gb).unwrap_or(0.0_f32);
                        self.model_hub_view.render(
                            ui,
                            ctx,
                            self.state.clone(),
                            &self.tokio_handle,
                            vram_gb,
                        );
                    });
            }

            MainView::Settings => {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none()
                            .fill(BG_DARK)
                            .inner_margin(egui::Margin {
                                left: 16.0_f32,
                                right: 16.0_f32,
                                top: 16.0_f32 + slide_y,
                                bottom: 16.0_f32,
                            }),
                    )
                    .show(ctx, |ui| {
                        self.settings_view_state
                            .render_content(ui, self.state.clone(), &self.tokio_handle);
                    });
            }

            MainView::TerminalLogs => {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none()
                            .fill(BG_DARK)
                            .inner_margin(egui::Margin {
                                left: 16.0_f32,
                                right: 16.0_f32,
                                top: 16.0_f32 + slide_y,
                                bottom: 16.0_f32,
                            }),
                    )
                    .show(ctx, |ui| {
                        self.terminal_view_state.render(
                            ui,
                            self.state.clone(),
                            &self.tokio_handle,
                            &mut self.terminal_logs,
                            &self.git_status,
                        );
                    });
            }
        }
    }
}
