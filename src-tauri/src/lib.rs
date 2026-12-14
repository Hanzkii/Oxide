pub mod commands;
pub mod error;
pub mod gui;
pub mod hardware;
pub mod llm;
pub mod mcp;
pub mod orchestrator;
pub mod security;
pub mod updater;

use crate::llm::ProviderConfig;
use crate::mcp::McpRegistry;
use crate::security::{CommandPolicy, WorkspaceSandbox};
use std::env;
use std::sync::Arc;
use tokio::sync::RwLock;

pub struct AppState {
    pub sandbox: RwLock<Option<WorkspaceSandbox>>,
    pub provider_config: RwLock<ProviderConfig>,
    pub mcp_registry: Arc<RwLock<McpRegistry>>,
    pub cancel_flag: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for AppState {
    fn default() -> Self {
        crate::security::inject_toolchains_into_process_env();
        let initial_dir = env::current_dir()
            .ok()
            .filter(|cwd| !commands::workspace::is_installer_binary_dir(cwd))
            .unwrap_or_else(commands::workspace::default_projects_workspace_dir);
        let provider_config = commands::agent::load_provider_config();
        let initial_sandbox = WorkspaceSandbox::new(
            initial_dir,
            CommandPolicy::from_provider_config(&provider_config),
        )
        .ok();

        Self {
            sandbox: RwLock::new(initial_sandbox),
            provider_config: RwLock::new(provider_config),
            mcp_registry: Arc::new(RwLock::new(McpRegistry::default())),
            cancel_flag: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime for Oxide Native GUI");

    let state = Arc::new(AppState::default());
    let handle = rt.handle().clone();

    let sessions_peek = gui::state::StudioSessionsFile::load_from_disk();
    let win_w = sessions_peek.window_width.unwrap_or(1360.0).clamp(480.0, 3840.0);
    let win_h = sessions_peek.window_height.unwrap_or(860.0).clamp(420.0, 2160.0);

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([win_w, win_h])
            .with_min_inner_size([480.0, 420.0])
            .with_title("Oxide Studio"),
        ..Default::default()
    };

    let _enter = rt.enter();
    let _ = eframe::run_native(
        "Oxide Studio",
        native_options,
        Box::new(|cc| Ok(Box::new(gui::OxideApp::new(cc, state, handle)))),
    );

    // Auto-stop native engine when application window closes
    commands::agent::stop_native_engine_sync();
}

pub fn run_tauri() {
    let app = tauri::Builder::default()
        .manage(AppState::default())
        .on_window_event(|_window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed = event {
                commands::agent::stop_native_engine_sync();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::workspace::set_workspace,
            commands::workspace::pick_folder_dialog,
            commands::workspace::load_studio_state,
            commands::workspace::save_studio_state,
            commands::workspace::list_workspace_files,
            commands::workspace::read_workspace_file,
            commands::workspace::save_workspace_file,
            commands::workspace::move_workspace_file,
            commands::workspace::delete_workspace_file,
            commands::workspace::open_in_vscode,
            commands::agent::get_hardware_specs,
            commands::agent::get_provider_health,
            commands::agent::update_provider_config,
            commands::agent::list_mcp_servers,
            commands::agent::save_mcp_server,
            commands::agent::remove_mcp_server,
            commands::agent::discover_mcp_tools,
            commands::agent::call_mcp_tool,
            commands::agent::run_agent_task,
            commands::agent::cancel_agent_task,
            commands::agent::execute_bounded_command,
            commands::agent::get_git_status,
            commands::agent::trigger_git_milestone,
            commands::agent::git_sync_action,
            commands::agent::check_github_update,
            commands::agent::perform_github_update,
            commands::agent::ensure_ollama_engine,
            commands::agent::install_ai_model,
            commands::agent::delete_ai_model,
            commands::agent::search_huggingface_gguf,
            commands::agent::open_native_models_folder,
            commands::agent::open_native_runtime_folder,
            commands::agent::start_native_engine,
            commands::agent::stop_native_engine,
            commands::agent::test_provider_connection,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Oxide Tauri application");

    app.run(|_app_handle, event| {
        if let tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit = event {
            commands::agent::stop_native_engine_sync();
        }
    });
}
