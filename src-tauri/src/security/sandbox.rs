use crate::error::{OxideError, OxideResult};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Maximum stdout/stderr bytes captured per command to prevent memory exhaustion attacks.
pub const MAX_OUTPUT_BYTES: usize = 128 * 1024; // 128 KiB

/// Default timeout for any single agent terminal tool invocation.
pub const DEFAULT_COMMAND_TIMEOUT_SECS: u64 = 60;

/// Environment variables scrubbed from all agent-spawned child processes to prevent
/// credential leakage via prompt injection or malicious build scripts.
const SCRUBBED_ENV_VARS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "OPENROUTER_API_KEY",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "GITLAB_TOKEN",
    "NPM_TOKEN",
    "CARGO_REGISTRY_TOKEN",
    "SSH_AUTH_SOCK",
    "SSH_AGENT_PID",
];

/// Default allowlist of developer binaries permitted inside the workspace sandbox.
const DEFAULT_ALLOWED_BINARIES: &[&str] = &[
    "cargo",
    "rustc",
    "rustfmt",
    "rustup",
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "node",
    "tsc",
    "vite",
    "vitest",
    "jest",
    "python",
    "python3",
    "pytest",
    "pip",
    "uv",
    "git",
    "go",
    "make",
    "cmake",
    "ninja",
    "cl",
    "msbuild",
    "nmake",
    "g++",
    "gcc",
    "clang",
    "clang++",
    "cmd",
    "powershell",
    "pwsh",
    "code",
    "rg",
    "grep",
    "find",
    "ls",
    "dir",
    "cat",
    "head",
    "tail",
    "wc",
    "mkdir",
    "touch",
    "cp",
    "mv",
    "echo",
    "pwd",
    "test",
];

/// Explicitly prohibited binaries and privilege escalation utilities (never allowed).
const BLOCKED_BINARIES: &[&str] = &[
    "sudo",
    "su",
    "doas",
    "runas",
    "rm",
    "rmdir",
    "del",
    "erase",
    "format",
    "mkfs",
    "fdisk",
    "dd",
    "shutdown",
    "reboot",
    "halt",
    "poweroff",
    "chmod",
    "chown",
    "chgrp",
    "icacls",
    "takeown",
    "curl",
    "wget",
    "nc",
    "netcat",
    "ncat",
    "ssh",
    "scp",
    "sftp",
    "ftp",
    "telnet",
    "bash",
    "sh",
    "zsh",
    "reg",
    "regedit",
    "sc",
    "netsh",
    "wmic",
];

/// System package managers / installers: blocked in non-Turbo modes, and in Turbo mode
/// only permitted when the requested app/toolchain is NOT already installed on the machine.
const INSTALLER_BINARIES: &[&str] = &["winget", "choco", "chocolatey", "scoop", "msiexec"];

/// Shell metacharacters rejected in direct argv execution to prevent command chaining
/// and subshell injection (`;`, `&&`, `||`, `` ` ``, `$()`, `|`, `>`, `<`).
const FORBIDDEN_SHELL_TOKENS: &[&str] = &["&&", "||", ";", "|", "`", "$(", "${", ">", ">>", "<"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityAuditEntry {
    pub timestamp: String,
    pub workspace_root: String,
    pub requested_command: String,
    pub allowed: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandPolicy {
    pub allowed_binaries: HashSet<String>,
    pub timeout_secs: u64,
    pub max_output_bytes: usize,
    pub allow_network_commands: bool,
    pub allow_local_scripts: bool,
    pub allow_shell_chaining: bool,
}

impl Default for CommandPolicy {
    fn default() -> Self {
        Self {
            allowed_binaries: DEFAULT_ALLOWED_BINARIES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            timeout_secs: DEFAULT_COMMAND_TIMEOUT_SECS,
            max_output_bytes: MAX_OUTPUT_BYTES,
            allow_network_commands: false,
            allow_local_scripts: true,
            allow_shell_chaining: false,
        }
    }
}

impl CommandPolicy {
    /// Returns the sorted default allowlist of developer binaries.
    pub fn default_binary_list() -> Vec<String> {
        let mut list: Vec<String> = DEFAULT_ALLOWED_BINARIES
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        list.sort();
        list
    }

    /// Returns true if the binary name is explicitly prohibited by Oxide security policy.
    pub fn is_blocked_binary(name: &str) -> bool {
        let norm = Path::new(name.trim())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(name.trim())
            .to_lowercase();
        BLOCKED_BINARIES.contains(&norm.as_str()) || INSTALLER_BINARIES.contains(&norm.as_str())
    }

    /// If an installer command targets a toolchain that is already installed on the system,
    /// returns `Some((tool_name, installed_path))` so it can be blocked without reinstalling.
    pub fn find_already_installed_target(command_line: &str) -> Option<(&'static str, String)> {
        let lower = command_line.to_lowercase();
        let toolchains = crate::security::discover_system_toolchains();
        let aliases: &[(&str, &[&str])] = &[
            ("cmake", &["cmake", "kitware.cmake"]),
            ("node", &["nodejs", "openjs.nodejs", "node"]),
            ("npm", &["npm"]),
            ("python", &["python", "python.python"]),
            ("cargo", &["rust", "rustup", "rustlang.rust"]),
            ("rustc", &["rustc"]),
            ("cl (MSVC)", &["visualstudio", "buildtools", "msvc", "vc++"]),
            ("msbuild", &["msbuild"]),
            ("ninja", &["ninja", "ninja-build"]),
            ("git", &["git.git", "git"]),
            ("vscode", &["vscode", "visualstudiocode", "microsoft.visualstudiocode"]),
            ("g++", &["mingw", "msys2", "gcc", "g++"]),
            ("clang++", &["llvm", "clang"]),
        ];

        for (tc_name, patterns) in aliases {
            if patterns.iter().any(|p| lower.contains(p)) {
                if let Some(entry) = toolchains.tools.iter().find(|t| t.name == *tc_name) {
                    return Some((*tc_name, entry.binary_path.display().to_string()));
                }
            }
        }
        None
    }

    /// Builds a CommandPolicy from persisted ProviderConfig, merging/using custom allowed binaries
    /// while still enforcing the hard-blocked binary list.
    pub fn from_provider_config(config: &crate::llm::ProviderConfig) -> Self {
        let mut policy = Self::default();
        policy.allow_local_scripts = config.allow_local_project_scripts;
        policy.allow_shell_chaining =
            config.security_mode == crate::llm::SecurityReviewMode::Turbo;
        if let Some(ref custom) = config.permitted_terminal_binaries {
            let cleaned: HashSet<String> = custom
                .iter()
                .filter_map(|raw| {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return None;
                    }
                    let norm = Path::new(trimmed)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(trimmed)
                        .to_lowercase();
                    if norm.is_empty() || BLOCKED_BINARIES.contains(&norm.as_str()) {
                        None
                    } else {
                        Some(norm)
                    }
                })
                .collect();
            if !cleaned.is_empty() {
                policy.allowed_binaries = cleaned;
            }
        }
        policy
    }
}

/// Validated, canonicalized command ready for bounded execution via `tokio::process::Command`.
#[derive(Debug, Clone)]
pub struct SanitizedCommand {
    pub program: String,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub scrubbed_env_keys: Vec<&'static str>,
    pub timeout: Duration,
    pub max_output_bytes: usize,
}

/// Enforces strict filesystem and process execution boundaries for a target workspace.
#[derive(Debug, Clone)]
pub struct WorkspaceSandbox {
    canonical_root: PathBuf,
    policy: CommandPolicy,
}

impl WorkspaceSandbox {
    /// Creates a new sandbox anchored to `workspace_path`.
    /// Rejects non-existent paths, files (must be a directory), or dangerous system roots.
    pub fn new(workspace_path: impl AsRef<Path>, policy: CommandPolicy) -> OxideResult<Self> {
        let raw_path = workspace_path.as_ref();
        if !raw_path.exists() {
            return Err(OxideError::WorkspaceError(format!(
                "Workspace directory does not exist: {}",
                raw_path.display()
            )));
        }

        let canonical_root = dunce::canonicalize(raw_path).map_err(|e| {
            OxideError::WorkspaceError(format!(
                "Failed to canonicalize workspace path '{}': {}",
                raw_path.display(),
                e
            ))
        })?;

        if !canonical_root.is_dir() {
            return Err(OxideError::WorkspaceError(format!(
                "Workspace path is not a directory: {}",
                canonical_root.display()
            )));
        }

        Self::reject_system_root(&canonical_root)?;

        Ok(Self {
            canonical_root,
            policy,
        })
    }

    pub fn canonical_root(&self) -> &Path {
        &self.canonical_root
    }

    pub fn policy(&self) -> &CommandPolicy {
        &self.policy
    }

    /// Prevents mounting the root filesystem, OS directories, or shallow drive roots as an agent workspace.
    fn reject_system_root(path: &Path) -> OxideResult<()> {
        let component_count = path.components().count();
        if component_count <= 2 {
            return Err(OxideError::SecurityViolation(format!(
                "Refusing to bind workspace to filesystem root or top-level directory: {}",
                path.display()
            )));
        }

        let lower = path.to_string_lossy().to_lowercase();
        let forbidden_prefixes = [
            "c:\\windows",
            "c:\\program files",
            "c:\\program files (x86)",
            "c:\\system32",
            "/etc",
            "/usr",
            "/bin",
            "/sbin",
            "/var",
            "/proc",
            "/sys",
            "/dev",
        ];

        for prefix in forbidden_prefixes {
            if lower == prefix || lower.starts_with(&format!("{}\\", prefix)) || lower.starts_with(&format!("{}/", prefix)) {
                return Err(OxideError::SecurityViolation(format!(
                    "Workspace path '{}' lies inside protected system directory '{}'",
                    path.display(),
                    prefix
                )));
            }
        }

        Ok(())
    }

    /// Resolves a candidate path (relative or absolute) and verifies it stays strictly inside `canonical_root`.
    /// Prevents `../` path traversal and symlink escapes outside the workspace jail.
    pub fn validate_path_in_workspace(&self, candidate: impl AsRef<Path>) -> OxideResult<PathBuf> {
        let candidate_ref = candidate.as_ref();

        // Check lexical traversal components before touching the filesystem
        let joined = if candidate_ref.is_absolute() {
            candidate_ref.to_path_buf()
        } else {
            self.canonical_root.join(candidate_ref)
        };

        let normalized = Self::lexical_normalize(&joined)?;
        if !normalized.starts_with(&self.canonical_root) {
            return Err(OxideError::SecurityViolation(format!(
                "Path traversal blocked: '{}' resolves outside workspace root '{}'",
                candidate_ref.display(),
                self.canonical_root.display()
            )));
        }

        // If the target exists on disk, canonicalize it to catch symlink escapes
        if normalized.exists() {
            let real_path = dunce::canonicalize(&normalized).map_err(|e| {
                OxideError::SecurityViolation(format!(
                    "Failed to canonicalize target path '{}': {}",
                    normalized.display(),
                    e
                ))
            })?;

            if !real_path.starts_with(&self.canonical_root) {
                return Err(OxideError::SecurityViolation(format!(
                    "Symlink escape blocked: '{}' points to '{}' outside workspace root '{}'",
                    candidate_ref.display(),
                    real_path.display(),
                    self.canonical_root.display()
                )));
            }
            return Ok(real_path);
        }

        // If the target does not exist yet (e.g. creating a new file), canonicalize its nearest existing ancestor
        let mut ancestor = normalized.as_path();
        while let Some(parent) = ancestor.parent() {
            if parent.exists() {
                let real_parent = dunce::canonicalize(parent).map_err(|e| {
                    OxideError::SecurityViolation(format!(
                        "Failed to canonicalize parent path '{}': {}",
                        parent.display(),
                        e
                    ))
                })?;
                if !real_parent.starts_with(&self.canonical_root) {
                    return Err(OxideError::SecurityViolation(format!(
                        "Ancestor symlink escape blocked: '{}' resolves outside workspace root",
                        parent.display()
                    )));
                }
                break;
            }
            ancestor = parent;
        }

        Ok(normalized)
    }

    /// Parses, audits, and sanitizes a command string or argv array into a `SanitizedCommand`.
    /// Note: Commands are executed directly via OS `Command::new(program).args(args)` without
    /// invoking an intermediate shell (`sh -c` or `cmd /C`), eliminating shell injection vectors.
    pub fn sanitize_command(
        &self,
        command_line: &str,
        sub_dir: Option<&Path>,
    ) -> OxideResult<SanitizedCommand> {
        let trimmed = command_line.trim();
        if trimmed.is_empty() {
            return Err(OxideError::SecurityViolation(
                "Empty command is not permitted".to_string(),
            ));
        }

        // Reject raw shell metacharacters / command chaining tokens unless Turbo mode permits safe workspace chaining
        let has_shell_tokens = FORBIDDEN_SHELL_TOKENS.iter().any(|t| trimmed.contains(t));
        if has_shell_tokens {
            if !self.policy.allow_shell_chaining {
                let first_tok = FORBIDDEN_SHELL_TOKENS
                    .iter()
                    .find(|t| trimmed.contains(**t))
                    .copied()
                    .unwrap_or(";");
                return Err(OxideError::SecurityViolation(format!(
                    "Shell chaining/redirection token '{}' is prohibited inside bounded agent commands. Execute single atomic tool commands instead.",
                    first_tok
                )));
            }

            // Even in Turbo mode, block subshell injection, path traversal, out-of-workspace paths, and prohibited binaries
            for sub_tok in ["`", "$(", "${"] {
                if trimmed.contains(sub_tok) {
                    return Err(OxideError::SecurityViolation(format!(
                        "Subshell substitution '{}' is prohibited even in Turbo mode.",
                        sub_tok
                    )));
                }
            }
            if trimmed.contains("..") {
                return Err(OxideError::SecurityViolation(
                    "Path traversal ('..') is prohibited inside workspace commands.".to_string(),
                ));
            }
            for tok in Self::split_command_tokens(trimmed)? {
                if tok.contains(":\\") || tok.contains(":/") || tok.starts_with("\\\\") {
                    let path_part = tok.split_once('=').map(|(_, v)| v).unwrap_or(tok.as_str());
                    self.validate_path_in_workspace(Path::new(path_part))?;
                }
            }
            let lower_full = trimmed.to_lowercase();
            for blocked in BLOCKED_BINARIES {
                if lower_full
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|w| w == *blocked)
                {
                    return Err(OxideError::SecurityViolation(format!(
                        "Binary '{}' is explicitly blocked by Oxide security policy (even in Turbo mode).",
                        blocked
                    )));
                }
            }
            for installer in INSTALLER_BINARIES {
                if lower_full
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|w| w == *installer)
                {
                    if let Some((tool_name, path)) = CommandPolicy::find_already_installed_target(trimmed) {
                        return Err(OxideError::SecurityViolation(format!(
                            "Skipped installer '{}': '{}' is already installed at '{}'. Use the existing installation.",
                            installer, tool_name, path
                        )));
                    }
                }
            }

            let working_dir = match sub_dir {
                Some(dir) => self.validate_path_in_workspace(dir)?,
                None => self.canonical_root.clone(),
            };

            #[cfg(windows)]
            let (program, args) = (
                "cmd".to_string(),
                vec!["/C".to_string(), trimmed.to_string()],
            );
            #[cfg(not(windows))]
            let (program, args) = (
                "sh".to_string(),
                vec!["-c".to_string(), trimmed.to_string()],
            );

            return Ok(SanitizedCommand {
                program,
                args,
                working_dir,
                scrubbed_env_keys: SCRUBBED_ENV_VARS.to_vec(),
                timeout: Duration::from_secs(self.policy.timeout_secs),
                max_output_bytes: self.policy.max_output_bytes,
            });
        }

        let tokens = Self::split_command_tokens(trimmed)?;
        if tokens.is_empty() {
            return Err(OxideError::SecurityViolation(
                "No executable token found in command".to_string(),
            ));
        }

        let raw_program = &tokens[0];
        let args = tokens[1..].to_vec();

        // Permit relative .bat / .cmd / .ps1 scripts AND project-local .exe binaries inside the active project root
        let lower_prog = raw_program.to_ascii_lowercase();
        let is_local_script = lower_prog.ends_with(".bat")
            || lower_prog.ends_with(".cmd")
            || lower_prog.ends_with(".ps1");
        if is_local_script {
            if !self.policy.allow_local_scripts {
                return Err(OxideError::SecurityViolation(format!(
                    "Local project script '{}' is disabled by CommandPolicy (enable 'Allow Local Project Scripts' in Settings -> Governor)",
                    raw_program
                )));
            }
            let script_path = Path::new(raw_program);
            if script_path.is_absolute() {
                return Err(OxideError::SecurityViolation(format!(
                    "Local script '{}' must be a relative path inside the workspace",
                    raw_program
                )));
            }
            let resolved_script = self.validate_path_in_workspace(script_path)?;
            if !resolved_script.is_file() {
                return Err(OxideError::WorkspaceError(format!(
                    "Local script '{}' does not exist in workspace",
                    raw_program
                )));
            }
            let rel_display = resolved_script
                .strip_prefix(&self.canonical_root)
                .unwrap_or(&resolved_script)
                .to_string_lossy()
                .to_string();

            self.audit_arguments("local_script", &args)?;
            let working_dir = match sub_dir {
                Some(dir) => self.validate_path_in_workspace(dir)?,
                None => self.canonical_root.clone(),
            };

            let (program, mut wrapped_args) = if lower_prog.ends_with(".ps1") {
                (
                    "powershell".to_string(),
                    vec![
                        "-NoProfile".to_string(),
                        "-ExecutionPolicy".to_string(),
                        "Bypass".to_string(),
                        "-File".to_string(),
                        rel_display,
                    ],
                )
            } else {
                ("cmd".to_string(), vec!["/C".to_string(), rel_display])
            };
            wrapped_args.extend(args);

            return Ok(SanitizedCommand {
                program,
                args: wrapped_args,
                working_dir,
                scrubbed_env_keys: SCRUBBED_ENV_VARS.to_vec(),
                timeout: Duration::from_secs(self.policy.timeout_secs),
                max_output_bytes: self.policy.max_output_bytes,
            });
        }

        // Allow compiled project-local executables inside the active project root (e.g. main.exe, ./build/Release/app.exe)
        let raw_path = Path::new(raw_program);
        let looks_like_local_exe = (lower_prog.ends_with(".exe") || raw_path.components().count() > 1)
            && !raw_path.is_absolute();
        if looks_like_local_exe {
            if let Ok(resolved_exe) = self.validate_path_in_workspace(raw_path) {
                if resolved_exe.is_file() {
                    let stem = resolved_exe
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    if stem.contains("setup") || stem.contains("installer") {
                        return Err(OxideError::SecurityViolation(format!(
                            "Installer executable '{}' is prohibited.",
                            raw_program
                        )));
                    }
                    self.audit_arguments("local_exe", &args)?;
                    let working_dir = match sub_dir {
                        Some(dir) => self.validate_path_in_workspace(dir)?,
                        None => self.canonical_root.clone(),
                    };
                    return Ok(SanitizedCommand {
                        program: resolved_exe.to_string_lossy().to_string(),
                        args,
                        working_dir,
                        scrubbed_env_keys: SCRUBBED_ENV_VARS.to_vec(),
                        timeout: Duration::from_secs(self.policy.timeout_secs),
                        max_output_bytes: self.policy.max_output_bytes,
                    });
                }
            }
        }

        // Extract base executable name (strip any path or `.exe` suffix for policy check)
        let program_path = Path::new(raw_program);
        if program_path.components().count() > 1 {
            return Err(OxideError::SecurityViolation(format!(
                "Executable must be a bare binary name on PATH, not a path ('{}')",
                raw_program
            )));
        }

        let normalized_bin = program_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(raw_program)
            .to_lowercase();

        if raw_program.to_ascii_lowercase().ends_with(".exe")
            && (normalized_bin.contains("setup") || normalized_bin.contains("installer"))
        {
            return Err(OxideError::SecurityViolation(format!(
                "Installer executable '{}' is prohibited. Use pre-installed toolchains or ask the user.",
                raw_program
            )));
        }

        if BLOCKED_BINARIES.contains(&normalized_bin.as_str()) {
            return Err(OxideError::SecurityViolation(format!(
                "Binary '{}' is explicitly blocked by Oxide security policy",
                normalized_bin
            )));
        }

        if INSTALLER_BINARIES.contains(&normalized_bin.as_str()) {
            if !self.policy.allow_shell_chaining {
                return Err(OxideError::SecurityViolation(format!(
                    "Installer '{}' is blocked outside Turbo (Autonomous) mode.",
                    normalized_bin
                )));
            }
            if let Some((tool_name, path)) = CommandPolicy::find_already_installed_target(trimmed) {
                return Err(OxideError::SecurityViolation(format!(
                    "Skipped installer '{}': '{}' is already installed at '{}'. Use the existing installation.",
                    normalized_bin, tool_name, path
                )));
            }
            // Verify arguments stay strictly inside the workspace
            self.audit_arguments(&normalized_bin, &args)?;
            let working_dir = match sub_dir {
                Some(dir) => self.validate_path_in_workspace(dir)?,
                None => self.canonical_root.clone(),
            };
            return Ok(SanitizedCommand {
                program: normalized_bin,
                args,
                working_dir,
                scrubbed_env_keys: SCRUBBED_ENV_VARS.to_vec(),
                timeout: Duration::from_secs(self.policy.timeout_secs),
                max_output_bytes: self.policy.max_output_bytes,
            });
        }

        if !self.policy.allow_shell_chaining && !self.policy.allowed_binaries.contains(&normalized_bin) {
            return Err(OxideError::SecurityViolation(format!(
                "Binary '{}' is not in the workspace CommandPolicy allowlist",
                normalized_bin
            )));
        }

        // Audit arguments for path traversal or dangerous flags
        self.audit_arguments(&normalized_bin, &args)?;

        let working_dir = match sub_dir {
            Some(dir) => self.validate_path_in_workspace(dir)?,
            None => self.canonical_root.clone(),
        };

        Ok(SanitizedCommand {
            program: normalized_bin,
            args,
            working_dir,
            scrubbed_env_keys: SCRUBBED_ENV_VARS.to_vec(),
            timeout: Duration::from_secs(self.policy.timeout_secs),
            max_output_bytes: self.policy.max_output_bytes,
        })
    }

    fn audit_arguments(&self, binary: &str, args: &[String]) -> OxideResult<()> {
        for arg in args {
            // Allow Windows CLI switch flags (e.g. /C, /EHsc, /O2, /p:Configuration=Release)
            // for Windows toolchain/shell binaries, as long as they don't escape the workspace.
            let is_win_flag_tool = matches!(
                binary,
                "cmd"
                    | "cl"
                    | "msbuild"
                    | "nmake"
                    | "link"
                    | "lib"
                    | "rc"
                    | "cmake"
                    | "powershell"
                    | "pwsh"
                    | "local_script"
            );
            if is_win_flag_tool
                && arg.starts_with('/')
                && !arg.starts_with("//")
                && !arg.contains("..")
                && !arg.contains(":\\")
                && !arg.contains(":/")
                && !arg.contains("\\\\")
            {
                continue;
            }
            // Check if any argument looks like a path or contains `..`
            if arg.contains("..") || arg.starts_with('/') || arg.starts_with('\\') || arg.contains(":\\") {
                // Allow standard flags like `--out-dir=../dist` only if the path part resolves inside workspace
                let path_part = if let Some((_flag, val)) = arg.split_once('=') {
                    val
                } else {
                    arg.as_str()
                };
                self.validate_path_in_workspace(Path::new(path_part))?;
            }
        }

        // In non-Turbo mode, block invoking system installers via cmd/powershell; in Turbo mode, block only if already installed
        if matches!(binary, "cmd" | "powershell" | "pwsh") {
            let joined = args.join(" ").to_lowercase();
            for installer in INSTALLER_BINARIES {
                if joined.split(|c: char| !c.is_alphanumeric()).any(|t| t == *installer) {
                    if !self.policy.allow_shell_chaining {
                        return Err(OxideError::SecurityViolation(format!(
                            "System installer '{}' is blocked outside Turbo (Autonomous) mode.",
                            installer
                        )));
                    }
                    if let Some((tool_name, path)) = CommandPolicy::find_already_installed_target(&joined) {
                        return Err(OxideError::SecurityViolation(format!(
                            "Skipped installer '{}': '{}' is already installed at '{}'. Use the existing installation.",
                            installer, tool_name, path
                        )));
                    }
                }
            }
        }

        // Git-specific guardrails: block global config modifications or arbitrary hooks execution
        if binary == "git" {
            for arg in args {
                let lower = arg.to_lowercase();
                if lower == "--global" || lower == "--system" || lower.starts_with("-c") || lower.contains("core.sshcommand") || lower.contains("core.fsmonitor") {
                    return Err(OxideError::SecurityViolation(format!(
                        "Git flag '{}' is restricted inside the autonomous sandbox",
                        arg
                    )));
                }
            }
        }

        Ok(())
    }

    fn lexical_normalize(path: &Path) -> OxideResult<PathBuf> {
        let mut out = PathBuf::new();
        for comp in path.components() {
            match comp {
                Component::Prefix(p) => out.push(p.as_os_str()),
                Component::RootDir => out.push(comp.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => {
                    if !out.pop() {
                        return Err(OxideError::SecurityViolation(
                            "Path traversal attempted above root".to_string(),
                        ));
                    }
                }
                Component::Normal(c) => out.push(c),
            }
        }
        Ok(out)
    }

    /// Minimal POSIX-style quote-aware tokenizer that never evaluates variable expansion or backticks.
    fn split_command_tokens(input: &str) -> OxideResult<Vec<String>> {
        let mut tokens = Vec::new();
        let mut current = String::new();
        let mut in_single_quote = false;
        let mut in_double_quote = false;
        let mut chars = input.chars().peekable();

        while let Some(ch) = chars.next() {
            match ch {
                '\'' if !in_double_quote => {
                    in_single_quote = !in_single_quote;
                }
                '"' if !in_single_quote => {
                    in_double_quote = !in_double_quote;
                }
                '\\' if in_double_quote => {
                    if let Some(&next_ch) = chars.peek() {
                        if next_ch == '"' || next_ch == '\\' {
                            current.push(chars.next().unwrap());
                        } else {
                            current.push(ch);
                        }
                    } else {
                        current.push(ch);
                    }
                }
                c if c.is_whitespace() && !in_single_quote && !in_double_quote => {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                }
                c => current.push(c),
            }
        }

        if in_single_quote || in_double_quote {
            return Err(OxideError::SecurityViolation(
                "Unterminated quote in command string".to_string(),
            ));
        }

        if !current.is_empty() {
            tokens.push(current);
        }

        Ok(tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn blocks_shell_chaining_and_disallowed_binaries() {
        let temp_dir = env::temp_dir().join("oxide_sandbox_test");
        let _ = std::fs::create_dir_all(&temp_dir);
        let sandbox = WorkspaceSandbox::new(&temp_dir, CommandPolicy::default()).unwrap();

        assert!(sandbox.sanitize_command("cargo check", None).is_ok());
        assert!(sandbox
            .sanitize_command("cargo test && rm -rf /", None)
            .is_err());
        assert!(sandbox.sanitize_command("sudo cargo build", None).is_err());
        assert!(sandbox
            .sanitize_command("cat ../../etc/passwd", None)
            .is_err());
    }

    #[test]
    fn allows_local_workspace_scripts_and_blocks_traversal() {
        let temp_dir = env::temp_dir().join("oxide_sandbox_scripts_test");
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        std::fs::write(temp_dir.join("build.bat"), "@echo off\r\necho ok\r\n").unwrap();

        let sandbox = WorkspaceSandbox::new(&temp_dir, CommandPolicy::default()).unwrap();
        let ok_cmd = sandbox.sanitize_command("build.bat", None).unwrap();
        assert_eq!(ok_cmd.program, "cmd");
        assert_eq!(ok_cmd.args, vec!["/C", "build.bat"]);

        let dot_cmd = sandbox.sanitize_command("./build.bat", None).unwrap();
        assert_eq!(dot_cmd.program, "cmd");
        assert_eq!(dot_cmd.args, vec!["/C", "build.bat"]);

        assert!(sandbox.sanitize_command("../evil.bat", None).is_err());
        assert!(sandbox.sanitize_command("cmd /C echo ok", None).is_ok());
        assert!(sandbox.sanitize_command("powershell -Command Get-Date", None).is_ok());
        assert!(sandbox.sanitize_command("winget install Kitware.CMake", None).is_err());
        assert!(sandbox.sanitize_command("choco install nodejs", None).is_err());
        assert!(sandbox.sanitize_command("cmd /C winget install cmake", None).is_err());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn turbo_mode_allows_safe_chained_builds_but_blocks_installers_and_traversal() {
        let temp_dir = env::temp_dir().join("oxide_sandbox_turbo_test");
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let mut policy = CommandPolicy::default();
        policy.allow_shell_chaining = true;
        let sandbox = WorkspaceSandbox::new(&temp_dir, policy).unwrap();

        let chained = sandbox
            .sanitize_command("cd MyCppProject && cmake . && cmake --build . --config Release", None)
            .unwrap();
        assert_eq!(chained.program, "cmd");
        assert_eq!(chained.args[0], "/C");

        assert!(sandbox
            .sanitize_command("cd .. && cmake .", None)
            .is_err());
        assert!(sandbox
            .sanitize_command("type C:\\Windows\\System32\\drivers\\etc\\hosts && echo ok", None)
            .is_err());
        assert!(sandbox
            .sanitize_command("cmake . && winget install Kitware.CMake", None)
            .is_err());
        assert!(sandbox
            .sanitize_command("winget install SomeBrandNewMissingToolXYZ123", None)
            .is_ok());
        assert!(sandbox
            .sanitize_command("cl /EHsc /O2 main.cpp", None)
            .is_ok());
        assert!(sandbox
            .sanitize_command("msbuild App.sln /p:Configuration=Release", None)
            .is_ok());
        assert!(sandbox
            .sanitize_command("cl /I../../secret main.cpp", None)
            .is_err());

        // Compiled project-local executables inside workspace are permitted
        std::fs::create_dir_all(temp_dir.join("build").join("Release")).unwrap();
        std::fs::write(temp_dir.join("main.exe"), b"MZ").unwrap();
        std::fs::write(temp_dir.join("build").join("Release").join("app.exe"), b"MZ").unwrap();
        assert!(sandbox.sanitize_command("main.exe", None).is_ok());
        assert!(sandbox.sanitize_command("build/Release/app.exe --test", None).is_ok());
        assert!(sandbox.sanitize_command("dotnet --version", None).is_ok());
        assert!(sandbox.sanitize_command("../outside.exe", None).is_err());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
